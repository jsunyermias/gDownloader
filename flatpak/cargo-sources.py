#!/usr/bin/env python3
"""Writes cargo-sources.json: the crates in Cargo.lock, for flatpak-builder to download them first."""

import argparse
import json
import pathlib
import tomllib

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--check", action="store_true", help="fail if the committed manifest is stale")
args = parser.parse_args()

here = pathlib.Path(__file__).parent
packages = tomllib.loads((here.parent / "Cargo.lock").read_text())["package"]
sources = []
for package in packages:
    if "source" not in package:
        continue
    if package["source"] != "registry+https://github.com/rust-lang/crates.io-index":
        raise SystemExit(f"Unsupported source for {package['name']}")
    name, version, checksum = package["name"], package["version"], package["checksum"]
    place = f"cargo/vendor/{name}-{version}"
    sources.append({
        "type": "archive",
        "archive-type": "tar-gzip",
        "url": f"https://static.crates.io/crates/{name}/{name}-{version}.crate",
        "sha256": checksum,
        "dest": place,
    })
    sources.append({
        "type": "inline",
        "contents": json.dumps({"package": checksum, "files": {}}),
        "dest": place,
        "dest-filename": ".cargo-checksum.json",
    })
sources.append({
    "type": "inline",
    "contents": '[source.crates-io]\nreplace-with = "vendored"\n\n[source.vendored]\ndirectory = "cargo/vendor"\n',
    "dest": "cargo",
    "dest-filename": "config.toml",
})
manifest = here / "cargo-sources.json"
expected = json.dumps(sources, indent=1) + "\n"
if args.check:
    if not manifest.is_file() or manifest.read_text() != expected:
        raise SystemExit("Run python3 flatpak/cargo-sources.py and commit the updated manifest")
else:
    manifest.write_text(expected)
print(len(sources) // 2, "crates")
