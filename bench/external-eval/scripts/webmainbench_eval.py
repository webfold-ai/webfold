#!/usr/bin/env python3
"""WebMainBench 545-page toolkit subset, scored with the OFFICIAL WebMainBench toolkit metrics (round 5).

  /home/user/tools/calibvenv/bin/python -I -B bench/scripts/webmainbench_eval.py --tag 545 \
      --file data/src/webmainbench/WebMainBench_545.jsonl --overlay data/overlay_pkgs --fresh

Run under the PINNED venv (trafilatura 2.0.0, the version of the published 545 leaderboard and of the toolkit's
TrafilaturaExtractor). `data/overlay_pkgs` holds symlinks to packages from the eval venv that calibvenv lacks
(html2text, jieba, rouge_score and its deps, rapidfuzz). `bench/scripts/wmb_stubs` holds import-only stand-ins for the
toolkit's optional dependencies (see wmb_stubs/README.txt). Run from any directory except the toolkit tree; `-B` keeps
the toolkit export free of bytecode.

TOOLKIT: opendatalab/WebMainBench at commit 9d991bdc00c57b57521499494d96be85c31317ba, exported unmodified with
`git archive` into data/src/wmb_toolkit_9d991bd (see its PROVENANCE.txt). Used from it, unmodified:
  webmainbench.utils.html_cleaner.clean_browser_annotation_artifacts
      applied ONCE to each page's HTML; the cleaned HTML is what EVERY tool receives (webfold included). The toolkit's
      BaseExtractor.extract applies the same cleaner (clean_html_annotations defaults to True), so this puts every tool
      on the input the official runner gives its extractors. The cleaner is idempotent.
  webmainbench.metrics.MetricCalculator({"use_llm": False})
      text_edit, code_edit, formula_edit, table_edit per page (table_TEDS removed before scoring).
  webmainbench.evaluator.Evaluator._aggregate_metrics
      the official aggregation: per metric, the mean over pages where the metric reports success. A content-type
      metric succeeds when the gold OR the prediction has content of that type, so its n differs between tools.
  webmainbench.extractors TrafilaturaExtractor ("trafilatura", default config: markdown, include_comments=True,
      no links/images) for the trafilatura (md) row that is calibrated against the published leaderboard.

NOT RUN / NOT REPORTED:
  table_TEDS  needs APTED (not installed, no downloads). The toolkit falls back to a non-TEDS distance when APTED
              fails; that fallback is not the published metric, so table_TEDS is removed from the calculator.
  overall     the mean of the five metrics including table_TEDS, so it cannot be formed.
  LLM-enhanced splitting (use_llm=True) is what the published leaderboard used. In this toolkit only the formula
  splitter calls the LLM (code and table splitters say they never do), and the text_edit text is what remains after
  code, formula and table are split out, so formula_edit and, to a lesser extent, text_edit depend on it.

SECONDARY: ROUGE-5 F1 on jieba tokens (the Dripper protocol), computed by this harness, on the same cleaned-HTML
extractions. Two golds: groundtruth_content on all 545 pages, and convert_main_content on the 345 pages where it is
non-empty (it is empty on 200 pages of this file).

Tool configurations follow the official MinerU-HTML eval_baselines (commit 73cf266, the scouted tree):
  trafilatura_md        the toolkit's TrafilaturaExtractor (= Extractor(output_format='markdown'), comments on)
  trafilatura_html_md   trafilatura.extract(output_format='html'), then html2text (links and images ignored, baseurl)
  readability_html_md   Document(html).summary(), then html2text as above
  html2text_fullpage    html2text as above on the full page
  trafilatura_md_nocomments  trafilatura markdown with include_comments=False (the harness's round-3 config)
  webfold               `webfold scrape <file> <url> --json` markdown with link and image syntax stripped
  webfold_asis          the same webfold markdown exactly as emitted
Every tool gets the same decoded, cleaned HTML and the page URL. webfold runs once per page; both rows come from it.
"""
import argparse
import json
import multiprocessing as mp
import signal
import statistics
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
EXT = HERE.parent
RES = EXT / "results"
OUT = EXT / "data" / "out"

TOOLKIT_COMMIT = "9d991bdc00c57b57521499494d96be85c31317ba"
DEFAULT_TOOLKIT = EXT / "data" / "src" / "wmb_toolkit_9d991bd"
EDIT_METRICS = ["text_edit", "code_edit", "formula_edit", "table_edit"]
TOOL_TIMEOUT_S = 90
TOOLS = ["webfold", "webfold_asis", "trafilatura_md", "trafilatura_html_md", "trafilatura_md_nocomments",
         "readability_html_md", "html2text_fullpage"]

# Published values for the trafilatura (md) row of the WebMainBench README 545 leaderboard (trafilatura 2.0.0),
# produced with LLM-enhanced splitting (run_545_leaderboard.py default USE_LLM=true).
PUBLISHED_TRAF_MD = {"text_edit": 0.7826, "code_edit": 0.1801, "formula_edit": 0.6237, "table_edit": 0.1202}

_S = {}


class ToolTimeout(Exception):
    pass


def _on_alarm(signum, frame):
    raise ToolTimeout(f"tool exceeded {TOOL_TIMEOUT_S}s on this page")


def setup_paths(toolkit, overlay, stubs):
    """Toolkit first (so `webmainbench` resolves to the export); overlay and stubs after the venv."""
    sys.path.insert(0, str(Path(toolkit).resolve()))
    if overlay:
        sys.path.append(str(Path(overlay).resolve()))
    sys.path.append(str(Path(stubs).resolve()))


def h2t(html, url):
    import html2text
    h = html2text.HTML2Text(bodywidth=0)
    h.ignore_links = True
    h.ignore_images = True
    h.baseurl = url or ""
    return h.handle(html or "")


def _init():
    import trafilatura
    from readability import Document
    import jieba
    import extractors
    from webmainbench.metrics import MetricCalculator
    from webmainbench.extractors import ExtractorFactory
    from webmainbench.utils.html_cleaner import clean_browser_annotation_artifacts
    from webmainbench.evaluator.evaluator import Evaluator

    mc = MetricCalculator({"use_llm": False, "cache_dir": str(_S["cache_dir"])})
    mc.remove_metric("table_TEDS")
    traf_tk = ExtractorFactory.create("trafilatura")

    def traf_tk_md(h, u):
        r = traf_tk.extract(h, u or None)
        if not r.success:
            raise RuntimeError(r.error_message or "toolkit trafilatura failed")
        return r.content or ""

    _S.update({
        "mc": mc, "clean": clean_browser_annotation_artifacts, "aggregate": Evaluator._aggregate_metrics,
        "jieba": jieba, "ex": extractors,
        "tools": {
            "trafilatura_md": traf_tk_md,
            "trafilatura_md_nocomments": lambda h, u: trafilatura.extract(
                h, url=u or None, output_format="markdown", include_comments=False) or "",
            "trafilatura_html_md": lambda h, u: h2t(trafilatura.extract(h, url=u or None, output_format="html") or "", u),
            "readability_html_md": lambda h, u: h2t(Document(h).summary(), u),
            "html2text_fullpage": lambda h, u: h2t(h, u),
        },
    })


def rouge5_gold(text):
    from rouge_score import rouge_scorer as rs
    toks = _S["jieba"].lcut(text or "")
    return rs._create_ngrams(toks, 5), not toks


def rouge5_f1(gold_ng, gold_empty, pred_md):
    from rouge_score import rouge_scorer as rs
    p = _S["jieba"].lcut(pred_md or "")
    if gold_empty and not p:
        return 1.0
    if gold_empty or not p:
        return 0.0
    return float(rs._score_ngrams(gold_ng, rs._create_ngrams(p, 5)).fmeasure)


def official_edit(pred, gold):
    """Official per-page metrics, kept in the evaluator's sample_result form {name: {score, success}}."""
    res = _S["mc"].calculate_all(predicted_content=pred, groundtruth_content=gold)
    return {n: {"score": float(res[n].score), "success": bool(res[n].success)} for n in EDIT_METRICS}


def timed(fn, *args):
    signal.alarm(TOOL_TIMEOUT_S)  # a tool that loops on a page counts as an empty extraction
    t0 = time.perf_counter()
    try:
        out, err = fn(*args) or "", None
    except Exception as e:  # recorded as an empty extraction
        out, err = "", f"{type(e).__name__}: {str(e)[:120]}"
    finally:
        signal.alarm(0)
    return out, err, (time.perf_counter() - t0) * 1000.0


def work(item):
    off, line = item
    signal.signal(signal.SIGALRM, _on_alarm)
    if "mc" not in _S:
        _init()
    r = json.loads(line)
    raw_html = r.get("html") or ""
    html = _S["clean"](raw_html)  # once per page; every tool gets this string
    url = r.get("url") or ""
    gold = r.get("groundtruth_content") or ""
    conv = r.get("convert_main_content") or ""
    g5, g5_empty = rouge5_gold(gold)
    conv_nonempty = bool(conv.strip())
    if conv_nonempty:
        c5, c5_empty = rouge5_gold(conv)
    outs, ms, err = {}, {}, {}
    md, e, t = timed(lambda h, u: _S["ex"].webfold_extract(h, "", False, base=u or None)["md"], html, url)
    outs["webfold_asis"], err["webfold_asis"], ms["webfold_asis"] = md, e, t
    outs["webfold"], err["webfold"], ms["webfold"] = _S["ex"].strip_links_images(md), e, t
    for name, fn in _S["tools"].items():
        outs[name], err[name], ms[name] = timed(fn, html, url)
    rec = {}
    for name in TOOLS:
        out = outs[name]
        rec[name] = {
            "metrics": official_edit(out, gold),
            "rouge5_gt": rouge5_f1(g5, g5_empty, out),
            "rouge5_conv": rouge5_f1(c5, c5_empty, out) if conv_nonempty else None,
        }
    return {"next": off + len(line), "track_id": r.get("track_id"), "level": (r.get("meta") or {}).get("level"),
            "html_changed_by_cleaner": html != raw_html, "conv_nonempty": conv_nonempty,
            "scores": rec, "ms": ms, "error": err}


def stream_lines(path, offset):
    """(start_offset, raw line) pairs from a local file, from a byte offset."""
    with open(path, "rb") as f:
        f.seek(offset)
        pos = offset
        for line in f:
            yield pos, line
            pos += len(line)


def mean_n(vals):
    vals = [v for v in vals if v is not None]
    return {"n": len(vals), "mean": round(statistics.fmean(vals), 4) if vals else None}


def official_agg(rows, tool, grp=lambda r: True):
    """Official Evaluator._aggregate_metrics over the sample results, plus the success count per metric."""
    samples = [{"metrics": r["scores"][tool]["metrics"]} for r in rows if grp(r)]
    agg = _S["aggregate"](None, samples)  # the method does not use self
    out = {}
    for m in EDIT_METRICS:
        n = sum(1 for s in samples if s["metrics"][m]["success"])
        out[m] = {"n": n, "mean": round(agg[m], 4) if n else None}
    return out


def summarize(rows):
    lvl = lambda L: (lambda r: r["level"] == L)  # noqa: E731
    out = {}
    for t in TOOLS:
        ms = [r["ms"][t] for r in rows]
        extract_s = sum(ms) / 1000.0
        s = official_agg(rows, t)
        s.update({
            "text_edit_by_level": {L: official_agg(rows, t, lvl(L))["text_edit"] for L in ["simple", "mid", "hard"]},
            "rouge5_gt_all": mean_n([r["scores"][t]["rouge5_gt"] for r in rows]),
            "rouge5_gt_by_level": {L: mean_n([r["scores"][t]["rouge5_gt"] for r in rows if r["level"] == L])
                                   for L in ["simple", "mid", "hard"]},
            "rouge5_conv_nonempty": mean_n([r["scores"][t]["rouge5_conv"] for r in rows]),
            "errors": sum(1 for r in rows if r["error"].get(t)),
            "median_ms_per_page": round(statistics.median(ms), 2),
            "mean_ms_per_page": round(statistics.fmean(ms), 2),
            "pages_per_s_1thread": round(len(ms) / extract_s, 2) if extract_s else None,
            "extract_seconds_total": round(extract_s, 2),
        })
        out[t] = s
    # webfold and webfold_asis share one webfold call per page, so their timings are the same numbers
    return out


def versions():
    import importlib.metadata as md
    v = {}
    for n in ["trafilatura", "readability-lxml", "html2text", "rouge-score", "jieba", "rapidfuzz", "lxml",
              "beautifulsoup4"]:
        try:
            v[n] = md.version(n)
        except md.PackageNotFoundError:
            v[n] = None
    return v


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--tag", required=True)
    ap.add_argument("--file", required=True)
    ap.add_argument("--toolkit", default=str(DEFAULT_TOOLKIT), help="unmodified export of the toolkit at 9d991bd")
    ap.add_argument("--stubs", default=str(HERE / "wmb_stubs"))
    ap.add_argument("--overlay", default="", help="directory of symlinked eval-venv packages to append to sys.path")
    ap.add_argument("--workers", type=int, default=2)
    ap.add_argument("--limit", type=int, default=0)
    ap.add_argument("--fresh", action="store_true", help="delete the checkpoint and start over")
    a = ap.parse_args()
    setup_paths(a.toolkit, a.overlay, a.stubs)
    import extractors
    provenance = extractors.require_current_webfold()
    ck_dir = OUT / f"webmainbench_{a.tag}"
    ck_dir.mkdir(parents=True, exist_ok=True)
    _S["cache_dir"] = ck_dir / "toolkit_llm_cache_unused"  # the splitter creates it; nothing is written with use_llm off
    ck = ck_dir / "pages_official.jsonl"
    if a.fresh and ck.exists():
        ck.unlink()
    binding = ck_dir / "webfold_provenance.json"
    if ck.exists() and (not binding.exists() or json.loads(binding.read_text()) != provenance):
        raise RuntimeError("checkpoint has stale/unbound Webfold results; use a new --tag or --fresh")
    binding.write_text(json.dumps(provenance, indent=2), encoding="utf-8")
    offset, done = 0, 0
    if ck.exists():
        for ln in ck.read_text(encoding="utf-8").splitlines():
            if ln.strip():
                try:
                    offset = json.loads(ln)["next"]
                    done += 1
                except (json.JSONDecodeError, KeyError):
                    break
    print(f"resume at offset {offset} ({done} pages checkpointed)", flush=True)
    t0 = time.perf_counter()
    n_new = 0
    lines = stream_lines(a.file, offset)
    if a.limit:
        import itertools
        lines = itertools.islice(lines, a.limit)
    with open(ck, "a", encoding="utf-8") as fh, mp.Pool(a.workers) as pool:
        for i, row in enumerate(pool.imap(work, lines, chunksize=2), 1):
            fh.write(json.dumps(row, ensure_ascii=False) + "\n")
            fh.flush()
            n_new += 1
            if i % 50 == 0:
                print(f"{done + i} pages, {time.perf_counter() - t0:.0f}s", flush=True)
    wall = round(time.perf_counter() - t0, 1)
    _init()
    rows = [json.loads(x) for x in ck.read_text(encoding="utf-8").splitlines() if x.strip()]
    summary = summarize(rows)
    RES.mkdir(exist_ok=True)
    doc = {
        "bench": f"WebMainBench ({a.tag})", "n_pages": len(rows), "new_pages_this_run": n_new,
        "wall_s_this_run": wall, "workers": a.workers,
        "gold_field": "groundtruth_content",
        "pages_changed_by_cleaner": sum(1 for r in rows if r["html_changed_by_cleaner"]),
        "convert_main_content_nonempty": sum(1 for r in rows if r["conv_nonempty"]),
        "toolkit": {"repo": "opendatalab/WebMainBench", "commit": TOOLKIT_COMMIT,
                    "used": ["webmainbench.utils.html_cleaner.clean_browser_annotation_artifacts (once per page, "
                             "input of every tool)",
                             "webmainbench.metrics.MetricCalculator({'use_llm': False}) minus table_TEDS",
                             "webmainbench.evaluator.Evaluator._aggregate_metrics",
                             "webmainbench.extractors TrafilaturaExtractor (trafilatura_md row)"],
                    "stubs": "bench/scripts/wmb_stubs (import-only: dotenv, openai, apted, jsonlines, torch, magic_html, "
                             "resiliparse); none is called on the scored path"},
        "primary_metric": "WebMainBench official edit metrics (text_edit, code_edit, formula_edit, table_edit), "
                          "toolkit 9d991bd, use_llm=False, official aggregation",
        "secondary_metric": "ROUGE-5 F1 on jieba.lcut tokens, mean per-page F1 (Dripper protocol), two golds",
        "not_run": ["table_TEDS (APTED not installed, no downloads)", "overall (needs table_TEDS)",
                    "LLM-enhanced splitting (the published leaderboard's setting; affects formula_edit and text_edit)"],
        "published_trafilatura_md": PUBLISHED_TRAF_MD,
        "published_source": "WebMainBench README, '545-sample subset' leaderboard, trafilatura (md) 2.0.0 "
                            "(run_545_leaderboard.py, LLM-enhanced splitting on)",
        "file": "data/src/webmainbench/WebMainBench_545.jsonl (HF opendatalab/WebMainBench, sha 5da0972e)",
        "versions": versions(), "overlay": a.overlay or None,
        "webfold_provenance": provenance,
        "tools": summary,
    }
    (RES / f"webmainbench_{a.tag}.json").write_text(json.dumps(doc, indent=2, ensure_ascii=False), encoding="utf-8")
    print(json.dumps({t: {m: s[m]["mean"] for m in EDIT_METRICS} for t, s in summary.items()}, ensure_ascii=False))
    print(f"n={len(rows)} new={n_new} wall={wall}s")


if __name__ == "__main__":
    main()
