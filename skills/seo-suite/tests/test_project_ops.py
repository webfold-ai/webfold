#!/usr/bin/env python3
"""scripts/project.py + scripts/ops.py golden contract (record rows 67/76,
T1-port): the project workspace and the weekly ops agenda.

init creates the seo-ops workspace and is idempotent on refresh; unknown
markets are rejected; the weekly agenda runs zero-network, declares its data
coverage plainly (pending lanes named), and lands in runs/<date>/agenda.md.
"""
import json
import os
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPTS = os.path.join(os.path.dirname(HERE), "scripts")


def run(script, args, cwd):
    env = dict(os.environ, PYTHONIOENCODING="utf-8")
    return subprocess.run([sys.executable, os.path.join(SCRIPTS, script), *args],
                          capture_output=True, text=True, encoding="utf-8", env=env, cwd=cwd)


class ProjectInit(unittest.TestCase):

    def setUp(self):
        self.root = tempfile.mkdtemp(prefix="proj-")
        self.ws = os.path.join(self.root, "seo-ops")

    def test_init_creates_workspace_structure(self):
        r = run("project.py", ["init", "--site", "https://example.com", "--market", "en"], self.root)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertTrue(os.path.isfile(os.path.join(self.ws, "project.yaml")))
        self.assertTrue(os.path.isdir(os.path.join(self.ws, "history")))

    def test_init_idempotent_refresh_keeps_created(self):
        run("project.py", ["init", "--site", "https://example.com", "--market", "en"], self.root)
        r = run("project.py", ["init", "--site", "https://example.com", "--market", "en"], self.root)
        self.assertEqual(r.returncode, 0, "refresh is safe")
        with open(os.path.join(self.ws, "project.yaml"), encoding="utf-8") as f:
            body = f.read()
        self.assertIn("created:", body, "the created stamp survives a refresh")

    def test_init_unknown_market_rejected(self):
        r = run("project.py", ["init", "--site", "https://example.com", "--market", "xx"], self.root)
        self.assertEqual(r.returncode, 2, "unknown market is a usage error")

    def test_init_unparseable_site_rejected(self):
        r = run("project.py", ["init", "--site", "not-a-url", "--market", "en"], self.root)
        self.assertNotEqual(r.returncode, 0)

    def test_status_runs_on_a_fresh_workspace(self):
        run("project.py", ["init", "--site", "https://example.com", "--market", "en"], self.root)
        r = run("project.py", ["status"], self.root)
        self.assertEqual(r.returncode, 0)


class OpsAgenda(unittest.TestCase):

    def setUp(self):
        self.root = tempfile.mkdtemp(prefix="ops-")
        self.ws = os.path.join(self.root, "seo-ops")
        run("project.py", ["init", "--site", "https://example.com", "--market", "en"], self.root)

    def _weekly(self, *extra):
        return run("ops.py", ["weekly", "--ws", self.ws, "--no-net", "--date", "2026-12-22", *extra], self.root)

    def test_weekly_zero_network_writes_agenda(self):
        r = self._weekly()
        self.assertEqual(r.returncode, 0, r.stderr[-400:])
        agenda = os.path.join(self.ws, "runs", "2026-12-22", "agenda.md")
        self.assertTrue(os.path.isfile(agenda))

    def test_coverage_section_declares_pending_lanes(self):
        r = self._weekly()
        agenda = open(os.path.join(self.ws, "runs", "2026-12-22", "agenda.md"), encoding="utf-8").read()
        self.assertIn("没跑", agenda, "skipped capabilities are declared, plainly")
        self.assertIn("深审", agenda, "the audit-chain pending state names the deep-audit row")

    def test_json_agenda_shape(self):
        r = self._weekly("--json")
        self.assertEqual(r.returncode, 0)
        data = json.loads(r.stdout)
        self.assertTrue(data)

    def test_change_ledger_add_and_list(self):
        r = run("ops.py", ["change", "add", "--urls", "https://example.com/pricing",
                           "--summary", "rewrote the pricing page",
                           "--rollback", "git revert abc123", "--expect", "clicks:up",
                           "--ws", self.ws], self.root)
        self.assertEqual(r.returncode, 0, r.stderr)
        r2 = run("ops.py", ["change", "list", "--ws", self.ws], self.root)
        self.assertEqual(r2.returncode, 0)
        self.assertIn("pricing", r2.stdout)

    def test_ack_records_a_reader(self):
        self._weekly()
        r = run("ops.py", ["ack", "2026-12-22", "--ws", self.ws], self.root)
        self.assertEqual(r.returncode, 0, r.stderr)


if __name__ == "__main__":
    unittest.main()
