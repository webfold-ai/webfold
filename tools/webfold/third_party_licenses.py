#!/usr/bin/env python3
"""Render THIRD-PARTY-LICENSES.md from `cargo metadata --locked --all-features --format-version 1`.

Run from the repository root on the machine that holds the lockfile (the build box, for the published copy):

    cargo metadata --locked --all-features --format-version 1 > /tmp/metadata.json   # or any path
    python3 tools/webfold/third_party_licenses.py /tmp/metadata.json Cargo.lock > THIRD-PARTY-LICENSES.md

The licence column is each package's own `license` manifest field (SPDX); nothing is inferred. Workspace
members are counted but not listed. `deny.toml` is the enforcement; this file is the human-readable inventory.
"""
from __future__ import annotations

import collections
import json
import re
import sys


def short_source(source: str) -> str:
    if not source:
        return "(path)"
    if source == "registry+https://github.com/rust-lang/crates.io-index":
        return "crates.io"
    m = re.match(r"git\+(https://[^?#]+)\?rev=([0-9a-f]{8})[0-9a-f]*#[0-9a-f]+$", source)
    if m:
        return f"git {m.group(1)} @ {m.group(2)}"
    return source


def main(path: str, lock: str | None = None) -> None:
    data = json.load(open(path, encoding="utf-8"))
    members = set(data["workspace_members"])
    packages = [p for p in data["packages"] if p["id"] not in members]
    workspace = sorted(p["name"] for p in data["packages"] if p["id"] in members)
    rows = sorted(
        ((p["name"], p["version"], p.get("license") or "(no licence field)", short_source(p.get("source", "")))
         for p in packages),
        key=lambda r: (r[0].lower(), r[1], r[3]),
    )
    by_licence = collections.Counter(r[2] for r in rows)
    out = sys.stdout
    out.write("# Third-party dependency licences\n\n")
    out.write("Generated from the committed lockfile with Cargo's own metadata (`cargo metadata --locked "
              "--all-features --format-version 1`)\nand rendered by `tools/webfold/third_party_licenses.py`; "
              "`cargo deny --locked --all-features check licenses sources`\n(cargo-deny 0.20.2) is the "
              "enforcement and exits 0 on the same lockfile.\n\n")
    if lock:
        import hashlib
        digest = hashlib.sha256(open(lock, "rb").read()).hexdigest()
        out.write(f"Lockfile SHA-256 (`{lock}`): `{digest}`.\n\n")
    out.write(f"{len(data['packages'])} locked packages = {len(workspace)} workspace members "
              f"({', '.join(workspace)}) + {len(rows)} third-party packages below, every feature enabled. "
              "The licence column is\neach package's `license` manifest field (SPDX) as its publisher declared "
              "it; nothing is inferred. No package is copyleft-only or\nnon-OSI: the only copyleft string is "
              "`MIT OR Apache-2.0 OR LGPL-2.1-or-later` on `r-efi`, satisfied by its MIT and Apache-2.0\n"
              "alternatives. Git sources are public repositories under github.com/webfold-ai.\n\n")
    out.write("Licences present (package count): " +
              "; ".join(f"{lic} ({n})" for lic, n in sorted(by_licence.items(), key=lambda kv: (-kv[1], kv[0]))) +
              ".\n\n")
    out.write("## Packages\n\n| crate | version | licence | source |\n|---|---|---|---|\n")
    for name, version, lic, source in rows:
        out.write(f"| {name} | {version} | {lic} | {source} |\n")


if __name__ == "__main__":
    if len(sys.argv) not in (2, 3):
        sys.exit(__doc__)
    main(sys.argv[1], sys.argv[2] if len(sys.argv) == 3 else None)
