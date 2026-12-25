#!/usr/bin/env python3
"""Negative mutation controls for the accessibility / CSS cascade work.

Protocol per AGENTS.md section 4 (Pillar 4): BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
Each mutant edits one real source file under `src/css/` or `src/a11y/` at a verbatim anchor
that must occur exactly once, then runs the integration test target that owns that behaviour.
The mutant counts only when the run fails *at a test assertion* (exit code 101, a
`FAILED` test line and an assertion panic raised inside the test file); a compile error or a timeout is not evidence
that the invariant was exercised.

Usage:
    python3 tools/webfold/a11y_controls.py              # baseline + every mutant
    python3 tools/webfold/a11y_controls.py important    # mutants whose name contains "important"
    python3 tools/webfold/a11y_controls.py --list

The tree is restored on every exit path (including signals) and the restored bytes are
checked against the pristine digest. Run from a worktree that is not shared with other
writers: the script edits sources in place.
"""

from __future__ import annotations

import hashlib
import os
import re
import signal
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

# (name, file, old, new, test target)
CSS = "a11y_css_cascade"
ACC = "a11y_accname"
RULES = "a11y_rules"
CORPUS = "a11y_corpus"
AX = "a11y_axtree"

MUTANTS: list[tuple[str, str, str, str, str]] = [
    (
        "css-important-ignored",
        "src/crates/webfold-view/src/css/mod.rs",
        "if important {\n                        important_tier",
        "if false {\n                        important_tier",
        CSS,
    ),
    (
        "css-author-vs-ua-origin-swapped",
        "src/crates/webfold-view/src/css/mod.rs",
        "const TIER_UA_NORMAL: u8 = 0;",
        "const TIER_UA_NORMAL: u8 = 2;",
        CSS,
    ),
    (
        "css-unlayered-loses-to-layered",
        "src/crates/webfold-view/src/css/mod.rs",
        "(_, false, None) => i64::MAX,",
        "(_, false, None) => i64::MIN,",
        CSS,
    ),
    (
        "css-hover-never-matches",
        "src/crates/webfold-core/src/css_selector.rs",
        "PseudoClass::Hover => st.hover && on_path,",
        "PseudoClass::Hover => false && st.hover && on_path,",
        CSS,
    ),
    (
        "css-focus-visible-ignores-state",
        "src/crates/webfold-core/src/css_selector.rs",
        "PseudoClass::FocusVisible => st.focus_visible && is_target,",
        "PseudoClass::FocusVisible => (st.focus || st.focus_visible) && is_target,",
        CSS,
    ),
    (
        "css-not-not-negated",
        "src/crates/webfold-core/src/css_selector.rs",
        "PseudoClass::Not(list) => !list.iter().any(",
        "PseudoClass::Not(list) => list.iter().any(",
        CSS,
    ),
    (
        "css-nth-negative-index-allowed",
        "src/crates/webfold-core/src/css_selector.rs",
        "diff % self.a == 0 && diff / self.a >= 0",
        "diff % self.a == 0",
        CSS,
    ),
    (
        "css-descendant-only-checks-parent",
        "src/crates/webfold-core/src/css_selector.rs",
        "                cur = parent_of(doc, a);\n            }\n            false\n",
        "                cur = None;\n            }\n            false\n",
        CSS,
    ),
    (
        "css-media-negation-dropped",
        "src/crates/webfold-view/src/css/media.rs",
        "(type_ok && cond_ok) != q.negated",
        "type_ok && cond_ok",
        CSS,
    ),
    (
        "accname-labelledby-first-id-only",
        "src/crates/webfold-view/src/a11y/accname.rs",
        "                let mut parts = Vec::new();\n                for id in ids.split_whitespace() {\n                    if let Some(target)",
        "                let mut parts = Vec::new();\n                for id in ids.split_whitespace().take(1) {\n                    if let Some(target)",
        ACC,
    ),
    (
        "accname-embedded-value-disabled",
        "src/crates/webfold-view/src/a11y/accname.rs",
        "if embedded_control {",
        "if false && embedded_control {",
        ACC,
    ),
    (
        "accname-implicit-label-names-every-control",
        "src/crates/webfold-view/src/a11y/accname.rs",
        "if first_labelable_descendant(doc, idx) == Some(el) {",
        "if first_labelable_descendant(doc, idx).is_some() {",
        ACC,
    ),
    (
        "accname-fieldset-legend-dropped",
        "src/crates/webfold-view/src/a11y/accname.rs",
        'self.first_child_named(el, "legend", t, visited)',
        'self.first_child_named(el, "no-such-child", t, visited)',
        ACC,
    ),
    (
        "accname-hidden-descendants-included",
        "src/crates/webfold-view/src/a11y/accname.rs",
        "if self.is_hidden(el) && !t.direct_ref {",
        "if false && self.is_hidden(el) && !t.direct_ref {",
        ACC,
    ),
    (
        "accname-description-repeats-title-name",
        "src/crates/webfold-view/src/a11y/accname.rs",
        "if name.source != NameSource::Title {",
        "if true {",
        ACC,
    ),
]

_extra = os.path.join(os.path.dirname(os.path.abspath(__file__)), "a11y_controls_rules.py")
if os.path.exists(_extra):
    import importlib.util

    _spec = importlib.util.spec_from_file_location("a11y_controls_rules", _extra)
    assert _spec and _spec.loader
    _mod = importlib.util.module_from_spec(_spec)
    _spec.loader.exec_module(_mod)
    MUTANTS.extend(_mod.MUTANTS)

ENV = dict(os.environ)
ENV.setdefault("CARGO_NET_GIT_FETCH_WITH_CLI", "true")


def digest(path: str) -> str:
    with open(path, "rb") as f:
        return hashlib.sha256(f.read()).hexdigest()


def run_test(target: str) -> tuple[int, str]:
    proc = subprocess.run(
        ["cargo", "test", "--locked", "--test", target],
        cwd=ROOT,
        env=ENV,
        capture_output=True,
        text=True,
        timeout=1500,
    )
    return proc.returncode, proc.stdout + proc.stderr


def assertion_red(code: int, out: str) -> bool:
    return (
        code == 101
        and re.search(r"^test .* \.\.\. FAILED$", out, re.M) is not None
        and ("assertion" in out or re.search(r"panicked at tests/", out) is not None)
    )


def main() -> int:
    args = [a for a in sys.argv[1:] if not a.startswith("--")]
    if "--list" in sys.argv:
        for name, f, _, _, t in MUTANTS:
            print(f"{name:45s} {f:28s} -> {t}")
        return 0
    selected = [m for m in MUTANTS if not args or any(a in m[0] for a in args)]
    if not selected:
        print("no mutant matches", args)
        return 2

    targets = sorted({m[4] for m in selected})
    print("== BASELINE (must be green) ==")
    for t in targets:
        code, out = run_test(t)
        if code != 0:
            print(out[-3000:])
            print(f"FAIL: baseline {t} is not green")
            return 1
        print(f"  {t}: GREEN")

    failures = 0
    for name, rel, old, new, target in selected:
        path = os.path.join(ROOT, rel)
        pristine = open(path, encoding="utf-8").read()
        before = digest(path)
        if pristine.count(old) != 1:
            print(f"FAIL {name}: anchor occurs {pristine.count(old)} times in {rel}")
            failures += 1
            continue

        def restore(*_a):
            with open(path, "w", encoding="utf-8") as f:
                f.write(pristine)

        old_handlers = {s: signal.signal(s, lambda *_: (restore(), sys.exit(130))) for s in (signal.SIGINT, signal.SIGTERM)}
        try:
            with open(path, "w", encoding="utf-8") as f:
                f.write(pristine.replace(old, new))
            code, out = run_test(target)
        finally:
            restore()
            for s, h in old_handlers.items():
                signal.signal(s, h)
        if digest(path) != before:
            print(f"FAIL {name}: restore did not reproduce the pristine bytes")
            return 1
        if assertion_red(code, out):
            failed = re.findall(r"^test (\S+) \.\.\. FAILED$", out, re.M)
            print(f"RED   {name}: {len(failed)} failing test(s), e.g. {failed[0]}")
        else:
            failures += 1
            tail = "\n".join(out.splitlines()[-12:])
            print(f"FAIL  {name}: mutant did not reach a failing assertion (exit {code})\n{tail}")

    print("== RESTORE (must be green) ==")
    for t in targets:
        code, out = run_test(t)
        if code != 0:
            print(out[-3000:])
            print(f"FAIL: restored {t} is not green")
            return 1
        print(f"  {t}: GREEN")
    if failures:
        print(f"{failures} mutant(s) were not detected")
        return 1
    print(f"all {len(selected)} mutant(s) detected")
    return 0


if __name__ == "__main__":
    sys.exit(main())
