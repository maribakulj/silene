"""Fills a fresh ArchivesSpace through its own interface: archivesspace.py
ADDRESS. Then "archivesspace.py ADDRESS later" makes the changes of later.sh."""

import json
import os
import sys
import urllib.parse
import urllib.request

BASE, CANARY = sys.argv[1], os.environ["CANARY"]
ASK = urllib.request.build_opener(urllib.request.ProxyHandler({}))
session = {}


def post(path, body, method="POST"):
    request = urllib.request.Request(BASE + path, body, {"Content-Type": "application/json", **session}, method=method)
    try:
        with ASK.open(request, timeout=60) as answer:
            return json.load(answer)
    except urllib.error.HTTPError as error:
        sys.exit(f"{path}: {error.read().decode()[:800]}")


def make(path, **values):
    return post(path, json.dumps(values).encode())["uri"]


login = urllib.request.Request(f"{BASE}/users/admin/login", urllib.parse.urlencode({"password": "admin"}).encode())
session["X-ArchivesSpace-Session"] = json.load(ASK.open(login, timeout=60))["session"]


def note(text, publish, kind="scopecontent"):
    return {"jsonmodel_type": "note_multipart", "type": kind, "publish": publish,
            "subnotes": [{"jsonmodel_type": "note_text", "content": text, "publish": publish}]}


if "later" in sys.argv:
    first = "/repositories/2/resources/"
    one, two = (post(first + n, None, "GET") for n in "12")
    make(first + "1", **{**one, "title": os.environ["CHANGED"]})
    make(first + "2", **{**two, "publish": False})
    post(first + "3", None, "DELETE")
    sys.exit()

repository = make("/repositories", repo_code="Q", name="Archives Q", publish=True)
for n, (title, publish) in enumerate([(os.environ["ONE"], True), (os.environ["TWO"], True),
                                      (os.environ["THREE"], True), (CANARY, False)], 1):
    person = make("/agents/people", publish=publish, names=[
        {"primary_name": f"Martin{n}", "rest_of_name": "Anne", "name_order": "inverted", "source": "local",
         "sort_name_auto_generate": True}])
    resource = make(f"{repository}/resources", title=title, id_0=f"Q.{n}", level="fonds", publish=publish,
                    finding_aid_language="fre", finding_aid_script="Latn",
                    lang_materials=[{"language_and_script": {"language": "fre", "script": "Latn"}}],
                    dates=[{"date_type": "single", "label": "creation", "begin": f"190{n}"}],
                    linked_agents=[{"role": "creator", "ref": person}],
                    extents=[{"portion": "whole", "number": "1", "extent_type": "linear_feet"}],
                    notes=[note("Lettres et photographies.", publish), note(f"Droits Q.{n}", publish, "userestrict"),
                           note(f"{CANARY} note", False)])
    if n == 1:
        make(f"{repository}/archival_objects", title=f"{CANARY} part", level="file", publish=False,
             resource={"ref": resource})
