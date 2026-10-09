#!/usr/bin/env python3
"""Replay OpenSERP fixture bytes through Webfold's normalized SERP contract."""
import argparse
import json
import subprocess
from pathlib import Path


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--oracle", required=True, type=Path)
    parser.add_argument("--upstream-root", required=True, type=Path)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--raw-dir", required=True, type=Path)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()

    args.raw_dir.mkdir(parents=True, exist_ok=True)
    with args.oracle.open(encoding="utf-8") as source, args.output.open("w", encoding="utf-8") as dest:
        for line in source:
            case = json.loads(line)
            fixture = args.upstream_root / case["engine"] / "testdata" / case["fixture"]
            prefix = args.raw_dir / case["engine"] / case["fixture"]
            prefix.parent.mkdir(parents=True, exist_ok=True)
            completed = subprocess.run(
                [str(args.binary), "serp", case["engine"], str(fixture), f"https://{case['engine']}.invalid/"],
                capture_output=True,
                check=False,
            )
            prefix.with_suffix(".stdout.json").write_bytes(completed.stdout)
            prefix.with_suffix(".stderr.txt").write_bytes(completed.stderr)
            try:
                parsed = json.loads(completed.stdout)
            except json.JSONDecodeError:
                parsed = {"classification": "error", "error": "invalid Webfold JSON", "results": []}
            dest.write(json.dumps({
                "engine": case["engine"],
                "fixture": case["fixture"],
                "fixture_sha256": case["fixture_sha256"],
                "fixture_bytes": case["fixture_bytes"],
                "webfold_entrypoint": "webfold serp <engine> <fixture> <base>",
                "exit_code": completed.returncode,
                "t5_status": "MEASURED",
                "classification": parsed.get("classification"),
                "error": parsed.get("error"),
                "results": parsed.get("results", []),
            }, sort_keys=True) + "\n")


if __name__ == "__main__":
    main()
