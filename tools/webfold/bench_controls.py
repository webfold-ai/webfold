#!/usr/bin/env python3
"""Run finite RED mutations for the benchmark acceptance, denominator, and UTF-8 gates.

The mutations run in a disposable source copy with Cargo offline. The working tree is never
edited by this control. Each case must compile and fail at its named assertion.
"""

from __future__ import annotations

import argparse
import os
from pathlib import Path
import shutil
import subprocess
import tempfile


ROOT = Path(__file__).resolve().parents[2]
SOURCE = Path("src/bin/bench.rs")
TRANSCRIPT: list[str] = []
TIMEOUT_SECONDS = 180
EXPECTED_CLEAN_TESTS = 10


def cargo_test(workspace: Path, args: list[str], label: str) -> subprocess.CompletedProcess[str]:
    command = ["cargo", "test", "--offline", "--locked", "--bin", "bench", *args]
    try:
        result = subprocess.run(
            command,
            cwd=workspace,
            env={**os.environ, "CARGO_TARGET_DIR": str(ROOT / "target/review-controls")},
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            check=False,
            timeout=TIMEOUT_SECONDS,
        )
    except subprocess.TimeoutExpired as error:
        output = error.stdout or ""
        if isinstance(output, bytes):
            output = output.decode("utf-8", errors="replace")
        TRANSCRIPT.append(
            f"label: {label}\ncommand: {' '.join(command)}\ntimeout: {TIMEOUT_SECONDS}s\n{output}"
        )
        raise RuntimeError(f"{label}: timed out after {TIMEOUT_SECONDS}s; result is inconclusive") from error
    TRANSCRIPT.append(
        f"label: {label}\ncommand: {' '.join(command)}\nexit: {result.returncode}\n{result.stdout}"
    )
    return result


def require_clean_green(workspace: Path, phase: str) -> None:
    result = cargo_test(workspace, [], f"clean {phase}")
    output = result.stdout
    expected = f"test result: ok. {EXPECTED_CLEAN_TESTS} passed; 0 failed"
    if result.returncode != 0 or f"running {EXPECTED_CLEAN_TESTS} tests" not in output or expected not in output:
        raise RuntimeError(
            f"clean {phase}: expected exit 0 and {EXPECTED_CLEAN_TESTS} passing tests; "
            f"got exit {result.returncode}\n{output}"
        )
    print(f"GREEN clean {phase}: {EXPECTED_CLEAN_TESTS} tests passed")


def run_case(workspace: Path, source: str, source_bytes: bytes, test_name: str, old: str, new: str) -> None:
    count = source.count(old)
    if count != 1:
        raise RuntimeError(f"{test_name}: expected one mutation anchor, found {count}")
    mutated = source.replace(old, new, 1)
    copied_source = workspace / SOURCE
    copied_source.write_text(mutated, encoding="utf-8")
    try:
        result = cargo_test(
            workspace,
            ["--", f"tests::{test_name}", "--exact"],
            f"mutant {test_name}",
        )
        output = result.stdout
        if result.returncode != 101:
            raise RuntimeError(f"{test_name}: expected test failure exit 101, got {result.returncode}\n{output}")
        if f"test tests::{test_name} ... FAILED" not in output:
            raise RuntimeError(f"{test_name}: exit 101 lacked the named FAILED assertion\n{output}")
        print(f"RED {test_name}: exit 101, expected assertion failed")
    finally:
        copied_source.write_bytes(source_bytes)
        if copied_source.read_bytes() != source_bytes:
            raise RuntimeError(f"{test_name}: disposable source restoration was not byte-exact")


def execute() -> int:
    source_path = ROOT / SOURCE
    source_bytes = source_path.read_bytes()
    source = source_bytes.decode("utf-8")
    with tempfile.TemporaryDirectory(prefix="webfold-bench-controls-") as temp:
        workspace = Path(temp)
        for name in ("Cargo.toml", "Cargo.lock", "build.rs", "LICENSE"):
            shutil.copy2(ROOT / name, workspace / name)
        ignore_transients = shutil.ignore_patterns(".lake", "__pycache__")
        shutil.copytree(ROOT / "src", workspace / "src", ignore=ignore_transients)
        shutil.copytree(ROOT / "proof", workspace / "proof", ignore=ignore_transients)
        shutil.copytree(ROOT / "benchmarks", workspace / "benchmarks", ignore=ignore_transients)
        cargo_config = ROOT / ".cargo"
        if cargo_config.exists():
            shutil.copytree(cargo_config, workspace / ".cargo")

        cases = [
            (
                "acceptance_threshold_rejects_zero_and_non_finite_recall",
                "const PASS_RECALL_THRESHOLD: f64 = 0.10;",
                "const PASS_RECALL_THRESHOLD: f64 = 0.0;",
            ),
            (
                "score_denominator_includes_every_eligible_attempt",
                "passed as f64 / eligible_attempts as f64 * 100.0",
                "passed as f64 / eligible_attempts.saturating_sub(1) as f64 * 100.0",
            ),
            (
                "csv_rejects_invalid_utf8_fields",
                'String::from_utf8(field).map_err(|_| format!("row {row} contains a non-UTF-8 field"))',
                "Ok(String::from_utf8_lossy(&field).into_owned())",
            ),
        ]
        copied_source = workspace / SOURCE
        copied_source.write_bytes(source_bytes)
        try:
            require_clean_green(workspace, "before mutations")
            for test_name, old, new in cases:
                run_case(workspace, source, source_bytes, test_name, old, new)
            if copied_source.read_bytes() != source_bytes:
                raise RuntimeError("disposable source differs from original after mutations")
            require_clean_green(workspace, "after exact-byte restoration")
        finally:
            copied_source.write_bytes(source_bytes)
            if copied_source.read_bytes() != source_bytes:
                raise RuntimeError("disposable source could not be restored exactly")
    print("All three mutants turned the focused assertion RED; clean suite passed before and after restoration.")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--receipt", type=Path, help="write complete clean and mutant outputs to this file")
    args = parser.parse_args()
    try:
        return execute()
    finally:
        if args.receipt:
            args.receipt.parent.mkdir(parents=True, exist_ok=True)
            args.receipt.write_text("\n\n".join(TRANSCRIPT) + "\n", encoding="utf-8")
            print(f"Control output retained in {args.receipt}")


if __name__ == "__main__":
    raise SystemExit(main())
