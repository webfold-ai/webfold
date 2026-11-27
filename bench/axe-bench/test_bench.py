"""Unit tests for the axe-core benchmark. Run with: python3 -m unittest -v (standard library only).

The tests cover the fixture set (it must cover every rule axe-core ships and every fixture must
break the rule it was built for), the adapters (one verdict per rule, from both tools), the
scoring (the three outcomes) and the report (rendered from the results alone).
"""
from __future__ import annotations

import copy
import gzip
import json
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

# The rules axe-core 4.14.0 ships. The bench must cover all of them.
AXE_RULES_4_14_0 = [
    "accesskeys", "area-alt", "aria-allowed-attr", "aria-allowed-role", "aria-braille-equivalent",
    "aria-command-name", "aria-conditional-attr", "aria-deprecated-role", "aria-dialog-name",
    "aria-hidden-body", "aria-hidden-focus", "aria-input-field-name", "aria-meter-name",
    "aria-progressbar-name", "aria-prohibited-attr", "aria-required-attr",
    "aria-required-children", "aria-required-parent", "aria-roledescription", "aria-roles",
    "aria-tab-name", "aria-text", "aria-toggle-field-name", "aria-tooltip-name",
    "aria-treeitem-name", "aria-valid-attr-value", "aria-valid-attr", "audio-caption",
    "autocomplete-valid", "avoid-inline-spacing", "blink", "button-name", "bypass",
    "color-contrast-enhanced", "color-contrast", "css-orientation-lock", "definition-list",
    "dlitem", "document-title", "duplicate-id-active", "duplicate-id-aria", "duplicate-id",
    "empty-heading", "empty-table-header", "focus-order-semantics", "form-field-multiple-labels",
    "frame-focusable-content", "frame-tested", "frame-title-unique", "frame-title", "heading-order",
    "hidden-content", "html-has-lang", "html-lang-valid", "html-xml-lang-mismatch",
    "identical-links-same-purpose", "image-alt", "image-redundant-alt", "input-button-name",
    "input-image-alt", "label-content-name-mismatch", "label-title-only", "label",
    "landmark-banner-is-top-level", "landmark-complementary-is-top-level",
    "landmark-contentinfo-is-top-level", "landmark-main-is-top-level",
    "landmark-no-duplicate-banner", "landmark-no-duplicate-contentinfo",
    "landmark-no-duplicate-main", "landmark-one-main", "landmark-unique", "link-in-text-block",
    "link-name", "list", "listitem", "marquee", "meta-refresh-no-exceptions", "meta-refresh",
    "meta-viewport-large", "meta-viewport", "nested-interactive", "no-autoplay-audio", "object-alt",
    "p-as-heading", "page-has-heading-one", "presentation-role-conflict", "region", "role-img-alt",
    "scope-attr-valid", "scrollable-region-focusable", "select-name", "server-side-image-map",
    "skip-link", "summary-name", "svg-img-alt", "tabindex", "table-duplicate-name",
    "table-fake-caption", "target-size", "td-has-header", "td-headers-attr", "th-has-data-cells",
    "valid-lang", "video-caption",
]


def tree_snapshot(root: Path) -> dict:
    out = {}
    for path in sorted(root.rglob("*")):
        if path.is_file():
            out[str(path.relative_to(root))] = path.read_bytes()
    return out


class FixtureTests(unittest.TestCase):
    """The fixture set: one page per rule, built to break that rule."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name) / "fixtures"
        self.truth = gen_fixtures.generate(self.root)

    def tearDown(self):
        self.tmp.cleanup()

    def test_generation_is_deterministic(self):
        with tempfile.TemporaryDirectory() as other:
            second = Path(other) / "fixtures"
            gen_fixtures.generate(second)
            self.assertEqual(tree_snapshot(self.root), tree_snapshot(second))

    def test_the_fixture_set_covers_every_axe_rule(self):
        self.assertEqual(len(AXE_RULES_4_14_0), 105)
        self.assertEqual(sorted(gen_fixtures.EXPECTED_RULES), sorted(AXE_RULES_4_14_0))
        self.assertEqual(sorted(self.truth["rules"]), sorted(AXE_RULES_4_14_0))
        self.assertEqual(self.truth["rule_count"], 105)

    def test_every_rule_has_a_page_and_a_passing_page(self):
        for rule, info in self.truth["rules"].items():
            self.assertTrue((self.root / info["fixture"] / "index.html").is_file(), rule)
            self.assertTrue((self.root / info["pass_fixture"] / "index.html").is_file(), rule)

    def test_the_ground_truth_names_every_page(self):
        pages = sorted(p.name for p in self.root.iterdir() if p.is_dir())
        self.assertEqual(sorted(self.truth["sites"]), pages)
        self.assertEqual(len(pages), 210)

    def test_the_expected_verdicts_are_ones_axe_core_can_produce(self):
        for rule, info in self.truth["rules"].items():
            self.assertIn(info["expected"], ("violation", "incomplete", "not-applicable"), rule)

    def test_the_pages_are_well_formed(self):
        for rule, info in self.truth["rules"].items():
            for name in (info["fixture"], info["pass_fixture"]):
                html = (self.root / name / "index.html").read_text(encoding="utf-8")
                self.assertIn("<html", html, name)
                self.assertIn("</html>", html, name)
                self.assertIn("<body", html, name)

    def test_the_media_fixture_carries_a_wave_file(self):
        data = (self.root / "no-autoplay-audio" / "tone.wav").read_bytes()
        self.assertEqual(data[:4], b"RIFF")
        self.assertEqual(data[8:12], b"WAVE")

    def test_the_frame_fixtures_carry_their_frame(self):
        for rule in ("frame-title", "frame-title-unique", "frame-tested", "frame-focusable-content"):
            self.assertTrue((self.root / rule / "frame.html").is_file(), rule)


class AdapterTests(unittest.TestCase):
    """The two adapters: one verdict per rule, from each tool's own output."""

    def test_axe_summary_prefers_the_failing_verdict(self):
        # axe-core puts a rule in every group where it has nodes: one failing node and one
        # passing node put the rule in both `violations` and `passes`.
        payload = {"results": [{"name": "page", "violations": [{"id": "image-alt", "nodes": 2}],
                                "incomplete": [], "passes": [{"id": "image-alt", "nodes": 1},
                                                             {"id": "button-name", "nodes": 1}],
                                "inapplicable": [{"id": "region", "nodes": 0}]}]}
        summary = adapters.axe_summary(payload)
        self.assertEqual(summary["page"]["image-alt"]["verdict"], "violation")
        self.assertEqual(summary["page"]["image-alt"]["nodes"], 2)
        self.assertEqual(summary["page"]["button-name"]["verdict"], "pass")
        self.assertEqual(summary["page"]["region"]["verdict"], "not-applicable")

    def test_webfold_summary_reads_the_artifact(self):
        payload = {
            "version": "webfold-axe/1",
            "violations": [{"id": "image-alt", "nodes": [{"selector": "img"}]}],
            "incomplete": [{"id": "target-size", "nodes": [{"explanation": "no layout, so no boxes"}]}],
            "passes": ["button-name"],
            "not_applicable": ["region"],
        }
        summary = adapters.webfold_summary(payload)
        self.assertEqual(summary["image-alt"], {"verdict": "violation", "nodes": 1})
        self.assertEqual(summary["target-size"]["verdict"], "incomplete")
        self.assertEqual(summary["target-size"]["reason"], "no layout, so no boxes")
        self.assertEqual(summary["button-name"]["verdict"], "pass")
        self.assertEqual(summary["region"]["verdict"], "not-applicable")

    def test_the_verdict_vocabulary_is_the_same_for_both_tools(self):
        self.assertEqual(adapters.VERDICTS,
                         ("violation", "incomplete", "pass", "not-applicable", "not-run"))


class ScoringTests(unittest.TestCase):
    """The three outcomes: agreed, incomplete by design, disagreed."""

    def test_harm_class_separates_a_wrong_verdict_from_a_label(self):
        # A wrong verdict is worse than no verdict, so the report counts it apart from label noise.
        self.assertEqual(analysis.harm_class("violation", "violation"), "none")
        # webfold reports a defect axe-core does not: a false positive.
        self.assertEqual(analysis.harm_class("pass", "violation"), "false-positive")
        self.assertEqual(analysis.harm_class("not-applicable", "violation"), "false-positive")
        # axe-core fails (or leaves for review) and webfold does not: a false negative.
        self.assertEqual(analysis.harm_class("violation", "pass"), "false-negative")
        self.assertEqual(analysis.harm_class("violation", "not-applicable"), "false-negative")
        self.assertEqual(analysis.harm_class("incomplete", "pass"), "false-negative")
        # webfold declined: no claim either way.
        self.assertEqual(analysis.harm_class("violation", "incomplete"), "declined")
        self.assertEqual(analysis.harm_class("pass", "incomplete"), "declined")
        # both say the page does not break the rule.
        self.assertEqual(analysis.harm_class("pass", "not-applicable"), "label-only")
        self.assertEqual(analysis.harm_class("not-applicable", "pass"), "label-only")

    def test_the_same_verdict_agrees(self):
        self.assertEqual(analysis.outcome({"verdict": "violation"}, {"verdict": "violation"}), "agree")
        self.assertEqual(analysis.outcome({"verdict": "pass"}, {"verdict": "pass"}), "agree")

    def test_webfold_incomplete_where_axe_fails_is_incomplete_by_design(self):
        self.assertEqual(analysis.outcome({"verdict": "violation"}, {"verdict": "incomplete"}),
                         "incomplete-by-design")
        # Both tools undecided is agreement, not the honesty path.
        self.assertEqual(analysis.outcome({"verdict": "incomplete"}, {"verdict": "incomplete"}),
                         "agree")

    def test_anything_else_is_a_disagreement(self):
        self.assertEqual(analysis.outcome({"verdict": "violation"}, {"verdict": "pass"}), "disagree")
        self.assertEqual(analysis.outcome({"verdict": "pass"}, {"verdict": "violation"}), "disagree")
        self.assertEqual(analysis.outcome({"verdict": "not-applicable"}, {"verdict": "pass"}),
                         "disagree")

    def test_webfold_never_fails_by_saying_incomplete(self):
        # webfold says "I cannot decide": that explains the difference, so it is the honesty
        # path, whatever axe-core said.
        for axe_verdict in ("violation", "pass", "not-applicable"):
            self.assertEqual(analysis.outcome({"verdict": axe_verdict}, {"verdict": "incomplete"}),
                             "incomplete-by-design", axe_verdict)

    def test_the_disagreement_families_name_the_difference(self):
        self.assertIn("did not detect",
                      analysis.disagreement_family({"verdict": "violation"}, {"verdict": "pass"}))
        self.assertIn("did not select",
                      analysis.disagreement_family({"verdict": "violation"},
                                                  {"verdict": "not-applicable"}))
        self.assertIn("stricter",
                      analysis.disagreement_family({"verdict": "incomplete"},
                                                  {"verdict": "violation"}))

    def test_a_rule_one_tool_did_not_report_is_not_compared(self):
        # axe-core did not report the rule: there is nothing to compare.
        self.assertEqual(analysis.outcome(None, {"verdict": "violation"}), "not-compared")
        self.assertEqual(analysis.outcome(None, None), "not-compared")
        # axe-core decided the rule and webfold did not report it: a real difference.
        self.assertEqual(analysis.outcome({"verdict": "violation"}, None), "disagree")

    def test_a_fixture_that_did_not_break_its_rule_is_a_broken_fixture(self):
        self.assertTrue(analysis.fixture_broken("violation", {"verdict": "violation"}))
        self.assertFalse(analysis.fixture_broken("violation", {"verdict": "pass"}))
        self.assertTrue(analysis.fixture_broken("incomplete", {"verdict": "incomplete"}))
        self.assertFalse(analysis.fixture_broken("incomplete", {"verdict": "violation"}))
        self.assertTrue(analysis.fixture_broken("not-applicable", {"verdict": "not-applicable"}))

    def test_compare_pages_names_the_rule_and_the_reason(self):
        rows = analysis.compare_pages({"image-alt": {"verdict": "violation", "nodes": 1}},
                                       {"image-alt": {"verdict": "incomplete", "nodes": 1,
                                                      "reason": "no layout"}},
                                       ["image-alt"])
        self.assertEqual(rows[0]["rule"], "image-alt")
        self.assertEqual(rows[0]["outcome"], "incomplete-by-design")
        self.assertEqual(rows[0]["reason"], "no layout")


def sample_results():
    """A results dict with three rules: one agreed, one incomplete by design, one disagreed."""
    truth = {
        "axe_version": "4.14.0",
        "rule_count": 3,
        "rules": {
            "image-alt": {"rule": "image-alt", "fixture": "image-alt", "pass_fixture": "image-alt-pass",
                          "expected": "violation", "note": "an image with no alt"},
            "target-size": {"rule": "target-size", "fixture": "target-size",
                            "pass_fixture": "target-size-pass", "expected": "violation",
                            "note": "a small touch target"},
            "button-name": {"rule": "button-name", "fixture": "button-name",
                            "pass_fixture": "button-name-pass", "expected": "violation",
                            "note": "a button with no text"},
        },
        "sites": {},
    }
    pages = {
        "image-alt": {
            "axe_all": {"image-alt": {"verdict": "violation", "nodes": 1}},
            "webfold_all": {"image-alt": {"verdict": "violation", "nodes": 1}},
        },
        "target-size": {
            "axe_all": {"target-size": {"verdict": "violation", "nodes": 1}},
            "webfold_all": {"target-size": {"verdict": "incomplete", "nodes": 1,
                                            "reason": "no layout, so no target boxes"}},
        },
        "button-name": {
            "axe_all": {"button-name": {"verdict": "violation", "nodes": 1}},
            "webfold_all": {"button-name": {"verdict": "pass", "nodes": 0}},
        },
    }
    return {
        "schema": 1,
        "meta": {"date_utc": "2026-01-01T00:00:00+00:00", "axe_version": "4.14.0",
                 "axe": {"version": "4.14.0", "chrome": "/usr/bin/chromium"},
                 "webfold": {"binary": {"path": "/x/axe_dump", "profile": "release", "sha256": "ab" * 32}}},
        "ground_truth": truth,
        "pages": pages,
        "runs": [],
    }


class AnalysisTests(unittest.TestCase):
    def test_the_counts_split_the_three_outcomes(self):
        result = analysis.analyze(sample_results())
        self.assertEqual(result["rule_count"], 3)
        self.assertEqual(result["counts"], {"agree": 1, "incomplete-by-design": 1, "disagree": 1})

    def test_the_matrix_counts_every_rule_on_every_page(self):
        result = analysis.analyze(sample_results())
        self.assertEqual(result["matrix"]["pairs"], 9)
        # Three pages, three rules each. Only the rule of the page is reported by the tools.
        self.assertEqual(result["matrix"]["agree"], 1)
        self.assertEqual(result["matrix"]["incomplete-by-design"], 1)
        self.assertEqual(result["matrix"]["disagree"], 1)
        self.assertEqual(result["matrix"]["not-compared"], 6)
        self.assertEqual(result["matrix"]["disagreements"][0]["rule"], "button-name")

    def test_the_report_is_a_function_of_the_results_only(self):
        first = analysis.render_report(sample_results())
        second = analysis.render_report(copy.deepcopy(json.loads(json.dumps(sample_results()))))
        self.assertEqual(first, second)

    def test_the_report_names_the_counts_and_the_reasons(self):
        text = analysis.render_report(sample_results())
        self.assertIn("| Agreed | 1 |", text)
        self.assertIn("| Incomplete by design", text)
        self.assertIn("| Disagreed | 1 |", text)
        self.assertIn("no layout, so no target boxes", text)
        self.assertIn("`image-alt`", text)
        self.assertIn("## 4. The rules webfold could not decide", text)
        self.assertIn("## 5. The disagreements", text)


class ResultsFileTests(unittest.TestCase):
    """The committed results file: gzipped JSON, and the report rendered from it."""

    def test_the_results_file_is_readable_and_holds_the_pages(self):
        paths = sorted((BENCH_DIR / "results").glob("*/results.json.gz"))
        if not paths:
            self.skipTest("no committed results yet")
        path = paths[-1]
        with gzip.open(path, "rt", encoding="utf-8") as handle:
            results = json.load(handle)
        self.assertEqual(results["schema"], 1)
        self.assertIn("pages", results)
        self.assertEqual(results["ground_truth"]["rule_count"], 105)
        self.assertEqual(len(results["pages"]), 210)

    def test_the_committed_report_is_the_results_rendered_again(self):
        paths = sorted((BENCH_DIR / "results").glob("*/results.json.gz"))
        if not paths:
            self.skipTest("no committed results yet")
        directory = paths[-1].parent
        report = directory / "report.md"
        if not report.exists():
            self.skipTest("no committed report yet")
        with gzip.open(paths[-1], "rt", encoding="utf-8") as handle:
            results = json.load(handle)
        self.assertEqual(report.read_text(encoding="utf-8"), analysis.render_report(results))


if __name__ == "__main__":
    unittest.main()
