"""Fetches French records that already carry the identifiers of their people
and subjects, to measure the links that Silene proposes with IdRef.

    python3 -I tools/authorities/fetch.py <dir>

Makes <dir>/sudoc and <dir>/bnf. Records of the Sudoc (Abes) and of the
catalogue général of the Bibliothèque nationale de France, both under the
Licence Ouverte (Etalab), and what IdRef (Abes, same licence) says is the same
as an entry of the BnF. Fetched for the measure, never committed. One request
a second. A service that refuses is named, and its folder is not made.
"""
import json, os, re, socket, sys, time, urllib.error, urllib.parse, urllib.request

# Chosen before any answer was seen. To change them is to change the sample.
WORDS = ["voyage", "gravure", "chanson", "cathedrale", "peintre"]
EACH = 60
SUDOC = "https://www.sudoc.abes.fr/cbs/sru/"
BNF = "https://catalogue.bnf.fr/api/SRU"
IDREF = "https://www.idref.fr/Sru/Solr"


class Away(Exception):
    """The service does not let this machine in, or is down."""


def get(address, **query):
    url = address + "?" + urllib.parse.urlencode(query)
    request = urllib.request.Request(url, headers={"User-Agent": "Silene/0.1"})
    for last in (False, True):
        time.sleep(1)
        try:
            with urllib.request.urlopen(request, timeout=60) as r:
                data = r.read(50_000_000)
            if data.lstrip()[:15].lower().startswith((b"<!doctype html", b"<html")):
                raise Away("a web page instead of an answer")
            return data
        except urllib.error.HTTPError as e:
            if e.code in (401, 403, 429) or e.code >= 500:
                raise Away(f"HTTP {e.code}")
            raise
        except (urllib.error.URLError, socket.timeout, ConnectionError) as e:
            if last:
                raise Away(str(getattr(e, "reason", e)))
            time.sleep(5)


def records(folder, address, **query):
    pages = []
    for word in WORDS:
        page = get(address, operation="searchRetrieve", maximumRecords=EACH,
                   **{k: v.format(word) for k, v in query.items()})
        if b"searchRetrieveResponse" not in page:
            sys.exit(f"{address}: not understood: {page[:300]!r}")
        pages.append(page)
    os.makedirs(folder)
    for word, page in zip(WORDS, pages):
        with open(os.path.join(folder, word + ".marc.xml"), "wb") as f:
            f.write(page)
    return b"".join(pages).decode("utf-8", "replace")


def ark(number):
    """The NOID check character, as in silene_formats::marc::unimarc."""
    letters = "0123456789bcdfghjkmnpqrstvwxz"
    name = "cb" + number
    total = sum(i * max(letters.find(c), 0) for i, c in enumerate(name, 1))
    return "ark:/12148/" + name + letters[total % len(letters)]


def same(folder, marc):
    """What IdRef says is the same as the BnF's entries. An entry of the BnF
    that two of IdRef's claim proves nothing, and is left out."""
    fields = re.findall(r'tag="(?:6|7)\d\d".*?</(?:\w+:)?datafield>', marc, re.S)
    numbers = sorted({n for f in fields for n in re.findall(r'code="3">(\d{8})<', f)})
    claimed = {}
    for i in range(0, len(numbers), 40):
        arks = [ark(n) for n in numbers[i:i + 40]]
        asked = " OR ".join(f'"http://catalogue.bnf.fr/{a}"' for a in arks)
        docs = json.loads(get(IDREF, q=f"idsext_s:({asked})", fl="ppn_z,idsext_s",
                              rows=200, wt="json"))["response"]["docs"]
        for doc in docs:
            for a in arks:
                if any(value.endswith(a) for value in doc["idsext_s"]):
                    claimed.setdefault(a, set()).add(doc["ppn_z"])
    kept = {a: ppns.pop() for a, ppns in claimed.items() if len(ppns) == 1}
    with open(os.path.join(folder, "same.tsv"), "w") as f:
        for a, ppn in sorted(kept.items()):
            f.write(f"http://data.bnf.fr/{a}\thttp://www.idref.fr/{ppn}/id\n")
    print(f"BnF: {len(numbers)} entries cited, {len(kept)} with one entry of IdRef, "
          f"{len(claimed) - len(kept)} with several", flush=True)


def attempt(name, work):
    try:
        return work()
    except Away as e:
        print(f"::warning title=Authorities::{name}: NOT REACHABLE ({e}). "
              "Nothing is measured there, nothing is proven.", flush=True)


if __name__ == "__main__":
    assert ark("11907966").endswith("z") and ark("11888092").endswith("r")
    root = sys.argv[1]
    attempt("Sudoc", lambda: records(os.path.join(root, "sudoc"), SUDOC, version="1.1",
                                     recordSchema="unimarc", query="mti={}"))
    bnf = os.path.join(root, "bnf")
    marc = attempt("BnF", lambda: records(bnf, BNF, version="1.2",
                                          recordSchema="unimarcXchange", query='bib.title all "{}"'))
    if marc:
        attempt("IdRef", lambda: same(bnf, marc))
