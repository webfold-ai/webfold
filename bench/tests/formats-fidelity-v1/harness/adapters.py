#!/usr/bin/env python3
"""One adapter per (tool, format). `adapters.py TOOL FORMAT PATH` prints the converter's output on
stdout. Exit 0 = ok, 3 = tool has no reader for the format, 2 = tool failed.

Exit codes: 0 ok, 2 the tool raised or returned an error, 3 the tool has no reader for the format
(unsupported: never counted as a failure), 4 timeout.

Library tools (python-docx, python-pptx, openpyxl, pandas, odfpy, ebooklib, striprtf) are libraries, not
converters; the extraction code below is the plain documented recipe a developer would write, kept short
and published so anyone can judge it. Converters (webfold, Pandoc, MarkItDown, LibreOffice) are run
with default options.
"""
import os, re, subprocess, sys, tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
WEBFOLD_BIN = os.environ.get("WEBFOLD_BIN", "")
ANYDOC_BIN = os.environ.get("ANYDOC_BIN", "")
TIKA_JAR = os.environ.get("TIKA_JAR", "")
SOFFICE_PROFILE = os.environ.get("SOFFICE_PROFILE", "/tmp/fmt-lo-profile")

PANDOC_READERS = {"docx": "docx", "odt": "odt", "epub": "epub", "rtf": "rtf", "csv": "csv"}
MARKITDOWN = {"docx", "pptx", "xlsx", "xls", "csv", "epub"}
SUPPORT = {
    "webfold": {"docx", "pptx", "xlsx", "xls", "ods", "odt", "odp", "epub", "rtf", "csv"},
    "pandoc": set(PANDOC_READERS),
    "markitdown": MARKITDOWN,
    "python-docx": {"docx"}, "mammoth-inscriptis": {"docx"}, "python-pptx": {"pptx"}, "openpyxl": {"xlsx"},
    "pandas-calamine": {"xlsx", "xls", "ods"}, "xlrd": {"xls"},
    "odfpy": {"odt", "ods", "odp"}, "ebooklib": {"epub"}, "striprtf": {"rtf"},
    "libreoffice": {"docx", "odt", "rtf", "xlsx", "xls", "ods", "odp", "pptx", "csv"},
    # anydoc and Tika document these formats (anydoc: crate docs; Tika: supported-formats page)
    "anydoc": {"docx", "pptx", "xlsx", "xls", "ods", "odt", "odp", "epub", "rtf", "csv"},
    "tika": {"docx", "pptx", "xlsx", "xls", "ods", "odt", "odp", "epub", "rtf", "csv"},
}
KIND = {"libreoffice": "html", "tika": "html"}  # every other tool yields Markdown or plain text


def pipe(rows):
    rows = [[("" if c is None else str(c)).replace("|", "\\|").replace("\n", " ") for c in r] for r in rows]
    rows = [r for r in rows if any(c.strip() for c in r)]
    if not rows:
        return ""
    w = max(len(r) for r in rows)
    rows = [r + [""] * (w - len(r)) for r in rows]
    out = ["| " + " | ".join(rows[0]) + " |", "|" + " --- |" * w]
    out += ["| " + " | ".join(r) + " |" for r in rows[1:]]
    return "\n".join(out)


def run(cmd, timeout=90):
    return subprocess.run(["sh", "-c", 'ulimit -v 6000000; exec timeout %d "$@"' % timeout, "g"] + cmd, capture_output=True)


class Timeout(Exception):
    pass


def anydoc(fmt, path):
    p = run([ANYDOC_BIN, path, "-f", fmt])
    if p.returncode == 124:
        raise Timeout()
    if p.returncode:
        raise RuntimeError(p.stderr.decode()[:200])
    return p.stdout.decode("utf-8", "replace")


def tika(fmt, path):
    # no ulimit -v: the JVM reserves address space it never touches
    p = subprocess.run(["timeout", "120", "java", "-Xmx2g", "-jar", TIKA_JAR, "-h", path], capture_output=True)
    if p.returncode == 124:
        raise Timeout()
    if p.returncode:
        raise RuntimeError(p.stderr.decode()[-200:])
    return p.stdout.decode("utf-8", "replace")


def webfold(fmt, path):
    p = run([WEBFOLD_BIN, "md", path])
    if p.returncode == 124:
        raise Timeout()
    if p.returncode:
        raise RuntimeError(p.stderr.decode()[:200])
    return p.stdout.decode("utf-8", "replace")


def pandoc(fmt, path):
    p = run(["pandoc", "-f", PANDOC_READERS[fmt], "-t", "gfm", "--wrap=none", path])
    if p.returncode == 124:
        raise Timeout()
    if p.returncode:
        raise RuntimeError(p.stderr.decode()[:200])
    return p.stdout.decode("utf-8", "replace")


_MD = None


def markitdown(fmt, path):
    global _MD
    from markitdown import MarkItDown
    if _MD is None:
        _MD = MarkItDown(enable_plugins=False)
    return _MD.convert(path).text_content


def python_docx(fmt, path):
    import docx
    from docx.oxml.ns import qn
    from docx.table import Table
    from docx.text.paragraph import Paragraph
    d = docx.Document(path)
    out = []
    for el in d.element.body.iterchildren():
        if el.tag == qn("w:p"):
            p = Paragraph(el, d)
            style = (p.style.name if p.style is not None else "") or ""
            m = re.match(r"Heading (\d)", style)
            if m:
                out.append("#" * int(m.group(1)) + " " + p.text)
            elif style == "Title":
                out.append("# " + p.text)
            elif style.startswith("List"):
                out.append("- " + p.text)
            else:
                out.append(p.text)
        elif el.tag == qn("w:tbl"):
            out.append(pipe([[c.text for c in r.cells] for r in Table(el, d).rows]))
    return "\n\n".join(out)


def python_pptx(fmt, path):
    from pptx import Presentation
    out = []
    for slide in Presentation(path).slides:
        for sh in slide.shapes:
            if sh.has_text_frame:
                kind = sh.is_placeholder and sh.placeholder_format.type is not None and "TITLE" in str(sh.placeholder_format.type)
                for para in sh.text_frame.paragraphs:
                    t = "".join(r.text for r in para.runs)
                    if t.strip():
                        out.append(("# " + t) if kind else t)
            if getattr(sh, "has_table", False) and sh.has_table:
                out.append(pipe([[c.text for c in r.cells] for r in sh.table.rows]))
        if slide.has_notes_slide:
            out.append(slide.notes_slide.notes_text_frame.text)
    return "\n\n".join(out)


def openpyxl_(fmt, path):
    import openpyxl
    wb = openpyxl.load_workbook(path, data_only=True)
    return "\n\n".join("## " + ws.title + "\n\n" + pipe(list(ws.iter_rows(values_only=True))) for ws in wb.worksheets)


def pandas_calamine(fmt, path):
    import pandas as pd
    sheets = pd.read_excel(path, sheet_name=None, header=None, engine="calamine")
    return "\n\n".join("## " + n + "\n\n" + pipe(df.values.tolist()) for n, df in sheets.items())


def xlrd_(fmt, path):
    import xlrd
    wb = xlrd.open_workbook(path)
    return "\n\n".join("## " + s.name + "\n\n" + pipe([s.row_values(r) for r in range(s.nrows)]) for s in wb.sheets())


def odfpy(fmt, path):
    from odf import teletype
    from odf.opendocument import load
    from odf.element import Element
    doc = load(path)
    def txt(e):
        return teletype.extractText(e).strip()
    out = []
    def walk(e, depth=0):
        for c in e.childNodes:
            if c.nodeType != Element.ELEMENT_NODE:
                continue
            n = c.qname[1]
            if n == "h":
                out.append("#" * int(c.attributes.get((c.qname[0], "outline-level"), 1) or 1) + " " + txt(c))
            elif n == "p":
                out.append(txt(c))
            elif n == "list":
                for it in c.getElementsByType(__import__("odf.text", fromlist=["ListItem"]).ListItem):
                    ps = [x for x in it.childNodes if x.nodeType == Element.ELEMENT_NODE and x.qname[1] in ("p", "h")]
                    out.append("- " + (txt(ps[0]) if ps else ""))
            elif n == "table":
                rows = []
                for r in c.childNodes:
                    if r.nodeType == Element.ELEMENT_NODE and r.qname[1] in ("table-row", "table-header-rows"):
                        rr = [r] if r.qname[1] == "table-row" else [x for x in r.childNodes if x.nodeType == Element.ELEMENT_NODE]
                        for row in rr:
                            cells = [txt(x) for x in row.childNodes if x.nodeType == Element.ELEMENT_NODE and x.qname[1] == "table-cell"]
                            rows.append(cells)
                out.append(pipe(rows))
            elif n in ("page",) or n.endswith("frame") or n in ("text-box", "text-box", "section", "body", "text", "presentation", "spreadsheet"):
                walk(c, depth + 1)
    walk(doc.body)
    return "\n\n".join(o for o in out if o)


def ebooklib_(fmt, path):
    import warnings
    from ebooklib import epub
    from markdownify import markdownify
    warnings.simplefilter("ignore")
    book = epub.read_epub(path, options={"ignore_ncx": True})
    out = []
    for item_id, _ in book.spine:
        it = book.get_item_with_id(item_id)
        if it is not None:
            out.append(markdownify(it.get_content().decode("utf-8", "replace"), heading_style="ATX"))
    return "\n\n".join(out)


def striprtf_(fmt, path):
    from striprtf.striprtf import rtf_to_text
    return rtf_to_text(open(path, "rb").read().decode("latin-1"), errors="ignore")


def mammoth_inscriptis(fmt, path):
    """DOCX -> HTML with mammoth, then HTML -> text with Inscriptis."""
    import mammoth
    from inscriptis import get_text
    with open(path, "rb") as f:
        html = mammoth.convert_to_html(f).value
    return get_text(html)


def libreoffice(fmt, path):
    d = tempfile.mkdtemp(prefix="lo-")
    filt = "html:impress_html_Export" if fmt in ("pptx", "odp") else "html"
    p = run(["soffice", f"-env:UserInstallation=file://{SOFFICE_PROFILE}", "--headless", "--convert-to", filt, "--outdir", d, path], 120)
    if p.returncode == 124:
        raise Timeout()
    outs = [f for f in os.listdir(d) if f.endswith(".html")]
    if not outs:
        raise RuntimeError("no output")
    return open(os.path.join(d, outs[0]), encoding="utf-8", errors="replace").read()


FUNCS = {"webfold": webfold, "pandoc": pandoc, "markitdown": markitdown, "python-docx": python_docx,
         "python-pptx": python_pptx, "openpyxl": openpyxl_, "pandas-calamine": pandas_calamine, "xlrd": xlrd_,
         "odfpy": odfpy, "ebooklib": ebooklib_, "striprtf": striprtf_, "mammoth-inscriptis": mammoth_inscriptis, "libreoffice": libreoffice, "anydoc": anydoc, "tika": tika}


def convert(tool, fmt, path):
    return FUNCS[tool](fmt, path)


if __name__ == "__main__":
    tool, fmt, path = sys.argv[1:4]
    if fmt not in SUPPORT.get(tool, ()):
        sys.exit(3)
    try:
        sys.stdout.write(convert(tool, fmt, path))
    except Timeout:
        sys.exit(4)
    except Exception as e:  # noqa: BLE001
        sys.stderr.write(f"{type(e).__name__}: {e}"[:300])
        sys.exit(2)
