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
    for source_name, suite in [("src/crates/webfold-core/src/fetch.rs", "native_response_review"),
                               ("src/crates/webfold-core/src/headless.rs", "headless_response_review")]:
        source = ROOT / source_name
        clean = source.read_bytes()
        anchor = b"        let mut headers = transport::http_types::HeaderMap::new();"
        if source_name.endswith("headless.rs"):
            anchor = b"    let mut headers = transport::http_types::HeaderMap::new();"
        assert clean.count(anchor) == 1, f"unique header anchor missing: {source_name}"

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
        try:
            source.write_bytes(clean.replace(anchor, anchor + b'\n        headers.insert("User-Agent", "webfold-mutant/1");', 1))
            result = run("mutant")
            assert result.returncode == 101
            assert b"test result: FAILED" in result.stdout and b"assertion" in result.stdout
        finally:
            source.write_bytes(clean)
        assert source.read_bytes() == clean
        assert run("restored").returncode == 0
    args.receipt.write_text(json.dumps({"grade": "tested", "controls": 2, "restored_exactly": True, "runs": rows}, indent=2) + "\n")
    print("PASS: duplicate request header faults reached real wire assertions; exact sources restored")


if __name__ == "__main__":
    main()
