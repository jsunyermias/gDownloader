"""Stage signed files once per tag and verify the release before deploying Pages."""

import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time

BUNDLES = ("gJDownloader-aarch64.flatpak", "gJDownloader-x86_64.flatpak")
FILES = (*BUNDLES, "gjdownloader.flatpakref", "gjdownloader.shell-extension.zip")
RELEASES = "repos/{owner}/{repo}/releases"


def gh(*args):
    return subprocess.check_output(["gh", *args], text=True)


def get(identifier):
    return json.loads(gh("api", f"{RELEASES}/{identifier}"))


def find(tag):
    # The tag endpoint omits drafts. The release list includes both with contents:write.
    rows = gh("api", "--paginate", f"{RELEASES}?per_page=100",
              "--jq", ".[] | [.tag_name, .id] | @tsv")
    ids = [row.split("\t")[1] for row in rows.splitlines() if row.startswith(tag + "\t")]
    if len(ids) > 1:
        raise SystemExit(f"Multiple releases for {tag}. Resolve the duplicate before retrying.")
    return get(ids[0]) if ids else None


def assets(release):
    return {a["name"]: a for a in release["assets"]}


def complete(release):
    files = assets(release)
    return bool(release["name"] and (release["body"] or "").strip() and all(
        name in files and files[name]["state"] == "uploaded" and files[name]["size"] > 0
        for name in FILES))


def digest(path):
    return "sha256:" + hashlib.sha256(path.read_bytes()).hexdigest()


def stage(tag, folder, notes):
    if not re.fullmatch(r"v\d+\.\d+\.\d+(?:\.\d+)?", tag):
        raise SystemExit("Expected a version tag")
    if not notes.read_text().strip() or not all((folder / f).stat().st_size for f in FILES):
        raise SystemExit("Missing notes or empty release files")
    title = f"gJDownloader {tag[1:]}"
    release = find(tag)
    if release is None:
        gh("release", "create", tag, "--draft", "--verify-tag", "--title", title,
           "--notes-file", str(notes))
        release = find(tag)
    if not release or release["tag_name"] != tag:
        raise SystemExit("Could not identify the release")
    if complete(release):
        print(f"{tag} already has all four files and notes")
        return

    existing = assets(release)
    missing = []
    for name in FILES:
        if name not in existing:
            missing.append(str(folder / name))
        elif existing[name]["state"] != "uploaded" or existing[name].get("digest") != digest(folder / name):
            raise SystemExit(f"Conflicting asset {name}. Refusing to mix different builds.")
    if missing:
        gh("release", "upload", tag, *missing)
    fields = []
    if not release["name"]:
        fields.extend(["-f", f"name={title}"])
    if not (release["body"] or "").strip():
        fields.extend(["-F", f"body=@{notes}"])
    if fields:
        gh("api", "-X", "PATCH", f"{RELEASES}/{release['id']}", *fields)
    final = get(release["id"])
    if not complete(final) or any(assets(final)[f].get("digest") != digest(folder / f) for f in FILES):
        raise SystemExit("GitHub did not receive the complete signed build")


def ready(identifier, attempts=121):
    # Publishing via GitHub's UI can create the tag and release simultaneously.
    # Give the tag workflow up to 30 minutes to finish both builds.
    for attempt in range(attempts):
        release = get(identifier)
        if release["draft"] or release["prerelease"]:
            raise SystemExit("Expected a public stable release")
        if complete(release):
            if get("latest")["id"] != release["id"]:
                raise SystemExit("An older release cannot replace the latest Flatpak repository")
            return release
        if attempt + 1 < attempts:
            print("Waiting for both Flatpaks, the reference, extension and notes", flush=True)
            time.sleep(15)
    raise SystemExit("Release incomplete. Check the release workflow before retrying.")


def download(identifier, folder):
    release = ready(identifier)
    folder.mkdir()
    for name in BUNDLES:
        asset = assets(release)[name]
        path = folder / name
        with path.open("wb") as target:
            subprocess.run(["gh", "api", "-H", "Accept: application/octet-stream",
                            f"{RELEASES}/assets/{asset['id']}"], stdout=target, check=True)
        if asset.get("digest") != digest(path):
            raise SystemExit(f"Invalid download for {name}")


if __name__ == "__main__":
    if sys.argv[1:] == ["stage"]:
        stage(os.environ["GITHUB_REF_NAME"], Path("out"), Path("notes.md"))
    elif sys.argv[1:] == ["download"]:
        download(os.environ.get("RELEASE_ID") or "latest", Path("bundles"))
    else:
        raise SystemExit("Expected stage or download")
