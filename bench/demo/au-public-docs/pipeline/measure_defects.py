#!/usr/bin/env python3
"""Before/after measurements for the seven demo defects. Usage: measure_defects.py LABEL WEBFOLD_BIN OUT.json [--ocr]
Reads fixtures from /home/user/au-fixtures/raw (re-downloaded from the Register / ABS, hashes verified against
documents-meta.json) and the LibreOffice references in soffice-txt/ and lo-csv/."""
import json, os, re, subprocess, sys, tempfile, csv, io, glob, collections, shutil, time
FX = "/home/user/au-fixtures"
label, wf, out = sys.argv[1], sys.argv[2], sys.argv[3]
do_ocr = "--ocr" in sys.argv
res = {"label": label, "binary": wf}

def run(args, env=None, timeout=900):
    t = time.time()
    p = subprocess.run([wf] + args, capture_output=True, env=env, timeout=timeout)
    return p.returncode, p.stdout.decode("utf-8", "replace"), p.stderr.decode("utf-8", "replace"), time.time() - t

alnum = lambda s: sum(c.isalnum() for c in s)

# --- (3) legacy .doc: 21 files
docs = sorted(glob.glob(f"{FX}/raw/*.doc"))
def words(t): return collections.Counter(w for w in re.findall(r"[a-z0-9]+", t.lower()) if len(w) >= 3)
rows = []
for f in docs:
    n = os.path.basename(f)
    rc, o, e, _ = run(["convert", f])
    ref = open(f"{FX}/soffice-txt/{n[:-4]}.txt", encoding="utf-8", errors="replace").read()
    rw, ow = words(ref), words(o)
    recall = (sum(min(c, ow[w]) for w, c in rw.items()) / max(1, sum(rw.values())))
    rows.append({"file": n, "container": ("ole" if open(f,"rb").read(4)==b"\xd0\xcf\x11\xe0" else "ooxml-zip" if open(f,"rb").read(2)==b"PK" else "other"), "rc": rc, "chars": len(o), "alnum": alnum(o), "ref_alnum": alnum(ref), "word_recall_vs_soffice_txt": round(recall, 4), "stderr": e.strip()[:160]})
ok = [r for r in rows if r["rc"] == 0]
by = collections.Counter(r["container"] for r in rows)
res["doc"] = {"containers": dict(by), "converted_by_container": dict(collections.Counter(r["container"] for r in ok)), "files": len(rows), "converted": len(ok), "failed": len(rows) - len(ok),
              "mean_word_recall": round(sum(r["word_recall_vs_soffice_txt"] for r in ok) / max(1, len(ok)), 4) if ok else None,
              "min_word_recall": min((r["word_recall_vs_soffice_txt"] for r in ok), default=None),
              "error_samples": sorted({r["stderr"] for r in rows if r["rc"] != 0})[:3], "per_file": rows}

# --- (5) DOCX stray 'Embedded object' line
dx = sorted(glob.glob(f"{FX}/raw/*.docx"))
emb = 0; first = 0
for f in dx:
    rc, o, e, _ = run(["convert", f])
    if "Embedded object" in o: emb += 1
    if o.lstrip().startswith("Embedded object"): first += 1
res["docx"] = {"files": len(dx), "with_embedded_object_line": emb, "starting_with_it": first}

# --- (6) EPUB empty links
ep = sorted(glob.glob(f"{FX}/raw/*.epub"))
tot = 0; files = 0; per = {}
for f in ep:
    rc, o, e, _ = run(["convert", f])
    n = o.count("[]()")
    per[os.path.basename(f)] = n
    tot += n; files += n > 0
res["epub"] = {"files": len(ep), "files_with_empty_links": files, "empty_links_total": tot, "per_file": per}

# --- (7) ABS HTML links (absolute path, as the demo ran it)
page = f"{FX}/raw/abs-cpi-latest.html"
rc, o, e, _ = run(["convert", page])
links = re.findall(r"\]\(([^)\s]+)", o)
res["abs_html"] = {"links": len(links), "file_urls": sum(l.startswith("file://") for l in links),
                   "abs_gov_au_urls": sum(l.startswith("https://www.abs.gov.au/") for l in links),
                   "relative_links": sum(l.startswith("/") for l in links), "sample": [l for l in links if "price-indexes" in l][:2]}

# --- (4) XLSX display values vs LibreOffice "as shown" CSV (Data1)
def md_rows(md, sheet):
    m = re.search(r"^## " + re.escape(sheet) + r"\n\n(.*?)(?=\n\n## |\Z)", md, re.S | re.M)
    rows = []
    for ln in (m.group(1).splitlines() if m else []):
        if re.match(r"^\| (---|:--)", ln): continue
        cells = [c.strip() for c in ln.strip()[1:-1].split(" | ")] if ln.startswith("|") else []
        rows.append(cells)
    return rows
rc, o, e, _ = run(["convert", f"{FX}/raw/cpi-sep-2026_640101.xlsx"])
mine = md_rows(o, "Data1")
lo = [r for r in csv.reader(open(f"{FX}/lo-csv/cpi-sep-2026_640101-Data1.csv", encoding="utf-8")) if any(c.strip() for c in r)]
diff = []; n_cells = 0
for ri, (a, b) in enumerate(zip(mine, lo)):
    for ci in range(max(len(a), len(b))):
        x = a[ci] if ci < len(a) else ""; y = b[ci].strip() if ci < len(b) else ""
        if x or y:
            n_cells += 1
            if x != y: diff.append((ri, ci, x, y))
isodate = re.compile(r"^\d{4}-\d{2}-\d{2}$"); longnum = re.compile(r"\d\.\d{9,}|\d{12,}")
res["xlsx"] = {"rows_mine": len(mine), "rows_libreoffice": len(lo), "cells_compared": n_cells, "cells_differing_from_libreoffice": len(diff),
               "date_cells_differing": sum(1 for d in diff if isodate.match(d[2])), "number_cells_differing": sum(1 for d in diff if not isodate.match(d[2]) and re.match(r"^-?[\d.]+$", d[2])),
               "other_differing": sum(1 for d in diff if not isodate.match(d[2]) and not re.match(r"^-?[\d.]+$", d[2])),
               "samples": [{"row": d[0], "col": d[1], "webfold": d[2], "libreoffice": d[3]} for d in diff[:6]]}

# --- (1),(2) OCR: shimmed tools count starts; real tools on the stamp PDFs with --ocr
shim = tempfile.mkdtemp(prefix="shim-")
log = os.path.join(shim, "calls.log")
for name, body in (("pdftoppm", f'#!/bin/sh\necho pdftoppm >> {log}\nn=$2\nwhile [ $n -le $4 ]; do printf x > "$9-$n.png"; n=$((n+1)); done\n'),
                   ("tesseract", f'#!/bin/sh\necho tesseract >> {log}\nn=${{1##*-}}; n=${{n%.png}}; printf "OCR TEXT page %s" "$n" > "$2.txt"\n')):
    open(os.path.join(shim, name), "w").write(body); os.chmod(os.path.join(shim, name), 0o755)
env = dict(os.environ, PATH=shim + ":" + os.environ["PATH"])
stamp1 = f"{FX}/raw/F2006B00784_1981-06-09_r0_pdf.pdf"
def starts(args):
    open(log, "w").close()
    rc, o, e, _ = run(args, env=env)
    n = open(log).read().count("\n")
    return {"args": " ".join(os.path.basename(a) if a.startswith("/") else a for a in args), "rc": rc, "tool_starts": n, "stdout_alnum": alnum(o), "stdout_has_ocr_text": "OCR TEXT" in o, "stderr": e.strip()[:200]}
def image_only_pdf(path):
    objs = {1: b"<< /Type /Catalog /Pages 2 0 R >>", 2: b"<< /Type /Pages /Kids [10 0 R] /Count 1 /MediaBox [0 0 595 842] >>",
            4: b"<< /Type /XObject /Subtype /Image /Width 8 /Height 8 /ColorSpace /DeviceGray /BitsPerComponent 8 /Length 64 >>\nstream\n" + b"\x80" * 64 + b"\nendstream",
            10: b"<< /Type /Page /Parent 2 0 R /Contents 11 0 R /Resources << /XObject << /Im0 4 0 R >> >> >>"}
    c = b"q 595 0 0 842 0 0 cm /Im0 Do Q\n"
    objs[11] = b"<< /Length %d >>\nstream\n" % len(c) + c + b"endstream"
    out = b"%PDF-1.4\n"; off = {}
    for n in sorted(objs):
        off[n] = len(out); out += b"%d 0 obj\n" % n + objs[n] + b"\nendobj\n"
    x = len(out); out += b"xref\n0 12\n0000000000 65535 f \n"
    for n in range(1, 12):
        out += (b"%010d 00000 n \n" % off[n]) if n in off else b"0000000000 65535 f \n"
    out += b"trailer\n<< /Size 12 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % x
    open(path, "wb").write(out)
synth = os.path.join(tempfile.mkdtemp(prefix="synth-"), "imageonly.pdf"); image_only_pdf(synth)
res["no_ocr_flag"] = {"image_only_pdf_default": starts(["pdf", synth]),
                      "image_only_file_then_flag": starts(["pdf", synth, "--no-ocr"]),
                      "image_only_flag_then_file": starts(["pdf", "--no-ocr", synth]),
                      "stamp_pdf_default": starts(["pdf", stamp1]),
                      "stamp_pdf_file_then_flag": starts(["pdf", stamp1, "--no-ocr"])}
shutil.rmtree(shim)

stamp = {}
for n in ("F2006B00779_1961-04-27_r0_pdf.pdf", "F2006B00783_1980-03-27_r0_pdf.pdf", "F2006B00784_1981-06-09_r0_pdf.pdf"):
    f = f"{FX}/raw/{n}"
    entry = {}
    rc, o, e, s = run(["pdf", f, "--no-ocr"])
    entry["no_ocr"] = {"rc": rc, "chars": len(o), "alnum": alnum(o)}
    if do_ocr:
        rc, o, e, s = run(["pdf", f], timeout=3000)
        entry["default"] = {"rc": rc, "chars": len(o), "alnum": alnum(o), "seconds": round(s, 1), "stderr": e.strip()[:200],
                            "pages_marked": len(re.findall(r"<!-- page \d+ -->", o))}
    else:
        rc, o, e, s = run(["pdf", f], env=dict(env, PATH="/nonexistent-ocr-tools:/usr/bin-no"), timeout=300) if False else (None, "", "", 0)
    stamp[n] = entry
res["stamp_pdfs"] = stamp
json.dump(res, open(out, "w"), indent=1)
print("wrote", out)
