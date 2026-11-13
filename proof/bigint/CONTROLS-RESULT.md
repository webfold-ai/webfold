## Part 1: Rust mutants, re-extracted with Charon + Aeneas (`python3 proof/bigint/controls.py`)

Provenance: the baseline and the first eight mutants are from the full run recorded earlier (their
kernels are unchanged since); the five Knuth rows are from the run at commit 64fcec3 (after `divrem_mag`
was proved), which replaces the two stale proof-uncovered Knuth rows. All were produced with real
re-extraction. They were **not** re-run for this revision: the pinned Charon toolchain
(`nightly-2026-08-18`) is not installed on the machine that produced it.

| mutant | proof-covered kernel | Rust tests | Lean proofs | verdict |
| baseline: no mutation (control) | yes | pass (ok 33 passed 0 failed) | pass (lake build passed) | OK (both pass) |
| add_carry_dropped: add_mag_raw drops the carry | yes | FAIL (FAILED 22 passed 11 failed) | FAIL (FAILED at BigIntAddSub.lean:21 Application type mismatch: The argument) | CAUGHT |
| sub_borrow_dropped: sub_mag_raw drops the borrow | yes | FAIL (FAILED 25 passed 8 failed) | FAIL (FAILED at BigIntAddSub.lean:151 Application type mismatch: The argument) | CAUGHT |
| mul_inner_off_by_one: mul_row inner loop skips the last limb of b | yes | FAIL (FAILED 24 passed 9 failed) | FAIL (FAILED at BigIntMul.lean:39 omega could not prove the goal:) | CAUGHT |
| cmp_flipped: cmp_mag compares the top differing limb the wrong way | yes | FAIL (FAILED 22 passed 11 failed) | FAIL (FAILED at BigIntBasic.lean:299 scalar_tac failed to prove the goal below.) | CAUGHT |
| trim_wrong: trimmed_len also drops limbs equal to 1 | yes | FAIL (FAILED 14 passed 19 failed) | FAIL (FAILED at BigIntBasic.lean:57 Tactic `assumption` failed) | CAUGHT |
| shl_carry_shift: shl_limbs carries the wrong bits | yes | FAIL (FAILED 22 passed 11 failed) | FAIL (FAILED at BigIntShift.lean:51 unsolved goals) | CAUGHT |
| shr_hi_shift: shr_limbs positions the high limb one bit off | yes | FAIL (FAILED 26 passed 7 failed) | FAIL (FAILED at BigIntShift.lean:142 Type mismatch) | CAUGHT |
| divrem_small_remainder: divrem_small updates the remainder with the quotient | yes | FAIL (FAILED 21 passed 12 failed) | FAIL (FAILED at BigIntDivSmall.lean:65 Unknown identifier `rem1_post`) | CAUGHT |
| knuth_wrong_normalisation: Knuth D normalises by half the needed shift | yes | pass (ok 33 passed 0 failed) | FAIL (FAILED at BigIntDivMag.lean:45 Type mismatch) | CAUGHT BY PROOF |
| knuth_no_add_back: Knuth D6 never adds back | yes | FAIL (FAILED 31 passed 2 failed) | FAIL (FAILED at BigIntDivrem.lean:234 Unknown identifier `borrowed`) | CAUGHT BY PROOF |
| knuth_qhat_untested: Knuth D3 drops the two-limb refinement test (qhat may be 2 too large) | yes | FAIL (FAILED 27 passed 6 failed) | FAIL (FAILED at BigIntQhat.lean:35 Application type mismatch: The argument) | CAUGHT BY PROOF |
| knuth_mulsub_carry_dropped: Knuth D4 mul_sub drops the product carry | yes | FAIL (FAILED 27 passed 6 failed) | FAIL (FAILED at BigIntKnuth.lean:46 Application type mismatch: The argument) | CAUGHT BY PROOF |
| knuth_addback_carry_dropped: Knuth D6 add_back drops the carry | yes | FAIL (FAILED 31 passed 2 failed) | FAIL (FAILED at BigIntKnuth.lean:208 Application type mismatch: The argument) | CAUGHT BY PROOF |

planted `sorry` makes audit.py fail: yes  (audit: FAIL forbidden token in BigIntPlanted.lean)

## Part 2: parse / format kernels, Lean-level mutants (`python3 proof/bigint/controls.py --lean-level`)

Run for this revision. No re-extraction was possible, so each bug is applied to a copy of the Rust
(the Rust tests really run it) and, by hand, to the corresponding definition in a copy of
`BigIntGen.lean` (the Lean build really runs). A hand-edited generated file is weaker evidence than a
re-extracted mutant: it shows the proofs are not vacuous for these kernels, not that Charon would
translate the Rust mutant identically.

| mutant (Lean-level: hand-applied to BigIntGen.lean, not re-extracted) | Rust tests | Lean proofs | verdict |
|---|---|---|---|
| parse_group_scale_dropped: group_value does not multiply the group scale by the radix | FAIL (FAILED 31 passed 2 failed) | FAIL (FAILED at BigIntParse.lean:319 omega could not prove the goal:) | CAUGHT BY PROOF |
| parse_group_scale_init: group_value starts the scale at 2 | FAIL (FAILED 30 passed 3 failed) | FAIL (FAILED at BigIntParseMag.lean:14 Type mismatch) | CAUGHT BY PROOF |
| digit_char_offset: digit_char writes digit 10 as 'b' | FAIL (FAILED 28 passed 5 failed) | FAIL (FAILED at BigIntParse.lean:104 omega could not prove the goal:) | CAUGHT BY PROOF |
| digit_value_boundary: digit_value accepts the digit equal to the radix | FAIL (FAILED 31 passed 2 failed) | FAIL (FAILED at BigIntParse.lean:25 Tactic `split_ifs` failed: no if-then-else conditions to split) | CAUGHT BY PROOF |
| format_strip_wrong_digit: format_digits strips most significant '1' digits instead of '0' | FAIL (FAILED 27 passed 6 failed) | FAIL (FAILED at BigIntFormat.lean:288 Tactic `assumption` failed) | CAUGHT BY PROOF |
| push_digits_no_divide: push_group_digits emits the same digit k times | FAIL (FAILED 27 passed 6 failed) | FAIL (FAILED at BigIntFormat.lean:194 unsolved goals) | CAUGHT BY PROOF |
