"""is-agent-ready adapter for bench/seo-audit-bench (Orca item 898, slice 1).

The tool: erkamyaman/is-agent-ready (MIT), a page and discovery auditor. It
audits the page it is given plus the origin's discovery paths (robots.txt,
sitemap.xml, llms.txt, the well-known agent surfaces) and never crawls, so
``max_pages`` does not apply; it is accepted and recorded for the contract.

Licence: the upstream tool is MIT (Copyright (c) 2026 Erkam Yaman,
erkamyaman). This adapter drives the upstream binary itself, so its output is
used under that licence and is never republished as ours.

One adapter run makes two measured subprocess invocations of the same binary
against the same URL, because the tool's category selection replaces the
default audit's output instead of extending it:

  1. the default audit (``--json``): pages, discovery paths, agent card, auth,
     Poppy and sign-up metadata;
  2. the category audit (``--seo --aeo --geo --json``): the SEO, AEO and GEO
     per-page fields (which include ``robotsAllowed`` per search bot, so the
     robots-policy checks are covered here, not by the default audit).

Both invocations end with exit code 0 or 1 (the tool exits 1 when the audit
found something wrong, per its own usage text); anything else is an error for
that run. Wall, CPU and peak-RSS figures are summed over the two invocations;
the tree figures are the max. ``raw_path`` points at the default audit's raw
JSON; the category audit's raw JSON sits beside it with a
``.categories.json`` suffix.

Rule ids are prefixed ``isagentready:`` and derived from the tool's JSON
fields. The tool itself reports no severities; the mapping below is the
adapter's and is fixed here: ``error`` = an element that must be there is
missing, wrong or blocked; ``warning`` = a gap a well-built page should not
have; ``info`` = an optional surface that is absent, or an observation. An
optional surface the site does not have (agent card, auth, Poppy, the
well-known discovery files, a Markdown twin) is reported as ``info`` and never
as a failure - the same honesty rule the comparison lane's brief sets for
lifted signals. Not every upstream field becomes a finding: ``webmcpHint``,
``discoveryLink``, ``cfRay``, ``infrastructure`` and ``server`` are recorded in
the raw JSON and left unmapped (observations without a defect semantics in the
bench's catalogue).

The test at the bottom runs the adapter against the bench's ``clean-site``
fixture through the real fixture server when ``ISAGENTREADY_BIN`` names a
binary, and always runs the pure parse checks. Run from the bench directory::

    ISAGENTREADY_BIN=/path/to/is-agent-ready python3 -m unittest tools.isagentready -v
"""
from __future__ import annotations

import json
import os
import urllib.parse
import unittest
from pathlib import Path

from tools.common import BENCH_DIR, CERT_PATH, child_env, result_template, run_measured, tail

NAME = "isagentready"
CATEGORIES_SUFFIX = ".categories.json"

# Discovery paths the default audit probes, and the rule each absent one maps to.
DISCOVERY_RULES = {
    "/robots.txt": ("isagentready:robots-txt-missing", "error"),
    "/sitemap.xml": ("isagentready:sitemap-missing", "error"),
    "/llms.txt": ("isagentready:llms-txt-absent", "warning"),
    "/llms-full.txt": ("isagentready:llms-full-txt-absent", "info"),
    "/.well-known/search?q=about": ("isagentready:search-endpoint-absent", "info"),
    "/.well-known/agent-readiness.json": ("isagentready:agent-readiness-json-absent", "info"),
    "/.well-known/api-catalog": ("isagentready:api-catalog-absent", "info"),
    "/.well-known/ai-catalog.json": ("isagentready:ai-catalog-absent", "info"),
    "/.well-known/mcp/server-card.json": ("isagentready:mcp-server-card-absent", "info"),
    "/.well-known/agent-skills/index.json": ("isagentready:agent-skills-absent", "info"),
}

SEVERITY_ALIASES = {"error", "warning", "info"}


def trust_bundle() -> str:
    """CA bundle for the is-agent-ready child: system roots plus the benchmark certificate.

    The tool's HTTP client is reqwest with its default TLS stack, which honours
    SSL_CERT_FILE. Verification stays on.
    """
    system = None
    for candidate in ("/etc/ssl/certs/ca-certificates.crt", "/etc/pki/tls/certs/ca-bundle.crt"):
        if os.path.isfile(candidate):
            system = Path(candidate)
            break
    bundle = BENCH_DIR / ".certs" / "isagentready-ca-bundle.pem"
    parts = [system.read_text(encoding="utf-8", errors="replace")] if system else []
    parts.append(CERT_PATH.read_text(encoding="utf-8"))
    bundle.write_text("\n".join(parts), encoding="utf-8")
    return str(bundle)


def build_command(binary: str, url: str, categories: bool) -> list[str]:
    cmd = [binary, "audit", url, "--json"]
    if categories:
        cmd += ["--seo", "--aeo", "--geo"]
    return cmd


def _site_url(url: str) -> str:
    """The origin root, which is what discovery findings are attributed to."""
    parts = urllib.parse.urlsplit(url)
    return urllib.parse.urlunsplit((parts.scheme, parts.netloc, "/", "", ""))


def _finding(rule: str, url: str | None, severity: str, message: str) -> dict:
    return {
        "rule": rule,
        "url": url,
        "severity": severity if severity in SEVERITY_ALIASES else "info",
        "message": message,
    }


def parse_default(doc: dict) -> tuple[list[dict], int | None]:
    """Findings from the default audit's JSON: discovery, markdown negotiation, agent surfaces."""
    findings: list[dict] = []
    site = doc.get("base")
    discovery = doc.get("discovery", {})
    for path, rule in DISCOVERY_RULES.items():
        entry = discovery.get(path)
        if entry is None:
            continue
        status = entry.get("status")
        if status == 404 or (isinstance(status, int) and status >= 400):
            findings.append(_finding(rule[0], site, rule[1], f"{path} answered {status}"))
        elif path == "/robots.txt":
            if entry.get("rules") is False:
                findings.append(_finding("isagentready:robots-unparseable", site, "warning",
                                         "robots.txt answered but carries no parseable rules"))
            if entry.get("aiBotRules") is False:
                findings.append(_finding("isagentready:robots-no-ai-rules", site, "info",
                                         "robots.txt carries no AI bot rules"))
    for page in doc.get("pages", []):
        url = page.get("url") or site
        if page.get("markdown") is False:
            findings.append(_finding("isagentready:markdown-twin-absent", url, "info",
                                     "the page serves no Markdown twin (Accept: text/markdown)"))
        elif page.get("markdown") is True and page.get("alternateMatches") is False:
            findings.append(_finding("isagentready:markdown-twin-mismatch", url, "warning",
                                     "the Markdown alternate does not match the page"))
        if page.get("htmlVaries") is True:
            findings.append(_finding("isagentready:markdown-html-varies", url, "error",
                                     "HTML responses differ between agent and browser requests"))
        if page.get("varies") is True:
            findings.append(_finding("isagentready:html-varies-by-agent", url, "warning",
                                     "responses vary with the request's agent"))
        if page.get("searchAdvertised") is False:
            findings.append(_finding("isagentready:search-not-advertised", url, "info",
                                     "no agent search endpoint is advertised"))
    a2a = doc.get("a2a", {})
    if a2a.get("found") is False:
        findings.append(_finding("isagentready:a2a-card-absent", site, "info",
                                 f"no A2A agent card (status {a2a.get('status')})"))
    auth = doc.get("auth", {})
    if auth.get("found") is False:
        findings.append(_finding("isagentready:auth-md-absent", site, "info", "no /auth.md"))
    poppy = doc.get("poppy", {})
    if poppy.get("found") is False:
        findings.append(_finding("isagentready:poppy-absent", site, "info",
                                 f"no Poppy discovery (status {poppy.get('status')})"))
    pages = doc.get("pages")
    return findings, (len(pages) if isinstance(pages, list) else None)


def parse_categories(doc: dict) -> tuple[list[dict], int | None]:
    """Findings from the --seo --aeo --geo audit's JSON, per audited page entry."""
    findings: list[dict] = []
    seen = 0
    for entry in doc.get("seo", []):
        seen += 1
        url = entry.get("url")
        title = entry.get("title")
        if title is None or (isinstance(title, str) and not title.strip()):
            findings.append(_finding("isagentready:seo-title-missing", url, "error", "the page has no title"))
        description = entry.get("description")
        if description is None or (isinstance(description, str) and not description.strip()):
            findings.append(_finding("isagentready:seo-description-missing", url, "error",
                                     "the page has no meta description"))
        h1 = entry.get("h1")
        if not h1:
            findings.append(_finding("isagentready:seo-h1-missing", url, "warning", "the page has no h1"))
        if entry.get("canonical") is None:
            findings.append(_finding("isagentready:seo-canonical-missing", url, "warning",
                                     "the page has no canonical link"))
        if entry.get("googlebotAllowed") is False:
            findings.append(_finding("isagentready:seo-googlebot-blocked", url, "error",
                                     "robots.txt disallows Googlebot"))
        if entry.get("noindex") is True:
            findings.append(_finding("isagentready:seo-noindex", url, "error", "the page carries noindex"))
        if entry.get("sitemapListed") is False:
            findings.append(_finding("isagentready:seo-not-in-sitemap", url, "warning",
                                     "the page is not listed in sitemap.xml"))
        alt = entry.get("imagesMissingAlt")
        if isinstance(alt, int) and alt > 0:
            findings.append(_finding("isagentready:seo-images-missing-alt", url, "warning",
                                     f"{alt} images have no alt text"))
        for note in entry.get("review") or []:
            findings.append(_finding("isagentready:seo-review", url, "info", str(note)))
    for entry in doc.get("aeo", []):
        seen += 1
        url = entry.get("url")
        allowed = entry.get("robotsAllowed") or {}
        for bot, ok in allowed.items():
            if ok is False:
                findings.append(_finding("isagentready:aeo-searchbot-blocked", url, "warning",
                                         f"robots.txt blocks the answer bot {bot}"))
        if entry.get("googleSnippetRestricted") is True:
            findings.append(_finding("isagentready:aeo-snippet-restricted", url, "warning",
                                     "robots.txt restricts Google's answer snippets"))
        paragraphs = entry.get("paragraphs")
        lead = entry.get("lead")
        if paragraphs == 0 or lead is None or (isinstance(lead, str) and not lead.strip()):
            findings.append(_finding("isagentready:aeo-no-lead-passage", url, "warning",
                                     "the page has no extractable lead passage for answers"))
        invalid = entry.get("invalidJsonLd")
        if isinstance(invalid, int) and invalid > 0:
            findings.append(_finding("isagentready:aeo-json-ld-invalid", url, "error",
                                     f"{invalid} JSON-LD blocks fail to parse"))
        for note in entry.get("review") or []:
            findings.append(_finding("isagentready:aeo-review", url, "info", str(note)))
    for entry in doc.get("geo", []):
        seen += 1
        url = entry.get("url")
        fields = entry.get("structuredFields") or []
        if not any(f in ("publisher", "author") for f in fields):
            findings.append(_finding("isagentready:geo-no-attribution", url, "info",
                                     "JSON-LD names no publisher or author for attribution"))
        if entry.get("timeElements") == 0:
            findings.append(_finding("isagentready:geo-no-time-elements", url, "info",
                                     "the page carries no machine-readable time element"))
        for note in entry.get("review") or []:
            findings.append(_finding("isagentready:geo-review", url, "info", str(note)))
    return findings, seen


def evaluated_rules(default_doc: dict | None, categories_doc: dict | None) -> set[str]:
    """The rule ids the two parse functions judged on this run, whether or not they fired.

    This is the tool's rule catalogue for the bench's claim test (mapping.claimed): a defect is
    claimed by is-agent-ready when one of its ``isagentready:`` ids is among the rules the tool
    evaluated here. The function mirrors ``parse_default`` and ``parse_categories`` field by field,
    so a rule counts as evaluated exactly when its field was present in the tool's output; a test
    keeps the two in step.
    """
    rules: set[str] = set()
    doc = default_doc or {}
    discovery = doc.get("discovery", {})
    for path, rule in DISCOVERY_RULES.items():
        if path in discovery:
            rules.add(rule[0])
    robots = discovery.get("/robots.txt")
    if isinstance(robots, dict):
        if "rules" in robots:
            rules.add("isagentready:robots-unparseable")
        if "aiBotRules" in robots:
            rules.add("isagentready:robots-no-ai-rules")
    for page in doc.get("pages", []):
        if "markdown" in page:
            rules.add("isagentready:markdown-twin-absent")
            rules.add("isagentready:markdown-twin-mismatch")
        if "htmlVaries" in page:
            rules.add("isagentready:markdown-html-varies")
        if "varies" in page:
            rules.add("isagentready:html-varies-by-agent")
        if "searchAdvertised" in page:
            rules.add("isagentready:search-not-advertised")
    for key, rule in (("a2a", "isagentready:a2a-card-absent"), ("auth", "isagentready:auth-md-absent"),
                      ("poppy", "isagentready:poppy-absent")):
        if "found" in (doc.get(key) or {}):
            rules.add(rule)
    cat = categories_doc or {}
    for entry in cat.get("seo", []):
        for key, rule in (("title", "isagentready:seo-title-missing"),
                          ("description", "isagentready:seo-description-missing"),
                          ("h1", "isagentready:seo-h1-missing"),
                          ("canonical", "isagentready:seo-canonical-missing"),
                          ("googlebotAllowed", "isagentready:seo-googlebot-blocked"),
                          ("noindex", "isagentready:seo-noindex"),
                          ("sitemapListed", "isagentready:seo-not-in-sitemap"),
                          ("imagesMissingAlt", "isagentready:seo-images-missing-alt"),
                          ("review", "isagentready:seo-review")):
            if key in entry:
                rules.add(rule)
    for entry in cat.get("aeo", []):
        for key, rule in (("robotsAllowed", "isagentready:aeo-searchbot-blocked"),
                          ("googleSnippetRestricted", "isagentready:aeo-snippet-restricted"),
                          ("invalidJsonLd", "isagentready:aeo-json-ld-invalid"),
                          ("review", "isagentready:aeo-review")):
            if key in entry:
                rules.add(rule)
        if "paragraphs" in entry or "lead" in entry:
            rules.add("isagentready:aeo-no-lead-passage")
    for entry in cat.get("geo", []):
        for key, rule in (("structuredFields", "isagentready:geo-no-attribution"),
                          ("timeElements", "isagentready:geo-no-time-elements"),
                          ("review", "isagentready:geo-review")):
            if key in entry:
                rules.add(rule)
    return rules


def run(url: str, max_pages: int, out_dir: Path, timeout: int = 600) -> dict:
    """Two measured invocations of is-agent-ready against one URL, folded into the common shape."""
    out_dir = Path(out_dir).resolve()
    res = result_template()
    raw_path = out_dir / "isagentready-raw.json"
    res["raw_path"] = str(raw_path)
    binary = os.environ.get("ISAGENTREADY_BIN", "")
    if not binary:
        res["error"] = ("ISAGENTREADY_BIN is not set; point it at the is-agent-ready binary "
                        "(cargo build --release --locked in a checkout of erkamyaman/is-agent-ready)")
        return res
    if not (os.path.isfile(binary) and os.access(binary, os.X_OK)):
        res["error"] = (f"ISAGENTREADY_BIN={binary} is not an executable file; build it with "
                        "cargo build --release --locked in the upstream checkout")
        return res
    stdout = out_dir / "isagentready-stdout.json"
    stderr = out_dir / "isagentready-stderr.txt"
    cat_stdout = out_dir / "isagentready-categories-stdout.json"
    env = child_env({"SSL_CERT_FILE": trust_bundle(), "SSL_CERT_DIR": "/etc/ssl/certs"})
    total_wall = total_cpu = 0.0
    peak = None
    tree_peak = tree_procs = None
    findings: list[dict] = []
    pages: int | None = None
    ok = True
    for categories, out_name in ((False, stdout), (True, cat_stdout)):
        cmd = build_command(binary, url, categories)
        tag = "cat" if categories else "default"
        err_path = stderr.with_suffix("." + tag + ".txt")
        measured = run_measured(cmd, out_dir, out_name, err_path, env=env, timeout=timeout)
        total_wall += measured["wall_s"] or 0.0
        total_cpu += measured["cpu_s"] or 0.0
        if measured["peak_rss_mb"] is not None:
            peak = measured["peak_rss_mb"] if peak is None else max(peak, measured["peak_rss_mb"])
        if measured["tree_peak_rss_mb"] is not None:
            tree_peak = measured["tree_peak_rss_mb"] if tree_peak is None else max(tree_peak, measured["tree_peak_rss_mb"])
        if measured["tree_max_procs"] is not None:
            tree_procs = measured["tree_max_procs"] if tree_procs is None else max(tree_procs, measured["tree_max_procs"])
        if measured.get("spawn_error"):
            res["error"] = measured["spawn_error"]
            return res
        if measured["timed_out"]:
            res["error"] = f"timed out after {timeout} s (categories={categories})"
            return res
        if measured["exit_code"] not in (0, 1):
            res["error"] = (f"exit {measured['exit_code']} (categories={categories}): "
                            f"{tail(err_path, 800)}")
            return res
        try:
            raw = out_name.read_bytes()
            doc = json.loads(raw.decode("utf-8"))
        except (OSError, json.JSONDecodeError, UnicodeDecodeError) as exc:
            res["error"] = f"unparseable JSON on stdout (categories={categories}): {exc}"
            return res
        if categories:
            cat_path = out_dir / ("isagentready-raw" + CATEGORIES_SUFFIX)
            cat_path.write_bytes(raw)
            found, _ = parse_categories(doc)
        else:
            raw_path.write_bytes(raw)
            found, pages = parse_default(doc)
        findings.extend(found)
        if doc.get("ok") is not True:
            ok = False
    res.update({
        "exit_code": 0 if ok else 1,
        "wall_s": round(total_wall, 3),
        "cpu_s": round(total_cpu, 3),
        "peak_rss_mb": peak,
        "tree_peak_rss_mb": tree_peak,
        "tree_max_procs": tree_procs,
        "timed_out": False,
    })
    res["findings"] = findings
    res["pages_audited"] = pages
    res["ok"] = ok
    return res


# ---------------------------------------------------------------------------
# Tests. The parse tests always run; the fixture test needs the binary.

CANNED_DEFAULT = {
    "base": "https://127.0.0.1:9/",
    "ok": True,
    "discovery": {
        "/robots.txt": {"status": 404, "type": "text/html"},
        "/sitemap.xml": {"status": 200, "type": "application/xml"},
        "/llms.txt": {"status": 200, "type": "text/plain"},
    },
    "pages": [{
        "path": "/", "markdown": False, "varies": False, "htmlVaries": False,
        "alternateMatches": False, "searchAdvertised": False,
    }],
    "a2a": {"found": False, "status": 404},
    "auth": {"found": False},
    "poppy": {"found": False, "status": 404},
}

CANNED_CATEGORIES = {
    "ok": True,
    "seo": [{"url": "https://127.0.0.1:9/", "title": None, "description": "d", "h1": ["H"],
             "canonical": None, "googlebotAllowed": False, "noindex": False,
             "sitemapListed": False, "imagesMissingAlt": 0, "review": []}],
    "aeo": [{"url": "https://127.0.0.1:9/", "robotsAllowed": {"OAI-SearchBot": False,
             "PerplexityBot": True, "Claude-SearchBot": True},
             "googleSnippetRestricted": False, "paragraphs": 3, "lead": "Some lead",
             "invalidJsonLd": 0, "schemaTypes": ["WebSite"], "review": []}],
    "geo": [{"url": "https://127.0.0.1:9/", "structuredFields": ["publisher"],
             "externalDomains": [], "timeElements": 1, "review": []}],
}


class ParseTests(unittest.TestCase):
    def test_every_emitted_rule_is_an_evaluated_rule(self) -> None:
        """The catalogue mirrors the parsers: nothing the parsers emit may be outside it."""
        for default_doc, categories_doc in ((CANNED_DEFAULT, CANNED_CATEGORIES),
                                             (CANNED_DEFAULT, {}), ({}, CANNED_CATEGORIES)):
            emitted = ({f["rule"] for f in parse_default(default_doc)[0]}
                       | {f["rule"] for f in parse_categories(categories_doc)[0]})
            evaluated = evaluated_rules(default_doc, categories_doc)
            self.assertTrue(emitted <= evaluated, sorted(emitted - evaluated))
        # the five checks the bench maps for is-agent-ready are all evaluated on the canned clean output
        self.assertTrue({"isagentready:robots-txt-missing", "isagentready:sitemap-missing",
                         "isagentready:llms-txt-absent", "isagentready:seo-googlebot-blocked",
                         "isagentready:aeo-searchbot-blocked"} <= evaluated_rules(CANNED_DEFAULT, CANNED_CATEGORIES))
        # a run whose categories audit is absent evaluated none of its rules
        self.assertNotIn("isagentready:seo-googlebot-blocked", evaluated_rules(CANNED_DEFAULT, None))

    def test_supported_positive_and_clean_controls(self) -> None:
        """The five checks the bench claims for is-agent-ready: a positive shape each, quiet on the clean shape."""
        def shapes(default_over, categories_over, aeo_over=None):
            d = json.loads(json.dumps(CANNED_DEFAULT)); c = json.loads(json.dumps(CANNED_CATEGORIES))
            d["discovery"].update(default_over); c["seo"][0].update(categories_over)
            if aeo_over is not None:
                c["aeo"][0].update(aeo_over)
            return {f["rule"] for f in parse_default(d)[0]} | {f["rule"] for f in parse_categories(c)[0]}
        clean = shapes({"/robots.txt": {"status": 200}, "/sitemap.xml": {"status": 200}, "/llms.txt": {"status": 200}},
                       {"googlebotAllowed": True}, {"robotsAllowed": {"OAI-SearchBot": True, "PerplexityBot": True}})
        for rule in ("isagentready:robots-txt-missing", "isagentready:sitemap-missing", "isagentready:llms-txt-absent",
                     "isagentready:seo-googlebot-blocked", "isagentready:aeo-searchbot-blocked"):
            self.assertNotIn(rule, clean, rule)
        self.assertIn("isagentready:robots-txt-missing", shapes({"/robots.txt": {"status": 404}}, {}))
        self.assertIn("isagentready:sitemap-missing", shapes({"/sitemap.xml": {"status": 404}}, {}))
        self.assertIn("isagentready:llms-txt-absent", shapes({"/llms.txt": {"status": 404}}, {}))
        self.assertIn("isagentready:seo-googlebot-blocked", shapes({}, {"googlebotAllowed": False}))
        self.assertIn("isagentready:aeo-searchbot-blocked", shapes({}, {}))

    def test_default_parse_rules_and_severities(self) -> None:
        findings, pages = parse_default(CANNED_DEFAULT)
        rules = {f["rule"]: f for f in findings}
        self.assertEqual(pages, 1)
        self.assertEqual(rules["isagentready:robots-txt-missing"]["severity"], "error")
        self.assertEqual(rules["isagentready:robots-txt-missing"]["url"], "https://127.0.0.1:9/")
        self.assertEqual(rules["isagentready:markdown-twin-absent"]["severity"], "info")
        self.assertEqual(rules["isagentready:a2a-card-absent"]["severity"], "info")
        # sitemap and llms.txt answered 200: no findings for them.
        self.assertNotIn("isagentready:sitemap-missing", rules)
        self.assertNotIn("isagentready:llms-txt-absent", rules)

    def test_category_parse_rules(self) -> None:
        findings, seen = parse_categories(CANNED_CATEGORIES)
        rules = {f["rule"]: f for f in findings}
        self.assertEqual(seen, 3)
        self.assertEqual(rules["isagentready:seo-title-missing"]["severity"], "error")
        self.assertEqual(rules["isagentready:seo-canonical-missing"]["severity"], "warning")
        self.assertEqual(rules["isagentready:seo-googlebot-blocked"]["severity"], "error")
        self.assertEqual(rules["isagentready:seo-not-in-sitemap"]["severity"], "warning")
        self.assertEqual(rules["isagentready:aeo-searchbot-blocked"]["severity"], "warning")
        self.assertIn("OAI-SearchBot", rules["isagentready:aeo-searchbot-blocked"]["message"])
        self.assertNotIn("isagentready:aeo-json-ld-invalid", rules)
        self.assertNotIn("isagentready:geo-no-attribution", rules)


class FixtureRunTests(unittest.TestCase):
    """One measured adapter run against the bench's clean-site fixture (needs the binary)."""

    def setUp(self) -> None:
        if not os.environ.get("ISAGENTREADY_BIN"):
            self.skipTest("ISAGENTREADY_BIN is not set")

    def test_clean_site_run(self) -> None:
        import tempfile

        sys_path = str(BENCH_DIR)
        if sys_path not in __import__("sys").path:
            __import__("sys").path.insert(0, sys_path)
        from serve import FixtureServer  # noqa: PLC0415 - test-time import

        with tempfile.TemporaryDirectory() as tmp:
            with FixtureServer(BENCH_DIR / "fixtures" / "clean-site", port=0, tls=True,
                               alt_base=None).start() as server:
                res = run(server.base + "/", 200, Path(tmp))
            self.assertTrue(res["ok"], res.get("error"))
            self.assertIsNone(res["error"])
            self.assertGreaterEqual(res["pages_audited"], 1)
            self.assertTrue(Path(res["raw_path"]).is_file())
            self.assertTrue((Path(res["raw_path"]).parent / ("isagentready-raw" + CATEGORIES_SUFFIX)).is_file())
            for finding in res["findings"]:
                self.assertIn(finding["severity"], SEVERITY_ALIASES)
                self.assertTrue(finding["rule"].startswith("isagentready:"))
            # The clean site serves robots.txt, sitemap.xml and llms.txt: none of the
            # three may be reported missing.
            rules = {f["rule"] for f in res["findings"]}
            self.assertNotIn("isagentready:robots-txt-missing", rules)
            self.assertNotIn("isagentready:sitemap-missing", rules)
            self.assertNotIn("isagentready:llms-txt-absent", rules)


if __name__ == "__main__":
    unittest.main()
