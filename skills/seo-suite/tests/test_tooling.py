#!/usr/bin/env python3
"""scripts/tooling.py: the webfold capability-routing registry (item 782).

Golden contract: the registry resolves the matrix, routes in-package scripts,
and reports unlanded capabilities as plain statuses naming their lane.
"""
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
PKG = os.path.dirname(HERE)
SCRIPTS = os.path.join(PKG, "scripts")
sys.path.insert(0, SCRIPTS)
import tooling  # noqa: E402


class Routing(unittest.TestCase):

    def test_in_package_scripts_resolve_to_argv(self):
        argv = tooling.step_argv("site_crawl.py", extra=["--help"])
        self.assertIsNotNone(argv)
        self.assertTrue(argv[1].endswith("scripts/site_crawl.py"))

    def test_unlanded_capabilities_return_none(self):
        for name in ("site_audit.py", "health_score.py", "prioritize.py", "envelope.py",
                     "monitor.py", "remediation.py", "plan.py", "product_scan.py"):
            self.assertFalse(tooling.is_in_package(name), "%s is not part of this slice" % name)
            self.assertIsNone(tooling.step_argv(name))

    def test_pending_message_names_lane_target_and_matrix(self):
        msg = tooling.pending_message("site_audit")
        self.assertIn("S2", msg)
        self.assertIn("T2", msg)
        self.assertIn("capability-matrix.json", msg)
        self.assertIn("seo-audit", msg, "site_audit carries the landed equivalent command")

    def test_registry_lanes_match_the_record(self):
        self.assertEqual(tooling.lane_of("site_audit"), "S2")
        self.assertEqual(tooling.lane_of("ste_lint"), "S1")
        self.assertEqual(tooling.lane_of("freshness"), "S1")
        self.assertEqual(tooling.lane_of("ga4_api"), "deferred")
        self.assertEqual(tooling.target_of("ste_lint"), "T1")
        self.assertEqual(tooling.status_of("site_audit"), "stable")

    def test_matrix_loads_from_the_package(self):
        m = tooling.matrix()
        self.assertEqual(len(m["entries"]), 141)
        self.assertEqual(m["port"]["of"], "everyinfra/seo-skills")

    def test_webfold_cli_detects_or_reports_absent(self):
        found = tooling.webfold_cli()
        self.assertTrue(found is None or found in ("webfold", "webfold-seo"))


if __name__ == "__main__":
    unittest.main()
