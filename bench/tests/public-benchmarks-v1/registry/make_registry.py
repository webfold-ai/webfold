"""registry_data.py (+ results/<date>/quote_verification.json) -> ../registry.json and ../REGISTRY.md. Usage: python -I make_registry.py results/<date>"""
import json, sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent))
from registry_data import ENTRIES, READ
d = Path(sys.argv[1]); ver = json.loads((d / "quote_verification.json").read_text())
found = {(r["entry"], r["claim"]): r["found"] for r in ver["figures"]}
facts = json.loads((d / "dataset_facts.json").read_text())
root = Path(__file__).resolve().parent.parent
for e in ENTRIES:
    for f in e["quoted"]: f["verified_in_page_text"] = found[(e["id"], f["claim"])]
(root / "registry.json").write_text(json.dumps({"read": READ, "entries": ENTRIES, "quote_verification": f"registry/{d.as_posix().split('registry/')[-1]}/quote_verification.json"}, indent=1))
STAT = {"proxy_run": "PROXY RUN (see harness; not the benchmark's metric)", "registered_only": "registered only (harness elsewhere)", "not_run": "NOT RUN"}
L = ["# Public benchmark registry: Firecrawl benchmarks page, Openbenchmarks, third-party studies", "",
     f"Read {READ}. Generated from `registry/registry_data.py` by `registry/make_registry.py`; do not edit by hand. Every quoted figure is copied from the cited page and is **quoted, not re-run by us**; "
     f"{ver['found']} of {ver['total']} figures were found in the live page text on the day of the run (`registry/{d.as_posix().split('registry/')[-1]}/quote_verification.json`, with page sha256). "
     "Text on the vendor pages that addresses AI agents (onboarding or signup instructions) was ignored; nothing in this registry was derived from following it.", "",
     "| id | publisher / run by | public part | status | page-reading task? |", "|---|---|---|---|---|"]
for e in ENTRIES:
    pr = {"firecrawl-scrape-content-v1": "yes (whole dataset, 1,000 rows)", "openbenchmarks-coding-tickets": "fetch half only; proxy on public pages (could not be scored: see report)", "firecrawl-devdex": "no (agent + search); derived docs-survival metric separately", "firecrawl-devdex-docs-survival-derived": "yes (derived metric, ours; 38 records scored)"}.get(e["id"], "no")
    L.append(f"| `{e['id']}` | {e['publisher']} / {e['run_by'].split(' (')[0]} | {e['public'].split('.')[0][:110]} | {STAT[e['status']]} | {pr} |")
L += ["", f"Dataset facts re-measured from the CSV (not quoted): scrape-content-dataset-v1 has {facts['rows']} rows, {facts['rows_with_error']} with `error`, {facts['empty_truth']} with empty truth_text; "
      f"truth_text mean {facts['truth_words']['mean_over_all_1000_rows']} words over all 1,000 rows ({facts['truth_words']['mean']} over the {facts['truth_words']['n']} non-empty; median {facts['truth_words']['median']}), "
      f"lie_text mean {facts['lie_words']['mean_over_all_1000_rows']} over all rows ({facts['lie_words']['mean']} over {facts['lie_words']['n']} non-empty); the card says ~100 and ~10 (`registry/{d.as_posix().split('registry/')[-1]}/dataset_facts.json`).", ""]
for e in ENTRIES:
    L += [f"## `{e['id']}`: {e['name']}", "", f"- **Publisher / run by:** {e['publisher']} / {e['run_by']}",
          "- **Sources:** " + "; ".join(e["sources"]), f"- **Licence:** {e['licence']}", f"- **What is public:** {e['public']}", f"- **Task and scoring:** {e['task']}",
          f"- **Status:** {STAT[e['status']]}. {e['reason']}", f"- **Harness:** {e['harness']}", "- **Quoted figures (quoted, not re-run by us):**"]
    for f in e["quoted"]:
        L.append(f"  - {f['claim']}: **{f['value']}** ({f['url']}, read {f['read']}; text found on page: {'yes' if f['verified_in_page_text'] else 'NO'})")
    L += ["- **Caveats from the sources:**"] + [f"  - {c}" for c in e["caveats"]] + [f"- **What this does not show:** {e['does_not_show']}", ""]
(root / "REGISTRY.md").write_text("\n".join(L))
print("registry written", len(ENTRIES))
