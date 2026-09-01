#!/usr/bin/env python3
"""Turn Cargo.lock into a flatpak-builder sources list of vendored crates.

Everything needed is already in Cargo.lock (crate name, version, sha256), so this
runs offline and produces the same layout `flatpak-cargo-generator.py` does.
"""

import json
import re
import sys
from pathlib import Path

CARGO_CONFIG = (
    "[source.vendored-sources]\n"
    'directory = "cargo/vendor"\n'
    "\n"
    "[source.crates-io]\n"
    'replace-with = "vendored-sources"\n'
)


def parse_lock(text):
    for block in text.split("[[package]]")[1:]:
        fields = dict(re.findall(r'^(name|version|checksum|source)\s*=\s*"([^"]*)"', block, re.M))
        if "checksum" in fields:
            yield fields


def main():
    root = Path(__file__).resolve().parent.parent
    packages = sorted(parse_lock((root / "Cargo.lock").read_text()), key=lambda p: (p["name"], p["version"]))
    if not packages:
        sys.exit("Cargo.lock has no checksummed packages -- run `cargo fetch` first")

    sources = []
    for pkg in packages:
        name, version, checksum = pkg["name"], pkg["version"], pkg["checksum"]
        dest = f"cargo/vendor/{name}-{version}"
        sources.append({
            "type": "archive",
            "archive-type": "tar-gzip",
            "url": f"https://static.crates.io/crates/{name}/{name}-{version}.crate",
            "sha256": checksum,
            "dest": dest,
        })
        sources.append({
            "type": "inline",
            "contents": json.dumps({"package": checksum, "files": {}}),
            "dest": dest,
            "dest-filename": ".cargo-checksum.json",
        })

    sources.append({
        "type": "inline",
        "contents": CARGO_CONFIG,
        "dest": "cargo",
        "dest-filename": "config.toml",
    })

    out = root / "build-aux" / "cargo-sources.json"
    out.write_text(json.dumps(sources, indent=4) + "\n")
    print(f"{out.relative_to(root)}: {len(packages)} crates")


if __name__ == "__main__":
    main()
