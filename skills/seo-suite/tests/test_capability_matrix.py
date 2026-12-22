#!/usr/bin/env python3
"""Capability-matrix parity (S7 governance, item 782).

The ported matrix is the single source of truth. Golden contract:

- 141 entries: 103 scripts + 25 templates + 13 trunk references, statuses
  carried unchanged from the source matrix (76 stable / 64 beta / 1 draft).
- Every entry names its landing target and lane (the record's mapping).
- MatrixFileCoverageTests: file<->row 1:1 for everything in the package —
  the shipped scripts, the 25 templates and the 13 trunk references.
- Every row's tests_file exists in this package (the port's golden runner).
"""
import json
import os
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
PKG = os.path.dirname(HERE)
SCRIPTS = os.path.join(PKG, "scripts")
sys.path.insert(0, SCRIPTS)

MATRIX = json.load(open(os.path.join(PKG, "data", "capability-matrix.json"), encoding="utf-8"))
ENTRIES = MATRIX["entries"]

TRUNK = {"references/content/geo-evidence.md", "references/monitoring/ci-gates.md",
         "references/monitoring/continuous-operations.md", "references/overview/capability-map.md",
         "references/overview/data-onboarding.md", "references/overview/data-source-contract.md",
         "references/overview/intake-checklists.md", "references/overview/intel-sources.md",
         "references/overview/multilingual-workflow.md", "references/overview/routing-rules.md",
         "references/overview/site-type-playbooks.md", "references/research/niubigeo-deep-read.md",
         "references/technical/deprecated-signals.md"}


class MatrixShape(unittest.TestCase):

    def test_141_entries_by_type(self):
        from collections import Counter
        types = Counter(e.get("type") for e in ENTRIES)
        self.assertEqual(dict(types), {"script": 103, "template": 25, "reference": 13})

    def test_statuses_carried(self):
        from collections import Counter
        statuses = Counter(e.get("status") for e in ENTRIES)
        self.assertEqual(dict(statuses), {"stable": 76, "beta": 64, "draft": 1})
        self.assertEqual(MATRIX["summary"]["stable"], 76)
        self.assertEqual(MATRIX["summary"]["beta"], 64)
        self.assertEqual(MATRIX["summary"]["draft"], 1)

    def test_port_block_pins_the_source(self):
        port = MATRIX["port"]
        self.assertEqual(port["of"], "everyinfra/seo-skills")
        self.assertEqual(port["commit"], "c8395223017149886d3af1f6855005745abe1882")
        self.assertIn("coverage record", port["record"])

    def test_every_entry_has_target_lane_and_ours(self):
        for e in ENTRIES:
            key = e.get("script") or e.get("path")
            self.assertTrue(e.get("target"), "entry missing target: %r" % key)
            self.assertTrue(e.get("lane"), "entry missing lane: %r" % key)
            self.assertTrue(e.get("ours"), "entry missing ours: %r" % key)

    def test_record_row_numbers_cover_all_scripts(self):
        nums = sorted(e["record_row"] for e in ENTRIES if e.get("type") == "script")
        self.assertEqual(nums, list(range(1, 104)))


class MatrixFileCoverageTests(unittest.TestCase):
    """Matrix <-> package files, both directions (niubigeo N10 governance)."""

    def _in_package_scripts(self):
        return sorted(f for f in os.listdir(SCRIPTS) if f.endswith(".py"))

    def test_every_in_package_script_maps_to_one_row(self):
        for f in self._in_package_scripts():
            if f == "tooling.py":
                continue  # ours: the routing registry, not an upstream capability
            rows = [e for e in ENTRIES if e.get("script") == f]
            self.assertEqual(len(rows), 1, "%s: %d matrix rows" % (f, len(rows)))

    def test_every_row_marked_for_the_package_has_its_file(self):
        for e in ENTRIES:
            script = e.get("script")
            if not script:
                continue
            ships = e.get("target") in ("T1", "T1 + T3") or e.get("also_in_package")
            if ships:
                self.assertTrue(os.path.isfile(os.path.join(SCRIPTS, script)),
                                "%s marked for this package but missing" % script)

    def test_t1_data_rows_name_their_landed_data_file(self):
        for e in ENTRIES:
            if e.get("type") == "script" and e.get("target", "").startswith("T1-data"):
                self.assertTrue(e.get("data_file") or e.get("also_in_package"),
                                "%s: T1-data row must name its data file or ship its script" % e["script"])
                if e.get("data_file"):
                    self.assertTrue(os.path.isfile(os.path.join(PKG, e["data_file"])),
                                    "%s: data file missing" % e["data_file"])

    def test_templates_one_to_one(self):
        rows = {e["path"] for e in ENTRIES if e.get("type") == "template"}
        files = set()
        for base, _dirs, names in os.walk(os.path.join(PKG, "templates")):
            for n in names:
                if n.endswith(".md"):
                    files.add(os.path.relpath(os.path.join(base, n), PKG))
        self.assertEqual(rows, files, "template rows and files must match 1:1")

    def test_trunk_references_one_to_one(self):
        rows = {e["path"] for e in ENTRIES if e.get("type") == "reference"}
        self.assertEqual(rows, TRUNK, "the 13 trunk reference rows match the record's A3 list")
        for p in rows:
            self.assertTrue(os.path.isfile(os.path.join(PKG, p)), "%s missing" % p)

    def test_also_in_package_rows_keep_their_engine_target(self):
        for e in ENTRIES:
            if e.get("also_in_package"):
                self.assertIn(e["target"], ("T2", "T3", "T3 + T2", "T2 + T3", "T1-data + T3", "T1-data + T2"),
                              "%s: library dependency must keep its engine target" % e["script"])

    def test_workflow_library_dependencies_ship(self):
        need = {"site_crawl.py", "sitemap_audit.py", "hreflang_cluster.py", "gsc_api.py",
                "notify.py", "lifecycle.py", "loops.py"}
        files = set(self._in_package_scripts())
        self.assertTrue(need <= files, "missing workflow-layer libraries: %s" % sorted(need - files))

    def test_deferred_rows_carry_reasons(self):
        deferred = [e for e in ENTRIES if e.get("lane") == "deferred"]
        self.assertEqual(len(deferred), 2, "record defers exactly rows 58 and 87")
        for e in deferred:
            self.assertTrue(e.get("deferred_reason"), "%s lacks its recorded reason" % e["script"])

    def test_pending_rows_name_lanes(self):
        for e in ENTRIES:
            if e.get("type") == "script" and not e.get("also_in_package") \
                    and not e["target"].startswith("T1"):
                self.assertRegex(e["lane"], r"^S[234]|deferred|S1\(data\)",
                                 "%s lane must name its lane" % e["script"])


class MatrixTestsFileTests(unittest.TestCase):
    """Every row names a test file that exists in this package."""

    def test_tests_file_exists(self):
        for e in ENTRIES:
            tf = e.get("tests_file")
            if e.get("type") == "script":
                self.assertTrue(tf, "script row without tests_file: %r" % e.get("script"))
            if tf:
                self.assertTrue(os.path.isfile(os.path.join(PKG, tf)),
                                "%s: tests_file %s missing" % (e.get("script") or e.get("path"), tf))

    def test_script_rows_keep_source_provenance(self):
        for e in ENTRIES:
            if e.get("type") == "script" and e.get("source_tests_file"):
                self.assertTrue(e["source_tests_file"].startswith("tests/"),
                                e["source_tests_file"])


if __name__ == "__main__":
    unittest.main()
