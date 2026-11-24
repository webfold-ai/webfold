"""Mozilla readability.js baseline (WCXB paper's 'Readability', reference [2] mozilla/readability).

Usage: python -I run_readability_js.py --bench wcxb_test [--out-tag ""]
Pages are decoded in Python with the same decoder as every other tool, then passed to
readability_js_batch.mjs (node + @mozilla/readability 0.6.0 + jsdom 29.1.1) as JSON lines.
Writes data/out/<bench>/readability_js.json.gz in the same format as run_extract.py.
"""
import argparse
import gzip
import json
import shutil
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import datasets  # noqa: E402
import extractors  # noqa: E402

EXT = HERE.parent
OUT = EXT / "data" / "out"
NODE_DIR = EXT / "data" / "node"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bench", required=True)
    ap.add_argument("--out-tag", default="")
    a = ap.parse_args()
    items = datasets.BENCHES[a.bench]()
    payload = []
    for it in items:
        payload.append(json.dumps({"id": it["id"], "html": extractors.read_html(it["path"])}))
    # ESM imports resolve from the script's own directory, so the script runs next to node_modules.
    script = NODE_DIR / "readability_js_batch.mjs"
    shutil.copy(HERE / "readability_js_batch.mjs", script)
    t0 = time.perf_counter()
    proc = subprocess.run(["node", str(script)], input="\n".join(payload) + "\n",
                          capture_output=True, text=True, cwd=str(NODE_DIR))
    wall = time.perf_counter() - t0
    if proc.returncode != 0:
        raise SystemExit(f"node failed: {proc.stderr[:500]}")
    res = {}
    for line in proc.stdout.split("\n"):  # not splitlines(): JSON may hold U+2028
        if line.strip():
            r = json.loads(line)
            res[r["id"]] = {"text": r["text"], "md": None, "ms": wall * 1000.0 / max(1, len(items)),
                            "error": r["error"], "extra": None}
    outdir = OUT / (a.bench + (f"-{a.out_tag}" if a.out_tag else ""))
    outdir.mkdir(parents=True, exist_ok=True)
    meta = {"bench": a.bench, "n_items": len(items), "tool": "readability_js",
            "versions": {"@mozilla/readability": "0.6.0", "jsdom": "29.1.1"},
            "wall_s": round(wall, 2), "errors": sum(1 for r in res.values() if r["error"]),
            "workers": 1, "process_model": "one node process, batch of all pages (not comparable to pool runs)",
            "note": "ms per page is the batch wall time divided by pages"}
    with gzip.open(outdir / "readability_js.json.gz", "wt", encoding="utf-8") as f:
        json.dump({"meta": meta, "results": res}, f, ensure_ascii=False)
    print(f"{a.bench} readability_js: {len(res)} items, {meta['errors']} errors, wall {wall:.1f}s")


if __name__ == "__main__":
    main()
