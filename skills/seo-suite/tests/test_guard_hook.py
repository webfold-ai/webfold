#!/usr/bin/env python3
"""scripts/guard_hook.py golden contract (record row 78, T1-port): blocks
direct edits to search-engine-visible index controls while on main/master;
allows the same edits on a branch. Block exit code is 2 (the PreToolUse
block convention).

Shaped after the source suite's test_guard_hook.py.
"""
import json
import os
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPTS = os.path.join(os.path.dirname(HERE), "scripts")


class GuardHook(unittest.TestCase):

    def setUp(self):
        self.repo = tempfile.mkdtemp(prefix="guard-repo-")
        env = dict(os.environ)
        self._git("init", "-b", "main")
        self._git("config", "user.email", "t@example.com")
        self._git("config", "user.name", "t")
        with open(os.path.join(self.repo, "README.md"), "w") as f:
            f.write("x\n")
        self._git("add", ".")
        self._git("commit", "-m", "init", env=env)

    def _git(self, *args, env=None):
        subprocess.run(["git", "-C", self.repo, *args], capture_output=True, text=True, env=env)

    def _hook(self, tool, path, content, cwd=None):
        event = {"tool_name": tool, "cwd": cwd or self.repo,
                 "tool_input": {"file_path": os.path.join(self.repo, path), "content": content}}
        env = dict(os.environ, PYTHONIOENCODING="utf-8")
        return subprocess.run([sys.executable, os.path.join(SCRIPTS, "guard_hook.py")],
                              input=json.dumps(event), capture_output=True, text=True,
                              encoding="utf-8", env=env, cwd=self.repo)

    def test_blocks_robots_edit_on_main(self):
        r = self._hook("Edit", "robots.txt", "User-agent: *\nDisallow: /\n")
        self.assertEqual(r.returncode, 2, "blocked: the PreToolUse block convention")
        self.assertIn("robots", r.stderr.lower())
        self.assertIn("git switch", r.stderr, "the block names the branch-first path")

    def test_blocks_noindex_edit_on_main(self):
        r = self._hook("Write", "src/page.html", "<meta name=\"robots\" content=\"noindex\">\n")
        self.assertEqual(r.returncode, 2)

    def test_allows_same_edit_on_a_branch(self):
        self._git("switch", "-c", "seo/fix-robots")
        r = self._hook("Edit", "robots.txt", "User-agent: *\nDisallow: /\n")
        self.assertEqual(r.returncode, 0)

    def test_allows_unrelated_edits_on_main(self):
        r = self._hook("Edit", "src/app.css", "body { margin: 0 }\n")
        self.assertEqual(r.returncode, 0)

    def test_malformed_event_passes_through(self):
        env = dict(os.environ, PYTHONIOENCODING="utf-8")
        r = subprocess.run([sys.executable, os.path.join(SCRIPTS, "guard_hook.py")],
                           input="not-json", capture_output=True, text=True, env=env, cwd=self.repo)
        self.assertEqual(r.returncode, 0, "unreadable events never trap the agent")


if __name__ == "__main__":
    unittest.main()
