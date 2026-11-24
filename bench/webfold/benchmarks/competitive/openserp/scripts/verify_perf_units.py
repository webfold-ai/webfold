#!/usr/bin/env python3
"""Unit verification of reporting arithmetic and command status propagation.

Runs a relocated copy of run_perf.sh with deterministic local CLI, Go and clock
fixtures. It does not measure either product or access peer sources or services.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile


def executable(path: Path, source: str) -> None:
    path.write_text(source, encoding="utf-8")
    path.chmod(0o700)


def case(source: str, cli_status: int, go_status: int) -> None:
    with tempfile.TemporaryDirectory(prefix="webfold-perf-units-") as temporary:
        root = Path(temporary)
        bench = root / "bench/webfold/benchmarks/competitive/openserp"
        scratch = root / ".agent-work/webfold-competitive/openserp"
        fixtures = scratch / "upstream/baidu/testdata"
        fixtures.mkdir(parents=True)
        (fixtures / "search_unit.html").write_bytes(b"x" * 1000)
        commands = root / "commands"
        commands.mkdir()
        binary = commands / "webfold-fixture"
        executable(binary, '#!/bin/sh\necho "CLI fixture" >&2\nexit "$PERF_FIXTURE_CLI_STATUS"\n')
        executable(commands / "go", '#!/bin/sh\necho "Go fixture" >&2\nexit "$PERF_FIXTURE_GO_STATUS"\n')
        executable(commands / "date", '''#!/usr/bin/python3
import os
from pathlib import Path
path = Path(os.environ["PERF_FIXTURE_CLOCK_STATE"])
count = int(path.read_text()) if path.exists() else 0
path.write_text(str(count + 1))
print(1_000_000_000 + count * 500_000_000)
''')
        # Relocate configuration only. Keep reporting and command control intact.
        root_assignment = re.search(r"^root=(.+)$", source, re.MULTILINE)
        assert root_assignment is not None, "missing root configuration"
        original_root = root_assignment.group(1).strip('"\'')
        relocated = source.replace(original_root, str(root))
        relocated, replacements = re.subn(
            r"^binary=.*$", f'binary="{binary}"', relocated, flags=re.MULTILINE
        )
        assert replacements == 1, "unexpected binary configuration count"
        script = root / "run_perf.sh"
        script.write_text(relocated, encoding="utf-8")
        environment = dict(os.environ)
        environment.update({
            "PATH": str(commands) + os.pathsep + environment.get("PATH", ""),
            "PERF_FIXTURE_CLI_STATUS": str(cli_status),
            "PERF_FIXTURE_GO_STATUS": str(go_status),
            "PERF_FIXTURE_CLOCK_STATE": str(root / "clock-count"),
        })
        run = subprocess.run(
            ["bash", str(script)], env=environment, capture_output=True,
            text=True, timeout=5, check=False,
        )
        expected_status = cli_status or go_status
        assert run.returncode == expected_status, (
            f"command status lost: CLI={cli_status}, Go={go_status}, "
            f"observed={run.returncode}, expected={expected_status}: {run.stderr}"
        )
        summary = bench / "raw/perf/summary.json"
        if expected_status:
            assert not summary.exists(), "failed run emitted a successful summary"
            return
        rows = [json.loads(line) for line in
                (bench / "raw/perf/webfold-serp-perf.jsonl").read_text().splitlines()]
        assert len(rows) == 1, f"unexpected measured row count: {len(rows)}"
        row = rows[0]
        assert row["wall_secs"] == [0.5, 0.5, 0.5], row
        assert row["min_secs"] == 0.5, row
        assert row["bytes_per_sec_min"] == 2000, f"throughput units: {row}"
        total = json.loads(summary.read_text())
        assert total["fixtures_count"] == 1, total
        aggregate = total["per_engine"][0]
        assert aggregate["total_wall_secs_if_sequential"] == 0.5, aggregate
        assert aggregate["aggregate_kib_per_sec"] == 1.953125, (
            f"aggregate KiB units: {aggregate}"
        )


def verify(source: str) -> None:
    case(source, 0, 0)
    case(source, 17, 0)
    case(source, 0, 19)


def controls(source: str) -> list[dict[str, object]]:
    mutations = [
        ("wrong_units", "b/t; else print 0", "b/(t/1000); else print 0", "throughput units:"),
        ("decimal_kib_divisor", "bytes_total / 1024.0 /", "bytes_total / 1000.0 /", "aggregate KiB units:"),
        ("ignored_cli_status", '"$binary" serp "$engine" "$f" "$base" >/dev/null',
         '"$binary" serp "$engine" "$f" "$base" >/dev/null || true', "command status lost: CLI=17"),
        ("ignored_go_status", ') > "$bench_log" 2>&1', ') > "$bench_log" 2>&1 || true',
         "command status lost: CLI=0, Go=19"),
    ]
    receipts: list[dict[str, object]] = []
    with tempfile.TemporaryDirectory(prefix="webfold-perf-controls-") as temporary:
        for label, before, after, assertion in mutations:
            assert source.count(before) == 1, f"mutation site changed: {label}"
            mutant = Path(temporary) / (label + ".sh")
            mutant.write_text(source.replace(before, after), encoding="utf-8")
            run = subprocess.run(
                [sys.executable, str(Path(__file__).resolve()), "--source", str(mutant)],
                capture_output=True, text=True, timeout=10, check=False,
            )
            assert run.returncode == 1 and f"AssertionError: {assertion}" in run.stderr, (
                f"control did not fail its assertion: {label}, exit={run.returncode}, {run.stderr}"
            )
            receipts.append({
                "mutant": label, "exit": run.returncode,
                "assertion": next(line for line in run.stderr.splitlines()
                                  if line.startswith("AssertionError:")),
            })
    verify(source)
    receipts.append({
        "clean_after_mutants_exit": 0,
        "source_sha256": hashlib.sha256(source.encode()).hexdigest(),
        "verification_sha256": hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
        "scope": "Synthetic arithmetic and status unit verification; no peer speed measurement.",
    })
    return receipts


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, default=Path(__file__).with_name("run_perf.sh"))
    parser.add_argument("--controls", action="store_true", help="Require all four disposable mutants to fail")
    parser.add_argument("--receipt", type=Path, help="Write control receipts; requires --controls")
    args = parser.parse_args()
    if args.receipt and not args.controls:
        parser.error("--receipt requires --controls")
    source = args.source.read_text(encoding="utf-8")
    verify(source)
    if args.controls:
        receipts = controls(source)
        if args.receipt:
            args.receipt.write_text(json.dumps(receipts, indent=2) + "\n", encoding="utf-8")
        print("PASS: four disposable reporting mutants failed assertions; restored clean gate passed")
    print("PASS: reporting units and CLI/Go failure propagation; synthetic unit fixtures only")


if __name__ == "__main__":
    main()
