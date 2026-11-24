"""Shared helpers for the tool adapters: measured subprocess runs and the common result shape."""
from __future__ import annotations

import os
import signal
import subprocess
import threading
import time
from pathlib import Path

BENCH_DIR = Path(__file__).resolve().parent.parent
TOOLS_DIR = BENCH_DIR / ".tools"
CERT_PATH = BENCH_DIR / ".certs" / "cert.pem"
TIMEOUT_S = 600
SAMPLE_S = 0.1


def result_template() -> dict:
    return {
        "ok": False,
        "exit_code": None,
        "wall_s": None,
        "cpu_s": None,
        "peak_rss_mb": None,
        "tree_peak_rss_mb": None,
        "tree_max_procs": None,
        "findings": [],
        "raw_path": None,
        "error": None,
        "timed_out": False,
        "pages_audited": None,
    }


def child_env(extra: dict | None = None) -> dict:
    """Environment for tool children.

    NODE_EXTRA_CA_CERTS adds the benchmark's self-signed certificate to the trust store. Certificate
    verification stays on. Loopback and the fixture hosts bypass the sandbox proxy.
    """
    env = dict(os.environ)
    env["NODE_EXTRA_CA_CERTS"] = str(CERT_PATH)
    env["NO_PROXY"] = "127.0.0.1,127.0.0.2,localhost,.invalid"
    env["no_proxy"] = env["NO_PROXY"]
    env.setdefault("PLAYWRIGHT_BROWSERS_PATH", "/opt/pw-browsers")
    env["CI"] = "1"
    env["NO_COLOR"] = "1"
    if extra:
        env.update(extra)
    return env


def _tree_rss_kb(root: int) -> tuple[int, int]:
    """Sum of VmRSS, in kB, over root and its live descendants, and how many processes that was.

    Reads /proc once. RSS counts shared pages in every process that maps them, so the sum is an
    upper bound on memory in use.
    """
    parent: dict[int, int] = {}
    for entry in Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        try:
            stat = (entry / "stat").read_text()
            parent[int(entry.name)] = int(stat[stat.rfind(")") + 2:].split()[1])
        except (OSError, IndexError, ValueError):
            continue
    children: dict[int, list[int]] = {}
    for pid, ppid in parent.items():
        children.setdefault(ppid, []).append(pid)
    total, count, stack = 0, 0, [root]
    while stack:
        pid = stack.pop()
        stack.extend(children.get(pid, []))
        if pid not in parent:
            continue
        try:
            for line in (Path("/proc") / str(pid) / "status").read_text().splitlines():
                if line.startswith("VmRSS:"):
                    total += int(line.split()[1])
                    count += 1
                    break
        except (OSError, ValueError):
            continue
    return total, count


class _TreeSampler:
    """Samples the process tree under one pid every SAMPLE_S seconds until stopped."""

    def __init__(self, root: int) -> None:
        self.root = root
        self.peak_kb = 0
        self.max_procs = 0
        self.samples = 0
        self._stop = threading.Event()
        self._thread = threading.Thread(target=self._run, daemon=True)
        self._thread.start()

    def _run(self) -> None:
        while not self._stop.is_set():
            kb, count = _tree_rss_kb(self.root)
            if count:
                self.peak_kb = max(self.peak_kb, kb)
                self.max_procs = max(self.max_procs, count)
                self.samples += 1
            self._stop.wait(SAMPLE_S)

    def stop(self) -> dict:
        self._stop.set()
        self._thread.join(timeout=5)
        return {
            "tree_peak_rss_mb": round(self.peak_kb / 1024.0, 1) if self.samples else None,
            "tree_max_procs": self.max_procs if self.samples else None,
        }


def run_measured(cmd: list[str], cwd: Path, stdout_path: Path, stderr_path: Path,
                 env: dict | None = None, timeout: int = TIMEOUT_S) -> dict:
    """Run cmd in its own process group and measure it.

    Returns exit_code, wall_s, cpu_s (user+system of the child and the descendants it waited for),
    peak_rss_mb (ru_maxrss of the largest process that the child reaped, in MB on Linux),
    tree_peak_rss_mb (largest sum of resident memory over the child and its descendants, sampled from
    /proc every 100 ms; None when the child ended before the first sample), tree_max_procs, timed_out.
    Uses os.wait4 on the direct child, so the figures are per run, not a process-lifetime high water
    mark as RUSAGE_CHILDREN would be.
    """
    cwd.mkdir(parents=True, exist_ok=True)
    stdout_path.parent.mkdir(parents=True, exist_ok=True)
    out_fh = stdout_path.open("wb")
    err_fh = stderr_path.open("wb")
    started = time.monotonic()
    try:
        proc = subprocess.Popen(cmd, cwd=str(cwd), env=env or child_env(), stdout=out_fh, stderr=err_fh,
                                start_new_session=True)
    except OSError as exc:
        out_fh.close()
        err_fh.close()
        return {"exit_code": None, "wall_s": 0.0, "cpu_s": 0.0, "peak_rss_mb": None,
                "tree_peak_rss_mb": None, "tree_max_procs": None, "timed_out": False, "spawn_error": f"{type(exc).__name__}: {exc}"}

    timed_out = {"flag": False}

    def _kill() -> None:
        timed_out["flag"] = True
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass

    timer = threading.Timer(timeout, _kill)
    timer.daemon = True
    timer.start()
    sampler = _TreeSampler(proc.pid)
    try:
        _pid, status, usage = os.wait4(proc.pid, 0)
    finally:
        tree = sampler.stop()
        timer.cancel()
        out_fh.close()
        err_fh.close()
    wall = time.monotonic() - started
    # The group may still hold orphaned helpers (for example a browser). Kill what is left.
    try:
        os.killpg(proc.pid, signal.SIGKILL)
    except ProcessLookupError:
        pass
    proc.returncode = os.waitstatus_to_exitcode(status)
    return {
        "exit_code": proc.returncode,
        "wall_s": round(wall, 3),
        "cpu_s": round(usage.ru_utime + usage.ru_stime, 3),
        "peak_rss_mb": round(usage.ru_maxrss / 1024.0, 1),
        "tree_peak_rss_mb": tree["tree_peak_rss_mb"],
        "tree_max_procs": tree["tree_max_procs"],
        "timed_out": timed_out["flag"],
        "spawn_error": None,
    }


def tail(path: Path, limit: int = 2000) -> str:
    try:
        data = path.read_bytes()
    except OSError:
        return ""
    return data[-limit:].decode("utf-8", "replace")
