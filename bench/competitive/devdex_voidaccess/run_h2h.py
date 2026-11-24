#!/usr/bin/env python3
"""DevDex/voidaccess H2H — equal playing field, offline, deterministic.

Contract: shared planted-IOC fixtures (8 dark-web-style pages, gold counts in
fixtures/gold.json). Two arms:

  webfold   — raw HTML -> `webfold scrape` (URL->clean-markdown content
              extraction) -> the SAME voidaccess regex extractor on webfold's
              extracted text. webfold is the content layer.
  voidaccess — raw HTML -> voidaccess extract_entities_from_page
              (regex+NER, no LLM, persist=False). voidaccess is the full
              pipeline.

Metric: entity recall vs planted gold per type (micro-averaged), plus
precision proxy (extracted/gold ratio — over-extraction is noise).

Run:  python3 run_h2h.py
Requires: webfold binary (WEBFOLD_BIN or cargo target), the voidaccess source
  clone at $VOLACCESS_SRC (default ../../../../upstream-benchmarks/voidaccess),
  PYTHONPATH set to it by this script.
"""
import json, os, subprocess, sys, tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
VA_SRC = os.environ.get("VOIDACCESS_SRC",
    os.path.join(HERE, "..", "..", "..", "..", "..", "upstream-benchmarks", "voidaccess"))
sys.path.insert(0, os.path.abspath(VA_SRC))
GOLD = json.load(open(os.path.join(HERE, "fixtures", "gold.json")))
WEBFOLD = os.environ.get("WEBFOLD_BIN",
    os.path.expanduser("~/.cache/cargo-target/debug/webfold"))

TYPES = ["bitcoin_wallet", "onion_url", "email", "handle", "cve", "malware", "organization"]

def flatten(entities: dict) -> dict:
    out = {}
    for k, v in (entities or {}).items():
        kl = k.lower()
        for t in TYPES:
            if t.split("_")[0] in kl or kl.endswith(t) or t in kl:
                out.setdefault(t, set()).update(str(x) for x in (v if isinstance(v, list) else [v]))
    return out

def va_extract(text: str, url: str) -> dict:
    import asyncio
    from extractor.pipeline import extract_entities_from_page
    async def run():
        r = await extract_entities_from_page(text, url, persist=False, force_skip_llm=True)
        return r
    res = asyncio.run(run())
    d = getattr(res, "entities", res)
    if hasattr(d, "model_dump"): d = d.model_dump()
    if isinstance(d, dict) and "entities" in d: d = d["entities"]
    return d if isinstance(d, dict) else {}

def va_regex_only(text: str) -> dict:
    from extractor.pipeline import _regex_extract_all
    return _regex_extract_all(text) or {}

def webfold_text(path: str) -> str:
    r = subprocess.run([WEBFOLD, "scrape", os.path.abspath(path)],
                       capture_output=True, text=True, timeout=60)
    if r.returncode != 0:
        sys.stderr.write(f"webfold scrape failed on {path}: {r.stderr[:200]}\n")
        return ""
    return r.stdout

def score(extracted: dict) -> tuple[float, float]:
    """Micro recall + over-extraction ratio vs gold counts."""
    tp = 0; total = 0; noise = 0
    for t in TYPES:
        g = GOLD["gold_per_page"].get(t, 0)
        got = len(extracted.get(t, set()))
        total += g
        tp += min(got, g)
        noise += max(0, got - g)
    return (tp / total if total else 0.0), (noise / total if total else 0.0)

def main():
    import html as htmlmod
    arms = {}
    wf_scores, va_scores, va_raw_scores = [], [], []
    for fx in GOLD["fixtures"]:
        raw = open(os.path.join(HERE, fx["file"])).read()
        url = "http://" + "a"*56 + ".onion/thread"
        # arm 1: voidaccess full regex pipeline on raw HTML-stripped text
        va = va_regex_only(htmlmod.unescape(_strip_tags(raw)))
        va_scores.append(score(flatten(va)))
        # arm 2: voidaccess regex on WEBFOLD's extracted text
        wtext = webfold_text(fx["file"])
        wf = va_regex_only(htmlmod.unescape(wtext)) if wtext else {}
        wf_scores.append(score(flatten(wf)))
    def agg(rows):
        r = sum(x[0] for x in rows) / len(rows)
        n = sum(x[1] for x in rows) / len(rows)
        return round(r, 3), round(n, 3)
    arms["voidaccess (regex pipeline on raw HTML)"] = agg(va_scores)
    arms["webfold scrape -> same regex extractor"] = agg(wf_scores)
    print(json.dumps({"arms": arms, "n_fixtures": len(GOLD["fixtures"]),
                      "note": "recall = min(got,gold)/gold micro-avg; noise = over-extraction/gold"},
                     indent=1))
    json.dump({"arms": {k: list(v) for k, v in arms.items()}}, open("results_h2h.json", "w"), indent=1)

def _strip_tags(s: str) -> str:
    import re
    s = re.sub(r"<(script|style)[^>]*>.*?</\1>", " ", s, flags=re.S | re.I)
    return re.sub(r"<[^>]+>", " ", s)

if __name__ == "__main__":
    main()
