import BigIntKnuth
import BigIntSign
open Aeneas Aeneas.Std Result ControlFlow

/-!
# UNPROVED OBLIGATIONS (not part of the audited build)

Everything in this file is **stated and NOT proved**: each theorem below ends in `sorry`.
`lakefile.lean` does not build this module, `audit.py` does not audit it, and `regen.sh` only checks
that it still *elaborates* against the current extraction (so the statements are about the real
extracted `bigint.*` functions, not a restatement). Nothing here may be cited as proved.

They are the Knuth algorithm D pieces whose proofs were not finished:

* `qhat_estimate_spec` : Knuth's quotient-digit estimate is `q` or `q + 1` (Theorem B plus the
  two-limb test of step D3). The missing lemma is the pure-`Nat` inequality chain
  `q ≤ qhat₀`, `qhat₀ ≤ q + 2` for a divisor whose top limb is `≥ 2^31`, and that the test loop
  (`qhat ≥ B ∨ qhat * vn2 > rhat * B + u[j+n-2]`) never decrements below `q` and stops at `≤ q + 1`.
* `divrem_mag_spec` : needs the above, the `divrem_loop` invariant
  `val u₀ = val q * V + val u ∧ val (u.drop (j+1)) < V` (with the window/whole-vector conversion that
  turns the proved additive `mul_sub_spec` / `add_back_spec` into window arithmetic), and the
  normalisation wrapper (`shl_limbs_spec`/`shr_limbs_spec`, `v`'s top limb `≥ 2^31` from
  `leading_zeros`).
-/

namespace webfold_bigint

/-- STATED, NOT PROVED. Knuth D3: for a divisor `v` of `n ≥ 2` limbs with top limb `≥ 2^31`, and a
window `W = u[j ..= j+n]` with `W < V * 2^32`, the estimate is the true digit `⌊W / V⌋` or one more,
and fits one limb. -/
theorem qhat_estimate_spec (u : Slice Std.U32) (vn1 vn2 : Std.U64) (j n : Std.Usize)
    (vl : List Std.U32) (hn : 2 ≤ n.val) (hvl : vl.length = n.val)
    (hv1 : vn1.val = lm vl (n.val - 1)) (hv2 : vn2.val = lm vl (n.val - 2))
    (hnorm : 2 ^ 31 ≤ vn1.val) (hju : j.val + n.val < u.length)
    (hW : val ((u.val.drop j.val).take (n.val + 1)) < val vl * 2 ^ 32) :
    bigint.qhat_estimate u vn1 vn2 j n ⦃ r =>
      val ((u.val.drop j.val).take (n.val + 1)) / val vl ≤ r.val ∧
      r.val ≤ val ((u.val.drop j.val).take (n.val + 1)) / val vl + 1 ∧ r.val < 2 ^ 32 ⦄ := by
  sorry

/-- STATED, NOT PROVED. Knuth algorithm D end to end: for a nonzero divisor, `a = q * b + r`,
`r < b`, and both outputs have no trailing zero limb. -/
theorem divrem_mag_spec (a b : Slice Std.U32) (hb : 0 < val b.val)
    (hab : a.length + b.length ≤ 2 ^ 30) :
    bigint.divrem_mag a b ⦃ r =>
      val a.val = val r.1.val * val b.val + val r.2.val ∧ val r.2.val < val b.val ∧
      Trimmed r.1.val ∧ Trimmed r.2.val ⦄ := by
  sorry

end webfold_bigint
