#!/usr/bin/env python3
"""Describe the packages of a version, for the copies of Silene that ask.

update-manifest.py <version> <folder of the packages> <address of that folder>
                   [--page URL] [--notes-fr TEXT] [--notes-en TEXT]

Writes silene-update.json in the folder. It must then be signed:
minisign -S -s <secret key> -m silene-update.json
"""
import argparse
import hashlib
import json
from pathlib import Path

# The names are those of crates/silene/src/install.rs.
FILES = {
    "windows-x64": "silene-{}-windows-x64.exe",
    "macos-universal": "silene-{}-macos-universal.dmg",
    "linux-x64-appimage": "silene-{}-linux-x64.AppImage",
}

parser = argparse.ArgumentParser()
parser.add_argument("version")
parser.add_argument("folder", type=Path)
parser.add_argument("address")
parser.add_argument("--page", default="https://github.com/maribakulj/silene-r/releases")
parser.add_argument("--notes-fr", default="")
parser.add_argument("--notes-en", default="")
options = parser.parse_args()

files = {}
for name, pattern in FILES.items():
    path = options.folder / pattern.format(options.version)
    data = path.read_bytes()
    files[name] = {
        "url": f"{options.address.rstrip('/')}/{path.name}",
        "sha256": hashlib.sha256(data).hexdigest(),
        "size": len(data),
    }
manifest = {
    "version": options.version,
    "page": options.page,
    "notes": {"fr": options.notes_fr, "en": options.notes_en},
    "files": files,
}
target = options.folder / "silene-update.json"
target.write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
