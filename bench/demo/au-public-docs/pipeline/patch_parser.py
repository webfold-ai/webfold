#!/usr/bin/env python3
"""Record, per document, which parser/tool produced the displayed extraction (the global build chip is only the baseline binary).
Patches site/data/docs/*.json headers and the manifest in place from data/process-results*.json (so it works after raw/ is deleted)."""
import json, pathlib
ROOT = pathlib.Path(__file__).resolve().parent.parent
after = json.load(open(ROOT / "data/process-results-after.json")); base = json.load(open(ROOT / "data/process-results.json"))
fb = json.load(open(ROOT / "data/doc-fallback.json"))
def parser(rec):
    r = rec["route"]
    if rec["ext"] == ".pdf" and r == "native": return "superdocuments 482505c (fix branch ccr-11c60241-demo-aspose = origin/main de7f73a + /Contents fix), example pdf_native, debug build; NOT the webfold release binary"
    if r == "ocr": return "this pipeline: pdftoppm 170 dpi + tesseract 5.3.4 --psm 3 -l eng (the two programs superdocuments shells out to), run page by page"
    if r.startswith("other:soffice"): return f"{fb['soffice']} (.doc to .docx), then webfold 0.1.0 @ ede592c convert (superdocuments 2aaec13)"
    return "webfold 0.1.0 @ ede592c release binary (superdocuments 2aaec13), command convert"
SD = ROOT / "site/data"
m = json.load(open(SD / "manifest.json"))
for d in m["documents"]:
    rec = after[d["id"]]; d["parser"] = parser(rec); d["route_baseline"] = base[d["id"]]["route"]
json.dump(m, open(SD / "manifest.json", "w"))
for p in (SD / "docs").glob("*.json"):
    d = json.load(open(p)); did = d["header"]["doc_id"]
    d["header"]["parser"] = parser(after[did]); d["header"]["route_baseline"] = base[did]["route"]
    json.dump(d, open(p, "w"), ensure_ascii=False)
print("patched", len(m["documents"]))
