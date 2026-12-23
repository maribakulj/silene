"""Fetches, for the objects of objects.tsv, the LIDO and the Linked Art that the
Yale Center for British Art publishes, into a directory outside the repository.

    python3 -I tools/ycba/fetch.py <dir> [<how many>]

Data Source: Yale Center for British Art, under its Open Data and Data Services
Terms of Use. The data is fetched for the comparison and never committed.
A second run only fetches what is missing.
"""
import json, os, sys, time, urllib.request
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
OAI = ("https://harvester-bl.britishart.yale.edu/oaicatmuseum/OAIHandler"
       "?verb=GetRecord&metadataPrefix=lido&identifier=oai:tms.ycba.yale.edu:")


def get(url):
    for wait in (1, 3, 8, 0):
        try:
            request = urllib.request.Request(url, headers={"User-Agent": "silene-tests/0.1"})
            with urllib.request.urlopen(request, timeout=60) as r:
                return r.read()
        except Exception as e:
            error = e
            time.sleep(wait)
    raise error


def save(path, data):
    with open(path + ".part", "wb") as f:
        f.write(data)
    os.replace(path + ".part", path)


def pair(root, tms, uri):
    where = os.path.join(root, "pairs", tms)
    os.makedirs(where, exist_ok=True)
    lido, art = os.path.join(where, "lido.xml"), os.path.join(where, "la.json")
    try:
        if not os.path.exists(lido):
            save(lido, get(OAI + tms))
        if not os.path.exists(art):
            thing = json.loads(get(uri))
            shown = [json.loads(get(v["id"])) for v in thing.get("shows", []) if v.get("id")]
            save(art, json.dumps({"object": thing, "visual": shown}).encode())
        return 0
    except Exception as e:
        print(tms, "not fetched:", e, flush=True)
        return 1


def people(root):
    """The other identifiers Yale gives for the agents of its productions."""
    path = os.path.join(root, "people.json")
    known = json.load(open(path)) if os.path.exists(path) else {}
    named = set()
    for tms in os.listdir(os.path.join(root, "pairs")):
        art = os.path.join(root, "pairs", tms, "la.json")
        if not os.path.exists(art):
            continue
        made = json.load(open(art))["object"].get("produced_by") or {}
        for node in [made] + made.get("part", []):
            for key in ("carried_out_by", "influenced_by"):
                named |= {a["id"] for a in node.get(key, []) if a.get("id")}

    def one(uri):
        try:
            return uri, [e["id"] for e in json.loads(get(uri)).get("equivalent", []) if e.get("id")]
        except Exception as e:
            print(uri, "not fetched:", e, flush=True)

    with ThreadPoolExecutor(3) as pool:
        known.update(filter(None, pool.map(one, sorted(named - set(known)))))
    save(path, json.dumps(known).encode())
    return len(known)


if __name__ == "__main__":
    root = sys.argv[1]
    objects = [line.rstrip("\n").split("\t") for line in open(os.path.join(HERE, "objects.tsv"))]
    objects = objects[: int(sys.argv[2])] if len(sys.argv) > 2 else objects
    with ThreadPoolExecutor(3) as pool:
        missing = sum(pool.map(lambda o: pair(root, *o), objects))
    print(len(objects) - missing, "pairs,", missing, "missing,", people(root), "people")
