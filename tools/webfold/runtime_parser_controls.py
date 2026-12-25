#!/usr/bin/env python3
"""Check a finite JS syntax-error acceptance mutant in a disposable source copy."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time


ROOT = Path(__file__).resolve().parents[2]
TEST = "unterminated_arrays_calls_and_objects_are_errors"
COMMAND = ["cargo", "test", "--locked", "--test", "runtime_parser_review"]
BEFORE = b"        Some(error) => Err(error),"
AFTER = b"        Some(_error) => Ok(stmts),"
TIMEOUT_SECONDS = 180


def digest(data):
    return hashlib.sha256(data).hexdigest()


def run_control(name, command, directory, environment, expected_exit, rows):
    started = time.monotonic()
    try:
        result = subprocess.run(
            command, cwd=directory, env=environment, text=True,
            capture_output=True, timeout=TIMEOUT_SECONDS,
        )
        status = result.returncode
        output = result.stdout + result.stderr
        outcome = "completed"
    except subprocess.TimeoutExpired as error:
        status = None
        fragments = [error.stdout or "", error.stderr or ""]
        output = "".join(value.decode(errors="replace") if isinstance(value, bytes)
                         else value for value in fragments)
        outcome = "timeout; inconclusive; never accepted as mutation evidence"
    assertion_failed = (
        f"test {TEST} ... FAILED" in output
        and "panicked at tests/runtime_parser_review.rs:" in output
        and "test result: FAILED" in output
        and "[: [Expr(Array([]))]" in output
    )
    clean_passed = (
        re.search(r"test result: ok\. [1-9][0-9]* passed; 0 failed", output) is not None
        and f"test {TEST} ... ok" in output
        and "test complete_arrays_calls_and_objects_remain_admissible ... ok" in output
    )
    passed = status == expected_exit and (
        assertion_failed if expected_exit == 101 else clean_passed
    )
    rows.append(dict(
        control=name, command=command, cwd=str(directory), exit=status,
        expected_exit=expected_exit, elapsed_seconds=time.monotonic() - started,
        timeout_seconds=TIMEOUT_SECONDS, outcome=outcome,
        assertion_failed=assertion_failed, passed=passed, output=output,
    ))
    print(f"{'PASS' if passed else 'FAIL'}: {name}, exit {status}", flush=True)
    if not passed:
        print(output, flush=True)
        raise RuntimeError(f"{name} did not produce the required gate result")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--receipt", type=Path)
    receipt = parser.parse_args().receipt
    rows = []
    record = dict(schema=1, rows=rows, source_sha256={}, mutation=dict(
        path="src/crates/webfold-core/src/lift.rs", before=BEFORE.decode(), after=AFTER.decode(),
        invariant="Malformed required delimiters return Err without a public dummy AST.",
        finite="The EOF loop guard remains enabled; only error acceptance changes.",
    ))
    try:
        with tempfile.TemporaryDirectory(prefix="webfold-runtime-parser-controls-") as name:
            directory = Path(name)
            for path in ("Cargo.toml", "Cargo.lock", "build.rs"):
                shutil.copy2(ROOT / path, directory / path)
            for path in ("src", "crates", "assets", "proof", "tests", "tools"):
                shutil.copytree(ROOT / path, directory / path,
                                ignore=shutil.ignore_patterns(".lake", "__pycache__"))
            (directory / ".cargo").mkdir()
            shutil.copy2(ROOT / ".cargo/config.toml", directory / ".cargo/config.toml")
            source = directory / "src/crates/webfold-core/src/lift.rs"
            clean = source.read_bytes()
            if clean.count(BEFORE) != 1:
                raise RuntimeError("Mutation target must occur once in the clean parser")
            owned = ("src/crates/webfold-core/src/lift.rs", "src/crates/webfold-view/src/engine.rs", "tests/runtime_parser_review.rs")
            hashes = {path: digest((directory / path).read_bytes()) for path in owned}
            record["source_sha256"] = hashes
            environment = dict(os.environ, CARGO_TARGET_DIR=str(ROOT / "target" / "review-controls"))
            run_control("copy-clean-before", COMMAND, directory, environment, 0, rows)
            source.write_bytes(clean.replace(BEFORE, AFTER))
            try:
                run_control("finite-syntax-error-acceptance", COMMAND + [TEST, "--", "--exact"],
                            directory, environment, 101, rows)
            finally:
                source.write_bytes(clean)
                restored = {path: digest((directory / path).read_bytes()) for path in owned}
                record["restored_sha256"] = restored
                if restored != hashes:
                    raise RuntimeError("Restored source hashes differ from the clean copy")
                run_control("copy-clean-after", COMMAND, directory, environment, 0, rows)
            record["passed"] = all(row["passed"] for row in rows) and len(rows) == 3
    except Exception as error:
        record["passed"] = False
        record["error"] = str(error)
        raise
    finally:
        if receipt:
            receipt.parent.mkdir(parents=True, exist_ok=True)
            receipt.write_text(json.dumps(record, indent=2) + "\n")
    print("PASS: finite parser mutant rejected; clean source restored", flush=True)


if __name__ == "__main__":
    main()
