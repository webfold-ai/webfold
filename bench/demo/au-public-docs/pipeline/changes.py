#!/usr/bin/env python3
"""Stage 6: change monitoring on two controlled updates built from REAL versions fetched on 2026-11-12:
 1. Census and Statistics Act 1905, Register compilation 8 (start 2016-10-21) -> compilation 9 (start 2020-10-01), DOCX route.
 2. ABS CPI Table 1 workbook, August 2026 release -> September 2026 release, XLSX route.
Diff engine for passages: difffold's `dfdiff` (line diff, built offline from /home/user/webfold-ai/difffold, bin recorded in data/difffold-build.json).
Block/cell mapping and reuse counts: this script (structural, labelled as such)."""
import json, pathlib, subprocess, hashlib, re, html, difflib, sys, datetime
ROOT = pathlib.Path(__file__).resolve().parent.parent
DF = "/tmp/claude-0/-home-user/7140ace6-8c79-5e0b-862a-dcd7d087d66c/scratchpad/au/bin/dfdiff"
res = json.load(open(ROOT / "data/process-results-after.json")); meta = json.load(open(ROOT / "data/documents-meta.json"))
L = lambda did: json.load(open(ROOT / "out/json" / (did + ".json")))
norm = lambda t: re.sub(r"\s+", " ", t).strip()
h = lambda t: hashlib.sha256(norm(t).encode()).hexdigest()[:12]

def wdiff(a, b):
    """word-level highlight of a changed passage (for display)"""
    A, B = a.split(), b.split(); sm = difflib.SequenceMatcher(None, A, B, autojunk=False)
    ba, bb = [], []
    for op, i1, i2, j1, j2 in sm.get_opcodes():
        if op == "equal": ba.append(html.escape(" ".join(A[i1:i2]))); bb.append(html.escape(" ".join(B[j1:j2])))
        else:
            if i2 > i1: ba.append('<span class="del">' + html.escape(" ".join(A[i1:i2])) + "</span>")
            if j2 > j1: bb.append('<span class="ins">' + html.escape(" ".join(B[j1:j2])) + "</span>")
    return " ".join(ba), " ".join(bb)

def section_label(b):
    sp = b.get("section_path") or []
    s = next((p for p in reversed(sp) if re.match(r"^\d+[A-Z]*\s", p)), None)
    return ("section " + s.split()[0] if s else (sp[-1] if sp else "front matter"))

out = {"intro": "Two controlled updates built from real versions of public documents that were fetched on 12 November 2026 (they are <b>historical</b> versions replayed as if they had just been published, not live changes). A third panel measures a real monitoring pass over the whole collection. Passage changes come from <b>difffold</b> (<code>dfdiff</code>, a line differ, built from the local difffold checkout); block and cell mapping, reuse counts and highlighting are this demo's own structural diff, and are labelled that way.", "scenarios": []}
out["monitor_pass"] = json.load(open(ROOT / "data/monitor-pass.json"))

# ---- scenario 1: DOCX compilation 8 -> 9
old_id, new_id = "C1905A00015_2016-10-21_r0_word.docx", "C1905A00015_2020-10-01_r0_word.docx"
od, nd = L(old_id), L(new_id)
omd, nmd = ROOT / res[old_id]["md_file"], ROOT / res[new_id]["md_file"]
unified = subprocess.run([DF, "-U0", str(omd), str(nmd)], capture_output=True, text=True).stdout
hunks = [(int(m.group(1)), int(m.group(2) or 1), int(m.group(3)), int(m.group(4) or 1)) for m in re.finditer(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@", unified, re.M)]
changed_old, changed_new = set(), set()
for a, la, b, lb in hunks:
    changed_old.update(range(a, a + la)); changed_new.update(range(b, b + lb))
def blocks_hit(doc, lines):
    return [x for x in doc["blocks"] if x.get("md_lines") and any(l in lines for l in range(x["md_lines"][0], x["md_lines"][1] + 1))]
ob, nb = blocks_hit(od, changed_old), blocks_hit(nd, changed_new)
# pair changed blocks by section label + similarity
changes = []
used = set()
for b in nb:
    best = max((o for o in ob if o["id"] not in used), key=lambda o: difflib.SequenceMatcher(None, norm(o["text"]), norm(b["text"]), autojunk=False).ratio(), default=None)
    if best and difflib.SequenceMatcher(None, norm(best["text"]), norm(b["text"]), autojunk=False).ratio() > 0.5:
        used.add(best["id"]); ba, bb = wdiff(norm(best["text"]), norm(b["text"]))
        changes.append({"where": f"{section_label(b)} · new-version block {b['id']} · Markdown line {b['md_lines'][0]}", "before_html": ba, "after_html": bb, "doc_after": new_id, "block_after": b["id"], "kind": "modified"})
    else:
        changes.append({"where": f"{section_label(b)} · new-version block {b['id']} · Markdown line {b['md_lines'][0]}", "before_html": "<i>(no counterpart)</i>", "after_html": '<span class="ins">' + html.escape(norm(b["text"])[:300]) + "</span>", "doc_after": new_id, "block_after": b["id"], "kind": "added"})
oh = {h(x["text"]) for x in od["blocks"]}; nh = {h(x["text"]) for x in nd["blocks"]}
reused = sum(1 for x in nd["blocks"] if h(x["text"]) in oh)
wall = lambda did: round(sum(a.get("wall_s", 0) for a in res[did]["attempts"]), 2)
out["scenarios"].append({"id": "act", "title": "Census and Statistics Act 1905: compilation 8 → compilation 9 (DOCX route)", "before_label": f"compilation 8, start {meta[old_id]['version_start']}", "after_label": f"compilation 9, start {meta[new_id]['version_start']}",
  "description": f"Both DOCX files were downloaded from the Register API (SHA-256 {res[old_id]['sha256'][:12]}… and {res[new_id]['sha256'][:12]}…). The file hashes differ, so the new file is re-converted; <b>only the blocks whose content hash is new need their derived structure (and anything built from it, such as an index or an answer) recomputed</b>; the counts below are measured, but this demo does not build a search index, so no index refresh is shown. The changed passages are highlighted. The Register gives a 'start' date per version; this page calls it a <b>compilation start</b>, not an effective date (effective dates: unknown).",
  "stats": [[len(nd["blocks"]), "blocks in compilation 9"], [reused, "blocks reused unchanged (content hash seen in compilation 8)"], [len(nd["blocks"]) - reused, "blocks new or modified (re-indexed)"], [len(hunks), "difffold hunks"], [f"{wall(new_id)} s", "webfold convert wall time, new file (whole-file; not incremental)"]],
  "diff_tool": f"Passage diff by difffold <code>dfdiff</code> (line differ, minimal objective). Reuse counts and word highlighting are the demo's own structural diff over the structured blocks, not difffold.", "changes": changes,
  "answer": "<b>Question: how must the Minister direct the Statistician to collect additional statistical information under section 9(1)(b)?</b><br>Against <b>compilation 8</b> (start 2016-10-21): by <i>notice in writing</i>.<br>Against <b>compilation 9</b> (start 2020-10-01): by <i>legislative instrument</i>. The answer for the new version cites registerId C2020C00296 (compilation start 2020-10-01). No search index or answer engine is part of this demo; the two answers are read from the two versions' blocks.",
  "unified": unified[:6000], "n_hunks": len(hunks), "reused_blocks": reused, "blocks_new": len(nd["blocks"]), "blocks_old": len(od["blocks"])})

# ---- scenario 2: XLSX cell diff
oa, na = "cpi-aug-2026_640101.xlsx", "cpi-sep-2026_640101.xlsx"
ox, nx = L(oa), L(na)
def cells(d): return {(b["sheet"], c["a1"]): c for b in d["blocks"] if b["kind"] == "table" for c in b["cells"]}
oc, nc = cells(ox), cells(nx)
ch, add, rem = [], [], []
for k, c in nc.items():
    if k not in oc: add.append(k)
    elif oc[k]["value"] != c["value"]: ch.append(k)
rem = [k for k in oc if k not in nc]
row = lambda k: int(re.search(r"\d+", k[1]).group(0))
meta_rows = {"Data1": 10, "Index": 10**6, "Enquiries": 10**6}
data_rev = [k for k in ch if k[0] == "Data1" and row(k) > 10]
meta_ch = [k for k in ch if k not in data_rev]
unified2 = subprocess.run([DF, "-U0", str(ROOT / res[oa]["md_file"]), str(ROOT / res[na]["md_file"])], capture_output=True, text=True).stdout
def colhead(sheet, a1):
    col = re.match(r"[A-Z]+", a1).group(0); r = int(re.search(r"\d+", a1).group(0))
    hd = nc.get((sheet, col + "1")) or oc.get((sheet, col + "1")); d = nc.get((sheet, "A" + str(r))) or oc.get((sheet, "A" + str(r)))
    return (hd["value"] if hd else "") + " | " + (d["display"] if d else "")
cl = []
for k in (sorted(data_rev, key=lambda k: (row(k), k[1])) + sorted(meta_ch, key=lambda k: (k[0] != "Data1", row(k), k[1]))[:6]):
    cl.append({"where": f"{k[0]}!{k[1]} · {colhead(*k)}", "before_html": html.escape(str(oc[k]["value"])), "after_html": '<span class="ins">' + html.escape(str(nc[k]["value"])) + "</span>", "doc_after": na, "block_after": next(b["id"] for b in nx["blocks"] if b["kind"] == "table" and b["sheet"] == k[0]), "kind": "changed"})
for k in sorted(add, key=lambda k: (k[0], int(re.search(r"\d+", k[1]).group(0)), k[1]))[:10]:
    cl.append({"where": f"{k[0]}!{k[1]} (new cell) · {colhead(*k)}", "before_html": "<i>(cell absent)</i>", "after_html": '<span class="ins">' + html.escape(str(nc[k]["value"])) + "</span>", "doc_after": na, "block_after": next(b["id"] for b in nx["blocks"] if b["kind"] == "table" and b["sheet"] == k[0]), "kind": "added"})
b40 = nc.get(("Data1", "B40")); b39 = oc.get(("Data1", "B39"))
out["scenarios"].append({"id": "cpi", "title": "ABS Consumer Price Index Table 1: August 2026 release → September 2026 release (XLSX route)", "before_label": "August 2026 release (released 30/09/2026 11:30am AEST per its page)", "after_label": "September 2026 release (released 28/10/2026 11:30am AEDT per its page)",
  "description": "Both workbooks were downloaded from the ABS release pages (the previous-release link was taken from the September page, not guessed). Cells are compared by sheet and A1 coordinate; only cells that differ are re-derived. The list below shows a sample of the metadata changes and the new month's cells.",
  "stats": [[len(nc), "cells in the September workbook"], [len(nc) - len(ch) - len(add), "cells unchanged"], [len(data_rev), "existing observations whose value was revised"], [len(meta_ch), "metadata cells updated (Series End, No. Obs.)"], [len(add), "new cells (the new month's row)"], [len(rem), "cells removed"]],
  "diff_tool": "difffold <code>dfdiff</code> was run on the Markdown of the two workbooks (line = spreadsheet row) and found %d hunk(s); the cell mapping below is the demo's own cell-by-cell comparison from the XLSX XML." % len(re.findall(r"^@@", unified2, re.M)), "changes": cl,
  "answer": f"<b>Question: what is the CPI index number for All groups, Australia, for the latest month?</b><br>August release: {b39['value'] if b39 else 'n/a'} (Data1!B39, Aug-2026). September release: <b>{b40['value'] if b40 else 'n/a'}</b> (Data1!B40, Sep-2026), cited to the September 2026 release workbook.",
  "unified": unified2[:4000], "n_changed": len(ch), "n_added": len(add), "n_removed": len(rem)})
json.dump(out, open(ROOT / "data/changes.json", "w"), indent=1)
print({s["id"]: s["stats"] for s in out["scenarios"]})
