"""NAIVE baseline: what a first-attempt requests/curl script does against a Web Forms grid. It GETs the search page ONCE, copies the hidden
fields (__VIEWSTATE, __VIEWSTATEGENERATOR, __EVENTVALIDATION) and REPLAYS those same stale values for every page request, changing only
__EVENTARGUMENT=Page$N. No refresh of hidden fields, no session handling; it accepts whatever comes back with HTTP 200 and stores the body.
usage: naive_requests.py --base URL --workflow W1|W2|W3 --out DIR"""
import argparse, html, json, re
from pathlib import Path
import requests

ap = argparse.ArgumentParser()
ap.add_argument("--base", required=True); ap.add_argument("--workflow", required=True); ap.add_argument("--out", required=True)
ap.add_argument("--max-pages", type=int, default=260)
a = ap.parse_args()
out = Path(a.out); (out / "attachments").mkdir(parents=True, exist_ok=True)
s = requests.Session()
h = s.get(a.base + "/Search.aspx").text
hid = {n: html.unescape(v) for n, v in re.findall(r'<input type="hidden" name="([^"]+)" id="[^"]*" value="([^"]*)"', h)}
pf = open(out / "pages.jsonl", "w")
reqs = 1
if a.workflow in ("W2", "W3"):  # best effort: post the filter straight away (no autopostback step), with the stale fields
    d = dict(hid, **{"ctl00$Content$ddlJurisdiction": "2", "ctl00$Content$ddlType": "Policy", "ctl00$Content$ddlYear": "0", "ctl00$Content$btnSearch": "Search"})
    r = s.post(a.base + "/Search.aspx", data=d); reqs += 1
    pf.write(json.dumps({"kind": "results", "page": 1, "http": r.status_code, "text": r.text if r.status_code == 200 else ""}) + "\n")
pages = 1 if a.workflow == "W2" and False else a.max_pages
n_total = None
for p in range(2, pages + 1):
    d = dict(hid, **{"__EVENTTARGET": "ctl00$Content$gv", "__EVENTARGUMENT": f"Page${p}"})
    r = s.post(a.base + "/Search.aspx", data=d); reqs += 1
    pf.write(json.dumps({"kind": "results", "page": p, "http": r.status_code, "text": r.text if r.status_code == 200 else ""}) + "\n")
if a.workflow == "W1":
    pf.write(json.dumps({"kind": "results", "page": 1, "http": 200, "text": h}) + "\n")
(out / "run.json").write_text(json.dumps({"requests": reqs, "restarts": 0}))
