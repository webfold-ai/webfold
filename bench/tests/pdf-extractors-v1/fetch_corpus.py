#!/usr/bin/env python3
"""Download the sampled PDFs and the (filtered) test jsonl files into WORK/bench_data.

usage: fetch_corpus.py WORK_DIR
- verifies/records sha256 per PDF into corpus-manifest.json (first run records, later runs verify)
- writes WORK/bench_data/<category>.jsonl restricted to the sampled PDFs
"""
import hashlib, json, pathlib, sys, urllib.request, time

here = pathlib.Path(__file__).parent
work = pathlib.Path(sys.argv[1])
man = json.load(open(here / "corpus-manifest.json"))
rev = man["dataset_rev"]
base = f"https://huggingface.co/datasets/allenai/olmOCR-bench/resolve/{rev}/"
JSONL = ["arxiv_math", "headers_footers", "long_tiny_text", "multi_column", "old_scans", "old_scans_math", "table_tests"]

def get(url, dest):
    dest.parent.mkdir(parents=True, exist_ok=True)
    for i in range(4):
        try:
            with urllib.request.urlopen(url, timeout=120) as r:
                dest.write_bytes(r.read())
            return
        except Exception as e:
            if i == 3:
                raise
            time.sleep(2 * (i + 1))

changed = False
sampled = {}
for e in man["pdfs"]:
    dest = work / e["path"]
    if not dest.exists():
        get(base + e["path"], dest)
    h = hashlib.sha256(dest.read_bytes()).hexdigest()
    if "sha256" in e and e["sha256"] != h:
        sys.exit(f"sha256 mismatch for {e['path']}")
    if "sha256" not in e:
        e["sha256"] = h
        changed = True
    sampled[e["path"].split("bench_data/pdfs/")[1]] = e["category"]
if changed:
    json.dump(man, open(here / "corpus-manifest.json", "w"), indent=1)
for name in JSONL:
    raw = work / "bench_data" / "_full" / f"{name}.jsonl"
    if not raw.exists():
        get(base + f"bench_data/{name}.jsonl", raw)
    rows = [l for l in raw.read_text().splitlines() if l.strip()]
    keep = [l for l in rows if json.loads(l)["pdf"] in sampled]
    (work / "bench_data" / f"{name}.jsonl").write_text("\n".join(keep) + "\n")
    print(name, len(keep), "of", len(rows), "tests")
