#!/usr/bin/env python3
"""Negative mutation controls for the C1 acquisition envelope and the C3 credential
scoping in `src/crates/webfold-core/src/fetch.rs`.

Protocol per AGENTS.md §4 Pillar 4: BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
Each mutant edits the real `src/crates/webfold-core/src/fetch.rs`, and the gate it must turn red is the
fetch contract test (`tests/fetch_transport_review.rs`) that asserts the
corresponding refusal. The transport carries none of these checks — the
redirect-loop refusal, the declared-length refusal, the accumulated-byte refusals
and the credential scoping are webfold's own — so a mutant that leaves the gate
green means the control does not exercise the invariant, and this script fails.
The two `credential-origin-*` mutants seed the envelope route's credential
scoping: with either site disabled, the cross-origin credential refusal cannot
fire and `credentials_do_not_cross_to_another_origin` goes red.

Usage:
    python3 tools/webfold/fetch_transport_controls.py            # all mutants
    python3 tools/webfold/fetch_transport_controls.py loop-guard # one mutant

Every cargo invocation runs under the shared lane lock
`/tmp/webfold-repair-cargo.lock`, so no concurrent cargo run can observe a
mutated tree while this script holds it. The tree is restored on every exit
path, including a signal or a cargo timeout.
"""

from __future__ import annotations

import argparse
import fcntl
import hashlib
import os
import re
import shutil
import subprocess
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SOURCE = os.path.join(ROOT, "src", "crates", "webfold-core", "src", "fetch.rs")
BACKUP = os.path.join(ROOT, "src", "crates", "webfold-core", "src", "fetch.rs.fetch_envelope_bak")
LOCK = "/tmp/webfold-repair-cargo.lock"
TEST_TARGET = "fetch_transport_review"

# ── anchors ───────────────────────────────────────────────────────────────────
# Each is a verbatim slice of src/crates/webfold-core/src/fetch.rs and must occur EXACTLY once, so a
# control that lands on the wrong code is a failed control, not a red gate.

LOOP_GUARD = """                if let Some(previous) = hops.iter().position(|h| h.url == current) {
                    return Err(format!(
                        "refused: redirect loop — {current} was already requested at hop {previous} and answered {}",
                        hops[previous].status
                    ));
                }
"""

LOOP_GUARD_OFF = """                let _loop_check = hops.iter().position(|h| h.url == current);
"""

DECLARED_CAP = """                if let Some(declared) = declared_length(&resp_headers) {
                    if declared > limits.max_body_bytes {
                        return Err(format!(
                            "refused: {current} declares a {declared}-byte body, over the cap of {} bytes",
                            limits.max_body_bytes
                        ));
                    }
                }
"""

DECLARED_CAP_OFF = """                let _declared = declared_length(&resp_headers);
"""

BUFFERED_CAP = """                    PendingBody::Buffered(bytes) => {
                        if bytes.len() > limits.max_body_bytes {
"""

BUFFERED_CAP_OFF = """                    PendingBody::Buffered(bytes) => {
                        if bytes.len() > usize::MAX {
"""

STREAMED_CAP = """            if self.read + chunk.len() > self.cap {
"""

STREAMED_CAP_OFF = """            if self.read + chunk.len() > usize::MAX {
"""

# ── C3 credential scoping ─────────────────────────────────────────────────────
# The envelope route hands `hop_client` the origin the caller's credential belongs
# to; a cross-origin redirect under that credential is refused there. The anchor
# carries the `remaining = total` line that only the envelope loop has, so it lands
# on that loop and not on `fetch_inner`'s identical hop call.

CRED_ORIGIN_AT_HOP = """                let (client, authority) = self.hop_client(&current, credential_origin.as_ref())?;
                // Built per hop, so the scope above applies to this hop and not to the
                // chain: the credential set is filtered by this hop's origin.
                let headers = self.request_headers(options, &authority.scope);
                let remaining = total"""

CRED_ORIGIN_AT_HOP_OFF = """                let (client, authority) = self.hop_client(&current, None)?;
                // Built per hop, so the scope above applies to this hop and not to the
                // chain: the credential set is filtered by this hop's origin.
                let headers = self.request_headers(options, &authority.scope);
                let remaining = total"""

# Where the envelope route fixes that origin at hop 0. Both routes call
# `caller_credential_origin`, so the anchor carries `withheld`'s declaration, which
# only the envelope route has.

CRED_ORIGIN_OWNER = """            let credential_origin = Self::caller_credential_origin(options, url);
            let mut withheld: Vec<String> = Vec::new();"""

CRED_ORIGIN_OWNER_OFF = """            let credential_origin: Option<crate::net_policy::Origin> = None;
            let mut withheld: Vec<String> = Vec::new();"""

MUTANTS = {
    "loop-guard": {
        "claim": "the redirect-loop refusal, which webfold owns rather than the transport",
        "edits": [(LOOP_GUARD, LOOP_GUARD_OFF)],
        "must_fail": ["redirect_loop_is_refused"],
    },
    "declared-cap": {
        "claim": "the declared Content-Length refusal, which webfold owns rather than the transport",
        "edits": [(DECLARED_CAP, DECLARED_CAP_OFF)],
        "must_fail": ["oversize_declared_length_is_refused"],
    },
    "accumulated-cap": {
        "claim": "the accumulated-byte refusals: the buffered check in acquire and the "
        "per-chunk check in BoundedChunkReader",
        "edits": [(BUFFERED_CAP, BUFFERED_CAP_OFF), (STREAMED_CAP, STREAMED_CAP_OFF)],
        "must_fail": [
            "oversize_streamed_body_is_refused_mid_read",
            "oversize_buffered_body_is_refused",
        ],
    },
    "credential-origin-dropped-at-hop": {
        "claim": "the credential origin handed to the envelope route's hop call: with "
        "`None` the hop scope is empty on every hop, so a cross-origin redirect is no "
        "longer refused and the caller's credential crosses with it",
        "edits": [(CRED_ORIGIN_AT_HOP, CRED_ORIGIN_AT_HOP_OFF)],
        "must_fail": ["credentials_do_not_cross_to_another_origin"],
    },
    "credential-origin-never-established": {
        "claim": "where the envelope route fixes the caller's credential origin at hop "
        "0; with the origin never established, `hop_client` treats every hop as "
        "credential-free and the cross-origin refusal cannot fire",
        "edits": [(CRED_ORIGIN_OWNER, CRED_ORIGIN_OWNER_OFF)],
        "must_fail": ["credentials_do_not_cross_to_another_origin"],
    },
}

# Deliberately NOT a control. Disabling the per-hop header filter alone — calling
# `request_headers` with `CredentialScope::None` in place of `&authority.scope` —
# leaves every test green, because `hop_client` refuses a cross-origin hop before
# `request_headers` is reached for it. The filter is unreachable second-barrier
# defence on this route, not an independently observable refusal; the adapter-level
# half of the same filter is covered by `net_policy_controls.py`'s `credentials`
# mutant. Recorded here rather than seeded as a check that cannot fail.


def digest(path: str) -> str:
    with open(path, "rb") as handle:
        return hashlib.sha256(handle.read()).hexdigest()


def restore(pristine: str) -> None:
    """Put the pristine source back and prove it is byte-identical.

    The backup is COPIED, never moved: an earlier version of this script moved it,
    so the second restore had nothing to restore and left a mutated
    `src/crates/webfold-core/src/fetch.rs` on disk behind a green report. The invariant is that the
    pristine bytes exist for as long as the lock is held.

    `shutil.copy`, NOT `copy2`: `copy2` preserves the source mtime, so a restored
    file can be older than the last cargo fingerprint and cargo will not rebuild
    it — the gate then runs the previous mutant's binary and reports a green or
    red result that belongs to no current source.
    """
    if not os.path.exists(BACKUP):
        sys.exit("FAIL: the pristine backup is gone; refusing to leave the tree mutated")
    shutil.copy(BACKUP, SOURCE)
    actual = digest(SOURCE)
    if actual != pristine:
        sys.exit(f"FAIL: the restored source is not byte-identical: {actual} != {pristine}")


def run_gate(label: str, expect_pass: bool, must_fail: list[str]) -> None:
    command = [
        "cargo", "test", "--locked", "--offline", "--test", TEST_TARGET, "--color", "never",
    ]
    started = time.monotonic()
    completed = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, check=False)
    elapsed = time.monotonic() - started
    output = completed.stdout + completed.stderr
    failed = sorted(set(re.findall(r"^test (\S+) \.\.\. FAILED$", output, re.MULTILINE)))
    passed = sorted(set(re.findall(r"^test (\S+) \.\.\. ok$", output, re.MULTILINE)))
    summary = re.search(r"^test result: .*$", output, re.MULTILINE)
    print(
        f"[{label:>13}] exit={completed.returncode} wall={elapsed:5.1f}s "
        f"{(summary.group(0) if summary else 'NO TEST RESULT LINE')}"
    )
    if expect_pass:
        if completed.returncode != 0:
            print(output)
            sys.exit(f"FAIL {label}: expected a green gate, got exit {completed.returncode}")
        print(f"[{label:>13}]   green: {len(passed)} tests")
        return
    # A compile error, a timeout or a panic before the assertion is not evidence
    # that the invariant was exercised: the named control must FAIL.
    if completed.returncode != 101:
        print(output)
        sys.exit(f"FAIL {label}: mutant did not reach a failing test (exit {completed.returncode})")
    missing = [name for name in must_fail if name not in failed]
    if missing:
        print(output)
        sys.exit(f"FAIL {label}: the mutant left these controls green: {missing}")
    for name in must_fail:
        print(f"[{label:>13}]   attributable red: {name} ... FAILED")
    still_green = [name for name in passed if name in must_fail]
    if still_green:
        sys.exit(f"FAIL {label}: a control reported both ok and FAILED: {still_green}")


def mutate(name: str) -> None:
    with open(SOURCE, encoding="utf-8") as handle:
        source = handle.read()
    for old, new in MUTANTS[name]["edits"]:
        occurrences = source.count(old)
        if occurrences != 1:
            sys.exit(
                f"FAIL: the anchor for {name} occurs {occurrences} times in {SOURCE}; an "
                "attributable control needs exactly one"
            )
        source = source.replace(old, new)
    with open(SOURCE, "w", encoding="utf-8") as handle:
        handle.write(source)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mutant", nargs="?", choices=sorted(MUTANTS))
    args = parser.parse_args()
    selected = [args.mutant] if args.mutant else list(MUTANTS)

    lock = open(LOCK, "w")
    fcntl.flock(lock, fcntl.LOCK_EX)
    pristine = digest(SOURCE)
    shutil.copy(SOURCE, BACKUP)
    print(f"[pristine] src/crates/webfold-core/src/fetch.rs sha256={pristine}")
    try:
        run_gate("baseline", expect_pass=True, must_fail=[])
        for name in selected:
            mutate(name)
            print(f"[{name}] mutated: {MUTANTS[name]['claim']}")
            run_gate(name, expect_pass=False, must_fail=MUTANTS[name]["must_fail"])
            restore(pristine)
            print(f"[{name}] restored src/crates/webfold-core/src/fetch.rs")
        run_gate("restore", expect_pass=True, must_fail=[])
        print(f"[all] restored src/crates/webfold-core/src/fetch.rs sha256={pristine}")
        print("[all] CONTROL_SUITE_PASS")
        return 0
    finally:
        restore(pristine)
        os.remove(BACKUP)
        lock.close()


if __name__ == "__main__":
    raise SystemExit(main())
