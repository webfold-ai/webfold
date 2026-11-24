#!/usr/bin/env python3
"""Published WCEB reference values, recomputed from the Webis per-page ROUGE-LSum outputs.

The WCEB repository (chatnoir-eu/web-content-extraction-benchmark, Bevendorff et al. 2023) publishes
per-page ROUGE-LSum precision/recall/F1 for every tool in metrics-computed/rouge/<subset>/rouge_<tool>.csv.
This script reads the trafilatura and readability files for all 8 sub-datasets and writes the per-subset
mean and median F1 and the macro mean (mean of the 8 subset means, as the paper's macro row) to
results/calibration_wceb_published.json. Nothing is typed in by hand.

Usage: python -I calib_wceb_published.py [--webis-dir DIR]
DIR defaults to $WEBIS_DIR, else the metrics-computed/rouge tree found under the session scratch
(an earlier scouting extraction, not part of data/, not fetched in round 2).
"""
import argparse
import csv
import json
import os
import statistics
from pathlib import Path

HERE = Path(__file__).resolve().parent
EXT = HERE.parent
SUBS = ["cetd", "cleaneval", "cleanportaleval", "dragnet", "google-trends-2017", "l3s-gn1", "readability",
        "scrapinghub"]
TOOLS = ["trafilatura", "readability"]
# Local copy of the 16 per-page CSVs (trafilatura, readability x 8 subsets), made from the Webis
# metrics-computed/rouge tree of the scouting extraction. data/ is gitignored; the committed
# results/calibration_wceb_published.json is the durable record of these values.
DEFAULT = Path(os.environ.get("WEBIS_DIR", str(EXT / "data" / "webis_rouge")))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--webis-dir", type=Path, default=DEFAULT)
    a = ap.parse_args()
    out = {"source": "chatnoir-eu/web-content-extraction-benchmark metrics-computed/rouge, per-page ROUGE-LSum F1",
           "dir": str(a.webis_dir), "macro_note": "macro = mean of the 8 subset means (paper macro row)",
           "tools": {}}
    for tool in TOOLS:
        per = {}
        for sub in SUBS:
            with open(a.webis_dir / sub / f"rouge_{tool}.csv", encoding="utf-8") as f:
                f1 = [float(r["f1"]) for r in csv.DictReader(f)]
            per[sub] = {"n": len(f1), "mean_f1": round(statistics.fmean(f1), 4),
                        "median_f1": round(statistics.median(f1), 4)}
        out["tools"][tool] = {"per_subset": per,
                              "macro_mean_f1": round(statistics.fmean(v["mean_f1"] for v in per.values()), 4)}
    dst = EXT / "results" / "calibration_wceb_published.json"
    dst.write_text(json.dumps(out, indent=2), encoding="utf-8")
    for tool in TOOLS:
        print(tool, {s: v["mean_f1"] for s, v in out["tools"][tool]["per_subset"].items()},
              "macro", out["tools"][tool]["macro_mean_f1"])


if __name__ == "__main__":
    main()
