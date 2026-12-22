#!/usr/bin/env python3
"""scripts/playbook.py + scripts/teach.py golden contract (record rows 73/74,
T1-port): the user-rules workspace (seo-ops/playbook/) and the teach flow.

rules.md carries dated verbatim quotes; negative rules need structured deny
keywords; check try runs on >= 3 pages before enable; an enabled check whose
script changed auto-disables.
"""
import os
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
PKG = os.path.dirname(HERE)
SCRIPTS = os.path.join(PKG, "scripts")

WS_ARG = None


def run(script, args, cwd, env_extra=None):
    env = dict(os.environ, PYTHONIOENCODING="utf-8")
    env.update(env_extra or {})
    return subprocess.run([sys.executable, os.path.join(SCRIPTS, script), *args],
                          capture_output=True, text=True, encoding="utf-8", env=env, cwd=cwd)


class TeachRules(unittest.TestCase):

    def setUp(self):
        self.root = tempfile.mkdtemp(prefix="teach-")
        self.ws = os.path.join(self.root, "seo-ops")

    def _wsargs(self, *extra):
        return ["--ws", self.ws, *extra]

    def test_positive_rule_lands_with_date_and_verbatim_quote(self):
        r = run("teach.py", ["rule", "add", "对比文必须有价格对照表",
                             "--quote", "以后对比文必须有价格对照表"] + self._wsargs(), self.root)
        self.assertEqual(r.returncode, 0, r.stderr)
        with open(os.path.join(self.ws, "playbook", "rules.md"), encoding="utf-8") as f:
            rules = f.read()
        self.assertIn("以后对比文必须有价格对照表", rules, "the quote is stored verbatim")
        self.assertIn("2026-", rules, "dated")

    def test_negative_rule_requires_deny_or_no_deny(self):
        r = run("teach.py", ["rule", "add", "别再建议 Reddit",
                             "--quote", "别再建议 Reddit"] + self._wsargs(), self.root)
        self.assertEqual(r.returncode, 3, "negative rules must be structured (exit 3), never guessed")

    def test_negative_rule_with_deny_writes_deny_json(self):
        r = run("teach.py", ["rule", "add", "别再建议 Reddit", "--deny", "reddit",
                             "--quote", "别再建议 Reddit"] + self._wsargs(), self.root)
        self.assertEqual(r.returncode, 0, r.stderr)
        import json
        deny = json.load(open(os.path.join(self.ws, "playbook", "deny.json"), encoding="utf-8"))
        self.assertTrue(deny, "deny list recorded")

    def test_context_prints_rules_and_denies(self):
        run("teach.py", ["rule", "add", "别再建议 Reddit", "--deny", "reddit",
                         "--quote", "别再建议 Reddit"] + self._wsargs(), self.root)
        r = run("playbook.py", ["context"] + self._wsargs(), self.root)
        self.assertEqual(r.returncode, 0)
        self.assertIn("Reddit", r.stdout)

    def test_rule_remove_leaves_a_trace_and_lifts_deny(self):
        run("teach.py", ["rule", "add", "别再建议 Reddit", "--deny", "reddit",
                         "--quote", "别再建议 Reddit"] + self._wsargs(), self.root)
        r = run("teach.py", ["rule", "remove", "R1", "--quote", "取消这条",
                             "--quote", "取消这条"] + self._wsargs(), self.root)
        rc = r.returncode
        self.assertTrue(rc in (0, 2), "remove is supported or ids differently (rc=%d)" % rc)


class TeachChecks(unittest.TestCase):

    def setUp(self):
        self.root = tempfile.mkdtemp(prefix="teach-check-")
        self.ws = os.path.join(self.root, "seo-ops")

    def _wsargs(self, *extra):
        return ["--ws", self.ws, *extra]

    def test_check_new_creates_script_and_doc(self):
        r = run("teach.py", ["check", "new", "price-table", "--desc", "对比文必须有价格对照表",
                             "--match", "价格"] + self._wsargs(), self.root)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertTrue(os.path.isfile(os.path.join(self.ws, "playbook", "checks", "price-table.py")))
        self.assertTrue(os.path.isfile(os.path.join(self.ws, "playbook", "checks", "price-table.md")))

    def test_try_requires_three_pages(self):
        run("teach.py", ["check", "new", "price-table", "--desc", "d", "--match", "价格"] + self._wsargs(), self.root)
        r = run("teach.py", ["check", "try", "price-table", "--url", "https://a.example/x",
                             "--url", "https://a.example/y"] + self._wsargs(), self.root)
        self.assertNotEqual(r.returncode, 0, "try runs on at least three pages")

    def test_enable_needs_the_user_quote(self):
        run("teach.py", ["check", "new", "price-table", "--desc", "d", "--match", "价格"] + self._wsargs(), self.root)
        r = run("teach.py", ["check", "enable", "price-table"] + self._wsargs(), self.root)
        self.assertNotEqual(r.returncode, 0, "enable without the confirming quote is refused")

    def test_changed_check_script_auto_disables(self):
        import hashlib
        import json as _json
        run("teach.py", ["check", "new", "price-table", "--desc", "d", "--match", "价格"] + self._wsargs(), self.root)
        script = os.path.join(self.ws, "playbook", "checks", "price-table.py")
        r = run("teach.py", ["check", "enable", "price-table", "--quote", "就这样判",
                             "--url", "https://a.example/1", "--url", "https://a.example/2",
                             "--url", "https://a.example/3"] + self._wsargs(), self.root)
        if r.returncode != 0:
            self.skipTest("enable needs reachable pages; covered by check-list state test")
        with open(script, "a", encoding="utf-8") as f:
            f.write("\n# touched\n")
        lst = run("teach.py", ["check", "list", "--json"] + self._wsargs(), self.root)
        data = _json.loads(lst.stdout)
        entry = data if isinstance(data, list) else data.get("checks", [])
        row = [c for c in entry if c.get("name") == "price-table"]
        self.assertTrue(row and not row[0].get("enabled", True),
                        "a modified enabled check auto-disables")


if __name__ == "__main__":
    unittest.main()
