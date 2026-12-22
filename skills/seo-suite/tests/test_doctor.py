#!/usr/bin/env python3
"""scripts/doctor.py golden contract (record row 17, T1-port): environment
self-check + credential-tier probing, zero network by default.

Measured contract: `--json` prints {ready, tier:{tier, capabilities, missing},
checks:[{id, pass, detail}], reasons[]}; exit 0 when ready, 3 when not ready
(the JSON still carries the full report).
"""
import json
import os
import subprocess
import sys
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
PKG = os.path.dirname(HERE)
SCRIPTS = os.path.join(PKG, "scripts")


def run(args=(), env_extra=None):
    env = dict(os.environ, PYTHONIOENCODING="utf-8")
    for k in list(env):
        if k.startswith(("GSC_", "BING_", "SEO_MONITOR_", "GA4_")):
            del env[k]
    env.update(env_extra or {})
    return subprocess.run([sys.executable, os.path.join(SCRIPTS, "doctor.py"), *args],
                          capture_output=True, text=True, encoding="utf-8", env=env, cwd=PKG)


class Doctor(unittest.TestCase):

    def test_json_report_shape_zero_network(self):
        r = run(["--json"])
        self.assertIn(r.returncode, (0, 3), "0 ready, 3 not ready; the report always prints")
        data = json.loads(r.stdout)
        self.assertIn("ready", data)
        self.assertIn("tier", data)
        self.assertIn("reasons", data)
        self.assertTrue(isinstance(data.get("checks"), list) and data["checks"])
        for check in data["checks"]:
            self.assertIn("id", check)
            self.assertIn("pass", check)

    def test_tier0_no_credentials(self):
        data = json.loads(run(["--json"]).stdout)
        self.assertEqual(data["tier"]["tier"], 0)
        self.assertIn("static-audit", data["tier"]["capabilities"],
                      "tier 0 still names what runs without credentials")

    def test_env_keys_raise_the_tier(self):
        data = json.loads(run(["--json"], {"PSI_API_KEY": "test-key"}).stdout)
        self.assertGreaterEqual(data["tier"]["tier"], 1, "a PSI/CRUX key raises the tier")

    def test_gsc_unparseable_json_does_not_crash(self):
        r = run(["--json"], {"GSC_SA_FILE": "/nonexistent/not-json"})
        self.assertIn(r.returncode, (0, 3))
        json.loads(r.stdout)

    def test_markets_check_present_and_passing(self):
        data = json.loads(run(["--json"]).stdout)
        ids = {c["id"] for c in data["checks"]}
        self.assertIn("markets", ids, "ids: %s" % sorted(ids))
        markets = [c for c in data["checks"] if c["id"] == "markets"]
        self.assertTrue(markets[0]["pass"])

    def test_python_check_present(self):
        data = json.loads(run(["--json"]).stdout)
        ids = {c["id"] for c in data["checks"]}
        self.assertIn("python", ids)
        self.assertTrue([c for c in data["checks"] if c["id"] == "python"][0]["pass"])


if __name__ == "__main__":
    unittest.main()
