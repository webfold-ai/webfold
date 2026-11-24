"""results/<date>/summary.json + per_record.json -> report.md (OUR derived metric; not DevDex's)."""
import json, sys
from pathlib import Path
d = Path(sys.argv[1]); s = json.loads((d / "summary.json").read_text()); rows = json.loads((d / "per_record.json").read_text())
E = s["env"]; L = ["# DevDex docs-track gold-snippet survival: report (OUR derived metric, NOT DevDex recall/MRR, no rank)", "",
    f"Run {E['date_utc']}; tokenizer {E['tokenizer']}; trafilatura {E['versions']['trafilatura']}, readability-lxml {E['versions']['readability-lxml']}, html2text {E['versions']['html2text']}. Protocol: PROTOCOL.md.", "",
    f"Public docs-track records: {s['records_total']}. Excluded before fetching: {s['excluded']}. Records with a resolved page: {s['scored_records']}. Fetch status: {s['fetch_status']}. "
    f"Pages fetched OK: {s['pages_ok']}; of them **ceiling true** (every anchor is in the page's own visible text): {s['page_ceiling_true']}. Median visible-text tokens per fetched page: {s['page_tokens_median_visible_text']}.", "",
    "## Survival on ceiling records (all anchors of the expected answer present in the tool's output)", "",
    "| tool | ceiling records | all anchors survive | mean anchor recall | median o200k tokens (ceiling records) | median tokens (all fetched) | errors | empty | false-positive control (all-present / trials) |", "|---|---|---|---|---|---|---|---|---|"]
for n, v in s["summary"].items():
    L.append(f"| {n} | {v['ceiling_records']} | {v['survive_all']} | {v['mean_recall']} | {v['tokens_median_ceiling']} | {v['tokens_median_all_fetched']} | {v['errors']} | {v['empty']} | {v['fp']['all_present']} / {v['fp']['trials']} |")
L += ["", "## Gap records (ceiling true, tool output lacks at least one anchor), by tool", ""]
for n, v in s["summary"].items():
    L.append(f"- **{n}**: {len(v['gap_ids'])} gaps" + (": " + ", ".join(v["gap_ids"][:15]) + (" ..." if len(v["gap_ids"]) > 15 else "") if v["gap_ids"] else ""))
L += ["", "## Per-site fetch outcomes", "", "| site | resolved records | fetched OK | ceiling |", "|---|---|---|---|"]
from collections import defaultdict
agg = defaultdict(lambda: [0, 0, 0])
for r in rows:
    a = agg[r["site"]]; a[0] += 1; a[1] += r["status"] == "ok"; a[2] += bool(r.get("ceiling"))
for k, (a, b, c) in sorted(agg.items()): L.append(f"| {k} | {a} | {b} | {c} |")
L += ["", "## What this does not show", "", "Not DevDex's recall@10 or MRR@10, not search or agent quality, not any vendor arm; the expected answer's anchors are only its checkable part; page resolution (sitemap stem match) is ours; "
      "pages may differ from those the records were written from; 201 public records only. See PROTOCOL.md section 5."]
(d / "report.md").write_text("\n".join(L) + "\n"); print("report written")
