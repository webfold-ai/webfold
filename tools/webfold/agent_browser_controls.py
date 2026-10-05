#!/usr/bin/env python3
"""Negative mutation control for the native agent browser guard chain (webfold::agent).

A test that passes whether or not the guard works has zero evidentiary weight, so each critical
invariant gets one mutant here. The contract: every mutant MUST turn
`cargo test --test agent_browser_native` RED, and the clean source MUST return it GREEN. The
source is restored from a backup in this process, and the restore is verified — a control that
leaves the tree mutated is worse than no control.

Usage:  python3 tools/webfold/agent_browser_controls.py [--keep-going]
Exit:   0 = every mutant turned the gate red and the clean gate is green; 1 = a mutant survived.
"""

import atexit
import os
import shutil
import signal
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
TARGET = REPO / "src" / "agent" / "mod.rs"
GATE = ["cargo", "test", "--test", "agent_browser_native", "--quiet"]
# Scratch lives under ~/projects — never /tmp, which is world-readable and swept by other tools.
SCRATCH = Path(os.environ.get("AGENT_CONTROL_SCRATCH", REPO.parents[0] / ".agent-work" / "scratch"))

# (name, what invariant it attacks, original text, replacement text)
MUTANTS = [
    (
        "stale_revision_guard_removed",
        "an act carrying an out-of-date revision must be rejected before any side effect",
        """        if snapshot.observation.revision != req.revision {
            return Err(ActError::StaleRevision {
                expected: snapshot.observation.revision,
                received: req.revision,
            });
        }""",
        """        if false {
            return Err(ActError::StaleRevision {
                expected: snapshot.observation.revision,
                received: req.revision,
            });
        }""",
    ),
    (
        "handle_lookup_removed",
        "an act must address a handle that the current observation actually offered",
        """        let Some(pos) = snapshot
            .observation
            .actions
            .iter()
            .position(|a| a.handle == req.handle)
        else {
            return Err(self.classify_unknown_handle(&req.session_id, &req.handle));
        };""",
        """        let pos = snapshot
            .observation
            .actions
            .iter()
            .position(|a| a.handle == req.handle)
            .unwrap_or(0);""",
    ),
    (
        "disabled_guard_removed",
        "a disabled control must be rejected before any side effect",
        """        if offered.state.disabled {
            return Err(ActError::Disabled {
                label: offered.label.clone(),
            });
        }""",
        """        if false {
            return Err(ActError::Disabled {
                label: offered.label.clone(),
            });
        }""",
    ),
    (
        "cross_session_classification_removed",
        "a handle live in another session must be reported as cross-session, not unknown",
        """            if session.handles.contains_key(handle) {
                return ActError::CrossSession {
                    owner_session: id.clone(),
                };
            }""",
        """            if false {
                return ActError::CrossSession {
                    owner_session: id.clone(),
                };
            }""",
    ),
]


def restore(target: Path, backup: Path) -> None:
    """Put the clean source back **and** give it a current mtime.

    Copying with `copy2` preserves the original timestamp, which is *older* than the artifact the
    mutant run just built. Cargo's freshness check is mtime-based, so a restore that keeps the old
    timestamp silently leaves the mutated binary in place and the "restored gate is green" step
    passes against a mutant. Touching the file is what makes the restore real.
    """
    shutil.copy2(backup, target)
    os.utime(target, None)


def repair_interrupted_run() -> list[str]:
    """Reverse any mutant left in the source by an interrupted earlier run.

    A `finally` block does not run on SIGTERM/SIGKILL, so a control killed mid-mutant used to
    leave `if false { ... }` in `src/agent/mod.rs` — a *live source defect* that made the
    cross-session branch dead code and turned a green gate red for everyone else in the tree. The
    mutant table carries both halves of every substitution, so the interrupted state is
    mechanically reversible; doing it here means the next run repairs instead of compounding.
    """
    source = TARGET.read_text()
    repaired = []
    for name, _invariant, original, replacement in MUTANTS:
        if replacement in source and original not in source:
            TARGET.write_text(source.replace(replacement, original, 1))
            source = TARGET.read_text()
            repaired.append(name)
    if repaired:
        print(f"repaired interrupted run: reversed {', '.join(repaired)}")
    return repaired


def install_restore_guards(backup: Path) -> None:
    """Restore on the normal exits AND on the signals that skip `finally`.

    Python raises `KeyboardInterrupt` for SIGINT (which `finally` does see), but SIGTERM — what a
    harness timeout, a `kill`, or a cancelled shell sends — terminates the process outright. The
    explicit handler plus `atexit` closes that hole.
    """

    def on_signal(signum, _frame):
        restore(TARGET, backup)
        print(f"\nrestored {TARGET} after signal {signum}")
        sys.exit(128 + signum)

    for sig in (signal.SIGTERM, signal.SIGHUP):
        signal.signal(sig, on_signal)
    atexit.register(lambda: restore(TARGET, backup) if not TARGET.read_text() == backup.read_text() else None)


def run_gate() -> tuple[int, str]:
    proc = subprocess.run(GATE, cwd=REPO, capture_output=True, text=True)
    return proc.returncode, (proc.stdout + proc.stderr)[-4000:]


def main() -> int:
    keep_going = "--keep-going" in sys.argv
    repair_interrupted_run()
    SCRATCH.mkdir(parents=True, exist_ok=True)
    backup = SCRATCH / "agent-browser-controls" / "mod.rs.orig"
    backup.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(TARGET, backup)
    install_restore_guards(backup)
    failures = []
    try:
        clean_code, clean_out = run_gate()
        print(f"clean gate: exit={clean_code}")
        if clean_code != 0:
            print("FAIL: the clean source does not pass the gate; no mutant is meaningful.")
            print(clean_out)
            return 1
        for name, invariant, original, replacement in MUTANTS:
            source = TARGET.read_text()
            if original not in source:
                failures.append(f"{name}: anchor text not found (the control must be updated)")
                continue
            TARGET.write_text(source.replace(original, replacement, 1))
            try:
                code, out = run_gate()
            finally:
                restore(TARGET, backup)
            if code == 0:
                failures.append(f"{name}: SURVIVED — the gate is still green with the guard removed")
                print(f"[survived] {name}")
            else:
                print(f"[red as required] {name}: exit={code}")
                if keep_going:
                    print(out[-800:])
            if TARGET.read_text() != backup.read_text():
                failures.append(f"{name}: source was not restored")
        restore(TARGET, backup)
        # Verify the restore is real, not merely byte-equal-but-stale: every mutant's original
        # anchor must be back and no mutant replacement may survive in the file.
        restored_source = TARGET.read_text()
        for name, _invariant, original, replacement in MUTANTS:
            if original not in restored_source:
                failures.append(f"{name}: restored source is missing the original anchor")
            if replacement in restored_source:
                failures.append(f"{name}: restored source still contains the mutant")
        restored_code, _ = run_gate()
        print(f"restored gate: exit={restored_code}")
        if restored_code != 0:
            failures.append("restored source does not return the gate to green")
    finally:
        restore(TARGET, backup)
    if failures:
        print("\nFAIL: mutation controls did not falsify as required:")
        for f in failures:
            print(f"  - {f}")
        return 1
    print(f"\nPASS: {len(MUTANTS)} mutants each turned the gate RED; clean source is GREEN.")
    return 0


if __name__ == "__main__":
    sys.exit(main())