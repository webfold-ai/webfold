#!/usr/bin/env python3
"""In-process batch worker for the Python libraries (fidelity runs where per-file cold-start timing is not
wanted, e.g. the 200-PDF opendataloader-bench corpus).  One interpreter, one library, many files; each file has a
SIGALRM timeout, and an exception or timeout is recorded as a failed document (its .md is left empty).

usage: extract_batch.py TOOL OUT_DIR TIMEOUT_S file1.pdf file2.pdf ...   -> OUT_DIR/<stem>.md and OUT_DIR/runs.jsonl
"""
import json, os, pathlib, signal, sys, time

tool, out, timeout = sys.argv[1], pathlib.Path(sys.argv[2]), int(sys.argv[3])
files = sys.argv[4:]
out.mkdir(parents=True, exist_ok=True)


def get(tool):
    if tool == "pymupdf":
        import pymupdf
        def f(p):
            with pymupdf.open(p) as d:
                return "\n".join(pg.get_text("text") for pg in d)
    elif tool == "pymupdf4llm":
        import pymupdf4llm
        f = lambda p: pymupdf4llm.to_markdown(p)
    elif tool == "pdfminer":
        from pdfminer.high_level import extract_text
        f = lambda p: extract_text(p)
    elif tool == "pdfplumber":
        import pdfplumber
        def f(p):
            with pdfplumber.open(p) as d:
                return "\n".join((pg.extract_text() or "") for pg in d.pages)
    elif tool == "pdfplumber-stitch":
        import re, pdfplumber
        def f(p):
            with pdfplumber.open(p) as d:
                t = "\n".join((pg.extract_text() or "") for pg in d.pages)
            return re.sub(r"(?<=[^\S\n])\n", "", t)
    elif tool == "pypdf":
        import pypdf
        f = lambda p: "\n".join((pg.extract_text() or "") for pg in pypdf.PdfReader(p).pages)
    elif tool == "pypdfium2":
        import pypdfium2
        f = lambda p: "\n".join(pg.get_textpage().get_text_range() for pg in pypdfium2.PdfDocument(p))
    elif tool == "markitdown":
        from markitdown import MarkItDown
        md = MarkItDown()
        f = lambda p: md.convert(p).text_content
    else:
        sys.exit("unknown tool " + tool)
    return f


class Timeout(Exception):
    pass


def on_alarm(*_):
    raise Timeout()


signal.signal(signal.SIGALRM, on_alarm)
fn = get(tool)
log = open(out / "runs.jsonl", "a")
for p in files:
    t0 = time.perf_counter()
    status, text, err = "ok", "", ""
    signal.alarm(timeout)
    try:
        text = fn(p)
    except Timeout:
        status = "timeout"
    except BaseException as e:  # a crash is a failed document, as in olmOCR's benchmark.py
        status, err = "error", repr(e)[:300]
    finally:
        signal.alarm(0)
    (out / (pathlib.Path(p).stem + ".md")).write_text(text if status == "ok" else "", encoding="utf-8", errors="replace")
    log.write(json.dumps({"tool": tool, "pdf": os.path.basename(p), "status": status, "wall_s": round(time.perf_counter() - t0, 4),
                          "out_bytes": len(text), "err": err}) + "\n")
    log.flush()
