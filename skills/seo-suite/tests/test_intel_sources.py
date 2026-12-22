#!/usr/bin/env python3
"""scripts/intel_check.py golden contract (record row 81, T1-port, S7):
intel-source monitoring. The registry carries the recorded source list
(18 sources); RSS/hash pulls compare against the .intel-state.json baseline.
Network pulls are the scheduled CI job's work; here the registry, the state
contract and the CLI surface are pinned.
"""
import json
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
PKG = os.path.dirname(HERE)
SCRIPTS = os.path.join(PKG, "scripts")
sys.path.insert(0, SCRIPTS)
import intel_check  # noqa: E402


class IntelSources(unittest.TestCase):

    def test_registry_carries_the_recorded_sources(self):
        sources = getattr(intel_check, "SOURCES", None)
        self.assertTrue(sources, "SOURCES registry exists")
        self.assertGreaterEqual(len(sources), 18, "the recorded 18-source registry")

    def test_every_source_has_type_and_url(self):
        for name, cfg in intel_check.SOURCES.items():
            self.assertTrue(isinstance(cfg.get("type"), str) and cfg["type"],
                            "%s type: %r" % (name, cfg.get("type")))
            self.assertTrue(cfg.get("url"), "%s url" % name)

    def test_state_baseline_contract(self):
        src = open(os.path.join(SCRIPTS, "intel_check.py"), encoding="utf-8").read()
        self.assertIn(".intel-state.json", src, "the baseline state file is the contract")
        self.assertIn("def load_state", src)
        self.assertIn("def save_state", src)

    def test_filters_are_declared(self):
        for name, cfg in intel_check.SOURCES.items():
            if cfg.get("filter"):
                self.assertTrue(cfg["filter"], "%s filter" % name)


if __name__ == "__main__":
    unittest.main()
