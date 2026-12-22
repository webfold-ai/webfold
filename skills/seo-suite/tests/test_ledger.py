#!/usr/bin/env python3
"""S7 governance: the per-file ledger (LEDGER.md) accounts every carried and
authored surface with zero unexplained rows (item 782, record §1.8/§1.9).
"""
import os
import re
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
PKG = os.path.dirname(HERE)
LEDGER = os.path.join(PKG, "LEDGER.md")


class Ledger(unittest.TestCase):

    def _body(self):
        return open(LEDGER, encoding="utf-8").read()

    def test_ledger_exists(self):
        self.assertTrue(os.path.isfile(LEDGER))

    def test_tier_g_and_h_sections_present(self):
        body = self._body()
        self.assertIn("Tier G", body)
        self.assertIn("Tier H", body)

    def test_every_market_portal_is_accounted(self):
        body = self._body()
        portals = sorted(f for f in os.listdir(os.path.join(PKG, "references", "markets"))
                         if f.endswith(".md"))
        self.assertEqual(len(portals), 18)
        for p in portals:
            self.assertIn(p, body, "%s must appear in the ledger" % p)

    def test_templates_are_accounted(self):
        body = self._body()
        tdir = os.path.join(PKG, "templates")
        count = sum(1 for base, _d, files in os.walk(tdir) for f in files if f.endswith(".md"))
        self.assertEqual(count, 25)
        self.assertIn("templates", body)

    def test_no_unexplained_markers(self):
        body = self._body()
        self.assertNotRegex(body, r"\bTODO\b|\bTBD\b|\bFIXME\b|\?\?\?",
                            "the ledger never ships an unexplained row")

    def test_language_policy_named(self):
        body = self._body()
        self.assertIn("source-language", body.lower(), "the carried-language state is named per policy")

    def test_upstream_examples_accounted(self):
        body = self._body()
        self.assertIn("examples", body)
        self.assertIn("CONVENTIONS", body)


if __name__ == "__main__":
    unittest.main()
