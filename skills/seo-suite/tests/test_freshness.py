#!/usr/bin/env python3
"""scripts/freshness.py golden contract (record row 60, T1-port): evidence
freshness scan of markdown header date markers.

Updated: YYYY-MM-DD / verified_at / 建于 / 复核于 in the header (default first
40 lines); >90 days stale; future dates error.
"""
import os
import subprocess
import sys
import tempfile
import unittest
from datetime import date, timedelta

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPTS = os.path.join(os.path.dirname(HERE), "scripts")

TODAY = (date.today() - timedelta(days=1)).isoformat()  # inside the 90-day window
STALE = (date.today() - timedelta(days=200)).isoformat()  # beyond 90 days
FUTURE = (date.today() + timedelta(days=400)).isoformat()


def run(args):
    env = dict(os.environ, PYTHONIOENCODING="utf-8")
    return subprocess.run([sys.executable, os.path.join(SCRIPTS, "freshness.py"), *args],
                          capture_output=True, text=True, encoding="utf-8", env=env)


class Freshness(unittest.TestCase):

    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="freshness-")

    def _write(self, name, date_line):
        with open(os.path.join(self.dir, name), "w", encoding="utf-8") as f:
            f.write("# doc\n\n" + date_line + "\n")

    def test_current_date_is_fresh_exit_0(self):
        self._write("a.md", "Updated: " + TODAY)
        self.assertEqual(run([self.dir]).returncode, 0)

    def test_older_than_90_days_is_stale_and_fails_with_flag(self):
        self._write("a.md", "Updated: " + STALE)
        self.assertEqual(run([self.dir]).returncode, 0, "stale without --fail-stale reports, exit 0")
        self.assertEqual(run([self.dir, "--fail-stale"]).returncode, 1)

    def test_future_date_is_an_error_exit_2(self):
        self._write("a.md", "verified_at: " + FUTURE)
        self.assertEqual(run([self.dir]).returncode, 2)

    def test_chinese_date_markers_are_recognised(self):
        self._write("a.md", "复核于 " + TODAY)
        self.assertEqual(run([self.dir]).returncode, 0)

    def test_head_newest_date_wins(self):
        with open(os.path.join(self.dir, "a.md"), "w", encoding="utf-8") as f:
            f.write("# doc\n\nUpdated: 2026-01-01\n复核于 " + TODAY + "\n")
        self.assertEqual(run([self.dir, "--fail-stale"]).returncode, 0)


if __name__ == "__main__":
    unittest.main()
