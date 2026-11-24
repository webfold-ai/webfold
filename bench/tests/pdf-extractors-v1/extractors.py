#!/usr/bin/env python3
"""Per-file extraction workers for the Python tools.

usage: extractors.py TOOL FILE.pdf   -> text/markdown on stdout, one JSON timing line on stderr
Each call is a fresh process, so run_extract.py measures the same cold-start cost for every tool
(CLI binaries and Python libraries alike).  import_s and extract_s are also reported separately.
"""
import json, sys, time

tool, path = sys.argv[1], sys.argv[2]
t0 = time.perf_counter()


def pymupdf():
    import pymupdf
    def run():
        with pymupdf.open(path) as d:
            return "\n".join(p.get_text("text") for p in d)
    return run


def pymupdf4llm():
    import pymupdf4llm
    return lambda: pymupdf4llm.to_markdown(path)


def pypdfium2():
    import pypdfium2
    def run():
        d = pypdfium2.PdfDocument(path)
        return "\n".join(pg.get_textpage().get_text_range() for pg in d)
    return run


def pdfminer():
    from pdfminer.high_level import extract_text
    return lambda: extract_text(path)


def pdfplumber():
    import pdfplumber
    def run():
        with pdfplumber.open(path) as d:
            return "\n".join((p.extract_text() or "") for p in d.pages)
    return run


def pdfplumber_stitch():
    """pdfplumber, then the OALC-style newline stitch: a newline that follows a space or tab is removed
    (our reading of the step described for Umar Butler's 2023 corpus pipeline; the regex itself is not published)."""
    import re
    run = pdfplumber()
    return lambda: re.sub(r"(?<=[^\S\n])\n", "", run())


def pypdf():
    import pypdf
    def run():
        r = pypdf.PdfReader(path)
        return "\n".join((p.extract_text() or "") for p in r.pages)
    return run


def markitdown():
    from markitdown import MarkItDown
    md = MarkItDown()
    return lambda: md.convert(path).text_content


make = {"pymupdf": pymupdf, "pymupdf4llm": pymupdf4llm, "pdfminer": pdfminer, "pdfplumber": pdfplumber, "pdfplumber-stitch": pdfplumber_stitch,
       "pypdf": pypdf, "pypdfium2": pypdfium2, "markitdown": markitdown}[tool]
run = make()
t1 = time.perf_counter()
out = run()
t2 = time.perf_counter()
sys.stdout.write(out)
sys.stderr.write(json.dumps({"import_s": round(t1 - t0, 4), "extract_s": round(t2 - t1, 4)}) + "\n")
