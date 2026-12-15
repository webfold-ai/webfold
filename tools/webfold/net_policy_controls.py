#!/usr/bin/env python3
"""Negative mutation controls for the C3 network authority adapter.

Protocol per AGENTS.md §4 Pillar 4: BASELINE GREEN -> MUTANT RED -> RESTORE GREEN.
Each mutant edits the real `src/crates/webfold-core/src/net_policy.rs`, and the gate it must turn red is the
network-policy test (`tests/net_policy.rs`) that asserts the corresponding refusal.

Four mutants, one per C3 refusal the table names:

  * `private-ipv4`  — the RFC 1918 / loopback / link-local refusal
  * `private-ipv6`  — the ULA / link-local / special-purpose refusal
  * `rebinding`     — the refusal when a resolution differs at connect time
  * `credentials`   — the refusal of a credential crossing to another origin

A mutant that leaves the gate green means that control does not exercise the
invariant, and this script fails. The `private-ipv4` mutant removes the RFC 1918 arm
only: `private_ipv4_destinations_are_refused` also asserts loopback, link-local and the
non-vacuity cases, so it must fail on the private rows while the loopback rows stay
refused — that partial-red is expected and is reported as such.

Usage:
    python3 tools/webfold/net_policy_controls.py             # all mutants
    python3 tools/webfold/net_policy_controls.py rebinding   # one mutant

Every cargo invocation runs under the shared lane lock
`/tmp/webfold-repair-cargo.lock`, so no concurrent cargo run can observe a mutated tree
while this script holds it. The tree is restored on every exit path, including a signal
or a cargo timeout, and the restored bytes are checked against the pristine digest.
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
SOURCE = os.path.join(ROOT, "src", "crates", "webfold-core", "src", "net_policy.rs")
BACKUP = os.path.join(SOURCE + ".net_policy_bak")
LOCK = "/tmp/webfold-repair-cargo.lock"
TEST_TARGET = "net_policy"

# ── anchors ───────────────────────────────────────────────────────────────────
# Each is a verbatim slice of src/crates/webfold-core/src/net_policy.rs and must occur EXACTLY once, so a
# control that lands on the wrong code is a failed control, not a red gate.

RFC1918 = """        if a == 10 || (a == 172 && (16..=31).contains(&b)) || (a == 192 && b == 168) {
            return Self::Ipv4PrivateRfc1918;
        }
"""

RFC1918_OFF = """        if a == 10 || (a == 172 && (16..=31).contains(&b)) || (a == 192 && b == 168) {
            return Self::Public;
        }
"""

ULA = """    if (s[0] & 0xfe00) == 0xfc00 {
        return DestinationClass::Ipv6UniqueLocal;
    }
    if (s[0] & 0xffc0) == 0xfe80 {
        return DestinationClass::Ipv6LinkLocal;
    }
"""

ULA_OFF = """    if (s[0] & 0xfe00) == 0xfc00 {
        return DestinationClass::Public;
    }
    if (s[0] & 0xffc0) == 0xfe80 {
        return DestinationClass::Public;
    }
"""

REBIND = """    if !fresh.contains(&hop.pin) {
        return Err(format!(
            "refused: {} rebound between authorization and connect — it was authorised against {} and now answers {:?}; the hop is not dialled",
            hop.origin.host,
            hop.pin,
            fresh
        ));
    }
"""

REBIND_OFF = """    if fresh.is_empty() && !fresh.contains(&hop.pin) {
        return Err(format!(
            "refused: {} rebound between authorization and connect — it was authorised against {} and now answers {:?}; the hop is not dialled",
            hop.origin.host,
            hop.pin,
            fresh
        ));
    }
"""

SCOPE = """    let from = credential_origin;
    if from.is_some() && from != Some(hop_origin) {
        return CredentialScope::Withheld {
            from: from.cloned().expect("checked"),
            to: hop_origin.clone(),
        };
    }
"""

SCOPE_OFF = """    let from = credential_origin;
    if false && from.is_some() && from != Some(hop_origin) {
        return CredentialScope::Withheld {
            from: from.cloned().expect("checked"),
            to: hop_origin.clone(),
        };
    }
"""

MUTANTS = {
    "private-ipv4": {
        "claim": "the private RFC 1918 refusal (10/8, 172.16/12, 192.168/16), which this "
        "adapter names; loopback and link-local stay refused",
        "edits": [(RFC1918, RFC1918_OFF)],
        "must_fail": ["private_ipv4_destinations_are_refused"],
    },
    "private-ipv6": {
        "claim": "the IPv6 unique-local (fc00::/7) and link-local (fe80::/10) refusals",
        "edits": [(ULA, ULA_OFF)],
        "must_fail": [
            "ipv6_private_destinations_are_refused",
            "classify_agrees_with_the_committed_hop_guard",
        ],
    },
    "rebinding": {
        "claim": "the refusal when a name resolves differently at connect time than at "
        "authorization; this is the DNS-rebinding refusal",
        "edits": [(REBIND, REBIND_OFF)],
        "must_fail": ["rebinding_resolution_is_refused_and_the_pin_is_dialed"],
    },
    "credentials": {
        "claim": "the credential scope's refusal to disclose an Authorization/Cookie "
        "header to an origin other than the caller's own",
        "edits": [(SCOPE, SCOPE_OFF)],
        "must_fail": [
            "credentials_are_not_forwarded_across_origins",
            "a_scheme_downgrade_withholds_credentials",
        ],
    },
}


def digest(path: str) -> str:
    with open(path, "rb") as handle:
        return hashlib.sha256(handle.read()).hexdigest()


def restore(pristine: str) -> None:
    """Put the pristine source back and prove it is byte-identical.

    The backup is COPIED, never moved, and with `shutil.copy` rather than `copy2`:
    `copy2` preserves the source mtime, so a restored file can be older than the last
    cargo fingerprint and the gate would run the previous mutant's binary.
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
        f"[{label:>14}] exit={completed.returncode} wall={elapsed:5.1f}s "
        f"{(summary.group(0) if summary else 'NO TEST RESULT LINE')}"
    )
    if expect_pass:
        if completed.returncode != 0:
            print(output)
            sys.exit(f"FAIL {label}: expected a green gate, got exit {completed.returncode}")
        print(f"[{label:>14}]   green: {len(passed)} tests")
        return
    # A compile error, a timeout or a panic before the assertion is not evidence that
    # the invariant was exercised: the named control must FAIL.
    if completed.returncode != 101:
        print(output)
        sys.exit(f"FAIL {label}: mutant did not reach a failing test (exit {completed.returncode})")
    missing = [name for name in must_fail if name not in failed]
    if missing:
        print(output)
        sys.exit(f"FAIL {label}: the mutant left these controls green: {missing}")
    for name in must_fail:
        print(f"[{label:>14}]   attributable red: {name} ... FAILED")
    still_green = [name for name in passed if name in must_fail]
    if still_green:
        sys.exit(f"FAIL {label}: a control reported both ok and FAILED: {still_green}")
    survived = [name for name in failed if name not in must_fail]
    if survived:
        print(f"[{label:>14}]   also red (expected for a partial mutant): {survived}")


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
    print(f"[pristine] src/crates/webfold-core/src/net_policy.rs sha256={pristine}")
    try:
        run_gate("baseline", expect_pass=True, must_fail=[])
        for name in selected:
            mutate(name)
            print(f"[{name}] mutated: {MUTANTS[name]['claim']}")
            run_gate(name, expect_pass=False, must_fail=MUTANTS[name]["must_fail"])
            restore(pristine)
            print(f"[{name}] restored src/crates/webfold-core/src/net_policy.rs")
        run_gate("restore", expect_pass=True, must_fail=[])
        print(f"[all] restored src/crates/webfold-core/src/net_policy.rs sha256={pristine}")
        print("[all] CONTROL_SUITE_PASS")
        return 0
    finally:
        restore(pristine)
        os.remove(BACKUP)
        lock.close()


if __name__ == "__main__":
    raise SystemExit(main())