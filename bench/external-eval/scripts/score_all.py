#!/usr/bin/env python3
"""Official-metric scorers for the external evaluation (all benchmarks except ScrapingHub,
which has score_sh.py because its official evaluate.py is run unchanged).

Usage:
  python score_all.py --bench trafeval --tools webfold,trafilatura [--dir-tag ""]
  python score_all.py --bench wcxb_test | pl_news | pl_forums | wceb_cleaneval | ...

Reads data/out/<bench><-tag>/<tool>.json.gz (written by run_extract.py) and writes
results/<bench><-tag>.json with per-tool scores, bootstrap 95% CI on the page mean,
runtime and error counts.

Metric code reused from the upstream benchmarks where it is importable:
  wcxb_test : data/src/wcxb/evaluate.py (word_f1, snippet_check, load_ground_truth), unchanged.
  trafeval  : data/src/trafilatura/tests/eval_common.py (count_item, norm), unchanged.
  pl_*      : the PL repo's evaluate_result semantics (plain substring test, no normalisation),
              re-implemented here because that file imports the 2021 extractors.
  wceb_*    : ROUGE-LSum from rouge_score 0.1.2 (rouge_scorer._summary_level_lcs, unchanged)
              with the whitespace tokenizer and punkt sentences (data/nltk_data), see README.md.
"""
import argparse
import gzip
import importlib.util
import json
import random
import re
import statistics
import sys
from collections import defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
EXT = HERE.parent
sys.path.insert(0, str(HERE))
import datasets  # noqa: E402
import extractors  # noqa: E402

SRC = EXT / "data" / "src"
OUT = EXT / "data" / "out"
RES = EXT / "results"


def load_out(dirname, tool):
    with gzip.open(OUT / dirname / f"{tool}.json.gz", "rt", encoding="utf-8") as f:
        return json.load(f)


def boot_ci(vals, n=1000, seed=0):
    if not vals:
        return [None, None]
    rng = random.Random(seed)
    means = sorted(statistics.fmean(rng.choices(vals, k=len(vals))) for _ in range(n))
    return [round(means[int(0.025 * n)], 4), round(means[int(0.975 * n)], 4)]


def runtime(d):
    """Per-page times are the extractor call inside each worker; pages/s = pages / wall time of the
    whole tool run with `workers` processes (the worker count is read from the output file)."""
    ms = [v["ms"] for v in d["results"].values()]
    n, wall = len(ms), d["meta"]["wall_s"]
    return {"median_ms_per_page": round(statistics.median(ms), 2),
            "mean_ms_per_page": round(statistics.fmean(ms), 2),
            "workers": d["meta"]["workers"], "wall_s": wall,
            "process_model": d["meta"].get("process_model", f"{d['meta']['workers']} pool workers"),
            "pages_per_s": round(n / wall, 3) if wall else None,
            "errors": d["meta"]["errors"]}


def _load_module(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


# ---------- WCXB (official evaluate.py functions) ----------
def score_wcxb(dirname, tools, split="test"):
    mod = _load_module(SRC / "wcxb" / "evaluate.py", "wcxb_evaluate")
    gt = mod.load_ground_truth(split)
    out = {}
    for tool in tools:
        d = load_out(dirname, tool)
        res = d["results"]
        rows, types = [], defaultdict(list)
        for fid, g in sorted(gt.items()):
            text = res.get(fid, {}).get("text", "") or ""
            p, r, f = mod.word_f1(text, g["main_content"])
            row = {"p": p, "r": r, "f1": f, "with": mod.snippet_check(text, g["with"]),
                   "without": mod.snippet_check(text, g["without"])}
            rows.append(row)
            types[g["page_type"]].append(f)
        f1s = [r["f1"] for r in rows]
        out[tool] = {
            "n": len(rows),
            "precision": round(statistics.fmean(r["p"] for r in rows), 4),
            "recall": round(statistics.fmean(r["r"] for r in rows), 4),
            "f1": round(statistics.fmean(f1s), 4),
            "f1_ci95": boot_ci(f1s),
            "with_rate": round(statistics.fmean(r["with"] for r in rows), 4),
            "without_rate": round(statistics.fmean(r["without"] for r in rows), 4),
            "f1_by_type": {t: {"n": len(v), "f1": round(statistics.fmean(v), 4)} for t, v in sorted(types.items())},
            "runtime": runtime(d),
        }
    return out


# ---------- trafilatura eval (official eval_common functions) ----------
def _pooled(counts):
    tp, fp, fn, tn = counts
    p = tp / (tp + fp) if tp + fp else 0.0
    r = tp / (tp + fn) if tp + fn else 0.0
    acc = (tp + tn) / max(1, tp + tn + fp + fn)
    f = 2 * tp / (2 * tp + fp + fn) if (2 * tp + fp + fn) else 0.0
    return {"precision": round(p, 4), "recall": round(r, 4), "accuracy": round(acc, 4),
            "f1": round(f, 4), "tp": tp, "fp": fp, "fn": fn, "tn": tn}


def score_trafeval(dirname, tools):
    ec = _load_module(SRC / "trafilatura" / "tests" / "eval_common.py", "eval_common_official")
    items = datasets.BENCHES["trafeval"]()
    out = {}
    for tool in tools:
        d = load_out(dirname, tool)
        res = d["results"]
        tot = [0, 0, 0, 0]
        per_page = []
        for it in items:
            c = ec.count_item(it, res.get(it["id"], {}).get("text", ""))
            tot = [a + b for a, b in zip(tot, c)]
            per_page.append(c)
        pooled = _pooled(tot)
        out[tool] = dict(pooled, n_docs=len(items), runtime=runtime(d))
    return out


# ---------- PL repo (its evaluate_result semantics, pooled) ----------
def _pl_count(result, item):
    tp = fn = fp = tn = 0
    if result is not None and isinstance(result, str):
        for inc in item["with"]:
            if inc in result:
                tp += 1
            else:
                fn += 1
        for exc in item["without"]:
            if exc in result:
                fp += 1
            else:
                tn += 1
    else:
        fn += len(item["with"])
        tn += len(item["without"])
    return tp, fn, fp, tn


def score_pl(dirname, tools, bench):
    items = datasets.BENCHES[bench]()
    out = {}
    for tool in tools:
        d = load_out(dirname, tool)
        res = d["results"]
        tot = [0, 0, 0, 0]  # tp, fn, fp, tn
        for it in items:
            c = _pl_count(res.get(it["id"], {}).get("text", None), it)
            tot = [a + b for a, b in zip(tot, c)]
        tp, fn, fp, tn = tot
        out[tool] = {
            "precision": round(tp / (tp + fp), 4) if tp + fp else 0.0,
            "recall": round(tp / (tp + fn), 4) if tp + fn else 0.0,
            "accuracy": round((tp + tn) / (tp + tn + fp + fn), 4),
            "f1": round((2 * tp) / (2 * tp + fp + fn), 4) if (2 * tp + fp + fn) else 0.0,
            "tp": tp, "fn": fn, "fp": fp, "tn": tn, "n_pages": len(items), "runtime": runtime(d),
        }
    return out


# ---------- WCEB ROUGE-LSum (official rouge_eval configuration) ----------
import os as _os  # noqa: E402
_os.environ.setdefault("NLTK_DATA", str(EXT / "data" / "nltk_data"))  # punkt_tab for sent_tokenize
from rouge_score import rouge_scorer as _rs  # noqa: E402
from rouge_score import tokenizers as _tok  # noqa: E402

# Speed substitution: rouge_score's pure-Python LCS backtrack (lcs_ind) takes ~2 s per page.
# This replacement returns the reference indices of an LCS from rapidfuzz (C++). It can break
# ties differently; on 23 WCEB pages the per-page LSum F1 differed by at most 0.00056 (mean 0.00003).
from rapidfuzz.distance import LCSseq  # noqa: E402


def _fast_lcs_ind(ref, can):
    idx = set()
    for tag, i1, i2, _j1, _j2 in LCSseq.opcodes(ref, can):
        if tag == "equal":
            idx.update(range(i1, i2))
    return sorted(idx)


_rs.lcs_ind = _fast_lcs_ind


class _WSTokenizer(_tok.Tokenizer):
    """WCEB eval.py Tokenizer: utilities.util.tokenize_ws (strip, split on \\s+, case kept)."""

    def tokenize(self, text):
        text = (text or "").strip()
        return re.split(r"\s+", text, flags=re.UNICODE | re.MULTILINE) if text else []


_LSUM = _rs.RougeScorer(["rougeLsum"], use_stemmer=False, split_summaries=True, tokenizer=_WSTokenizer())


def lsum_page(ref_text, pred_text):
    """Per-page (P, R, F1), official RougeScorer(split_summaries=True) with punkt sentences.
    Empty handling as WCEB rouge_eval: both empty -> 1; empty target -> R=1; empty prediction -> 0."""
    ref_n = len(_WSTokenizer().tokenize(ref_text))
    pred_n = len(_WSTokenizer().tokenize(pred_text))
    if ref_n == 0 and pred_n == 0:
        return 1.0, 1.0, 1.0
    if pred_n == 0:
        return 0.0, 0.0, 0.0
    if ref_n == 0:
        return 0.0, 1.0, 0.0
    sc = _LSUM.score(ref_text, pred_text)["rougeLsum"]
    return float(sc.precision), float(sc.recall), float(sc.fmeasure)


def score_wceb(dirname, tools, bench):
    items = datasets.BENCHES[bench]()
    out = {}
    for tool in tools:
        d = load_out(dirname, tool)
        res = d["results"]
        rows = [lsum_page(it["plaintext"], res.get(it["id"], {}).get("text", "")) for it in items]
        f1 = [r[2] for r in rows]
        out[tool] = {
            "n": len(rows),
            "precision": round(statistics.fmean(r[0] for r in rows), 4),
            "recall": round(statistics.fmean(r[1] for r in rows), 4),
            "rougeLsum_f1": round(statistics.fmean(f1), 4),
            "rougeLsum_f1_ci95": boot_ci(f1),
            "rougeLsum_f1_median": round(statistics.median(f1), 4),
            "runtime": runtime(d),
        }
    return out


# ---------- DANIEL (waddle cleaneval_tool functions, unchanged; waddle output format) ----------
def daniel_doc(paras):
    """waddle test_all_tools.py writes each tool's output as '<p>' + '</p>\\n<p>'.join(paragraphs) + '</p>'."""
    return "<p>" + "</p>\n<p>".join(paras) + "</p>"


def score_daniel(dirname, tools):
    """CLEANEVAL F-measure per document, as waddle's cleaneval_tool.evaluate_file. The output is the
    tool's paragraph list (waddle's segmentation rule per tool; webfold: markdown split on blank
    lines, paragraphs converted to plain text) wrapped in <p> markers, the gold reference is the
    waddle reference file. zh is split per character (langid on the normalised gold, as in
    evaluate_file). multi = macro mean over the five languages (doc_lg.json labels)."""
    import langid
    cl = _load_module(SRC / "waddle" / "cleaneval_tool.py", "cleaneval_tool_official")
    items = datasets.BENCHES["daniel"]()
    out = {}
    for tool in tools:
        d = load_out(dirname, tool)
        res = d["results"]
        per_doc = []
        for it in items:
            r = res.get(it["id"], {})
            paras = r.get("paras") or []
            text = cl.normalize(daniel_doc(paras))
            gold = cl.normalize(open(it["ref"], encoding="utf-8", errors="replace").read())
            if langid.classify(gold)[0] == "zh":
                tw, gw = list(text), list(gold)
            else:
                tw, gw = cl.re_WS.split(text), cl.re_WS.split(gold)
            diff = cl.make_diff(cl.SequenceMatcher(None, tw, gw), tw, gw)
            per_doc.append((it["lang"], cl.evaluate(diff)["f-score"]))
        by_lang = defaultdict(list)
        for lang, f in per_doc:
            by_lang[lang].append(f)
        lang_means = {k: round(statistics.fmean(v), 2) for k, v in sorted(by_lang.items())}
        out[tool] = {
            "n_docs": len(per_doc),
            "multi_macro_f": round(statistics.fmean(lang_means.values()), 2),
            "per_language_f": lang_means,
            "overall_mean_f": round(statistics.fmean(f for _, f in per_doc), 2),
            "runtime": runtime(d),
        }
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--bench", required=True)
    ap.add_argument("--tools", required=True)
    ap.add_argument("--dir-tag", default="")
    a = ap.parse_args()
    tools = [t for t in a.tools.split(",") if t]
    raw_pass = "webfold_raw" in tools  # acceptance counts, stored under "webfold_raw", not scored as text
    tools = [t for t in tools if t != "webfold_raw"]
    dirname = a.bench + (f"-{a.dir_tag}" if a.dir_tag else "")
    if not tools:
        scores = {}
        scorer = "webfold CLI acceptance of raw bytes only"
    elif a.bench in ("wcxb_test", "wcxb_dev"):
        split = a.bench.split("_")[1]
        scores = score_wcxb(dirname, tools, split)
        scorer = f"WCXB evaluate.py word-bag F1 (official functions, unchanged), {split} split"
    elif a.bench == "trafeval":
        scores = score_trafeval(dirname, tools)
        scorer = "trafilatura bench/tests/eval_common.py count_item, pooled snippet P/R/acc/F"
    elif a.bench in ("pl_news", "pl_forums"):
        scores = score_pl(dirname, tools, a.bench)
        scorer = "PL repo evaluate_result semantics, pooled substring tp/fp/fn/tn"
    elif a.bench == "daniel":
        scores = score_daniel(dirname, tools)
        scorer = "CLEANEVAL F (waddle cleaneval_tool, unchanged), waddle <p> format, macro over languages"
    elif a.bench.startswith("wceb_"):
        scores = score_wceb(dirname, tools, a.bench)
        scorer = "ROUGE-LSum: rouge_score 0.1.2 RougeScorer(split_summaries=True), punkt sentences, WCEB whitespace tokenizer"
    else:
        raise SystemExit(f"no scorer for {a.bench}; ScrapingHub uses score_sh.py")
    RES.mkdir(exist_ok=True)
    path = RES / f"{dirname}.json"
    prev = json.loads(path.read_text(encoding="utf-8")) if path.exists() else {}
    merged = prev.get("tools", {})
    merged.update(scores)  # keep tools scored earlier for this benchmark
    out = {"bench": dirname, "scorer": scorer, "tools": merged}
    if "webfold_raw" in prev:
        out["webfold_raw"] = prev["webfold_raw"]
    if raw_pass:
        out["webfold_raw"] = extractors.raw_rejects_summary(dirname)
    path.write_text(json.dumps(out, indent=2, ensure_ascii=False), encoding="utf-8")
    scores = merged
    for t, s in scores.items():
        key = s.get("f1", s.get("rougeLsum_f1", s.get("multi_macro_f")))
        print(f"{dirname:28s} {t:13s} F1 {key}")
    if raw_pass:
        print(f"{dirname}: webfold raw bytes rejected {out['webfold_raw'] and out['webfold_raw']['rejected']}")


if __name__ == "__main__":
    main()
