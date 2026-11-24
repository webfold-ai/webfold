"""Resolve each DevDex docs record's canonical docs-page URL from the site's sitemap (stem match, tie-break by repo-path overlap).
The records ship only {site, page_stems, repo_files}, not a URL, so this step is OURS and is reported (resolved / ambiguous / none).
Polite: sitemaps read in memory (<= 15 MB each, gz ok), 2 s between requests to a host, robots.txt consulted for the sitemap list only."""
import gzip, json, re, sys, time, urllib.parse, urllib.request
from pathlib import Path
HERE = Path(__file__).resolve().parent
UA = "webfold-bench-eval/1.0 (research; no contact)"
_last = {}


def get(url, limit=15 << 20):
    h = urllib.parse.urlsplit(url).netloc
    w = 2.0 - (time.time() - _last.get(h, 0))
    if w > 0: time.sleep(w)
    _last[h] = time.time()
    r = urllib.request.urlopen(urllib.request.Request(url, headers={"User-Agent": UA, "Accept-Encoding": "identity"}), timeout=30)
    b = r.read(limit + 1)
    if len(b) > limit: raise RuntimeError("sitemap too large")
    if url.endswith(".gz") or b[:2] == b"\x1f\x8b": b = gzip.decompress(b)
    return b.decode("utf-8", "replace")


def sitemap_urls(host_base, seen=None, depth=0):
    seen = seen if seen is not None else set()
    out = []
    roots = []
    try:
        rb = get(f"https://{host_base}/robots.txt", 1 << 20)
        roots = re.findall(r"(?im)^sitemap:\s*(\S+)", rb)
    except Exception: pass
    roots = roots or [f"https://{host_base}/sitemap.xml"]
    stack = [(u, 0) for u in roots]
    n = 0
    while stack and n < 12:
        u, dpt = stack.pop(0)
        if u in seen: continue
        seen.add(u); n += 1
        try: x = get(u)
        except Exception: continue
        locs = re.findall(r"<loc>\s*([^<\s]+)\s*</loc>", x)
        if "<sitemapindex" in x and dpt < 2:
            stack += [(l, dpt + 1) for l in locs]
        else:
            out += locs
    return out


def main():
    recs = [json.loads(l) for l in (HERE / "data" / "docs_public.jsonl").read_text().splitlines()]
    sites = sorted({r["canonical_sources"]["site"] for r in recs})
    cache = {}
    cpath = HERE / "data" / "sitemaps.json.gz"
    if cpath.exists():
        cache = json.loads(gzip.decompress(cpath.read_bytes()))
    for s in sites:
        host = s.split("/")[0]
        if host not in cache:
            cache[host] = sitemap_urls(host)
    cpath.write_bytes(gzip.compress(json.dumps(cache).encode()))
    out = []
    for r in recs:
        cs = r["canonical_sources"]; site = cs["site"]; stem = cs["page_stems"][0]
        prefix = "https://" + site.rstrip("/")
        repo_path = cs["repo_files"][0].split(":", 1)[1]
        segs = [x for x in re.split(r"[/.]", repo_path) if x]
        cands = []
        for u in cache[site.split("/")[0]]:
            if not u.startswith(prefix): continue
            path = urllib.parse.urlsplit(u).path.rstrip("/")
            last = re.sub(r"\.(html?|md|mdx)$", "", path.split("/")[-1])
            if last == stem or (stem == "index" and len(path.split("/")) > 1 and last == path.split("/")[-2]): cands.append(u)
        score = lambda u: sum(1 for sg in segs if f"/{sg}/" in urllib.parse.urlsplit(u).path + "/")
        cands.sort(key=lambda u: -score(u))
        status = "none" if not cands else ("resolved" if len(cands) == 1 or score(cands[0]) > score(cands[1]) else "ambiguous")
        out.append({"id": r["id"], "site": site, "stem": stem, "status": status, "url": cands[0] if status == "resolved" else None, "n_candidates": len(cands)})
    (HERE / "data" / "resolved.json").write_text(json.dumps(out, indent=1))
    from collections import Counter
    print(Counter(o["status"] for o in out), {h: len(v) for h, v in cache.items() if not v})


if __name__ == "__main__":
    main()
