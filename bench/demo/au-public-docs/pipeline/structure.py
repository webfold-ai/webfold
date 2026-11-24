#!/usr/bin/env python3
"""Stage 4: derive a structured JSON (blocks, hierarchy, tables with cell coordinates, location) from the Markdown that the
webfold release binary produced, and render the Markdown view back from that JSON.

IMPORTANT (labelled in the demo): the webfold 0.1.0 binary emits Markdown only; this script's block/table/hierarchy
structure is DERIVED from that Markdown by the rules below (not emitted by superdocuments). Page attribution for PDFs is
derived by aligning blocks with per-page poppler text. For XLSX, cell coordinates come from the XLSX XML itself (openpyxl)
and are compared with the cells webfold wrote in its Markdown (mismatches become warnings).
The script's own sha256 is recorded in every JSON header.
"""
import json, re, sys, os, hashlib, pathlib, subprocess, unicodedata

ROOT = pathlib.Path(__file__).resolve().parent.parent
SELF_SHA = hashlib.sha256(pathlib.Path(__file__).read_bytes()).hexdigest()
OUTJ = ROOT / "out" / "json"; OUTJ.mkdir(parents=True, exist_ok=True)

H = re.compile(r"^(#{1,6})\s+(.*?)\s*#*\s*$")
LI = re.compile(r"^(\s*)([-*+]|\d+[.)])\s+(.*)$")
IMG = re.compile(r"^\s*!\[[^\]]*\]\([^)]*\)\s*$")
SEP = re.compile(r"^\s*\|?\s*:?-{2,}:?\s*(\|\s*:?-{2,}:?\s*)*\|?\s*$")


def split_row(line):
    s = line.strip()
    if s.startswith("|"): s = s[1:]
    if s.endswith("|") and not s.endswith("\\|"): s = s[:-1]
    cells, cur, i = [], "", 0
    while i < len(s):
        if s[i] == "\\" and i + 1 < len(s) and s[i + 1] == "|":
            cur += "|"; i += 2; continue
        if s[i] == "|":
            cells.append(cur.strip()); cur = ""; i += 1; continue
        cur += s[i]; i += 1
    cells.append(cur.strip())
    return cells


def parse_blocks(md):
    lines = md.split("\n")
    blocks, i, stack = [], 0, []
    blank_run = 0
    def add(kind, a, b, **kw):
        nonlocal blank_run
        raw = "\n".join(lines[a:b + 1])
        blocks.append({"id": f"b{len(blocks):04d}", "kind": kind, "text": kw.pop("text", raw.strip()), "md_lines": [a + 1, b + 1],
                       "blank_before": blank_run, "section_path": [h[1] for h in stack], "raw": raw, **kw})
        blank_run = 0
    while i < len(lines):
        ln = lines[i]
        if not ln.strip():
            blank_run += 1; i += 1; continue
        m = H.match(ln)
        if m:
            lvl = len(m.group(1))
            while stack and stack[-1][0] >= lvl: stack.pop()
            add("heading", i, i, level=lvl, text=m.group(2))
            stack.append((lvl, m.group(2)))
            blocks[-1]["section_path"] = [h[1] for h in stack]
            i += 1; continue
        if ln.lstrip().startswith("|") and i + 1 < len(lines) and SEP.match(lines[i + 1]):
            j = i + 2
            while j < len(lines) and lines[j].lstrip().startswith("|"): j += 1
            hdr = split_row(lines[i]); rows = [hdr] + [split_row(l) for l in lines[i + 2:j]]
            cells = [{"row": r, "col": c, "text": t, "header": r == 0} for r, row in enumerate(rows) for c, t in enumerate(row)]
            add("table", i, j - 1, n_rows=len(rows), n_cols=max(len(r) for r in rows), cells=cells, text=" | ".join(hdr))
            i = j; continue
        if IMG.match(ln):
            add("image", i, i); i += 1; continue
        mm = LI.match(ln)
        if mm:
            add("list_item", i, i, level=len(mm.group(1)) // 2, marker=mm.group(2), text=mm.group(3)); i += 1; continue
        j = i
        while j + 1 < len(lines) and lines[j + 1].strip() and not H.match(lines[j + 1]) and not IMG.match(lines[j + 1]) and not LI.match(lines[j + 1]) and not lines[j + 1].lstrip().startswith("|"):
            j += 1
        add("paragraph", i, j); i = j + 1
    return blocks, blank_run


def norm(s):
    s = unicodedata.normalize("NFKC", s).lower()
    return re.sub(r"[^a-z0-9]+", " ", s).strip()


def pdf_page_text(path, n):
    return norm(subprocess.run(["pdftotext", "-f", str(n), "-l", str(n), str(path), "-"], capture_output=True, text=True).stdout)


def attribute_pages(blocks, pdf_path, n_pages):
    pages = [pdf_page_text(pdf_path, p) for p in range(1, n_pages + 1)]
    cur = 0
    first_body = next((i for i, b in enumerate(blocks) if re.match(r"^\(1\)", b["text"])), 0)
    for bi, b in enumerate(blocks):
        if bi < first_body and re.search(r"\s(\d{1,3}|[ivx]+)\s*$", b["text"].strip()) and len(b["text"]) < 100:
            b["page"] = None; b["page_basis"] = "contents line: printed page number in the text, PDF page not attributed"; continue
        words = norm(re.sub(r"[#*_|`!\[\]()]", " ", b["text"])).split()
        if len(words) < 3:
            b["page"] = cur + 1; b["page_basis"] = "inherited"; continue
        key = " ".join(words[:6])
        found = None
        for p in range(cur, min(cur + 3, n_pages)):
            if key in pages[p]:
                found = p; break
        if found is None:
            key2 = " ".join(words[:3])
            for p in range(cur, min(cur + 3, n_pages)):
                if key2 in pages[p]:
                    found = p; break
        if found is None:
            b["page"] = cur + 1; b["page_basis"] = "inherited"
        else:
            cur = found; b["page"] = found + 1; b["page_basis"] = "aligned"


def render_md(blocks, trailing_blank=0):
    return "\n".join(_join(blocks, trailing_blank))


def _join(blocks, trailing_blank):
    parts = []
    for b in blocks:
        parts.extend([""] * b["blank_before"])
        parts.extend(b["raw"].split("\n"))
    parts.extend([""] * trailing_blank)
    return parts


WARN_PATTERNS = [
    (re.compile(r"^Embedded object: "), "embedded object placeholder: the object's content is not extracted"),
    (re.compile(r"^!\[.*\]\(epub:///"), "image referenced but not extracted (EPUB internal resource)"),
    (re.compile(r"^!\[\]\(img_\d+\.png\)"), "image marker: pixels not extracted by this route"),
]


def hierarchy_legislation(blocks):
    """Rule-based legislation hierarchy from heading text (Part / Division / Subdivision / section no.). Derived, not emitted by webfold."""
    for b in blocks:
        if b["kind"] != "heading": continue
        t = b["text"]
        m = re.match(r"^(Chapter|Part|Division|Subdivision|Schedule)\s+([0-9A-Za-z]+)\b", t)
        if m: b["legal"] = {"unit": m.group(1).lower(), "number": m.group(2)}; continue
        m = re.match(r"^(\d+[A-Z]*)\s+(.+)$", t)
        if m: b["legal"] = {"unit": "section", "number": m.group(1), "heading": m.group(2)}


def build(doc_id, rec, meta):
    md = pathlib.Path(ROOT / rec["md_file"]).read_text()
    blocks, tb = parse_blocks(md)
    route = rec["route"]
    for b in blocks:
        b["route"] = route
        b["warnings"] = [w for rx, w in WARN_PATTERNS if rx.search(b["text"])]
    hierarchy_legislation(blocks)
    if rec.get("page_line_starts"):  # forced-OCR route: the pipeline ran tesseract page by page, so the page of every line is known exactly
        import bisect
        for b in blocks:
            b["page"] = bisect.bisect_right(rec["page_line_starts"], b["md_lines"][0]); b["page_basis"] = "recorded (OCR run page by page)"
    elif rec["ext"] == ".pdf" and rec.get("pdf", {}).get("pages"):
        attribute_pages(blocks, ROOT / rec["file"], rec["pdf"]["pages"])
    rendered = render_md(blocks, tb)
    doc = {"header": {"doc_id": doc_id, "structure_derived_by": "pipeline/structure.py (rule-based over the Markdown)", "script_sha256": SELF_SHA,
                      "source_sha256": rec["sha256"], "md_sha256": rec.get("md_sha256"), "route": route,
                      "roundtrip_md_identical": rendered == md, "n_blocks": len(blocks)},
           "meta": meta, "blocks": blocks, "trailing_blank_lines": tb}
    return doc, md, rendered


def disp(v, fmt):
    import datetime
    if v is None: return ""
    if isinstance(v, (datetime.datetime, datetime.date)):
        if "yy" in fmt and "mmm" in fmt: return v.strftime("%b-%Y")
        return v.date().isoformat() if isinstance(v, datetime.datetime) else v.isoformat()
    if isinstance(v, float) or isinstance(v, int):
        m = re.match(r"^0(?:\.(0+))?", fmt or "")
        if m and m.group(1): return f"{v:.{len(m.group(1))}f}"
        return str(v)
    return str(v)


def cat_mismatch(a, b):
    if re.match(r"^\d{4}-\d\d-\d\d$", b or "") and re.match(r"^[A-Z][a-z]{2}-\d{4}$", a or ""): return "date: ISO value written, source display format (mmm-yyyy) not applied"
    try:
        if abs(float(a) - float(b)) < 1e-9 and a != b: return "number: float repr noise vs source display (%s vs %s)" % (b, a)
    except Exception: pass
    return "text differs"


def build_xlsx(doc_id, rec, meta):
    import openpyxl
    md = pathlib.Path(ROOT / rec["md_file"]).read_text()
    mblocks, tb = parse_blocks(md)
    wbv = openpyxl.load_workbook(ROOT / rec["file"], data_only=True)
    blocks, mi = [], 0
    mtables = [b for b in mblocks if b["kind"] == "table"]
    mheads = [b for b in mblocks if b["kind"] == "heading"]
    for k, ws in enumerate(wbv.worksheets):
        blocks.append({"id": f"b{len(blocks):04d}", "kind": "heading", "level": 2, "text": ws.title, "sheet": ws.title, "sheet_index": k + 1, "route": rec["route"], "warnings": [], "section_path": [ws.title]})
        mt = mtables[k] if k < len(mtables) else None
        r0, c0 = ws.min_row, ws.min_column
        mc = {(c["row"], c["col"]): c["text"] for c in (mt["cells"] if mt else [])}
        # webfold drops fully empty rows, so Markdown table row k is the k-th NON-EMPTY sheet row (sheet row numbers are not in the Markdown)
        nonempty = sorted({c.row for row in ws.iter_rows() for c in row if c.value is not None})
        rowpos = {r: i for i, r in enumerate(nonempty)}
        cells, nmis, cats = [], 0, {}
        for row in ws.iter_rows():
            for c in row:
                if c.value is None: continue
                shown = disp(c.value, c.number_format)
                wf = mc.get((rowpos[c.row], c.column - 1), None)
                warn = []
                if wf is not None and wf != shown and wf != str(c.value):
                    cat = cat_mismatch(shown, wf); warn.append(cat); nmis += 1; cats[cat.split(":")[0]] = cats.get(cat.split(":")[0], 0) + 1
                elif wf is None:
                    warn.append("cell missing from webfold Markdown table"); nmis += 1; cats["missing"] = cats.get("missing", 0) + 1
                cells.append({"a1": c.coordinate, "row": c.row, "col": c.column, "sheet": ws.title, "value": c.value.isoformat() if hasattr(c.value, "isoformat") else c.value, "number_format": c.number_format, "display": shown, "webfold_md": wf, "warnings": warn})
        blocks.append({"id": f"b{len(blocks):04d}", "kind": "table", "sheet": ws.title, "range": ws.dimensions, "n_cells": len(cells), "cells": cells, "text": f"{ws.title} {ws.dimensions}", "route": rec["route"], "warnings": [f"{nmis} of {len(cells)} cells differ between webfold Markdown and the XLSX: {cats}"] if nmis else [], "section_path": [ws.title], "md_lines": mt["md_lines"] if mt else None})
    doc = {"header": {"doc_id": doc_id, "structure_derived_by": "pipeline/structure.py build_xlsx (openpyxl over the XLSX XML; webfold Markdown compared cell by cell)", "script_sha256": SELF_SHA,
                      "source_sha256": rec["sha256"], "md_sha256": rec.get("md_sha256"), "route": rec["route"], "roundtrip_md_identical": None, "n_blocks": len(blocks)}, "meta": meta, "blocks": blocks}
    return doc, md, md


if __name__ == "__main__":
    res = json.load(open(ROOT / "data" / "process-results-after.json"))
    meta_all = json.load(open(ROOT / "data" / "documents-meta.json")) if (ROOT / "data" / "documents-meta.json").exists() else {}
    only = sys.argv[1:]
    n = bad = 0
    for did, rec in sorted(res.items()):
        if "md_file" not in rec or (only and not any(o in did for o in only)): continue
        doc, md, rendered = (build_xlsx if rec["ext"] == ".xlsx" else build)(did, rec, meta_all.get(did, {}))
        (OUTJ / (did + ".json")).write_text(json.dumps(doc, ensure_ascii=False))
        n += 1; bad += (rendered != md)
    print("structured", n, "roundtrip_mismatch", bad)
