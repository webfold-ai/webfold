#!/usr/bin/env python3
"""scripts/onboard.py golden contract (record row 70, T1-port): the 6-ring
onboarding state machine.

start creates the workspace and asks ring 1; ring 1 confirm needs the user's
verbatim quote; skip is refused before ring 1 is confirmed (exit 3); status
reports ring states.
"""
import json
import os
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPTS = os.path.join(os.path.dirname(HERE), "scripts")

RING1_SETS = ["--set", "conversion=Sign up",
              "--set", "customers=Teams running content sites; SEO agencies",
              "--set", "main_line=An SEO workbench for content sites",
              "--set", "profile_ok=yes"]


def run(args, cwd, env_extra=None):
    env = dict(os.environ, PYTHONIOENCODING="utf-8")
    env.update(env_extra or {})
    return subprocess.run([sys.executable, os.path.join(SCRIPTS, "onboard.py"), *args],
                          capture_output=True, text=True, encoding="utf-8", env=env, cwd=cwd)


class Onboard(unittest.TestCase):

    def setUp(self):
        self.root = tempfile.mkdtemp(prefix="onboard-")
        self.ws = os.path.join(self.root, "seo-ops")

    def test_start_creates_workspace_and_prints_ring1(self):
        r = run(["start", "--site", "https://example.com", "--ws", self.ws], self.root)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertTrue(os.path.isfile(os.path.join(self.ws, "context", "profile.json")))
        self.assertIn("1", r.stdout, "ring 1 questions printed")
        scan_errors = json.load(open(os.path.join(self.ws, "context", "scan.json"), encoding="utf-8"))
        self.assertTrue(any("product_scan" in e for e in scan_errors.get("errors", [])),
                        "the pending scan lane is recorded, plainly")

    def test_status_reports_ring_states(self):
        run(["start", "--site", "https://example.com", "--ws", self.ws], self.root)
        r = run(["status", "--ws", self.ws, "--json"], self.root)
        self.assertEqual(r.returncode, 0)
        data = json.loads(r.stdout)
        rings = data.get("rings") or []
        self.assertEqual(len(rings), 6, "six rings")

    def test_ring1_confirm_requires_the_user_quote(self):
        run(["start", "--site", "https://example.com", "--ws", self.ws], self.root)
        r = run(["answer", "--ring", "1", *RING1_SETS, "--confirm", "--ws", self.ws], self.root)
        self.assertNotEqual(r.returncode, 0, "confirm without --quote is refused")

    def test_ring1_confirm_with_quote_confirms(self):
        run(["start", "--site", "https://example.com", "--ws", self.ws], self.root)
        r = run(["answer", "--ring", "1", *RING1_SETS,
                 "--correct", "stage=2",
                 "--quote", "我们就做给内容站的 SEO 工作台,转化按注册算", "--confirm", "--ws", self.ws], self.root)
        self.assertEqual(r.returncode, 0, r.stdout[-300:] + r.stderr[-300:])
        prof = json.load(open(os.path.join(self.ws, "context", "profile.json"), encoding="utf-8"))
        self.assertEqual(prof["rings"]["1"]["status"], "confirmed")
        quote_ring = [q for q in prof["rings"]["1"].get("quotes", [])]
        self.assertTrue(quote_ring, "the user's verbatim quote is stored")

    def test_skip_refused_before_ring1_confirmed(self):
        run(["start", "--site", "https://example.com", "--ws", self.ws], self.root)
        r = run(["skip", "--quote", "别问了,直接给方案", "--ws", self.ws], self.root)
        self.assertEqual(r.returncode, 3, "the ring-1 gate refuses skipping before confirmation")

    def test_second_ring_cannot_be_confirmed_unasked(self):
        run(["start", "--site", "https://example.com", "--ws", self.ws], self.root)
        r = run(["answer", "--ring", "2", "--set", "audience.primary=teams",
                 "--quote", "先答第二环", "--confirm", "--ws", self.ws], self.root)
        self.assertNotEqual(r.returncode, 0, "rings confirm in order")


if __name__ == "__main__":
    unittest.main()
