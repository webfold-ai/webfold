#!/usr/bin/env python3
"""Write one JSONL sample per interval for a root process and descendants."""
import argparse
import json
import os
import time
from pathlib import Path

def snapshot(root):
    processes = {}
    for entry in Path("/proc").iterdir():
        if not entry.name.isdigit():
            continue
        try:
            fields = (entry / "stat").read_text().split()
            processes[int(entry.name)] = (int(fields[3]), int(fields[23]) // 1024)
        except (FileNotFoundError, PermissionError, ValueError, IndexError):
            continue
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
        try: fds += len(os.listdir(f"/proc/{pid}/fd"))
        except (FileNotFoundError, PermissionError): pass
    return {"utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "root_pid": root, "processes": len(subtree), "rss_kib": sum(processes[pid][1] for pid in subtree if pid in processes), "fds": fds}

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--pid", type=int, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--interval", type=float, default=1.0)
    args = parser.parse_args()
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open("a") as out:
        while True:
            out.write(json.dumps(snapshot(args.pid), sort_keys=True) + "\n")
            out.flush()
            time.sleep(args.interval)
if __name__ == "__main__":
    main()
