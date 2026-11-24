#!/usr/bin/env python3
"""Stage 5: assemble site/data/*.json from the recorded artifacts (nothing is typed in by hand here except labels/groups of showcase documents)."""
import json, pathlib, subprocess, datetime, collections, shutil, re, sys, hashlib
sys.path.insert(0, str(pathlib.Path(__file__).parent))
import structure
ROOT = pathlib.Path(__file__).resolve().parent.parent
SITE = ROOT / "site" / "data"; (SITE / "docs").mkdir(parents=True, exist_ok=True); (SITE / "pages").mkdir(exist_ok=True)
J = lambda p: json.load(open(ROOT / p))
res = J("data/process-results-after.json"); base = J("data/process-results.json"); meta = J("data/documents-meta.json"); inv = J("data/inventory-raw.json"); sources = J("data/sources.json")
doctor = J("data/webfold-doctor.json")
RAW = {p.name: p for p in (ROOT / "raw").glob("*/*/*")} | {p.name: p for p in (ROOT / "raw" / "abs").glob("*")} | {p.name: p for p in (ROOT / "raw" / "gallery").glob("*")}

SHOW = [  # id, group, label, pdf original (same compilation) or None
 ("C1905A00015_2020-10-01_r0_word.docx", "Legislation: Census and Statistics Act 1905", "Act, compilation 9 (start 2020-10-01): DOCX", "C1905A00015_2020-10-01_r0_pdf.pdf"),
 ("C1905A00015_2016-10-21_r0_word.docx", "Legislation: Census and Statistics Act 1905", "Act, compilation 8 (start 2016-10-21): DOCX", "C1905A00015_2016-10-21_r0_pdf.pdf"),
 ("C1905A00015_2020-10-01_r0_pdf.pdf", "Legislation: Census and Statistics Act 1905", "Act, compilation 9: PDF (Aspose 10.1.0, born-digital)", "SELF"),
 ("C1905A00015_2000-04-19_r0_word.rtf", "Legislation: Census and Statistics Act 1905", "Act, compilation of 3 May 2000 (start 2000-04-19): RTF", "C1905A00015_2000-04-19_r0_pdf.pdf"),
 ("C1905A00015_2020-10-01_r0_epub.epub", "Legislation: Census and Statistics Act 1905", "Act, compilation 9: EPUB (XHTML inside)", "C1905A00015_2020-10-01_r0_pdf.pdf"),
 ("C1905A00015_1905-12-08_r0_pdf.pdf", "Scanned PDFs", "Act as made, 1905: scanned page images with a text layer", "SELF"),
 ("C1908L00095_1908-08-13_r0_pdf.pdf", "Scanned PDFs", "Census and Statistics Regulations 1908: scanned (ABBYY text layer)", "SELF"),
 ("F2006B00779_1961-04-27_r0_pdf.pdf", "Scanned PDFs", "Census and Statistics Ordinance 1961 (CI): scanned, almost no text layer", "SELF"),
 ("cpi-sep-2026_640101.xlsx", "ABS Consumer Price Index", "CPI Table 1, September 2026 release: XLSX", "XLSX"),
 ("cpi-aug-2026_640101.xlsx", "ABS Consumer Price Index", "CPI Table 1, August 2026 release: XLSX", "XLSX"),
 ("cpi-latest-release.html", "ABS Consumer Price Index", "CPI release page (September 2026): HTML", None),
 ("speaker-notes.pptx", "Conversion gallery (synthetic, not Australian documents)", "PPTX with speaker notes", None),
 ("table-slide.pptx", "Conversion gallery (synthetic, not Australian documents)", "PPTX with a table", None),
 ("titles-bullets-notes.odp", "Conversion gallery (synthetic, not Australian documents)", "ODP titles, bullets, notes", None),
 ("quoted-multiline-unicode.csv", "Conversion gallery (synthetic, not Australian documents)", "CSV with quoted multi-line cells", None),
 ("formulas-two-sheets.ods", "Conversion gallery (synthetic, not Australian documents)", "ODS with formulas, two sheets", None),
 ("codepage-1251.rtf", "Conversion gallery (synthetic, not Australian documents)", "RTF in Windows-1251", None),
]
SHOWSET = {s[0] for s in SHOW}

def render_pages(pdf_id, maxpages=30):
    d = SITE / "pages" / pdf_id
    if d.exists() and any(d.iterdir()): return {p.stem[1:]: f"pages/{pdf_id}/{p.name}" for p in sorted(d.glob("p*.jpg"))}
    d.mkdir(parents=True, exist_ok=True)
    subprocess.run(["pdftoppm", "-jpeg", "-jpegopt", "quality=60", "-r", "72", "-l", str(maxpages), str(RAW[pdf_id]), str(d / "pp")], check=True, capture_output=True)
    out = {}
    for p in sorted(d.glob("pp-*.jpg")):
        n = int(p.stem.split("-")[1]); p.rename(d / f"p{n}.jpg"); out[str(n)] = f"pages/{pdf_id}/p{n}.jpg"
    return out

def warnings_for(rec, did):
    w = []
    for a in rec.get("attempts", []):
        if a.get("failure"): w.append(f"{a['cmd']}: {a['failure']}")
    if rec.get("route", "").startswith("other"): w.append("webfold's native route failed; text taken from poppler pdftotext instead (route labelled 'other')")
    return w

fx = J("data/fixture-stateful.json")
fixture = {"note": "Recorded by the acquisition-v1 track on 2026-11-12 (webfold commit f3014d1, file bench/tests/acquisition-v1/results/2026-11-12/stateful-before/strict/stateful.json) against its controlled ASP.NET-Web-Forms-style portal: 5,200 records, 20 per page, ViewState/EventValidation MACs, cookie sessions that expire. It is a controlled fixture with a known inventory, not an Australian public source and not part of this page's live acquisition. Baseline binary: " + fx["label"] + ". Shown as recorded; this demo did not re-run it.",
  "rows": [{"driver": k, "found": v["found"], "expected": v["expected"], "found_pct": v["found_pct"], "duplicates": v["duplicates"], "requests": v.get("requests"), "secs": v["secs"], "reasons": v["server_reasons"]} for k, v in fx["results"]["W1"].items()]}
# ---- manifest
docs_out = []
for did, rec in sorted(res.items()):
    m = meta.get(did, {})
    docs_out.append({"id": did, "route": rec["route"], "bytes": rec["bytes"], "sha256": rec["sha256"], "ext": rec["ext"], "title": m.get("title"), "version_start": m.get("version_start"), "compilation": m.get("compilation_number"),
                     "source_id": m.get("source_id", "gallery:generated"), "warnings": warnings_for(rec, did), "failure": next((a["failure"] for a in rec.get("attempts", []) if a.get("failure")), None),
                     "n_chars": rec.get("md_chars"), "route_baseline": base.get(did, {}).get("route"), "showcase": did in SHOWSET, "wall_s": round(sum(a.get("wall_s", 0) for a in rec.get("attempts", [])), 2)})
for d in docs_out:
    s = next((x for x in SHOW if x[0] == d["id"]), None)
    if s: d["group"], d["label"] = s[1], s[2]
titles = [{"id": t["id"], "name": t["name"], "collection": t["collection"], "status": t["status"], "n_docs": sum(1 for x in (t["documents"] or []) if x["type"] == "Primary")} for t in inv["titles"]]
log = [json.loads(l) for l in open(ROOT / "data/acquisition-log.jsonl")]
reqs = [r for r in log if r.get("method")]
dl_expected = sum(t["n_docs"] for t in titles)
manifest = {"generated_at": datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="seconds"),
 "build": {"webfold_version": doctor["webfold_version"], "webfold_git_head": doctor["git_head"], "superdocuments": doctor["pinned_deps"]["superdocuments"], "binary_sha256": open(ROOT / "data/webfold-binary.sha256").read().split()[0], "structure_script_sha256": structure.SELF_SHA},
 "sources": sources, "inventory": {"expected": inv["expected_from_api_count"], "found": inv["found"], "titles": titles}, "counts": {"requests": len(reqs), "downloads_expected": dl_expected},
 "documents": docs_out, "routes": dict(collections.Counter(d["route"] for d in docs_out)), "showcase": [s[0] for s in SHOW if s[0] in res],
 "fixture": fixture, "attribution": "Sourced from the Federal Register of Legislation at 12 November 2026 (legislation: unchanged files; the demo's structured JSON and Markdown are derived from them, so treat them as 'Based on content from the Federal Register of Legislation at 12 November 2026'). For the latest information on Australian Government law please go to https://www.legislation.gov.au. ABS material: Source: Australian Bureau of Statistics, accessed 12 November 2026, CC BY 4.0; changes indicated."}
json.dump(manifest, open(SITE / "manifest.json", "w"))

# ---- log
t0 = datetime.datetime.fromisoformat(log[0]["ts"].replace("Z", "+00:00"))
sec = lambda ts: (datetime.datetime.fromisoformat(ts.replace("Z", "+00:00")) - t0).total_seconds()
ev = []
for r in log:
    grp = re.sub(r"^monitor-.*", "monitor", r["stage"]) if r["stage"].startswith("monitor-") else r["stage"].split("-")[0] if r["stage"].startswith("abs") else r["stage"]
    if r.get("event") == "page_summary":
        ev.append({"kind": "summary", "ts": r["ts"], "t": sec(r["ts"]), "stage": r["stage"], "stage_group": grp, "label": f"page {r['page']}: {r['items_on_page']} titles on this page; {r['found_so_far']} found of {r['expected']} expected; next page: {r['has_next']}", "found_so_far": r["found_so_far"]})
    else:
        u = r["url"]; lab = "GET " + re.sub(r"^https://", "", u)
        ev.append({"kind": "req", "ts": r["ts"], "t": sec(r["ts"]), "stage": r["stage"], "stage_group": grp, "label": lab, "url": u, "status": r.get("status"), "bytes": r.get("bytes"), "ms": r.get("duration_ms"), "retry": r.get("retry", 0), "note": r.get("note") or r.get("error") or "", "sha256": r.get("sha256")})
last_t = ev[-1]["t"]
for did, rec in sorted(base.items(), key=lambda kv: kv[1].get("finished_at") or ""):
    note = "; ".join(f"{a['cmd']} -> {a.get('failure') or 'ok'} ({a['wall_s']} s)" for a in rec.get("attempts", []))
    fin = rec.get("finished_at")
    ev.append({"kind": "proc", "ts": fin, "t": sec(fin) if fin else last_t, "stage": "process (baseline)", "stage_group": "processing", "label": f"{did} ({rec['bytes']} B)", "route": rec["route"], "note": note, "status": None, "bytes": rec["bytes"]})
ev.sort(key=lambda e: e["t"])
json.dump({"events": ev}, open(SITE / "log.json", "w"))

# ---- showcase docs
for did, group, label, orig in SHOW:
    if did not in res or "md_file" not in res[did]: print("skip", did); continue
    rec = res[did]
    doc, md, rendered = (structure.build_xlsx if rec["ext"] == ".xlsx" else structure.build)(did, rec, meta.get(did, {"source_id": "gallery:generated", "licence": "Apache-2.0 (webfold generated corpus; synthetic)", "attribution": "synthetic file generated by bench/tests/formats-fidelity-v1/harness/gen_corpus.py", "source_url": "bench/tests/formats-fidelity-v1/corpus/generated/ (this repository)", "acquired_at": "n/a (local copy)", "http_status": "n/a"}))
    b0 = base.get(did, {})
    if rec["ext"] == ".pdf" and b0.get("route") != rec["route"]:
        why = "; ".join(f"{a['cmd']}: {a.get('failure') or 'ok'}" for a in b0.get("attempts", []))
        doc["note"] = (f"Baseline route for this file with the webfold 0.1.0 release binary: {b0.get('route')} ({why}). " if rec["route"] == "native" else f"Baseline: {b0.get('route')}. ") + (f"This view shows the after-fix extraction ({rec['route']}): superdocuments with the /Contents fix (a debug-build example, not the webfold release)." if rec["route"] == "native" else "This view shows the forced-OCR route run by this pipeline (pdftoppm + tesseract); OCR errors are visible in the text.")
    elif rec["ext"] == ".pdf" and rec.get("pdf", {}).get("native_coverage_vs_poppler", 1) < 0.5:
        doc["note"] = "Native text covers under half of the text layer poppler sees; see the improvement history."
    if "ocr_page_chars" in rec: doc["note"] = doc.get("note", "") + " Pages are recorded exactly (OCR was run page by page)."
    doc["md"] = rendered if rec["ext"] != ".xlsx" else md
    if orig == "SELF":
        pages = render_pages(did); doc["original"] = {"type": "pdf-pages", "label": "Original PDF page (rendered at 72 dpi)", "pages": pages}
    elif orig == "XLSX":
        doc["original"] = {"type": "xlsx-grid"}
    elif orig:
        pages = render_pages(orig); doc["original"] = {"type": "pdf-pages", "label": "Original: the Register's PDF of the same version", "pages": pages, "note": "Page numbers are derived by aligning this document's text with the PDF text per page (poppler pdftotext); '~' means inherited from the previous block."}
        n = len(pages) and max(map(int, pages)); structure.attribute_pages(doc["blocks"], RAW[orig], res[orig]["pdf"]["pages"])
    if did.endswith(".html"):
        doc["original"] = {"type": "text", "label": "Original HTML source (first 3,000 characters)", "text": RAW[did].read_text(errors="replace")[:3000]}
    (SITE / "docs" / (did + ".json")).write_text(json.dumps(doc, ensure_ascii=False))
print("showcase", len(list((SITE / "docs").glob("*.json"))))
