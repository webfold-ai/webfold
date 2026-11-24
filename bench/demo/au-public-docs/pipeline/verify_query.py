#!/usr/bin/env python3
"""Task 5 verification: ask the Register API a *different* question than discovery did (server-side filter on collection and isInForce) and keep the answer."""
import json, sys, urllib.parse, pathlib
sys.path.insert(0, str(pathlib.Path(__file__).parent))
import acquire
q = "contains(name,'Census and Statistics') and collection eq 'Act' and isInForce eq true"
url = "https://api.prod.legislation.gov.au/v1/titles?$filter=" + urllib.parse.quote(q) + "&$count=true&$select=id,name,collection,isInForce,status&$orderby=id"
rec, body = acquire.fetch(url, stage="verify", note="task 5: server-side filter Act + in force", accept="application/json")
d = json.loads(body)
inv = json.load(open(acquire.ROOT / "data/inventory-raw.json"))
mine = sorted(t["id"] for t in inv["titles"] if t["collection"] == "Act" and t["isInForce"] is True)
theirs = sorted(v["id"] for v in d["value"])
out = {"query": q, "api_count": d.get("@odata.count"), "api_ids": theirs, "pipeline_ids": mine, "match": mine == theirs, "titles": {v["id"]: v["name"] for v in d["value"]}}
json.dump(out, open(acquire.ROOT / "data/task5-verification.json", "w"), indent=1); print(out["match"], theirs)
