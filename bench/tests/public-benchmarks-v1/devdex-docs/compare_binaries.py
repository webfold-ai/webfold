"""Blast radius of an extraction change: run two webfold binaries over every saved page (same bytes) and list every page whose markdown differs,
with the added/removed lines. Usage: python -I compare_binaries.py OLD_BIN NEW_BIN out.json dir1 [dir2 ...]  (dirs of *.html; base URL = http://x/)"""
import difflib, hashlib, json, subprocess, sys
from pathlib import Path
old, new, out = sys.argv[1:4]; dirs = sys.argv[4:]
def md(b, f): return json.loads(subprocess.run([b, "scrape", str(f), "http://x/", "--json"], capture_output=True, text=True, timeout=120).stdout)["markdown"]
res = {"old_sha256": hashlib.sha256(Path(old).read_bytes()).hexdigest(), "new_sha256": hashlib.sha256(Path(new).read_bytes()).hexdigest(), "pages": 0, "changed": []}
for d in dirs:
    for f in sorted(Path(d).glob("*.html")):
        res["pages"] += 1
        a, b = md(old, f), md(new, f)
        if a != b:
            diff = [l for l in difflib.unified_diff(a.splitlines(), b.splitlines(), lineterm="", n=0) if not l.startswith(("---", "+++", "@@"))]
            res["changed"].append({"page": f"{Path(d).parent.name}/{f.name}", "chars_old": len(a), "chars_new": len(b), "added": sum(1 for l in diff if l[0] == "+"), "removed": sum(1 for l in diff if l[0] == "-"), "diff_head": [l[:160] for l in diff[:12]]})
Path(out).write_text(json.dumps(res, indent=1)); print(res["pages"], "pages,", len(res["changed"]), "changed")
