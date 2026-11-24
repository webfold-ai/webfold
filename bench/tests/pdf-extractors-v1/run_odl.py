#!/usr/bin/env python3
"""Run the extractors over opendataloader-bench's 200 PDFs; evaluate with that repo's own evaluator.

usage: run_odl.py --repo ODL_CHECKOUT --out PRED_ROOT [--tools a,b] [--timeout 120]
 - output: PRED_ROOT/<tool>/markdown/<doc id>.md + summary.json (evaluator reads engine dirs from PRED_ROOT)
 - runs.jsonl in PRED_ROOT records status/wall per (tool, doc); a failed or timed-out doc gets an empty .md,
   which the evaluator scores 0 on every metric that applies (it is not skipped).
 - then:  cd ODL_CHECKOUT/src && python evaluator.py --ground-truth-dir ../ground-truth/markdown --prediction-root PRED_ROOT
Same env vars and tool table as run_extract.py.
"""
import argparse, json, pathlib, sys
sys.path.insert(0, str(pathlib.Path(__file__).parent))
from run_extract import tools, run_one_wait4, PY

ap = argparse.ArgumentParser()
ap.add_argument("--repo", help="opendataloader-bench checkout (PDFs in REPO/pdfs)")
ap.add_argument("--pdf-dir", help="any directory of PDFs instead of --repo (e.g. the Federal Register of Legislation set)")
ap.add_argument("--out", required=True)
ap.add_argument("--tools")
ap.add_argument("--timeout", type=float, default=120)
ap.add_argument("--limit", type=int, help="first N PDFs only (smoke runs)")
a = ap.parse_args()
repo, out = pathlib.Path(a.repo or "."), pathlib.Path(a.out)
T = tools()
names = a.tools.split(",") if a.tools else list(T)
pdfs = sorted((pathlib.Path(a.pdf_dir) if a.pdf_dir else repo / "pdfs").glob("*.pdf"))[: a.limit]
out.mkdir(parents=True, exist_ok=True)
log = open(out / "runs.jsonl", "a")
PYLIBS = {"pymupdf", "pymupdf4llm", "pdfminer", "pdfplumber", "pdfplumber-stitch", "pypdf", "pypdfium2", "markitdown"}
import subprocess
for n in [x for x in names if x in PYLIBS]:  # in-process batch: see extract_batch.py
    subprocess.run([PY, "-I", str(pathlib.Path(__file__).parent / "extract_batch.py"), n, str(out / n / "markdown"),
                    str(int(a.timeout))] + [str(p) for p in pdfs], check=False)
    (out / n / "markdown" / "runs.jsonl").rename(out / f"runs-{n}.jsonl")
names = [x for x in names if x not in PYLIBS]
for p in pdfs:
    for n in names:
        o, e, status, wall, ut, st, rss, rc = run_one_wait4(T[n](str(p)), a.timeout)
        d = out / n / "markdown"
        d.mkdir(parents=True, exist_ok=True)
        (d / (p.stem + ".md")).write_bytes(o if status == "ok" else b"")
        log.write(json.dumps({"tool": n, "pdf": p.name, "status": status, "rc": rc, "wall_s": round(wall, 4),
                              "peak_rss_mb": round(rss, 1), "out_bytes": len(o)}) + "\n")
        log.flush()
