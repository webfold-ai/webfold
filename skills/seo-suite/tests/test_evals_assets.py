#!/usr/bin/env python3
"""Tier D: the ported eval assets (5 scenario suites + the harness) are in
place and well-formed (item 782).
"""
import json
import os
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
PKG = os.path.dirname(HERE)
EVALS = os.path.join(PKG, "evals")

SUITES = ["start-first-screen", "start-small-task", "teach-check-confirm-first",
          "teach-deny-rule", "weekly-respects-deny"]


class EvalSuites(unittest.TestCase):

    def test_five_suites_ported(self):
        for s in SUITES:
            self.assertTrue(os.path.isdir(os.path.join(EVALS, s)), s)

    def test_each_suite_has_prompt_and_graders(self):
        for s in SUITES:
            d = os.path.join(EVALS, s)
            self.assertTrue(os.path.isfile(os.path.join(d, "prompt.md")), s)
            graders = os.path.join(d, "graders")
            self.assertTrue(os.path.isdir(graders) and os.listdir(graders), s + " graders")

    def test_harness_ported(self):
        for f in ("harness.py", "fast_checks.py", "plugin_suite_check.py", "scenarios.json"):
            self.assertTrue(os.path.isfile(os.path.join(EVALS, "harness", f)), f)

    def test_scenarios_parse(self):
        for f in ("scenarios.json", "scenarios_hard.json"):
            data = json.load(open(os.path.join(EVALS, "harness", f), encoding="utf-8"))
            self.assertTrue(data, f)


if __name__ == "__main__":
    unittest.main()
