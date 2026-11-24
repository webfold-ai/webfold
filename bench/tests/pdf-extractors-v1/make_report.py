#!/usr/bin/env python3
"""Build results/SUMMARY.md and results/website-entry.json from the retained result files.
usage: make_report.py   (run from bench/tests/pdf-extractors-v1)"""
import glob, json, os, statistics, collections
R = "results"
J = lambda p: json.load(open(p))
out = []
P = out.append

def pct(x): return f"{100 * x:.1f}"

# ---- olmOCR-bench sample, native text layers
base = J(f"{R}/olmocr-baseline/scores-baseline.json")["tools"]
after = J(f"{R}/olmocr-after/scores-after.json")["tools"]["webfold-native"]
rows = {t: v for t, v in base.items()}
rows["webfold-native (before)"] = rows.pop("webfold-native")
rows["webfold-native (after)"] = after
cats = ["multi_column", "headers_footers", "table_tests", "long_tiny_text", "old_scans", "arxiv_math", "old_scans_math", "baseline"]
P("### olmOCR-bench seeded sample, native text layer only (no OCR), pass rate % (passed/total)\n")
P("| extractor | overall [95% CI] | " + " | ".join(cats) + " |")
P("|---|---|" + "---|" * len(cats))
for t, v in sorted(rows.items(), key=lambda kv: -kv[1]["overall"]):
    g = v["groups"]
    P(f"| {t} | {pct(v['overall'])} [{pct(v['ci95'][0])}, {pct(v['ci95'][1])}] | " + " | ".join(
        f"{pct(g[c + '.jsonl']['rate'] if c + '.jsonl' in g else g[c]['rate'])} ({(g.get(c + '.jsonl') or g[c])['passed']}/{(g.get(c + '.jsonl') or g[c])['total']})" for c in cats) + " |")

# ---- OCR
ocr = J(f"{R}/olmocr-ocr/scores-ocr.json")["tools"]
P("\n### olmOCR-bench sample, OCR modes (scanned categories only; overall is over these groups)\n")
P("| extractor | overall | long_tiny_text | old_scans | old_scans_math | baseline |")
P("|---|---|---|---|---|---|")
for t, v in sorted(ocr.items(), key=lambda kv: -kv[1]["overall"]):
    g = v["groups"]
    P(f"| {t} | {pct(v['overall'])} | " + " | ".join(f"{pct(g[k]['rate'])} ({g[k]['passed']}/{g[k]['total']})" for k in ["long_tiny_text.jsonl", "old_scans.jsonl", "old_scans_math.jsonl", "baseline"]) + " |")

# ---- opendataloader-bench + line breaks
def odl_eval(path):
    d = J(path)["metrics"]["score"]
    return d
odl = {}
for f in glob.glob(f"{R}/odl-baseline/*.evaluation.json"):
    odl[os.path.basename(f).replace(".evaluation.json", "")] = odl_eval(f)
odl["webfold-native (before)"] = odl.pop("webfold-native")
odl.pop("webfold-ocr", None)
odl["webfold-native (after)"] = odl_eval(f"{R}/odl-after/webfold-native.evaluation.json")
odl["webfold-native (after superdocuments#50)"] = odl_eval(f"{R}/odl-after/webfold-native-sd50.evaluation.json")
odl["pdfplumber-stitch"] = odl_eval(f"{R}/odl-after/pdfplumber-stitch.evaluation.json")
# "before" is superdocuments 2aaec131 (webfold's pin), "after" is the PDF parser of #36; "sd7013627" is
# superdocuments just before #36 (the like-for-like before), "sd50" is superdocuments#50
WF_LABELS = {"webfold-native-before": "webfold-native (before)", "webfold-native-after": "webfold-native (after)",
             "webfold-native-sd7013627": "webfold-native (before #36: superdocuments 7013627)",
             "webfold-native-sd50": "webfold-native (after superdocuments#50)"}
lbo = {}
for f in glob.glob(f"{R}/linebreaks/odl-*.json"):
    n = os.path.basename(f)[4:-5]
    lbo[WF_LABELS.get(n, n)] = J(f)["summary"]
def frl(sub):
    r = {}
    for f in glob.glob(f"{R}/linebreaks/frl-{sub}-*.json"):
        n = os.path.basename(f)[len(f"frl-{sub}-"):-5]
        r[WF_LABELS.get(n, n)] = J(f)["summary"]
    return r
frl_all, frl_bd = frl("all"), frl("bd")
P("\n### opendataloader-bench (200 PDFs, that repo's evaluator, rev 7af1d8f) and stray line breaks\n")
P("Line breaks: per page, against the ground-truth paragraphs (spurious = newline inside a paragraph; merged = two paragraphs run together). coverage = share of reference words found.\n")
P("| extractor | overall | NID | TEDS | MHS | spurious/page | merged/page | coverage |")
P("|---|---|---|---|---|---|---|---|")
for t, v in sorted(odl.items(), key=lambda kv: -kv[1]["overall_mean"]):
    lb = lbo.get(t)
    P(f"| {t} | {v['overall_mean']:.3f} | {v['nid_mean']:.3f} | {v['teds_mean']:.3f} | {v['mhs_mean']:.3f} | " +
      (f"{lb['spurious_breaks_per_page']:.2f} | {lb['merged_lines_per_page']:.2f} | {lb['coverage_mean']:.2f} |" if lb else "- | - | - |"))
P("\n### Federal Register of Legislation PDFs (CC BY 4.0), stray line breaks against the Word version of the same compilation\n")
P("n = docs with a .docx reference (12 of 60 are legacy .doc and are skipped); `born-digital` = at least 500 characters per page by pdftotext.\n")
P("| extractor | spurious/page (all) | merged/page (all) | coverage (all) | spurious/page (born-digital) | merged/page (born-digital) | coverage (born-digital) |")
P("|---|---|---|---|---|---|---|")
for t in sorted(frl_all, key=lambda t: frl_all[t]["spurious_breaks_per_page"]):
    a, b = frl_all[t], frl_bd.get(t)
    P(f"| {t} | {a['spurious_breaks_per_page']:.2f} | {a['merged_lines_per_page']:.2f} | {a['coverage_mean']:.2f} | " +
      (f"{b['spurious_breaks_per_page']:.2f} | {b['merged_lines_per_page']:.2f} | {b['coverage_mean']:.2f} |" if b else "- | - | - |"))

P("\nThe `(before)` row is superdocuments 2aaec131, the pin of the webfold binary at the time; on this set it read only a quarter of the words (coverage 0.25), so its merged-line count is not comparable with a parser that reads the text. The like-for-like row is superdocuments 7013627, the commit before #36: 0.54 merged lines and 19.83 spurious breaks per page at coverage 0.94 (born-digital). #36 removed the spurious breaks and added merged lines (the cells of Word tables share a line, and paragraphs are joined); superdocuments#50 reads those tables as tables, so their words are in `<table>` blocks that the measure leaves out of the output (coverage 0.87) and their paragraph breaks no longer count.\n")

# ---- fixtures
cb = J(f"{R}/fixtures/cer-before.json"); ca = J(f"{R}/fixtures/cer-after-prefix.json"); cs = J(f"{R}/fixtures/cer-sd-final.json")
fx = {}
for t in ("webfold-native", "webfold-ocr"):
    fx[f"{t} (before: pin 2aaec13)"] = cb[t]
for t, v in ca.items():
    if not t.startswith("webfold"):
        fx[t] = v
fx["webfold-native (after) [superdocuments native parser]"] = cs["sd-native"]
fx["webfold-ocr (after) [superdocuments fallback with an interim page rule (a page with an image and < 100 letters/digits is OCRed), not in PR #36; superdocuments#37 is the principled version]"] = cs["sd-production"]
names = sorted(next(iter(fx.values())))
for variant, key in (("protocol CER (alphanumeric-lowercase, Levenshtein)", "cer"), ("CER with HTML tags removed first", "cer_no_html_tags")):
    P(f"\n### 8 fixtures, {variant}, median ms of 6 calls after 1 warm-up\n")
    P("| extractor | " + " | ".join(n for n in names) + " |")
    P("|---|" + "---|" * len(names))
    for t, v in fx.items():
        P(f"| {t} | " + " | ".join((("-" if v[n][key] is None else f"{v[n][key]:.3f}") + f" ({v[n]['median_ms']:.0f} ms)") for n in names) + " |")
# ---- speed
sp = J(f"{R}/speed/speed-before.json")["rows"]
by = collections.defaultdict(list)
for r in sp:
    by["webfold-native (before)" if r["tool"] == "webfold-native" else r["tool"]].append(r)
for r in J(f"{R}/speed/speed-after.json")["rows"]:
    if r["tool"] == "sd-native":
        by["webfold-native (after) [superdocuments example]"].append(r)
P("\n### py-pdf/benchmarks read corpus (14 PDFs), best of 3, calibrated to the py-pdf reference machine\n")
P("| tool | kind | mean calibrated s | mean raw s | mean Levenshtein ratio vs py-pdf ground truth | failures |")
P("|---|---|---|---|---|---|")
for t, v in sorted(by.items(), key=lambda kv: statistics.mean(r["normalised_s"] for r in kv[1] if r["normalised_s"])):
    ok = [r for r in v if r["status"] == "ok"]
    P(f"| {t} | {v[0]['kind']} | {statistics.mean(r['normalised_s'] for r in ok):.2f} | {statistics.mean(r['best_of_3_s'] for r in ok):.2f} | {statistics.mean(r['levenshtein_ratio'] for r in v):.3f} | {len(v) - len(ok)} |")
# ---- NOD
nod = J(f"{R}/nod-cer.json")
P("\n### Noisy OCR Dataset (Zenodo 5068735, CC BY 4.0): 12 pages x 3 conditions, mean CER\n")
P("| extractor | clean binarised | blurred | weak ink | failures |")
P("|---|---|---|---|---|")
for t, v in nod.items():
    c = collections.defaultdict(list)
    for n, r in v.items():
        c[n.split("__")[0]].append(1.0 if r["cer"] is None else r["cer"])
    P(f"| {t} | {statistics.mean(c['old_books_02_bin']):.3f} | {statistics.mean(c['old_books_09_bin_blur']):.3f} | {statistics.mean(c['old_books_10_bin_weak']):.3f} | {sum(1 for r in v.values() if r['status'] != 'ok')} |")
open(f"{R}/SUMMARY.md", "w").write("\n".join(out) + "\n")
print("\n".join(out))


# ---- website entry (data for the PDF format page's Measured block; the website itself is edited elsewhere)
def row(t): return rows[t]
entry = {
  "id": "pdf-extractors-v1",
  "title": "PDF text extraction: bench/webfold/superdocuments against liteparse and the CPU-installable extractors",
  "date": "2026-11-13",
  "corpus": [
    {"name": "olmOCR-bench seeded sample", "licence": "ODC-BY", "n": "144 PDFs (24 per non-math category, 12 per math category, 44 MB), seed 20260101", "source": "huggingface.co/datasets/allenai/olmOCR-bench rev 54a96a6f"},
    {"name": "opendataloader-bench", "licence": "Apache-2.0", "n": "200 PDFs with ground-truth Markdown", "source": "github.com/opendataloader-project/opendataloader-bench rev 7af1d8f"},
    {"name": "Federal Register of Legislation PDFs", "licence": "CC BY 4.0 (Register terms)", "n": "60 PDFs, 48 with a Word reference", "source": "api.prod.legislation.gov.au, hashes in bench/tests/pdf-extractors-v1/frl-manifest.json"},
    {"name": "py-pdf/benchmarks read corpus", "licence": "BSD-3-Clause", "n": "14 PDFs", "source": "github.com/py-pdf/benchmarks"},
    {"name": "Noisy OCR Dataset", "licence": "CC BY 4.0", "n": "12 pages x 3 noise conditions", "source": "zenodo.org/records/5068735"},
    {"name": "superdocuments fixtures", "licence": "repository licence", "n": "8 PDFs with expected text", "source": "superdocuments bench/tests/fixtures"},
  ],
  "tools": [
    {"name": "webfold pdf (superdocuments native parser)", "version": "before: superdocuments 2aaec131 (webfold pin); after: webfold-ai/superdocuments ccr-11c60241-pdf"},
    {"name": "liteparse", "version": "@llamaindex/liteparse 2.18.0 (lit), markdown and text, with and without OCR"},
    {"name": "PyMuPDF / pymupdf4llm", "version": "2.1 / 2.1"}, {"name": "pdfminer.six", "version": "20260107"},
    {"name": "pdfplumber", "version": "0.11.10, with and without a newline-stitch step"}, {"name": "pypdf", "version": "7.0.1"},
    {"name": "pypdfium2", "version": "5.15.2"}, {"name": "poppler pdftotext", "version": "24.02.0"},
    {"name": "MarkItDown", "version": "0.1.9"}, {"name": "tesseract", "version": "5.3.4"},
  ],
  "metrics": {
    "olmocr_pass_rate": "olmOCR-bench benchmark.py aggregation: share of tests passed, overall = unweighted mean of per-category pass rates; missing or crashed output fails",
    "odl": "opendataloader-bench NID (reading order), TEDS (tables), MHS (headings), overall = their mean",
    "stray_line_breaks": "per page: newlines inside a reference paragraph (spurious) and paragraphs run together (merged); coverage = reference words found",
    "cer": "Levenshtein distance over alphanumeric-lowercase characters / reference length",
  },
  "results": {
    "olmocr_native_overall_pct": {t: round(100 * v["overall"], 1) for t, v in rows.items()},
    "olmocr_native_by_category_pct": {t: {c: round(100 * (v["groups"].get(c + ".jsonl") or v["groups"][c])["rate"], 1) for c in cats} for t, v in rows.items()},
    "olmocr_ocr_by_category_pct": {t: {k.replace(".jsonl", ""): round(100 * v["groups"][k]["rate"], 1) for k in v["groups"]} for t, v in ocr.items()},
    "opendataloader": {t: {"overall": round(v["overall_mean"], 3), "nid": round(v["nid_mean"], 3), "teds": round(v["teds_mean"], 3), "mhs": round(v["mhs_mean"], 3)} for t, v in odl.items()},
    "line_breaks_opendataloader": {t: {"spurious_per_page": round(v["spurious_breaks_per_page"], 2), "merged_per_page": round(v["merged_lines_per_page"], 2), "coverage": round(v["coverage_mean"], 2)} for t, v in lbo.items()},
    "line_breaks_frl_born_digital": {t: {"spurious_per_page": round(v["spurious_breaks_per_page"], 2), "merged_per_page": round(v["merged_lines_per_page"], 2), "coverage": round(v["coverage_mean"], 2), "docs": v["docs"]} for t, v in frl_bd.items()},
    "fixtures_cer": {t: {n: v[n]["cer"] for n in v} for t, v in fx.items()},
    "ocr_nod_mean_cer": {t: round(statistics.mean(1.0 if r["cer"] is None else r["cer"] for r in v.values()), 3) for t, v in nod.items()},
  },
  "reproduce": "bash bench/tests/pdf-extractors-v1/reproduce.sh",
  "limits": ["samples are small; intervals are in the tables", "absent-type tests pass on empty output", "no layout model, GPU or VLM extractors", "ParseBench, Docling, marker, MinerU not run",
             "speed measured on a loaded shared 4-core machine", "the fixture CER cannot see table structure and charges HTML tags as text unless they are removed"],
}
json.dump(entry, open(f"{R}/website-entry.json", "w"), indent=1)
