#!/usr/bin/env python3
"""Score run.py outputs against firecrawl/scrape-content-dataset-v1.

    python3 score.py --results-dir RESULTS --out-dir OUT [--tools curl,playwright,webfold,...]
                     [--ref-tool playwright] [--tokenizer cl100k_base]

Reads RESULTS/<tool>.jsonl (+ RESULTS/raw/<id>.html.gz from the curl run for the
token-efficiency reference). Writes OUT/summary.json, OUT/summary.md,
OUT/per_url_<tool>.jsonl (metrics only, NO page text) and OUT/gaps_<tool>.csv.

THE SCORER IS A REIMPLEMENTATION (see METHOD.md). Definitions:
  coverage   : recall >= 0.10 where recall = fraction of DISTINCT truth_text token
               bigrams (normalised tokens) present among the tool output's bigrams
               (PRIMARY). Unigram bag-of-tokens and 5-gram variants are reported too.
  recall     : mean of the bigram recall
  precision  : two variants, always both reported
               - literal   : overlap / #output tokens (measures output length; NOT comparable to Firecrawl)
               - lie-based : 1 - fraction of lie_text lines found verbatim in the output ("noise exclusion")
  F1         : harmonic mean of recall and lie-based precision (0 when recall is 0)
Denominators (stated beside every number):
  truth  : rows with non-empty truth_text (PRIMARY)
  clean  : truth AND lie both non-empty AND no `error` annotation
  all    : all 1000 rows (rows without truth_text count as covered iff the tool returned non-empty text)
"""
from __future__ import annotations

import argparse
import csv
import gzip
import json
import statistics
import sys
from collections import Counter, defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import DEFAULT_DATASET, load_dataset, looks_blocked, percentile, read_jsonl, score_row  # noqa: E402

TOOL_ORDER = ["curl", "playwright", "trafilatura", "readability", "webfold-md", "webfold", "webfold-native", "webfold-bulk", "webfold-headless", "webfold-engine", "webfold-render"]


def mean(xs):
    xs = [x for x in xs if x is not None]
    return sum(xs) / len(xs) if xs else None


def lat_stats(vals):
    v = sorted(x for x in vals if x is not None)
    if not v:
        return {"n": 0}
    return {"n": len(v), "mean": sum(v) / len(v), "p50": percentile(v, 50), "p90": percentile(v, 90),
            "p95": percentile(v, 95), "p99": percentile(v, 99), "max": v[-1]}


def get_encoder(name):
    import tiktoken

    return tiktoken.get_encoding(name)


def egress_ids(curl_recs: dict, raw_dir: Path) -> dict:
    """URLs the SANDBOX EGRESS PROXY (not the site) refused: curl saw 'CONNECT tunnel failed, response 502',
    or the HTTP body is the proxy's own message ('blocked by egress policy', 'GitHub access to this
    repository is not enabled for this session'). Shared evidence: applied to every tool's result for the URL."""
    import re
    out = {}
    for i, r in curl_recs.items():
        e = r.get("error") or ""
        if re.search(r"CONNECT tunnel failed, response 502", e):
            out[i] = "CONNECT 502"
            continue
        p = raw_dir / f"{i}.html.gz"
        if r.get("status") and r["status"] >= 400 and p.exists():
            body = gzip.open(p, "rb").read(400).decode("utf-8", "replace")
            if re.search(r"blocked by egress policy|github access to this repository is not enabled", body, re.I):
                out[i] = "egress policy body"
    return out


def raw_tokens(enc, raw_dir: Path, ids, cache_path: Path):
    cache = {}
    if cache_path.exists():
        cache = {int(k): v for k, v in json.loads(cache_path.read_text()).items()}
    for i in ids:
        if i in cache:
            continue
        p = raw_dir / f"{i}.html.gz"
        if not p.exists():
            continue
        txt = gzip.open(p, "rb").read().decode("utf-8", "replace")
        cache[i] = len(enc.encode(txt, disallowed_special=()))
    cache_path.write_text(json.dumps(cache))
    return cache


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--results-dir", required=True)
    ap.add_argument("--out-dir", required=True)
    ap.add_argument("--dataset", default=str(DEFAULT_DATASET))
    ap.add_argument("--tools", default=",".join(TOOL_ORDER))
    ap.add_argument("--ref-tool", default="playwright", help="rendered-page reference for the gap analysis")
    ap.add_argument("--tokenizer", default="cl100k_base")
    ap.add_argument("--no-tokens", action="store_true")
    a = ap.parse_args()

    rd, od = Path(a.results_dir), Path(a.out_dir)
    od.mkdir(parents=True, exist_ok=True)
    rows = {r["id"]: r for r in load_dataset(a.dataset)}
    enc = None if a.no_tokens else get_encoder(a.tokenizer)

    tools = [t for t in a.tools.split(",") if (rd / f"{t}.jsonl").exists()]
    recs = {t: {r["id"]: r for r in read_jsonl(rd / f"{t}.jsonl")} for t in tools}
    # ids present in every selected run define the subset (validation subset vs full run)
    ids = sorted(set.intersection(*(set(v) for v in recs.values())))
    sub = {i: rows[i] for i in ids}

    rtok = {}
    if enc and (rd / "raw").exists():
        rtok = raw_tokens(enc, rd / "raw", ids, rd / "raw_tokens.json")

    curl = recs.get("curl", {})
    egress = egress_ids(curl, rd / "raw") if curl else {}
    summary = {"tokenizer": a.tokenizer if enc else None, "n_urls": len(ids), "tools": {}, "scorer": "REIMPLEMENTATION (see METHOD.md)"}
    per_tool_rows = {}

    for t in tools:
        R = recs[t]
        per = []
        cause = Counter()
        for i in ids:
            r, d = R[i], sub[i]
            text = r["text"] if r["outcome"] in ("ok",) else ""
            sc = score_row(d, text)
            # failure cause (one per URL); low_coverage = fetched fine but missed the core text
            c = r["outcome"]
            if i in egress and c in ("network_error", "http_error", "blocked", "timeout", "crash", "empty"):
                c = "sandbox_egress"
            elif c == "ok" and looks_blocked(text):
                c = "blocked"
            elif c == "ok" and sc["covered"] is False:
                c = "low_coverage"
            elif c == "ok":
                c = "success"
            cause[c] += 1
            row = {
                "id": i, "url": d["url"], "tld_group": d["tld_group"], "dataset_error": bool(d["error"]),
                "outcome": r["outcome"], "cause": c, "status": r["status"], "attempts": r.get("attempts", 1), "latency_ms": r["latency_ms"],
                "bytes_in": r["bytes_in"], "text_chars": r["text_chars"], **{k: v for k, v in sc.items() if k != "id"},
            }
            if enc and r["outcome"] == "ok" and r["text"]:
                row["out_tokens"] = len(enc.encode(r["text"], disallowed_special=()))
                row["raw_tokens"] = rtok.get(i)
            per.append(row)
        per_tool_rows[t] = per

        def block(sel):
            sel = list(sel)
            truth = [x for x in sel if x["has_truth"]]
            both = [x for x in truth if x["has_lie"]]
            cov_truth = [x["covered"] for x in truth]
            all_cov = [(x["covered"] if x["has_truth"] else x["outcome"] == "ok") for x in sel]
            clean = [x for x in both if not x["dataset_error"]]
            fetched = [x for x in truth if x["cause"] in ("success", "low_coverage")]
            blocked_t = [x for x in truth if x["cause"] in ("blocked", "sandbox_egress")]
            unfetched_t = [x for x in truth if x["cause"] not in ("success", "low_coverage")]
            nt = len(truth) or 1
            return {
                "n_fetched_truth": len(fetched), "n_blocked_or_egress_truth": len(blocked_t), "n_unfetched_truth": len(unfetched_t),
                "coverage_given_fetched": mean([1.0 if x["covered"] else 0.0 for x in fetched]),
                "coverage_bound_blocked_as_covered": (sum(1 for x in truth if x["covered"]) + len(blocked_t)) / nt,
                "coverage_bound_unfetched_as_covered": (sum(1 for x in truth if x["covered"]) + len(unfetched_t)) / nt,
                "retried_ok": sum(1 for x in sel if x.get("attempts", 1) > 1 and x["outcome"] == "ok"),
                "retried_total": sum(1 for x in sel if x.get("attempts", 1) > 1),
                "n_rows": len(sel), "n_truth": len(truth), "n_truth_and_lie": len(both),
                "coverage_truth": mean([1.0 if c else 0.0 for c in cov_truth]),
                "coverage_truth_unigram_loose": mean([1.0 if x["covered_uni"] else 0.0 for x in truth]),
                "recall_unigram_mean_truth": mean([x["recall_uni"] for x in truth]),
                "coverage_truth_5gram": mean([1.0 if x["covered_5gram"] else 0.0 for x in truth]),
                "recall_5gram_mean_truth": mean([x["recall_5gram"] for x in truth]),
                "coverage_clean": mean([1.0 if x["covered"] else 0.0 for x in clean]), "n_clean": len(clean),
                "coverage_all": mean([1.0 if c else 0.0 for c in all_cov]),
                # variants of the all-rows denominator: rows WITHOUT truth_text counted as covered unconditionally
                # (one reading of a "covered = >=10% of expected content" rule when expected content is empty)
                "coverage_all_free_empty_bigram": (sum(1 for x in truth if x["covered"]) + (len(sel) - len(truth))) / (len(sel) or 1),
                "coverage_all_free_empty_unigram": (sum(1 for x in truth if x["covered_uni"]) + (len(sel) - len(truth))) / (len(sel) or 1),
                "recall_mean_truth": mean([x["recall"] for x in truth]),
                "precision_lie_mean": mean([x["precision_lie"] for x in both]),
                # lie_text leakage (dataset card: a good scrape contains truth_text AND NOT lie_text), over rows with both snippets:
                # mean fraction of lie lines found in the output; share of rows with any leaked lie line; "strict pass" =
                # covered (>=10% truth) and no lie line leaked. Failed fetches have empty output, so they never leak (and never pass).
                "lie_leak_fraction_mean": mean([1 - x["precision_lie"] for x in both]),
                "lie_leak_rows_share": mean([1.0 if x["lie_leaked"] else 0.0 for x in both]),
                "lie_leak_rows_share_among_covered": mean([1.0 if x["lie_leaked"] else 0.0 for x in both if x["covered"]]),
                "strict_pass_share": mean([1.0 if (x["covered"] and not x["lie_leaked"]) else 0.0 for x in both]),
                "f1_lie_mean": mean([x["f1_lie"] for x in both]),
                "precision_literal_mean_nonempty": mean([x["precision_literal"] for x in truth]),
                "recall_mean_clean": mean([x["recall"] for x in clean]),
                "f1_lie_mean_clean": mean([x["f1_lie"] for x in clean]),
            }

        overall = block(per)
        by_tld = defaultdict(list)
        for x in per:
            by_tld[x["tld_group"]].append(x)
        by_flag = {"dataset_error=False": [x for x in per if not x["dataset_error"]],
                   "dataset_error=True": [x for x in per if x["dataset_error"]]}

        # latency
        lat_all = [x["latency_ms"] for x in per]
        lat_ok = [x["latency_ms"] for x in per if x["outcome"] == "ok"]
        lat = {"all_attempts_with_latency": lat_stats(lat_all), "ok_only": lat_stats(lat_ok),
               "by_tld_group_ok_only": {g: lat_stats([x["latency_ms"] for x in xs if x["outcome"] == "ok"]) for g, xs in by_tld.items()}}

        # token efficiency: input = tokens of the curl baseline's raw HTML for the same URL; output = tool text tokens
        tok = None
        if enc:
            def tok_block(sel):
                pairs = [(x["raw_tokens"], x["out_tokens"]) for x in sel
                         if x.get("raw_tokens") and x.get("out_tokens") is not None and x["outcome"] == "ok"]
                if not pairs:
                    return {"n": 0}
                tin, tout = sum(p[0] for p in pairs), sum(p[1] for p in pairs)
                per_url = sorted(1 - o / i for i, o in pairs)
                return {"n": len(pairs), "raw_html_tokens": tin, "output_tokens": tout,
                        "saved_pct_aggregate": 100 * (1 - tout / tin),
                        "saved_pct_mean_per_url": 100 * statistics.mean(per_url),
                        "saved_pct_median_per_url": 100 * statistics.median(per_url)}
            tok = {"overall": tok_block(per), "by_tld_group": {g: tok_block(xs) for g, xs in by_tld.items()}}

        # raw-bytes (tool's own bytes_in vs output chars), tokenizer-free sanity
        summary["tools"][t] = {
            "tool_version": next(iter(R.values()))["tool_version"],
            "overall": overall, "by_tld_group": {g: block(xs) for g, xs in by_tld.items()},
            "by_dataset_error_flag": {g: block(xs) for g, xs in by_flag.items()},
            "latency_ms": lat, "failure_causes": dict(cause), "token_efficiency": tok,
        }
        side = rd / f"{t}.run.json"
        if side.exists():
            summary["tools"][t]["run_sidecar"] = json.loads(side.read_text())

        with open(od / f"per_url_{t}.jsonl", "w", encoding="utf-8") as f:
            for x in per:
                f.write(json.dumps(x, ensure_ascii=False) + "\n")

    # curl-reference relabel: bulk/native 'robots' that curl could not even resolve/connect to
    if "webfold-bulk" in per_tool_rows and curl:
        n_rob = n_unreach = 0
        for x in per_tool_rows["webfold-bulk"]:
            if x["outcome"] == "robots":
                n_rob += 1
                if curl[x["id"]]["outcome"] in ("network_error", "timeout"):
                    n_unreach += 1
        summary["tools"]["webfold-bulk"]["robots_labelled_total"] = n_rob
        summary["tools"]["webfold-bulk"]["robots_labelled_but_curl_network_error"] = n_unreach

    # gap analysis: URLs with truth where tool does not cover, against the rendered reference + curl
    ref = per_tool_rows.get(a.ref_tool)
    refmap = {x["id"]: x for x in ref} if ref else {}
    cmap = {x["id"]: x for x in per_tool_rows.get("curl", [])}
    for t, per in per_tool_rows.items():
        gaps = []
        for x in per:
            if not x["has_truth"] or x["covered"]:
                continue
            rr = refmap.get(x["id"])
            if x["cause"] in ("timeout", "network_error", "robots", "http_error", "crash", "sandbox_egress") and t != a.ref_tool:
                klass = "transport_" + x["cause"]
            elif x["cause"] == "blocked":
                klass = "bot_blocked"
            elif x["cause"] == "empty":
                klass = "empty_output"
            else:
                klass = "low_coverage"
            if rr is not None and t != a.ref_tool:
                if rr["covered"]:
                    klass += "+rendered_ref_covers(JS/engine gap)"
                else:
                    klass += "+rendered_ref_also_misses"
            gaps.append({"id": x["id"], "url": x["url"], "class": klass, "cause": x["cause"], "status": x["status"],
                         "recall": x["recall"], "dataset_error": x["dataset_error"],
                         "curl_covers": (cmap[x["id"]]["covered"] if x["id"] in cmap else None)})
        with open(od / f"gaps_{t}.csv", "w", newline="", encoding="utf-8") as f:
            w = csv.DictWriter(f, fieldnames=["id", "url", "class", "cause", "status", "recall", "dataset_error", "curl_covers"])
            w.writeheader()
            w.writerows(gaps)
        summary["tools"][t]["gap_classes"] = dict(Counter(g["class"] for g in gaps))

    (od / "summary.json").write_text(json.dumps(summary, indent=1, ensure_ascii=False))
    write_md(summary, od / "summary.md")
    print((od / "summary.md").read_text())


def pct(x, d=1):
    return "-" if x is None else f"{100 * x:.{d}f}%"


def f3(x):
    return "-" if x is None else f"{x:.3f}"


def ms(x):
    return "-" if x is None else f"{x:,.0f}"


def write_md(s, path: Path):
    L = [f"# Scores ({s['n_urls']} URLs; scorer = reimplementation; tokenizer = {s['tokenizer']})", ""]
    L += ["| tool | cov(truth) bigram=PRIMARY | cov unigram (loose) | cov 5-gram | cov(clean) bigram | cov(all 1000) | recall | F1 (lie) | P (lie) | P (literal) | p50 ms | p95 ms | tokens saved (agg / median) | n tok |",
          "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"]
    for t, v in s["tools"].items():
        o, la, tk = v["overall"], v["latency_ms"]["ok_only"], v["token_efficiency"] or {}
        to = tk.get("overall", {})
        L.append(f"| {t} | {pct(o['coverage_truth'])} (n={o['n_truth']}) | {pct(o['coverage_truth_unigram_loose'])} | {pct(o['coverage_truth_5gram'])} | {pct(o['coverage_clean'])} (n={o['n_clean']}) | {pct(o['coverage_all'])} | "
                 f"{f3(o['recall_mean_truth'])} | {f3(o['f1_lie_mean'])} | {f3(o['precision_lie_mean'])} | {f3(o['precision_literal_mean_nonempty'])} | "
                 f"{ms(la.get('p50'))} | {ms(la.get('p95'))} | "
                 f"{('%.1f%% / %.1f%%' % (to['saved_pct_aggregate'], to['saved_pct_median_per_url'])) if to.get('n') else '-'} | {to.get('n', '-')} |")
    L += ["", "## Failure causes (all rows; one cause per URL)", "", "| tool | " + " | ".join(
        ["success", "low_coverage", "timeout", "http_error", "blocked", "sandbox_egress", "empty", "network_error", "robots", "crash"]) + " |",
          "|---|" + "---|" * 10]
    for t, v in s["tools"].items():
        c = v["failure_causes"]
        L.append(f"| {t} | " + " | ".join(str(c.get(k, 0)) for k in
                                         ["success", "low_coverage", "timeout", "http_error", "blocked", "sandbox_egress", "empty", "network_error", "robots", "crash"]) + " |")
    L += ["", "## Coverage decomposition (truth rows): lower bound = failures count as misses; given-fetched = only rows whose page was fetched; bounds count blocked / all-unfetched rows as covered", "",
          "| tool | n truth | covered (lower bound) | fetched n | covered given fetched | upper bound: blocked+egress as covered | upper bound: all unfetched as covered | retried (ok after retry / retried) | all-1000 denominator, empty-truth rows free: bigram / unigram |", "|---|---|---|---|---|---|---|---|---|"]
    for t, v in s["tools"].items():
        o = v["overall"]
        L.append(f"| {t} | {o['n_truth']} | {pct(o['coverage_truth'])} | {o['n_fetched_truth']} | {pct(o['coverage_given_fetched'])} | {pct(o['coverage_bound_blocked_as_covered'])} | {pct(o['coverage_bound_unfetched_as_covered'])} | {o['retried_ok']}/{o['retried_total']} | {pct(o['coverage_all_free_empty_bigram'])} / {pct(o['coverage_all_free_empty_unigram'])} |")
    L += ["", "## lie_text leakage (rows with both snippets; dataset card: a good scrape contains truth_text and not lie_text)", "",
          "| tool | mean fraction of lie lines leaked | rows with any leak | rows with any leak, among covered | strict pass (covered and no leak) |", "|---|---|---|---|---|"]
    for t, v in s["tools"].items():
        o = v["overall"]
        L.append(f"| {t} | {pct(o['lie_leak_fraction_mean'])} | {pct(o['lie_leak_rows_share'])} | {pct(o['lie_leak_rows_share_among_covered'])} | {pct(o['strict_pass_share'])} |")
    L += ["", "## Latency (ms; ok-only | all attempts that recorded a latency)", "", "| tool | p50 | p90 | p95 | p99 | all p50 | all p95 |", "|---|---|---|---|---|---|---|"]
    for t, v in s["tools"].items():
        a, b = v["latency_ms"]["ok_only"], v["latency_ms"]["all_attempts_with_latency"]
        L.append(f"| {t} | {ms(a.get('p50'))} | {ms(a.get('p90'))} | {ms(a.get('p95'))} | {ms(a.get('p99'))} | {ms(b.get('p50'))} | {ms(b.get('p95'))} |")
    L += ["", "## Gap classes (URLs with truth_text that the tool did not cover)", ""]
    for t, v in s["tools"].items():
        L.append(f"- **{t}**: " + ", ".join(f"{k}: {n}" for k, n in sorted(v["gap_classes"].items(), key=lambda kv: -kv[1])))
    path.write_text("\n".join(L) + "\n")


if __name__ == "__main__":
    main()
