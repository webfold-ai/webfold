#!/usr/bin/env python3
"""Join inventory-raw.json + download-results.json (+ ABS downloads from the acquisition log) into data/documents-meta.json.
Everything here is copied from the API/the log; nothing is inferred. 'unknown' where the source gives nothing."""
import json, pathlib
ROOT = pathlib.Path(__file__).resolve().parent.parent
inv = json.load(open(ROOT / "data/inventory-raw.json"))
dl = {d["key"]: d for d in json.load(open(ROOT / "data/download-results.json"))}
meta = {}
FRL_ATTR = "Sourced from the Federal Register of Legislation at {date}. For the latest information on Australian Government law please go to https://www.legislation.gov.au."
tmap = {t["id"]: t for t in inv["titles"]}
for t in inv["titles"]:
    for d in t["documents"] or []:
        if d["type"] != "Primary": continue
        key = f"{d['titleId']}_{d['start'][:10]}_r{d['rectificationVersionNumber']}_{d['format'].lower()}{d['extension'].lower()}"
        r = dl.get(key)
        if not r: continue
        meta[key] = {"source_id": "frl-api", "title_id": t["id"], "title": t["name"], "collection": t["collection"], "title_status_at_check": t["status"],
                     "version_start": d["start"][:10], "compilation_number": d["compilationNumber"], "register_id": d["registerId"], "rectification_version": d["rectificationVersionNumber"],
                     "format": d["format"], "extension": d["extension"], "is_authorised_version": d["isAuthorised"], "api_page_count": d["pageCount"],
                     "source_url": r["url"], "acquired_at": r["ts"], "http_status": r["status"], "bytes": r["bytes"], "sha256": r["sha256"],
                     "licence": "CC BY 4.0 (Federal Register of Legislation terms of use, except Commonwealth Coat of Arms and third-party material)",
                     "attribution": FRL_ATTR.format(date=r["ts"][:10].replace("2026-11-12", "12 November 2026")), "effective_date": "unknown (the API gives 'start' of the version; this demo calls it 'compilation start', not an effective date)"}
# ABS
log = [json.loads(l) for l in open(ROOT / "data/acquisition-log.jsonl")]
for r in log:
    if r.get("stage") in ("abs-download", "abs-discovery") and r.get("status") == 200 and r.get("saved_as"):
        name = pathlib.Path(r["saved_as"]).name
        meta[name] = {"source_id": "abs", "title": name, "source_url": r["url"], "acquired_at": r["ts"], "http_status": 200, "bytes": r["bytes"], "sha256": r["sha256"],
                      "licence": "CC BY 4.0 (ABS website copyright page, except logos, Coat of Arms, third-party and microdata)", "attribution": "Source: Australian Bureau of Statistics, accessed 12 November 2026, CC BY 4.0", "effective_date": "unknown (see page 'Release date and time' and 'Reference period' fields)"}
json.dump(meta, open(ROOT / "data/documents-meta.json", "w"), indent=1)
print(len(meta))
