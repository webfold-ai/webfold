#!/usr/bin/env python3
"""Falsify the rendered CLI's action guard on the actual library path."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import time

ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "src/lib.rs"
RECEIPTS = ROOT / "benchmarks/review/repairs/recovery-wave1/cli"
GATE = ["cargo", "test", "--locked", "--test", "rendered_cli_review"]


def run(label):
    start = time.monotonic()
    result = subprocess.run(GATE, cwd=ROOT, capture_output=True, timeout=180)
    log = RECEIPTS / f"{label}.log"
    log.write_bytes(result.stdout + result.stderr)
    receipt = {"command": GATE, "exit_code": result.returncode,
               "wall_seconds": time.monotonic() - start,
               "log": {"path": str(log.relative_to(ROOT)),
                       "sha256": hashlib.sha256(log.read_bytes()).hexdigest()}}
    (RECEIPTS / f"{label}.json").write_text(json.dumps(receipt, indent=2) + "\n")
    return result


def main():
    global RECEIPTS
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--receipt-dir", type=Path, default=RECEIPTS)
    RECEIPTS = parser.parse_args().receipt_dir.resolve()
    RECEIPTS.mkdir(parents=True, exist_ok=True)
    clean = SOURCE.read_bytes()
    guard = b'''        if !acquisition::core::action_eligible(action_budget, true) {
            return Err("acquisition action budget exhausted".into());
        }
'''
    assert clean.count(guard) == 1, "rendered guard anchor must be unique"
    assert run("positive").returncode == 0
    try:
        SOURCE.write_bytes(clean.replace(guard, b"", 1))
        red = run("budget-mutant")
        assert red.returncode == 101, "disabled budget guard did not reach a failing test"
        assert b"test result: FAILED" in red.stdout, "control must fail assertions, not compilation"
        assert b"assertion" in red.stdout, "control must reach the CLI assertion"
        assert b"zero_actions_refuse_before_the_browser_is_contacted" in red.stdout
    finally:
        SOURCE.write_bytes(clean)
    assert SOURCE.read_bytes() == clean
    assert run("restored").returncode == 0
    (RECEIPTS / "control-summary.json").write_text(json.dumps({
        "grade": "tested", "controls": 1, "restored_exactly": True,
        "source_sha256": hashlib.sha256(clean).hexdigest(),
        "before": "positive.json", "mutant": "budget-mutant.json",
        "after": "restored.json",
    }, indent=2) + "\n")
    print("PASS: actual rendered CLI budget mutant failed; exact source restored and green")


if __name__ == "__main__":
    main()
