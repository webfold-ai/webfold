#!/usr/bin/env python3
"""List the PDFs of a directory that carry a real text layer: at least 500 characters per page by pdftotext
(the Federal Register of Legislation set also holds scanned historical Acts with an OCR layer or none).
usage: born_digital_subset.py PDF_DIR > born-digital.json"""
import json, pathlib, subprocess, sys
out = []
for p in sorted(pathlib.Path(sys.argv[1]).glob("*.pdf")):
    t = subprocess.run(["pdftotext", str(p), "-"], capture_output=True, text=True).stdout
    pages = max(1, t.count("\f"))
    if len(t.strip()) / pages >= 500:
        out.append(p.name)
json.dump(out, sys.stdout)
