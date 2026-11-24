#!/usr/bin/env python3
"""Stage 2: download every Primary document (Pdf, Word, Epub) of every version of every title in data/inventory-raw.json.
Skips nothing silently: failures are logged by acquire.py and listed in data/download-results.json."""
import json, sys, pathlib, hashlib
sys.path.insert(0, str(pathlib.Path(__file__).parent))
import acquire
API = "https://api.prod.legislation.gov.au/v1"
ROOT = acquire.ROOT
inv = json.load(open(ROOT / "data" / "inventory-raw.json"))
out = []
only = set(sys.argv[1:])
docs = [(t, d) for t in inv["titles"] for d in (t["documents"] or []) if d["type"] == "Primary"]
for n, (t, d) in enumerate(docs):
    key = f"{d['titleId']}_{d['start'][:10]}_r{d['rectificationVersionNumber']}_{d['format'].lower()}{d['extension'].lower()}"
    if only and d["titleId"] not in only:
        continue
    url = (f"{API}/documents(titleid='{d['titleId']}',start={d['start']},retrospectivestart={d['retrospectiveStart']},"
           f"rectificationversionnumber={d['rectificationVersionNumber']},type='{d['type']}',uniqueTypeNumber={d['uniqueTypeNumber']},"
           f"volumeNumber={d['volumeNumber']},format='{d['format']}')")
    dest = ROOT / "raw" / "frl" / d["titleId"] / key
    rec, body = acquire.fetch(url, dest, stage="download", note=f"{key} ({n+1}/{len(docs)})")
    out.append({"key": key, "titleId": d["titleId"], "status": rec.get("status"), "bytes": rec.get("bytes"), "sha256": rec.get("sha256"),
                "ts": rec.get("ts"), "url": url, "expected_bytes": d["sizeInBytes"], "error": rec.get("error")})
json.dump(out, open(ROOT / "data" / ("download-results.json" if not only else "download-results.partial.json"), "w"), indent=1)
print(sum(1 for o in out if o["status"] == 200), "ok of", len(out))
