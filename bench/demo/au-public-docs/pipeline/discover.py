#!/usr/bin/env python3
"""Stage 1: discover the slice via the Federal Register of Legislation public API.
Slice = every Register title whose name contains 'Census and Statistics' (the API's own @odata.count is the expected inventory).
Paginates with $top/$skip, then lists document metadata (no bytes) for every title. Everything goes through acquire.py (logged)."""
import json, sys, os, urllib.parse, pathlib
sys.path.insert(0, str(pathlib.Path(__file__).parent))
import acquire
API = "https://api.prod.legislation.gov.au/v1"
ROOT = acquire.ROOT
STAGE_PREFIX = os.environ.get("DISCOVER_STAGE", "")  # "monitor-" for the second (change-monitoring) pass
OUTNAME = os.environ.get("DISCOVER_OUT", "inventory-raw.json")
PAGE = 10
q = "contains(name,'Census and Statistics')"
titles, expected, skip, page = [], None, 0, 0
while True:
    url = f"{API}/titles?$filter={urllib.parse.quote(q)}&$count=true&$top={PAGE}&$skip={skip}&$orderby=id&$select=id,name,makingDate,collection,subCollection,isPrincipal,isInForce,status,year,number,asMadeRegisteredAt"
    rec, body = acquire.fetch(url, stage=STAGE_PREFIX + "discovery", note=f"titles page {page} skip={skip}", accept="application/json")
    d = json.loads(body)
    expected = d.get("@odata.count", expected)
    titles += d["value"]
    acquire.LOG.open("a").write(json.dumps({"ts": acquire.now(), "stage": STAGE_PREFIX + "discovery", "event": "page_summary", "page": page, "skip": skip, "items_on_page": len(d["value"]), "found_so_far": len(titles), "expected": expected, "has_next": "@odata.nextLink" in d}) + "\n")
    if len(d["value"]) < PAGE and "@odata.nextLink" not in d:
        break
    skip += PAGE; page += 1
ids = [t["id"] for t in titles]
assert len(ids) == len(set(ids))
inv = {"slice": "Federal Register of Legislation titles whose name contains 'Census and Statistics'", "query": q, "expected_from_api_count": expected, "found": len(titles), "titles": titles}
for i, t in enumerate(titles):
    sel = "titleId,start,retrospectiveStart,rectificationVersionNumber,type,uniqueTypeNumber,volumeNumber,format,compilationNumber,registerId,rectified,versionType,extension,mimeType,fileName,pageCount,sizeInBytes,isAuthorised,name"
    url = f"{API}/documents?$filter={urllib.parse.quote(f'titleId eq ' + chr(39) + t['id'] + chr(39))}&$top=100&$select={sel}"
    rec, body = acquire.fetch(url, stage=STAGE_PREFIX + "metadata", note=f"documents of {t['id']} ({i+1}/{len(titles)})", accept="application/json")
    try:
        t["documents"] = json.loads(body)["value"]
    except Exception as e:
        t["documents"] = None; t["documents_error"] = f"{rec.get('status')} {e}"
(ROOT / "data").mkdir(exist_ok=True)
json.dump(inv, open(ROOT / "data" / OUTNAME, "w"), indent=1)
print(expected, len(titles))
