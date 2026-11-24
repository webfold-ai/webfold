#!/usr/bin/env python3
"""Stray-line-break measure: newlines that do not belong, and lines that were wrongly merged, per page.

For every document the extractor's output and a reference are both reduced to alphanumeric words.  The word
sequences are aligned (rapidfuzz Indel opcodes, i.e. a longest-common-subsequence alignment).  For every pair of
words that are adjacent in BOTH sequences the output either has a newline between them or not, and the reference
either has a paragraph break between them or not:
  spurious break : output has a newline, reference has none (a line wrapped inside a sentence / paragraph)
  merged lines   : output has none, reference has a paragraph break (two paragraphs run together)
Counts are divided by the page count.  Words the output lacks, or invents, are not pairs; `coverage` (reference
words found in the output / reference words) is reported next to them so that an empty output is not rewarded.
Tables (`<table>...</table>`, `|` rows), image markers and `<!-- page -->` markers are removed from both sides first.

References:
  odl : opendataloader-bench ground-truth Markdown; a paragraph is a block between blank lines (its single
        newlines are line wrapping, not structure).
  frl : the Word (.docx) version of the same Federal Register of Legislation compilation: one paragraph per w:p.
        (The PDF and the Word file are two renderings of one authorised text; page headers/footers and the
        contents list exist in only one of them and are simply unmatched words.)

usage: linebreaks.py --mode odl --pred-root PRED_ROOT/<tool>/markdown --gt-dir ground-truth/markdown --out out.json
       linebreaks.py --mode frl --pred-root DIR_OF_<name>.md --frl-dir FRL_PDF_DIR --docx-dir DOCX_DIR --pairs pairs.json --out out.json
"""
import argparse, json, pathlib, re, statistics, subprocess, sys, zipfile
from rapidfuzz.distance import Indel

TOK = re.compile(r"[A-Za-z0-9]+")


def strip_noise(t):
    t = re.sub(r"<table.*?</table>", " ", t, flags=re.S | re.I)
    t = re.sub(r"(?m)^\s*\|.*$", " ", t)
    t = re.sub(r"!\[[^\]]*\]\([^)]*\)", " ", t)
    t = re.sub(r"<!--.*?-->", " ", t, flags=re.S)
    return t


def words_with_breaks(text, para_is_blank_line):
    """[(word, newline_before, paragraph_before)] ; paragraph_before only meaningful for references."""
    out, last = [], 0
    for m in TOK.finditer(text):
        gap = text[last:m.start()]
        nl = "\n" in gap
        para = bool(re.search(r"\n[ \t]*\n", gap)) if para_is_blank_line else nl
        out.append((m.group(0).lower(), nl, para))
        last = m.end()
    return out


def docx_text(path):
    """Paragraphs of a .docx joined by blank lines; None when the file is not a .docx (older .doc files exist)."""
    try:
        xml = zipfile.ZipFile(path).read("word/document.xml").decode("utf8", "replace")
    except (zipfile.BadZipFile, KeyError):
        return None
    paras = []
    for p in re.findall(r"<w:p[ >].*?</w:p>", xml, flags=re.S):
        s = "".join(t if t is not None and tab == "" else " " for t, tab in re.findall(r"<w:t(?: [^>]*)?>([^<]*)</w:t>|(<w:tab/>)", p))
        s = s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", '"').replace("&apos;", "'").replace("&amp;", "&")
        if s.strip():
            paras.append(s.strip())
    return "\n\n".join(paras)


def pages_of(pdf):
    try:
        import pypdf
        return max(1, len(pypdf.PdfReader(str(pdf)).pages))
    except Exception:
        return 1


def measure(ref_text, out_text, ref_blank):
    ref = words_with_breaks(strip_noise(ref_text), ref_blank)
    out = words_with_breaks(strip_noise(out_text), False)
    rw, ow = [w for w, _, _ in ref], [w for w, _, _ in out]
    if not rw:
        return None
    spurious = merged = pairs = matched = 0
    prev = None  # (i, j) of the previous matched word pair
    for tag, i1, i2, j1, j2 in Indel.opcodes(rw, ow):
        if tag != "equal":
            prev = None
            continue
        for k in range(i2 - i1):
            i, j = i1 + k, j1 + k
            matched += 1
            if k > 0:  # adjacent in both sequences
                pairs += 1
                out_break, ref_break = out[j][1], ref[i][2]
                spurious += bool(out_break and not ref_break)
                merged += bool(ref_break and not out_break)
    return {"ref_words": len(rw), "out_words": len(ow), "matched": matched, "coverage": matched / len(rw),
            "pairs": pairs, "spurious": spurious, "merged": merged}


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--mode", required=True, choices=["odl", "frl"])
    ap.add_argument("--pred-root", required=True)
    ap.add_argument("--gt-dir")
    ap.add_argument("--frl-dir")
    ap.add_argument("--docx-dir")
    ap.add_argument("--pairs")
    ap.add_argument("--only", help="JSON list of PDF names (frl) to score: e.g. the born-digital subset")
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    pred = pathlib.Path(a.pred_root)
    rows, skipped = {}, []
    if a.mode == "odl":
        for gt in sorted(pathlib.Path(a.gt_dir).glob("*.md")):
            p = pred / gt.name
            r = measure(gt.read_text(), p.read_text(errors="replace") if p.exists() else "", True)
            if r:
                r["pages"] = 1
                rows[gt.stem] = r
    else:
        pairs = json.load(open(a.pairs))
        only = set(json.load(open(a.only))) if a.only else None
        for pdf_name, docx_name in sorted(pairs.items()):
            if only is not None and pdf_name not in only:
                continue
            p = pred / (pdf_name[:-4] + ".md")
            ref = docx_text(pathlib.Path(a.docx_dir) / docx_name)
            if ref is None:
                skipped.append(pdf_name)
                continue
            r = measure(ref, p.read_text(errors="replace") if p.exists() else "", True)
            if r:
                r["pages"] = pages_of(pathlib.Path(a.frl_dir) / pdf_name)
                rows[pdf_name] = r
    tot = lambda k: sum(r[k] for r in rows.values())
    pages = tot("pages")
    summary = {"docs": len(rows), "skipped_no_docx_reference": len(skipped), "pages": pages, "spurious_breaks_per_page": tot("spurious") / pages,
               "merged_lines_per_page": tot("merged") / pages,
               "spurious_per_1000_adjacent_pairs": 1000 * tot("spurious") / max(1, tot("pairs")),
               "merged_per_1000_adjacent_pairs": 1000 * tot("merged") / max(1, tot("pairs")),
               "coverage_mean": statistics.mean(r["coverage"] for r in rows.values())}
    json.dump({"summary": summary, "docs": rows}, open(a.out, "w"), indent=1)
    print(json.dumps({k: round(v, 3) if isinstance(v, float) else v for k, v in summary.items()}))


main()
