"""Has programs written by others read the made-up catalogue of the tests.

    cargo build -p silene-server --example demo
    pip install -r tests/interop/requirements.txt
    go install github.com/miku/metha/cmd/metha-sync@v0.7.5  # and metha-cat
    python tests/interop/run.py target/debug/examples/demo

Sickle and metha take everything by OAI-PMH, iiif-prezi3 reads the
manifests, openapi-spec-validator the description of the API and the answers.
"""

import json
import re
import subprocess
import sys
import tempfile
import time
import urllib.request

import iiif_prezi3
from openapi_schema_validator import OAS31Validator
from openapi_spec_validator import validate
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


def main(demo):
    server = subprocess.Popen([demo, "0", str(MORE)], stdout=subprocess.PIPE, text=True)
    try:
        base = server.stdout.readline().strip()
        records = published(base)
        assert len(records) > MORE
        # No two changes of the catalogue share a second: the demonstration,
        # which makes several at once, dates the last ones a little ahead.
        time.sleep(15)
        for trial in (sickle, metha, manifests, openapi):
            trial(base, records)
    finally:
        server.kill()


main(sys.argv[1])
