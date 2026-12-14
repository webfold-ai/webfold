#!/usr/bin/env python3
"""Re-run the extraction numbers the README states, on whatever machine this runs on.

Every figure is printed with the machine it was measured on, so a later run can be
compared with this one. Nothing is hard-coded: fixtures come from the repository,
and the binary is whatever --bin points at.

    python3 benchmarks/rerun/extract.py --bin target/release/webfold

Writes a plain-text receipt to stdout. Exit 0 when every check passes, 1 otherwise.
"""
import argparse
import glob
import json
import os
import platform
import statistics
import subprocess
import sys
import time


def container_kind():
    try:
        env = open("/proc/1/environ", "rb").read()
    except OSError:
        env = b""
    for name in (b"container=lxc", b"container=podman", b"container=docker"):
        if name in env:
            return name.split(b"=", 1)[1].decode()
    if os.path.exists("/.dockerenv"):
        return "docker"
    return "none"


def machine():
    cores = os.cpu_count() or 0
    mem_kb = 0
    try:
        for line in open("/proc/meminfo"):
            if line.startswith("MemTotal:"):
                mem_kb = int(line.split()[1])
    except OSError:
        pass
    rustc = subprocess.run(["rustc", "--version"], capture_output=True, text=True)
    os_release = "unknown"
    try:
        for line in open("/etc/os-release"):
            if line.startswith("PRETTY_NAME="):
                os_release = line.split("=", 1)[1].strip().strip('"')
    except OSError:
        pass
    return {
        "os": os_release,
        "machine": platform.machine(),
        "cores": cores,
        "mem_total_mb": round(mem_kb / 1024),
        "container": container_kind(),
        "rustc": rustc.stdout.strip() if rustc.returncode == 0 else "not on PATH",
    }


def run(binary, args, timeout=120):
    start = time.perf_counter()
    proc = subprocess.run([binary] + args, capture_output=True, text=True, timeout=timeout)
    return proc, (time.perf_counter() - start) * 1000.0


def timed(binary, args, n):
    samples = []
    for _ in range(n):
        proc, ms = run(binary, args)
        if proc.returncode != 0:
            return None, proc
        samples.append(ms)
    return samples, None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bin", required=True)
    ap.add_argument("--fixtures", default="examples/fixtures")
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--out", default=None)
    args = ap.parse_args()
    binary = os.path.abspath(args.bin)
    shown = (os.path.relpath(binary, os.getcwd()) if binary.startswith(os.getcwd() + os.sep)
             else os.path.basename(binary))
    m = machine()
    lines = []
    failures = []

    def say(s=""):
        lines.append(s)
        print(s)

    say("# webfold extraction re-run")
    say()
    say(f"date: {time.strftime('%Y-%m-%dT%H:%M:%SZ', time.gmtime())}")
    say(f"binary: {shown}")
    for k, v in m.items():
        say(f"{k}: {v}")
    say()

    proc, _ = run(binary, ["--version"])
    say(f"version: {proc.stdout.strip() or proc.stderr.strip()}")
    say()

    # 1. Process cold start: one process, no page work.
    samples, err = timed(binary, ["--version"], 50)
    if err:
        failures.append("--version failed")
        say("cold start: FAILED")
    else:
        say(f"cold start (webfold --version, 50 runs): median {statistics.median(samples):.2f} ms, "
            f"min {min(samples):.2f} ms")
    say()

    # 2. One fixture document, one process per call.
    one = os.path.join(args.fixtures, "cli-examples", "article.html")
    samples, err = timed(binary, ["md", one], 30)
    if err:
        failures.append(f"md {one} failed")
        say(f"md {one}: FAILED")
    else:
        say(f"md {one} (30 runs): median {statistics.median(samples):.2f} ms, min {min(samples):.2f} ms")
    say()

    # 3. Throughput over every committed example HTML fixture, one process per document.
    fixtures = sorted(glob.glob(os.path.join(args.fixtures, "**", "*.html"), recursive=True))
    rounds = []
    failed = {}
    empty = []
    for _ in range(args.runs):
        start = time.perf_counter()
        for f in fixtures:
            proc, _ = run(binary, ["md", f])
            if proc.returncode != 0:
                failed[f] = proc.returncode
            elif not proc.stdout.strip():
                empty.append(f)
        rounds.append(len(fixtures) / (time.perf_counter() - start))
    say(f"extraction throughput ({len(fixtures)} HTML fixtures, one process per document, "
        f"{args.runs} rounds): " + ", ".join(f"{r:.1f}" for r in rounds) +
        f" docs/s; median {statistics.median(rounds):.1f} docs/s")
    if empty:
        say(f"  fixtures with an empty result (exit 0): {len(set(empty))} distinct, "
            f"{len(empty)} calls across the rounds")
    if failed:
        say(f"  fixtures that exited non-zero: {len(failed)}")
        for f, code in sorted(failed.items()):
            say(f"    exit {code}: {f}")
        failures.append(f"{len(failed)} fixtures exited non-zero")
    say()

    # 4. The offline CLI examples in docs/cli-examples.md that this checkout can run.
    checks = [
        ("md", ["md", one]),
        ("scrape file --json", ["scrape", one, "--json"]),
        ("crawl a directory", ["crawl", os.path.join(args.fixtures, "cli-examples", "site")]),
        ("pdf", ["pdf", os.path.join(args.fixtures, "cli-examples", "doc.pdf")]),
        ("webmcp", ["webmcp", os.path.join(args.fixtures, "cli-examples", "webmcp.html")]),
    ]
    say("CLI examples (offline):")
    for name, argv in checks:
        try:
            env = dict(os.environ, WEBFOLD_EMIT="1") if name.startswith("crawl") else None
            start = time.perf_counter()
            proc = subprocess.run([binary] + argv, capture_output=True, text=True,
                                  timeout=120, env=env)
            ms = (time.perf_counter() - start) * 1000.0
            ok = proc.returncode == 0 and bool((proc.stdout or "").strip())
            say(f"  {'ok  ' if ok else 'FAIL'} {name}: exit {proc.returncode}, "
                f"{len(proc.stdout)} bytes stdout, {ms:.0f} ms")
            if not ok:
                failures.append(f"CLI example failed: {name}")
        except subprocess.TimeoutExpired:
            say(f"  FAIL {name}: timed out")
            failures.append(f"CLI example timed out: {name}")
    say()

    say(f"failures: {len(failures)}")
    for f in failures:
        say(f"  - {f}")
    text = "\n".join(lines) + "\n"
    if args.out:
        os.makedirs(os.path.dirname(args.out), exist_ok=True)
        open(args.out, "w").write(text)
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
