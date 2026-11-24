#!/usr/bin/env python3
"""Build results/summary.md from the per-benchmark JSON files (round 5). Reads results/*.json only.

Usage: python -I make_summary.py
Every number in the summary is read from results/*.json; the published reference values used for
calibration are constants below, each with its source. Missing inputs are skipped (and say so).
"""
import json
import statistics
from pathlib import Path

HERE = Path(__file__).resolve().parent
EXT = HERE.parent
RES = EXT / "results"
TOOLS = ["webfold", "trafilatura", "readability", "readability_js", "justext", "boilerpy3", "newspaper4k",
         "goose3", "resiliparse", "html_text", "baseline"]
WCEB = ["cetd", "cleaneval", "readability", "l3s-gn1", "cleanportaleval", "dragnet",
        "google-trends-2017", "scrapinghub"]
RAW_FILES = [("ScrapingHub", "scrapinghub"), ("trafeval", "trafeval"), ("wcxb_test", "wcxb_test"),
             ("wcxb_dev", "wcxb_dev"), ("pl_news", "pl_news"), ("pl_forums", "pl_forums"),
             ("daniel", "daniel")] + [(f"wceb_{s}", f"wceb_{s}") for s in WCEB]
# Published WCEB per-subset ROUGE-LSum F1 (Bevendorff et al. 2023) are NOT typed in here: they are
# recomputed from the authors' per-page outputs by bench/scripts/calib_wceb_published.py into
# results/calibration_wceb_published.json (mean F1 per subset and macro over the 8 subsets).


def load(name):
    p = RES / f"{name}.json"
    return json.loads(p.read_text(encoding="utf-8")) if p.exists() else None


def fmt(x, nd=3):
    return "-" if x is None else f"{x:.{nd}f}"


def pps(s):
    """pages per second of a tool run (from the output file, with its worker count)."""
    r = s.get("runtime") or {}
    return r.get("pages_per_s")


def row_for(name, tools):
    d = load(name)
    return d["tools"] if d else {}


def calibration_rows():
    """Every verdict is computed: reproduced iff |reproduced - published| <= tol (0.02 on 0-1 F scales,
    2.0 on DANIEL's 0-100 CLEANEVAL F scale). The note is only context, never the verdict."""
    L = ["## Calibration: published vs reproduced", "",
         "Verdict is computed: 'reproduced' when |diff| <= tolerance (0.02 for 0-1 scores, 2.0 for DANIEL's 0-100 "
         "scale). Diff = reproduced - published. A 'NOT reproduced' row is an open calibration gap, reported as such.",
         "", "| benchmark | tool (version) | published | reproduced | diff | tol | verdict | source / note |",
         "|---|---|---|---|---|---|---|---|"]

    def add(bench, tool, pub, rep, note, tol=0.02):
        if rep is None:
            return
        d = rep - pub
        v = "reproduced" if abs(d) <= tol + 1e-9 else "NOT reproduced"
        L.append(f"| {bench} | {tool} | {pub:.4f} | {rep:.4f} | {d:+.4f} | {tol} | {v} | {note} |")

    shp = load("scrapinghub_pinned")
    if shp:
        add("ScrapingHub F1", "trafilatura (pinned 2.0.0)", 0.958, shp["tools"]["trafilatura"]["f1"],
            "ScrapingHub runner pins (requirements.txt)")
        add("ScrapingHub F1", "readability (pinned 0.8.4.1)", 0.922, shp["tools"]["readability"]["f1"],
            "ScrapingHub runner pins (requirements.txt)")
    sh = load("scrapinghub")
    if sh and "readability" in sh["tools"]:
        add("ScrapingHub F1", "readability (unpinned 0.9)", 0.922, sh["tools"]["readability"]["f1"],
            "version drift, shown for the pin effect")

    tr = load("trafeval")
    trpub = {"trafilatura": 0.926, "readability": 0.853, "goose3": 0.810, "resiliparse": 0.811,
             "boilerpy3": 0.807, "html_text": 0.691, "baseline": 0.814, "justext": 0.862}
    if tr:
        for t, pub in trpub.items():
            if t in tr["tools"]:
                add("trafilatura eval F", t, pub, tr["tools"][t]["f1"], "trafilatura evaluation.rst table (2026-10-02)")

    wcp = load("wcxb_test-pinned")
    wct = load("wcxb_test")
    if wct and "trafilatura" in wct["tools"]:
        add("WCXB test F1", "trafilatura (unpinned 2.3.1)", 0.841, wct["tools"]["trafilatura"]["f1"],
            "WCXB paper Table 8 (the WCXB README reports 0.833)")
    if wcp:
        add("WCXB test F1", "trafilatura (pinned 2.0.0)", 0.841, wcp["tools"]["trafilatura"]["f1"],
            "WCXB paper Table 8 (the WCXB README reports 0.833)")
        add("WCXB test F1", "readability (pinned 0.8.4.1)", 0.736, wcp["tools"]["readability"]["f1"],
            "WCXB paper Table 8; the paper gives no readability protocol; text conversion ruled out in round 1")
    if wct and "readability_js" in wct["tools"]:
        add("WCXB test F1", "readability.js 0.6.0 (Mozilla)", 0.736, wct["tools"]["readability_js"]["f1"],
            "WCXB paper Table 8 readability row; the paper gives no protocol")

    # WCEB: published per-subset means recomputed from the Webis per-page outputs (calib_wceb_published.py)
    pub = load("calibration_wceb_published")
    if pub:
        for sub in WCEB:
            d = load(f"wceb_{sub}-pinned")
            if not d:
                continue
            for tool, label in [("trafilatura", "trafilatura (pinned 2.0.0)"), ("readability", "readability (pinned 0.8.4.1)")]:
                ref = pub["tools"][tool]["per_subset"].get(sub)
                if ref:
                    add(f"WCEB {sub} ROUGE-LSum", label, ref["mean_f1"], d["tools"][tool]["rougeLsum_f1"],
                        "Webis per-page outputs (Bevendorff et al. 2023), recomputed by calib_wceb_published.py")
        for tool, label in [("trafilatura", "trafilatura (pinned 2.0.0)"), ("readability", "readability (pinned 0.8.4.1)")]:
            present = [sub for sub in WCEB if load(f"wceb_{sub}-pinned")]
            if len(present) == len(WCEB):
                rep = statistics.fmean(load(f"wceb_{sub}-pinned")["tools"][tool]["rougeLsum_f1"] for sub in WCEB)
                add("WCEB macro (8 subsets) ROUGE-LSum", label, pub["tools"][tool]["macro_mean_f1"], rep,
                    "paper macro row, recomputed from the Webis per-page outputs")

    pl_cal = RES / "calibration_pl_repo_baseline.json"
    if pl_cal.exists():
        c = json.loads(pl_cal.read_text(encoding="utf-8"))["tools"]
        for bench, label in [("pl_forums", "PL forums F"), ("pl_news", "PL news F")]:
            if bench in c:
                r = c[bench]
                v = "reproduced" if abs(r["diff"]) <= 0.02 else "NOT reproduced"
                L.append(f"| {label} | PL repo 2021 run_baseline_2 (ported scorer) | "
                         f"{r['published_F']:.4f} | {r['reproduced_F']:.4f} | {r['diff']:+.4f} | 0.02 | {v} | "
                         "README 01.06.2021 'baseline (text markup)'; the repo's own code, not webfold |")

    dn = load("daniel")
    if dn and "trafilatura" in dn["tools"]:
        add("DANIEL multi (CLEANEVAL F, 0-100)", "trafilatura (unpinned 2.3.1)", 75.69,
            dn["tools"]["trafilatura"]["multi_macro_f"],
            "Lejeune & Barbaresi 2020 Table 2 (trafilatura 0.4.1 with fallbacks)", tol=2.0)
    if dn and "readability" in dn["tools"]:
        add("DANIEL multi (CLEANEVAL F, 0-100)", "readability-lxml 0.9", 74.62,
            dn["tools"]["readability"]["multi_macro_f"],
            "Lejeune & Barbaresi 2020 Table 2 (readability-lxml 0.7.1); version change does not explain it", tol=2.0)

    wm = load("webmainbench_545")
    if wm and "trafilatura_md" in wm["tools"]:
        base = ("WebMainBench README 545 leaderboard, trafilatura (md) 2.0.0; OFFICIAL toolkit "
                f"{wm['toolkit']['commit'][:7]} MetricCalculator + Evaluator aggregation, use_llm=False, "
                "annotation-cleaned HTML")
        notes = {
            "text_edit": "; text_edit is scored on the full markdown, so the LLM setting does not touch it",
            "code_edit": "; the code splitter never calls the LLM",
            "formula_edit": ("; NOT COMPARABLE: the published run used LLM-enhanced formula splitting (the only "
                             "splitter that calls the LLM), which this run does not do"),
            "table_edit": ("; the table splitter never calls the LLM. Open, not explained: README Calibration lists "
                           "what was checked"),
        }
        for term in ["text_edit", "code_edit", "formula_edit", "table_edit"]:
            add(f"WebMainBench 545 {term}", "trafilatura (md, pinned 2.0.0)",
                wm["published_trafilatura_md"][term], wm["tools"]["trafilatura_md"][term]["mean"], base + notes[term])
    L.append("")
    return L


def main():
    L = ["# External evaluation: webfold main-content extraction vs open-source baselines (round 5)", "",
         "Every number is read from `results/*.json`, which the driver `bench/scripts/run_all.sh` rebuilds from "
         "`data/src` (no downloads). Official metric per benchmark, identical decoded HTML for all tools. "
         "webfold = `webfold scrape <file> <base> --json` (base = the page URL on WebMainBench, `http://localhost/` "
         "elsewhere), main-content markdown; for text metrics converted to plain text by `md_to_text` (README). Runner configurations per benchmark: README 'Baseline configurations'.", ""]
    L += calibration_rows()

    sh = load("scrapinghub")
    if sh:
        L += ["## ScrapingHub article-extraction-benchmark (181 pages, official evaluate.py, shingle F1)", "",
              "| tool | F1 | P | R | accuracy | median ms/page |", "|---|---|---|---|---|---|"]
        for t in TOOLS:
            if t in sh["tools"]:
                s = sh["tools"][t]
                L.append(f"| {t} | {fmt(s['f1'], 4)} | {fmt(s['precision'], 4)} | {fmt(s['recall'], 4)} | "
                         f"{fmt(s['accuracy'], 4)} | {fmt(s.get('median_ms'), 1)} |")
        L.append("")

    tr = load("trafeval")
    if tr:
        L += ["## trafilatura internal evaluation (990 docs, snippet P/R/acc/F, pooled; eval_common.py)", "",
              "NOTE: trafilatura is tuned on this set (its CI regression gate); it favours trafilatura.", "",
              "| tool | F1 | P | R | accuracy | mean ms/page |", "|---|---|---|---|---|---|"]
        for t in TOOLS:
            if t in tr["tools"]:
                s = tr["tools"][t]
                L.append(f"| {t} | {fmt(s['f1'], 4)} | {fmt(s['precision'], 4)} | {fmt(s['recall'], 4)} | "
                         f"{fmt(s['accuracy'], 4)} | {fmt(s['runtime']['mean_ms_per_page'], 1)} |")
        L.append("")

    for name, label in [("wcxb_test", "WCXB test split (511 pages)"),
                        ("wcxb_dev", "WCXB dev split (1,497 pages)")]:
        wc = load(name)
        if wc:
            L += [f"## {label}, word-bag F1 (official evaluate.py functions)", "",
                  "| tool | F1 | P | R | with-rate | without-rate | F1 95% CI | mean ms/page |",
                  "|---|---|---|---|---|---|---|---|"]
            for t in TOOLS:
                if t in wc["tools"]:
                    s = wc["tools"][t]
                    L.append(f"| {t} | {fmt(s['f1'], 4)} | {fmt(s['precision'], 4)} | {fmt(s['recall'], 4)} | "
                             f"{fmt(s['with_rate'], 4)} | {fmt(s['without_rate'], 4)} | "
                             f"[{fmt(s['f1_ci95'][0], 4)}, {fmt(s['f1_ci95'][1], 4)}] | "
                             f"{fmt(s['runtime']['mean_ms_per_page'], 1)} |")
            L.append("")

    pl_n, pl_f = load("pl_news"), load("pl_forums")
    if pl_n and pl_f:
        L += ["## Polish tsolewski set (PL repo scorer semantics, pooled snippet F; news 20 pages, forums 15)", "",
              "| tool | news P | news R | news F | forums P | forums R | forums F |",
              "|---|---|---|---|---|---|---|"]
        for t in TOOLS:
            if t in pl_n["tools"] and t in pl_f["tools"]:
                n, f = pl_n["tools"][t], pl_f["tools"][t]
                L.append(f"| {t} | {fmt(n['precision'], 4)} | {fmt(n['recall'], 4)} | {fmt(n['f1'], 4)} | "
                         f"{fmt(f['precision'], 4)} | {fmt(f['recall'], 4)} | {fmt(f['f1'], 4)} |")
        L.append("")

    wceb = {s: load(f"wceb_{s}") for s in WCEB}
    if any(wceb.values()):
        present = [s for s in WCEB if wceb[s]]
        L += ["## Webis WCEB, ROUGE-LSum (official RougeScorer, mean per-page F1)", "",
              "Columns: sub-dataset (pages). macro = mean of the subsets present; micro = page-weighted.",
              "", "| tool | " + " | ".join(f"{s} ({wceb[s]['tools']['webfold']['n']})" for s in present) +
              " | macro | micro |", "|---|" + "---|" * (len(present) + 2)]
        for t in TOOLS:
            vals = [wceb[s]["tools"][t]["rougeLsum_f1"] if t in wceb[s]["tools"] else None for s in present]
            if None in vals:
                continue
            ns = [wceb[s]["tools"][t]["n"] for s in present]
            micro = sum(v * n for v, n in zip(vals, ns)) / sum(ns)
            L.append(f"| {t} | " + " | ".join(fmt(v) for v in vals) +
                     f" | {fmt(statistics.fmean(vals))} | {fmt(micro)} |")
        L.append("")

    pinned = {s: load(f"wceb_{s}-pinned") for s in WCEB}
    if any(pinned.values()):
        present = [s for s in WCEB if pinned[s]]
        L += ["WCEB with pinned versions (trafilatura 2.0.0, readability-lxml 0.8.4.1):", "",
              "| tool | " + " | ".join(present) + " | macro |", "|---|" + "---|" * (len(present) + 1)]
        for t in ["trafilatura", "readability"]:
            vals = [pinned[s]["tools"][t]["rougeLsum_f1"] for s in present]
            L.append(f"| {t} (pinned) | " + " | ".join(fmt(v) for v in vals) +
                     f" | {fmt(statistics.fmean(vals))} |")
        L.append("")

    dn = load("daniel")
    if dn:
        L += ["## DANIEL corpus (Lejeune & Barbaresi 2020 protocol, waddle cleaneval_tool, CLEANEVAL F, 0-100)", "",
              "| tool | multi (macro over languages) | English | Greek | Polish | Russian | Chinese | all-doc mean |",
              "|---|---|---|---|---|---|---|---|"]
        for t in TOOLS:
            if t in dn["tools"]:
                s = dn["tools"][t]
                p = s["per_language_f"]  # keys are the doc_lg.json language names
                L.append(f"| {t} | {fmt(s['multi_macro_f'], 2)} | " +
                         " | ".join(fmt(p.get(k), 2) for k in ["English", "Greek", "Polish", "Russian", "Chinese"]) +
                         f" | {fmt(s['overall_mean_f'], 2)} |")
        L.append("")

    wm = load("webmainbench_545")
    if wm:
        tk = wm["toolkit"]
        L += ["## WebMainBench 545-page toolkit subset (not the full 7,809-page set)", "",
              f"n = {wm['n_pages']} pages. Gold: groundtruth_content. **Primary metric:** the official WebMainBench "
              f"toolkit ({tk['repo']} `{tk['commit'][:7]}`): `MetricCalculator({{'use_llm': False}})` per page and "
              "`Evaluator._aggregate_metrics` across pages. Every tool, webfold included, receives the page HTML after "
              "the toolkit's `clean_browser_annotation_artifacts` (applied once per page; it changed "
              f"{wm['pages_changed_by_cleaner']} of {wm['n_pages']} pages). Official aggregation: a content-type metric "
              "is averaged over the pages where it reports success, i.e. where the gold OR the prediction has that "
              "content, so n differs between tools. **Not run:** table_TEDS (APTED not installed; the toolkit's "
              "fallback is not the published metric) and overall (needs table_TEDS). formula_edit is computed without "
              "the LLM-enhanced formula splitting the published leaderboard used, so it is not comparable with it.", "",
              "| tool | text_edit | code_edit | formula_edit (no LLM) | table_edit |",
              "|---|---|---|---|---|"]
        for t, sc in wm["tools"].items():
            L.append(f"| {t} | {fmt(sc['text_edit']['mean'], 4)} (n {sc['text_edit']['n']}) | "
                     f"{fmt(sc['code_edit']['mean'], 4)} (n {sc['code_edit']['n']}) | "
                     f"{fmt(sc['formula_edit']['mean'], 4)} (n {sc['formula_edit']['n']}) | "
                     f"{fmt(sc['table_edit']['mean'], 4)} (n {sc['table_edit']['n']}) |")
        L += ["", "By level (text_edit): ", "",
              "| tool | simple (163) | mid (218) | hard (164) |", "|---|---|---|---|"]
        for t, sc in wm["tools"].items():
            g = sc["text_edit_by_level"]
            L.append(f"| {t} | {fmt(g['simple']['mean'], 4)} | {fmt(g['mid']['mean'], 4)} | {fmt(g['hard']['mean'], 4)} |")
        L += ["", "Secondary: ROUGE-5 F1 on jieba tokens (the Dripper protocol, computed by this harness on the same "
              "cleaned-HTML extractions). Two golds: groundtruth_content on all 545 pages, and convert_main_content "
              "(the official ROUGE gold, MinerU-HTML eval_baselines) on the "
              f"{wm['convert_main_content_nonempty']} pages where it is non-empty.", "",
              "| tool | ROUGE-5 vs groundtruth (545) | ROUGE-5 vs convert_main_content | errors | "
              "median ms/page | pages/s, 1 thread (extraction only) |",
              "|---|---|---|---|---|---|"]
        for t, sc in wm["tools"].items():
            L.append(f"| {t} | {fmt(sc['rouge5_gt_all']['mean'], 4)} | {fmt(sc['rouge5_conv_nonempty']['mean'], 4)} "
                     f"(n {sc['rouge5_conv_nonempty']['n']}) | {sc['errors']} | {fmt(sc['median_ms_per_page'], 1)} | "
                     f"{fmt(sc['pages_per_s_1thread'], 2)} |")
        L += ["", "webfold and webfold_asis come from one webfold call per page, so their timings are the same. "
              "Calibration: the trafilatura (md) row is compared with the published 545 leaderboard in the "
              "Calibration table above.", ""]
        old = RES / "superseded" / "webmainbench_545_reimplemented_round4.json"
        if old.exists():
            o = json.loads(old.read_text(encoding="utf-8"))["tools"]
            L += ["SUPERSEDED (round 4, do not use): the earlier edit metrics re-implemented from the README formulas "
                  "on uncleaned HTML gave text_edit webfold "
                  f"{fmt(o['webfold']['text_edit']['mean'], 4)}, webfold_asis {fmt(o['webfold_asis']['text_edit']['mean'], 4)}, "
                  f"trafilatura (md) {fmt(o['trafilatura_md']['text_edit']['mean'], 4)}. That port overstated webfold; "
                  "the file is kept in `results/superseded/` for the record only.", ""]

    rt = load("runtime_single_thread")
    if rt:
        L += ["## Runtime, single thread (ScrapingHub set, 181 pages)", "",
              rt["machine"] + f". Python {rt['python']}. Pages/s = pages / sum of per-page times.", "",
              "| tool | median ms/page | pages/s | errors |", "|---|---|---|---|"]
        for t, s in rt["tools"].items():
            L.append(f"| {t} | {fmt(s['median_ms_per_page'], 1)} | {fmt(s['pages_per_second'], 2)} | {s['errors']} |")
        L.append("")

    # Pages per second with 2 workers, from each run's wall time (shared 4-vCPU machine: indicative)
    cols = [("scrapinghub", "ScrapingHub"), ("trafeval", "trafeval"), ("wcxb_test", "WCXB test"),
            ("wcxb_dev", "WCXB dev"), ("daniel", "DANIEL"), ("pl_news", "PL news"), ("pl_forums", "PL forums")]
    loaded = [(b, lbl, load(b)) for b, lbl in cols]
    loaded = [(b, lbl, d) for b, lbl, d in loaded if d]
    wceb_subs = [load(f"wceb_{sub}") for sub in WCEB]
    wceb_subs = [d for d in wceb_subs if d]

    def wceb_pooled(tool):
        """Pooled over the 8 WCEB runs: pages / summed wall time, per tool."""
        pages = wall = 0.0
        for d in wceb_subs:
            r = (d["tools"].get(tool) or {}).get("runtime") or {}
            if r.get("pages_per_s") and r.get("wall_s"):
                pages += r["pages_per_s"] * r["wall_s"]
                wall += r["wall_s"]
        return round(pages / wall, 2) if wall else None

    if loaded or wceb_subs:
        hdr = [lbl for _, lbl, _ in loaded] + (["WCEB (8 runs pooled)"] if wceb_subs else [])
        L += ["## Pages per second by benchmark (2 workers, wall time of each tool run)", "",
              "| tool | " + " | ".join(hdr) + " |", "|---|" + "---|" * len(hdr)]
        for t in TOOLS:
            vals = [pps(d["tools"][t]) if t in d["tools"] else None for _, _, d in loaded]
            if wceb_subs:
                vals.append(wceb_pooled(t))
            if all(v is None for v in vals):
                continue
            L.append(f"| {t} | " + " | ".join(fmt(v, 2) for v in vals) + " |")
        L += ["", "WebMainBench 545 has no per-tool wall time (one pass scores all tools); its pages/s is the "
              "single-thread extraction rate in the WebMainBench table above. Machine load varied between runs "
              "(webfold's rates in the text benchmarks moved by up to a third between the round-3 and round-4 runs of "
              "the same binary), so these rates are indicative only.", ""]

    L += ["## webfold on the CLI as delivered (raw page bytes, separate untimed pass)", "",
          "Pages the webfold CLI rejects (exit != 0) when given the file exactly as delivered:", "",
          "| benchmark | rejected / pages |", "|---|---|"]
    for b, fname in RAW_FILES:
        d = load(fname)
        if d and d.get("webfold_raw"):
            r = d["webfold_raw"]
            L.append(f"| {b} | {r['rejected']} / {r['pages']} |")
    L.append("")
    (RES / "summary.md").write_text("\n".join(L) + "\n", encoding="utf-8")
    print(f"wrote {RES / 'summary.md'} ({len(L)} lines)")


if __name__ == "__main__":
    main()
