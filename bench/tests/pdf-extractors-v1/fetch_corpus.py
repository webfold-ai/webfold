#!/usr/bin/env python3
"""Download the sampled PDFs and the (filtered) test jsonl files into WORK/bench_data.

usage: fetch_corpus.py WORK_DIR
- verifies/records sha256 per PDF into corpus-manifest.json (first run records, later runs verify)
- writes WORK/bench_data/<category>.jsonl restricted to the sampled PDFs
"""
import argparse, hashlib, json, pathlib, sys, urllib.request, time

here = pathlib.Path(__file__).parent
ap = argparse.ArgumentParser()
ap.add_argument("work", type=pathlib.Path)
ap.add_argument("--manifest", type=pathlib.Path, default=here / "corpus-manifest.json")
a = ap.parse_args()
work = a.work
man = json.load(open(a.manifest))
immutable = bool(man.get("immutable_full_group"))
if immutable and not all("sha256" in e and "size" in e for e in man["pdfs"]):
    sys.exit("immutable full-group manifest requires every input digest and size")
rev = man["dataset_rev"]
base = f"https://huggingface.co/datasets/allenai/olmOCR-bench/resolve/{rev}/"
JSONL = ["arxiv_math", "headers_footers", "long_tiny_text", "multi_column", "old_scans", "old_scans_math", "table_tests"]
if immutable:
    JSONL = man["annotation_groups"]
    if any(name not in {"arxiv_math", "headers_footers", "long_tiny_text", "multi_column", "old_scans", "old_scans_math", "table_tests"} for name in JSONL):
        sys.exit("unknown official annotation group")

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
    if immutable and dest.stat().st_size != e["size"]:
        sys.exit(f"size mismatch for {e['path']}")
    h = hashlib.sha256(dest.read_bytes()).hexdigest()
    if "sha256" in e and e["sha256"] != h:
        sys.exit(f"sha256 mismatch for {e['path']}")
    if "sha256" not in e:
        e["sha256"] = h
        changed = True
    sampled[e["path"].split("bench_data/pdfs/")[1]] = e["category"]
if changed:
    json.dump(man, open(a.manifest, "w"), indent=1)
for name in JSONL:
    raw = work / "bench_data" / "_full" / f"{name}.jsonl"
    if not raw.exists():
        get(base + f"bench_data/{name}.jsonl", raw)
    if immutable and hashlib.sha256(raw.read_bytes()).hexdigest() != man["annotation_sha256"][name]:
        sys.exit(f"annotation digest mismatch for {name}")
    rows = [l for l in raw.read_text().splitlines() if l.strip()]
    keep = [l for l in rows if json.loads(l)["pdf"] in sampled]
    if immutable and (len(keep) != len(rows) or {json.loads(l)["pdf"] for l in rows} != set(sampled)):
        sys.exit(f"manifest does not contain complete official {name} group")
    selected = work / "bench_data" / f"{name}.jsonl"
    if immutable:
        selected.write_bytes(raw.read_bytes())
    else:
        selected.write_text("\n".join(keep) + "\n")
    print(name, len(keep), "of", len(rows), "tests")
