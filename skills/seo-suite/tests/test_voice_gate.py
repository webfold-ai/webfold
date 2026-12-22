#!/usr/bin/env python3
"""S7 governance: the house copy-voice gate over the package (item 782).

The gate at work/bin/copy_voice_gate.py (webfold main) is the voice law: the
package's markdown must exit 0. Skips with a plain reason when run outside
the webfold repository (the gate file is absent).
"""
import os
import subprocess
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
PKG = os.path.dirname(HERE)
REPO = os.path.dirname(os.path.dirname(PKG))
GATE = os.path.join(REPO, "work", "bin", "copy_voice_gate.py")
PATTERNS = os.path.join(REPO, "work", "copy-voice", "patterns.txt")
SUPPRESS = os.path.join(REPO, "work", "copy-voice", "suppress.txt")


class VoiceGate(unittest.TestCase):

    def test_gate_exits_zero_over_the_package(self):
        if not os.path.isfile(GATE):
            self.skipTest("outside the webfold repo: gate not present")
        env = dict(os.environ, PYTHONIOENCODING="utf-8")
        r = subprocess.run([sys.executable, GATE, "--patterns", PATTERNS,
                            "--suppress", SUPPRESS, PKG],
                           capture_output=True, text=True, encoding="utf-8", env=env)
        self.assertEqual(r.returncode, 0, "voice-law hits:\n" + (r.stdout or "")[-2000:])

    def test_package_markdown_exists_to_police(self):
        found = 0
        for base, _dirs, files in os.walk(PKG):
            for f in files:
                if f.endswith((".md", ".html")):
                    found += 1
        self.assertGreater(found, 200, "the carried + authored surfaces are in place")


if __name__ == "__main__":
    unittest.main()
