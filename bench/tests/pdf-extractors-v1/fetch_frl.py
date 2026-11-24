#!/usr/bin/env python3
"""Fetch the Federal Register of Legislation PDFs (and the Word versions used as paragraph references) listed in
frl-manifest.json, politely: honest User-Agent, one request per 1.5 s, sha256 verified.  Output: DIR/pdf/*.pdf,
DIR/docx/*, DIR/pairs.json.   usage: fetch_frl.py DIR [N]   (N: first N documents only, for smoke runs)"""
import hashlib, json, pathlib, sys, time, urllib.request
UA = "webfold-demo-research/0.1 (public-documents provenance demo; contact via repository webfold-ai/webfold-bench)"
here = pathlib.Path(__file__).parent
out = pathlib.Path(sys.argv[1])
(out / "pdf").mkdir(parents=True, exist_ok=True)
(out / "docx").mkdir(exist_ok=True)
pairs = {}
for d in json.load(open(here / "frl-manifest.json"))["documents"][: int(sys.argv[2]) if len(sys.argv) > 2 else None]:
    pairs[d["pdf"]] = d["docx"]
    for url, sha, dest in ((d["pdf_url"], d["pdf_sha256"], out / "pdf" / d["pdf"]), (d["docx_url"], d["docx_sha256"], out / "docx" / d["docx"])):
        if dest.exists():
            continue
        time.sleep(1.5)
        b = urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": UA}), timeout=120).read()
        if hashlib.sha256(b).hexdigest() != sha:
            sys.exit(f"sha256 mismatch for {dest.name}: the Register changed the document")
        dest.write_bytes(b)
json.dump(pairs, open(out / "pairs.json", "w"))
print(len(pairs), "documents")
