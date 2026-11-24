#!/usr/bin/env python3
"""Track 3: encoding and text repair. Starts fixtures/encoding_site.py, fetches every case with every tool,
scores EXACT intended strings (names, punctuation, section references). See METHOD.md section 3."""
import argparse, json, os, re, sys, tempfile, datetime
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "fixtures"))
from common import Server, run, norm, write_json, WEBFOLD, ROOT
import encoding_site

MOJI = re.compile(r"Ã[\u0080-¿‘-›€ŒœŠšŽžŸˆ˜]|â€|Â[§ -¿]|Å[ -¿‘-›€ŒœŠšŽžŸˆ˜™]")


def kind(t):
    if re.match(r"^s \d", t) or "§" in t:
        return "ref"
    if any(c in t for c in "“”„‘’–—…"):
        return "punct"
    return "name"


def html_text(markup):
    from bs4 import BeautifulSoup
    return BeautifulSoup(markup, "lxml").get_text(" ")


def is_html(case):
    return case["klass"] != "document"


# ---- tools. Each takes (case, url, body, ctype, ws) and returns text or None ---------------------------------------
def t_wf(sub):
    def f(case, url, body, ctype, ws):
        r = run([WEBFOLD, *sub, url] if sub[0] != "fetch" else [WEBFOLD, "fetch", url, "--dump", "text"], timeout=60)
        return r["out"].decode("utf8", "replace") if r["rc"] == 0 else None
    return f


def t_wf_workflow(case, url, body, ctype, ws):
    spec = ws / "wf.json"
    spec.write_text(json.dumps({"url": url, "steps": [{"action": "content"}]}))
    r = run([WEBFOLD, "workflow", str(spec)], timeout=60)
    if r["rc"] != 0:
        return None
    try:
        return json.loads(r["out"])["final"]["markdown"]
    except Exception:
        return None


def t_wf_convert(case, url, body, ctype, ws):
    if is_html(case):
        return None
    ext = ".rtf" if "rtf" in ctype else ".txt"
    p = ws / ("doc" + ext)
    p.write_bytes(body)
    r = run([WEBFOLD, "convert", str(p)], timeout=60)
    return r["out"].decode("utf8", "replace") if r["rc"] == 0 else None


def t_wf_scrape_file(case, url, body, ctype, ws):
    # headers are NOT available to a file: documents the meta-only / no-header behaviour of the offline path
    if not is_html(case):
        return None
    p = ws / "page.html"
    p.write_bytes(body)
    r = run([WEBFOLD, "scrape", str(p)], timeout=60)
    return r["out"].decode("utf8", "replace") if r["rc"] == 0 else None


def t_requests_bs4(case, url, body, ctype, ws):
    import requests
    r = requests.get(url, timeout=20)
    return html_text(r.text) if is_html(case) else r.text


def t_bs4_bytes(case, url, body, ctype, ws):
    return html_text(body) if is_html(case) else None


def t_charset_normalizer(case, url, body, ctype, ws):
    from charset_normalizer import from_bytes
    best = from_bytes(body).best()
    s = str(best) if best is not None else body.decode("utf8", "replace")
    return html_text(s) if is_html(case) else s


def t_chardet(case, url, body, ctype, ws):
    import chardet
    enc = chardet.detect(body)["encoding"] or "utf-8"
    s = body.decode(enc, "replace")
    return html_text(s) if is_html(case) else s


def t_trafilatura(case, url, body, ctype, ws):
    if not is_html(case):
        return None
    import trafilatura
    from trafilatura.settings import use_config
    cfg = use_config()
    cfg.set("DEFAULT", "MIN_EXTRACTED_SIZE", "0")
    cfg.set("DEFAULT", "MIN_OUTPUT_SIZE", "0")
    return trafilatura.extract(body, config=cfg, favor_recall=True, include_tables=True)


def t_inscriptis(case, url, body, ctype, ws):
    import requests
    from inscriptis import get_text
    r = requests.get(url, timeout=20)
    return get_text(r.text) if is_html(case) else None


def t_playwright(case, url, body, ctype, ws):
    return None  # filled in by batch below


TOOLS = {
    "webfold-fetch": t_wf(["fetch"]),
    "webfold-chunk": t_wf(["chunk"]),
    "webfold-workflow": t_wf_workflow,
    "webfold-convert-file": t_wf_convert,
    "webfold-scrape-file": t_wf_scrape_file,
    "requests+bs4(r.text)": t_requests_bs4,
    "bs4(bytes)": t_bs4_bytes,
    "charset-normalizer+bs4": t_charset_normalizer,
    "chardet+bs4": t_chardet,
    "trafilatura(bytes)": t_trafilatura,
    "inscriptis(r.text)": t_inscriptis,
}


SCOPE = {"webfold-convert-file": "doc", "webfold-scrape-file": "html", "bs4(bytes)": "html", "trafilatura(bytes)": "html", "inscriptis(r.text)": "html"}


def applies(tool, case):
    sc = SCOPE.get(tool)
    return sc is None or (sc == "html") == is_html(case)


def playwright_batch(urls):
    js = ROOT / "harness" / "pw_text.js"
    r = run(["node", str(js), *urls], timeout=240, max_mem_mb=0)
    try:
        return json.loads(r["out"])
    except Exception:
        return {}


def score(case, text):
    t = norm(text or "")
    res = []
    for tr in case["truth"]:
        res.append(dict(token=tr, kind=kind(tr), ok=norm(tr) in t))
    return dict(tokens=res, fffd=("�" in t), moji=bool(MOJI.search(t)), empty=not t.strip(),
                full=all(x["ok"] for x in res) and "�" not in t and not MOJI.search(t))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--tools", default="all")
    ap.add_argument("--label", default="")
    a = ap.parse_args()
    out = Path(a.out)
    tools = TOOLS if a.tools == "all" else {k: v for k, v in TOOLS.items() if k in a.tools.split(",")}
    results = {}
    with Server("encoding_site.py") as srv, tempfile.TemporaryDirectory() as td:
        ws = Path(td)
        pw = playwright_batch([f"{srv.base}/{'case' if is_html(c) else 'doc'}/{c['id']}" for c in encoding_site.CASES
                               if c["id"] != "rtf-cp1250"]) if (a.tools == "all" or "playwright" in a.tools) else {}
        for c in encoding_site.CASES:
            url = f"{srv.base}/{'case' if is_html(c) else 'doc'}/{c['id']}"
            for name, fn in tools.items():
                if not applies(name, c):
                    continue
                try:
                    txt = fn(c, url, c["body"], c["ctype"], ws)
                except Exception as e:
                    txt = None
                results.setdefault(name, {})[c["id"]] = dict(score(c, txt), text=txt)
            if pw:
                results.setdefault("playwright-chromium", {})[c["id"]] = dict(score(c, pw.get(url)), text=pw.get(url))
    # outputs (small) and summary
    summ = {}
    for tool, per in results.items():
        agg = dict(cases_full=0, cases_scored=0, fffd_cases=0, moji_cases=0, empty_cases=0, tok={k: [0, 0] for k in ("name", "punct", "ref")}, by_klass={})
        for cid, r in per.items():
            c = encoding_site.BY_ID[cid]
            if r["empty"] and (r["text"] is None):
                agg["empty_cases"] += 1
            agg["cases_scored"] += 1
            agg["cases_full"] += r["full"]
            agg["fffd_cases"] += r["fffd"]
            agg["moji_cases"] += r["moji"]
            bk = agg["by_klass"].setdefault(c["klass"], [0, 0])
            bk[0] += r["full"]
            bk[1] += 1
            for tk in r["tokens"]:
                agg["tok"][tk["kind"]][1] += 1
                agg["tok"][tk["kind"]][0] += tk["ok"]
        summ[tool] = agg
    write_json(out / "summary.json", dict(label=a.label, webfold=WEBFOLD, date=str(datetime.date.today()), summary=summ,
                                          cases={c["id"]: dict(klass=c["klass"], desc=c["desc"], ctype=c["ctype"], truth=c["truth"]) for c in encoding_site.CASES}))
    slim = {t: {cid: {k: v for k, v in r.items() if k != "text"} for cid, r in per.items()} for t, per in results.items()}
    write_json(out / "per_case.json", slim)
    write_json(out / "outputs.json", {t: {cid: r["text"] for cid, r in per.items()} for t, per in results.items()})
    # console table
    print(f"{'tool':26} {'full':>7} {'names':>8} {'punct':>8} {'refs':>8} {'U+FFFD':>7} {'moji':>5}")
    for tool, g in summ.items():
        f = lambda k: f"{g['tok'][k][0]}/{g['tok'][k][1]}"
        print(f"{tool:26} {g['cases_full']:>3}/{g['cases_scored']:<3} {f('name'):>8} {f('punct'):>8} {f('ref'):>8} {g['fffd_cases']:>7} {g['moji_cases']:>5}")


if __name__ == "__main__":
    main()
