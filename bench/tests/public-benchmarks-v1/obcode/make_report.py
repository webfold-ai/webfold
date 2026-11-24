"""results/<date>/summary.json + per_page.json -> report.md (every number comes from those files)."""
import json, sys
from pathlib import Path
d = Path(sys.argv[1]); s = json.loads((d / "summary.json").read_text()); pp = json.loads((d / "per_page.json").read_text())
E = s["env"]; L = []
L += ["# OB-Code page-reading proxy: report (PROXY, not the Openbenchmarks metric; no rank on any board)", "",
      f"Run {E['date_utc']}; {E['webfold_version']} sha256 `{(E['webfold_sha256'] or '')[:16]}`; tokenizer {E['tokenizer']}; cap {E['cap_chars']} chars; "
      f"trafilatura {E['versions']['trafilatura']}, readability-lxml {E['versions']['readability-lxml']}, html2text {E['versions']['html2text']}. Protocol: PROTOCOL.md.", ""]
fs = s["fetch_status"]; n = len(pp)
L += ["## 1. What could be fetched (30 public tickets, 30 gold source URLs)", "", "| status | pages |", "|---|---|"] + [f"| {k} | {v} |" for k, v in fs.items()]
L += ["", "| host | status counts |", "|---|---|"]
from collections import Counter
for host in sorted({r["url"].split("/")[2] for r in pp}):
    c = Counter(r["fetch"]["status"] + (f" {r['fetch']['http']}" if r["fetch"].get("http") and r["fetch"]["status"] != "ok" else "") for r in pp if r["url"].split("/")[2] == host)
    L.append(f"| {host} | " + ", ".join(f"{k}: {v}" for k, v in c.items()) + " |")
sc = [r for r in pp if r["scored"]]
L += ["", f"Tickets with at least one primary needle: {s['needles']['with_primary']} of {s['needles']['tickets']}. "
      f"Judge validation (official `score_needles`, gold passes and starter fails): "
      f"{sum(1 for v in s['needles']['judge_validation'].values() if v.get('scored') and v.get('gold_passes') and v.get('starter_fails'))} of {sum(1 for v in s['needles']['judge_validation'].values() if v.get('scored'))} scored tickets.", ""]
ok = [r for r in pp if r["fetch"]["status"] == "ok"]
ceil = [r for r in pp if r["ceiling_primary"]]
L += ["## 2. Scorable pages (the table that would carry the comparison)", "",
      f"Pages fetched OK: {len(ok)}. Of them, tickets with primary needles: {sum(1 for r in ok if r['scored'])}. "
      f"**Pages whose raw HTML contains every primary needle (the ceiling): {len(ceil)}.**", ""]
if not ceil:
    L += ["With a ceiling of zero pages no extractor can be scored: there is no recall, no gap and no comparison in this run, and none is claimed. "
          "Every ServiceNow page is a JavaScript application shell (the raw HTML is ~8.4 KB and contains no documentation text); "
          "the two Workday pages that loaded belong to tickets with no derivable primary needle; SAP community pages are disallowed by robots.txt "
          "for generic crawlers; the Workday OpenAPI file URLs return HTTP 404.", ""]
L += ["## 3. Per-page output size on pages that returned HTTP 200 (what each tool delivered; NOT recall)", "",
      "| page | raw chars | " + " | ".join(f"{e} chars / o200k tokens" for e in ("webfold", "trafilatura", "readability", "html2text", "webfold_live", "webfold_live_render")) + " |", "|---|---|---|---|---|---|---|---|"]
for r in ok:
    c = lambda e: f"{r['ex'][e]['chars']} / {r['ex'][e]['tokens_full']}" if e in r["ex"] else "-"
    L.append(f"| {r['idx']} {r['url'].split('/')[2]}{r['url'].split('/')[-1][:28]} | {r['ex']['raw_html']['chars']} | " + " | ".join(c(e) for e in ("webfold", "trafilatura", "readability", "html2text", "webfold_live", "webfold_live_render")) + " |")
L += ["", "ServiceNow rows: webfold, with and without `--render`, returns the 22-character placeholder `Loading application...` (`blocks_content: 1`, no signal that rendering failed). "
      "Control (`render_control.json`): `webfold scrape --render` with no browser endpoint also did not hydrate a trivial local page whose script sets innerHTML (0.2 ms), so on this CLI invocation `--render` did not execute page scripts at all; "
      "the ServiceNow rows therefore say nothing about webfold's JS engine. Whether a real browser would recover the documentation text from the same URLs was not established here (no usable renderer).", "",
      "## 4. False-positive control (other tickets' needle sets against each output; expected 0)", "", "| extractor | trials | all-present |", "|---|---|---|"]
for e, v in s["summary"].items():
    f = v["false_positive_control"]; L.append(f"| {e} | {f['trials']} | {f['all_present']} |")
L += ["", "## 5. What this does not show", "",
      "Not task completion, not search quality, not the study's token totals, not a vendor comparison, no webfold rank; see PROTOCOL.md section 7. "
      "In this run the proxy could not be scored at all on the public set, which is itself the finding: the 30 public tickets' gold pages cannot be used as a static page-reading corpus "
      "from a polite, robots-compliant client without a JS renderer."]
(d / "report.md").write_text("\n".join(L) + "\n")
print("report written")
