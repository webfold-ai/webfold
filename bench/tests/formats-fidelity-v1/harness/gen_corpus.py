#!/usr/bin/env python3
"""Writes the generated adversarial files and their truth sidecars into corpus/generated/<format>/.

Every file is built with the standard writer library of its format (python-docx, python-pptx, openpyxl,
odfpy) or, for RTF and EPUB, written by hand from the specification; the truth JSON is written at the same
time from the same data, so the expected output is known by construction rather than by running a converter.
Text is fixed, so reruns produce the same content (zip timestamps aside; corpus/generated is committed).

  gen_corpus.py [FORMAT ...]
"""
import io, json, os, pathlib, struct, sys, zipfile, zlib

HERE = pathlib.Path(__file__).resolve().parent
OUT = HERE.parent / "corpus" / "generated"
FIXED = (2020, 1, 1, 0, 0, 0)

LOREM = ["The committee reviewed the quarterly figures and agreed on the revised schedule.",
         "Results were consistent across all three sites, with a small deviation in the northern region.",
         "Further analysis is deferred until the second dataset becomes available in March."]
RTL = "שלום עולם, זהו מסמך בדיקה בעברית"
ARAB = "مرحبا بالعالم هذا مستند اختبار"
CJK = ["这是一个中文测试文档,包含简体字。", "これは日本語のテスト文書です。", "이것은 한국어 테스트 문서입니다."]
MDLIKE = "Literal * stars _ underscores # hash | pipe < angle > and `ticks` stay text."


def png(w=8, h=8, rgb=(200, 30, 30)):
    raw = b"".join(b"\x00" + bytes(rgb) * w for _ in range(h))
    def chunk(t, d):
        return struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


def emit(fmt, name, data, truth, category):
    d = OUT / fmt
    d.mkdir(parents=True, exist_ok=True)
    ext = {"docx": "docx", "pptx": "pptx", "xlsx": "xlsx", "ods": "ods", "odt": "odt", "odp": "odp", "epub": "epub", "rtf": "rtf", "csv": "csv"}[fmt]
    if isinstance(data, str):
        data = data.encode("utf-8")
    (d / f"{name}.{ext}").write_bytes(data)
    truth = dict(truth, category=category)
    truth.setdefault("headings", []); truth.setdefault("items", []); truth.setdefault("tables", [])
    truth.setdefault("links", []); truth.setdefault("notes", []); truth.setdefault("images", 0)
    (d / f"{name}.truth.json").write_text(json.dumps(truth, ensure_ascii=False, indent=1))


def T(*parts):
    return "\n".join(parts)


# ------------------------------------------------------------------ DOCX
def gen_docx():
    import docx
    from docx.oxml import OxmlElement, parse_xml
    from docx.oxml.ns import qn, nsdecls
    from docx.shared import Pt

    def save(d):
        b = io.BytesIO(); d.save(b)
        # normalise zip timestamps
        out = io.BytesIO()
        with zipfile.ZipFile(io.BytesIO(b.getvalue())) as zi, zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as zo:
            for i in zi.infolist():
                zo.writestr(zipfile.ZipInfo(i.filename, FIXED), zi.read(i.filename), zipfile.ZIP_DEFLATED)
        return out.getvalue()

    # 1 headings and nested lists
    d = docx.Document()
    h = [(1, "Annual Review"), (2, "Scope and Method"), (3, "Data Sources"), (4, "Survey Instruments"), (2, "Findings")]
    items = []
    for lv, t in h[:2]:
        d.add_heading(t, lv)
    d.add_paragraph(LOREM[0])
    for t, st in [("Collect the raw files", "List Bullet"), ("Validate each record", "List Bullet 2"), ("Archive the originals", "List Bullet 3"), ("Publish the summary", "List Bullet")]:
        d.add_paragraph(t, style=st); items.append(t)
    for lv, t in h[2:]:
        d.add_heading(t, lv)
    for t in ["Open the template", "Fill in the totals", "Send for review"]:
        d.add_paragraph(t, style="List Number"); items.append(t)
    d.add_paragraph(LOREM[1])
    emit("docx", "headings-nested-lists", save(d), {"text": T(*[t for _, t in h], *LOREM[:2], *items), "headings": [[a, b] for a, b in h], "items": items}, "headings+lists")

    # 2 tables: simple, merged, nested
    d = docx.Document()
    d.add_paragraph("Table one follows.")
    rows = [["Region", "Q1", "Q2", "Q3"], ["North", "12", "14", "19"], ["South", "7", "8", "11"], ["East", "21", "23", "27"]]
    tb = d.add_table(rows=4, cols=4); tb.style = "Table Grid"
    for i, r in enumerate(rows):
        for j, c in enumerate(r):
            tb.cell(i, j).text = c
    d.add_paragraph("Merged header table.")
    t2 = d.add_table(rows=3, cols=3); t2.style = "Table Grid"
    t2.cell(0, 0).merge(t2.cell(0, 1)); t2.cell(0, 0).text = "Combined"; t2.cell(0, 2).text = "Solo"
    for j, c in enumerate(["a1", "b1", "c1"]): t2.cell(1, j).text = c
    for j, c in enumerate(["a2", "b2", "c2"]): t2.cell(2, j).text = c
    d.add_paragraph("Table with nested table.")
    t3 = d.add_table(rows=1, cols=2); t3.style = "Table Grid"
    t3.cell(0, 0).text = "Outer left"
    inner = t3.cell(0, 1).add_table(rows=2, cols=2)
    for i, r in enumerate([["i1", "i2"], ["i3", "i4"]]):
        for j, c in enumerate(r): inner.cell(i, j).text = c
    text = T("Table one follows.", *[c for r in rows for c in r], "Merged header table.", "Combined", "Solo", "a1", "b1", "c1", "a2", "b2", "c2", "Table with nested table.", "Outer left", "i1", "i2", "i3", "i4")
    emit("docx", "tables-merged-nested", save(d), {"text": text, "tables": [rows, [["Combined", "Solo"], ["a1", "b1", "c1"], ["a2", "b2", "c2"]], [["Outer left"]], [["i1", "i2"], ["i3", "i4"]]]}, "tables")

    # 3 hyperlinks and footnotes
    d = docx.Document()
    p = d.add_paragraph("See the ")
    def link(par, url, text):
        rid = d.part.relate_to(url, "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink", is_external=True)
        hl = OxmlElement("w:hyperlink"); hl.set(qn("r:id"), rid)
        r = OxmlElement("w:r"); t = OxmlElement("w:t"); t.text = text; r.append(t); hl.append(r); par._p.append(hl)
    link(p, "https://example.org/spec", "specification")
    p.add_run(" and the ")
    link(p, "https://example.net/guide?a=1&b=2", "user guide")
    p.add_run(" for details.")
    p2 = d.add_paragraph("A claim that needs support")
    p2._p.append(parse_xml('<w:r %s><w:footnoteReference w:id="2"/></w:r>' % nsdecls("w")))
    p2.add_run(" and a second claim")
    p2._p.append(parse_xml('<w:r %s><w:footnoteReference w:id="3"/></w:r>' % nsdecls("w")))
    p2.add_run(".")
    raw = save(d)
    fn = ("<?xml version='1.0' encoding='UTF-8' standalone='yes'?><w:footnotes xmlns:w='http://schemas.openxmlformats.org/wordprocessingml/2006/main'>"
          "<w:footnote w:type='separator' w:id='0'><w:p><w:r><w:separator/></w:r></w:p></w:footnote>"
          "<w:footnote w:type='continuationSeparator' w:id='1'><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>"
          "<w:footnote w:id='2'><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t xml:space='preserve'> Source: the 2019 field survey, table 4.</w:t></w:r></w:p></w:footnote>"
          "<w:footnote w:id='3'><w:p><w:r><w:footnoteRef/></w:r><w:r><w:t xml:space='preserve'> Compare the appendix for the raw counts.</w:t></w:r></w:p></w:footnote></w:footnotes>")
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(raw)) as zi, zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as zo:
        for i in zi.infolist():
            data = zi.read(i.filename)
            if i.filename == "[Content_Types].xml":
                data = data.replace(b"</Types>", b'<Override PartName="/word/footnotes.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"/></Types>')
            if i.filename == "word/_rels/document.xml.rels":
                data = data.replace(b"</Relationships>", b'<Relationship Id="rIdFn1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/footnotes" Target="footnotes.xml"/></Relationships>')
            zo.writestr(zipfile.ZipInfo(i.filename, FIXED), data, zipfile.ZIP_DEFLATED)
        zo.writestr(zipfile.ZipInfo("word/footnotes.xml", FIXED), fn, zipfile.ZIP_DEFLATED)
    notes = ["Source: the 2019 field survey, table 4.", "Compare the appendix for the raw counts."]
    emit("docx", "hyperlinks-footnotes", out.getvalue(),
         {"text": T("See the specification and the user guide for details.", "A claim that needs support and a second claim.", *notes),
          "links": [["specification", "https://example.org/spec"], ["user guide", "https://example.net/guide?a=1&b=2"]], "notes": notes}, "links+footnotes")

    # 4 comments and tracked changes
    d = docx.Document()
    p = d.add_paragraph("The budget was approved ")
    r = p.add_run("by the board")
    p.add_run(" in June.")
    d.add_comment(r, text="Please confirm the date with finance.", author="Reviewer", initials="RV")
    p = d.add_paragraph("Total cost: ")
    ins = parse_xml('<w:ins %s w:id="901" w:author="Ed" w:date="2024-01-01T00:00:00Z"><w:r><w:t>forty-two thousand</w:t></w:r></w:ins>' % nsdecls("w"))
    dele = parse_xml('<w:del %s w:id="902" w:author="Ed" w:date="2024-01-01T00:00:00Z"><w:r><w:delText>thirty thousand</w:delText></w:r></w:del>' % nsdecls("w"))
    p._p.append(dele); p._p.append(ins)
    p.add_run(" euros.")
    emit("docx", "comments-tracked-changes", save(d), {"text": T("The budget was approved by the board in June.", "Total cost: forty-two thousand euros."), "extra_text": "Please confirm the date with finance.", "comments": ["Please confirm the date with finance."]}, "comments+tracked")

    # 5 images
    d = docx.Document()
    d.add_paragraph("Figure section.")
    for i, c in enumerate([(200, 30, 30), (30, 30, 200)]):
        d.add_picture(io.BytesIO(png(rgb=c)))
        d.add_paragraph("Caption %d for the figure above." % (i + 1))
    emit("docx", "images", save(d), {"text": T("Figure section.", "Caption 1 for the figure above.", "Caption 2 for the figure above."), "images": 2}, "images")

    # 6 RTL and CJK
    d = docx.Document()
    d.add_heading("Multilingual", 1)
    for t in [RTL, ARAB] + CJK + ["Émigré café naïve façade, Ångström, ñandú, Straße.", "Emoji and symbols: ✓ ★ → ½ € ©"]:
        d.add_paragraph(t)
    emit("docx", "rtl-cjk-unicode", save(d), {"text": T("Multilingual", RTL, ARAB, *CJK, "Émigré café naïve façade, Ångström, ñandú, Straße.", "Emoji and symbols: ✓ ★ → ½ € ©"), "headings": [[1, "Multilingual"]]}, "unicode")

    # 7 formatting and markdown-like literals
    d = docx.Document()
    p = d.add_paragraph()
    p.add_run("Bold ").bold = True; p.add_run("italic ").italic = True
    x = p.add_run("struck "); x.font.strike = True
    c = p.add_run("monospace"); c.font.name = "Courier New"
    d.add_paragraph(MDLIKE)
    d.add_paragraph("1. Not a list, 2) neither - just text; # not a heading")
    emit("docx", "formatting-literals", save(d), {"text": T("Bold italic struck monospace", MDLIKE, "1. Not a list, 2) neither - just text; # not a heading")}, "formatting")

    # 8 wide numeric table
    d = docx.Document()
    d.add_heading("Ledger", 1)
    rows = [["Id", "Item", "Qty", "Price", "Total"]]
    for i in range(1, 61):
        rows.append([str(i), "Item %03d" % i, str(i % 7 + 1), "%d.%02d" % (i * 3 % 50, i * 7 % 100), "%d.%02d" % (i * 11 % 300, i * 13 % 100)])
    tb = d.add_table(rows=len(rows), cols=5); tb.style = "Table Grid"
    for i, r in enumerate(rows):
        for j, c in enumerate(r): tb.cell(i, j).text = c
    emit("docx", "ledger-table", save(d), {"text": T("Ledger", *[c for r in rows for c in r]), "headings": [[1, "Ledger"]], "tables": [rows]}, "tables")




# ------------------------------------------------------------------ PPTX
def gen_pptx():
    from pptx import Presentation
    from pptx.util import Inches

    def save(prs):
        b = io.BytesIO(); prs.save(b)
        out = io.BytesIO()
        with zipfile.ZipFile(io.BytesIO(b.getvalue())) as zi, zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as zo:
            for i in zi.infolist():
                zo.writestr(zipfile.ZipInfo(i.filename, FIXED), zi.read(i.filename), zipfile.ZIP_DEFLATED)
        return out.getvalue()

    # 1 titles and nested bullets
    prs = Presentation()
    slides = [("Project Overview", [("Goals for the year", 0), ("Reduce churn", 1), ("Raise onboarding rate", 1), ("Risks", 0), ("Supplier delay", 1)]),
              ("Timeline", [("Q1 planning", 0), ("Q2 build", 0), ("Q3 launch", 0)])]
    items, heads = [], []
    for title, bl in slides:
        s = prs.slides.add_slide(prs.slide_layouts[1])
        s.shapes.title.text = title; heads.append([1, title])
        tf = s.placeholders[1].text_frame
        for i, (t, lv) in enumerate(bl):
            para = tf.paragraphs[0] if i == 0 else tf.add_paragraph()
            para.text = t; para.level = lv; items.append(t)
    emit("pptx", "titles-nested-bullets", save(prs), {"text": T(*[t for _, t in heads[:1]], *[t for t, _ in slides[0][1]], heads[1][1], *[t for t, _ in slides[1][1]]), "headings": heads, "items": items}, "headings+lists")

    # 2 table with merged cell
    prs = Presentation()
    s = prs.slides.add_slide(prs.slide_layouts[5]); s.shapes.title.text = "Budget"
    rows = [["Team", "Plan", "Actual"], ["Alpha", "100", "94"], ["Beta", "80", "85"], ["Gamma", "60", "58"]]
    tb = s.shapes.add_table(4, 3, Inches(0.5), Inches(1.8), Inches(8), Inches(2)).table
    for i, r in enumerate(rows):
        for j, c in enumerate(r): tb.cell(i, j).text = c
    emit("pptx", "table-slide", save(prs), {"text": T("Budget", *[c for r in rows for c in r]), "headings": [[1, "Budget"]], "tables": [rows]}, "tables")

    # 3 speaker notes
    prs = Presentation()
    texts, notes = [], []
    for i, (t, n) in enumerate([("Welcome", "Greet the room and introduce the agenda."), ("Results", "Mention that the northern site exceeded the target by six percent."), ("Next steps", "Ask for volunteers before closing.")]):
        s = prs.slides.add_slide(prs.slide_layouts[5]); s.shapes.title.text = t
        s.notes_slide.notes_text_frame.text = n; texts.append(t); notes.append(n)
    emit("pptx", "speaker-notes", save(prs), {"text": T(*[x for p in zip(texts, notes) for x in p]), "headings": [[1, t] for t in texts], "speaker_notes": notes}, "notes")

    # 4 picture and hyperlink
    prs = Presentation()
    s = prs.slides.add_slide(prs.slide_layouts[5]); s.shapes.title.text = "Assets"
    s.shapes.add_picture(io.BytesIO(png(rgb=(10, 120, 10))), Inches(1), Inches(2), Inches(1), Inches(1))
    tb = s.shapes.add_textbox(Inches(1), Inches(4), Inches(6), Inches(1)); r = tb.text_frame.paragraphs[0].add_run()
    r.text = "Project homepage"; r.hyperlink.address = "https://example.org/project"
    emit("pptx", "picture-link", save(prs), {"text": T("Assets", "Project homepage"), "headings": [[1, "Assets"]], "links": [["Project homepage", "https://example.org/project"]], "images": 1}, "images+links")

    # 5 CJK and RTL
    prs = Presentation()
    s = prs.slides.add_slide(prs.slide_layouts[1]); s.shapes.title.text = "多言語 Multilingual"
    tf = s.placeholders[1].text_frame
    allx = [RTL, ARAB] + CJK
    for i, t in enumerate(allx):
        (tf.paragraphs[0] if i == 0 else tf.add_paragraph()).text = t
    emit("pptx", "cjk-rtl", save(prs), {"text": T("多言語 Multilingual", *allx), "headings": [[1, "多言語 Multilingual"]]}, "unicode")

    # 6 text outside placeholders, grouped shapes
    prs = Presentation()
    s = prs.slides.add_slide(prs.slide_layouts[6])
    for i, t in enumerate(["Left note about scope", "Right note about budget", "Footer line with contact"]):
        tb = s.shapes.add_textbox(Inches(0.5 + 3 * (i % 2)), Inches(1 + 2 * (i // 2)), Inches(3), Inches(1)); tb.text_frame.text = t
    g = s.shapes.add_group_shape(); gb = g.shapes.add_textbox(Inches(1), Inches(5), Inches(3), Inches(1)); gb.text_frame.text = "Grouped caption text"
    emit("pptx", "free-textboxes-group", save(prs), {"text": T("Left note about scope", "Right note about budget", "Footer line with contact", "Grouped caption text")}, "shapes")


# ------------------------------------------------------------------ XLSX
def _lo_recalc(data, tmp):
    import subprocess, tempfile, shutil
    d = tempfile.mkdtemp(prefix="recalc-", dir=tmp)
    src = pathlib.Path(d) / "in.xlsx"; src.write_bytes(data)
    out = pathlib.Path(d) / "out"
    subprocess.run(["soffice", f"-env:UserInstallation=file://{os.environ.get('SOFFICE_PROFILE', '/tmp/fmt-lo-profile')}", "--headless", "--convert-to", "xlsx", "--outdir", str(out), str(src)], capture_output=True, timeout=120)
    res = (out / "in.xlsx").read_bytes()
    shutil.rmtree(d, ignore_errors=True)
    return res


def gen_xlsx():
    import openpyxl, datetime, tempfile
    from openpyxl.comments import Comment

    def save(wb):
        b = io.BytesIO(); wb.save(b)
        return b.getvalue()

    def rows_of(ws):
        return [[("" if v is None else v) for v in r] for r in ws]

    # 1 multi-sheet typed values
    wb = openpyxl.Workbook(); ws = wb.active; ws.title = "Orders"
    data = [["Order", "Customer", "Qty", "Price", "Paid"], ["A-1001", "Northwind", 12, 3.5, True], ["A-1002", "Contoso", 7, 19.99, False], ["A-1003", "Fabrikam", 150, 0.25, True]]
    for r in data: ws.append(r)
    ws2 = wb.create_sheet("Notes"); ws2.append(["Key", "Value"]); ws2.append(["Region", "EMEA"]); ws2.append(["Owner", "Dana"])
    t1 = [[str(v).upper() if isinstance(v, bool) else v for v in r] for r in data]
    emit("xlsx", "multi-sheet-typed", save(wb), {"text": T(*[str(c) for r in t1 for c in r], "Key", "Value", "Region", "EMEA", "Owner", "Dana", "Orders", "Notes"), "tables": [[[str(c) for c in r] for r in t1], [["Key", "Value"], ["Region", "EMEA"], ["Owner", "Dana"]]]}, "values")

    # 2 formulas, recalculated by LibreOffice so cached values exist
    wb = openpyxl.Workbook(); ws = wb.active; ws.title = "Calc"
    ws.append(["Item", "Units", "Rate", "Cost"])
    for i, (n, u, r) in enumerate([("Pens", 10, 1.5), ("Paper", 4, 6.25), ("Ink", 3, 12)], start=2):
        ws.append([n, u, r, f"=B{i}*C{i}"])
    ws.append(["Total", "=SUM(B2:B4)", "", "=SUM(D2:D4)"]); ws.append(["Label", '=CONCATENATE("N=",B5)', "", ""])
    rec = _lo_recalc(save(wb), tempfile.gettempdir())
    v = openpyxl.load_workbook(io.BytesIO(rec), data_only=True).active
    tab = [[("" if c is None else c) for c in r] for r in v.iter_rows(values_only=True)]
    emit("xlsx", "formulas-cached", rec, {"text": T(*[str(c) for r in tab for c in r if c != ""]), "tables": [[[str(c) for c in r] for r in tab]], "formula_values": ["15", "25", "36", "17", "76", "N=17"]}, "formulas")

    # 3 merged cells, comments, hyperlinks
    wb = openpyxl.Workbook(); ws = wb.active; ws.title = "Report"
    ws["A1"] = "Quarterly summary"; ws.merge_cells("A1:C1")
    ws.append(["Metric", "Value", "Link"])
    ws.append(["Docs", 42, "details"]); ws["C3"].hyperlink = "https://example.org/docs"
    ws["B3"].comment = Comment("checked against ledger", "audit")
    emit("xlsx", "merged-comment-link", save(wb), {"text": T("Quarterly summary", "Metric", "Value", "Link", "Docs", "42", "details"), "tables": [[["Quarterly summary"], ["Metric", "Value", "Link"], ["Docs", "42", "details"]]], "links": [["details", "https://example.org/docs"]], "extra_text": "checked against ledger audit", "comments": ["checked against ledger"]}, "merged+links")

    # 4 CJK/RTL strings and wide numeric sheet
    wb = openpyxl.Workbook(); ws = wb.active; ws.title = "言語"
    ws.append(["Lang", "Text"]); allx = [("he", RTL), ("ar", ARAB), ("zh", CJK[0]), ("ja", CJK[1]), ("ko", CJK[2])]
    for r in allx: ws.append(list(r))
    emit("xlsx", "cjk-rtl", save(wb), {"text": T("Lang", "Text", *[c for r in allx for c in r], "言語"), "tables": [[["Lang", "Text"]] + [list(r) for r in allx]]}, "unicode")
    wb = openpyxl.Workbook(); ws = wb.active; ws.title = "Numbers"
    hdr = ["id"] + ["m%d" % j for j in range(1, 9)]; ws.append(hdr); big = [hdr]
    for i in range(1, 201):
        r = [i] + [round(i * j * 1.37 % 1000, 2) for j in range(1, 9)]; ws.append(r); big.append(r)
    emit("xlsx", "numeric-grid", save(wb), {"text": T(*[str(c) for r in big for c in r]), "tables": [[[str(c) for c in r] for r in big]]}, "values")


# ------------------------------------------------------------------ ODF (odfpy)
def gen_odf():
    from odf.opendocument import OpenDocumentText, OpenDocumentSpreadsheet, OpenDocumentPresentation
    from odf import text as T_, table as TB, draw, style, office, presentation, teletype
    from odf.text import H, P, List, ListItem, A, Note, NoteBody, NoteCitation

    def save(doc):
        b = io.BytesIO(); doc.write(b)
        out = io.BytesIO()
        with zipfile.ZipFile(io.BytesIO(b.getvalue())) as zi, zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as zo:
            for i in zi.infolist():
                zo.writestr(zipfile.ZipInfo(i.filename, FIXED), zi.read(i.filename), zipfile.ZIP_DEFLATED)
        return out.getvalue()

    # ODT 1: headings, nested list, table
    d = OpenDocumentText()
    d.text.addElement(H(outlinelevel=1, text="Field Manual")); d.text.addElement(P(text=LOREM[0]))
    d.text.addElement(H(outlinelevel=2, text="Equipment"))
    lst = List()
    for t in ["Tent", "Stove", "Rope"]:
        li = ListItem(); li.addElement(P(text=t)); lst.addElement(li)
    d.text.addElement(lst)
    tb = TB.Table(name="T1")
    rows = [["Tool", "Weight", "Count"], ["Axe", "1.2", "2"], ["Saw", "0.8", "1"]]
    for r in rows:
        tr = TB.TableRow(); tb.addElement(tr)
        for c in r:
            tc = TB.TableCell(); tc.addElement(P(text=c)); tr.addElement(tc)
    d.text.addElement(tb)
    emit("odt", "headings-list-table", save(d), {"text": T("Field Manual", LOREM[0], "Equipment", "Tent", "Stove", "Rope", *[c for r in rows for c in r]), "headings": [[1, "Field Manual"], [2, "Equipment"]], "items": ["Tent", "Stove", "Rope"], "tables": [rows]}, "headings+lists+tables")

    # ODT 2: footnote and hyperlink
    d = OpenDocumentText()
    p = P(text="Evidence is cited"); n = Note(id="ftn1", noteclass="footnote"); n.addElement(NoteCitation(text="1")); nb = NoteBody(); nb.addElement(P(text="Measured in 2021 on site B.")); n.addElement(nb); p.addElement(n)
    p.addText(" and see the "); p.addElement(A(href="https://example.org/ref", text="reference page")); p.addText(".")
    d.text.addElement(p)
    emit("odt", "footnote-link", save(d), {"text": T("Evidence is cited and see the reference page.", "Measured in 2021 on site B."), "notes": ["Measured in 2021 on site B."], "links": [["reference page", "https://example.org/ref"]]}, "links+footnotes")

    # ODT 3: unicode
    d = OpenDocumentText(); d.text.addElement(H(outlinelevel=1, text="Languages"))
    for t in [RTL, ARAB] + CJK: d.text.addElement(P(text=t))
    emit("odt", "cjk-rtl", save(d), {"text": T("Languages", RTL, ARAB, *CJK), "headings": [[1, "Languages"]]}, "unicode")

    # ODS: two sheets, formula with cached value
    d = OpenDocumentSpreadsheet()
    def sheet(name, grid, formulas=None):
        t = TB.Table(name=name)
        for ri, r in enumerate(grid):
            tr = TB.TableRow(); t.addElement(tr)
            for ci, c in enumerate(r):
                f = (formulas or {}).get((ri, ci))
                if isinstance(c, (int, float)):
                    tc = TB.TableCell(valuetype="float", value=c, **({"formula": f} if f else {}))
                    tc.addElement(P(text=str(c)))
                else:
                    tc = TB.TableCell(valuetype="string"); tc.addElement(P(text=c))
                tr.addElement(tc)
        d.spreadsheet.addElement(t)
    g1 = [["Item", "Units", "Rate", "Cost"], ["Pens", 10, 1.5, 15.0], ["Paper", 4, 6.25, 25.0], ["Total", 14, "", 40.0]]
    g1[3][2] = ""
    sheet("Calc", g1, {(1, 3): "of:=B2*C2", (2, 3): "of:=B3*C3", (3, 1): "of:=SUM(B2:B3)", (3, 3): "of:=SUM(D2:D3)"})
    g2 = [["Key", "Value"], ["Region", "EMEA"]]; sheet("Meta", g2)
    emit("ods", "formulas-two-sheets", save(d), {"text": T(*[str(c) for r in g1 + g2 for c in r if c != ""]), "tables": [[[str(c) for c in r] for r in g1], g2], "formula_values": ["15", "25", "14", "40"]}, "formulas")
    d = OpenDocumentSpreadsheet(); g3 = [["Lang", "Text"], ["he", RTL], ["ar", ARAB], ["zh", CJK[0]], ["ja", CJK[1]], ["ko", CJK[2]]]; sheet("Unicode", g3)
    emit("ods", "cjk-rtl", save(d), {"text": T(*[c for r in g3 for c in r]), "tables": [g3]}, "unicode")

    # ODP: slides with title, bullets, notes
    d = OpenDocumentPresentation()
    pl = style.PageLayout(name="PM1"); d.automaticstyles.addElement(pl)
    mp = style.MasterPage(name="Default", pagelayoutname=pl); d.masterstyles.addElement(mp)
    sp = [("Kickoff", ["Scope agreed", "Budget approved"], "Remind the team about the freeze date."), ("Wrap-up", ["Actions assigned"], "Close within ten minutes.")]
    for i, (title, bl, note) in enumerate(sp):
        pg = draw.Page(name="page%d" % (i + 1), masterpagename=mp)
        fr = draw.Frame(width="20cm", height="3cm", x="2cm", y="1cm"); tbx = draw.TextBox(); tbx.addElement(P(text=title)); fr.addElement(tbx); pg.addElement(fr)
        fr = draw.Frame(width="20cm", height="8cm", x="2cm", y="5cm"); tbx = draw.TextBox(); l = List()
        for t in bl:
            li = ListItem(); li.addElement(P(text=t)); l.addElement(li)
        tbx.addElement(l); fr.addElement(tbx); pg.addElement(fr)
        nt = presentation.Notes(); fr = draw.Frame(width="15cm", height="5cm", x="1cm", y="10cm"); fr.setAttrNS("urn:oasis:names:tc:opendocument:xmlns:presentation:1.0", "class", "notes"); tbx = draw.TextBox(); tbx.addElement(P(text=note)); fr.addElement(tbx); nt.addElement(fr); pg.addElement(nt)
        d.presentation.addElement(pg)
    emit("odp", "titles-bullets-notes", save(d), {"text": T(*[x for title, bl, note in sp for x in [title] + bl + [note]]), "speaker_notes": [n for _, _, n in sp], "items": [t for _, bl, _ in sp for t in bl]}, "notes")


# ------------------------------------------------------------------ EPUB
def _epub(chapters, title="Test Book", lang="en", manifest_order=None, extra_files=None):
    """Hand-built EPUB 3: chapters = [(file, xhtml body)], spine in the given order, manifest listed in `manifest_order`."""
    out = io.BytesIO()
    z = zipfile.ZipFile(out, "w")
    def w(n, d, comp=zipfile.ZIP_DEFLATED):
        z.writestr(zipfile.ZipInfo(n, FIXED), d, comp)
    w("mimetype", "application/epub+zip", zipfile.ZIP_STORED)
    w("META-INF/container.xml", '<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>')
    order = manifest_order or [c[0] for c in chapters]
    spine = [c[0] for c in chapters]
    man = "".join('<item id="%s" href="%s" media-type="application/xhtml+xml"/>' % (f.split(".")[0], f) for f in order)
    for f, _, mt in (extra_files or []):
        man += '<item id="%s" href="%s" media-type="%s"/>' % (f.split(".")[0], f, mt)
    opf = ('<?xml version="1.0" encoding="utf-8"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/">'
           '<dc:identifier id="id">urn:test:%s</dc:identifier><dc:title>%s</dc:title><dc:language>%s</dc:language></metadata><manifest>%s<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/></manifest><spine>%s</spine></package>'
           % (title.replace(" ", ""), title, lang, man, "".join('<itemref idref="%s"/>' % f.split(".")[0] for f in spine)))
    w("OEBPS/content.opf", opf)
    w("OEBPS/nav.xhtml", '<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><head><title>Nav</title></head><body><nav epub:type="toc"><ol>%s</ol></nav></body></html>' % "".join('<li><a href="%s">%s</a></li>' % (f, f) for f, _ in chapters))
    for f, body in chapters:
        w("OEBPS/" + f, '<?xml version="1.0" encoding="utf-8"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>%s</title></head><body>%s</body></html>' % (f, body))
    for f, data, _ in (extra_files or []):
        w("OEBPS/" + f, data)
    z.close()
    return out.getvalue()


def gen_epub():
    # 1 spine order differs from manifest order and file names
    ch = [("zeta.xhtml", "<h1>Chapter One: The Departure</h1><p>The morning fog lifted slowly from the harbour.</p>"),
          ("alpha.xhtml", "<h1>Chapter Two: The Crossing</h1><p>Three days out, the wind turned against them.</p><h2>The storm</h2><p>Rain lashed the deck all night.</p>"),
          ("mid.xhtml", "<h1>Chapter Three: Landfall</h1><p>A grey coast rose from the sea.</p>")]
    emit("epub", "spine-order", _epub(ch, "Spine Order", manifest_order=["alpha.xhtml", "mid.xhtml", "zeta.xhtml"]),
         {"text": T("Chapter One: The Departure", "The morning fog lifted slowly from the harbour.", "Chapter Two: The Crossing", "Three days out, the wind turned against them.", "The storm", "Rain lashed the deck all night.", "Chapter Three: Landfall", "A grey coast rose from the sea."),
          "headings": [[1, "Chapter One: The Departure"], [1, "Chapter Two: The Crossing"], [2, "The storm"], [1, "Chapter Three: Landfall"]],
          "spine": ["Chapter One: The Departure The morning fog lifted slowly from the harbour.", "Chapter Two: The Crossing Three days out, the wind turned against them. The storm Rain lashed the deck all night.", "Chapter Three: Landfall A grey coast rose from the sea."]}, "reading order")
    # 2 lists, table, links
    ch = [("c1.xhtml", '<h1>Reference</h1><ul><li>Apples</li><li>Pears<ul><li>Conference</li></ul></li></ul><table><tr><th>Fruit</th><th>Colour</th></tr><tr><td>Apple</td><td>Red</td></tr><tr><td>Pear</td><td>Green</td></tr></table><p>See <a href="https://example.org/fruit">the fruit page</a>.</p>')]
    emit("epub", "list-table-link", _epub(ch, "Lists"), {"text": T("Reference", "Apples", "Pears", "Conference", "Fruit", "Colour", "Apple", "Red", "Pear", "Green", "See the fruit page."), "headings": [[1, "Reference"]], "items": ["Apples", "Pears", "Conference"], "tables": [[["Fruit", "Colour"], ["Apple", "Red"], ["Pear", "Green"]]], "links": [["the fruit page", "https://example.org/fruit"]]}, "structure")
    # 3 CJK and RTL, with image
    ch = [("c1.xhtml", '<h1>多言語の本</h1><p>%s</p><p dir="rtl">%s</p><p dir="rtl">%s</p><p>%s</p><p><img src="pic.png" alt="a red square"/></p>' % (CJK[0], RTL, ARAB, CJK[1]))]
    emit("epub", "cjk-rtl-image", _epub(ch, "Multi", lang="zh", extra_files=[("pic.png", png(), "image/png")]), {"text": T("多言語の本", CJK[0], RTL, ARAB, CJK[1]), "headings": [[1, "多言語の本"]], "images": 1}, "unicode+images")
    # 4 footnotes as endnote asides
    ch = [("c1.xhtml", '<h1>Essay</h1><p>The claim<a href="#n1" id="r1">[1]</a> is disputed.</p><aside id="n1"><p>See the 1998 report.</p></aside>')]
    emit("epub", "endnote", _epub(ch, "Notes"), {"text": T("Essay", "The claim [1] is disputed.", "See the 1998 report."), "headings": [[1, "Essay"]], "notes": ["See the 1998 report."]}, "notes")


# ------------------------------------------------------------------ RTF
def _u(s):
    out = []
    for ch in s:
        o = ord(ch)
        if o < 128:
            out.append({"\\": "\\\\", "{": "\\{", "}": "\\}"}.get(ch, ch))
        else:
            if o > 32767: o -= 65536
            out.append("\\u%d?" % o)
    return "".join(out)


def gen_rtf():
    hdr = "{\\rtf1\\ansi\\ansicpg1252\\deff0{\\fonttbl{\\f0\\fswiss Arial;}{\\f1\\fmodern Courier New;}}{\\colortbl;\\red0\\green0\\blue0;}"
    # 1 headings by outline level and bold size, bold/italic
    body = ("\\pard\\outlinelevel0\\b\\fs40 Maintenance Guide\\b0\\fs24\\par\\pard Always disconnect power first. {\\b Bold} and {\\i italic} text.\\par"
            "\\pard\\outlinelevel1\\b\\fs32 Weekly checks\\b0\\fs24\\par\\pard Inspect belts and filters.\\par}")
    emit("rtf", "headings-formatting", hdr + body, {"text": T("Maintenance Guide", "Always disconnect power first. Bold and italic text.", "Weekly checks", "Inspect belts and filters."), "headings": [[1, "Maintenance Guide"], [2, "Weekly checks"]]}, "headings")
    # 2 lists (legacy listtext) and a table
    rows = [["Part", "Qty"], ["Bolt", "40"], ["Nut", "40"]]
    tbl = "".join("\\trowd\\trgaph108\\cellx3000\\cellx6000" + "".join("\\pard\\intbl %s\\cell" % c for c in r) + "\\row" for r in rows)
    body = ("\\pard{\\listtext\\f0\\'b7\\tab}\\ls1\\ilvl0 Check the pump\\par\\pard{\\listtext\\f0\\'b7\\tab}\\ls1\\ilvl0 Replace the seal\\par" + tbl + "\\pard After the table.\\par}")
    emit("rtf", "list-table", hdr + body, {"text": T("Check the pump", "Replace the seal", *[c for r in rows for c in r], "After the table."), "items": ["Check the pump", "Replace the seal"], "tables": [rows]}, "lists+tables")
    # 3 hyperlink field and footnote
    body = ("\\pard Read the {\\field{\\*\\fldinst{HYPERLINK \"https://example.org/manual\"}}{\\fldrslt{\\ul manual}}} first.{\\footnote \\pard\\plain Printed edition 3.\\par} Then proceed.\\par}")
    emit("rtf", "link-footnote", hdr + body, {"text": T("Read the manual first. Then proceed.", "Printed edition 3."), "links": [["manual", "https://example.org/manual"]], "notes": ["Printed edition 3."]}, "links+footnotes")
    # 4 unicode escapes, cp1252 escapes, CJK
    body = "\\pard Caf\\'e9 cr\\'e8me br\\'fbl\\'e9e, na\\'efve fa\\'e7ade.\\par\\pard " + _u(CJK[0]) + "\\par\\pard " + _u(CJK[1]) + "\\par\\pard\\rtlpar " + _u(RTL) + "\\par}"
    emit("rtf", "unicode-escapes", hdr + body, {"text": T("Café crème brûlée, naïve façade.", CJK[0], CJK[1], RTL)}, "unicode")
    # 5 nested groups and ignorable destinations
    body = "\\pard Visible {\\*\\generator Hidden Gen;}{\\info{\\title Doc Title}}text {\\b nested {\\i deeply {\\ul inside}}} end.\\par}"
    emit("rtf", "nested-groups", hdr + body, {"text": "Visible text nested deeply inside end."}, "robustness")



# ------------------------------------------------------------------ added cases (2026-11-12)
def _zipnorm(data):
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(data)) as zi, zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as zo:
        for i in zi.infolist():
            zo.writestr(zipfile.ZipInfo(i.filename, FIXED), zi.read(i.filename), zipfile.ZIP_DEFLATED)
    return out.getvalue()


def _csv_text(rows, delim=",", eol="\r\n"):
    def q(c):
        c = str(c)
        return '"' + c.replace('"', '""') + '"' if any(x in c for x in (delim, '"', "\n", "\r")) else c
    return eol.join(delim.join(q(c) for c in r) for r in rows) + eol


def gen_csv():
    """CSV dialect cases. The truth is the table the rows spell out; truth rows never include an all-empty line."""
    def one(name, rows, text=None, category="dialect", enc="utf-8"):
        data = text if text is not None else _csv_text(rows)
        emit("csv", name, data.encode(enc) if isinstance(data, str) else data, {"text": T(*[c for r in rows for c in r]), "tables": [rows]}, category)
    one("quoted-multiline-unicode", [["id", "comment", "city"], ["1", "Hello, world", "Zürich"], ["2", 'She said "yes"', "東京"], ["3", "line one\nline two", "Москва"], ["4", "", "Αθήνα"]])
    one("ragged-empty-cells", [["a", "b", "c", "d"], ["1", "", "", "4"], ["", "2", "", ""], ["x", "", "z", ""]], category="empty-cells")
    rows = [["code", "label", "amount"], ["A;1", "semi;colon", "1,5"], ["B;2", "plain", "2,25"]]
    one("semicolon-bom-crlf", rows, text="﻿" + _csv_text(rows, delim=";"), category="dialect-bom")
    big = [["id", "name", "value", "flag"]] + [[str(i), "item %d" % i, "%d.5" % i, "yes" if i % 2 else "no"] for i in range(5000)]
    one("large-5000-rows", big, category="large")


def gen_extra():
    import docx, openpyxl, datetime
    from docx.oxml import parse_xml
    from docx.oxml.ns import nsdecls
    # DOCX: text box (VML and DrawingML both common; VML written here), anchored between two paragraphs
    d = docx.Document()
    d.add_paragraph("Main text before the box.")
    p = d.add_paragraph()
    p._p.append(parse_xml('<w:r %s xmlns:v="urn:schemas-microsoft-com:vml"><w:pict><v:shape id="tb1" type="#_x0000_t202" style="width:200pt;height:40pt"><v:textbox><w:txbxContent><w:p><w:r><w:t>Sidebar: call the office before Friday.</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape></w:pict></w:r>' % nsdecls("w")))
    d.add_paragraph("Main text after the box.")
    b = io.BytesIO(); d.save(b)
    emit("docx", "textbox", _zipnorm(b.getvalue()), {"text": T("Main text before the box.", "Sidebar: call the office before Friday.", "Main text after the box.")}, "text-box")
    # XLSX: a hidden sheet (policy: the hidden sheet is neither required nor penalised) and number formats
    wb = openpyxl.Workbook(); ws = wb.active; ws.title = "Public"
    ws.append(["Region", "Share"]); ws.append(["North", "35%"]); ws.append(["South", "65%"])
    hid = wb.create_sheet("Internal"); hid.append(["Secret", "Margin"]); hid.append(["Rebate plan", "7%"]); hid.sheet_state = "hidden"
    b = io.BytesIO(); wb.save(b)
    emit("xlsx", "hidden-sheet", b.getvalue(), {"text": T("Region", "Share", "North", "35%", "South", "65%", "Public"), "extra_text": "Internal Secret Margin Rebate plan 7%", "tables": [[["Region", "Share"], ["North", "35%"], ["South", "65%"]]]}, "hidden-sheet")
    wb = openpyxl.Workbook(); ws = wb.active; ws.title = "Formats"
    ws.append(["Label", "Date", "Rate", "Amount"])
    for lab, dt, rate, amt in [("Alpha", datetime.date(2024, 3, 7), 0.125, 1234.5), ("Beta", datetime.date(2023, 12, 31), 0.5, 99.0)]:
        ws.append([lab, dt, rate, amt])
    for r in (2, 3):
        ws.cell(r, 2).number_format = "yyyy-mm-dd"; ws.cell(r, 3).number_format = "0.0%"; ws.cell(r, 4).number_format = "#,##0.00"
    rows = [["Label", "Date", "Rate", "Amount"], ["Alpha", "2024-03-07", "12.5%", "1,234.50"], ["Beta", "2023-12-31", "50.0%", "99.00"]]
    b = io.BytesIO(); wb.save(b)
    emit("xlsx", "number-formats", b.getvalue(), {"text": T(*[c for r in rows for c in r], "Formats"), "tables": [rows]}, "number-formats")
    # PPTX: two-column layout and a chart
    from pptx import Presentation
    from pptx.chart.data import CategoryChartData
    from pptx.enum.chart import XL_CHART_TYPE
    from pptx.util import Inches
    prs = Presentation()
    s = prs.slides.add_slide(prs.slide_layouts[3]); s.shapes.title.text = "Compare options"
    left = ["Option A is cheaper", "Option A ships in May"]; right = ["Option B is faster", "Option B needs training"]
    for ph, ls in ((s.placeholders[1], left), (s.placeholders[2], right)):
        for i, t in enumerate(ls):
            (ph.text_frame.paragraphs[0] if i == 0 else ph.text_frame.add_paragraph()).text = t
    b = io.BytesIO(); prs.save(b)
    emit("pptx", "two-column", _zipnorm(b.getvalue()), {"text": T("Compare options", *left, *right), "headings": [[1, "Compare options"]], "items": left + right}, "multi-column")
    prs = Presentation()
    s = prs.slides.add_slide(prs.slide_layouts[5]); s.shapes.title.text = "Sales by quarter"
    cd = CategoryChartData(); cd.categories = ["Q1", "Q2", "Q3"]; cd.add_series("Revenue", (120, 135, 160))
    gf = s.shapes.add_chart(XL_CHART_TYPE.COLUMN_CLUSTERED, Inches(1), Inches(2), Inches(6), Inches(4), cd)
    gf.chart.has_title = True; gf.chart.chart_title.text_frame.text = "Quarterly revenue"
    b = io.BytesIO(); prs.save(b)
    emit("pptx", "chart", _zipnorm(b.getvalue()), {"text": T("Sales by quarter", "Quarterly revenue"), "extra_text": "Q1 Q2 Q3 Revenue 120 135 160", "headings": [[1, "Sales by quarter"]]}, "chart")
    # RTF: code pages (the bytes after \'xx are in the document's code page, not Unicode)
    def cp(text, enc):
        return "".join(ch if ord(ch) < 128 and ch not in "\\{}" else ("\\" + ch if ch in "\\{}" else "".join("\\'%02x" % b for b in ch.encode(enc))) for ch in text)
    for name, enc, page, charset, text in [("codepage-1251", "cp1251", 1251, 204, "Привет, мир. Это тестовый документ."), ("codepage-1253", "cp1253", 1253, 161, "Γειά σου κόσμε. Αυτό είναι δοκιμή."), ("codepage-932", "cp932", 932, 128, "これは日本語の文書です。")]:
        rtf = "{\\rtf1\\ansi\\ansicpg%d\\deff0{\\fonttbl{\\f0\\fswiss\\fcharset%d Arial;}}\\pard\\f0 Start line.\\par\\pard %s\\par\\pard End line.\\par}" % (page, charset, cp(text, enc))
        emit("rtf", name, rtf, {"text": T("Start line.", text, "End line.")}, "code-page")
    # RTF: bulleted and numbered list with the list table (\ls), nested level
    rtf = ("{\\rtf1\\ansi\\deff0{\\fonttbl{\\f0 Arial;}}{\\*\\listtable{\\list\\listtemplateid1{\\listlevel\\levelnfc23\\leveljc0\\levelstartat1{\\leveltext\\'01\\u8226 ?;}{\\levelnumbers;}}"
           "{\\listlevel\\levelnfc23\\leveljc0\\levelstartat1{\\leveltext\\'01o;}{\\levelnumbers;}}\\listid1}}{\\*\\listoverridetable{\\listoverride\\listid1\\listoverridecount0\\ls1}}"
           "\\pard\\ls1\\ilvl0 Fruit\\par\\pard\\ls1\\ilvl1 Apples\\par\\pard\\ls1\\ilvl1 Pears\\par\\pard\\ls1\\ilvl0 Vegetables\\par\\pard After the list.\\par}")
    emit("rtf", "listtable-nested", rtf, {"text": T("Fruit", "Apples", "Pears", "Vegetables", "After the list."), "items": ["Fruit", "Apples", "Pears", "Vegetables"]}, "lists")

GENERATORS = {"docx": gen_docx, "pptx": gen_pptx, "xlsx": gen_xlsx, "odf": gen_odf, "epub": gen_epub, "rtf": gen_rtf, "csv": gen_csv, "extra": gen_extra}

if __name__ == "__main__":
    for f in (sys.argv[1:] or GENERATORS):
        GENERATORS[f]()
        print("generated", f)
