#!/usr/bin/env python3
"""Cross-engine comparison from one or more run directories (rows are merged by engine).

The harness scores a run only when it covers the whole published roster; this reads the per-task rows directly, so engines
that were run separately (or a local engine against the same tasks) compare on the same task ids.

    python3 tools/compare_engines.py runs/full_3engine runs/full_webfold [--focus webfold] [-o report.md]

Prints: per-engine task success (pass / all rows, `unsupported` and `infra` reported separately), per-subset success, and for
`--focus` the tasks the focus engine fails that every other engine passes, grouped by subset and failure class.
"""
import argparse, collections, json, pathlib, sys

ap = argparse.ArgumentParser()
ap.add_argument("runs", nargs="+")
ap.add_argument("--focus", default="webfold")
ap.add_argument("-o", "--output")
args = ap.parse_args()

rows = {}  # (engine, task_id) -> row
for run in args.runs:
    for line in pathlib.Path(run, "results.jsonl").read_text().splitlines():
        r = json.loads(line)
        rows[(r["engine"], r["task_id"])] = r
engines = sorted({e for e, _ in rows}, key=lambda e: ("chrome", "moli", "lightpanda", "obscura", "webfold").index(e) if e in ("chrome", "moli", "lightpanda", "obscura", "webfold") else 99)
tasks = sorted({t for _, t in rows})
subset = {t: next(r["subset_id"] for (e, tt), r in rows.items() if tt == t) for t in tasks}
out = []
w = out.append


def rate(n, d):
    return f"{100 * n / d:.1f}%" if d else "-"


w("## Task success by engine\n")
w("| Engine | Tasks | Pass | Fail | Unsupported | Crash/timeout/infra | Success |")
w("|:--|--:|--:|--:|--:|--:|--:|")
for e in engines:
    c = collections.Counter(r["status"] for (ee, _), r in rows.items() if ee == e)
    n = sum(c.values())
    other = n - c["pass"] - c["fail"] - c["unsupported"]
    w(f"| {e} | {n} | {c['pass']} | {c['fail']} | {c['unsupported']} | {other} | **{rate(c['pass'], n)}** |")

w("\n## Success by subset\n")
subs = sorted(set(subset.values()))
w("| Subset | Tasks | " + " | ".join(engines) + " |")
w("|:--|--:|" + "--:|" * len(engines))
for s in subs:
    ts = [t for t in tasks if subset[t] == s]
    cells = []
    for e in engines:
        rs = [rows[(e, t)] for t in ts if (e, t) in rows]
        cells.append(rate(sum(r["status"] == "pass" for r in rs), len(rs)))
    w(f"| {s} | {len(ts)} | " + " | ".join(cells) + " |")

if args.focus in engines:
    others = [e for e in engines if e != args.focus]
    gap = [t for t in tasks if (args.focus, t) in rows and rows[(args.focus, t)]["status"] != "pass"
           and others and all((e, t) in rows and rows[(e, t)]["status"] == "pass" for e in others)]
    w(f"\n## Tasks {args.focus} does not pass that every other engine passes: {len(gap)}\n")
    by = collections.defaultdict(list)
    for t in gap:
        r = rows[(args.focus, t)]
        f = r.get("failure") or {}
        cls = f.get("class") if isinstance(f, dict) else str(f)
        by[(subset[t], r["status"], cls)].append(t)
    w("| Subset | Status | Class | Tasks | Examples |")
    w("|:--|:--|:--|--:|:--|")
    for (s, st, cls), ts in sorted(by.items(), key=lambda kv: -len(kv[1])):
        w(f"| {s} | {st} | {cls} | {len(ts)} | {', '.join(ts[:3])} |")
    only = [t for t in tasks if (args.focus, t) in rows and rows[(args.focus, t)]["status"] == "pass"
            and others and all((e, t) in rows and rows[(e, t)]["status"] != "pass" for e in others)]
    w(f"\n{args.focus} passes {len(only)} tasks that every other engine fails.")
text = "\n".join(out) + "\n"
if args.output:
    pathlib.Path(args.output).write_text(text)
print(text)
