#!/usr/bin/env python3
"""Write build_artifacts/active-set.json for whatever engine binaries are present under build_artifacts/.

`doctor` checks each binary against the pins in runner/run.py; a machine that runs different builds than the
published evidence records its own identities here instead (see bench/docs/RUNNING.md). Run after placing binaries:

    python3 tools/prepare_local_set.py
"""
import hashlib, json, pathlib, subprocess, sys

root = pathlib.Path(__file__).resolve().parent.parent
art = root / "build_artifacts"
LAYOUT = {
    "chrome": ("chrome-for-testing/bin/chrome", ["--version"], 9224),
    "moli": ("moli/bin/moli", ["--version"], 9222),
    "lightpanda": ("lightpanda/zig-out/bin/lightpanda", ["version"], 9223),
    "webfold": ("bench/webfold/bin/webfold", ["--version"], 9226),
}


def sha(p):
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


engines = {}
for name, (rel, argv, port) in LAYOUT.items():
    b = art / rel
    if not b.exists():
        print(f"skip {name}: {b} not found", file=sys.stderr)
        continue
    out = subprocess.run([str(b), *argv], capture_output=True, text=True, timeout=20)
    version = (out.stdout or out.stderr).strip().splitlines()[0] if (out.stdout or out.stderr).strip() else "unknown"
    digest = sha(b)
    engines[name] = {
        "binary": f"build_artifacts/{rel}",
        "version": version,
        "sha256": digest,
        "sha256_12": digest[:12],
        "cdp_port": port,
    }
(art / "active-set.json").write_text(json.dumps({"engines": engines}, indent=2) + "\n")
for k, v in engines.items():
    print(f"{k}: {v['version']} sha12={v['sha256_12']}")
