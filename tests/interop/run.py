"""Has programs written by others read the made-up catalogue of the tests.

    cargo build -p silene-server --example demo
    pip install -r tests/interop/requirements.txt
    go install github.com/miku/metha/cmd/metha-sync@v0.7.5  # and metha-cat
    python tests/interop/run.py target/debug/examples/demo

Sickle and metha take everything by OAI-PMH, iiif-prezi3 reads the
manifests, openapi-spec-validator the description of the API and the answers.
cromulent, the library of the Linked Art community, reads each Linked Art
document and writes it again; PyLD and rdflib turn it, and the CIDOC CRM, into
statements, held against the table of the CIDOC CRM that cromulent carries.
"""

import collections
import csv
import json
import pathlib
import re
import subprocess
import sys
import tempfile
import time
import urllib.request

import cromulent
import iiif_prezi3
import rdflib
import rdflib.compare
from cromulent.model import DataError, factory
from cromulent.reader import Reader
from openapi_schema_validator import OAS31Validator
from openapi_spec_validator import validate
from pyld import jsonld
from referencing import Registry, Resource
from referencing.jsonschema import DRAFT202012
from sickle import Sickle

MORE = 950
GONE = 50


def get(url, accept="application/json"):
    request = urllib.request.Request(url, headers={"Accept": accept})
    with urllib.request.urlopen(request, timeout=60) as answer:
        return answer.read()


def published(base):
    """The names of all records, by the pages of the API."""
    found, url = [], f"{base}/v1/search?page_size=100"
    while url:
        answer = json.loads(get(url))
        found += [r["id"] for r in answer["items"]]
        url = answer["links"].get("next")
    assert len(set(found)) == len(found) == answer["total"]
    return found


def sickle(base, records):
    client = Sickle(f"{base}/oai", timeout=60)
    identity = client.Identify()
    print("Identify:", identity.repositoryName, identity.deletedRecord, identity.granularity)
    formats = [f.metadataPrefix for f in client.ListMetadataFormats()]
    everything = None
    for prefix in formats:
        alive, gone = {}, set()
        for record in client.ListRecords(metadataPrefix=prefix, ignore_deleted=False):
            name = record.header.identifier
            assert name not in alive and name not in gone, f"{name} given twice"
            if record.deleted:
                gone.add(name)
            else:
                alive[name] = record
                assert len(record.xml.find("{*}metadata")) == 1, name
        heads = client.ListIdentifiers(metadataPrefix=prefix, ignore_deleted=False)
        assert {h.identifier for h in heads} == set(alive) | gone, prefix
        print(f"Sickle, {prefix}: {len(alive)} records, {len(gone)} deleted")
        if prefix == "oai_dc":
            assert len(alive) == len(records) and len(gone) == GONE
            everything = set(alive)
            sample = list(alive)[:: max(1, len(alive) // 25)]
        for name in [n for n in sample if n in alive]:
            one = client.GetRecord(identifier=name, metadataPrefix=prefix)
            assert one.header.identifier == name
    for group in client.ListSets():
        inside = client.ListRecords(metadataPrefix="oai_dc", set=group.setSpec, ignore_deleted=True)
        names = {r.header.identifier for r in inside}
        assert names and names <= everything, group.setSpec
        print(f"Sickle, set {group.setSpec}: {len(names)} records")
    # What changed since the latest date is still given, dates being inclusive.
    dates = [h.datestamp for h in client.ListIdentifiers(metadataPrefix="oai_dc")]
    since = client.ListIdentifiers(**{"metadataPrefix": "oai_dc", "from": max(dates)})
    assert len(list(since)) == dates.count(max(dates))


def metha(base, records):
    for prefix, count in (("oai_dc", len(records)), ("lido", None), ("ead", None)):
        with tempfile.TemporaryDirectory() as folder:
            options = ["--base-dir", folder, "--format", prefix, f"{base}/oai"]
            subprocess.run(["metha-sync", "-q", *options], check=True)
            taken = subprocess.run(["metha-cat", *options], check=True, stdout=subprocess.PIPE)
        found = set(re.findall(rb"<identifier>(oai:[^<]+)</identifier>", taken.stdout))
        assert found and count in (None, len(found)), prefix
        print(f"metha, {prefix}: {len(found)} records")


def manifests(base, records):
    read = 0
    for name in records:
        formats = json.loads(get(f"{base}/v1/records/{name}"))["links"]["formats"]
        url = formats.get("manifest.json")
        if url:
            manifest = iiif_prezi3.Manifest.model_validate_json(get(url))
            assert manifest.items and str(manifest.id) == url
            read += 1
    assert read, "no manifest was tried"
    print(f"iiif-prezi3: {read} manifests")


def openapi(base, records):
    description = json.loads(get(f"{base}/v1/openapi.json"))
    validate(description)
    root = Resource.from_contents(description, default_specification=DRAFT202012)
    registry = Registry().with_resource("urn:api", root)
    tried = 0

    def check(route, url):
        nonlocal tried
        answers = description["paths"][route]["get"]["responses"]["200"]
        path = [route, "get", "responses", "200", "content", "application/json", "schema"]
        assert "application/json" in answers["content"], route
        pointer = "/".join(p.replace("~", "~0").replace("/", "~1") for p in path)
        schema = {"$ref": f"urn:api#/paths/{pointer}"}
        OAS31Validator(schema, registry=registry).validate(json.loads(get(base + url)))
        tried += 1

    check("/v1/search", "/v1/search?q=port")
    check("/v1/search", "/v1/search?q=zzzz&include=record")
    check("/v1/facets", "/v1/facets")
    check("/v1/suggest", "/v1/suggest?q=po")
    check("/v1/collections", "/v1/collections")
    for name in [n for n in records if not n.startswith("lot")]:
        check("/v1/records/{id}", f"/v1/records/{name}")
    print(f"openapi-spec-validator: the description, and {tried} answers")


CARRIED = pathlib.Path(cromulent.__file__).parent / "data"
CRM = "http://www.cidoc-crm.org/cidoc-crm/"


def crm_table():
    """The classes and properties of the CIDOC CRM: parents, domain, range."""
    with open(CARRIED / "crm_vocab.tsv", encoding="utf-8", newline="") as file:
        rows = csv.DictReader(file, delimiter="\t", quoting=csv.QUOTE_NONE)
        return {r["term"]: r for r in rows}


def ancestors(table, name):
    found, waiting = set(), [name]
    while waiting:
        name = waiting.pop()
        if name in table and name not in found:
            found.add(name)
            waiting += (table[name]["subPropertyOf"] or "").split("|")
    return found


def faults(table, graph):
    """What the statements say against the CIDOC CRM. Only its own terms are
    looked at: Linked Art adds a few, which are in no table."""

    def kinds(node):
        return [str(k) for k in graph.objects(node, rdflib.RDF.type)]

    found = set()
    for subject, link, value in graph:
        if link == rdflib.RDF.type:
            if value.startswith(CRM) and value.removeprefix(CRM) not in table:
                found.add(f"no class {value}")
        if not link.startswith(CRM):
            continue
        row = table.get(link.removeprefix(CRM))
        if row is None:
            found.add(f"no property {link}")
            continue
        for node, side in ((subject, "domain"), (value, "range")):
            # The others are plain values, such as a date or a text.
            if row[side] not in table:
                continue
            of = kinds(node)
            if of and not all(k.startswith(CRM) for k in of):
                continue
            if not any(row[side] in ancestors(table, k.removeprefix(CRM)) for k in of):
                found.add(f"{link}: {side} {of}, not {row[side]}")
    return found


def said(value, path=()):
    """Everything a Linked Art document says, but its types: cromulent gives
    those of the Getty its own names."""
    if isinstance(value, dict):
        for key, inside in value.items():
            if key not in ("@context", "classified_as"):
                yield from said(inside, (*path, key))
    elif isinstance(value, list):
        for inside in value:
            yield from said(inside, path)
    else:
        yield path, value


def linked_data(base, records):
    table = crm_table()
    context = json.loads((CARRIED / "linked-art.json").read_text(encoding="utf-8"))
    answer = {"contentType": "application/ld+json", "contextUrl": None, "document": context}
    jsonld.set_document_loader(lambda url, _: {**answer, "documentUrl": url})
    read, cited = collections.Counter(), set()

    def reads(address):
        document = json.loads(get(address, "application/ld+json"))
        # Of the interface of Linked Art, not of its model.
        document.pop("_links", None)
        again = json.loads(factory.toString(Reader().read(json.dumps(document)), compact=False))
        assert collections.Counter(said(again)) == collections.Counter(said(document)), address
        return document

    def statements(document):
        lines = jsonld.to_rdf(document, {"format": "application/n-quads"})
        return rdflib.Graph().parse(data=lines, format="nt")

    for name in records:
        formats = json.loads(get(f"{base}/v1/records/{name}"))["links"]["formats"]
        if "jsonld" not in formats:
            continue
        document = reads(formats["jsonld"])
        cited.update(re.findall(f"{base}/entities/[^\"]+", json.dumps(document)))
        turtle = rdflib.Graph().parse(data=get(formats["ttl"]), format="turtle")
        lines = rdflib.Graph().parse(data=get(formats["nt"]), format="nt")
        assert rdflib.compare.isomorphic(turtle, lines), name
        art = statements(document)
        for graph in (art, turtle):
            assert not faults(table, graph), (name, faults(table, graph))
        read.update(documents=1, art=len(art), crm=len(turtle))
    for address in cited:
        assert not faults(table, statements(reads(address))), address
    assert read["documents"] and cited, "no document was tried"

    # They do refuse what is wrong.
    try:
        Reader().read(json.dumps({**document, "made_by": "someone"}))
        raise AssertionError("an unknown property passes")
    except DataError:
        pass
    thing = next(turtle.subjects(rdflib.RDF.type))
    for link in ("P999_is_like", "P4_has_time-span"):
        turtle.set((thing, rdflib.URIRef(CRM + link), thing))
        assert faults(table, turtle), link
        turtle.remove((thing, rdflib.URIRef(CRM + link), None))
    print(f"cromulent: {read['documents']} Linked Art documents, {read['art']} statements")
    print(f"cromulent: {len(cited)} people, places and terms they cite")
    print(f"rdflib: {read['documents']} CIDOC CRM documents, {read['crm']} statements")


def main(demo):
    server = subprocess.Popen([demo, "0", str(MORE)], stdout=subprocess.PIPE, text=True)
    try:
        base = server.stdout.readline().strip()
        records = published(base)
        assert len(records) > MORE
        # No two changes of the catalogue share a second: the demonstration,
        # which makes several at once, dates the last ones a little ahead.
        time.sleep(15)
        for trial in (sickle, metha, manifests, openapi, linked_data):
            trial(base, records)
    finally:
        server.kill()


main(sys.argv[1])
