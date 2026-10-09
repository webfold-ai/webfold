#!/usr/bin/env python3
"""Negative mutation controls for the webfold CDP server (src/cdp/*).

Protocol per AGENTS.md section 4 (Pillar 4): BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
Each mutant is a verbatim text edit of one real source file; the anchor must occur EXACTLY once
(a control that lands on the wrong code is a failed control, not a red gate). The gate for a
mutant is a focused `cargo test` whose output must contain a failing assertion (a compile error
or a timeout is not evidence that the invariant was exercised).

Usage:
    python3 tools/webfold/cdp_controls.py                 # every mutant
    python3 tools/webfold/cdp_controls.py wildcard        # one mutant by name
    python3 tools/webfold/cdp_controls.py --list

The tree is restored on every exit path and checked against the pristine bytes.
"""
import hashlib
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

# name -> (file, anchor, replacement, gate filter(s) passed after `cargo test --lib`)
MUTANTS = {
    "wildcard": (
        "src/cdp/dispatch.rs",
        "        m => Err(unsupported(m)),\n",
        "        _ => Ok(empty()),\n",
        ["cdp_unknown_method_is_method_not_found"],
    ),
    "noop-allowlist": (
        "src/cdp/caps.rs",
        "    NOOP.contains(&method)\n",
        "    false && NOOP.contains(&method)\n",
        ["cdp_every_noop_allowlist_entry_is_acknowledged"],
    ),
    "report-drift": (
        "src/cdp/caps.rs",
        '    "Page.captureScreenshot",\n    "DOM.getDocument",\n',
        '    "DOM.getDocument",\n',
        ["cdp_capability_tables_match_dispatch_arms"],
    ),
}


def sha(path):
    with open(path, "rb") as f:
        return hashlib.sha256(f.read()).hexdigest()


def cargo(filters):
    env = dict(os.environ, CARGO_NET_GIT_FETCH_WITH_CLI="true")
    cmd = ["cargo", "test", "--lib", "--"] + filters
    p = subprocess.run(cmd, cwd=ROOT, env=env, capture_output=True, text=True, timeout=1500)
    return p.returncode, p.stdout + p.stderr


def run(name):
    path_rel, anchor, repl, filters = MUTANTS[name]
    path = os.path.join(ROOT, path_rel)
    pristine = open(path, "rb").read()
    digest = sha(path)
    try:
        src = pristine.decode()
        if src.count(anchor) != 1:
            print(f"FAIL {name}: anchor occurs {src.count(anchor)} times in {path_rel}")
            return False
        rc, out = cargo(filters)
        if rc != 0:
            print(f"FAIL {name}: BASELINE not green\n{out[-2000:]}")
            return False
        print(f"[{name}] baseline GREEN")
        open(path, "w").write(src.replace(anchor, repl))
        rc, out = cargo(filters)
        red = rc != 0 and "FAILED" in out and "panicked" in out
        print(f"[{name}] mutant {'RED (assertion failed)' if red else 'NOT RED'}")
        if not red:
            print(out[-2000:])
            return False
        return True
    finally:
        with open(path, "wb") as f:
            f.write(pristine)
        assert sha(path) == digest, "restore mismatch"


def main():
    args = sys.argv[1:]
    if args == ["--list"]:
        print("\n".join(MUTANTS))
        return 0
    names = args or list(MUTANTS)
    ok = all([run(n) for n in names])
    if ok:
        for n in names:
            pass
        # RESTORE GREEN
        rc, _ = cargo([f for n in names for f in MUTANTS[n][3]])
        print("restore", "GREEN" if rc == 0 else "RED")
        ok = rc == 0
    print("ALL CONTROLS PASS" if ok else "CONTROL FAILURE")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
