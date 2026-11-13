| mutant | proof-covered kernel | Rust tests | Lean proofs | verdict |
|---|---|---|---|---|
| baseline: no mutation (control) | yes | pass (ok 33 passed 0 failed) | pass (lake build passed) | OK (both pass) |
| add_carry_dropped: add_mag_raw drops the carry | yes | FAIL (FAILED 22 passed 11 failed) | FAIL (FAILED at BigIntAddSub.lean:21 Application type mismatch: The argument) | CAUGHT |
| sub_borrow_dropped: sub_mag_raw drops the borrow | yes | FAIL (FAILED 25 passed 8 failed) | FAIL (FAILED at BigIntAddSub.lean:151 Application type mismatch: The argument) | CAUGHT |
| mul_inner_off_by_one: mul_row inner loop skips the last limb of b | yes | FAIL (FAILED 24 passed 9 failed) | FAIL (FAILED at BigIntMul.lean:39 omega could not prove the goal:) | CAUGHT |
| cmp_flipped: cmp_mag compares the top differing limb the wrong way | yes | FAIL (FAILED 22 passed 11 failed) | FAIL (FAILED at BigIntBasic.lean:299 scalar_tac failed to prove the goal below.) | CAUGHT |
| trim_wrong: trimmed_len also drops limbs equal to 1 | yes | FAIL (FAILED 14 passed 19 failed) | FAIL (FAILED at BigIntBasic.lean:57 Tactic `assumption` failed) | CAUGHT |
| shl_carry_shift: shl_limbs carries the wrong bits | yes | FAIL (FAILED 22 passed 11 failed) | FAIL (FAILED at BigIntShift.lean:51 unsolved goals) | CAUGHT |
| shr_hi_shift: shr_limbs positions the high limb one bit off | yes | FAIL (FAILED 26 passed 7 failed) | FAIL (FAILED at BigIntShift.lean:142 Type mismatch) | CAUGHT |
| divrem_small_remainder: divrem_small updates the remainder with the quotient | yes | FAIL (FAILED 21 passed 12 failed) | FAIL (FAILED at BigIntDivSmall.lean:65 Unknown identifier `rem1_post`) | CAUGHT |
| knuth_wrong_normalisation: Knuth D normalises by half the needed shift (Knuth D is NOT proved: Rust tests only) | no | pass (ok 33 passed 0 failed) | pass (lake build passed) | NOT CAUGHT |
| knuth_no_add_back: Knuth D never adds back (Knuth D is NOT proved: Rust tests only) | no | FAIL (FAILED 31 passed 2 failed) | pass (lake build passed) | CAUGHT |

planted `sorry` makes audit.py fail: yes  (audit: FAIL forbidden token in BigIntPlanted.lean)
