"""Fills a fresh PMB through its own forms, as a librarian does in a browser:
pmb.py ADDRESS DATABASE IMPORT_FOLDER, prints the address of its OAI source.
Then "pmb.py ADDRESS DATABASE later" makes the changes of later.sh."""

import html
import os
import pathlib
import re
import sys
import urllib.parse
import urllib.request
from html.parser import HTMLParser
from http.cookiejar import CookieJar

BASE, DATABASE, IMPORTS = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3])
SHOWN = "1"  # "Sans statut particulier", made by the installer.
STATUS_FIELD = "f_31"
OAI = "3"
BROWSER = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(CookieJar()))


class Forms(HTMLParser):
    """The forms of a page, with what a browser would send."""

    def __init__(self, page):
        super().__init__()
        self.all, self.select, self.area = [], None, None
        self.feed(page)

    def handle_starttag(self, tag, attrs):
        a = {k: v or "" for k, v in attrs}
        if tag == "form":
            self.all.append({"name": a.get("name"), "action": a.get("action", ""), "fields": [], "files": [],
                             "parts": "multipart" in a.get("enctype", "")})
        elif not self.all:
            return
        form = self.all[-1]
        name, kind = a.get("name"), a.get("type", "text").lower()
        if tag == "option" and self.select:
            self.select[2].append((a.get("value", ""), "selected" in a))
        elif not name or "disabled" in a:
            return
        elif tag == "select":
            self.select = (name, "multiple" in a, [])
        elif tag == "textarea":
            self.area = [name, ""]
        elif tag == "input" and kind == "file":
            form["files"].append(name)
        elif tag == "input" and kind not in ("submit", "button", "image", "reset"):
            ticked = kind in ("checkbox", "radio")
            if not ticked or "checked" in a:
                form["fields"].append((name, a.get("value", "on" if ticked else "")))

    def handle_data(self, data):
        if self.area:
            self.area[1] += data

    def handle_endtag(self, tag):
        if tag == "select" and self.select:
            name, several, options = self.select
            chosen = [v for v, selected in options if selected]
            if not chosen and not several and options:
                chosen = [options[0][0]]
            self.all[-1]["fields"] += [(name, v) for v in chosen]
            self.select = None
        elif tag == "textarea" and self.area:
            self.all[-1]["fields"].append(tuple(self.area))
            self.area = None


def ask(path, fields=None, files=None):
    data, headers = None, {}
    if files is not None:
        mark = "----silene-q"
        text = [f'--{mark}\r\nContent-Disposition: form-data; name="{k}"\r\n\r\n{v}\r\n' for k, v in fields]
        text += [f'--{mark}\r\nContent-Disposition: form-data; name="{k}"; filename=""\r\n\r\n\r\n' for k in files]
        data = ("".join(text) + f"--{mark}--\r\n").encode()
        headers["Content-Type"] = f"multipart/form-data; boundary={mark}"
    elif fields:
        data = urllib.parse.urlencode(fields).encode()
    url = urllib.parse.urljoin(BASE, html.unescape(path))
    with BROWSER.open(urllib.request.Request(url, data, headers), timeout=300) as answer:
        return answer.read().decode("utf-8", "replace")


def form(page, wanted):
    found = [f for f in Forms(page).all if wanted(f)]
    if not found:
        text = re.sub(r"\s+", " ", re.sub(r"<[^>]+>", " ", page))
        sys.exit(f"pmb.py: a form is missing: {text[-500:]}")
    return found[0]


def send(f, under="", **values):
    """Sends a form with other values; None takes a field out."""
    fields = [(k, v) for k, v in f["fields"] if k not in values]
    for name, value in values.items():
        for one in value if isinstance(value, list) else [value]:
            if one is not None:
                fields.append((name, one))
    action = urllib.parse.urljoin(under, html.unescape(f["action"]))
    return ask(action, fields, f["files"] if f["parts"] else None)


def marc(number, title):
    """One UNIMARC record."""
    fields = [
        ("001", f"q{number}"),
        ("100", f"  \x1fa20260101d190{number}    m  y0frey50      ba"),
        ("101", "0 \x1fafre"),
        ("200", f"1 \x1fa{title}\x1ffAnne Martin{number}"),
        ("210", f"  \x1faParis\x1fcQ\x1fd190{number}"),
        ("700", f" 1\x1faMartin{number}\x1fbAnne\x1f4070"),
    ]
    listed, body = "", b""
    for tag, value in fields:
        value = value.encode() + b"\x1e"
        listed += f"{tag}{len(value):04}{len(body):05}"
        body += value
    start = 24 + len(listed) + 1
    size = start + len(body) + 1
    return f"{size:05}nam0 22{start:05}   450 {listed}\x1e".encode() + body + b"\x1d"


def load(records, status):
    file = IMPORTS / f"unimarc_{DATABASE}.fic"
    file.write_bytes(b"".join(records))
    path, fields = "admin/import/iimport_expl.php", {
        "categ": "import", "sub": "import", "action": "preload", "func_import": "func_pmb.inc",
        "encodage_fic_source": "utf8", "isbn_mandatory": "0", "isbn_dedoublonnage": "0", "statutnot": status,
        "link_generate": "0", "import_force_notice_is_new": "0", "authorities_notices": "0",
        "import_notice_existing_replace": "0"}
    fields = list(fields.items())
    for _ in range(50):
        page = ask(path, fields)
        # PMB goes on by forms that its pages send themselves.
        following = re.search(r"document\.(\w+)\.submit\(\)", page)
        if not following:
            return
        f = form(page, lambda f: f["name"] == following[1])
        path, fields = urllib.parse.urljoin("admin/import/", html.unescape(f["action"])), f["fields"]


def number(page, label):
    """The number in the link of a list's line."""
    for found in re.finditer(r"id=(\d+)[^>]*>(?:\s*<[^>]+>)*\s*([^<]+)", page):
        if html.unescape(found[2]).strip() == label:
            return found[1]
    sys.exit(f"pmb.py: {label!r} was not made")


ask("main.php", [("database", DATABASE), ("user", "admin"), ("password", "admin"), ("ret_url", "")])
if "later" in sys.argv:
    def edit(notice, **values):
        page = ask(f"catalog.php?categ=modif&id={notice}")
        send(form(page, lambda f: "f_tit1" in dict(f["fields"])), "catalog.php", **values)

    edit(1, f_tit1=os.environ["CHANGED"])
    edit(2, form_notice_statut=number(ask("admin.php?categ=notices&sub=statut"), "Reserve Q"))
    ask("catalog.php?categ=delete&id=3")
    sys.exit()
step, before = "lancement", None
while step != before:
    page = ask(f"admin/misc/alter.php?categ=alter&sub=&action={step}")
    steps = re.findall(r"action=([^\"&'\s]+)[\"']", page)
    before, step = step, steps[-1] if steps else step
ask("main.php")

page = ask("admin.php?categ=notices&sub=statut&action=add")
send(form(page, lambda f: f["name"] == "statutform"), form_gestion_libelle="Reserve Q", form_opac_libelle="",
     form_visible_gestion="1", form_visible_opac=None, form_visu_expl=None, form_explnum_visu=None,
     form_visu_abon=None, form_expl_visu_abon=None, form_class_html="statutnot4")
hidden = number(ask("admin.php?categ=notices&sub=statut"), "Reserve Q")
titles = [os.environ[name] for name in ("ONE", "TWO", "THREE", "CANARY")]
load([marc(n, title) for n, title in enumerate(titles[:3], 1)], SHOWN)
load([marc(4, titles[3])], hidden)

# The set to publish: the search "status = shown", given to a set.
SETS = "admin.php?categ=connecteurs&sub=out_sets"
page = ask(f"{SETS}&action=add")
send(form(page, lambda f: "set_caption" in dict(f["fields"])), set_caption="Public Q", set_type="2")
public = number(ask(SETS), "Public Q")
page = ask("catalog.php?categ=search&mode=6", [("search[]", STATUS_FIELD), ("add_field", STATUS_FIELD)])
page = ask("catalog.php?categ=search&mode=6&sub=launch",
           [f for f in form(page, lambda f: f["name"] == "search_form")["fields"]
            if f[0] not in ("launch_search", "page", f"field_0_{STATUS_FIELD}[]")]
           + [(f"field_0_{STATUS_FIELD}[]", SHOWN), ("launch_search", "1"), ("id_connector_set", public), ("page", "0")])
page = send(form(page, lambda f: f["name"] == "export_to_outset"))
send(form(page, lambda f: "import_notice_search_into_set_do" in f["action"]), set_id=public)
ask(f"{SETS}&action=manual_update&id={public}")

OUT = f"admin.php?categ=connecteurs&sub=out&connector_id={OAI}"
page = ask(f"{OUT}&action=source_add")
new = form(page, lambda f: "repo_name" in dict(f["fields"]))
names = {k: "Entrepot Q" for k, _ in new["fields"] if k in ("source_name", "name")}
send(new, repo_name="Q", admin_email="q@example.org", repositoryIdentifier="q.example.org", chunksize="2",
     deletion_management="2", header_datestamp="update_date", include_items=None, **{"included_sets[]": [public]},
     **names)
source = re.findall(r"source_id=(\d+)", ask("admin.php?categ=connecteurs&sub=out"))
if not source:
    sys.exit("pmb.py: the OAI source was not made")
print(f"{BASE}ws/connector_out.php?source_id={source[-1]}")
