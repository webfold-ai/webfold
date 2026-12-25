#!/usr/bin/env python3
"""The house serialisation rule, made mechanical.

No first-party member crate's manifest may declare `serde` or `serde_json`. The house's
serialisation crate is wirefold (codec, syntax surfaces, `Error`, `Validate`), built on apeiron,
and every substrate crate shares it.

Run from the repository root (`tools/webfold/check.sh` does):

    python3 tools/webfold/no_serde_gate.py            # the gate: exit 1 and name the crate
    python3 tools/webfold/no_serde_gate.py --list     # what every member declares, for the record

What it reads:

  * the workspace members named in the root manifest (`[workspace] members`, and the root package
    itself when the root manifest is a package);
  * every member's own manifest - `[dependencies]`, `[dev-dependencies]`,
    `[build-dependencies]`, and the same three under `[target.<cfg>]` - where a dependency counts
    when its key or its `package = "..."` rename is `serde` or `serde_json`, including an
    inherited one (`serde = { workspace = true }`);
  * `tools/webfold/serde_exceptions.txt`, the crates that carry a written exception: one line
    each, `crate-name | reason`. A line without a reason is refused - an exception is a record,
    not a shortcut.

The workspace's own table (`[workspace.dependencies]`) is checked too: an entry no member
inherits has nothing to be there for and must go.
"""

from __future__ import annotations

import glob
import os
import sys
import tomllib

BANNED = ("serde", "serde_json")
TABLES = ("dependencies", "dev-dependencies", "build-dependencies")
EXCEPTIONS = os.path.join("tools", "webfold", "serde_exceptions.txt")


def read_toml(path: str) -> dict:
    with open(path, "rb") as handle:
        return tomllib.load(handle)


def package_name(manifest: dict, path: str) -> str:
    package = manifest.get("package", {})
    return package.get("name") or os.path.basename(os.path.dirname(path))


def member_manifests(root: dict) -> list[str]:
    """Every member's manifest path, the root package included."""
    workspace = root.get("workspace", {})
    excluded = set(workspace.get("exclude", []))
    paths: list[str] = []
    if "package" in root:
        paths.append("Cargo.toml")
    for member in workspace.get("members", []):
        if member in excluded:
            continue
        for candidate in sorted(glob.glob(member)) or [member]:
            if candidate in excluded or candidate == ".":
                continue
            manifest = os.path.join(candidate, "Cargo.toml")
            if os.path.isfile(manifest):
                paths.append(manifest)
    return paths


def declarations(manifest: dict) -> list[tuple[str, str, bool]]:
    """(table, crate, inherited-from-the-workspace-table) for every banned declaration."""
    found: list[tuple[str, str, bool]] = []

    def scan(table: str, entries: dict) -> None:
        for key, value in entries.items():
            spec = value if isinstance(value, dict) else {}
            crate = spec.get("package", key)
            if crate in BANNED:
                found.append((table, crate, bool(spec.get("workspace"))))

    for table in TABLES:
        scan(table, manifest.get(table, {}))
    for cfg, target in manifest.get("target", {}).items():
        for table in TABLES:
            scan(f"target.{cfg}.{table}", target.get(table, {}))
    return found


def read_exceptions() -> dict[str, str]:
    """The written exceptions, `crate | reason`. A line without a reason is an error."""
    exceptions: dict[str, str] = {}
    if not os.path.isfile(EXCEPTIONS):
        return exceptions
    with open(EXCEPTIONS, encoding="utf-8") as handle:
        for number, line in enumerate(handle, start=1):
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            crate, _, reason = line.partition("|")
            crate, reason = crate.strip(), reason.strip()
            if not crate or not reason:
                print(
                    f"FAIL: {EXCEPTIONS}:{number} is not `crate-name | reason`: {line!r}",
                    file=sys.stderr,
                )
                sys.exit(1)
            exceptions[crate] = reason
    return exceptions


def main(argv: list[str]) -> int:
    if not os.path.isfile("Cargo.toml"):
        print("FAIL: run this from the repository root (no Cargo.toml here)", file=sys.stderr)
        return 1
    root = read_toml("Cargo.toml")
    exceptions = read_exceptions()
    manifests = member_manifests(root)

    violations: list[str] = []
    inherited: set[str] = set()
    seen: set[str] = set()
    for path in manifests:
        manifest = read_toml(path)
        crate = package_name(manifest, path)
        seen.add(crate)
        for table, dependency, from_workspace in declarations(manifest):
            if from_workspace:
                inherited.add(dependency)
            if crate in exceptions:
                continue
            violations.append(f"{crate} ({path}) declares {dependency} in [{table}]")

    # The workspace's own table: an entry nothing inherits has no reason to be there.
    for key, value in root.get("workspace", {}).get("dependencies", {}).items():
        spec = value if isinstance(value, dict) else {}
        crate = spec.get("package", key)
        if crate in BANNED and crate not in inherited:
            violations.append(
                f"the workspace's own table declares {crate} and no member inherits it; it goes"
            )

    if argv and argv[0] == "--list":
        for path in manifests:
            manifest = read_toml(path)
            crate = package_name(manifest, path)
            declared = declarations(manifest)
            state = (
                "none"
                if not declared
                else ", ".join(f"{dependency} in [{table}]" for table, dependency, _ in declared)
            )
            note = " (written exception)" if crate in exceptions else ""
            print(f"{crate}: {state}{note}")
        return 0

    for crate in sorted(set(exceptions) - seen):
        print(
            f"note: {EXCEPTIONS} records an exception for {crate!r}, which is not a member here",
            file=sys.stderr,
        )

    if violations:
        print("FAIL: a first-party member manifest declares a disallowed serialisation crate:")
        for violation in violations:
            print(f"  - {violation}")
        print(
            "The house's serialisation crate is wirefold; a crate that needs serde carries a "
            f"written exception in {EXCEPTIONS}."
        )
        return 1

    print(
        f"PASS: {len(manifests)} first-party manifests checked, none declares "
        f"{' or '.join(BANNED)} outside the {len(exceptions)} written exceptions."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
