#!/usr/bin/env python3
"""scripts/pm_context.py golden contract (record row 75, T1-port): the shared
product-marketing context file (`.agents/product-marketing.md`).

Measured contract (the upstream marketingskills format): header
`# Product Marketing Context`, `**Document version:** vN`,
`**Last updated:** date`; facts are `**Label:** value` lines under
`## Section` headings; read returns {"Section/Key": "value"}; a missing
file is not created (empty facts, exit 0); write --set "Section/Key=value"
replaces the matching line (or appends it to the section), bumps vN and
Last updated, adds a newest-first changelog line, and leaves untouched
sections byte-identical.
"""
import os
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPTS = os.path.join(os.path.dirname(HERE), "scripts")

SAMPLE = """# Product Marketing Context

**Document version:** v3
**Last updated:** 2026-01-01

## Goals

**Conversion action:** Sign up
**North star:** Weekly active teams

## Audience

**Primary:** Small teams shipping SEO

## Changelog

- v3 (2026-01-01) — seeded for the golden fixture
"""


def run(args, cwd):
    env = dict(os.environ, PYTHONIOENCODING="utf-8")
    return subprocess.run([sys.executable, os.path.join(SCRIPTS, "pm_context.py"), *args],
                          capture_output=True, text=True, encoding="utf-8", env=env, cwd=cwd)


class PmContext(unittest.TestCase):

    def setUp(self):
        self.repo = tempfile.mkdtemp(prefix="pm-repo-")
        self.path = os.path.join(self.repo, ".agents", "product-marketing.md")
        os.makedirs(os.path.dirname(self.path))

    def _write_sample(self):
        with open(self.path, "w", encoding="utf-8", newline="") as f:
            f.write(SAMPLE)

    def test_missing_file_is_not_created_and_read_says_empty(self):
        r = run(["read", "--repo", self.repo, "--json"], self.repo)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertFalse(os.path.exists(self.path), "read never creates the file")
        self.assertIn("没有", r.stdout, "read names the missing file plainly")

    def test_read_returns_section_key_facts(self):
        self._write_sample()
        r = run(["read", "--repo", self.repo, "--json"], self.repo)
        self.assertEqual(r.returncode, 0)
        self.assertIn("Goals/Conversion action", r.stdout)
        self.assertIn("Sign up", r.stdout)

    def test_write_replaces_only_the_matching_line(self):
        self._write_sample()
        r = run(["write", "--repo", self.repo, "--set", "Goals/Conversion action=Book a demo",
                 "--reason", "pricing test"], self.repo)
        self.assertEqual(r.returncode, 0, r.stderr)
        with open(self.path, encoding="utf-8") as f:
            out = f.read()
        self.assertIn("**Conversion action:** Book a demo", out)
        self.assertIn("**North star:** Weekly active teams", out)
        self.assertNotIn("Sign up", out)

    def test_write_bumps_version_and_changelog_newest_first(self):
        self._write_sample()
        run(["write", "--repo", self.repo, "--set", "Goals/Conversion action=Book a demo"], self.repo)
        with open(self.path, encoding="utf-8") as f:
            out = f.read()
        self.assertIn("**Document version:** v4", out)
        self.assertIn("## Changelog", out)
        self.assertLess(out.index("- v4 ("), out.index("- v3 ("), "changelog newest first")

    def test_write_appends_a_new_fact_to_its_section(self):
        self._write_sample()
        r = run(["write", "--repo", self.repo, "--set", "Goals/Second metric=Demos booked"], self.repo)
        self.assertEqual(r.returncode, 0, r.stderr)
        out = open(self.path, encoding="utf-8").read()
        self.assertIn("**Second metric:** Demos booked", out)
        self.assertIn("## Goals", out)

    def test_empty_placeholders_are_not_facts(self):
        with open(self.path, "w", encoding="utf-8") as f:
            f.write("# template\n\n## Goals\n\n**Conversion action:** TBD\n**North star:** -\n")
        r = run(["read", "--repo", self.repo, "--json"], self.repo)
        self.assertEqual(r.returncode, 0)
        self.assertNotIn("TBD", r.stdout)
        self.assertNotIn("North star", r.stdout)


if __name__ == "__main__":
    unittest.main()
