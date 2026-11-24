#!/usr/bin/env python3
"""Rewrite the `file:///...` links that webfold 0.1.0 wrote for the two saved ABS HTML pages, and carry the change through every derived file.

Why: `webfold convert <local .html>` has no base URL, so root-relative links such as `/statistics/...` became
`file:///statistics/...` (history item 6; fixed in webfold #144, which resolves them against --base, <base href> or the page's
canonical/og:url). The raw HTML of cpi-aug-2026-release.html is not kept (raw/ is not committed and a fresh download has a
different SHA-256), so the two outputs cannot be regenerated with the fixed binary; this script applies the rule instead:

    file:///<path>  ->  <scheme>://<host>/<path>     (scheme and host of the document's source_url in data/documents-meta.json)

Check of the rule: for cpi-latest-release.html the original bytes (SHA-256 in documents-meta.json) are available; webfold built
from the merged #144 head (aea4ac2) writes exactly the rewritten Markdown (data/evidence/defect-fixes/file-url-rewrite-check.txt).

Touched, in this order (all deterministic, safe to re-run; a second run changes nothing):
  out/md/<id>.md, out/md-after/<id>.md       the Markdown
  out/rec/<id>.json, out/rec-after/<id>.json  md_sha256, md_chars; `md_links_rewritten` keeps the hash before the rewrite
                                              (attempts[].chars stay as the tool reported them)
  data/process-results*.json                  rebuilt by pipeline/aggregate.py
  out/json/<id>.json                          rebuilt by pipeline/structure.py <id>
  site/data/docs/<id>.json                    rebuilt from the same structure; `original` and the two build_site_data header
                                              keys (route_baseline, parser) are kept, parser gains the rewrite note
  site/data/manifest.json                     n_chars and parser of the document
"""
import hashlib, json, pathlib, re, subprocess, sys
from urllib.parse import urlsplit

ROOT = pathlib.Path(__file__).resolve().parent.parent
sys.path.insert(0, str(pathlib.Path(__file__).parent))
SCRIPT = "pipeline/rewrite_file_urls.py"
NOTE = "; links rewritten file:/// -> https://www.abs.gov.au/ by " + SCRIPT


def sha(b):
    return hashlib.sha256(b).hexdigest()


meta = json.load(open(ROOT / "data/documents-meta.json"))
ids = sorted(p.name[:-len(".md")] for p in (ROOT / "out/md").glob("*.html.md") if b"file:///" in p.read_bytes())
ids += [i for i in sorted(p.name[:-len(".md")] for p in (ROOT / "out/md-after").glob("*.html.md")) if i not in ids and b"file:///" in (ROOT / "out/md-after" / (i + ".md")).read_bytes()]
already = sorted(json.load(open(p))["id"] for p in (ROOT / "out/rec").glob("*.html.json") if "md_links_rewritten" in json.load(open(p)))
touched = []
for did in ids:
    u = urlsplit(meta[did]["source_url"])
    origin = f"{u.scheme}://{u.netloc}/"
    for d in ("out/md", "out/md-after"):
        p = ROOT / d / (did + ".md")
        old = p.read_bytes()
        n = old.count(b"file:///")
        new = old.replace(b"file:///", origin.encode())
        rec_p = ROOT / ("out/rec" if d == "out/md" else "out/rec-after") / (did + ".json")
        rec = json.load(open(rec_p))
        assert rec["md_file"] == f"{d}/{did}.md" and rec["md_sha256"] == sha(old), (rec_p, "record does not match the file")
        p.write_bytes(new)
        rec["md_links_rewritten"] = {"script": SCRIPT, "rule": "file:/// -> " + origin, "links": n, "md_sha256_before": rec["md_sha256"], "md_chars_before": rec["md_chars"]}
        rec["md_sha256"] = sha(new); rec["md_chars"] = len(new.decode("utf-8"))
        rec_p.write_text(json.dumps(rec))
    touched.append(did)

subprocess.run([sys.executable, str(ROOT / "pipeline/aggregate.py")], check=True)
if touched:
    subprocess.run([sys.executable, str(ROOT / "pipeline/structure.py")] + touched, check=True)
    import structure
    res = json.load(open(ROOT / "data/process-results-after.json"))
    manifest_p = ROOT / "site/data/manifest.json"
    manifest = json.load(open(manifest_p))
    for did in touched:
        site_p = ROOT / "site/data/docs" / (did + ".json")
        mrow = next(x for x in manifest["documents"] if x["id"] == did)
        mrow["n_chars"] = res[did]["md_chars"]
        if NOTE not in mrow["parser"]:
            mrow["parser"] += NOTE
        if site_p.exists():
            cur = json.load(open(site_p))
            doc, md, rendered = structure.build(did, res[did], meta[did])
            doc["md"] = rendered; doc["original"] = cur["original"]
            for k in ("route_baseline", "parser"):
                doc["header"][k] = cur["header"][k]
            if NOTE not in doc["header"]["parser"]:
                doc["header"]["parser"] += NOTE
            site_p.write_text(json.dumps(doc, ensure_ascii=False))
    manifest_p.write_text(json.dumps(manifest))
print("rewritten:", touched or "nothing (already done: %s)" % already)
