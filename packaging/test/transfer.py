#!/usr/bin/env python3
"""transfer.py <silene> <file.zip>: on any system, publishes a small catalogue
through the pages, a table and a folder of photographs, and writes the file
that moves it to a server. online.py opens it there."""

import html
import http.client
import json
import os
import re
import subprocess
import sys
import tempfile
import time
import urllib.parse
import zipfile
from pathlib import Path

ROWS = 20
# One row in ten is not public.
PUBLIC_ROWS = 18
PUBLIC = PUBLIC_ROWS + 6
PHOTOGRAPHS = Path(__file__).resolve().parents[2] / "tests/e2e/fixtures/photographies"
COLUMNS = {
    "column:Number": "inventory",
    "column:Title": "title",
    "column:Insurance": "insurance",
    "who:Public": "yes",
    "column:Public": "ignore",
    "public_value:Public": "yes",
}


class Desk:
    """The private pages, used without a browser."""

    def __init__(self, link):
        address = urllib.parse.urlsplit(link)
        self.host = address.netloc
        answer, _ = self.ask("GET", f"{address.path}?{address.query}")
        self.cookie = answer.headers["Set-Cookie"].split(";")[0]

    def ask(self, method, path, body=None, kind="application/x-www-form-urlencoded"):
        headers = {"Content-Type": kind} if body else {}
        if hasattr(self, "cookie"):
            headers["Cookie"] = self.cookie
        link = http.client.HTTPConnection(self.host, timeout=120)
        link.request(method, path, body, headers)
        answer = link.getresponse()
        text = answer.read().decode("utf-8", "replace")
        link.close()
        return answer, text

    def page(self, path):
        answer, text = self.ask("GET", path)
        # Silene is looking at the source.
        end = time.monotonic() + 120
        while answer.status == 200 and re.fullmatch("/admin/s/[^/]+", path):
            assert time.monotonic() < end, html.unescape(text)
            time.sleep(0.5)
            answer, text = self.ask("GET", path)
        if answer.status == 303:
            return self.page(answer.headers["Location"])
        assert answer.status == 200, (path, answer.status, text)
        return path, html.unescape(text)

    def proof(self):
        return re.search('name="proof" value="([^"]+)"', self.page("/admin/language")[1])[1]

    def send(self, path, *fields, **more):
        """Returns the page it leads to."""
        fields = [("proof", self.proof()), *fields, *more.items()]
        answer, text = self.ask("POST", path, urllib.parse.urlencode(fields))
        return self.follow(path, answer, text)

    def publish(self, source, preview):
        seen = re.search('name="seen" value="([^"]+)"', preview)[1]
        return self.send(f"{source}/publish", seen=seen)

    def upload(self, path, name, content):
        return self.send_parts(path, f'name="file"; filename="{name}"', content)

    def send_parts(self, path, about, content):
        body = b""
        for head, value in (('name="proof"', self.proof().encode()), (about, content)):
            body += f"--cut\r\nContent-Disposition: form-data; {head}\r\n\r\n".encode()
            body += value + b"\r\n"
        answer, text = self.ask("POST", path, body + b"--cut--\r\n", "multipart/form-data; boundary=cut")
        return self.follow(path, answer, text)

    def follow(self, path, answer, text):
        if answer.status == 200:
            return path, html.unescape(text)
        assert answer.status == 303, (path, answer.status, text)
        return self.page(answer.headers["Location"])

    def found(self, words=""):
        answer, text = self.ask("GET", "/v1/search?" + urllib.parse.urlencode({"q": words}))
        # Nothing is public before the first reading has ended.
        return json.loads(text) if answer.status == 200 else {"total": 0}

    def total(self):
        return self.found()["total"]


def table():
    lines = ["Number;Title;Insurance;Public"]
    for n in range(1, ROWS + 1):
        lines.append(f"1990.{n};Théière {n};CANARY-{n};{'no' if n % 10 == 0 else 'yes'}")
    return "\n".join(lines).encode()


def publish(desk):
    desk.send("/admin/language", language="en")
    at, _ = desk.upload("/admin/new", "Objets du musée (1).csv", table())
    source = at.rpartition("/")[0]
    at, page = desk.send(f"{source}/trade", trade="museum")
    assert at.endswith("/columns"), (at, page)
    at, page = desk.send(at, *COLUMNS.items())
    assert at.endswith("/fields"), page
    desk.send(f"{source}/fields", ("field", "titles"), ("field", "identifiers"))
    at, page = desk.send(f"{source}/reach", site="Museum", reach="computer")
    assert at.endswith("/preview"), page
    at, page = desk.publish(source, page)
    assert at.endswith(("/progress", "/done")), page

    at, page = desk.send_parts("/admin/new", 'name="typed"', str(PHOTOGRAPHS).encode())
    source = at.rpartition("/")[0]
    for _ in range(6):
        step = at.rpartition("/")[2]
        print(f"   {step}")
        if step == "trade":
            at, page = desk.send(at, trade="photo")
        elif step in ("columns", "fields", "collections"):
            # As proposed.
            boxes = re.findall(r'<input type="checkbox"[^>]*>', page)
            chosen = [
                (re.search('name="([^"]+)"', box)[1], re.search('value="([^"]+)"', box)[1])
                for box in boxes
                if " checked" in box
            ]
            if step == "fields":
                chosen.append(("field", "images"))
            at, page = desk.send(at, *chosen)
        elif step == "allowed":
            at, page = desk.send(at, allowed="yes")
        elif step == "preview":
            at, page = desk.publish(source, page)
        elif step in ("progress", "done"):
            return
    raise AssertionError((at, page))


def main():
    program, out = Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve()
    out.parent.mkdir(exist_ok=True)
    data = Path(tempfile.mkdtemp(prefix="silene-elsewhere-"))
    os.environ |= {"SILENE_DATA": str(data), "SILENE_LANGUAGE": "en"}
    # Not on a desktop, Silene reads no other folder.
    os.environ["SILENE_FOLDERS"] = str(PHOTOGRAPHS)

    def silene(*words):
        done = subprocess.run([program, *words], capture_output=True, text=True, encoding="utf-8")
        assert done.returncode == 0, (words, done.stdout, done.stderr)
        return done.stdout.strip()

    running = subprocess.Popen([program, "serve"], stdout=subprocess.DEVNULL)
    try:
        desk = Desk(silene("open", "--print"))
        publish(desk)
        end = time.monotonic() + 60
        while (total := desk.total()) < PUBLIC:
            assert time.monotonic() < end, total
            time.sleep(1)
        silene("backup", str(out), "--pictures")
        with zipfile.ZipFile(out) as archive:
            told = [name for name in archive.namelist() if b"CANARY" in archive.read(name)]
        assert not told, f"insurance values left with {told}"
        print(f"{total} records in {out}, {out.stat().st_size} bytes")
    except BaseException:
        for log in (data / "logs").iterdir():
            print(log.read_text(encoding="utf-8"))
        raise
    finally:
        if running.poll() is None:
            silene("quit")
        running.wait(30)


if __name__ == "__main__":
    main()
