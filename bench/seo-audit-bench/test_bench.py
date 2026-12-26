#!/usr/bin/env python3
"""Unit tests for the SEO audit benchmark harness. Run with: python3 -m unittest -v"""
from __future__ import annotations

import copy
import json
import re
import shutil
import ssl
import sys
import tempfile
import unittest
import urllib.error
import urllib.request
from datetime import datetime, timedelta, timezone
from pathlib import Path

BENCH = Path(__file__).resolve().parent
sys.path.insert(0, str(BENCH))

import gen_fixtures  # noqa: E402
import mapping  # noqa: E402
import scoring  # noqa: E402
import audit_h2h  # noqa: E402
from serve import FixtureServer, ensure_cert  # noqa: E402
from tools import isagentready, seomator, squirrel, webfold  # noqa: E402

CATALOGUE = json.loads((BENCH / "defects.json").read_text(encoding="utf-8"))
DEFECTS = {d["id"]: d for d in CATALOGUE["defects"]}


def _fixture_ssl_context() -> ssl.SSLContext:
    cert, _ = ensure_cert()
    return ssl.create_default_context(cafile=str(cert))


def _get(url: str, ctx: ssl.SSLContext):
    try:
        resp = urllib.request.urlopen(url, context=ctx, timeout=10)
        return resp.status, dict(resp.headers), resp.read()
    except urllib.error.HTTPError as exc:
        return exc.code, dict(exc.headers), exc.read()


class CatalogueTests(unittest.TestCase):
    def test_size_and_families(self):
        page = [d for d in CATALOGUE["defects"] if d["scope"] == "page"]
        site = [d for d in CATALOGUE["defects"] if d["scope"] == "site"]
        self.assertGreaterEqual(len(page), 80, "at least 80 page-scope defects")
        self.assertGreaterEqual(len(site), 10, "at least 10 site-scope defects")
        families = {"a11y", "content", "crawl", "geo", "links", "perf", "schema", "security"}
        self.assertTrue(families <= {d["family"] for d in page}, "page defects cover all eight families")

    def test_ids_unique_and_incumbents_exist(self):
        ids = [d["id"] for d in CATALOGUE["defects"]]
        self.assertEqual(len(ids), len(set(ids)), "defect ids are unique")
        known = mapping.load_incumbent_ids()
        for d in CATALOGUE["defects"]:
            # a class no incumbent rule detected on its fixture carries no id, and must say so
            self.assertTrue(d["incumbent_ids"] or d.get("mapping_notes"),
                            f"{d['id']} has incumbent ids or a mapping note recording why none")
            for inc in d["incumbent_ids"]:
                self.assertIn(inc, known, f"{d['id']}: {inc} is not in bench/docs/seo/incumbents")


class GeneratorTests(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="seo-bench-test-"))

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def _small_catalogue(self):
        picked = [copy.deepcopy(DEFECTS[i]) for i in ("title-missing", "h1-duplicate", "canonical-missing")]
        site = [copy.deepcopy(DEFECTS["soft-404"])]
        return {"defects": picked + site}

    def test_control_and_defect_pages_and_ground_truth(self):
        out = self.tmp / "pages-site"
        info = gen_fixtures.build_pages_site(self._small_catalogue(), out)
        self.assertEqual(sorted(p for p, _ in info["planted"]),
                         ["/d/canonical-missing.html", "/d/h1-duplicate.html", "/d/title-missing.html"])
        control = (out / "control.html").read_text(encoding="utf-8")
        self.assertEqual(len(re.findall(r"<h1>", control)), 1)
        title = re.search(r"<title>(.*?)</title>", control).group(1)
        self.assertTrue(gen_fixtures.TITLE_MIN <= len(title) <= gen_fixtures.TITLE_MAX, f"control title length {len(title)}")
        desc = re.search(r'<meta name="description" content="(.*?)">', control).group(1)
        self.assertTrue(gen_fixtures.DESC_MIN <= len(desc) <= gen_fixtures.DESC_MAX, f"control description length {len(desc)}")
        self.assertIn('<link rel="canonical"', control)
        # the planted defect is present and nothing else changed
        self.assertNotIn("<title>", (out / "d" / "title-missing.html").read_text(encoding="utf-8"))
        self.assertEqual((out / "d" / "h1-duplicate.html").read_text(encoding="utf-8").count("<h1>"), 2)
        self.assertNotIn('<link rel="canonical"', (out / "d" / "canonical-missing.html").read_text(encoding="utf-8"))
        # every page has a unique title and description
        titles, descs = [], []
        for page in list((out).rglob("*.html")):
            html = page.read_text(encoding="utf-8")
            m = re.search(r"<title>(.*?)</title>", html)
            if m:
                titles.append(m.group(1))
            d = re.search(r'<meta name="description" content="(.*?)">', html)
            if d:
                descs.append(d.group(1))
        self.assertEqual(len(titles), len(set(titles)), "titles are unique within the pages site")
        self.assertEqual(len(descs), len(set(descs)), "descriptions are unique within the pages site")

    def test_site_defect_fixture_and_ground_truth_file(self):
        site_dir = self.tmp / "site-soft-404"
        info = gen_fixtures.build_site_defect(copy.deepcopy(DEFECTS["soft-404"]), site_dir)
        self.assertEqual(info["planted"], [["(site)", "soft-404"]])
        routes = json.loads((site_dir / "_routes.json").read_text(encoding="utf-8"))
        self.assertEqual(routes["_fallback"]["status"], 200)
        pages = [p for p in site_dir.rglob("*.html") if not p.name.startswith("_")]
        self.assertEqual(len(pages), len(gen_fixtures.STATIC_PATHS) + 1, "static pages plus the index")

    def test_webp_hero_is_a_valid_riff_container(self):
        data = gen_fixtures.make_webp(800, 450, (120, 170, 110))
        self.assertEqual(data[:4], b"RIFF")
        self.assertEqual(data[8:12], b"WEBP")
        self.assertEqual(data[12:16], b"VP8L")
        self.assertEqual(int.from_bytes(data[4:8], "little"), len(data) - 8)
        self.assertEqual(data[20], 0x2F, "VP8L signature byte")

    def test_clean_article_meets_template_bands(self):
        """Every clean page sits in the description width band, the word band and the keyword cap."""
        used_titles: set[str] = set()
        used_descs: set[str] = set()
        for key in ("page:clean-1", "page:about", "page:control", "clean:articles-2"):
            content = gen_fixtures.PageContent(key, used_titles, used_descs)
            self.assertTrue(gen_fixtures.DESC_MIN <= len(content.description) <= gen_fixtures.DESC_MAX)
            html = gen_fixtures.render_page(content, "/clean/1.html", footer_links=[], nav_links=[])
            body = re.sub(r"<[^>]+>", " ", html.split("<article>")[1].split("</article>")[0])
            self.assertTrue(800 <= len(body.split()) <= 1100, f"{key}: {len(body.split())} words")
            words = [w for w in re.findall(r"[a-z]+", body.lower()) if len(w) > 3 and w not in gen_fixtures.FUNCTION_WORDS]
            top = max(words.count(w) for w in set(words))
            self.assertLessEqual(top, gen_fixtures.CONTENT_WORD_CAP + 4, f"{key}: top content word {top}")

    def test_breadcrumb_and_main_entity_reference_declared_ids(self):
        content = gen_fixtures.PageContent("page:about", set(), set())
        graph = json.loads(gen_fixtures._jsonld(content, "/about.html", "web"))["@graph"]
        declared = {n["@id"] for n in graph if "@id" in n}
        main = next(n for n in graph if n.get("@type") == "WebPage")
        self.assertIn(main["mainEntityOfPage"]["@id"], declared)
        crumb = next(n for n in graph if n.get("@type") == "BreadcrumbList")
        for item in crumb["itemListElement"]:
            # the home entity is declared on the home page itself; every other entity is on this page
            self.assertTrue(item["item"]["@id"] in declared or item["item"]["@id"] == "__BASE__/#page")

    def test_apply_ops_refuses_stale_pattern(self):
        with self.assertRaises(gen_fixtures.PlantError):
            gen_fixtures.apply_ops("<p>x</p>", [{"op": "sub", "old": "<title>", "new": "", "count": 1}], "/a", "x")

    def test_generated_ground_truth_matches_real_fixtures(self):
        truth_file = BENCH / "fixtures" / "ground_truth.json"
        if not truth_file.exists():
            self.skipTest("fixtures not generated; run gen_fixtures.py")
        truth = json.loads(truth_file.read_text(encoding="utf-8"))
        planted = truth["sites"]["pages-site"]["planted"]
        page_defects = [d["id"] for d in CATALOGUE["defects"] if d["scope"] == "page"]
        self.assertEqual(len(planted), len(page_defects))
        for path, did in planted:
            self.assertTrue((BENCH / "fixtures" / "pages-site" / path.lstrip("/")).exists(), path)
            self.assertIn(did, page_defects)


class ServerTests(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="seo-bench-server-"))
        (self.tmp / "index.html").write_text("<!DOCTYPE html><title>home</title><link rel=canonical href=\"__BASE__/index.html\">", encoding="utf-8")
        (self.tmp / "target.html").write_text("<!DOCTYPE html><title>target</title>", encoding="utf-8")
        (self.tmp / "_routes.json").write_text(json.dumps({
            "/moved": {"status": 301, "location": "/target.html"},
            "/gone": {"status": 410, "body": "gone", "content_type": "text/plain"},
        }), encoding="utf-8")
        (self.tmp / "_headers.json").write_text(json.dumps({
            "default": {"X-Test": "bench"},
            "/target.html": {"X-Robots-Tag": "noindex"},
        }), encoding="utf-8")
        self.ctx = _fixture_ssl_context()

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def test_custom_route_and_header(self):
        with FixtureServer(self.tmp).start() as srv:
            status, headers, _ = _get(srv.base + "/gone", self.ctx)
            self.assertEqual(status, 410)
            status, headers, body = _get(srv.base + "/target.html", self.ctx)
            self.assertEqual(status, 200)
            self.assertEqual(headers.get("X-Test"), "bench")
            self.assertEqual(headers.get("X-Robots-Tag"), "noindex")
            self.assertNotIn("Server", headers)
            status, _, body = _get(srv.base + "/", self.ctx)
            self.assertIn(srv.base.encode() + b"/index.html", body, "__BASE__ replaced with the live origin")
            status, _, _ = _get(srv.base + "/missing.html", self.ctx)
            self.assertEqual(status, 404)
            status, _, _ = _get(srv.base + "/_routes.json", self.ctx)
            self.assertEqual(status, 404, "config files are not served")
            self.assertEqual(srv.stats()["requests"], 5)

    def test_redirect_is_not_followed_by_server(self):
        with FixtureServer(self.tmp).start() as srv:
            opener = urllib.request.build_opener(_NoRedirect, urllib.request.HTTPSHandler(context=self.ctx))
            try:
                opener.open(srv.base + "/moved", timeout=10)
                self.fail("expected a 301 response")
            except urllib.error.HTTPError as exc:
                self.assertEqual(exc.code, 301)
                self.assertTrue(exc.headers["Location"].endswith("/target.html"))

    def test_soft_404_fallback(self):
        (self.tmp / "_routes.json").write_text(json.dumps({"_fallback": {"status": 200, "file": "index.html"}}), encoding="utf-8")
        with FixtureServer(self.tmp).start() as srv:
            status, _, _ = _get(srv.base + "/anything-at-all", self.ctx)
            self.assertEqual(status, 200)


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


class MappingTests(unittest.TestCase):
    SAMPLE = '''
    pub const COVERAGE: &[(&str, &str)] = &[
        ("seomator:eeat-about-page", "EEAT_ABOUT_MISSING"),
        (
            "seomator:eeat-affiliate-disclosure",
            "EEAT_AFFILIATE_UNDISCLOSED",
        ),
        ("squirrelscan:core/meta-title", "CORE_TITLE"),
    ];
    // macro rows
    "seomator:a11y-aria-labels" => "A11Y_ARIA_LABELS", true, [LinkEmpty];
    "squirrelscan:accessibility/skip-link" => "A11Y_SKIP_LINK", true, [SkipLink];
    "aria-required" => Kind::Bool,
    '''

    def test_parse_coverage_sample(self):
        cov = mapping.parse_coverage_text(self.SAMPLE)
        self.assertEqual(cov["seomator:eeat-about-page"], {"EEAT_ABOUT_MISSING"})
        self.assertEqual(cov["seomator:eeat-affiliate-disclosure"], {"EEAT_AFFILIATE_UNDISCLOSED"})
        self.assertEqual(cov["squirrelscan:core/meta-title"], {"CORE_TITLE"})
        self.assertEqual(cov["seomator:a11y-aria-labels"], {"A11Y_ARIA_LABELS"})
        self.assertEqual(cov["squirrelscan:accessibility/skip-link"], {"A11Y_SKIP_LINK"})
        self.assertNotIn("aria-required", cov)
        self.assertEqual(len(cov), 5)

    def test_squirrel_ids_normalise_to_incumbent_form(self):
        self.assertEqual(mapping.normalize_squirrel("a11y/skip-link"), "squirrelscan:accessibility/skip-link")
        self.assertEqual(mapping.normalize_squirrel("ax/llms-txt"), "squirrelscan:agent-experience/llms-txt")
        self.assertEqual(mapping.normalize_squirrel("links/broken-links"), "squirrelscan:reliability/broken-links")
        self.assertEqual(mapping.normalize_squirrel("core/meta-title"), "squirrelscan:core/meta-title")

    def test_webfold_codes_for_defect(self):
        cov = {"seomator:core-title-present": {"MISSING_TITLE_A"}}
        extra = {"title-missing": {"MISSING_TITLE"}}
        codes = mapping.webfold_codes_for(DEFECTS["title-missing"], cov, extra)
        self.assertEqual(codes, {"MISSING_TITLE_A", "MISSING_TITLE"})

    def test_real_coverage_tables_parse(self):
        cov = mapping.load_webfold_coverage()
        self.assertGreater(len(cov), 100)
        for inc in cov:
            self.assertTrue(inc.startswith(("seomator:", "squirrelscan:")))


def _silent_tool_findings():
    return []


def _noisy_tool_findings():
    return [
        {"rule": "core-title-present", "url": "https://h/d/a.html", "severity": "error"},
        {"rule": "core-foo", "url": "https://h/d/a.html", "severity": "warning"},
        {"rule": "core-h1-single", "url": "https://h/d/b.html", "severity": "error"},
        {"rule": "core-x", "url": "https://h/d/b.html", "severity": "info"},
        {"rule": "core-y", "url": "https://h/d/b.html", "severity": "warning"},
        {"rule": "core-bar", "url": "https://h/", "severity": "warning"},
        {"rule": "core-baz", "url": "https://h/clean/1.html", "severity": "info"},
        {"rule": "core-site", "url": None, "severity": "warning"},
    ]


class ScoringTests(unittest.TestCase):
    TRUTH = {
        "kind": "pages",
        "planted": [["/d/a.html", "title-missing"], ["/d/b.html", "h1-duplicate"]],
        "clean_pages": ["/", "/clean/1.html"],
    }

    def setUp(self):
        self.defects = {
            "title-missing": {"id": "title-missing", "family": "content", "scope": "page",
                              "incumbent_ids": ["seomator:core-title-present", "squirrelscan:core/meta-title"]},
            "h1-duplicate": {"id": "h1-duplicate", "family": "content", "scope": "page",
                             "incumbent_ids": ["seomator:core-h1-single"]},
        }

    def _score(self, findings):
        return scoring.score_run("seomator", findings, self.TRUTH, self.defects, {}, {}, set(), "pages-site")

    def test_silent_tool(self):
        s = self._score(_silent_tool_findings())
        self.assertFalse(any(d["detected"] for d in s["detections"]))
        self.assertFalse(any(c["fp"] for c in s["clean"]))
        self.assertTrue(all(p["precision"] is None for p in s["precision"]))
        agg = scoring.aggregate_tool("seomator", [{"ok": True, "site": "pages-site", "run": 1,
                                                   "wall_s": 1.0, "cpu_s": 1.0, "peak_rss_mb": 10.0,
                                                   "requests": 3, "pages_audited": 4}],
                                     [s], self.defects, {"pages-site": 4})
        self.assertEqual(agg["recall_all"], 0.0)
        self.assertEqual(agg["clean_page_fp_rate"], 0.0)
        self.assertIsNone(agg["precision"])

    def test_noisy_tool(self):
        s = self._score(_noisy_tool_findings())
        detected = {d["defect"]: d["detected"] for d in s["detections"]}
        self.assertEqual(detected, {"title-missing": True, "h1-duplicate": True})
        clean = {c["path"]: c["fp"] for c in s["clean"]}
        self.assertEqual(clean, {"/": True, "/clean/1.html": False}, "info-only page is not a false positive")
        prec = {p["path"]: p["precision"] for p in s["precision"]}
        # /d/a.html: reports core-title-present (mapped) and core-foo (unmapped): 1/2
        # /d/b.html: reports core-h1-single (mapped), core-x and core-y (unmapped): 1/3
        self.assertAlmostEqual(prec["/d/a.html"], 0.5)
        self.assertAlmostEqual(prec["/d/b.html"], 1 / 3)
        agg = scoring.aggregate_tool("seomator", [{"ok": True, "site": "pages-site", "run": 1,
                                                   "wall_s": 1.0, "cpu_s": 1.0, "peak_rss_mb": 10.0,
                                                   "requests": 3, "pages_audited": 4}],
                                     [s], self.defects, {"pages-site": 4})
        self.assertEqual(agg["recall_all"], 1.0)
        self.assertEqual(agg["clean_page_fp_rate"], 0.5)
        self.assertAlmostEqual(agg["precision"], (0.5 + 1 / 3) / 2, places=4)
        self.assertEqual(agg["site_level_error_warning_per_run"], 1.0)

    def test_partial_tool_recall(self):
        findings = [{"rule": "core-title-present", "url": "https://h/d/a.html", "severity": "error"}]
        s = self._score(findings)
        agg = scoring.aggregate_tool("seomator", [{"ok": True, "site": "pages-site", "run": 1,
                                                   "wall_s": 1.0, "cpu_s": 1.0, "peak_rss_mb": 10.0,
                                                   "requests": 3, "pages_audited": 4}],
                                     [s], self.defects, {"pages-site": 4})
        self.assertEqual(agg["recall_all"], 0.5)
        self.assertEqual(agg["missed_in_all_runs"], ["pages-site:h1-duplicate"])

    def test_path_normalisation(self):
        self.assertEqual(scoring.path_of("https://h:1/index.html"), "/")
        self.assertEqual(scoring.path_of("https://h:1/"), "/")
        self.assertEqual(scoring.path_of("https://h:1/d/x.html"), "/d/x.html")
        self.assertEqual(scoring.path_of("https://h:1/about/"), "/about")
        self.assertIsNone(scoring.path_of(None))


class AdapterTests(unittest.TestCase):
    def setUp(self):
        self.out = Path(tempfile.mkdtemp(prefix="seo-bench-adapter-"))

    def tearDown(self):
        shutil.rmtree(self.out, ignore_errors=True)

    def test_webfold_missing_binary_is_clean_failure(self):
        import os
        old = os.environ.pop("WEBFOLD_BIN", None)
        try:
            res = webfold.run("https://127.0.0.1:1/", 5, self.out)
            self.assertFalse(res["ok"])
            self.assertIn("WEBFOLD_BIN", res["error"])
        finally:
            if old is not None:
                os.environ["WEBFOLD_BIN"] = old

    def test_webfold_nonexistent_binary_is_clean_failure(self):
        import os
        old = os.environ.get("WEBFOLD_BIN")
        os.environ["WEBFOLD_BIN"] = str(self.out / "no-such-binary")
        try:
            res = webfold.run("https://127.0.0.1:1/", 5, self.out)
            self.assertFalse(res["ok"])
            self.assertIn("not an executable", res["error"])
        finally:
            if old is None:
                os.environ.pop("WEBFOLD_BIN", None)
            else:
                os.environ["WEBFOLD_BIN"] = old

    def test_seomator_and_squirrel_missing_binary(self):
        from pathlib import Path as P
        for mod, label in ((seomator, "SEOmator"), (squirrel, "squirrelscan")):
            saved = mod.BIN
            mod.BIN = P("/nonexistent/bin/tool")
            try:
                res = mod.run("https://127.0.0.1:1/", 5, self.out / label)
                self.assertFalse(res["ok"])
                self.assertIn("not found", res["error"])
            finally:
                mod.BIN = saved

    def test_webfold_command_has_no_seo_audit_or_loopback_flag(self):
        cmd = webfold.build_command("/bin/webfold-seo-bench", "https://127.0.0.1:9/", 25)
        self.assertEqual(cmd, ["/bin/webfold-seo-bench", "https://127.0.0.1:9/", "--json", "--max-pages", "25"])
        self.assertNotIn("seo-audit", cmd)
        self.assertNotIn("--allow-loopback", cmd)

    def test_webfold_parse_shape(self):
        doc = {"overall_score": 80, "pages": [{"url": "https://h/"}],
               "findings": [{"category": "seo", "code": "MISSING_TITLE", "severity": "error",
                             "message": "no title", "url": "https://h/", "penalized": True}]}
        findings, pages = webfold.parse(doc)
        self.assertEqual(findings[0]["rule"], "MISSING_TITLE")
        self.assertEqual(findings[0]["severity"], "error")
        self.assertEqual(pages, 1)


if __name__ == "__main__":
    unittest.main()


class BaselineTests(unittest.TestCase):
    """The clean-page baseline: loading, the two clean-page counts, and the rule-key form."""

    def _truth(self):
        return {"kind": "pages", "planted": [], "clean_pages": ["/", "/control.html", "/clean/1.html"]}

    def test_loader_rejects_defect_driven_class_and_missing_reason(self):
        tmp = Path(tempfile.mkdtemp(prefix="seo-bench-baseline-"))
        try:
            bad_class = tmp / "bad_class.json"
            bad_class.write_text(json.dumps({"tools": {"webfold": [
                {"rule": "SECURITY_HSTS", "class": "defect-driven", "reason": "x"}]}}), encoding="utf-8")
            with self.assertRaises(ValueError):
                scoring.load_clean_baseline(bad_class)
            no_reason = tmp / "no_reason.json"
            no_reason.write_text(json.dumps({"tools": {"webfold": [
                {"rule": "CONTENT_NO_MEDIA", "class": "judgment", "reason": " "}]}}), encoding="utf-8")
            with self.assertRaises(ValueError):
                scoring.load_clean_baseline(no_reason)
        finally:
            shutil.rmtree(tmp, ignore_errors=True)

    def test_shipped_baseline_is_valid_and_never_defect_driven(self):
        table = scoring.load_clean_baseline(BENCH / "clean_baseline.json")
        self.assertEqual(set(table), {"webfold", "seomator", "squirrel"})
        for tool, rules in table.items():
            for rule, entry in rules.items():
                self.assertIn(entry["class"], scoring.BASELINE_CLASSES, f"{tool}:{rule}")
                self.assertTrue(entry["reason"].strip(), f"{tool}:{rule} has no reason")
        self.assertNotIn("SECURITY_HSTS", table["webfold"], "defect-driven rules are not baselined")
        self.assertIn("CONTENT_NO_MEDIA", table["webfold"])

    def test_clean_page_counted_with_and_without_baseline(self):
        findings = [
            {"rule": "CONTENT_NO_MEDIA", "url": "https://127.0.0.1:1/control.html", "severity": "warning",
             "message": "no media"},
            {"rule": "SECURITY_HSTS", "url": "https://127.0.0.1:1/control.html", "severity": "warning",
             "message": "no hsts"},
            {"rule": "CONTENT_NO_MEDIA", "url": "https://127.0.0.1:1/clean/1.html", "severity": "info",
             "message": "info only"},
            {"rule": "CONTENT_NO_MEDIA", "url": "https://127.0.0.1:1/", "severity": "warning", "message": "home"},
        ]
        baseline = {"CONTENT_NO_MEDIA"}
        res = scoring.score_run("webfold", findings, self._truth(), {}, {}, {}, set(), "pages-site",
                                baseline=baseline)
        by_path = {c["path"]: c for c in res["clean"]}
        self.assertTrue(by_path["/control.html"]["fp"])  # any error or warning
        self.assertTrue(by_path["/control.html"]["fp_outside"])  # SECURITY_HSTS is outside the baseline
        self.assertEqual(by_path["/control.html"]["outside"], 1)
        self.assertFalse(by_path["/clean/1.html"]["fp"])  # info only
        self.assertFalse(by_path["/clean/1.html"]["fp_outside"])
        self.assertTrue(by_path["/"]["fp"])
        self.assertFalse(by_path["/"]["fp_outside"])  # baselined: counted as a clean-page error, not outside
        agg = scoring.aggregate_tool("webfold", [{"tool": "webfold", "site": "pages-site", "run": 1, "ok": True,
                                                  "wall_s": 1, "cpu_s": 1, "peak_rss_mb": 1, "requests": 1,
                                                  "pages_audited": 3}], [res], {}, {"pages-site": 3})
        self.assertEqual(agg["clean_page_fp_rate"], round(2 / 3, 4))
        self.assertEqual(agg["clean_page_fp_rate_outside_baseline"], round(1 / 3, 4))
        self.assertEqual(agg["clean_pages_error_warning_outside_per_page"], round(1 / 3, 3))
        self.assertEqual(agg["clean_visits"], 3)

    def test_clean_rule_counts_use_error_and_warning_only(self):
        findings = [{"rule": "CONTENT_NO_MEDIA", "url": "https://127.0.0.1:1/clean/1.html", "severity": "info",
                     "message": "info"}]
        res = scoring.score_run("webfold", findings, self._truth(), {}, {}, {}, set(), "pages-site", baseline=set())
        self.assertEqual(res["clean_rule_pages"], {})

    def test_rule_keys_for_seomator_and_squirrel_use_their_prefixes(self):
        self.assertEqual(mapping.rule_key("seomator", {"rule": "perf-brotli"}), "seomator:perf-brotli")
        self.assertEqual(mapping.rule_key("squirrel", {"rule": "performance/ttfb"}), "squirrelscan:performance/ttfb")


class MeasureTests(unittest.TestCase):
    def test_the_tree_figure_sums_the_child_and_its_descendants(self):
        from tools import common
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            hold = "import time; b = bytearray(%d * 1024 * 1024); time.sleep(0.7)"
            cmd = ["bash", "-c", f"{sys.executable} -c '{hold % 60}' & {sys.executable} -c '{hold % 40}'; wait"]
            res = common.run_measured(cmd, d, d / "out", d / "err")
        self.assertEqual(res["exit_code"], 0)
        self.assertGreaterEqual(res["tree_max_procs"], 3)
        # Two processes hold 60 and 40 MB: the tree sum exceeds the largest single process.
        self.assertGreater(res["tree_peak_rss_mb"], res["peak_rss_mb"] + 30)

    def test_a_missing_binary_reports_no_tree_figure(self):
        from tools import common
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            res = common.run_measured(["/nonexistent/tool"], d, d / "out", d / "err")
        self.assertIsNotNone(res["spawn_error"])
        self.assertIsNone(res["tree_peak_rss_mb"])


class AuditH2HTests(unittest.TestCase):
    """The audit head-to-head: only mappings that can fail, and the honest split."""

    @classmethod
    def setUpClass(cls):
        cls.tmp = Path(tempfile.mkdtemp(prefix="audit-h2h-test-"))
        fixtures = cls.tmp / "fixtures"
        gen_fixtures.main(["--out", str(fixtures)])
        gt = json.loads((fixtures / "ground_truth.json").read_text())["sites"]
        runs = audit_h2h.load_runs(BENCH / "audit-h2h" / "runs")
        cls.result = audit_h2h.score(gt, runs)
        cls.record = json.loads((BENCH / "audit-h2h" / "audit-h2h.json").read_text())

    @classmethod
    def tearDownClass(cls):
        shutil.rmtree(cls.tmp, ignore_errors=True)

    def test_every_mapping_has_a_signal_and_is_not_also_dropped(self):
        self.assertTrue(all(audit_h2h.MAPPING.values()))
        for keys in audit_h2h.MAPPING.values():
            self.assertTrue(all(isinstance(k, str) and k for k in keys))
        self.assertFalse(set(audit_h2h.MAPPING) & set(audit_h2h.DROPPED_MAPPING))
        for defect, (signal, reason) in audit_h2h.DROPPED_MAPPING.items():
            self.assertTrue(signal and reason, defect)

    def test_the_split_is_the_measured_one(self):
        r = self.result
        self.assertEqual(r["fixture_sites"], 16)
        self.assertEqual(r["claimed_defects"], 18)
        self.assertEqual((r["detected_raw"], r["detected"]), (17, 15))
        self.assertEqual(r["semantic_measurable"], 16)
        self.assertEqual([x["defect"] for x in r["baseline_lost"]],
                         ["robots-blocks-ai-crawlers", "thin-content"])
        self.assertEqual(r["not_detected"], ["table-no-headers"])

    def test_the_clean_half_is_one_site_scoped_defect_and_no_other(self):
        r = self.result
        self.assertEqual((r["clean_visits_with_fp"], r["clean_visits"]), (7, 120))
        self.assertEqual(r["false_positive_signals"], {"llms-txt-presence": 7})
        attribution = r["false_positive_attribution"]
        self.assertEqual(len(attribution), 1)
        a = attribution[0]
        self.assertEqual((a["site"], a["clean_visits"], a["clean_pages"]),
                         ("site-llms-txt-missing", 7, 7))
        self.assertEqual(a["site_scope_defects"], ["llms-txt-missing"])
        self.assertTrue(set(a["signals"]) <= set(a["site_scope_signals"]))

    def test_the_committed_record_is_this_scorer_s_output(self):
        self.assertEqual(self.result, self.record)

    def test_the_render_states_the_split_not_the_headline(self):
        report = audit_h2h.render(self.result)
        self.assertIn("15 of 18", report)
        self.assertIn("15 of 16 measurable", report)
        self.assertNotIn("15/34", report)


class ServeTokenTests(unittest.TestCase):
    """The serve-time tokens the item-782 fixture classes need (Orca item 782): `__FRESH_DATE__`
    for a news sitemap that sits inside the 48-hour window at any run date, and `__HTTP_BASE__`
    for an https-to-http redirect that has a target. Served over plain HTTP, so the tests do not
    depend on the test certificate."""

    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp(prefix="seo-bench-tokens-"))
        (self.tmp / "index.html").write_text(
            '<!DOCTYPE html><title>home</title><link rel="canonical" href="__BASE__/index.html">',
            encoding="utf-8")
        (self.tmp / "about.html").write_text("<!DOCTYPE html><title>about</title>", encoding="utf-8")
        (self.tmp / "news-sitemap.xml").write_text(
            '<?xml version="1.0"?><urlset><url><loc>__BASE__/about.html</loc>'
            "<news:publication_date>__FRESH_DATE__</news:publication_date></url></urlset>",
            encoding="utf-8")
        (self.tmp / "_routes.json").write_text(json.dumps({
            "/insecure-hop.html": {"status": 301, "location": "__HTTP_BASE__/about.html"},
        }), encoding="utf-8")

    def tearDown(self):
        shutil.rmtree(self.tmp, ignore_errors=True)

    def _plain(self, url: str):
        """(status, headers, body) over plain HTTP without following redirects."""
        opener = urllib.request.build_opener(_NoRedirect)
        try:
            resp = opener.open(url, timeout=10)
            return resp.status, dict(resp.headers), resp.read()
        except urllib.error.HTTPError as exc:
            return exc.code, dict(exc.headers), exc.read()

    def test_fresh_date_is_two_hours_before_the_serve_time(self):
        with FixtureServer(self.tmp, tls=False).start() as srv:
            self.assertTrue(srv.base.startswith("http://127.0.0.1:"))
            status, _, body = self._plain(srv.base + "/news-sitemap.xml")
            self.assertEqual(status, 200)
            text = body.decode("utf-8")
            self.assertIn(f"<loc>{srv.base}/about.html</loc>", text, "__BASE__ is the live origin")
            m = re.search(r"<news:publication_date>(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z)</news:publication_date>", text)
            self.assertIsNotNone(m, text)
            served = datetime.strptime(m.group(1), "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc)
            age = datetime.now(timezone.utc) - served
            self.assertTrue(timedelta(hours=1, minutes=55) < age < timedelta(hours=2, minutes=5), age)
            self.assertNotIn("__FRESH_DATE__", text)

    def test_http_base_reaches_files_and_route_locations_only_with_a_companion(self):
        with FixtureServer(self.tmp, tls=False, http_base="http://127.0.0.1:9").start() as srv:
            status, headers, _ = self._plain(srv.base + "/insecure-hop.html")
            self.assertEqual(status, 301)
            self.assertEqual(headers["Location"], "http://127.0.0.1:9/about.html")
        # without a companion the token is left as written (the class cannot occur in this run)
        with FixtureServer(self.tmp, tls=False).start() as srv:
            status, headers, _ = self._plain(srv.base + "/insecure-hop.html")
            self.assertEqual(status, 301)
            self.assertEqual(headers["Location"], "__HTTP_BASE__/about.html")
        # a server told its own address is its own companion, as run_bench does for plain http
        with FixtureServer(self.tmp, tls=False).start() as srv:
            srv.http_base = srv.base
            status, headers, _ = self._plain(srv.base + "/insecure-hop.html")
            self.assertEqual(headers["Location"], srv.base + "/about.html")

    def test_the_item_782_classes_are_in_the_catalogue_and_mapped_for_webfold(self):
        extra = json.loads((BENCH / "webfold_extra_map.json").read_text(encoding="utf-8"))
        for defect, codes in {
            "news-sitemap-stale": "NEWS_SITEMAP_STALE",
            "news-sitemap-missing-required": "NEWS_SITEMAP_MISSING_TRIO",
            "news-sitemap-redirects": "NEWS_SITEMAP_REDIRECT",
            "news-sitemap-undeclared": "NEWS_SITEMAP_NOT_DECLARED",
            "redirect-drops-query": "REDIRECT_CHAIN_PARAM_LOST",
            "redirect-https-to-http": "REDIRECT_CHAIN_DOWNGRADE",
        }.items():
            self.assertIn(defect, DEFECTS, defect)
            self.assertEqual(DEFECTS[defect]["scope"], "site", defect)
            self.assertIn(codes, extra[defect], defect)
        # the news classes name no incumbent id (no incumbent rule detected them); the redirect
        # classes keep the one SEOmator rule each that fired on their fixture in every run
        for defect in ("news-sitemap-stale", "news-sitemap-missing-required", "news-sitemap-redirects",
                       "news-sitemap-undeclared"):
            self.assertEqual(DEFECTS[defect]["incumbent_ids"], [], defect)
            self.assertTrue(DEFECTS[defect].get("mapping_notes"), defect)
        self.assertEqual(DEFECTS["redirect-drops-query"]["incumbent_ids"], ["seomator:links-redirect-chains"])
        self.assertEqual(DEFECTS["redirect-https-to-http"]["incumbent_ids"], ["seomator:security-https-redirect"])


class ReviewScoringTests(unittest.TestCase):
    """The item-782 review's scoring corrections (Orca item 782), each with a positive and a control."""

    CLEANS = ["/", "/about.html", "/contact.html", "/privacy.html", "/terms.html",
              "/authors/ana-reyes.html", "/editorial-policy.html"]
    GOOD = {  # a clean origin as the tool reports it: every field present and passing
        "default": {"/robots.txt": {"status": 200}, "/sitemap.xml": {"status": 200}, "/llms.txt": {"status": 200},
                    "/llms-full.txt": {"status": 200}},
        "page": {"markdown": True, "alternateMatches": True, "varies": False, "htmlVaries": False,
                 "searchAdvertised": True},
        "seo": {"title": "A title", "description": "A description", "h1": ["H"],
                "canonical": "https://127.0.0.1:9/", "googlebotAllowed": True, "noindex": False,
                "sitemapListed": True, "imagesMissingAlt": 0},
        "aeo": {"robotsAllowed": {"OAI-SearchBot": True, "PerplexityBot": True, "Claude-SearchBot": True},
                "googleSnippetRestricted": False, "paragraphs": 3, "lead": "Some lead", "invalidJsonLd": 0},
    }
    SUPPORTED = {  # defect -> (rule, part of the output, the one field that is wrong on its fixture)
        "robots-missing": ("isagentready:robots-txt-missing", "default", {"/robots.txt": {"status": 404}}),
        "sitemap-missing": ("isagentready:sitemap-missing", "default", {"/sitemap.xml": {"status": 404}}),
        "llms-txt-missing": ("isagentready:llms-txt-absent", "default", {"/llms.txt": {"status": 404}}),
        "robots-disallow-all": ("isagentready:seo-googlebot-blocked", "seo", {"googlebotAllowed": False}),
        "answer-bots-blocked": ("isagentready:aeo-searchbot-blocked", "aeo",
                                {"robotsAllowed": {"OAI-SearchBot": False, "PerplexityBot": True,
                                                   "Claude-SearchBot": True}}),
    }

    def setUp(self):
        self.defects = {d["id"]: d for d in CATALOGUE["defects"]}
        self.extra = mapping.load_extra_map()

    @staticmethod
    def _truth(defect):
        return {"kind": "site", "planted": [["(site)", defect]], "clean_pages": list(ReviewScoringTests.CLEANS)}

    @classmethod
    def _iar(cls, broken_part=None, broken=None):
        """The tool's findings and evaluated rules on the clean origin, with one part broken when asked."""
        d = json.loads(json.dumps(isagentready.CANNED_DEFAULT))
        c = json.loads(json.dumps(isagentready.CANNED_CATEGORIES))
        d["discovery"].update(cls.GOOD["default"])
        d["pages"][0].update(cls.GOOD["page"])
        d["a2a"]["found"] = d["auth"]["found"] = d["poppy"]["found"] = True
        for part in ("seo", "aeo"):
            c[part][0].update(cls.GOOD[part])
        if broken_part == "default":
            d["discovery"].update(broken)
        elif broken_part:
            c[broken_part][0].update(broken)
        findings = isagentready.parse_default(d)[0] + isagentready.parse_categories(c)[0]
        return findings, isagentready.evaluated_rules(d, c)

    def _score(self, tool, findings, catalogue, truth, pages_audited=None):
        return scoring.score_run(tool, findings, truth, self.defects, {}, self.extra, catalogue,
                                 "site-x", pages_audited=pages_audited)

    def test_isagent_ready_claims_and_detects_exactly_its_five_proven_checks(self):
        for defect, (rule, part, broken) in self.SUPPORTED.items():
            findings, catalogue = self._iar(part, broken)
            fired = {f["rule"] for f in findings if f["severity"] != "info"}
            self.assertEqual(fired, {rule}, f"{defect}: exactly its rule fires")
            s = self._score("isagentready", findings, catalogue, self._truth(defect))
            det = s["detections"][0]
            self.assertTrue(det["claimed"], f"{defect}: the tool has the rule")
            self.assertTrue(det["detected"], f"{defect}: positive control")
            self.assertEqual(det["mapped_keys"], [rule], f"{defect}: one is-agent-ready id maps it")
        # the clean control: the same tool on a clean origin reports no error or warning, and still claims
        findings, catalogue = self._iar()
        self.assertEqual({f["rule"] for f in findings if f["severity"] != "info"}, set())
        for defect in self.SUPPORTED:
            s = self._score("isagentready", findings, catalogue, self._truth(defect))
            self.assertTrue(s["detections"][0]["claimed"])
            self.assertFalse(s["detections"][0]["detected"], f"{defect}: clean control must stay quiet")
        # a check the tool did not prove is not claimed: no id on the defect, whatever it outputs
        for defect in ("mcp-server-card-invalid", "robots-blocks-ai-crawlers", "news-sitemap-stale",
                       "redirect-https-to-http", "title-missing"):
            s = self._score("isagentready", findings, catalogue, self._truth(defect))
            self.assertFalse(s["detections"][0]["claimed"], defect)
            self.assertFalse(s["detections"][0]["detected"], defect)

    def test_the_item_782_classes_claim_only_what_fired_on_their_fixtures(self):
        # the four news classes: no incumbent rule detected them, so they claim none
        for defect in ("news-sitemap-stale", "news-sitemap-missing-required", "news-sitemap-redirects",
                       "news-sitemap-undeclared"):
            d = self.defects[defect]
            self.assertEqual(d["incumbent_ids"], [], defect)
            self.assertIn("so the class claims none", d["mapping_notes"], defect)
            for tool in ("seomator", "squirrel"):
                self.assertFalse(mapping.claimed(d, tool, {"x"}, {}, self.extra), f"{defect} {tool}")
            self.assertTrue(mapping.claimed(d, "webfold", {"x"}, {}, self.extra), f"{defect} webfold")
        # the redirect classes: SEOmator's rules fired in every run and stay; squirrelscan's never did
        self.assertEqual(self.defects["redirect-drops-query"]["incumbent_ids"], ["seomator:links-redirect-chains"])
        self.assertEqual(self.defects["redirect-https-to-http"]["incumbent_ids"], ["seomator:security-https-redirect"])
        for defect in ("redirect-drops-query", "redirect-https-to-http"):
            ids = self.defects[defect]["incumbent_ids"]
            self.assertFalse(mapping.claimed(self.defects[defect], "squirrel", set(ids), {}, self.extra), defect)
            self.assertTrue(mapping.claimed(self.defects[defect], "seomator", set(ids), {}, self.extra), defect)

    def test_a_site_defect_detection_on_the_root_is_not_a_clean_page_false_positive(self):
        truth = self._truth("robots-missing")
        root = "https://127.0.0.1:9/"
        # the shape webfold emits: a site-level finding with no URL
        s = self._score("webfold", [{"rule": "ROBOTS_MISSING", "severity": "fail", "url": None, "message": ""}],
                        set(), truth)
        self.assertTrue(s["detections"][0]["detected"])
        self.assertEqual(s["site_level"], {"error_warning": 1, "info": 0}, "counted apart, as site-level")
        self.assertFalse(any(c["fp"] for c in s["clean"]))
        # the same detection attributed to the root page
        s = self._score("webfold", [{"rule": "ROBOTS_MISSING", "severity": "fail", "url": root, "message": ""}],
                        set(), truth)
        self.assertTrue(s["detections"][0]["detected"])
        root_clean = next(c for c in s["clean"] if c["path"] == "/")
        self.assertFalse(root_clean["fp"], "the detection is not also a false positive")
        self.assertEqual(root_clean["error_warning"], 0)
        # an unrelated error on the same page still counts
        s = self._score("webfold", [{"rule": "ROBOTS_MISSING", "severity": "fail", "url": root, "message": ""},
                                    {"rule": "LINK_EQUITY_LOW", "severity": "warn", "url": root, "message": ""}],
                        set(), truth)
        root_clean = next(c for c in s["clean"] if c["path"] == "/")
        self.assertTrue(root_clean["fp"])
        self.assertEqual(root_clean["error_warning"], 1)

    def test_a_partial_visit_scores_only_the_clean_pages_the_tool_reported_on(self):
        truth = self._truth("robots-missing")
        root = "https://127.0.0.1:9/"
        findings = [{"rule": "isagentready:a2a-card-absent", "severity": "info", "url": root, "message": ""}]
        full = self._score("isagentready", findings, set(), truth)
        self.assertEqual(len(full["clean"]), len(self.CLEANS))
        self.assertFalse(full["partial_visit"])
        partial = self._score("isagentready", findings, set(), truth, pages_audited=1)
        self.assertTrue(partial["partial_visit"])
        self.assertEqual([c["path"] for c in partial["clean"]], ["/"])
        self.assertEqual(partial["clean_pages_unvisited"], len(self.CLEANS) - 1)
        agg = scoring.aggregate_tool("isagentready", [{"ok": True, "site": "site-x", "run": 1, "wall_s": 0.4,
                                                       "cpu_s": 0.2, "peak_rss_mb": 30.0, "requests": 5,
                                                       "pages_audited": 1}],
                                     [partial], self.defects, {"site-x": 7})
        self.assertEqual(agg["clean_pages_scored"], 1)
        self.assertEqual(agg["clean_pages_unvisited"], len(self.CLEANS) - 1)
        self.assertEqual(agg["partial_visit_sites"], ["site-x"])
        self.assertIsNone(agg["per_site"]["site-x"]["pages_per_s"], "fixture pages/s is undefined for a partial visit")
        self.assertEqual(agg["per_site"]["site-x"]["pages_per_s_audited"], 2.5)

    def test_fixture_pages_per_second_is_defined_only_for_a_full_crawl(self):
        rec = {"ok": True, "site": "site-x", "run": 1, "wall_s": 2.0, "cpu_s": 1.0, "peak_rss_mb": 10.0,
               "requests": 5, "pages_audited": 7}
        agg = scoring.aggregate_tool("webfold", [rec], [], self.defects, {"site-x": 7})
        self.assertTrue(agg["per_site"]["site-x"]["full_crawl"])
        self.assertEqual(agg["per_site"]["site-x"]["pages_per_s"], 3.5)
        rec["pages_audited"] = 6
        agg = scoring.aggregate_tool("webfold", [rec], [], self.defects, {"site-x": 7})
        self.assertIsNone(agg["per_site"]["site-x"]["pages_per_s"])
        self.assertEqual(agg["per_site"]["site-x"]["pages_per_s_audited"], 3.0)

    def test_requests_are_counted_on_every_server_of_a_pair(self):
        import run_bench as rb  # noqa: PLC0415 - the function under test
        self.tmp = Path(tempfile.mkdtemp(prefix="seo-bench-req-"))
        try:
            (self.tmp / "index.html").write_text("<!DOCTYPE html><title>home</title>", encoding="utf-8")
            with FixtureServer(self.tmp, tls=False).start() as a, FixtureServer(self.tmp, tls=False).start() as b:
                self.assertEqual(rb.request_count(a, b), 0)
                urllib.request.urlopen(a.base + "/", timeout=10).read()
                urllib.request.urlopen(b.base + "/", timeout=10).read()
                self.assertEqual(rb.request_count(a, b), 2)
                self.assertEqual(rb.request_count(a, None), 1)
        finally:
            shutil.rmtree(self.tmp, ignore_errors=True)

    def test_a_record_scored_before_the_catalogue_existed_gets_it_from_its_raw_output(self):
        import run_bench as rb  # noqa: PLC0415 - the function under test
        tmp = Path(tempfile.mkdtemp(prefix="seo-bench-cat-"))
        try:
            raw = tmp / "isagentready-raw.json"
            raw.write_text(json.dumps(isagentready.CANNED_DEFAULT), encoding="utf-8")
            (tmp / "isagentready-raw.categories.json").write_text(json.dumps(isagentready.CANNED_CATEGORIES), encoding="utf-8")
            rec = {"catalogue": [], "raw_path": str(raw)}
            self.assertEqual(rb.record_catalogue("isagentready", rec),
                             isagentready.evaluated_rules(isagentready.CANNED_DEFAULT, isagentready.CANNED_CATEGORIES))
            rec = {"catalogue": ["isagentready:kept"], "raw_path": str(raw)}
            self.assertEqual(rb.record_catalogue("isagentready", rec), {"isagentready:kept"})
            self.assertEqual(rb.record_catalogue("isagentready", {"catalogue": [], "raw_path": str(tmp / "none.json")}), set())
        finally:
            shutil.rmtree(tmp, ignore_errors=True)


class RescoreTests(unittest.TestCase):
    """The committed wave re-scores under the current scorer without a tool run (the README's
    `--rescore` path): every record of every tool goes through score_run and aggregate_tool."""

    WAVE = BENCH / "results" / "2026-12-26-s2" / "results.json.gz"

    def test_the_committed_wave_rescores_under_the_current_scorer(self):
        import gzip
        if not self.WAVE.is_file():
            self.skipTest("the wave is not committed at this revision")
        with gzip.open(self.WAVE) as fh:
            wave = json.load(fh)
        fixtures = BENCH / "fixtures" / "ground_truth.json"
        self.assertTrue(fixtures.is_file(), "run gen_fixtures.py first")
        sites = json.loads(fixtures.read_text(encoding="utf-8"))["sites"]
        defects_by_id = {d["id"]: d for d in CATALOGUE["defects"]}
        coverage = mapping.load_webfold_coverage()
        extra = mapping.load_extra_map()
        baseline = scoring.load_clean_baseline(BENCH / "clean_baseline.json")
        for tool in ("webfold", "seomator", "squirrel", "isagentready"):
            records = [r for r in wave["records"] if r["tool"] == tool and r["ok"]]
            scored = []
            for rec in records:
                site_truth = sites[rec["site"]]
                cat = {c for c in rec["catalogue"]}
                scored.append(scoring.score_run(tool, rec["findings"], site_truth, defects_by_id, coverage, extra,
                                                cat, rec["site"], baseline=set(baseline.get(tool, {})),
                                                pages_audited=rec.get("pages_audited")))
            agg = scoring.aggregate_tool(tool, records, scored, defects_by_id, {})
            self.assertEqual(agg["ok_runs"], len(records))
            self.assertIsNotNone(agg["recall_all"], tool)
            if tool == "isagentready" and any(rec["catalogue"] for rec in records):
                # records scored before the tool had a catalogue carry none; a re-score re-reads
                # it from the raw output when that is present
                self.assertGreater(agg["claimed_pairs"], 0, "the proven checks are claimed")
                self.assertGreater(agg["clean_pages_unvisited"], 0, "it visits one page per site")
                self.assertIsNone(agg["per_site"]["pages-site"]["pages_per_s"], "no full crawl")
