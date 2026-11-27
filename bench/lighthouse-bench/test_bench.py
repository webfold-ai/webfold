"""Unit tests for the Lighthouse benchmark. Run with: python3 -m unittest -v (standard library only)."""
from __future__ import annotations

import copy
import filecmp
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path

BENCH_DIR = Path(__file__).resolve().parent
SIBLING = BENCH_DIR.parent / "seo-audit-bench"
sys.path.append(str(SIBLING))
sys.path.insert(0, str(BENCH_DIR))

import adapters  # noqa: E402
import analysis  # noqa: E402
import gen_fixtures  # noqa: E402
import measure  # noqa: E402


# ----- hand-written LHR samples ------------------------------------------------------------------
def lh_lhr(tbt=800.0, title_score=1, console_score=1):
    return {
        "lighthouseVersion": "13.6.0",
        "userAgent": "HeadlessChrome/153 sample",
        "categories": {
            "performance": {"score": 0.5, "auditRefs": [
                {"id": "render-blocking-insight", "weight": 0}, {"id": "total-blocking-time", "weight": 30},
                {"id": "long-tasks", "weight": 0}]},
            "seo": {"score": title_score, "auditRefs": [{"id": "document-title", "weight": 1}]},
            "best-practices": {"score": 1.0, "auditRefs": [{"id": "errors-in-console", "weight": 1}]},
        },
        "audits": {
            "render-blocking-insight": {"scoreDisplayMode": "metricSavings", "score": 0},
            "total-blocking-time": {"scoreDisplayMode": "numeric", "score": 0.5, "numericValue": tbt},
            "long-tasks": {"scoreDisplayMode": "informative", "score": 1},
            "document-title": {"scoreDisplayMode": "binary", "score": title_score},
            "errors-in-console": {"scoreDisplayMode": "binary", "score": console_score},
        },
    }


def wf_lhr(tbt=1200.0, title_score=0.0):
    return {
        "lighthouseVersion": "13.6.0-webfold",
        "categories": {
            "performance": {"score": 1.0, "auditRefs": [
                {"id": "render-blocking-insight", "weight": 0}, {"id": "total-blocking-time", "weight": 30},
                {"id": "long-tasks", "weight": 0}]},
            "seo": {"score": 0.6, "auditRefs": [{"id": "document-title", "weight": 1}]},
            # webfold could not compute the best-practices score: the category score is None.
            "best-practices": {"score": None, "auditRefs": [{"id": "errors-in-console", "weight": 1}]},
        },
        "audits": {
            "render-blocking-insight": {"scoreDisplayMode": "metricSavings", "score": 1.0},
            "total-blocking-time": {"scoreDisplayMode": "numeric", "score": 0.2, "numericValue": tbt,
                                    "modelled": True},
            "long-tasks": {"scoreDisplayMode": "notApplicable", "score": None},
            "document-title": {"scoreDisplayMode": "binary", "score": title_score},
            "errors-in-console": {"scoreDisplayMode": "error", "score": None,
                                  "errorMessage": "not gathered: ConsoleMessages: no line numbers"},
        },
    }


def run_record(tool, site, run, lhr):
    summary = adapters.lhr_summary(lhr)
    return {"tool": tool, "site": site, "run": run, "ok": True, "error": None,
            "wall_s": 1.0 + run, "cpu_s": 0.5, "peak_rss_mb": 50.0, "tree_peak_rss_mb": 60.0,
            "tree_cpu_s": 0.6, "tree_max_procs": 1,
            "categories": summary["categories"], "audits": summary["audits"],
            "audit_refs": summary["audit_refs"]}


def sample_results(extra_runs=()):
    """control: both tools; seo-title (expected document-title): lighthouse passes, webfold fails."""
    runs = []
    for r in (1, 2, 3):
        runs.append(run_record("lighthouse", "control", r, lh_lhr(tbt=800.0, title_score=1)))
        runs.append(run_record("webfold", "control", r, wf_lhr(tbt=1200.0, title_score=1.0)))
        runs.append(run_record("lighthouse", "seo-title", r, lh_lhr(tbt=900.0, title_score=1)))
        runs.append(run_record("webfold", "seo-title", r, wf_lhr(tbt=1000.0, title_score=0.0)))
    runs.extend(extra_runs)
    refs = adapters.lhr_summary(lh_lhr())["audit_refs"]
    return {
        "schema": 1,
        "meta": {"date_utc": "2026-01-01T00:00:00+00:00", "runs": 3, "form_factor": "mobile",
                 "tools": ["webfold", "lighthouse"], "machine": {"cpu_count": 4, "memory_gb": 8.0},
                 "load_average": {"start": "1 1 1", "end": "1 1 1"},
                 "lighthouse": {"version": "13.6.0", "chrome_path": "/x", "chrome_version": "v",
                                "chrome_flags": "--headless=new --no-sandbox"},
                 "webfold": {"binary": {"path": "/x/webfold", "profile": "debug", "sha256": "ab" * 32,
                                        "mtime_utc": "2026-01-01"}, "version": "sample"}},
        "ground_truth": {"sites": {
            "control": {"category": None, "expected_audit": None, "start_path": "/", "condition": "none",
                        "note": ""},
            "seo-title": {"category": "seo", "expected_audit": "document-title", "start_path": "/",
                          "condition": "no title", "note": ""},
        }},
        "audit_refs": {"lighthouse": refs, "webfold": refs},
        "runs": runs,
    }


def tree_snapshot(root: Path) -> dict:
    out = {}
    for p in sorted(root.rglob("*")):
        if p.is_file():
            out[str(p.relative_to(root))] = p.read_bytes()
    return out


class FixtureTests(unittest.TestCase):
    def test_generation_is_deterministic(self):
        with tempfile.TemporaryDirectory() as a, tempfile.TemporaryDirectory() as b:
            gen_fixtures.generate(Path(a) / "fx")
            gen_fixtures.generate(Path(b) / "fx")
            self.assertEqual(tree_snapshot(Path(a) / "fx"), tree_snapshot(Path(b) / "fx"))
            self.assertTrue(filecmp.cmp(Path(a) / "fx" / "ground_truth.json", Path(b) / "fx" / "ground_truth.json",
                                        shallow=False))

    def test_ground_truth_covers_every_fixture(self):
        with tempfile.TemporaryDirectory() as a:
            truth = gen_fixtures.generate(Path(a) / "fx")
            dirs = sorted(p.name for p in (Path(a) / "fx").iterdir() if p.is_dir())
            self.assertEqual(sorted(truth["sites"]), dirs)
            self.assertIn("control", truth["sites"])
            self.assertIsNone(truth["sites"]["control"]["expected_audit"])
            for site, info in truth["sites"].items():
                if site == "control":
                    continue
                self.assertIn(info["category"], {"performance", "accessibility", "best-practices", "seo"}, site)
                self.assertTrue(info["expected_audit"] is None or isinstance(info["expected_audit"], str), site)

    def test_expected_audits_are_the_planted_categories(self):
        truth = gen_fixtures.generate(Path(tempfile.mkdtemp()) / "fx")["sites"]
        counts = {}
        for info in truth.values():
            counts[info["category"]] = counts.get(info["category"], 0) + 1
        self.assertEqual(counts[None], 1)
        self.assertEqual(sum(counts.values()), len(truth))
        # Every planted category has at least one fixture.
        for cat in ("performance", "accessibility", "best-practices", "seo"):
            self.assertGreaterEqual(counts.get(cat, 0), 5, cat)

    def test_png_is_valid_and_sized(self):
        data = gen_fixtures.png_gray(3, 2, bytes(range(6)))
        self.assertEqual(data[:8], b"\x89PNG\r\n\x1a\n")
        self.assertEqual(data[12:16], b"IHDR")
        self.assertEqual(int.from_bytes(data[16:20], "big"), 3)
        self.assertEqual(int.from_bytes(data[20:24], "big"), 2)


class ScoringTests(unittest.TestCase):
    def test_summary_keeps_decided_fields_and_errors(self):
        s = adapters.lhr_summary(wf_lhr())
        self.assertEqual(s["audits"]["errors-in-console"]["error"],
                         "not gathered: ConsoleMessages: no line numbers")
        self.assertTrue(s["audits"]["total-blocking-time"]["modelled"])
        self.assertIsNone(s["categories"]["best-practices"])
        self.assertEqual(s["audit_refs"]["seo"], ["document-title"])

    def test_decided_and_verdict_collapse(self):
        runs = [run_record("webfold", "x", r, wf_lhr(title_score=v)) for r, v in ((1, 0.0), (2, 1.0), (3, 1.0))]
        v = analysis.verdict(runs, "document-title")
        self.assertTrue(v["decided"])
        self.assertEqual(v["score"], 1.0)          # median of 0, 1, 1
        self.assertFalse(v["fail"])
        self.assertEqual(v["fail_runs"], 1)
        # An errored audit is never decided.
        e = analysis.verdict(runs, "errors-in-console")
        self.assertFalse(e["decided"])
        self.assertIn("ConsoleMessages", e["error"])

    def test_fail_threshold_is_below_0_9(self):
        r = [run_record("lighthouse", "x", 1, lh_lhr(tbt=1))]
        r[0]["audits"]["total-blocking-time"]["score"] = 0.9
        self.assertFalse(analysis.verdict(r, "total-blocking-time")["fail"])
        r[0]["audits"]["total-blocking-time"]["score"] = 0.89
        self.assertTrue(analysis.verdict(r, "total-blocking-time")["fail"])

    def test_correlations(self):
        self.assertAlmostEqual(analysis.pearson([1, 2, 3, 4], [2, 4, 6, 8]), 1.0)
        self.assertAlmostEqual(analysis.pearson([1, 2, 3, 4], [4, 3, 2, 1]), -1.0)
        self.assertAlmostEqual(analysis.spearman([1, 2, 3, 4], [10, 100, 1000, 10000]), 1.0)
        self.assertIsNone(analysis.pearson([1, 2, 3], [5, 5, 5]))     # constant series
        self.assertIsNone(analysis.spearman([1, 2], [2, 1]))          # n < 3
        self.assertEqual(analysis._ranks([1, 1, 2]), [1.5, 1.5, 3.0])  # ties share the mean rank

    def test_median_and_rates(self):
        self.assertEqual(analysis.median([None, 1, 3, 2]), 2)
        self.assertIsNone(analysis.median([None]))
        self.assertEqual(analysis._rate(1, 4), 0.25)
        self.assertIsNone(analysis._rate(0, 0))

    def test_detection_recall_and_control_false_alarm(self):
        res = sample_results()
        det = analysis.analyze(res)["detection"]
        self.assertEqual(det["per_tool"]["webfold"]["detected"], 1)     # seo-title: webfold fails the title audit
        self.assertEqual(det["per_tool"]["lighthouse"]["detected"], 0)  # lighthouse passes it
        self.assertEqual(det["per_tool"]["webfold"]["recall"], 1.0)
        self.assertEqual(det["per_tool"]["lighthouse"]["by_category"]["seo"]["recall"], 0.0)
        fa = det["per_tool"]["lighthouse"]["control_false_alarms"]
        # Lighthouse fails render-blocking-insight (score 0) and TBT (0.5) on the control; webfold fails TBT (0.2).
        self.assertEqual([x["audit"] for x in fa], ["render-blocking-insight", "total-blocking-time"])
        self.assertEqual([x["audit"] for x in det["per_tool"]["webfold"]["control_false_alarms"]],
                         ["total-blocking-time"])

    def test_agreement_and_errored_audits(self):
        ag = analysis.analyze(sample_results())["agreement"]
        self.assertTrue(ag["available"])
        # Per site, both decided: render-blocking-insight, total-blocking-time, document-title. errors-in-console
        # is decided by lighthouse only; long-tasks is informative for lighthouse and notApplicable for webfold.
        self.assertEqual(ag["pairs"], 6)
        # Agree: TBT on both sites (both fail), document-title on control (both pass). Disagree: render-blocking
        # on both sites, document-title on seo-title.
        self.assertEqual(ag["agree"], 3)
        self.assertEqual(ag["share"], 0.5)
        top = {d["audit"]: d["disagreements"] for d in ag["top_disagreements"]}
        self.assertEqual(top["render-blocking-insight"], 2)
        self.assertEqual(top["document-title"], 1)
        # webfold errored on errors-in-console where lighthouse scored it: counted and its message listed.
        self.assertEqual(ag["unscored"]["webfold"]["unscored_where_other_scored"], 2)
        self.assertEqual(ag["webfold_error_messages"][0]["message"],
                         "not gathered: ConsoleMessages: no line numbers")
        self.assertEqual(ag["webfold_error_messages"][0]["audits"], ["errors-in-console"])

    def test_category_with_missing_webfold_score(self):
        cs = analysis.analyze(sample_results())["categories"]
        bp = cs["per_category"]["best-practices"]
        self.assertEqual(bp["sites_compared"], 0)
        self.assertEqual(bp["webfold_missing"], 2)
        self.assertIsNone(bp["mean_abs_diff"])
        perf = cs["per_category"]["performance"]
        self.assertEqual(perf["sites_compared"], 2)
        self.assertEqual(perf["mean_abs_diff"], 50.0)   # webfold 100 vs lighthouse 50 on both sites
        self.assertIsNone(perf["pearson"])              # constant on both sides: undefined

    def test_metrics_relative_and_modelled(self):
        ms = analysis.analyze(sample_results())["metrics"]["metrics"]
        tbt = ms["total-blocking-time"]
        self.assertEqual(tbt["sites_compared"], 2)
        self.assertEqual(tbt["median_abs_diff"], 250.0)     # |1200-800| and |1000-900|: median of 400, 100
        self.assertEqual(tbt["median_rel_diff"], round(((400 / 800) + (100 / 900)) / 2, 4))
        self.assertEqual(tbt["webfold_modelled_runs"], 6)
        self.assertIsNone(ms["cumulative-layout-shift"]["median_rel_diff"])  # no values present

    def test_zero_lighthouse_value_is_excluded_from_relative_difference(self):
        res = sample_results()
        for r in res["runs"]:
            if r["tool"] == "lighthouse" and r["site"] == "control":
                r["audits"]["total-blocking-time"]["value"] = 0
        tbt = analysis.analyze(res)["metrics"]["metrics"]["total-blocking-time"]
        self.assertEqual(tbt["rel_pairs"], 1)

    def test_speed_medians_and_pages_per_minute(self):
        sp = analysis.analyze(sample_results())["speed"]
        self.assertEqual(sp["lighthouse"]["median_wall_s"], 3.0)   # walls 2, 3, 4 seconds per site, 6 runs
        self.assertEqual(sp["lighthouse"]["pages_per_minute"], 20.0)

    def test_failed_run_is_counted_and_not_scored(self):
        bad = {"tool": "webfold", "site": "control", "run": 4, "ok": False, "error": "exit 2: boom",
               "timed_out": False, "wall_s": 0.1, "audits": {}, "categories": {}}
        res = sample_results(extra_runs=[bad])
        succ = analysis.analyze(res)["success"]["webfold"]
        self.assertEqual(succ["runs"], 7)
        self.assertEqual(succ["ok"], 6)
        self.assertEqual(succ["failures"][0]["error"], "exit 2: boom")


class ReportTests(unittest.TestCase):
    def test_report_renders_both_tools(self):
        text = analysis.render_report(sample_results())
        self.assertIn("## 2. Planted-condition detection", text)
        self.assertIn("Google Lighthouse", text)
        self.assertIn("webfold error messages", text)
        self.assertIn("Read this first", text)
        self.assertIn("Speed Index equals FCP", text)

    def test_report_renders_with_one_tool_absent(self):
        res = sample_results()
        res["runs"] = [r for r in res["runs"] if r["tool"] == "lighthouse"]
        res["meta"]["tools"] = ["lighthouse"]
        res["meta"].pop("webfold", None)
        text = analysis.render_report(res)
        self.assertIn("Tools run: Google Lighthouse", text)
        self.assertIn("Not available: both tools are needed.", text)
        self.assertNotIn("webfold error messages", text)
        self.assertIn("| Google Lighthouse | 6 | 6 | 100.0% |", text)

    def test_report_is_a_function_of_results_only(self):
        res = sample_results()
        first = analysis.render_report(res)
        second = analysis.render_report(copy.deepcopy(json.loads(json.dumps(res))))
        self.assertEqual(first, second)


class MeasureTests(unittest.TestCase):
    def test_descendants_walks_the_tree_by_parent(self):
        table = {1: {"ppid": 0, "ticks": 0, "rss_kb": 0}, 2: {"ppid": 1, "ticks": 0, "rss_kb": 0},
                 3: {"ppid": 2, "ticks": 0, "rss_kb": 0}, 4: {"ppid": 9, "ticks": 0, "rss_kb": 0}}
        self.assertEqual(sorted(measure._descendants(table, 2)), [2, 3])
        self.assertEqual(sorted(measure._descendants(table, 1)), [1, 2, 3])

    def test_proc_table_reads_this_process(self):
        import os
        table = measure._proc_table()
        self.assertIn(os.getpid(), table)
        self.assertGreater(table[os.getpid()]["rss_kb"], 0)


def mk_run(tool, site, audits, run=1, ok=True):
    """A successful (or failed) run record with the audits given as {id: rec} (rec keys: mode, score, ...)."""
    return {"tool": tool, "site": site, "run": run, "ok": ok, "error": None if ok else "boom",
            "categories": {}, "audits": audits}


WIDE_REFS = {"lighthouse": {"performance": ["a", "b", "c", "d", "e"]},
             "webfold": {"performance": ["a", "b", "c", "d", "e"]}}


class CoverageTests(unittest.TestCase):
    """Decided coverage: hand-written sample. Universe = pairs where Lighthouse scored or was notApplicable."""

    def sample(self):
        s = {"scored": {"mode": "binary", "score": 1}, "na": {"mode": "notApplicable", "score": None},
             "err": {"mode": "error", "score": None, "error": "x not gathered"}, "absent": None}
        runs = [
            # site s1: Lighthouse scores a, N/A b, errors c, manual d. webfold scores a, N/A b, scores c.
            mk_run("lighthouse", "s1", {"a": s["scored"], "b": s["na"], "c": s["err"], "d": {"mode": "manual"}}),
            mk_run("webfold", "s1", {"a": s["scored"], "b": s["na"], "c": s["scored"], "d": {"mode": "manual"}}),
            # site s2: Lighthouse scores a and e. webfold errors on a (message "x") and lacks e.
            mk_run("lighthouse", "s2", {"a": s["scored"], "e": s["scored"]}),
            mk_run("webfold", "s2", {"a": s["err"]}),
        ]
        return {"schema": 1, "meta": {"tools": ["webfold", "lighthouse"]}, "ground_truth": {"sites": {}},
                "audit_refs": WIDE_REFS, "runs": runs}

    def test_share_and_universe(self):
        cov = analysis.decided_coverage_section(self.sample(), ["webfold", "lighthouse"])
        # Universe: s1 a, b (Lighthouse scored or N/A; c is an error and d manual, so both are out); s2 a, e.
        self.assertEqual(cov["pairs"], 4)
        # Covered by webfold: s1 a (scored), s1 b (N/A). s2 a is an error and s2 e is absent.
        self.assertEqual(cov["covered"], 2)
        self.assertEqual(cov["share"], 0.5)
        self.assertEqual(cov["by_category"]["performance"], {"pairs": 4, "covered": 2, "share": 0.5})

    def test_audits_below_full_list_webfold_reasons_and_messages(self):
        cov = analysis.decided_coverage_section(self.sample(), ["webfold", "lighthouse"])
        below = {d["audit"]: d for d in cov["below_full"]}
        self.assertEqual(set(below), {"a", "e"})
        self.assertEqual(below["a"]["covered"], 1)
        self.assertEqual(below["a"]["webfold_not_covered"], {"error": 1})
        self.assertEqual(below["a"]["webfold_error"], "x not gathered")
        self.assertEqual(below["e"]["webfold_not_covered"], {"absent": 1})
        self.assertIsNone(below["e"]["webfold_error"])

    def test_a_site_without_successful_webfold_run_is_not_covered(self):
        res = self.sample()
        res["runs"] = [r for r in res["runs"] if not (r["tool"] == "webfold" and r["site"] == "s2")] + [
            mk_run("webfold", "s2", {}, ok=False)]
        cov = analysis.decided_coverage_section(res, ["webfold", "lighthouse"])
        self.assertEqual(cov["covered"], 2)
        self.assertEqual({d["audit"]: d["webfold_not_covered"] for d in cov["below_full"]}["e"], {"no-run": 1})

    def test_needs_both_tools(self):
        self.assertEqual(analysis.decided_coverage_section(self.sample(), ["webfold"]), {"available": False})


class OutcomeSplitTests(unittest.TestCase):
    def test_split_cells_and_agreement_on_pairs_with_a_failure(self):
        rows = [dict(webfold_fail=wf, lighthouse_fail=lh, category="performance")
                for wf, lh in [(False, False), (True, True), (True, False), (False, True),
                               (False, False), (True, True), (True, False)]]
        o = analysis.outcome_split(rows)
        self.assertEqual(o["both_pass"], 2)
        self.assertEqual(o["both_fail"], 2)
        self.assertEqual(o["webfold_only_fail"], 2)
        self.assertEqual(o["lighthouse_only_fail"], 1)
        self.assertEqual(o["any_fail_pairs"], 5)
        self.assertEqual(o["agreement_any_fail"], 0.4)        # 2 of 5 pairs with a failure
        self.assertEqual(o["agreement_all"], round(4 / 7, 4))  # 4 of 7, pass/pass included

    def test_no_failures_gives_no_agreement_on_failing_pairs(self):
        o = analysis.outcome_split([dict(webfold_fail=False, lighthouse_fail=False)] * 3)
        self.assertEqual(o["any_fail_pairs"], 0)
        self.assertIsNone(o["agreement_any_fail"])
        self.assertEqual(o["agreement_all"], 1.0)

    def test_cells_sum_to_the_agreement_section_pairs(self):
        res = sample_results()
        split = analysis.outcome_split_section(res, ["webfold", "lighthouse"])["overall"]
        ag = analysis.analyze(res)["agreement"]
        self.assertEqual(split["pairs"], ag["pairs"])
        self.assertEqual(split["both_pass"] + split["both_fail"], ag["agree"])
        self.assertEqual(split["pairs"], split["both_pass"] + split["both_fail"]
                         + split["webfold_only_fail"] + split["lighthouse_only_fail"])


class MetricQualityTests(unittest.TestCase):
    def sample(self):
        res = sample_results()
        res["ground_truth"]["sites"]["control"]["group"] = "heavy"
        res["ground_truth"]["sites"]["seo-title"]["group"] = "heavy"
        return res

    def test_side_by_side_values_and_medians(self):
        mq = analysis.metric_quality_section(self.sample(), ["webfold", "lighthouse"])
        self.assertEqual(mq["sites"], ["control", "seo-title"])
        tbt = mq["metrics"]["total-blocking-time"]
        # control: webfold 1200 vs Lighthouse 800; seo-title: 1000 vs 900.
        self.assertEqual([(r["site"], r["webfold"], r["lighthouse"]) for r in tbt["rows"]],
                         [("control", 1200.0, 800.0), ("seo-title", 1000.0, 900.0)])
        self.assertEqual(tbt["median_abs_diff"], 250.0)        # median of 400 and 100
        self.assertEqual(tbt["median_rel_diff"], round((0.5 + 100 / 900) / 2, 4))
        self.assertIsNone(tbt["spearman"])                      # two sites: undefined
        self.assertEqual(tbt["distinct_webfold_group"], 2)
        self.assertEqual(tbt["distinct_webfold_all"], 2)

    def test_distinct_counts_show_a_constant_model(self):
        res = self.sample()
        for r in res["runs"]:
            if r["tool"] == "webfold" and "total-blocking-time" in r["audits"]:
                r["audits"]["total-blocking-time"]["value"] = 1000.0   # the same value on every site
        tbt = analysis.metric_quality_section(res, ["webfold", "lighthouse"])["metrics"]["total-blocking-time"]
        self.assertEqual(tbt["distinct_webfold_group"], 1)

    def test_group_must_exist_and_one_tool_gives_no_section(self):
        mq = analysis.metric_quality_section(sample_results(), ["webfold", "lighthouse"], group="heavy")
        self.assertEqual(mq["sites"], [])
        self.assertEqual(mq["metrics"]["total-blocking-time"]["sites_compared"], 0)
        self.assertIsNone(mq["metrics"]["total-blocking-time"]["median_abs_diff"])
        self.assertEqual(analysis.metric_quality_section(self.sample(), ["lighthouse"]), {"available": False})


class StabilityTests(unittest.TestCase):
    def test_cv_definition(self):
        self.assertAlmostEqual(analysis._cv([100.0, 200.0, 300.0]), 0.5)   # sample sd 100 over mean 200
        self.assertIsNone(analysis._cv([0.0, 0.0, 0.0]))                  # mean 0: no CV
        self.assertIsNone(analysis._cv([5.0]))                             # one run: no CV

    def test_outcome_flips_and_cv_per_metric(self):
        def tbt_run(run, score, value):
            return mk_run("webfold", "x", {"total-blocking-time": {"mode": "numeric", "score": score,
                                                                   "value": value}}, run=run)
        res = {"schema": 1, "meta": {}, "ground_truth": {"sites": {}}, "audit_refs": WIDE_REFS, "runs": [
            # site x: fail, pass, fail (unstable); values 100, 200, 300 (CV 0.5)
            tbt_run(1, 0.5, 100.0), tbt_run(2, 0.95, 200.0), tbt_run(3, 0.5, 300.0),
        ] + [dict(mk_run("webfold", "y", {"total-blocking-time": {"mode": "numeric", "score": 0.5,
                                                                  "value": 0.0}}, run=r))
             for r in (1, 2, 3)]}
        st = analysis.stability_section(res, ["webfold"])["per_tool"]["webfold"]
        self.assertEqual(st["audits_checked_pairs"], 2)
        self.assertEqual(st["audit_outcomes_unstable"], 1)
        self.assertEqual(st["unstable_audits"][0]["audit"], "total-blocking-time")
        cv = st["metric_cv"]["total-blocking-time"]
        self.assertEqual(cv["sites_used"], 1)          # site x only: site y has mean 0
        self.assertEqual(cv["sites_excluded_mean_zero"], 1)
        self.assertAlmostEqual(cv["median_cv"], 0.5)

    def test_single_decided_run_is_not_checked(self):
        res = {"schema": 1, "meta": {}, "ground_truth": {"sites": {}}, "audit_refs": WIDE_REFS, "runs": [
            mk_run("webfold", "z", {"a": {"mode": "binary", "score": 0}}, run=1),
            mk_run("webfold", "z", {"a": {"mode": "error", "score": None}}, run=2)]}
        st = analysis.stability_section(res, ["webfold"])["per_tool"]["webfold"]
        self.assertEqual(st["audits_checked_pairs"], 0)


class HeavyFixtureTests(unittest.TestCase):
    def test_heavy_sites_and_groups(self):
        truth = gen_fixtures.generate(Path(tempfile.mkdtemp()) / "fx")["sites"]
        heavy = [s for s, i in truth.items() if i["group"] == "heavy"]
        self.assertEqual(len(heavy), 17)
        self.assertEqual(truth["heavy-optimised"]["group"], "optimised")
        for s in heavy + ["heavy-optimised"]:
            info = truth[s]
            if info["negative"]:
                self.assertIsNone(info["expected_audit"], s)
                self.assertEqual(info["expected_audits"], [], s)
            else:
                self.assertIn(info["expected_audit"], info["expected_audits"], s)
        self.assertEqual(truth["heavy-everything"]["expected_audit"], "render-blocking-insight")
        self.assertTrue(truth["heavy-font-swap"]["negative"])
        self.assertTrue(truth["heavy-cache-long"]["negative"])
        self.assertTrue(truth["heavy-optimised"]["negative"])

    def test_planted_sizes_and_structure(self):
        with tempfile.TemporaryDirectory() as a:
            gen_fixtures.generate(Path(a) / "fx")
            fx = Path(a) / "fx"
            self.assertGreaterEqual(len((fx / "heavy-large-script" / "bundle.js").read_bytes()), 1_000_000)
            self.assertEqual(len(list((fx / "heavy-many-images").glob("img-*.png"))), 40)
            html = (fx / "heavy-uncompressed-text" / "index.html").read_bytes()
            self.assertGreaterEqual(len(html), 300_000)
            self.assertGreaterEqual(len((fx / "heavy-uncompressed-text" / "styles.css").read_bytes()), 200_000)
            self.assertIn(b"__ORIGIN2__", (fx / "heavy-second-origin" / "index.html").read_bytes())
            self.assertTrue((fx / "heavy-second-origin" / "third-party" / "lib.js").exists())
            self.assertEqual(json.loads((fx / "heavy-slow-document" / "_delays.json").read_text()), {"/": 800})
            self.assertEqual(json.loads((fx / "heavy-slow-stylesheet" / "_delays.json").read_text()),
                             {"/slow.css": 600})
            self.assertEqual(json.loads((fx / "heavy-redirect-chain" / "_delays.json").read_text()),
                             {"/hop1": 150, "/hop2": 150, "/hop3": 150})
            self.assertFalse((fx / "heavy-cache-none" / "_headers.json").exists())
            self.assertIn("max-age", (fx / "heavy-cache-long" / "_headers.json").read_text())
            self.assertEqual(json.loads((fx / "heavy-uncompressed-text" / "_options.json").read_text()),
                             {"gzip": False})
            body = (fx / "heavy-dom" / "index.html").read_text(encoding="utf-8")
            self.assertEqual(body.count("<span>Item "), 94)
            self.assertEqual(body.count("<div"), 94 * 31)

    def test_second_origin_and_fonts_are_real(self):
        with tempfile.TemporaryDirectory() as a:
            gen_fixtures.generate(Path(a) / "fx")
            for site in ("heavy-font-no-swap", "heavy-font-swap"):
                for name in ("font-a.ttf", "font-b.ttf"):
                    data = (Path(a) / "fx" / site / name).read_bytes()
                    self.assertEqual(data[:4], b"\x00\x01\x00\x00", (site, name))   # TrueType magic
            head = (Path(a) / "fx" / "heavy-font-swap" / "index.html").read_text(encoding="utf-8")
            self.assertIn("font-display:swap", head)
            noswap = (Path(a) / "fx" / "heavy-font-no-swap" / "index.html").read_text(encoding="utf-8")
            self.assertNotIn("font-display", noswap)


class ServerTests(unittest.TestCase):
    """The site server (fixture_server.py) on loopback: origins, delays, gzip opt-out."""

    def test_origin_substitution_and_uncompressed_opt_out(self):
        import gzip as gz
        import urllib.request
        import fixture_server
        fixtures = BENCH_DIR / "fixtures"
        if not (fixtures / "heavy-second-origin").exists():
            self.skipTest("fixtures not generated")
        with fixture_server.serve_site(fixtures / "heavy-second-origin") as srv:
            req = urllib.request.Request(srv.base + "/", headers={"Accept-Encoding": "gzip"})
            with urllib.request.urlopen(req) as r:
                body = r.read()
                if r.headers.get("Content-Encoding") == "gzip":
                    body = gz.decompress(body)
            self.assertNotIn(b"__ORIGIN2__", body)
            self.assertIn(srv.origin2.encode(), body)
            self.assertIsNotNone(srv.origin2)
            self.assertNotEqual(srv.origin2, srv.base)
        with fixture_server.serve_site(fixtures / "heavy-uncompressed-text") as srv:
            req = urllib.request.Request(srv.base + "/styles.css", headers={"Accept-Encoding": "gzip"})
            with urllib.request.urlopen(req) as r:
                self.assertIsNone(r.headers.get("Content-Encoding"))
                self.assertGreaterEqual(len(r.read()), 200_000)
        with fixture_server.serve_site(fixtures / "control") as srv:
            req = urllib.request.Request(srv.base + "/", headers={"Accept-Encoding": "gzip"})
            with urllib.request.urlopen(req) as r:
                self.assertEqual(r.headers.get("Content-Encoding"), "gzip")   # unchanged default
                self.assertTrue(gz.decompress(r.read()).startswith(b"<!DOCTYPE html>"))

class ChromePathTests(unittest.TestCase):
    """The browser the bench measures is `CHROME_PATH` first, then the Playwright image's layout."""

    def setUp(self):
        self._old = os.environ.get("CHROME_PATH")

    def tearDown(self):
        if self._old is None:
            os.environ.pop("CHROME_PATH", None)
        else:
            os.environ["CHROME_PATH"] = self._old

    def test_chrome_path_env_is_used(self):
        with tempfile.TemporaryDirectory() as tmp:
            fake = Path(tmp) / "chrome"
            fake.write_text("#!/bin/sh\nexit 0\n", encoding="utf-8")
            fake.chmod(0o755)
            os.environ["CHROME_PATH"] = str(fake)
            self.assertEqual(adapters.chrome_path(), str(fake))

    def test_a_non_executable_chrome_path_is_not_used(self):
        # Negative control for the line above: drop the os.access check and this test passes the
        # non-executable file back, which Lighthouse then fails to launch.
        with tempfile.TemporaryDirectory() as tmp:
            fake = Path(tmp) / "chrome"
            fake.write_text("", encoding="utf-8")
            fake.chmod(0o644)
            os.environ["CHROME_PATH"] = str(fake)
            try:
                got = adapters.chrome_path()
            except RuntimeError:
                return  # no browser anywhere on this machine: the fallbacks are the only candidates
            self.assertNotEqual(got, str(fake))


if __name__ == "__main__":
    unittest.main()
