import BigIntGen
import BigIntVal
import BigIntBasic
import BigIntSign
open Aeneas Aeneas.Std Result ControlFlow

namespace webfold_bigint

/-- `cmp_signed_parts` orders two normalised sign-magnitude pairs (zero is not negative) exactly as
the denoted integers `sval` are ordered. -/
-- HEADLINE webfold_bigint.cmp_signed_parts_spec
theorem cmp_signed_parts_spec (an : Bool) (am : Slice Std.U32) (bn : Bool) (bm : Slice Std.U32)
    (ha : an = true → val am.val ≠ 0) (hb : bn = true → val bm.val ≠ 0) :
    bigint.cmp_signed_parts an am bn bm ⦃ r =>
      (r = Ordering.lt ↔ sval an am.val < sval bn bm.val) ∧
      (r = Ordering.eq ↔ sval an am.val = sval bn bm.val) ∧
      (r = Ordering.gt ↔ sval bn bm.val < sval an am.val) ⦄ := by
  unfold bigint.cmp_signed_parts
  cases an <;> cases bn <;> simp only [sval, Bool.false_eq_true, if_true, if_false, ite_true, ite_false]
  · -- ff
    refine WP.spec_mono (cmp_mag_spec am bm) ?_
    rintro r ⟨h1, h2, h3⟩
    refine ⟨?_, ?_, ?_⟩
    · rw [h1]; omega
    · rw [h2]; omega
    · rw [h3]; omega
  · -- ft: am >= 0 > -bm
    have hb' := hb rfl
    rw [WP.spec_ok]
    exact ⟨iff_of_false (by decide) (by omega), iff_of_false (by decide) (by omega),
      iff_of_true rfl (by omega)⟩
  · -- tf
    have ha' := ha rfl
    rw [WP.spec_ok]
    exact ⟨iff_of_true rfl (by omega), iff_of_false (by decide) (by omega),
      iff_of_false (by decide) (by omega)⟩
  · -- tt: compares the magnitudes the other way round
    refine WP.spec_mono (cmp_mag_spec bm am) ?_
    rintro r ⟨h1, h2, h3⟩
    refine ⟨?_, ?_, ?_⟩
    · rw [h1]; omega
    · rw [h2]; omega
    · rw [h3]; omega

end webfold_bigint
