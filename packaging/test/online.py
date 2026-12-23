#!/usr/bin/env python3
"""A server gets its public address, keeps it and gives it back, from one
command and with Pebble, the test server of Let's Encrypt, as the authority.

Run it as root on a computer that serves nothing: it takes ports 80 and 443,
and writes in /etc/hosts. With --plain, `silene serve` is a program and not a
service of systemd.
"""

import argparse
import atexit
import http.client
import json
import os
import re
import shutil
import socket
import ssl
import subprocess
import tempfile
import time
import urllib.parse
import urllib.request
from pathlib import Path

from transfer import PUBLIC, Desk

NAME = "catalogue.example.org"
# The renewal comes after two thirds of it.
CERTIFICATE_LIFE = 150


def say(text):
    print(f"\n== {text}", flush=True)


def check(condition, text):
    assert condition, text
    print(f"   ok: {text}", flush=True)


def wait(text, condition, seconds=60):
    end = time.monotonic() + seconds
    while not (value := condition()):
        assert time.monotonic() < end, f"after {seconds} s, not true: {text}"
        time.sleep(0.5)
    print(f"   ok: {text}", flush=True)
    return value


def run(*command, **options):
    return subprocess.run(command, check=True, capture_output=True, text=True, **options).stdout


class Authority:
    """Pebble, and the names as the rest of the Internet sees them."""

    def __init__(self, tools, folder, address):
        self.tools, self.folder = tools, folder
        self.certificates()
        (folder / "pebble.json").write_text(
            json.dumps(
                {
                    "pebble": {
                        "listenAddress": "127.0.0.1:14000",
                        "managementListenAddress": "127.0.0.1:15000",
                        "certificate": str(folder / "localhost.pem"),
                        "privateKey": str(folder / "localhost.key"),
                        "httpPort": 80,
                        "tlsPort": 443,
                        "domainBlocklist": ["refused.example.org"],
                        "retryAfter": {"authz": 1, "order": 1},
                        "profiles": {
                            "default": {"description": "short", "validityPeriod": CERTIFICATE_LIFE}
                        },
                    }
                }
            )
        )
        self.spawn(
            "pebble-challtestsrv", "-defaultIPv4", address, "-defaultIPv6", "",
            "-dnsserver", "127.0.0.1:8053", "-management", "127.0.0.1:8055",
            "-http01", "", "-https01", "", "-tlsalpn01", "", "-doh", "",
        )  # fmt: skip
        self.start()

    def certificates(self):
        run("openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2",
                "-keyout", "root.key", "-out", "root.pem", "-subj", "/CN=Test",
                "-addext", "keyUsage=critical,keyCertSign,cRLSign", cwd=self.folder)  # fmt: skip
        self.certify("localhost", "DNS:localhost,IP:127.0.0.1")

    def certify(self, name, names):
        """A certificate of an institution that has its own authority."""
        (self.folder / "about").write_text(
            f"subjectAltName={names}\nauthorityKeyIdentifier=keyid\n"
        )
        run("openssl", "req", "-newkey", "rsa:2048", "-nodes", "-keyout", f"{name}.key",
            "-out", f"{name}.csr", "-subj", f"/CN={name}", cwd=self.folder)  # fmt: skip
        run("openssl", "x509", "-req", "-in", f"{name}.csr", "-CA", "root.pem", "-CAkey", "root.key",
            "-CAcreateserial", "-days", "2", "-extfile", "about", "-out", f"{name}.pem",
            cwd=self.folder)  # fmt: skip

    def spawn(self, program, *words):
        log = open(self.folder / f"{program}.log", "a")
        started = subprocess.Popen(
            [self.tools / program, *words],
            env=os.environ | {"PEBBLE_VA_NOSLEEP": "1"},
            stdout=log,
            stderr=log,
        )
        atexit.register(started.kill)
        return started

    def start(self):
        self.pebble = self.spawn(
            "pebble", "-config", self.folder / "pebble.json", "-dnsserver", "127.0.0.1:8053"
        )
        self.trust()

    def trust(self):
        """Visitors trust this authority, which is another one at each start."""
        trusted = ssl.create_default_context(cafile=self.folder / "root.pem")
        ours = urllib.request.build_opener(
            urllib.request.ProxyHandler({}), urllib.request.HTTPSHandler(context=trusted)
        )

        def root():
            try:
                return ours.open("https://127.0.0.1:15000/roots/0", timeout=5).read()
            except OSError:
                return None

        (self.folder / "visitors.pem").write_bytes(wait("the authority answers", root))

    def stop(self):
        self.pebble.terminate()
        self.pebble.wait(10)

    def leads(self, name, address):
        """Seen from the Internet, the name leads elsewhere."""
        body = json.dumps({"host": f"{name}.", "addresses": [address]}).encode()
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        opener.open("http://127.0.0.1:8055/add-a", body, timeout=5)


class Service:
    """What the package installs."""

    data = Path("/var/lib/silene")

    def __init__(self, folder):
        settings = Path("/etc/silene/config.toml")
        root = settings.with_name("authority.pem")
        shutil.copy(folder / "root.pem", root)
        root.chmod(0o644)
        settings.write_text(
            f'[online]\nauthority = "https://localhost:14000/dir"\nauthority_root = "{root}"\n'
        )

    def silene(self, *words, ok=True):
        done = subprocess.run(
            ["silene", *words], capture_output=True, text=True, stdin=subprocess.DEVNULL
        )
        said = done.stdout + done.stderr
        print("   " + said.strip().replace("\n", "\n   "), flush=True)
        assert (done.returncode == 0) == ok, f"silene {words}: {done.returncode}"
        return said

    def public_url(self, url):
        # Before the first table.
        settings = Path("/etc/silene/config.toml")
        settings.write_text(f'public_url = "{url}"\n' + settings.read_text())

    def start(self):
        run("systemctl", "start", "silene")

    def stop(self):
        run("systemctl", "stop", "silene")

    def crash(self):
        run("systemctl", "kill", "--signal=KILL", "silene")

    def log(self):
        return run("journalctl", "-u", "silene", "--no-pager", "-n", "80")


class Plain(Service):
    """The program alone, for a try without systemd."""

    def __init__(self, folder, program):
        self.data, self.program = folder / "data", program
        os.environ |= {
            "PATH": f"{program.parent}:{os.environ['PATH']}",
            "SILENE_DATA": str(self.data),
            "SILENE_ONLINE_AUTHORITY": "https://localhost:14000/dir",
            "SILENE_ONLINE_AUTHORITY_ROOT": str(folder / "root.pem"),
        }
        self.start()

    def public_url(self, url):
        os.environ["SILENE_PUBLIC_URL"] = url

    def start(self):
        self.process = subprocess.Popen([self.program, "serve"])

    def stop(self):
        self.process.terminate()
        self.process.wait(30)

    def crash(self):
        self.process.kill()
        self.process.wait()
        self.start()

    def log(self):
        return "".join(path.read_text() for path in (self.data / "logs").iterdir())


class Visitor:
    def __init__(self, authority, address):
        self.authority, self.address = authority, address
        # Where they come from: the system chooses.
        self.source = None

    def connect(self):
        trusted = ssl.create_default_context(cafile=self.authority.folder / "visitors.pem")
        raw = socket.create_connection((self.address, 443), 10, self.source)
        return trusted.wrap_socket(raw, server_hostname=NAME)

    def serial(self):
        """Of the certificate, once the visitor has found it good."""
        with self.connect() as stream:
            return stream.getpeercert()["serialNumber"]

    def get(self, path, **headers):
        link = http.client.HTTPSConnection(NAME)
        link.sock = self.connect()
        return self.ask(link, path, headers)

    def get_plain(self, path, **headers):
        link = http.client.HTTPConnection(self.address, 80, timeout=10)
        return self.ask(link, path, {"Host": NAME, **headers})

    def post(self, path, session, **fields):
        """As the forms of the private pages do."""
        page = self.get("/admin/language", Cookie=session).body.decode()
        proof = re.search('name="proof" value="([^"]+)"', page)[1]
        link = http.client.HTTPSConnection(NAME)
        link.sock = self.connect()
        headers = {"Cookie": session, "Content-Type": "application/x-www-form-urlencoded"}
        return self.ask(link, path, headers, urllib.parse.urlencode({"proof": proof, **fields}))

    @staticmethod
    def ask(link, path, headers, body=None):
        link.request("POST" if body else "GET", path, body, headers)
        answer = link.getresponse()
        answer.body = answer.read()
        link.close()
        return answer

    def answers(self):
        try:
            return self.get("/health").status == 200
        except OSError:
            return False


def first_steps(server, authority, visitor, other):
    say("What the check says before anyone is asked for anything")
    for name, code in [
        ("catalogue", "is not a domain name"),
        ("catalogue.local", "exists only in your network"),
        ("nowhere.example.org", "leads nowhere"),
        *([("other.example.org", "leads to another computer")] if other else []),
    ]:
        check(code in server.silene("online", name, "--check", ok=False), code)
    check("could not reach itself" in server.silene("online", "far.example.org", "--check"), "a doubt")
    with socket.create_server(("", 80)):
        said = server.silene("online", NAME, "--check", ok=False)
        check("already uses port 80" in said, "another web server is noticed")
    if other:
        with socket.create_server(("", 443)):
            said = server.silene("online", "other.example.org", "--check", ok=False)
        name, port = said.find("leads to another computer"), said.find("already uses port 443")
        check(-1 < name < port, "the name is told before the port")
    server.silene("online", NAME, "--check")
    for port in (80, 443):
        with socket.socket() as probe:
            check(probe.connect_ex((visitor.address, port)) != 0, f"port {port} is closed again")
    letter = server.silene("online", NAME, "--letter")
    check(all(word in letter for word in (NAME, "80", "443", visitor.address)), "the letter is complete")

    say("No certificate without an agreement")
    said = server.silene("online", NAME, ok=False)
    check("terms" in said and "--agree" in said, "the terms are shown")
    check(not (server.data / "tls").exists(), "and nothing was asked")

    say("What the authority refuses is explained")
    said = server.silene("online", "refused.example.org", "--agree", ok=False)
    check("gives no certificate for this name" in said, "a refused name")
    if other:
        nobody = other.rpartition(".")[0] + ".250"
        authority.leads("closed.example.org", nobody)
        said = server.silene("online", "closed.example.org", "--agree", ok=False)
        check("does not answer on port 80" in said, "a port closed from outside")
        authority.leads("elsewhere.example.org", other)
        said = server.silene("online", "elsewhere.example.org", "--agree", ok=False)
        check("leads to another computer than this one" in said, "a name that leads elsewhere")

    say("One command, then the browser")
    said = server.silene("online", NAME, "--contact", "it@example.org", "--agree")
    link = urllib.parse.urlsplit(re.search(r"https://\S+/enter\?code=\S+", said)[0])
    check(link.netloc == NAME, "the way in is at the public address")
    entered = visitor.get(f"{link.path}?{link.query}")
    cookie = entered.headers["Set-Cookie"]
    check(entered.status == 303 and "Secure" in cookie and "HttpOnly" in cookie, "the code opens")
    visitor.session = cookie.split(";")[0]
    check(visitor.get("/admin/maintenance", Cookie=visitor.session).status == 200, "the administration")
    asked = visitor.post("/admin/browsers/keep", visitor.session, name="office")
    cookie = asked.headers["Set-Cookie"] or ""
    check(asked.status == 303 and "Secure" in cookie and "HttpOnly" in cookie, "a browser keeps its access")
    visitor.kept = cookie.split(";")[0]
    check(visitor.get("/admin").status == 401, "closed to everyone else")
    # 401 would say that the door is there.
    check(visitor.get("/local/quit").status in (404, 503), "the command line stays on the server")
    check("max-age" in visitor.get("/health").headers["Strict-Transport-Security"], "HTTPS only")
    moved = visitor.get_plain("/admin?a=1")
    check(moved.status == 308 and moved.headers["Location"] == f"https://{NAME}/admin?a=1", "HTTP leads to it")
    modes = {path.name: path.stat().st_mode & 0o777 for path in (server.data / "tls").iterdir()}
    check(set(modes.values()) == {0o600}, f"the key is private {modes}")


def a_long_life(server, authority, visitor):
    say("A crash")
    first = visitor.serial()
    server.crash()
    wait("Silene serves again", visitor.answers)
    check(visitor.serial() == first, "with the same certificate")
    check(visitor.get("/admin/maintenance", Cookie=visitor.session).status == 401, "a session ends there")
    check(visitor.get("/admin/maintenance", Cookie=visitor.kept).status == 200, "a kept access does not")
    check(visitor.get_plain("/admin/maintenance", Cookie=visitor.kept).status == 308, "nor serves without HTTPS")

    say("Visitors who say nothing")
    idle = [socket.create_connection((visitor.address, 443), timeout=30) for _ in range(300)]
    # A limit holds for each address: the others come from another one.
    visitor.source = ("127.0.0.1", 0)
    check(visitor.answers(), "300 of them do not stop the others")
    visitor.source = None
    check(idle[0].recv(1) == b"", "and they are shown out")
    for link in idle:
        link.close()

    say("Renewal")
    asked, failed = 0, 0

    def renewed():
        nonlocal asked, failed
        asked, failed = asked + 1, failed + (not visitor.answers())
        return visitor.serial() != first

    wait("another certificate", renewed, CERTIFICATE_LIFE)
    check(not failed, f"nobody noticed ({asked} visits)")

    said = server.silene("doctor")
    check(f"https://{NAME}" in said, "silene doctor names the address")

    say("The authority disappears, and comes back without any memory of us")
    authority.stop()
    wait(
        "the failure is told",
        lambda: "did not answer" in server.silene("online"),
        CERTIFICATE_LIFE,
    )
    server.silene("doctor", ok=False)
    kept = visitor.authority.folder / "visitors.pem"
    before = kept.read_bytes()
    check(visitor.answers(), "the site still answers")
    authority.start()
    wait("a certificate of the new authority", visitor.answers, CERTIFICATE_LIFE)
    check(kept.read_bytes() != before, "which is another one")
    check("[!!]" not in server.silene("online"), "all is well")

    say("The backup of the day")
    kept = server.data / "backups"
    [backup] = wait("there is one", lambda: list(kept.glob("silene-daily-*.zip")), 90)
    check(backup.name in server.silene("doctor"), "silene doctor names it")
    return backup


def from_another_computer(server, visitor, backup):
    say("What was prepared elsewhere")
    server.stop()
    said = server.silene("import", str(backup))
    [replaced] = (server.data / "backups").glob("silene-before-restore-*.zip")
    check(replaced.name in said, "what it replaces is kept")
    month_ago = time.time() - 30 * 24 * 60 * 60
    os.utime(replaced, (month_ago, month_ago))
    server.start()
    wait("Silene serves, at the same address", visitor.answers)
    wait("what was replaced a month ago is erased", lambda: not replaced.exists(), 90)


def the_certificate_of_the_institution(server, authority, visitor):
    say("A certificate given by the institution")
    folder = authority.folder
    for name in (NAME, "wrong.example.org"):
        authority.certify(name, f"DNS:{name}")

    def give(certificate, key, ok):
        return server.silene(
            "online", NAME, "--certificate", str(folder / f"{certificate}.pem"),
            "--key", str(folder / f"{key}.key"), ok=ok,
        )  # fmt: skip

    check("not made for" in give("wrong.example.org", "wrong.example.org", False), "another name")
    check("the key is not its own" in give(NAME, "wrong.example.org", False), "another key")
    check(visitor.answers(), "the certificate in place was kept")
    give(NAME, NAME, True)
    shutil.copy(folder / "root.pem", folder / "visitors.pem")
    check(visitor.answers(), "the one of the institution is in place")

    say("No more public address")
    server.silene("online", "--off")
    wait("the site is closed", lambda: not visitor.answers())
    check(not (server.data / "tls").exists(), "and its key is gone")
    check("No public address" in server.silene("online"), "Silene says so")


def in_the_browser(server, visitor, files):
    for file in files:
        say(f"The catalogue of {file.name} arrives by the page")
        Desk(server.silene("open", "--print")).upload("/admin/online/take", file.name, file.read_bytes())
        # Before that, the one that answers may still be the old one.
        wait("the file was used", lambda: not (server.data / "uploads/transfer.zip").exists())
        desk = wait("Silene serves again", lambda: way_in(server))
        check(desk.total() == 0, "nothing is public before a person has seen the list")
        desk.send("/admin/restored")
        check(desk.total() == PUBLIC, f"{PUBLIC} records are public")
        picture = urllib.parse.urlsplit(desk.found("phare")["items"][0]["thumbnail"]).path
        check(desk.ask("GET", picture)[0].headers["Content-Type"] == "image/jpeg", "with their pictures")
        for source in ("objets-du-musee-1", "photographies"):
            desk.send(f"/admin/s/{source}/read")
            wait(f"{source} was read again", lambda: "data-refresh" not in desk.page("/admin")[1])
        # The table came along; the folder of photographs did not.
        check(desk.total() == PUBLIC, "nothing is lost when a folder stayed behind")
        check(desk.found("CANARY")["total"] == 0, "and nothing more is said")

    say("A public address, by the page")
    desk = way_in(server)
    _, page = desk.send("/admin/online/check", domain=f"https://{NAME}/")
    check('name="agreed"' in page, "the name is ready, the terms wait for an answer")
    desk.send("/admin/online/obtain", agreed="1")
    wait("the address answers", visitor.answers)
    _, page = desk.send("/admin/online/enter")
    link = urllib.parse.urlsplit(re.search(r"https://[^\"]+/enter\?code=[^\"]+", page)[0])
    check(link.netloc == NAME and visitor.get(f"{link.path}?{link.query}").status == 303, "the way in")
    found = json.loads(visitor.get("/v1/search?q=phare").body)
    check(found["items"][0]["url"].startswith(f"https://{NAME}/"), "records cite the public address")


def behind_a_web_server(server, visitor):
    say("Behind a web server that is already there, set as the documentation says")
    server.silene("online", "--off")
    server.stop()
    server.public_url(f"https://{NAME}")
    server.start()
    folder = visitor.authority.folder
    guide = (Path(__file__).resolve().parents[2] / "docs/mettre-en-ligne.md").read_text()
    [block] = re.findall("```nginx\n(.*?)```", guide, re.DOTALL)
    (folder / "nginx.conf").write_text(
        "server { listen 443 ssl; "
        f"ssl_certificate /these/{NAME}.pem; ssl_certificate_key /these/{NAME}.key;\n{block}}}\n"
    )
    run("docker", "run", "--detach", "--rm", "--name", "silene-web", "--network", "host",
        "--volume", f"{folder}:/these:ro",
        "--volume", f"{folder}/nginx.conf:/etc/nginx/conf.d/default.conf:ro",
        "nginx-here")  # fmt: skip
    atexit.register(subprocess.run, ["docker", "kill", "silene-web"], capture_output=True)
    shutil.copy(folder / "root.pem", folder / "visitors.pem")
    wait("the address answers", visitor.answers)
    found = json.loads(visitor.get("/v1/search?q=phare").body)
    check(found["items"][0]["url"].startswith(f"https://{NAME}/"), "records cite the public address")
    link = urllib.parse.urlsplit(server.silene("open", "--print").strip())
    check(link.netloc == NAME, "the way in is at the public address")
    entered = visitor.get(f"{link.path}?{link.query}")
    check(entered.status == 303 and "Secure" in entered.headers["Set-Cookie"], "the code opens")
    check(visitor.get("/admin").status == 401, "closed to everyone else")
    check(visitor.get("/local/quit").status == 404, "the command line stays on the server")


def way_in(server):
    try:
        return Desk(server.silene("open", "--print"))
    except (AssertionError, OSError):
        return None


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("tools", type=Path, help="where pebble and pebble-challtestsrv are")
    parser.add_argument("--plain", type=Path, metavar="SILENE")
    parser.add_argument("--from", dest="files", type=Path, nargs="+", required=True, help="made by transfer.py")
    parser.add_argument("--other", help="the address of another computer with a web server")
    options = parser.parse_args()
    os.environ["SILENE_LANGUAGE"] = "en"
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as probe:
        probe.connect(("192.0.2.1", 9))
        address = probe.getsockname()[0]
    folder = Path(tempfile.mkdtemp(prefix="silene-online-"))
    hosts = Path("/etc/hosts")
    before = hosts.read_text()
    ours = [NAME, "refused.example.org", "closed.example.org", "elsewhere.example.org"]
    lines = [f"{address} {' '.join(ours)}", "203.0.113.7 far.example.org"]
    if options.other:
        lines.append(f"{options.other} other.example.org")
    hosts.write_text(before + "\n" + "\n".join(lines) + "\n")
    server = None
    try:
        authority = Authority(options.tools.resolve(), folder, address)
        server = Plain(folder, options.plain.resolve()) if options.plain else Service(folder)
        visitor = Visitor(authority, address)
        first_steps(server, authority, visitor, options.other)
        backup = a_long_life(server, authority, visitor)
        from_another_computer(server, visitor, backup)
        the_certificate_of_the_institution(server, authority, visitor)
        authority.trust()
        in_the_browser(server, visitor, options.files)
        behind_a_web_server(server, visitor)
    except BaseException:
        if server:
            print(server.log())
        print("-- who holds the two ports", flush=True)
        subprocess.run("ss -tnap '( sport = :80 or sport = :443 )'", shell=True)
        for log in folder.glob("*.log"):
            print(f"-- {log.name}\n{log.read_text()[-3000:]}")
        raise
    finally:
        hosts.write_text(before)
        if server:
            server.stop()
    say("Everything happened as promised")


if __name__ == "__main__":
    main()
