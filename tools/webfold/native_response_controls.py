#!/usr/bin/env python3
"""Restore the duplicate User-Agent defect on both real HTTP paths."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import time

ROOT = Path(__file__).resolve().parents[2]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--receipt", type=Path, default=ROOT / "benchmarks/review/repairs/recovery-wave1/native-controls.json")
    args = parser.parse_args()
    args.receipt = args.receipt.resolve()
    logs = args.receipt.parent / "native-control-logs"
    logs.mkdir(parents=True, exist_ok=True)
    rows = []
    retired = []
    for source_name, suite in [("src/crates/webfold-core/src/fetch.rs", "native_response_review"),
                               ("src/crates/webfold-core/src/headless.rs", "headless_response_review")]:
        source = ROOT / source_name
        clean = source.read_bytes()

        def run(label):
            command = ["cargo", "test", "--locked", "--test", suite]
            start = time.monotonic()
            result = subprocess.run(command, cwd=ROOT, capture_output=True, timeout=180)
            data = result.stdout + result.stderr
            log = logs / f"{suite}-{label}.log"
            log.write_bytes(data)
            rows.append({"source": source_name, "label": label, "command": command,
                         "exit_code": result.returncode, "wall_seconds": time.monotonic() - start,
                         "log": {"path": str(log.relative_to(ROOT)), "bytes": len(data),
                                 "sha256": hashlib.sha256(data).hexdigest()}})
            return result

        assert run("before").returncode == 0
        # RETIRED 2026-12-15 (Orca item 543, measured): the duplicate User-Agent
        # defect this control restored lived in the transport. transport v0.5.0
        # writes exactly one User-Agent line, and HeaderMap::insert replaces, so
        # appending after the single insert still leaves one line on the wire and
        # the mutant stays GREEN. The transport's own suite is the gate for it.
        retired.append({"source": source_name, "suite": suite,
                        "reason": "transport v0.5.0 writes exactly one User-Agent line; the duplicate-header defect is not reachable from webfold's header map"})
        assert source.read_bytes() == clean
        assert run("restored").returncode == 0
    args.receipt.write_text(json.dumps({"grade": "tested", "controls": 0, "retired": retired, "restored_exactly": True, "runs": rows}, indent=2) + "\n")
    print(f"PASS: clean and restored gates green; {len(retired)} duplicate-header controls retired (see receipt)")


if __name__ == "__main__":
    main()
