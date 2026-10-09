#!/usr/bin/env python3
"""Write one JSONL sample per interval for a root process and descendants.

`/proc/<pid>/stat` field 24 is a resident **page** count, so it is converted to
KiB with the page size reported by the running kernel, once, at the emit site.
`rss_pages` is carried alongside `rss_kib` so the conversion stays auditable.
"""
import argparse
import json
import os
import time
from pathlib import Path

PAGE_SIZE = os.sysconf("SC_PAGE_SIZE")
# Indices into the tokens that follow the closing ")" of `comm`: field 4 is ppid
# and field 24 is rss, so a field number N has index N - 3 there.
PPID_INDEX = 1
RSS_PAGES_INDEX = 21


def read_stat(path):
    """Return (ppid, rss_pages) for one `stat` file, or None when unreadable.

    `comm` is parenthesised and may contain spaces, parentheses and newlines, so
    the tokens are taken after its last ")" rather than by splitting the line.
    """
    try:
        text = path.read_text()
        fields = text[text.rindex(")") + 1:].split()
        return int(fields[PPID_INDEX]), int(fields[RSS_PAGES_INDEX])
    except (OSError, ValueError, IndexError):
        return None


def snapshot(root, proc_root=Path("/proc")):
    processes = {}
    for entry in proc_root.iterdir():
        if not entry.name.isdigit():
            continue
        stat = read_stat(entry / "stat")
        if stat is not None:
            processes[int(entry.name)] = stat
    children = {}
    for pid, (ppid, _) in processes.items():
        children.setdefault(ppid, []).append(pid)
    subtree, pending = set(), [root]
    while pending:
        pid = pending.pop()
        if pid not in subtree:
            subtree.add(pid)
            pending.extend(children.get(pid, []))
    fds = 0
    for pid in subtree:
        try: fds += len(os.listdir(f"{proc_root}/{pid}/fd"))
        except OSError: pass
    rss_pages = sum(processes[pid][1] for pid in subtree if pid in processes)
    return {"utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "root_pid": root, "processes": len(subtree), "rss_pages": rss_pages, "rss_kib": rss_pages * PAGE_SIZE // 1024, "fds": fds}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--pid", type=int, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--interval", type=float, default=1.0)
    parser.add_argument("--proc-root", type=Path, default=Path("/proc"),
                        help="read process state from this root; a /proc-shaped fixture is "
                             "how tools/webfold/verify_perf_units.py pins the unit conversion")
    args = parser.parse_args()
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open("a") as out:
        while True:
            out.write(json.dumps(snapshot(args.pid, args.proc_root), sort_keys=True) + "\n")
            out.flush()
            time.sleep(args.interval)
if __name__ == "__main__":
    main()
