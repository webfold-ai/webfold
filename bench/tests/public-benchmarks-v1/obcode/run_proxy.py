"""OB-Code page-reading proxy runner (PROTOCOL.md). One command: sh run.sh  ->  python -I run_proxy.py --out results/<date>"""
import argparse
import hashlib
import json
import os
import statistics as st
import subprocess
import sys
import tempfile
import time
from importlib import metadata
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import fetch_pages  # noqa: E402
import needles as N  # noqa: E402

CAP = 16000  # coding_search.search.DEFAULT_MAX_FETCH_CHARS, checked at runtime below
WEBFOLD_BIN = os.environ.get("WEBFOLD_BIN", "webfold")
TOKENIZER = "o200k_base"


def tok_counter():
    import tiktoken
    enc = tiktoken.get_encoding(TOKENIZER)
    return lambda s: len(enc.encode(s, disallowed_special=())) if s else 0


def decode(raw):
    from trafilatura.utils import decode_file
    return decode_file(raw)


def ex_webfold(html, url):
    with tempfile.NamedTemporaryFile("w", suffix=".html", delete=False, encoding="utf-8", dir=HERE / "data") as f:
        f.write(html)
        p = f.name
    try:
        out = subprocess.run([WEBFOLD_BIN, "scrape", p, url, "--json"], capture_output=True, timeout=90, text=True, errors="replace")
        if out.returncode != 0:
            raise RuntimeError(f"exit {out.returncode}: {out.stderr[:160]}")
        return json.loads(out.stdout).get("markdown", "")
    finally:
        os.unlink(p)


def ex_webfold_live(url):
    out = subprocess.run([WEBFOLD_BIN, "scrape", url, "--json"], capture_output=True, timeout=90, text=True, errors="replace")
    if out.returncode != 0:
        raise RuntimeError(f"exit {out.returncode}: {out.stderr[:160]}")
    return json.loads(out.stdout).get("markdown", "")


def ex_webfold_live_render(url):
    out = subprocess.run([WEBFOLD_BIN, "scrape", url, "--render", "--json"], capture_output=True, timeout=120, text=True, errors="replace")
    if out.returncode != 0:
        raise RuntimeError(f"exit {out.returncode}: {out.stderr[:160]}")
    return json.loads(out.stdout).get("markdown", "")


def ex_trafilatura(html, url):
    import trafilatura
    return trafilatura.extract(html, url=url, output_format="markdown", include_links=True, include_tables=True, favor_recall=True) or ""


def ex_readability(html, url):
    import html2text
    from readability import Document
    h = html2text.HTML2Text(); h.ignore_images = True; h.body_width = 0
    return h.handle(Document(html).summary())


def ex_html2text(html, url):
    import html2text
    h = html2text.HTML2Text(); h.ignore_images = True; h.body_width = 0
    return h.handle(html)


EXTRACTORS = {"raw_html": lambda h, u: h, "webfold": ex_webfold, "trafilatura": ex_trafilatura, "readability": ex_readability, "html2text": ex_html2text}


def present(text, needles):
    return [n for n in needles if n in text]  # exact, case-sensitive substring: the judge's needle_was_retrieved rule


def run_one(fn, *a):
    t0 = time.time()
    try:
        out = fn(*a)
        return {"text": out or "", "error": None if out else "empty", "ms": round((time.time() - t0) * 1000, 1)}
    except Exception as e:  # noqa: BLE001
        return {"text": "", "error": f"{type(e).__name__}: {e}"[:200], "ms": round((time.time() - t0) * 1000, 1)}


def med(xs):
    return round(st.median(xs), 1) if xs else None


def mean(xs):
    return round(sum(xs) / len(xs), 4) if xs else None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("--refetch", action="store_true")
    ap.add_argument("--no-live", action="store_true")
    a = ap.parse_args()
    out = Path(a.out); out.mkdir(parents=True, exist_ok=True)
    (HERE / "data").mkdir(exist_ok=True)
    count = tok_counter()
    from coding_search import search as runner_search
    assert runner_search.DEFAULT_MAX_FETCH_CHARS == CAP, "runner cap changed: update protocol"
    rows = N.load_rows()
    derived, common = N.derive(rows)
    validation = N.validate(rows, derived)
    pages = []  # (idx, task_id, url)
    for r in rows:
        for u in derived[r["task_id"]]["source_urls"]:
            pages.append((len(pages), r["task_id"], u))
    pdir = HERE / "data" / "pages"
    manifest = out / "pages.json"
    if a.refetch or not (pdir.exists() and manifest.exists()):
        recs = fetch_pages.run([(i, u) for i, _, u in pages], pdir, manifest)
    else:
        recs = json.loads(manifest.read_text())
    recmap = {r["idx"]: r for r in recs}

    live = {}
    live_r = {}
    if not a.no_live:
        for i, _, u in pages:
            if recmap[i]["status"] == "robots_disallow":
                continue
            fetch_pages.polite_wait(u.split("/")[2])
            live[i] = run_one(ex_webfold_live, u)
            fetch_pages.polite_wait(u.split("/")[2])
            live_r[i] = run_one(ex_webfold_live_render, u)

    per_page = []
    texts_by_ex = {e: {} for e in list(EXTRACTORS) + ["webfold_live", "webfold_live_render"]}
    for i, tid, u in pages:
        rec = recmap[i]
        d = derived[tid]
        row = {"idx": i, "task_id": tid, "vendor": d["vendor"], "url": u, "fetch": {k: rec.get(k) for k in ("status", "http", "final_url", "bytes", "sha256", "fetched_at")},
               "primary": d["primary"], "candidates": d["candidates"], "scored": bool(d["primary"]), "ex": {}}
        if rec["status"] == "ok":
            html = decode((pdir / f"{i}.html").read_bytes())
            for en, fn in EXTRACTORS.items():
                r = run_one(fn, html, u)
                texts_by_ex[en][i] = r["text"]
                row["ex"][en] = {"error": r["error"], "ms": r["ms"], "chars": len(r["text"])}
        for en, dd in (("webfold_live", live), ("webfold_live_render", live_r)):
            if i in dd:
                texts_by_ex[en][i] = dd[i]["text"]
                row["ex"][en] = {"error": dd[i]["error"], "ms": dd[i]["ms"], "chars": len(dd[i]["text"])}
        for en, info in row["ex"].items():
            t = texts_by_ex[en].get(i, "")
            capped = t[:CAP]
            for setname, needles in (("primary", d["primary"]), ("candidates", d["candidates"])):
                if needles:
                    hf, hc = present(t, needles), present(capped, needles)
                    info[setname] = {"n": len(needles), "found_full": len(hf), "found_cap": len(hc), "missing_cap": [n for n in needles if n not in hc],
                                     "all_full": len(hf) == len(needles), "all_cap": len(hc) == len(needles)}
            info.update(tokens_full=count(t), tokens_cap=count(capped), est_tokens_cap=len(capped) // 4, est_tokens_full=len(t) // 4)
        raw = texts_by_ex["raw_html"].get(i)
        row["ceiling_primary"] = bool(d["primary"]) and raw is not None and all(n in raw for n in d["primary"])
        per_page.append(row)

    # false-positive control: other tickets' primary needle sets against each page's output
    fp = {}
    for en, texts in texts_by_ex.items():
        trials = hits = 0
        for i, t in texts.items():
            for tid2, d2 in derived.items():
                if tid2 == pages[i][1] or not d2["primary"]:
                    continue
                trials += 1
                hits += all(n in t for n in d2["primary"])
        fp[en] = {"trials": trials, "all_present": hits, "rate": round(hits / trials, 4) if trials else None}

    summary = {}
    for en in list(EXTRACTORS) + ["webfold_live", "webfold_live_render"]:
        okrows = [r for r in per_page if en in r["ex"]]
        sc = [r for r in okrows if r["scored"]]
        ce = [r for r in sc if r["ceiling_primary"]]
        def agg(rs, key):
            return {"pages": len(rs), "all_full": sum(r["ex"][en]["primary"]["all_full"] for r in rs), "all_cap": sum(r["ex"][en]["primary"]["all_cap"] for r in rs),
                    "mean_recall_full": mean([r["ex"][en]["primary"]["found_full"] / r["ex"][en]["primary"]["n"] for r in rs]),
                    "mean_recall_cap": mean([r["ex"][en]["primary"]["found_cap"] / r["ex"][en]["primary"]["n"] for r in rs])}
        summary[en] = {
            "pages_total": len(per_page), "pages_with_output_attempt": len(okrows), "errors": sum(1 for r in okrows if r["ex"][en]["error"] and r["ex"][en]["error"] != "empty"),
            "empty": sum(1 for r in okrows if r["ex"][en]["error"] == "empty"),
            "scored_tickets_pages": agg(sc, "all"), "ceiling_pages": agg(ce, "ceiling"),
            "gap_pages": [r["idx"] for r in ce if not r["ex"][en]["primary"]["all_cap"]],
            "candidates_sensitivity_ceiling": {"pages": sum(1 for r in okrows if r["scored"] and r["ex"][en].get("candidates") and r["ceiling_primary"]),
                                               "all_cap": sum(1 for r in okrows if r["scored"] and r["ceiling_primary"] and r["ex"][en].get("candidates", {}).get("all_cap"))},
            "tokens_o200k_full_median": med([r["ex"][en]["tokens_full"] for r in okrows if not r["ex"][en]["error"]]),
            "tokens_o200k_cap_median": med([r["ex"][en]["tokens_cap"] for r in okrows if not r["ex"][en]["error"]]),
            "tokens_o200k_cap_mean": mean([r["ex"][en]["tokens_cap"] for r in okrows if not r["ex"][en]["error"]]),
            "est_chars4_cap_median": med([r["ex"][en]["est_tokens_cap"] for r in okrows if not r["ex"][en]["error"]]),
            "ms_median": med([r["ex"][en]["ms"] for r in okrows if not r["ex"][en]["error"]]),
            "false_positive_control": fp[en],
        }
    env = {"date_utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "python": sys.version.split()[0], "webfold_bin": WEBFOLD_BIN,
           "webfold_sha256": hashlib.sha256(Path(WEBFOLD_BIN).read_bytes()).hexdigest() if Path(WEBFOLD_BIN).exists() else None,
           "webfold_version": subprocess.run([WEBFOLD_BIN, "--version"], capture_output=True, text=True).stdout.strip(),
           "tokenizer": f"tiktoken {metadata.version('tiktoken')} {TOKENIZER}", "cap_chars": CAP,
           "versions": {p: metadata.version(p) for p in ("trafilatura", "readability-lxml", "html2text", "lxml")}}
    (out / "per_page.json").write_text(json.dumps(per_page, indent=1))
    (out / "summary.json").write_text(json.dumps({"env": env, "needles": {"dropped_common": common, "tickets": len(derived), "with_primary": sum(1 for d in derived.values() if d["primary"]),
                                                  "judge_validation": validation}, "fetch_status": {s: sum(1 for r in recs if r["status"] == s) for s in sorted({r["status"] for r in recs})},
                                                  "summary": summary}, indent=1))
    print(json.dumps({"fetch_status": {s: sum(1 for r in recs if r["status"] == s) for s in sorted({r["status"] for r in recs})}, "summary": {k: {kk: v[kk] for kk in ("ceiling_pages", "tokens_o200k_cap_median", "errors", "empty")} for k, v in summary.items()}}, indent=1))


if __name__ == "__main__":
    main()
