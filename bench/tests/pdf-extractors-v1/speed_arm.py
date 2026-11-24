#!/usr/bin/env python3
"""Speed + text-fidelity arm on the py-pdf/benchmarks "read" corpus (14 born-digital PDFs).

Follows py-pdf/benchmarks `benchmark.py` for the libraries it has (same extraction functions, same
`measure()` = shortest of 3 wall-clock runs, same `calibration_workload()` normalisation, same
`postprocess()` + Levenshtein ratio against read/extraction-ground-truth), and adds the CLI tools under
test as subprocess rows.  The in-process libraries are timed in one warm interpreter (import cost excluded, as
in py-pdf); the CLI rows (pdftotext, webfold, lit) include process start-up, so they are NOT comparable
to the in-process rows; both columns are reported.

usage: speed_arm.py --pybench PY_PDF_BENCHMARKS_CHECKOUT --out out.json [--tools a,b] [--docs n]
 env: WEBFOLD_BIN, LIT_BIN
"""
import argparse, hashlib, json, os, pathlib, platform, subprocess, sys, tempfile, time, statistics

ap = argparse.ArgumentParser()
ap.add_argument("--pybench", required=True)
ap.add_argument("--out", required=True)
ap.add_argument("--tools")
ap.add_argument("--docs", type=int)
a = ap.parse_args()
root = pathlib.Path(a.pybench).resolve()
os.chdir(root)
(root / "pdfs").mkdir(exist_ok=True)
sys.path.insert(0, str(root))
src = (root / "benchmark.py").read_text()
import re
docs_spec = re.findall(r'Document\(\s*name="([^"]+)",\s*url=(f?"[^"]+"),\s*sha256="([0-9a-f]+)"', src)
SAMPLE = re.search(r'SAMPLE_FILES = "([^"]+)"', src).group(1)
from pdf_benchmark.calibration import calibration_workload, REFERENCE_SECONDS
from pdf_benchmark.data_structures import Document
from pdf_benchmark import library_code as L
from pdf_benchmark.text_extraction_post_processing import postprocess
from Levenshtein import ratio

WEBFOLD = os.environ.get("WEBFOLD_BIN", "webfold")
LIT = os.environ.get("LIT_BIN", "lit")

def cli(cmd_for):
    def f(data):
        with tempfile.NamedTemporaryFile(suffix=".pdf") as t:
            t.write(data); t.flush()
            r = subprocess.run(cmd_for(t.name), capture_output=True, timeout=600)
        return r.stdout.decode("utf8", "replace")
    return f

def pages_by_marker(text):  # webfold emits no page markers in native mode: whole text, one "page"
    return [text]

LIBS = {  # name -> (kind, function returning list[str] pages)
    "pypdfium2": ("lib", L.pdfium_get_text),
    "pymupdf": ("lib", L.pymupdf_get_text),
    "pypdf": ("lib", L.pypdf_get_text),
    "pdfminer": ("lib", L.pdfminer_get_text),
    "pdfplumber": ("lib", L.pdfplubmer_get_text),
    "pdftotext": ("cli", L.pdftotext_get_text),  # py-pdf's own subprocess wrapper
    "webfold-native": ("cli", lambda d: pages_by_marker(cli(lambda p: [WEBFOLD, "pdf", p, "--no-ocr"])(d))),
    "sd-native": ("cli", lambda d: pages_by_marker(cli(lambda p: [os.environ.get("SD_NATIVE_BIN", "pdf_markdown"), "-", p])(d))),
    "liteparse-text": ("cli", lambda d: L.split_pages(cli(lambda p: [LIT, "parse", p, "--format", "text", "--no-ocr", "-q"])(d))),
    "liteparse-md": ("cli", lambda d: pages_by_marker(cli(lambda p: [LIT, "parse", p, "--format", "markdown", "--no-ocr", "-q"])(d))),
}
names = a.tools.split(",") if a.tools else [n for n in LIBS if n != "sd-native" or os.environ.get("SD_NATIVE_BIN")]
docs = []
for name, url, sha in docs_spec:
    url = eval(url, {"SAMPLE_FILES": SAMPLE}) if url.startswith("f") else url.strip('"')
    if url.startswith("f"):
        url = url[1:]
    # github.com/.../raw/<sha>/... answers 403 through some proxies; raw.githubusercontent.com serves the same bytes (sha256 is verified)
    url = url.replace("https://github.com/py-pdf/sample-files/raw/", "https://raw.githubusercontent.com/py-pdf/sample-files/")
    docs.append(Document(name=name, url=url, sha256=sha))
if a.docs:
    docs = docs[: a.docs]

def measure(fn, arg, reps=3):
    best, res = float("inf"), None
    for _ in range(reps):
        t0 = time.perf_counter(); res = fn(arg); best = min(best, time.perf_counter() - t0)
    return res, best

rows = []
for d in docs:
    data = d.data
    labels = d.page_labels
    gt = pathlib.Path(f"read/extraction-ground-truth/{d.name}.txt").read_text()
    for n in names:
        kind, fn = LIBS[n]
        _, cal = measure(lambda _: calibration_workload(), None)
        try:
            pages, secs = measure(fn, data)
            text = postprocess(pages, labels) if len(pages) == len(labels) else "\n".join(pages)
            q = ratio(gt, text)
            status = "ok"
        except Exception as e:  # a crash is a failed doc, recorded
            secs, q, status = None, 0.0, f"error: {e!r}"[:200]
        rows.append({"doc": d.name, "pages": len(labels), "tool": n, "kind": kind, "status": status,
                     "best_of_3_s": secs, "calibration_s": cal,
                     "normalised_s": None if secs is None else secs / cal * REFERENCE_SECONDS,
                     "levenshtein_ratio": q})
        print(rows[-1], flush=True)
json.dump({"machine": platform.processor() or platform.machine(), "python": sys.version, "ncpu": os.cpu_count(),
           "rows": rows}, open(a.out, "w"), indent=1)
