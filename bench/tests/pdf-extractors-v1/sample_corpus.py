#!/usr/bin/env python3
"""Seeded, stratified sample of allenai/olmOCR-bench PDFs.

Reads olmocr-bench-pdf-tree.json (the dataset file listing, with sizes), picks
N PDFs per category with random.Random(SEED), writes corpus-manifest.json
(names only; sha256 is added by fetch_corpus.py after download).
"""
import json, random, sys, pathlib

SEED = 20260101
DATASET_REV = "54a96a6fb6a2bd3b297e59869491db4d3625b711"  # allenai/olmOCR-bench, lastModified 2026-02-19
PER_CAT = {"arxiv_math": 12, "old_scans_math": 12, "headers_footers": 24,
           "long_tiny_text": 24, "multi_column": 24, "tables": 24, "old_scans": 24}
here = pathlib.Path(__file__).parent
tree = json.load(open(here / "olmocr-bench-pdf-tree.json"))
by_cat = {}
for e in tree:
    cat = e["path"].split("/")[2]
    by_cat.setdefault(cat, []).append(e)
rng = random.Random(SEED)
out = []
for cat in sorted(PER_CAT):
    items = sorted(by_cat[cat], key=lambda e: e["path"])
    for e in sorted(rng.sample(items, PER_CAT[cat]), key=lambda e: e["path"]):
        out.append({"path": e["path"], "category": cat, "size": e["size"]})
json.dump({"dataset": "allenai/olmOCR-bench", "dataset_rev": DATASET_REV, "seed": SEED, "per_category": PER_CAT,
           "pdfs": out}, open(here / "corpus-manifest.json", "w"), indent=1)
print(len(out), "pdfs", sum(e["size"] for e in out) / 1e6, "MB")
