"""Score ScrapingHub article-extraction-benchmark with its OFFICIAL evaluate.py.

Builds a run directory data/runs/<tag>/ holding the official evaluate.py and
ground-truth.json, plus output/<tool>.json in the documented format
{"version": ..., "output": {id: {"articleBody": text}}}, then runs evaluate.py
unchanged (stdlib only) and collects its JSON output.

Usage: python score_sh.py --out-tag "" --tools webfold,trafilatura,...
"""
import argparse
import gzip
import json
import shutil
import statistics
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent
EXT = HERE.parent
import sys  # noqa: E402
sys.path.insert(0, str(HERE))
import extractors  # noqa: E402  (raw_rejects_summary only; no heavy imports at module level)
SRC = EXT / "data" / "src" / "scrapinghub"
OUT = EXT / "data" / "out"
RES = EXT / "results"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out-tag", default="")
    ap.add_argument("--tools", required=True)
    ap.add_argument("--run-tag", default="sh")
    a = ap.parse_args()

    bench_dir = OUT / ("sh" + (f"-{a.out_tag}" if a.out_tag else ""))
    run = EXT / "data" / "runs" / a.run_tag
    (run / "output").mkdir(parents=True, exist_ok=True)
    shutil.copy(SRC / "evaluate.py", run / "evaluate.py")
    shutil.copy(SRC / "ground-truth.json", run / "ground-truth.json")

    summary = {}
    tools = [t for t in a.tools.split(",") if t and t != "webfold_raw"]
    for tool in tools:
        d = json.load(gzip.open(bench_dir / f"{tool}.json.gz", "rt", encoding="utf-8"))
        preds = {k: {"articleBody": v["text"] or ""} for k, v in d["results"].items()}
        ms = [v["ms"] for v in d["results"].values()]
        version = tool
        (run / "output" / f"{tool}.json").write_text(
            json.dumps({"version": version, "output": preds}), encoding="utf-8")
        meta = d["meta"]
        wall = meta["wall_s"]
        summary[tool] = {"median_ms": round(statistics.median(ms), 2), "mean_ms": round(statistics.mean(ms), 2),
                         "errors": meta["errors"],
                         "runtime": {"median_ms_per_page": round(statistics.median(ms), 2),
                                     "mean_ms_per_page": round(statistics.fmean(ms), 2),
                                     "workers": meta["workers"], "wall_s": wall,
                                     "process_model": meta.get("process_model", f"{meta['workers']} pool workers"),
                                     "pages_per_s": round(len(ms) / wall, 3) if wall else None}}

    # Official scorer, unchanged, run from its own directory.
    subprocess.run(["python3", "evaluate.py", "--output", "scores.json"], cwd=run, check=True)
    scores = json.loads((run / "scores.json").read_text())
    for tool, m in scores.items():
        summary.setdefault(tool, {}).update({k: m[k] for k in ["precision", "recall", "f1", "accuracy"]})
        summary[tool]["f1_std"] = m.get("f1_std")
        summary[tool]["version"] = m.get("version")
    # Keep only the requested tools in the table.
    summary = {t: summary[t] for t in tools if t in summary}  # the tools scored in this call

    RES.mkdir(exist_ok=True)
    name = "scrapinghub" + (f"_{a.out_tag}" if a.out_tag else "")
    # Merge with tools scored earlier for this benchmark (their per-page outputs may have been deleted).
    prev = json.loads((RES / f"{name}.json").read_text(encoding="utf-8")) if (RES / f"{name}.json").exists() else {}
    merged = prev.get("tools", {})
    merged.update(summary)
    out = {"benchmark": "ScrapingHub article-extraction-benchmark",
           "scorer": "official evaluate.py (unchanged), shingle P/R/F1 with bootstrap std",
           "tools": merged}
    if "webfold_raw" in a.tools.split(","):
        out["webfold_raw"] = extractors.raw_rejects_summary(bench_dir.name)
    (RES / f"{name}.json").write_text(json.dumps(out, indent=2, ensure_ascii=False), encoding="utf-8")
    for t, s in summary.items():
        print(f"{t:14s} F1 {s['f1']:.4f} P {s['precision']:.4f} R {s['recall']:.4f} "
              f"acc {s['accuracy']:.3f} median_ms {s['median_ms']}")


if __name__ == "__main__":
    main()
