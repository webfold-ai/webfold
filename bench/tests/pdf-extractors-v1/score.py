#!/usr/bin/env python3
"""Score extractor outputs with allenai/olmocr's bench tests (vendored under vendor/olmocr, see vendor/OLMOCR_SHA).

usage: score.py --work WORK --out OUT [--tools a,b] [--math auto|on|off] [--results results.json]
Aggregation copies olmocr/bench/benchmark.py:
 * every test of a sampled PDF is evaluated against OUT/<tool>/<pdf stem>_pg1_repeat1.md
 * a missing output file fails the test; one BaselineTest is added per PDF without an explicit one
   (non-blank, no repeated n-grams, no CJK/emoji) and counts as its own group "baseline"
 * overall = unweighted mean of the per-jsonl-group pass rates (baseline group included)
 * 95% CI from olmocr's grouped bootstrap (1000 resamples)
Differences, all deliberate (see METHOD.md): every test of a PDF whose extractor exited non-zero or timed
out is forced to fail (an empty output would otherwise pass "text absent" tests).  Math groups need KaTeX
rendered in Chromium; without katex.min.js/css they are skipped and reported "not run".
"""
import argparse, collections, json, os, pathlib, shutil, sys, tempfile

here = pathlib.Path(__file__).parent
ap = argparse.ArgumentParser()
ap.add_argument("--work", required=True)
ap.add_argument("--out", required=True)
ap.add_argument("--tools")
ap.add_argument("--math", default="auto", choices=["auto", "on", "off"])
ap.add_argument("--katex-dir", default=os.environ.get("KATEX_DIR", ""))
ap.add_argument("--results", default=None)
ap.add_argument("--groups", help="comma list of jsonl names (e.g. old_scans,long_tiny_text): score only these test groups (subset runs; overall is then over these groups only)")
ap.add_argument("--chromium", default=os.environ.get("CHROMIUM_BIN", "/opt/pw-browsers/chromium-1243/chrome-linux64/chrome"))
a = ap.parse_args()

# Runtime copy of the vendored scorer so katex files can sit next to render.py without touching the repo.
rt = pathlib.Path(tempfile.mkdtemp(prefix="olmocr-rt-"))
if not (here / "vendor" / "olmocr" / "bench").is_dir():
    sys.exit("vendor/olmocr is not stored in this repository; fetch it from allenai/olmocr (pinned in bench/SOURCES.toml):\n"
             "  cd bench && cargo run -p bench-fetch -- fetch olmocr-bench-vendor")
shutil.copytree(here / "vendor" / "olmocr", rt / "olmocr")
(rt / "olmocr" / "bench" / "report.py").write_text("def generate_html_report(*a, **k):\n    pass\n")
kdir = pathlib.Path(a.katex_dir) if a.katex_dir else None
have_katex = bool(kdir and (kdir / "katex.min.js").exists() and (kdir / "katex.min.css").exists())
math_on = {"auto": have_katex, "on": True, "off": False}[a.math]
if math_on and not have_katex:
    sys.exit("--math on needs --katex-dir with katex.min.js and katex.min.css")
if have_katex:
    for n in ("katex.min.js", "katex.min.css"):
        shutil.copy(kdir / n, rt / "olmocr" / "bench" / "katex" / n)
sys.path.insert(0, str(rt))

if math_on:  # use the preinstalled Chromium (the pip playwright wants a different build) and run as root
    from playwright.sync_api import BrowserType
    _launch = BrowserType.launch
    def launch(self, **kw):
        kw.setdefault("executable_path", a.chromium)
        kw.setdefault("args", ["--no-sandbox"])
        return _launch(self, **kw)
    BrowserType.launch = launch

from concurrent.futures import ThreadPoolExecutor
from olmocr.bench.tests import BaselineTest, load_tests
from olmocr.bench.utils import calculate_bootstrap_ci

work, out = pathlib.Path(a.work), pathlib.Path(a.out)
MATH = {"arxiv_math.jsonl", "old_scans_math.jsonl"}
tests, group = [], {}
skipped_math = False
only = {g if g.endswith(".jsonl") else g + ".jsonl" for g in a.groups.split(",")} if a.groups else None
for jl in sorted((work / "bench_data").glob("*.jsonl")):
    if only and jl.name not in only:
        continue
    if jl.name in MATH and not math_on:
        skipped_math = True
        continue
    for t in load_tests(str(jl)):
        tests.append(t)
        group[t.id] = jl.name
pdfs = sorted({t.pdf for t in tests})
for pdf in pdfs:
    if not any(t.type == "baseline" for t in tests if t.pdf == pdf):
        b = BaselineTest(id=f"{pdf}_baseline", pdf=pdf, page=1, type="baseline")
        tests.append(b)
        group[b.id] = "baseline"
    # explicit baseline tests in a jsonl count in the "baseline" group too (benchmark.py keeps them in their jsonl;
    # we follow benchmark.py exactly: they stay in their own jsonl group)

runs = collections.defaultdict(dict)
rf = out / "runs.jsonl"
if rf.exists():
    for l in rf.read_text().splitlines():
        r = json.loads(l)
        if r["round"] == 0:
            runs[r["tool"]][r["pdf"]] = r["status"]
tools = a.tools.split(",") if a.tools else sorted(d.name for d in out.iterdir() if d.is_dir())

results, per_test = {}, {}
for tool in tools:
    def one(t):
        stem = os.path.splitext(t.pdf)[0]
        p = out / tool / f"{stem}_pg1_repeat1.md"
        status = runs[tool].get(t.pdf, "ok")
        if not p.exists():
            return False, "missing output"
        if status != "ok":
            return False, f"extractor {status}"
        try:
            ok, why = t.run(p.read_text(encoding="utf-8", errors="replace"))
            return bool(ok), why
        except Exception as e:  # same as benchmark.py: a raising test is a failed test
            return False, f"test error: {e!r}"
    with ThreadPoolExecutor(max_workers=min(os.cpu_count() or 1, 8)) as ex:
        res = list(ex.map(one, tests))
    g = collections.defaultdict(lambda: [0, 0])
    by_type = collections.defaultdict(lambda: [0, 0])
    scores, sizes, rows = [], [], []
    for t, (ok, why) in zip(tests, res):
        g[group[t.id]][1] += 1
        g[group[t.id]][0] += ok
        by_type[t.type][1] += 1
        by_type[t.type][0] += ok
        rows.append({"id": t.id, "pdf": t.pdf, "group": group[t.id], "type": t.type, "pass": ok, "why": "" if ok else why[:300]})
    ordered = sorted(g)
    scores = [float(r["pass"]) for gname in ordered for r in rows if r["group"] == gname]
    sizes = [g[x][1] for x in ordered]
    rates = {k: v[0] / v[1] for k, v in g.items()}
    overall = sum(rates.values()) / len(rates)
    lo, hi = calculate_bootstrap_ci(scores, n_bootstrap=1000, ci_level=0.95, splits=sizes)
    results[tool] = {
        "overall": overall, "ci95": [lo, hi], "n_tests": len(tests),
        "groups": {k: {"passed": v[0], "total": v[1], "rate": v[0] / v[1]} for k, v in sorted(g.items())},
        "by_type": {k: {"passed": v[0], "total": v[1], "rate": v[0] / v[1]} for k, v in sorted(by_type.items())},
        "extractor_failures": sorted(p for p, s in runs[tool].items() if s != "ok"),
    }
    per_test[tool] = rows
    print(f"{tool:20s} {overall*100:5.1f}%  [{lo*100:.1f}, {hi*100:.1f}]  " +
          "  ".join(f"{k.replace('.jsonl','')}={v[0]}/{v[1]}" for k, v in sorted(g.items())), flush=True)

if skipped_math:
    print("math groups (arxiv_math, old_scans_math): NOT RUN (no KaTeX)", file=sys.stderr)
rp = pathlib.Path(a.results) if a.results else out / "scores.json"
json.dump({"math_run": math_on, "pdf_count": len(pdfs), "tools": results}, open(rp, "w"), indent=1)
with open(rp.with_name(rp.stem + "-per-test.jsonl"), "w") as f:
    for tool, rows in per_test.items():
        for r in rows:
            f.write(json.dumps({"tool": tool, **r}) + "\n")
shutil.rmtree(rt, ignore_errors=True)
