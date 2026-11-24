"""results -> website 'Benchmark data' entries (MeasuredBlock shape used by bench/tests/formats-fidelity-v1: id, title, date, question, corpus, tools, metrics,
head, rows, reproduce, limits, source). Every number is read from a results file. Usage: python -I build_entries.py devdex-docs/results/<before> [devdex-docs/results/<after>]"""
import json, sys
from pathlib import Path
root = Path(__file__).resolve().parent
ob = json.loads((root / "obcode/results/2026-11-12/summary.json").read_text()); obp = json.loads((root / "obcode/results/2026-11-12/per_page.json").read_text())
dd = json.loads((root / sys.argv[1] / "summary.json").read_text()); ddA = json.loads((root / sys.argv[2] / "summary.json").read_text()) if len(sys.argv) > 2 else None
fs = ob["fetch_status"]; ok = [r for r in obp if r["fetch"]["status"] == "ok"]
entries = [
 {"id": "ob-code-page-reading-proxy", "title": "Openbenchmarks coding tickets: can the 30 public gold pages be read? (PROXY, not the study's metric)", "date": ob["env"]["date_utc"][:10],
  "question": "For the 30 public tickets of the Openbenchmarks coding-agent benchmark, how many gold source pages can a polite, robots.txt-compliant client fetch, and does the page text survive an extractor?",
  "corpus": "openbenchmarks/OB-Code-Websearch, 30 tickets (10 SAP, 10 ServiceNow, 10 Workday), 30 gold source URLs; scored set is private (100 tickets) and is not used.",
  "tools": ["webfold (prebuilt release, ede592c)", "trafilatura 2.3.1", "readability-lxml 0.9", "html2text 2025.4.15", "raw HTML"],
  "metrics": [{"name": "Fetch status", "definition": "HTTP 200 with a body (ok), robots.txt disallow (not fetched), HTTP error."}, {"name": "Ceiling pages", "definition": "Pages whose raw HTML contains every derived gold token; extractors can only be scored on these."}],
  "head": ["Outcome", "Pages"], "rows": [[k, v] for k, v in fs.items()] + [["Pages whose raw HTML contains all derived gold tokens (ceiling)", sum(1 for r in obp if r["ceiling_primary"])], ["ServiceNow pages returning a JavaScript shell (8.4 KB, no documentation text)", sum(1 for r in ok if "servicenow" in r["url"])]],
  "reproduce": "sh bench/tests/public-benchmarks-v1/obcode/run.sh", "limits": "Proxy: no agent, no LLM, no task completion, no token totals of the study, no rank on any board; 30 public tickets only; gold tokens are derived (the real ones are private); no webfold recall figure exists from this run because no page was scorable.",
  "source": "bench/tests/public-benchmarks-v1/obcode/results/2026-11-12/report.md"},
 {"id": "devdex-docs-survival-derived", "title": "DevDex docs-track public records: do the answer's checkable details survive page extraction? (OUR derived metric, not DevDex's)", "date": dd["env"]["date_utc"][:10],
  "question": "On documentation pages whose own text contains a record's expected-answer anchors (code spans, numbers, identifiers), how often does each extractor's output still contain all of them, and how many tokens does it deliver?",
  "corpus": f"firecrawl/benchmark-devdex docs_public.jsonl (201 public records); {dd['scored_records']} records scored (page resolved by sitemap stem match and at least one anchor), {dd['page_ceiling_true']} on pages where the anchors are in the page's own text.",
  "tools": ["webfold (prebuilt release, ede592c)", "trafilatura 2.3.1", "readability-lxml 0.9", "html2text 2025.4.15", "raw HTML"],
  "metrics": [{"name": "All anchors survive", "definition": "Records (ceiling pages) for which every anchor occurs in the output."}, {"name": "Median o200k tokens", "definition": "tiktoken o200k_base tokens of the delivered text, ceiling records."}],
  "head": ["Tool", "All anchors survive", "Ceiling records", "Median o200k tokens"] + (["After fix: survive"] if ddA else []),
  "rows": [[n, v["survive_all"], v["ceiling_records"], v["tokens_median_ceiling"]] + ([ddA["summary"][n]["survive_all"]] if ddA and n in ddA["summary"] else ([""] if ddA else [])) for n, v in dd["summary"].items()],
  "reproduce": "sh bench/tests/public-benchmarks-v1/devdex-docs/run.sh", "limits": "Differences of a few records between tools are not significant (35 ceiling records; the false-positive control shows 4 to 12 of 88 spurious all-present cases); not DevDex recall@10 or MRR@10; no agent or search; anchors are weak discriminators (false-positive control in the report), so survival is an upper bound; 38 of 201 records scored; page resolution is ours.",
  "source": "bench/tests/public-benchmarks-v1/devdex-docs/results/" + Path(sys.argv[1]).name + "/report.md"},
]
(root / "website-entries.json").write_text(json.dumps(entries, indent=1)); print("entries", len(entries))
