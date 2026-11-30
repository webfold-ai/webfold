#!/usr/bin/env python3
"""Historical reporting-snapshot unit verification; no benchmark measurement.

Runs a relocated copy of run_perf.sh with deterministic local CLI, Go and clock
fixtures, and a relocated copy of the robustness load monitor against synthetic
/proc-shaped stat fixtures. It does not measure either product or access peer
sources or services.

The monitor under test is selected by `--monitor-source`, then by
`$WEBFOLD_MONITOR_SOURCE`, then by DEFAULT_MONITOR_SOURCE relative to this
repository. The environment variable is inherited by the `check.sh` and
`controls.sh` gates, so either gate can be pointed at another repository's copy
without editing the gate script. The default is unchanged: no override present,
the same file is read as before. Every run prints the resolved path and its
sha256, so a receipt names the artefact it verified.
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
import time


def executable(path: Path, source: str) -> None:
    path.write_text(source, encoding="utf-8")
    path.chmod(0o700)


def case(source: str, cli_status: int, go_status: int) -> None:
    with tempfile.TemporaryDirectory(prefix="webfold-perf-units-") as temporary:
        root = Path(temporary)
        bench = root / "webfold/benchmarks/competitive/openserp"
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


MONITOR_PAGE_SIZE = os.sysconf("SC_PAGE_SIZE")
MONITOR_SOURCE_ENV = "WEBFOLD_MONITOR_SOURCE"
DEFAULT_MONITOR_SOURCE = "bench/webfold/benchmarks/competitive/robustness/load/monitor_process_tree.py"
SPACELESS_TREE = ((1, "webfold-monitor", 0, 1108), (2, "webfold-child", 1, 300),
                  (3, "webfold-target", 2, 92))
SPACED_TREE = ((1, "webfold-monitor", 0, 1108), (2, "webfold-child", 1, 300),
               (3, "my proc", 2, 92))
TREE_PAGES = 1108 + 300 + 92
MEASURED_KEYS = ("processes", "rss_pages", "rss_kib", "fds")


def stat_line(pid: int, comm: str, ppid: int, rss_pages: int,
              vsize: int = 1 << 22) -> str:
    """One `/proc/<pid>/stat` line: fields 3..22, vsize (23), rss pages (24), tail."""
    tail = ["S", str(ppid)] + ["0"] * 18        # fields 3..22
    assert len(tail) == 20, "field 3..22 token count"
    tail += [str(vsize), str(rss_pages)] + ["0"] * 5
    return f"{pid} ({comm}) " + " ".join(tail) + "\n"


def monitor_sample(monitor: Path, proc_root: Path, root_pid: int,
                   deadline: float = 10.0) -> dict[str, object]:
    """Run the monitor CLI against a /proc-shaped fixture, read its first row."""
    with tempfile.TemporaryDirectory(prefix="webfold-monitor-run-") as temporary:
        out = Path(temporary) / "sample.jsonl"
        process = subprocess.Popen(
            [sys.executable, str(monitor), "--pid", str(root_pid), "--proc-root",
             str(proc_root), "--out", str(out), "--interval", "0.05"],
            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            limit = time.monotonic() + deadline
            while not (out.exists() and out.stat().st_size):
                if process.poll() is not None or time.monotonic() > limit:
                    raise AssertionError(
                        f"monitor wrote no sample: exit={process.poll()}")
                time.sleep(0.02)
            return json.loads(out.read_text(encoding="utf-8").splitlines()[0])
        finally:
            process.terminate()
            process.wait(timeout=5)


def monitor_cases(monitor: Path) -> None:
    """Two cases: the page-count to KiB conversion, and a `comm` holding a space."""
    with tempfile.TemporaryDirectory(prefix="webfold-monitor-fixture-") as temporary:
        root = Path(temporary)
        fixtures = {}
        for label, entries in (("spaceless", SPACELESS_TREE), ("spaced", SPACED_TREE)):
            proc_root = root / ("proc-" + label)
            for pid, comm, ppid, pages in entries:
                (proc_root / str(pid)).mkdir(parents=True)
                (proc_root / str(pid) / "stat").write_text(
                    stat_line(pid, comm, ppid, pages), encoding="utf-8")
                (proc_root / str(pid) / "fd").mkdir()
            fixtures[label] = proc_root
        # Non-vacuity: the naive whitespace split must read the resident page count
        # at field 24 for a comm without a space, and miss it for one with a space.
        assert stat_line(3, "webfold-target", 2, 92).split()[23] == "92", (
            "fixture no longer matches the kernel field layout")
        assert stat_line(3, "my proc", 2, 92).split()[3] != "2", (
            "a comm with a space does not shift the naive index; case is vacuous")
        plain = monitor_sample(monitor, fixtures["spaceless"], 1)
        expected = TREE_PAGES * MONITOR_PAGE_SIZE // 1024
        assert plain["rss_kib"] == expected, (
            f"rss unit conversion: rss_kib={plain['rss_kib']} for {TREE_PAGES} resident "
            f"pages at page_size={MONITOR_PAGE_SIZE}, expected {expected}")
        assert plain["rss_pages"] == TREE_PAGES, f"rss page count is mislabelled: {plain}"
        assert plain["processes"] == 3, f"process tree membership: {plain}"
        spaced = monitor_sample(monitor, fixtures["spaced"], 1)
        differences = {key: (plain[key], spaced[key]) for key in MEASURED_KEYS
                       if plain[key] != spaced[key]}
        assert not differences, (
            f"comm with a space: {differences} differ from the spaceless comm read")


def run_mutant(label: str, flag: str, source: str, suffix: str, before: str,
               after: str, assertion: str, temporary: str) -> dict[str, object]:
    assert source.count(before) == 1, f"mutation site changed: {label}"
    mutant = Path(temporary) / (label + suffix)
    mutant.write_text(source.replace(before, after), encoding="utf-8")
    run = subprocess.run(
        [sys.executable, str(Path(__file__).resolve()), flag, str(mutant)],
        capture_output=True, text=True, timeout=60, check=False)
    assert run.returncode == 1 and f"AssertionError: {assertion}" in run.stderr, (
        f"control did not fail its assertion: {label}, exit={run.returncode}, {run.stderr}"
    )
    return {
        "mutant": label, "exit": run.returncode,
        "assertion": next(line for line in run.stderr.splitlines()
                          if line.startswith("AssertionError:")),
    }


def controls(source: str, monitor_path: Path) -> list[dict[str, object]]:
    monitor = monitor_path.read_text(encoding="utf-8")
    mutations = [
        ("wrong_units", "--source", source, ".sh", "b/t; else print 0",
         "b/(t/1000); else print 0", "throughput units:"),
        ("decimal_kib_divisor", "--source", source, ".sh", "bytes_total / 1024.0 /",
         "bytes_total / 1000.0 /", "aggregate KiB units:"),
        ("ignored_cli_status", "--source", source, ".sh",
         '"$binary" serp "$engine" "$f" "$base" >/dev/null',
         '"$binary" serp "$engine" "$f" "$base" >/dev/null || true',
         "command status lost: CLI=17"),
        ("ignored_go_status", "--source", source, ".sh", ') > "$bench_log" 2>&1',
         ') > "$bench_log" 2>&1 || true', "command status lost: CLI=0, Go=19"),
        ("rss_pages_labelled_kib", "--monitor-source", monitor, ".py",
         "rss_pages * PAGE_SIZE // 1024", "rss_pages // 1024", "rss unit conversion:"),
        ("whitespace_stat_split", "--monitor-source", monitor, ".py",
         '        text = path.read_text()\n        fields = text[text.rindex(")") + 1:].split()\n        return int(fields[PPID_INDEX]), int(fields[RSS_PAGES_INDEX])',
         '        fields = path.read_text().split()\n        return int(fields[3]), int(fields[23])',
         "comm with a space:"),
    ]
    receipts: list[dict[str, object]] = []
    with tempfile.TemporaryDirectory(prefix="webfold-perf-controls-") as temporary:
        for label, flag, text, suffix, before, after, assertion in mutations:
            receipts.append(
                run_mutant(label, flag, text, suffix, before, after, assertion, temporary))
    verify(source)
    monitor_cases(monitor_path)
    receipts.append({
        "clean_after_mutants_exit": 0,
        "source_sha256": hashlib.sha256(source.encode()).hexdigest(),
        "monitor_source_sha256": hashlib.sha256(monitor.encode()).hexdigest(),
        "page_size": MONITOR_PAGE_SIZE,
        "verification_sha256": hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
        "scope": "Synthetic arithmetic and status unit verification; no peer speed measurement.",
    })
    return receipts


def resolve_monitor_source(repository: Path, flag: Path | None) -> tuple[Path, str]:
    """Return the monitor under test and its origin: flag, environment, default.

    Precedence is `--monitor-source` then `$WEBFOLD_MONITOR_SOURCE` then the
    in-repository default. Nothing here can change the no-override path.
    """
    if flag is not None:
        return flag, "--monitor-source"
    override = os.environ.get(MONITOR_SOURCE_ENV)
    if override:
        return Path(override), f"${MONITOR_SOURCE_ENV}"
    return repository / DEFAULT_MONITOR_SOURCE, "default"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    repository = Path(__file__).resolve().parents[2]
    historical_source = repository / "bench/webfold/benchmarks/competitive/openserp/scripts/run_perf.sh"
    parser.add_argument("--source", type=Path, default=historical_source)
    parser.add_argument("--monitor-source", type=Path, default=None,
                        help=f"monitor under test; defaults to ${MONITOR_SOURCE_ENV} when set, "
                             f"else {DEFAULT_MONITOR_SOURCE} in this repository")
    parser.add_argument("--controls", action="store_true", help="Require all six disposable mutants to fail")
    parser.add_argument("--receipt", type=Path, help="Write control receipts; requires --controls")
    args = parser.parse_args()
    if args.receipt and not args.controls:
        parser.error("--receipt requires --controls")
    monitor_source, origin = resolve_monitor_source(repository, args.monitor_source)
    if not monitor_source.is_file():
        parser.error(f"monitor under test is not a file (origin {origin}): {monitor_source}")
    source = args.source.read_text(encoding="utf-8")
    verify(source)
    monitor_cases(monitor_source)
    if args.controls:
        receipts = controls(source, monitor_source)
        if args.receipt:
            args.receipt.write_text(json.dumps(receipts, indent=2) + "\n", encoding="utf-8")
        print("PASS: six disposable reporting and process-monitor mutants failed "
              "assertions; restored clean gate passed")
    print(f"monitor under test ({origin}): {monitor_source} "
          f"sha256={hashlib.sha256(monitor_source.read_bytes()).hexdigest()}")
    print("PASS: reporting units and CLI/Go failure propagation; synthetic unit fixtures only")
    print(f"PASS: rss unit conversion: {TREE_PAGES} resident pages at page_size="
          f"{MONITOR_PAGE_SIZE} reported as {TREE_PAGES * MONITOR_PAGE_SIZE // 1024} KiB "
          f"and {TREE_PAGES} pages; synthetic /proc fixture only")
    print("PASS: comm with a space: (my proc) reads the same ppid, rss and tree as a "
          "spaceless comm; synthetic /proc fixture only")


if __name__ == "__main__":
    main()
