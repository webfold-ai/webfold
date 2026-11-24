"""Re-reads every cited page and checks each quoted figure's needle against the visible text (bench/scripts/styles removed).
Writes results/<date>/quote_verification.json (page sha256, fetch time, per-figure found/not found) and the Alexandria 53-row snapshot.
Figures that are not found are reported, not silently kept. Usage: python -I verify_quotes.py results/<date>"""
import hashlib, html, json, re, sys, time, urllib.request
from html.parser import HTMLParser
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent))
from registry_data import ENTRIES, PAGES

UA = "webfold-bench-eval/1.0 (research; no contact)"


class Vis(HTMLParser):
    def __init__(self):
        super().__init__(); self.skip = 0; self.out = []
    def handle_starttag(self, t, a):
        if t in ("script", "style", "noscript"): self.skip += 1
    def handle_endtag(self, t):
        if t in ("script", "style", "noscript") and self.skip: self.skip -= 1
        if t in ("tr", "p", "div", "li", "h1", "h2", "h3", "td", "th", "br"): self.out.append(" ")
    def handle_data(self, d):
        if not self.skip: self.out.append(d)


def visible(raw):
    v = Vis(); v.feed(raw)
    return re.sub(r"\s+", " ", html.unescape("".join(v.out)))


def main(outdir):
    out = Path(outdir); out.mkdir(parents=True, exist_ok=True)
    pages = {}
    for k, u in PAGES.items():
        try:
            body = urllib.request.urlopen(urllib.request.Request(u, headers={"User-Agent": UA}), timeout=40).read()
            pages[k] = {"url": u, "fetched_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "bytes": len(body), "sha256": hashlib.sha256(body).hexdigest(),
                        "text": visible(body.decode("utf-8", "replace"))}
        except Exception as e:  # noqa: BLE001
            pages[k] = {"url": u, "error": f"{type(e).__name__}: {e}"[:160], "text": ""}
        time.sleep(2)
    res = []
    for e in ENTRIES:
        for f in e["quoted"]:
            p = pages[f["page"]]
            res.append({"entry": e["id"], "claim": f["claim"], "value": f["value"], "url": f["url"], "needle": f["needle"], "page_sha256": p.get("sha256"),
                        "found": bool(p["text"]) and f["needle"] in p["text"], "page_error": p.get("error")})
    (out / "quote_verification.json").write_text(json.dumps({"pages": {k: {kk: vv for kk, vv in v.items() if kk != "text"} for k, v in pages.items()},
                                                             "figures": res, "found": sum(r["found"] for r in res), "total": len(res)}, indent=1))
    # Alexandria snapshot: use-case rows from the index page (rolling 24 h telemetry; changes between reads)
    raw = urllib.request.urlopen(urllib.request.Request(PAGES["alex"], headers={"User-Agent": UA}), timeout=40).read().decode("utf-8", "replace")
    rows = re.findall(r'href="(https://alexandria\.firecrawl\.dev/benchmarks/[a-z0-9-]+)"', raw)
    uniq = sorted(set(rows))
    m = re.search(r"(\d+) use cases[^<]{0,20}?([\d.]+[KM]?) calls", visible(raw))
    (out / "alexandria_snapshot.json").write_text(json.dumps({"fetched_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "url": PAGES["alex"],
                                                              "header": m.group(0) if m else None, "use_case_links": uniq, "n_use_case_links": len(uniq)}, indent=1))
    bad = [r for r in res if not r["found"]]
    print(f"figures found {len(res)-len(bad)}/{len(res)}; alexandria use-case links {len(uniq)}")
    for r in bad: print("NOT FOUND:", r["entry"], r["claim"], r["needle"], r["url"], r["page_error"] or "")


if __name__ == "__main__":
    main(sys.argv[1])
