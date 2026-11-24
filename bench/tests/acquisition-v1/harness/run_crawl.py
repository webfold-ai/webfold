#!/usr/bin/env python3
"""Track 2: crawl completeness against a known inventory (303 canonical docs). The denominator is the fixture's INVENTORY; the
numerator is read from the SERVER's request log (what each tool actually retrieved with HTTP 200), not from the tool's own report."""
import argparse, datetime, json, os, shutil, sys, tempfile, urllib.request
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "fixtures"))
from common import Server, run, write_json, WEBFOLD, ROOT
import crawl_site as cs

INFRA = ("/robots.txt", "/sitemap_index.xml", "/sitemap-1.xml", "/sitemap-2.xml.gz", "/feed.xml", "/data/manifest.json", "/__log", "/__reset")
TIMEOUT = 120


def metrics(log):
    reqs = [(p, c) for p, c in log if p.split("?")[0] not in INFRA]
    ok = {p for p, c in reqs if c == 200}
    inv_urls = {p for p in ok if cs.canonical(p)}
    found = {cs.canonical(p) for p in inv_urls}
    trap = {p for p in ok if p.startswith(cs.TRAP_PREFIXES)}
    other = ok - inv_urls - trap
    kinds = {}
    for d, (path, k) in cs.INVENTORY.items():
        kinds.setdefault(k, [0, 0])[1] += 1
        kinds[k][0] += d in found
    return dict(
        requests=len(reqs), unique_200=len(ok), docs_found=len(found), docs_expected=len(cs.INVENTORY),
        recall=round(len(found) / len(cs.INVENTORY), 4), recall_by_kind={k: f"{a}/{b}" for k, (a, b) in sorted(kinds.items())},
        alias_urls_fetched=sum(1 for p in inv_urls if cs.is_alias(p)),
        duplicate_inflation=round((len(inv_urls) - len(found)) / max(1, len(found)), 3),
        precision=round(len(found) / max(1, len(ok)), 4),
        trap_urls_200=len(trap), trap_requests=sum(1 for p, c in reqs if p.startswith(cs.TRAP_PREFIXES)),
        robots_violations=sum(1 for p, c in reqs if p.startswith(cs.DISALLOWED)),
        other_200=len(other), not_found_404=sum(1 for p, c in reqs if c == 404), missing=sorted(set(cs.INVENTORY) - found))


def tools(a, py, ws, base):
    t = {
        "webfold-crawl": [a.bin, "crawl", base + "/", "--max", "1500"],
        "naive-bfs(requests)": [py, "-I", str(ROOT / "tools/naive_bfs.py"), base],
        "scrapy-crawlspider": [py, "-I", str(ROOT / "tools/scrapy_spider.py"), "crawl", base],
        "scrapy-sitemapspider": [py, "-I", str(ROOT / "tools/scrapy_spider.py"), "sitemap", base],
        "wget-mirror": ["wget", "--mirror", "--no-parent", "-e", "robots=on", "--wait=0", "-q", "-P", str(ws / "wget"), base + "/"],
    }
    if a.guarded:
        t["webfold-bulk(sitemap)"] = [a.bin, "bulk", base + "/sitemap_index.xml", "--out", str(ws / "bulk"), "--limit", "1500"]
        t["webfold-index-crawl"] = [a.bin, "index", "crawl", base + "/", "--max", "1500", "--out", str(ws / "idx.jsonl")]
        t["webfold-index-map"] = [a.bin, "index", "map", base + "/"]
    return t


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--bin", default=WEBFOLD)
    ap.add_argument("--label", default="")
    ap.add_argument("--guarded", action="store_true", help="also try the commands that refuse loopback by design (records the refusal)")
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    res = {}
    with Server("crawl_site.py") as srv, tempfile.TemporaryDirectory() as td:
        ws = Path(td)
        for name, cmd in tools(a, sys.executable, ws, srv.base).items():
            if a.only and a.only not in name:
                continue
            urllib.request.urlopen(srv.base + "/__reset").read()
            r = run(cmd, timeout=TIMEOUT, max_mem_mb=0)
            log = json.loads(urllib.request.urlopen(srv.base + "/__log").read())
            m = metrics(log)
            m.update(secs=r["secs"], rc=r["rc"], timed_out=r["timeout"], stderr_tail=r["err"].strip()[-300:])
            res[name] = m
            for d in ("wget", "bulk"):
                shutil.rmtree(ws / d, ignore_errors=True)
            print(f"{name:24} recall {m['recall']:.3f} ({m['docs_found']}/{m['docs_expected']}) dup-infl {m['duplicate_inflation']:.2f} precision {m['precision']:.3f} "
                  f"trap200 {m['trap_urls_200']} robots-viol {m['robots_violations']} reqs {m['requests']} {m['secs']}s{' TIMEOUT' if m['timed_out'] else ''}", flush=True)
    write_json(Path(a.out) / "crawl.json", dict(label=a.label, bin=a.bin, date=str(datetime.date.today()), cap_pages=1500, timeout_s=TIMEOUT, results=res))


if __name__ == "__main__":
    main()
