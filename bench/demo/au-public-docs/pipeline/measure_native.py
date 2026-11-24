#!/usr/bin/env python3
"""Before/after measurement of the superdocuments native PDF route on every FRL PDF.
before = origin/main superdocuments (de7f73a) example 'pdf_native'; after = same + the /Contents fix (branch ccr-11c60241-demo-aspose).
Metric: share of poppler pdftotext's distinct words (len>=3) found in the native Markdown ('word recall'), plus chars and wall time. 
Poppler is the reference only for 'is there text', not a ground truth for reading order or layout."""
import subprocess, json, glob, re, time, pathlib, os, sys
ROOT = pathlib.Path(__file__).resolve().parent.parent
BIN = "/tmp/claude-0/-home-user/7140ace6-8c79-5e0b-862a-dcd7d087d66c/scratchpad/au/bin/"
def words(t): return set(w for w in re.findall(r"[A-Za-z]{3,}", t.lower()))
rows = []
for f in sorted(glob.glob(str(ROOT / "raw/frl/*/*_pdf.pdf"))):
    ref = words(subprocess.run(["pdftotext", f, "-"], capture_output=True, text=True).stdout)
    row = {"file": os.path.basename(f), "ref_words": len(ref)}
    for tag in ("before", "after"):
        t0 = time.time()
        try:
            p = subprocess.run([BIN + "pdf_native_" + tag, f], capture_output=True, timeout=120)
            out = p.stdout.decode("utf8", "replace"); rc = p.returncode
        except subprocess.TimeoutExpired:
            out, rc = "", "timeout"
        w = words(out)
        row[tag] = {"rc": rc, "chars": len(out.strip()), "recall": round(len(ref & w) / len(ref), 3) if ref else None, "s": round(time.time() - t0, 2)}
    rows.append(row)
json.dump(rows, open(ROOT / "data/fix-measurement.json", "w"), indent=1)
bad_b = [r for r in rows if r["ref_words"] > 20 and (r["before"]["recall"] or 0) < 0.5]; bad_a = [r for r in rows if r["ref_words"] > 20 and (r["after"]["recall"] or 0) < 0.5]
print(len(rows), "pdfs; recall<0.5 before:", len(bad_b), "after:", len(bad_a))
for r in bad_a: print("still low:", r["file"], r["before"], r["after"], r["ref_words"])
