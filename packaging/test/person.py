#!/usr/bin/env python3
"""Do with a package what a person does, on a computer that has never had it.

person.py <kind> <package> <package of the next version> [--update FOLDER]

Kinds: windows, msix, macos, deb, appimage. Installs, opens from the menu,
checks the page and the icon, opens twice, starts at login, quits, comes back,
upgrades, goes back, uninstalls with and without the data. `--update` is a
folder with the packages of the next version, a signed silene-update.json and
the public key: Silene is then also updated from its page.

Standard library only. Stops at the first thing that is not as promised.
"""
import argparse
import html
import http.server
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from http.client import HTTPConnection
from pathlib import Path

HOME = Path.home()
UPDATE_PORT = 8099


def say(text):
    print(f"== {text}", flush=True)


def check(condition, text):
    if not condition:
        raise AssertionError(text)
    print(f"   ok: {text}", flush=True)


def run(*command, ok=True, **options):
    done = subprocess.run(
        [str(part) for part in command],
        stdout=subprocess.PIPE,
        stderr=subprocess.STDOUT,
        text=True,
        encoding="utf-8",
        errors="replace",
        timeout=300,
        **options,
    )
    if ok and done.returncode:
        raise AssertionError(f"{command} -> {done.returncode}\n{done.stdout}")
    return done.stdout


def start(*command):
    """For what leaves a program behind, which would keep our pipe open."""
    subprocess.run(
        [str(part) for part in command],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        check=True,
        timeout=60,
    )


def wait(text, done, limit=60):
    end = time.monotonic() + limit
    while time.monotonic() < end:
        result = done()
        if result:
            check(True, text)
            return result
        time.sleep(0.5)
    raise AssertionError(f"after {limit} s, not true: {text}")


# How each system installs, opens and removes a program.


class System:
    package_updates_itself = True
    # The uninstaller asks what to do with the data. Elsewhere the page does.
    uninstaller_erases = False
    why_no_icon = "the system knows none"
    # Elsewhere the entry stays, and the system ignores it.
    uninstall_forgets_login = False

    def explain(self):
        """What the picture of a failure does not show."""

    def quit_before_upgrade(self):
        """Whether the person has to quit Silene before installing over it."""
        return False


class Windows(System):
    uninstaller_erases = True
    uninstall_forgets_login = True
    folder = Path(os.environ.get("LOCALAPPDATA", "")) / "Programs/Silene"
    program = folder / "silene.exe"
    data = Path(os.environ.get("LOCALAPPDATA", "")) / "Silene"

    def install(self, package):
        run(package, "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART")

    def open(self):
        menu = Path(os.environ["APPDATA"]) / "Microsoft/Windows/Start Menu/Programs/Silene.lnk"
        os.startfile(menu)

    def uninstall(self, erase):
        extra = ["/ERASEDATA"] if erase else []
        run(self.folder / "unins000.exe", "/VERYSILENT", "/SUPPRESSMSGBOXES", *extra)
        wait("the program folder is gone", lambda: not self.folder.exists())

    def processes(self):
        out = run("tasklist", "/FI", "IMAGENAME eq silene.exe", "/FO", "CSV", "/NH")
        return out.count('"silene.exe"')

    def icon(self):
        """Ask the task bar itself where the icon is."""
        import ctypes
        from ctypes import wintypes

        class Identifier(ctypes.Structure):
            _fields_ = [
                ("size", wintypes.DWORD),
                ("window", wintypes.HWND),
                ("id", wintypes.UINT),
                ("guid", ctypes.c_byte * 16),
            ]

        find = ctypes.windll.user32.FindWindowExW
        find.argtypes = [wintypes.HWND, wintypes.HWND, wintypes.LPCWSTR, wintypes.LPCWSTR]
        find.restype = wintypes.HWND
        window = None
        said = []
        while window := find(None, window, "tray_icon_app", None):
            for number in range(5):
                wanted = Identifier(ctypes.sizeof(Identifier), window, number)
                place = wintypes.RECT()
                answer = ctypes.windll.shell32.Shell_NotifyIconGetRect(
                    ctypes.byref(wanted), ctypes.byref(place)
                )
                # 1: it is there, behind the arrow.
                if answer in (0, 1):
                    return f"window {window}, icon {number}, x {place.left} y {place.top}"
                said.append(f"{window}/{number}: {answer & 0xFFFFFFFF:x}")
        self.why_no_icon = said or "no window"
        return None

    def notice(self):
        """The words of the message box on the screen."""
        import ctypes
        from ctypes import wintypes

        user = ctypes.windll.user32
        find = user.FindWindowExW
        find.argtypes = [wintypes.HWND, wintypes.HWND, wintypes.LPCWSTR, wintypes.LPCWSTR]
        find.restype = wintypes.HWND
        user.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
        user.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
        box, words = find(None, None, "#32770", "Silene"), None
        while box and (words := find(box, words, "Static", None)):
            text = ctypes.create_unicode_buffer(2000)
            user.GetWindowTextW(words, text, 2000)
            if text.value:
                self.shot("notice")
                user.PostMessageW(box, 0x10, 0, 0)  # WM_CLOSE
                return text.value
        return None

    def explain(self):
        import ctypes
        from ctypes import wintypes

        user = ctypes.windll.user32
        user.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
        user.GetClassNameW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
        user.IsWindowVisible.argtypes = [wintypes.HWND]

        @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
        def one(window, _):
            name, kind = (ctypes.create_unicode_buffer(200) for _ in range(2))
            user.GetWindowTextW(window, name, 200)
            user.GetClassNameW(window, kind, 200)
            if name.value or kind.value == "#32770":
                shown = "" if user.IsWindowVisible(window) else "hidden"
                print("  ", kind.value, repr(name.value), shown)
            return True

        user.EnumWindows(one, 0)

    def login_command(self):
        import winreg

        key = r"Software\Microsoft\Windows\CurrentVersion\Run"
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as run_key:
            try:
                return winreg.QueryValueEx(run_key, "Silene")[0]
            except FileNotFoundError:
                return None

    def log_in(self):
        subprocess.Popen(self.login_command())

    def screenshot(self, path):
        script = (
            "Add-Type -AssemblyName System.Windows.Forms, System.Drawing;"
            "$b = [Windows.Forms.SystemInformation]::VirtualScreen;"
            "$i = New-Object Drawing.Bitmap $b.Width, $b.Height;"
            "[Drawing.Graphics]::FromImage($i).CopyFromScreen($b.Location, [Drawing.Point]::Empty, $b.Size);"
            f"$i.Save('{path}')"
        )
        run("powershell.exe", "-NoProfile", "-Command", script)


class Msix(Windows):
    package_updates_itself = False
    uninstaller_erases = False
    program = Path(os.environ.get("LOCALAPPDATA", "")) / "Microsoft/WindowsApps/silene.exe"

    def powershell(self, command):
        return run("powershell.exe", "-NoProfile", "-Command", f"$ErrorActionPreference='Stop'; {command}")

    def install(self, package):
        self.powershell(f"Add-AppxPackage -Path '{package}' -ForceApplicationShutdown")
        self.family = self.powershell("(Get-AppxPackage Silene.Development).PackageFamilyName").strip()

    def open(self):
        run("explorer.exe", rf"shell:AppsFolder\{self.family}!Silene", ok=False)

    def uninstall(self, erase):
        self.powershell("Get-AppxPackage Silene.Development | Remove-AppxPackage")

    def login_command(self):
        """What Windows has recorded for the task: 2 is "enabled"."""
        import winreg

        key = (
            r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion"
            rf"\AppModel\SystemAppData\{self.family}\SileneAtLogin"
        )
        try:
            with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as task:
                return winreg.QueryValueEx(task, "State")[0] == 2
        except FileNotFoundError:
            return None

    log_in = None


class Mac(System):
    bundle = Path("/Applications/Silene.app")
    program = bundle / "Contents/MacOS/silene"
    data = HOME / "Library/Application Support/Silene"
    agent = HOME / "Library/LaunchAgents/io.github.maribakulj.silene.plist"

    def quit_before_upgrade(self):
        return True

    def install(self, package):
        volume = Path("/tmp/silene-volume")
        run("hdiutil", "attach", "-nobrowse", "-readonly", "-mountpoint", volume, package)
        check((volume / "Applications").is_symlink(), "the image shows where to drag Silene")
        shutil.rmtree(self.bundle, ignore_errors=True)
        run("ditto", volume / "Silene.app", self.bundle)
        run("hdiutil", "detach", volume)

    def open(self):
        run("open", self.bundle)

    def uninstall(self, erase):
        shutil.rmtree(self.bundle)

    def processes(self):
        return len(run("pgrep", "-x", "silene", ok=False).split())

    def icon(self):
        """Ask the window server for the items of the menu bar."""
        script = Path(__file__).with_name("menubar.swift")
        return run("swift", script).strip()

    @property
    def why_no_icon(self):
        script = Path(__file__).with_name("menubar.swift")
        return "the menu bar holds\n" + run("swift", script, "all")

    def notice(self):
        """Its words belong to the system: only the picture shows them."""
        script = Path(__file__).with_name("menubar.swift")
        if not run("swift", script, "notice").strip():
            return None
        self.shot("notice")
        return "a window"

    def login_command(self):
        return self.agent.read_text() if self.agent.exists() else None

    def log_in(self):
        domain = f"gui/{os.getuid()}"
        run("launchctl", "bootstrap", domain, self.agent)
        self.after_login = lambda: run(
            "launchctl", "bootout", f"{domain}/io.github.maribakulj.silene", ok=False
        )

    def screenshot(self, path):
        run("screencapture", "-x", path)


class Linux(System):
    data = HOME / ".local/share/silene"
    autostart = HOME / ".config/autostart/silene.desktop"
    told = 0

    def processes(self):
        return len(run("pgrep", "-x", "silene", ok=False).split())

    def icon(self):
        items = run(
            *"gdbus call --session --dest org.kde.StatusNotifierWatcher --object-path".split(),
            "/StatusNotifierWatcher",
            *"--method org.freedesktop.DBus.Properties.Get".split(),
            "org.kde.StatusNotifierWatcher",
            "RegisteredStatusNotifierItems",
            ok=False,
        )
        return items.strip() if "StatusNotifierItem" in items else None

    def notice(self):
        """What went to the desktop to be shown; the picture has the rest."""
        everything = Path(os.environ["SILENE_TEST_NOTICES"]).read_text(errors="replace")
        said = everything[self.told :]
        if "http://" not in said:
            return None
        self.told = len(everything)
        time.sleep(3)  # to be drawn
        self.shot("notice")
        return said

    def login_command(self):
        if not self.autostart.exists():
            return None
        return re.search("^Exec=(.*)$", self.autostart.read_text(), re.M)[1]

    def log_in(self):
        start("gio", "launch", self.autostart)

    def screenshot(self, path):
        run("import", "-window", "root", path)


class Deb(Linux):
    package_updates_itself = False
    program = Path("/usr/bin/silene")

    def install(self, package):
        run("sudo", "apt-get", "install", "-y", "--allow-downgrades", package)

    def open(self):
        start("gtk-launch", "io.github.maribakulj.silene")

    def uninstall(self, erase):
        run("sudo", "apt-get", "remove", "-y", "silene")


class AppImage(Linux):
    program = HOME / "Applications/Silene.AppImage"

    def processes(self):
        """The program inside, not the small one that mounts the image."""
        return len(run("pgrep", "-x", "AppRun", ok=False).split())

    def install(self, package):
        self.program.parent.mkdir(exist_ok=True)
        # A person deletes the old file, then puts the new one there.
        self.program.unlink(missing_ok=True)
        shutil.copy(package, self.program)
        self.program.chmod(0o755)

    def open(self):
        subprocess.Popen([self.program], stdout=subprocess.DEVNULL, start_new_session=True)

    def uninstall(self, erase):
        self.program.unlink()


SYSTEMS = {"windows": Windows, "msix": Msix, "macos": Mac, "deb": Deb, "appimage": AppImage}


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *_):
        return None


class Page:
    """The page, as a browser holding the session cookie sees it."""

    def __init__(self, link):
        self.base = link.split("enter?")[0]
        self.link = link
        self.cookie = None

    def request(self, path, form=None, **headers):
        url = urllib.parse.urljoin(self.base, path)
        body = None if form is None else urllib.parse.urlencode(form).encode()
        if self.cookie:
            headers["Cookie"] = self.cookie
        opener = urllib.request.build_opener(NoRedirect, urllib.request.ProxyHandler({}))
        try:
            answer = opener.open(urllib.request.Request(url, body, headers), timeout=60)
        except urllib.error.HTTPError as error:
            answer = error
        return answer.status, answer.headers, answer.read()

    def enter(self):
        status, headers, _ = self.request(self.link)
        check(status == 303 and headers["Location"] == "/admin", "the one-time link opens the page")
        cookie = headers["Set-Cookie"]
        check("HttpOnly" in cookie and "SameSite=Lax" in cookie, "with a protected cookie")
        self.cookie = cookie.split(";")[0]
        return self

    def text(self, path="/admin/maintenance"):
        status, _, body = self.request(path)
        assert status == 200, status
        return html.unescape(body.decode())

    def proof(self):
        return re.search('name="proof" value="([0-9a-f]+)"', self.text())[1]

    def post(self, path, **form):
        """As a form of the page does: with the proof that it comes from it."""
        status, _, body = self.request(path, {"proof": self.proof(), **form})
        assert status in (200, 303), (path, status, body.decode(errors="replace"))
        return body


class Person:
    def __init__(self, system, shots):
        self.system = system
        self.shots = shots
        shots.mkdir(parents=True, exist_ok=True)

    def silene(self, *arguments, ok=True):
        return run(self.system.program, *arguments, ok=ok).strip()

    def log(self):
        files = sorted((self.system.data / "logs").glob("*.log"))
        return "".join(file.read_text(encoding="utf-8") for file in files)

    def shot(self, name):
        try:
            self.system.screenshot(self.shots / f"{name}.png")
        except (AssertionError, OSError, subprocess.SubprocessError) as error:
            print(f"   no screenshot: {error}")

    def answers(self):
        return "http://" in self.silene("status", ok=False)

    def page(self):
        return Page(self.silene("open", "--print")).enter()

    def open(self):
        """From the menu, until the browser of this computer shows the page."""
        before = self.log().count("session opened") if self.system.data.exists() else 0
        self.system.open()
        wait("Silene answers", self.answers)
        wait(
            "the browser of this computer has opened the page",
            lambda: self.log().count("session opened") > before,
            120,
        )

    def quit(self):
        self.silene("quit")
        wait("the program has ended", lambda: self.system.processes() == 0)

    def erase_from_page(self):
        page = self.page()
        status, _, _ = page.request("/admin/erase", {"word": erase_word(page)})
        check(status == 403 and self.system.data.exists(), "another site cannot erase")
        status, _, _ = page.request("/admin/erase", {"proof": page.proof(), "word": "no"})
        check(status == 400 and self.system.data.exists(), "a wrong word erases nothing")
        page.post("/admin/erase", word=erase_word(page))
        wait("the program has ended", lambda: self.system.processes() == 0)
        wait("the data are gone", lambda: not self.system.data.exists(), 10)


def no_browser(person):
    """A computer whose browser does not open: Silene says where to go."""
    say("The browser does not open")
    person.quit()
    system = person.system
    system.shot = person.shot
    folder = Path(tempfile.mkdtemp())
    nothing, asked = "where.exe", folder / "asked"
    if os.name != "nt":
        nothing = folder / "browser"
        nothing.write_text(f'#!/bin/sh\nprintf %s "$1" >"{asked}"\n')
        nothing.chmod(0o755)
    program = subprocess.Popen(
        [system.program],
        env=os.environ | {"SILENE_BROWSER": str(nothing)},
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    if os.name != "nt":
        # Every account of the computer reads the command line of the browser.
        wait("Silene asks for a browser", asked.exists, 60)
        link = asked.read_text()
        theirs = ["sudo", "-n", "-u", "nobody", "curl", "-s", "-o", os.devnull]
        status = run(*theirs, "-w", "%{http_code}", link).strip()
        check(status == "403", f"the link is no use to another account ({status})")
    words = wait("Silene shows how to open its page", system.notice, 120)
    print(f"   {words}")
    if words != "a window":
        address = re.search(r"http://127\.0\.0\.1:\d+/admin", words)[0]
        code = re.search(r"\b[0-9A-Z]{5}(-[0-9A-Z]{5}){3}\b", words)[0]
        page = Page(address.removesuffix("admin") + f"enter?code={code}")
        check(page.request(address)[0] == 401, "the address asks for the code")
        page.enter()
    if os.name != "nt":
        Page(link).enter()
        check(True, "the link still opens the page for the account of Silene")
    person.silene("quit")
    # Ours to bury: until then, Linux counts it.
    program.wait(30)
    wait("the program has ended", lambda: system.processes() == 0)
    if words == "a window":
        # It belongs to the system, which may leave it until it is read.
        print(f"   its message is {'still there' if system.notice() else 'gone too'}")
    else:
        # One that cannot even be started: said as soon as Silene opens.
        program = subprocess.Popen(
            [system.program],
            env=os.environ | {"SILENE_BROWSER": str(folder / "nowhere")},
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        wait("without any browser too", system.notice, 25)
        person.silene("quit")
        program.wait(30)
        wait("the program has ended", lambda: system.processes() == 0)
    shutil.rmtree(folder)


def erase_word(page):
    return "effacer" if 'lang="fr"' in page.text().split(">")[1] else "erase"


def version_of(package):
    return re.search(r"silene-(\d+\.\d+\.\d+)-", package.name)[1]


def first_day(person, package):
    system = person.system
    say(f"Install {package.name}")
    check(not system.data.exists(), "this computer has no data of Silene")
    system.install(package)
    check(person.silene("--version") == f"Silene {version_of(package)}", "the program prints its version")
    print(person.silene("doctor"))

    say("Open it from the menu")
    person.open()
    person.shot("opened")

    say("The page needs the one-time link")
    link = person.silene("open", "--print")
    page = Page(link)
    status, _, body = page.request("/admin/maintenance")
    check(status == 401 and str(system.data) not in html.unescape(body.decode()), "refused without it")
    check(page.request("/admin", Cookie="silene_7453=0")[0] == 401, "refused with a false cookie")
    check(page.request("/admin", Host="example.org")[0] == 421, "refused under another name")
    page.enter()
    check(str(system.data) in page.text(), "the page says where the data are")
    check(Page(link).request(link)[0] == 403, "the link works once")
    check(link.split("code=")[1] not in person.log(), "the code is not in the log")
    host = urllib.parse.urlsplit(page.base)
    check(host.hostname == "127.0.0.1", "Silene listens on this computer")
    others = listening_elsewhere(host.port)
    check(not others, f"and nowhere else {others}")

    say("The icon")
    # GitHub's computers are slow to draw their desktop.
    try:
        icon = wait("the system shows the icon", system.icon, 60)
    except AssertionError:
        person.shot("no-icon")
        say(f"No icon: {system.why_no_icon}")
        raise
    check(icon, "where the system says")
    print(f"   {system.icon()}")
    check(re.search("near the clock|près de l", page.text()), "the page mentions the icon")

    say("Open it a second time")
    person.open()
    check(person.silene("open", "--print").split("enter?")[0] == page.base, "the same Silene answers")
    wait("one program only", lambda: system.processes() == 1)

    say("Choose French, then start at login")
    page.post("/admin/language", language="fr")
    check("Entretien" in page.text(), "the page is in French")
    page.post("/admin/login", on="on")
    check(system.login_command(), f"recorded: {str(system.login_command())[:300]}")
    person.quit()
    if system.log_in:
        system.log_in()
        wait("Silene starts with the session", person.answers)
        wait("one program only", lambda: system.processes() == 1)
        person.quit()
        getattr(system, "after_login", lambda: None)()
    person.open()
    page = person.page()
    check("Entretien" in page.text(), "French was remembered")
    page.post("/admin/login")
    check(not system.login_command(), "no longer starts at login")


def upgrade(person, package):
    say(f"Install {package.name} over it, while it runs")
    if person.system.quit_before_upgrade():
        person.quit()
    person.system.install(package)
    if person.answers():
        person.quit()
    check(person.silene("--version") == f"Silene {version_of(package)}", "the new version is there")
    person.open()
    check("Entretien" in person.page().text(), "the data were kept")
    person.quit()


def update_from_page(person, package, following, folder):
    """`package` is installed again, then updates itself, then goes back."""
    old, new = version_of(package), version_of(following)
    say(f"Update from the page, {old} to {new}")
    person.system.install(package)
    asked = []

    class Files(http.server.SimpleHTTPRequestHandler):
        def __init__(self, *arguments):
            super().__init__(*arguments, directory=str(folder))

        def log_message(self, _, *arguments):
            asked.append(str(arguments[0]))

    server = http.server.ThreadingHTTPServer(("127.0.0.1", UPDATE_PORT), Files)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    key = (folder / "silene-update.pub").read_text().splitlines()[1]
    url = f"http://127.0.0.1:{UPDATE_PORT}/silene-update.json"
    config = person.system.data / "config.toml"
    config.write_text(f'[update]\nurl = "{url}"\nkey = "{key}"\n')

    person.open()
    page = person.page()
    time.sleep(3)
    check(not asked, "nothing was contacted before the person asked")
    page.post("/admin/update/check")
    check(new in page.text() and "/admin/update/install" in page.text(), "the new version is offered")
    check(not any(new in line for line in asked), "and not downloaded yet")
    sessions = person.log().count("session opened")
    page.post("/admin/update/install")

    def version():
        return person.silene("--version", ok=False) if person.system.program.exists() else ""

    wait("the new version is in place", lambda: version() == f"Silene {new}", 180)
    wait("it has started by itself", person.answers, 120)
    wait("and shows its page", lambda: person.log().count("session opened") > sessions, 120)
    person.shot("updated")
    page = person.page()
    check(f"Silene {new}." in page.text(), "the page gives the new version")
    check("Entretien" in page.text(), "the data were kept")
    check(list((person.system.data / "backups").glob("*before-update*")), "after a backup")

    say(f"Go back to {old}")
    page.post("/admin/language", language="en")
    page.post("/admin/update/undo")
    wait("the old version is back", lambda: version() == f"Silene {old}", 120)
    wait("it has started by itself", person.answers, 120)
    page = person.page()
    check(f"Silene {old}." in page.text(), "the page gives the old version")
    check("Entretien" in page.text(), "the data are those of before the update")
    person.quit()
    config.unlink()
    server.shutdown()


def last_day(person, package):
    system = person.system
    say("Uninstall while it runs, keeping the data")
    if system.uninstall_forgets_login:
        person.open()
        person.page().post("/admin/login", on="on")
        check(system.login_command(), "starts at login")
    system.uninstall(erase=False)
    check(not system.program.exists(), "the program is gone")
    check((system.data / "preferences.toml").exists(), "the data are still there")
    if system.uninstall_forgets_login:
        check(not system.login_command(), "nothing starts at login")

    say("Install again, find the data, then erase them")
    system.install(package)
    person.open()
    check("Entretien" in person.page().text(), "the data were found again")
    if system.uninstaller_erases:
        system.uninstall(erase=True)
        check(not system.data.exists(), "the data are gone")
    else:
        person.erase_from_page()
        system.uninstall(erase=False)
    check(not system.program.exists(), "the program is gone")
    check(system.processes() == 0, "nothing runs")


def listening_elsewhere(port):
    """Whether another address of this computer answers on this port."""
    import socket

    found = []
    try:
        addresses = {info[4][0] for info in socket.getaddrinfo(socket.gethostname(), None)}
    except OSError:
        addresses = set()
    for address in addresses - {"127.0.0.1", "::1"}:
        try:
            HTTPConnection(address, port, timeout=2).connect()
            found.append(address)
        except OSError:
            pass
    return found


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("kind", choices=SYSTEMS)
    parser.add_argument("package", type=Path)
    parser.add_argument("following", type=Path)
    parser.add_argument("--update", type=Path)
    parser.add_argument("--shots", type=Path, default=Path("shots"))
    options = parser.parse_args()
    package, following = options.package.resolve(), options.following.resolve()
    person = Person(SYSTEMS[options.kind](), options.shots.resolve())
    try:
        first_day(person, package)
        no_browser(person)
        upgrade(person, following)
        if person.system.package_updates_itself:
            update_from_page(person, package, following, options.update.resolve())
        last_day(person, following)
    except BaseException:
        person.shot("failed")
        person.system.explain()
        if person.system.data.exists():
            print(person.log())
            print(json.dumps([str(path) for path in person.system.data.rglob("*")], indent=1))
        raise
    say("Everything happened as promised")


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    main()
