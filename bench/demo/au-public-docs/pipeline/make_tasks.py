#!/usr/bin/env python3
"""Build site/data/tasks.json. Answers and hand-verification records were written after looking at the original (rendered PDF page images /
the XLSX XML) on 2026-11-12; block ids are looked up in the structured JSON so each trail step opens the real block."""
import json, pathlib, re
ROOT = pathlib.Path(__file__).resolve().parent.parent
L = lambda did: json.load(open(ROOT / "out/json" / (did + ".json")))
def find(did, pat, section=None):
    d = L(did)
    for b in d["blocks"]:
        if re.search(pat, re.sub(r"\s+", " ", b["text"])) and (section is None or any(re.match(section, s) for s in b.get("section_path", []))): return b
    raise SystemExit(f"block not found in {did}: {pat}")
C9, C8 = "C1905A00015_2020-10-01_r0_word.docx", "C1905A00015_2016-10-21_r0_word.docx"
CPI = "cpi-sep-2026_640101.xlsx"
S1908 = "C1908L00095_1908-08-13_r0_pdf.pdf"
b13_3 = find(C9, r"^\(3\) Information of a personal or domestic nature", r"^13 ")
b14_pen = find(C9, r"^Penalty: One penalty unit", r"^14 ")
b14_1 = find(C9, r"^\(1\) A person commits an offence if", r"^14 ")
b9_9 = find(C9, r"^\(b\) shall, if the Minister so directs by legislative instrument")
b9_8 = find(C8, r"^\(b\) shall, if the Minister so directs by notice in writing")
b10_9 = find(C9, r"^\(2\) For the purposes of section 8, the Statistician may, by notifiable instrument")
b10_8 = find(C8, r"^\(2\) For the purposes of section 8, the Statistician may, by notice published in the")
cpi = L(CPI); tb = next(b for b in cpi["blocks"] if b["kind"] == "table" and b["sheet"] == "Data1")
c = next(x for x in tb["cells"] if x["a1"] == "B40"); a40 = next(x for x in tb["cells"] if x["a1"] == "A40"); b1 = next(x for x in tb["cells"] if x["a1"] == "B1"); b10 = next(x for x in tb["cells"] if x["a1"] == "B10")
t5 = json.load(open(ROOT / "data/task5-verification.json"))
sc = L(S1908)
b_sr = next(b for b in sc["blocks"] if re.search(r"No\. ?95", b["text"]))
b_date = next(b for b in sc["blocks"] if re.search(r"Dated this thirteenth day of August", b["text"], re.I))
TS = [
 {"id": "t1", "title": "Find the provision and subsection", "question": "In the Census and Statistics Act 1905 (compilation 9), which section and subsection says information of a personal or domestic nature must not be disclosed in a way likely to identify the person?",
  "answer": "Section 13, subsection (3) (the last subsection of 'Release of information').", "answer_note": f"Pipeline text: “{b13_3['text'][:140]}…” (block {b13_3['id']}, DOCX route, aligned to PDF page {b13_3.get('page','?')}).",
  "verification": {"status": "hand-verified", "method": "read section 13(3) on printed page 8 (PDF page 12) of the Register's authorised PDF C2020C00296, compared with the DOCX route's block and the section number from the structured hierarchy; both agree.", "when": "2026-11-12"},
  "trail": [{"text": "Source: Federal Register of Legislation API document (titleid C1905A00015, start 2020-10-01, format Word), SHA-256 in the evidence panel.", "doc": C9, "block": b13_3["id"]}, {"text": f"Hierarchy: Part IV › {b13_3['section_path'][-1]} (derived by structure.py from the heading levels webfold emitted)."}, {"text": "Original checked: authorised PDF, printed page 8 (the image is shown in view B for the PDF route of the same version)."}]},
 {"id": "t2", "title": "A penalty and where it comes from", "question": "What is the penalty in section 14(1) (failing to comply with a direction under subsection 10(4) or 11(2)), and does the document state its dollar value?",
  "answer": "“One penalty unit.” The document gives no dollar amount, and this demo does not supply one (the value of a penalty unit is set elsewhere and was not retrieved, so no fee or amount is claimed). Compilation start: 2020-10-01; effective date: unknown.",
  "verification": {"status": "hand-verified", "method": "read 'Penalty: One penalty unit.' under section 14(1) on printed page 8 (PDF page 12) of the authorised PDF; the 'sections 10(4) or 11(2)' reference read on the same page.", "when": "2026-11-12"},
  "trail": [{"text": "Offence block: section 14(1)", "doc": C9, "block": b14_1["id"]}, {"text": "Penalty line", "doc": C9, "block": b14_pen["id"]}]},
 {"id": "t3", "title": "A table value with sheet and cell", "question": "In the ABS Consumer Price Index Table 1 workbook for the September 2026 release, what is the All groups CPI index number for Australia in September 2026, and in which sheet and cell is it?",
  "answer": f"{c['value']} (index numbers), sheet Data1, cell B40. Row 40 is dated {a40['display']} (column A); column B's series is “{b1['value'].strip()}”, Series ID {b10['value']}.", "answer_note": "Number format of the cell is " + c["number_format"] + "; the stored value is " + repr(c["value"]) + ".",
  "verification": {"status": "hand-verified", "method": "unzipped the workbook and read the sheet XML (xl/worksheets/sheet2.xml, sheet 'Data1'): <c r=\"B40\"><v>104.34</v>, A40 = 46266 (the serial for 1 September 2026); then opened it in LibreOffice (headless CSV export of sheet 2): row 40 reads 09/01/2026,104.34,… ; B1 and B10 (series name and ID) read from the shared strings as shown.", "when": "2026-11-12"},
  "trail": [{"text": "Source: abs.gov.au September 2026 release link to 640101.xlsx (URL and SHA-256 in the evidence panel).", "doc": CPI, "block": tb["id"]}, {"text": "Webfold's Markdown wrote the date as ISO 2026-09-01 (source format mmm-yyyy): flagged on the cell as a warning."}]},
 {"id": "t4", "title": "A changed obligation between versions", "question": "How did section 9(1)(b) (how the Minister directs collection of additional statistical information) and section 10(2) (how the Statistician requires a class of persons to supply a form) change between compilation 8 (start 2016-10-21) and compilation 9 (start 2020-10-01)?",
  "answer": "9(1)(b): “by notice in writing” became “by legislative instrument” (and “specified in the notice” became “specified in the instrument”). 10(2): “by notice published in the Gazette” became “by notifiable instrument”. No other operative text differs in this Act's DOCX; the other differences are compilation metadata and the amendment-history notes (Treasury Laws Amendment (2019 Measures No. 3) Act 2020, Act No. 64 of 2020).",
  "verification": {"status": "hand-verified", "method": "read section 9 (PDF page 9) and section 10 (PDF page 10) of both authorised PDFs (C2016C01005 and C2020C00296) side by side; the four phrases match. The 'no other operative text differs' statement rests on difffold's line diff of the two DOCX conversions: 10 hunks, namely 5 in the compilation front matter, the 2 operative changes above, and 3 in the amendment-history notes (one table row added, two 'am No 64, 2020' entries); the rest of the Act was not re-read page by page.", "when": "2026-11-12"},
  "trail": [{"text": "Compilation 8, 9(1)(b)", "doc": C8, "block": b9_8["id"]}, {"text": "Compilation 9, 9(1)(b)", "doc": C9, "block": b9_9["id"]}, {"text": "Compilation 8, 10(2)", "doc": C8, "block": b10_8["id"]}, {"text": "Compilation 9, 10(2)", "doc": C9, "block": b10_9["id"]}, {"text": "See view D for the difffold diff and the reuse counts."}]},
 {"id": "t5", "title": "Documents matching explicit criteria", "question": "Which titles in the slice are Acts (collection 'Act') that the Register records as in force at the check date (12 November 2026)?",
  "answer": f"{len(t5['api_ids'])} titles: " + "; ".join(f"{i} {t5['titles'][i]}" for i in t5["api_ids"]) + ". Status is as the Register records it; this demo does not interpret what 'in force' means for amending Acts.",
  "verification": {"status": "re-queried at the source (not a visual check)", "method": "the pipeline's list (from the 46-title discovery) was compared with the Register API's answer to a different, server-side query (collection eq 'Act' and isInForce eq true); the two lists are identical (logged as stage 'verify'). The Register website was not opened.", "when": "2026-11-12"},
  "trail": [{"text": "Inventory records for these ids are in 'Sources & licences' (status at check)."}, {"text": "Verification query and result: data/task5-verification.json; request in acquisition-log.jsonl stage 'verify'."}]},
 {"id": "t6", "title": "A scanned document", "question": "A scanned 1908 regulation in the slice (title id C1908L00095): what is its Statutory Rules number and year, and on what date was it made?",
  "answer": "Statutory Rules 1908, No. 95; made (dated) on the thirteenth day of August 1908.", "answer_note": "The PDF is a page image with the publisher's own OCR text layer. That text layer contains at least one error (it reads “to coma into operation”; the image reads “to come into operation”), so any number or date from a scanned source is checked against the image.",
  "verification": {"status": "hand-verified", "method": "looked at the rendered page image: 'STATUTORY RULES 1908. No. 95.' and 'Dated this thirteenth day of August, One thousand nine hundred and eight.'; the API's version start (1908-08-13) agrees.", "when": "2026-11-12"},
  "trail": [{"text": "Number and year block", "doc": S1908, "block": b_sr["id"]}, {"text": "Date block", "doc": S1908, "block": b_date["id"]}]},
]
json.dump(TS, open(ROOT / "site/data/tasks.json", "w"), indent=1); print(len(TS))
