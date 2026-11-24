"""Process-tree sampling for one measured child (Linux, /proc, standard library only).

`run_measured` (from the sibling benchmark) reports wait4 figures for the direct child only. wait4's
ru_maxrss is the largest single process in the child's reaped tree, not the sum, and Chromium's
processes that are killed rather than reaped are missing from its CPU figure. This module samples the
whole tree from /proc every 100 ms while the child runs and reports:

- tree_peak_rss_mb: the largest sum of VmRSS over all live processes in the tree at any sample. RSS
  double-counts shared pages, so this is an upper bound on memory in use, not a precise figure.
- tree_cpu_s: utime+stime+cutime+cstime of the root at its last sample before exit. cutime/cstime hold
  the CPU of the root's reaped descendants, so this covers the tree as far as the root saw it. The last
  100 ms before exit can be missing.
- tree_max_procs: the largest number of live processes seen in one sample.

The root is the new child of this process that appears after the run starts (run_measured spawns it
from this process and waits on it in a thread, so no other child exists during a run).
"""
from __future__ import annotations

import os
import threading
import time
from pathlib import Path

CLK_TCK = os.sysconf("SC_CLK_TCK") if hasattr(os, "sysconf") else 100
SAMPLE_S = 0.1


def _proc_table() -> dict[int, dict]:
    """pid -> {ppid, ticks (utime+stime+cutime+cstime), rss_kb} for every readable process."""
    table: dict[int, dict] = {}
    for entry in Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        try:
            stat = (entry / "stat").read_text()
        except OSError:
            continue
        # The command name is in parentheses and may contain spaces; split after the last ')'.
        rest = stat[stat.rfind(")") + 2:].split()
        try:
            ppid = int(rest[1])
            utime, stime, cutime, cstime = (int(rest[i]) for i in (11, 12, 13, 14))
        except (IndexError, ValueError):
            continue
        rss_kb = 0
        try:
            for line in (entry / "status").read_text().splitlines():
                if line.startswith("VmRSS:"):
                    rss_kb = int(line.split()[1])
                    break
        except (OSError, ValueError):
            pass
        table[int(entry.name)] = {"ppid": ppid, "ticks": utime + stime + cutime + cstime, "rss_kb": rss_kb}
    return table


def _descendants(table: dict[int, dict], root: int) -> list[int]:
    children: dict[int, list[int]] = {}
    for pid, info in table.items():
        children.setdefault(info["ppid"], []).append(pid)
    out, stack = [], [root]
    while stack:
        pid = stack.pop()
        if pid in table:
            out.append(pid)
        stack.extend(children.get(pid, []))
    return out


class TreeSampler:
    """Samples the tree of the first new child of this process. Use start() and stop()."""

    def __init__(self) -> None:
        self._stop = threading.Event()
        self._thread: threading.Thread | None = None
        self._baseline: set[int] = set()
        self.root: int | None = None
        self.peak_rss_kb = 0
        self.max_procs = 0
        self.last_root_ticks: int | None = None
        self.samples = 0

    def _children_of_me(self, table: dict[int, dict]) -> list[int]:
        me = os.getpid()
        return [pid for pid, info in table.items() if info["ppid"] == me]

    def _run(self) -> None:
        while not self._stop.is_set():
            table = _proc_table()
            if self.root is None:
                new = [p for p in self._children_of_me(table) if p not in self._baseline]
                if new:
                    self.root = new[0]
            if self.root is not None and self.root in table:
                tree = _descendants(table, self.root)
                rss = sum(table[p]["rss_kb"] for p in tree)
                self.peak_rss_kb = max(self.peak_rss_kb, rss)
                self.max_procs = max(self.max_procs, len(tree))
                self.last_root_ticks = table[self.root]["ticks"]
                self.samples += 1
            self._stop.wait(SAMPLE_S)

    def start(self) -> "TreeSampler":
        self._baseline = set(self._children_of_me(_proc_table()))
        self._thread = threading.Thread(target=self._run, daemon=True)
        self._thread.start()
        return self

    def stop(self) -> dict:
        self._stop.set()
        if self._thread:
            self._thread.join(timeout=5)
        cpu = None
        if self.last_root_ticks is not None:
            cpu = round(self.last_root_ticks / CLK_TCK, 3)
        return {
            "tree_peak_rss_mb": round(self.peak_rss_kb / 1024.0, 1) if self.samples else None,
            "tree_cpu_s": cpu,
            "tree_max_procs": self.max_procs if self.samples else None,
            "tree_samples": self.samples,
        }


def kill_lighthouse_chrome(marker: str = "/tmp/lighthouse.") -> int:
    """SIGKILL any Chrome left behind by a Lighthouse run (chrome-launcher's user-data-dir marker).

    Only processes whose command line carries the marker are touched. Returns how many were killed.
    """
    import signal

    killed = 0
    for entry in Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        try:
            cmd = (entry / "cmdline").read_bytes().replace(b"\0", b" ").decode("utf-8", "replace")
        except OSError:
            continue
        if marker in cmd and "chrome" in cmd:
            try:
                os.kill(int(entry.name), signal.SIGKILL)
                killed += 1
            except OSError:
                pass
    if killed:
        time.sleep(0.2)
    return killed
