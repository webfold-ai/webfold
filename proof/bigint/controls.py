#!/usr/bin/env python3
"""Mutation controls: a green proof must not be vacuous.

Each mutant applies one deliberate bug to a COPY of `src/crates/webfold-view/src/cdp/pw/bigint.rs` (the working tree is never
touched; another agent builds it). For every mutant the script reports, independently:

  rust   do the Rust unit tests (kernel tests + 42,141-vector Python oracle) fail?
  lean   re-extract the mutant with Charon+Aeneas and rebuild the Lean proofs: does the build fail?
         (the first failing module / theorem is shown; a Lean failure on a kernel the proofs
         cover means the proof, not just the extraction diff, noticed the bug)

A mutant of a proof-covered kernel counts as CAUGHT only when the Lean build itself fails (an
extraction failure is inconclusive); a mutant of a kernel the package does not prove (covered=False)
can only be caught by the Rust side (or any failure), and is labelled so. Baseline (no mutation)
must pass both, and a planted `sorry` must make audit.py fail. Exit status 0 only if every control
behaves as expected.

    python3 proof/bigint/controls.py [name ...]      # default: every mutant
"""
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent.parent
LAKE_DIR = pathlib.Path(os.environ.get("BIGINT_LAKE_DIR", "/home/user/proof-tools/bigint-lake"))
AENEAS_HOME = pathlib.Path(os.environ.get("AENEAS_HOME", "/home/user/proof-tools/aeneas-release"))
LEAN_HOME = pathlib.Path(os.environ.get("LEAN_HOME", "/home/user/proof-tools/lean-4.31.0"))
CARGO_TARGET = os.environ.get("BIGINT_CONTROL_CARGO_TARGET", str(pathlib.Path(tempfile.gettempdir()) / "bigint-control-cargo"))

# name, covered-by-proof?, old text, new text, description
MUTANTS = [
    ("add_carry_dropped", True,
     "out.push(s as u32);\n        carry = s >> 32;", "out.push(s as u32);\n        carry = 0;",
     "add_mag_raw drops the carry"),
    ("sub_borrow_dropped", True,
     "let t = a[i] as u64 + BASE - limb(b, i) as u64 - borrow;\n        out.push(t as u32);\n        borrow = if t >= BASE { 0 } else { 1 };",
     "let t = a[i] as u64 + BASE - limb(b, i) as u64 - borrow;\n        out.push(t as u32);\n        borrow = 0;",
     "sub_mag_raw drops the borrow"),
    ("mul_inner_off_by_one", True,
     "let mut j = 0usize;\n    while j < b.len() {\n        let t = x * (b[j] as u64)",
     "let mut j = 0usize;\n    while j + 1 < b.len() {\n        let t = x * (b[j] as u64)",
     "mul_row inner loop skips the last limb of b"),
    ("cmp_flipped", True,
     "} else if a[i - 1] < b[i - 1] {\n        Ordering::Less", "} else if a[i - 1] > b[i - 1] {\n        Ordering::Less",
     "cmp_mag compares the top differing limb the wrong way"),
    ("trim_wrong", True,
     "while n > 0 && v[n - 1] == 0 {", "while n > 0 && v[n - 1] < 2 {",
     "trimmed_len also drops limbs equal to 1"),
    ("shl_carry_shift", True,
     "carry = (t >> 32) as u32;", "carry = (t >> 31) as u32;",
     "shl_limbs carries the wrong bits"),
    ("shr_hi_shift", True,
     "(hi << (32 - s))", "(hi << (31 - s))",
     "shr_limbs positions the high limb one bit off"),
    ("divrem_small_remainder", True,
     "rem = cur % dd;", "rem = cur / dd;",
     "divrem_small updates the remainder with the quotient"),
    ("knuth_wrong_normalisation", True,
     "fn norm_shift(top: u32) -> u32 {\n    top.leading_zeros()", "fn norm_shift(top: u32) -> u32 {\n    top.leading_zeros() / 2",
     "Knuth D normalises by half the needed shift"),
    ("knuth_no_add_back", True,
     "if borrowed {", "if false {",
     "Knuth D6 never adds back"),
    ("knuth_qhat_untested", True,
     "while qhat >= BASE || qhat * vn2 > rhat * BASE + u[j + n - 2] as u64 {", "while qhat >= BASE {",
     "Knuth D3 drops the two-limb refinement test (qhat may be 2 too large)"),
    ("knuth_mulsub_carry_dropped", True,
     "carry = p >> 32;\n        let t = u[i + j]", "carry = 0;\n        let t = u[i + j]",
     "Knuth D4 mul_sub drops the product carry"),
    ("knuth_addback_carry_dropped", True,
     "u[i + j] = sum as u32;\n        c = sum >> 32;", "u[i + j] = sum as u32;\n        c = 0;",
     "Knuth D6 add_back drops the carry"),
]


# Lean-level mutants of the parse / format kernels. The pinned Charon needs the `nightly-2026-08-18`
# toolchain, which is not available on every machine; there the mutant cannot be re-extracted. The
# same bug is then applied twice: to the Rust copy (the Rust tests really run it) and, by hand, to the
# generated `BigIntGen.lean` (text edit of exactly the corresponding definition; the Lean build then
# really runs). Used only with `--lean-level`; the results file says so.
# name, rust old, rust new, lean old, lean new, expected lean occurrences, description
LEAN_LEVEL_MUTANTS = [
    ("parse_group_scale_dropped",
     "val = val * radix + d;\n                scale *= radix;", "val = val * radix + d;\n                scale *= 1;",
     "let scale1 ← scale * radix", "let scale1 ← scale * 1#u32", 1,
     "group_value does not multiply the group scale by the radix"),
    ("parse_group_scale_init",
     "let mut scale = 1u32;", "let mut scale = 2u32;",
     "radix 0#u32 1#u32 0#usize", "radix 0#u32 2#u32 0#usize", 1,
     "group_value starts the scale at 2"),
    ("digit_char_offset",
     "b'a' + (d - 10) as u8", "b'a' + (d - 9) as u8",
     "else let i ← d - 10#u32", "else let i ← d - 9#u32", 1,
     "digit_char writes digit 10 as 'b'"),
    ("digit_value_boundary",
     "    if d < radix {\n        Some(d)", "    if d <= radix {\n        Some(d)",
     "if d < radix", "if d <= radix", 7,
     "digit_value accepts the digit equal to the radix"),
    ("format_strip_wrong_digit",
     "while n > 0 && le[n - 1] == b'0' {", "while n > 0 && le[n - 1] == b'1' {",
     "if i1 = 48#u8", "if i1 = 49#u8", 1,
     "format_digits strips most significant '1' digits instead of '0'"),
    ("push_digits_no_divide",
     "out.push(digit_char(x % radix));\n        x /= radix;", "out.push(digit_char(x % radix));\n        x /= 1;",
     "let x1 ← x / radix", "let x1 ← x / 1#u32", 1,
     "push_group_digits emits the same digit k times"),
]


def run_lean_level(name, rold, rnew, lold, lnew, cnt, desc):
    with tempfile.TemporaryDirectory(prefix=f"bigint-leanmut-{name}-") as t:
        tmp = pathlib.Path(t)
        make_workspace(tmp, rold, rnew)
        gen = tmp / "proof/bigint/BigIntGen.lean"
        text = gen.read_text()
        if text.count(lold) != cnt:
            raise SystemExit(f"controls: Lean anchor occurs {text.count(lold)} times, expected {cnt}: {lold!r}")
        gen.write_text(text.replace(lold, lnew))
        rok, rmsg = rust_tests(tmp)
        pb = tmp / "proof/bigint"
        r = sh(["lake", "build"], pb)
        out = r.stdout + r.stderr
        if r.returncode == 0:
            lok, lmsg = True, "lake build passed"
        else:
            errs = re.findall(r"error: (\S+\.lean):(\d+):\d+: (.{0,90})", out)
            lok, lmsg = False, (f"FAILED at {errs[0][0]}:{errs[0][1]} {errs[0][2]}" if errs else "failed (no error line)")
    return name, True, desc, rok, rmsg, lok, lmsg


def main_lean_level(want):
    results = []
    bad = False
    for m in LEAN_LEVEL_MUTANTS:
        if want and m[0] not in want:
            continue
        r = run_lean_level(*m)
        results.append(r)
        if r[5] or not r[6].startswith("FAILED at"):
            bad = True
    lines = ["| mutant (Lean-level: hand-applied to BigIntGen.lean, not re-extracted) | Rust tests | Lean proofs | verdict |", "|---|---|---|---|"]
    for name, covered, desc, rok, rmsg, lok, lmsg in results:
        verdict = "CAUGHT BY PROOF" if (not lok and lmsg.startswith("FAILED at")) else "NOT CAUGHT BY PROOF"
        lines.append(f"| {name}: {desc} | {'FAIL' if not rok else 'pass'} ({rmsg}) | {'FAIL' if not lok else 'pass'} ({lmsg}) | {verdict} |")
    text = "\n".join(lines)
    (HERE / "CONTROLS-RESULT.lean-level.md").write_text(text + "\n")
    print(text)
    sys.exit(1 if bad else 0)


def sh(cmd, cwd, env=None, timeout=3000):
    e = dict(os.environ)
    e["PATH"] = f"{LEAN_HOME}/bin:" + e["PATH"]
    e["AENEAS_HOME"] = str(AENEAS_HOME)
    e["LEAN_HOME"] = str(LEAN_HOME)
    e["BIGINT_LAKE_DIR"] = str(LAKE_DIR)
    if env:
        e.update(env)
    return subprocess.run(cmd, cwd=cwd, env=e, capture_output=True, text=True, timeout=timeout)


def make_workspace(tmp: pathlib.Path, old: str | None, new: str | None):
    """Copy the Rust sources and the Lean package into `tmp`, applying one mutation."""
    (tmp / "src/cdp/pw").mkdir(parents=True)
    (tmp / "tests/fixtures/bigint").mkdir(parents=True)
    (tmp / "proof/extract_bigint").mkdir(parents=True)
    (tmp / "proof/bigint").mkdir(parents=True)
    src = (ROOT / "src/crates/webfold-view/src/cdp/pw/bigint.rs").read_text()
    if old is not None:
        if src.count(old) != 1:
            raise SystemExit(f"controls: mutation anchor occurs {src.count(old)} times: {old!r}")
        src = src.replace(old, new)
    (tmp / "src/crates/webfold-view/src/cdp/pw/bigint.rs").write_text(src)
    shutil.copy(ROOT / "src/crates/webfold-view/src/cdp/pw/bigint_tests.rs", tmp / "src/crates/webfold-view/src/cdp/pw/bigint_tests.rs")
    shutil.copy(ROOT / "tests/fixtures/bigint/oracle.py", tmp / "tests/fixtures/bigint/oracle.py")
    (tmp / "Cargo.toml").write_text('[package]\nname = "bigint_mut"\nversion = "0.0.0"\nedition = "2021"\n[lib]\npath = "lib.rs"\n[workspace]\n')
    (tmp / "lib.rs").write_text('#[path = "src/crates/webfold-view/src/cdp/pw/bigint.rs"]\n#[allow(dead_code)]\npub mod bigint;\n')
    for f in ("Cargo.toml", "Cargo.lock", "lib.rs"):
        if (ROOT / "proof/extract_bigint" / f).exists():
            shutil.copy(ROOT / "proof/extract_bigint" / f, tmp / "proof/extract_bigint" / f)
    for f in HERE.iterdir():
        if f.is_file() and f.suffix in (".lean", ".py", ".sh", ".pins", ".json") or f.name in ("lean-toolchain",):
            shutil.copy(f, tmp / "proof/bigint" / f.name)
    pb = tmp / "proof/bigint"
    (pb / ".lake").mkdir()
    (pb / ".lake/packages").symlink_to(LAKE_DIR / "packages")  # one Mathlib copy only
    (pb / "aeneas-backend").symlink_to(AENEAS_HOME / "backends/lean")


def rust_tests(tmp):
    r = sh(["cargo", "test", "--lib", "--quiet"], tmp, env={"CARGO_TARGET_DIR": CARGO_TARGET, "CARGO_INCREMENTAL": "0"})
    out = r.stdout + r.stderr
    m = re.search(r"test result: (\w+)\. (\d+) passed; (\d+) failed", out)
    return r.returncode == 0, (f"{m.group(1)} {m.group(2)} passed {m.group(3)} failed" if m else "build failed" if "error" in out else "?")


def lean_build(tmp):
    pb = tmp / "proof/bigint"
    r = sh(["bash", "regen.sh", "--no-audit"], pb)
    out = r.stdout + r.stderr
    if "FAIL" in out and "tool identity" in out:
        raise SystemExit("controls: tool identity failure\n" + out[-800:])
    if r.returncode == 0:
        return True, "lake build passed"
    if "== lake ==" not in out:
        return False, "EXTRACTION failed before Lean ran (inconclusive: not a proof failure)"
    errs = re.findall(r"error: (\S+\.lean):(\d+):\d+: (.{0,90})", out)
    first = f"{errs[0][0]}:{errs[0][1]} {errs[0][2]}" if errs else "failed (no error line)"
    return False, f"FAILED at {first}"


def run_mutant(name, covered, old, new, desc):
    with tempfile.TemporaryDirectory(prefix=f"bigint-mut-{name}-") as t:
        tmp = pathlib.Path(t)
        make_workspace(tmp, old, new)
        rok, rmsg = rust_tests(tmp)
        lok, lmsg = lean_build(tmp)
    return name, covered, desc, rok, rmsg, lok, lmsg


def audit_negative():
    """A theorem proved with `sorry` must make audit.py fail."""
    with tempfile.TemporaryDirectory(prefix="bigint-mut-audit-") as t:
        tmp = pathlib.Path(t)
        make_workspace(tmp, None, None)
        pb = tmp / "proof/bigint"
        (pb / "BigIntPlanted.lean").write_text(
            "import BigIntVal\nnamespace webfold_bigint\n-- HEADLINE webfold_bigint.planted\n"
            "theorem planted : 1 = 2 := by sorry\nend webfold_bigint\n")
        r = sh(["python3", "audit.py"], pb)
        return r.returncode != 0, (r.stdout + r.stderr).strip().splitlines()[-1] if (r.stdout + r.stderr).strip() else ""


def main():
    if "--lean-level" in sys.argv:
        main_lean_level(set(a for a in sys.argv[1:] if a != "--lean-level"))
    want = set(sys.argv[1:])
    results = []
    bad = False
    base = run_mutant("baseline", True, None, None, "no mutation (control)")
    results.append(base)
    if not (base[3] and base[5]):
        bad = True
    for m in MUTANTS:
        if want and m[0] not in want:
            continue
        r = run_mutant(*m)
        results.append(r)
        # a proof-covered mutant must be caught by the PROOF (Lean build fails), not only by the tests
        caught = (not r[5] and r[6].startswith("FAILED at")) if r[1] else ((not r[3]) or (not r[5]))
        if not caught:
            bad = True
    aud_ok, aud_msg = audit_negative()
    if not aud_ok:
        bad = True
    lines = ["| mutant | proof-covered kernel | Rust tests | Lean proofs | verdict |", "|---|---|---|---|---|"]
    for name, covered, desc, rok, rmsg, lok, lmsg in results:
        if name == "baseline":
            verdict = "OK (both pass)" if rok and lok else "BROKEN BASELINE"
        else:
            if covered:
                verdict = "CAUGHT BY PROOF" if (not lok and lmsg.startswith("FAILED at")) else "NOT CAUGHT BY PROOF"
            else:
                verdict = "CAUGHT" if (not rok or not lok) else "NOT CAUGHT"
        lines.append(f"| {name}: {desc} | {'yes' if covered else 'no'} | "
                     f"{'FAIL' if not rok else 'pass'} ({rmsg}) | {'FAIL' if not lok else 'pass'} ({lmsg}) | {verdict} |")
    lines.append(f"\nplanted `sorry` makes audit.py fail: {'yes' if aud_ok else 'NO'}  ({aud_msg})")
    text = "\n".join(lines)
    # a run restricted to named mutants must not overwrite the full result table
    (HERE / ("CONTROLS-RESULT.partial.md" if want else "CONTROLS-RESULT.md")).write_text(text + "\n")
    print(text)
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
