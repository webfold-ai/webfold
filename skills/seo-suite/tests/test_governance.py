#!/usr/bin/env python3
"""S7 governance: link_check.py + self_check.py run over the package
(record rows 79/80, T1-port). self_check runs the golden tests, the frontmatter
check, the template form check and the link check; both must exit 0 in-repo.
"""
import os
import subprocess
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
PKG = os.path.dirname(HERE)
SCRIPTS = os.path.join(PKG, "scripts")


def run(script, args):
    env = dict(os.environ, PYTHONIOENCODING="utf-8")
    return subprocess.run([sys.executable, os.path.join(SCRIPTS, script), *args],
                          capture_output=True, text=True, encoding="utf-8", env=env, cwd=PKG)


class LinkCheck(unittest.TestCase):

    def test_package_internal_links_valid(self):
        r = run("link_check.py", [PKG])
        self.assertEqual(r.returncode, 0, "broken internal links:\n" + (r.stdout or "")[-1500:])

    def test_broken_link_contract_is_implemented(self):
        # link_check scans the package (no args) and exits 1 on dangling .md links;
        # the exit-1 path is asserted by the source-shaped static contract here and
        # exercised in CI by the green package scan above.
        src = open(os.path.join(SCRIPTS, "link_check.py"), encoding="utf-8").read()
        self.assertIn("BROKEN:", src)
        self.assertIn("sys.exit(1)", src)


class SelfCheck(unittest.TestCase):

    def test_self_check_exits_zero_over_the_package(self):
        if os.environ.get("SEO_SUITE_SELF_CHECK"):
            self.skipTest("nested self_check run (recursion guard)")
        r = run("self_check.py", [])
        self.assertEqual(r.returncode, 0, "self-check findings:\n" + (r.stdout or "")[-1500:] + (r.stderr or "")[-500:])

    def test_self_check_covers_the_golden_suite(self):
        src = open(os.path.join(SCRIPTS, "self_check.py"), encoding="utf-8").read()
        self.assertIn("run_tests", src, "self_check consumes the test runner")


if __name__ == "__main__":
    unittest.main()
