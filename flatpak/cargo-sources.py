#!/usr/bin/env python3
"""Writes cargo-sources.json: the crates in Cargo.lock, for flatpak-builder to download them first."""

import json
import pathlib
import tomllib

here = pathlib.Path(__file__).parent
packages = tomllib.loads((here.parent / "Cargo.lock").read_text())["package"]
sources = []
for package in packages:
    if "source" not in package:
        continue
    assert package["source"].startswith("registry+"), package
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
(here / "cargo-sources.json").write_text(json.dumps(sources, indent=1) + "\n")
print(len(sources) // 2, "crates")
