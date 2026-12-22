#!/usr/bin/env python3
"""scripts/text_metrics.py golden contract (record row 45, T1-port): text
metrics with CJK word counting and metronomic-rhythm detection, stdin to JSON.
"""
import json
import os
import re
import subprocess
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPTS = os.path.join(os.path.dirname(HERE), "scripts")


def run(text, args=()):
    env = dict(os.environ, PYTHONIOENCODING="utf-8")
    return subprocess.run([sys.executable, os.path.join(SCRIPTS, "text_metrics.py"), *args],
                          input=text, capture_output=True, text=True, encoding="utf-8", env=env)


class TextMetrics(unittest.TestCase):

    def test_english_prose_reports_word_count(self):
        r = run("Write the title first. Then the description. Keep both inside the width budget.\n")
        self.assertEqual(r.returncode, 0)
        report = (r.stderr or "") + (r.stdout or "")
        self.assertIn("词数", report, "the CJK-aware word count line prints")

    def test_cjk_text_counts_characters_as_words(self):
        zh = "这是第一句话。这是第二句话。这是第三句话,内容不同。这是第五句话。这是第六句话。"
        r = run(zh, ["--market", "zh"])
        self.assertEqual(r.returncode, 0)
        report = (r.stderr or "") + (r.stdout or "")
        m = re.search(r"词数[^:]*:\s*(\d+)", report)
        self.assertIsNotNone(m, "word-count line present: %s" % report[:200])
        self.assertGreater(int(m.group(1)), 20, "CJK characters count, not space-split tokens")

    def test_metronomic_rhythm_flagged(self):
        flat = (" ".join(["The team ships the plan."] * 6) + "\n")
        r = run(flat, ["--market", "en"])
        self.assertEqual(r.returncode, 0)
        report = ((r.stderr or "") + (r.stdout or "")).lower()
        self.assertTrue(any(k in report for k in ("rhythm", "metronom", "uniform", "节奏", "均匀")),
                        "the detector names the rhythm finding: %s" % report[:200])

    def test_scrub_flag_accepted(self):
        r = run("Title text here.\n", ["--scrub"])
        self.assertEqual(r.returncode, 0)


if __name__ == "__main__":
    unittest.main()
