import BigIntKnuth
import BigIntQhat
import BigIntSign
open Aeneas Aeneas.Std Result ControlFlow

/-!
# UNPROVED OBLIGATIONS (not part of the audited build)

Everything in this file is **stated and NOT proved**: each theorem below ends in `sorry`.
`lakefile.lean` does not build this module, `audit.py` does not audit it, and `regen.sh` only checks
that it still *elaborates* against the current extraction (so the statements are about the real
extracted `bigint.*` functions, not a restatement). Nothing here may be cited as proved.

It is the Knuth algorithm D theorem whose proof was not finished (the digit estimate
`qhat_estimate_spec`, the multiply-subtract and add-back steps are proved in `BigIntQhat` and
`BigIntKnuth`):

* `divrem_mag_spec` : needs the `divrem_loop` invariant
  `val u₀ = val q * V + val u ∧ val (u.drop (j+1)) < V` (with the window/whole-vector conversion that
  turns the proved additive `mul_sub_spec` / `add_back_spec` into window arithmetic), and the
  normalisation wrapper (`shl_limbs_spec`/`shr_limbs_spec`, `v`'s top limb `≥ 2^31` from
  `leading_zeros`).
-/

namespace webfold_bigint

/-- STATED, NOT PROVED. Knuth algorithm D end to end: for a nonzero divisor, `a = q * b + r`,
`r < b`, and both outputs have no trailing zero limb. -/
theorem divrem_mag_spec (a b : Slice Std.U32) (hb : 0 < val b.val)
    (hab : a.length + b.length ≤ 2 ^ 30) :
    bigint.divrem_mag a b ⦃ r =>
      val a.val = val r.1.val * val b.val + val r.2.val ∧ val r.2.val < val b.val ∧
      Trimmed r.1.val ∧ Trimmed r.2.val ⦄ := by
  sorry

end webfold_bigint
