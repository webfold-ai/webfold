import BigIntGen
import BigIntVal
import BigIntBasic
import BigIntAddSub
import BigIntMul
import BigIntKaratsuba
open Aeneas Aeneas.Std Result ControlFlow

/-!
# The sign layer: `norm_parts`, `add_signed_parts`, `mul_signed_parts`

A `BigInt` is a `(neg : Bool, mag : Vec<u32>)` pair, denoting the integer `sval neg mag`. The public
`BigInt::{add, sub, mul}` are these kernels plus the `MAX_BITS` size check (the size check is an
`Err(TooLarge)` guard; it is not part of what is proved here).
-/

namespace webfold_bigint

/-- The integer denoted by a sign-magnitude pair. -/
def sval (neg : Bool) (mag : List Std.U32) : Int :=
  if neg then -(val mag : Int) else (val mag : Int)

-- HEADLINE webfold_bigint.norm_parts_spec
/-- `norm_parts` keeps the denoted integer, trims the magnitude and never makes zero negative. -/
@[step] theorem norm_parts_spec (neg : Bool) (mag : Slice Std.U32) :
    bigint.norm_parts neg mag ⦃ r =>
      sval r.1 r.2.val = sval neg mag.val ∧ Trimmed r.2.val ∧ (r.1 = true → r.2.val ≠ []) ∧
      r.2.val.length ≤ mag.length ⦄ := by
  unfold bigint.norm_parts
  step with trim_spec' mag
  have hlen : (m.len != 0#usize) = true ↔ m.val ≠ [] := by
    have : (m.len != 0#usize) = true ↔ m.len ≠ 0#usize := by simp
    rw [this]
    constructor
    · intro h hm
      apply h
      apply UScalar.eq_of_val_eq
      simp [hm]
    · intro h hz
      apply h
      have := congrArg UScalar.val hz
      simpa using this
  cases neg
  · simp only [Bool.false_eq_true, if_false, WP.spec_ok]
    refine ⟨?_, m_post2, by simp, by omega⟩
    simp [sval, m_post1]
  · simp only [if_true]
    step*
    refine ⟨?_, m_post2, hlen.mp, m_post⟩
    by_cases hm : m.val = []
    · have h0 : (m.len != 0#usize) = false := by
        by_contra h
        have := hlen.mp (by simpa using h)
        exact this hm
      have hv : val m.val = 0 := by rw [hm]; rfl
      simp [sval, h0, hv, m_post1] at *
      omega
    · have h1 : (m.len != 0#usize) = true := hlen.mpr hm
      simp [sval, h1, m_post1]

-- HEADLINE webfold_bigint.add_signed_parts_spec
/-- Signed addition: `sval r = sval a + sval b` over `ℤ`, normalised result. -/
@[step] theorem add_signed_parts_spec (an : Bool) (am : Slice Std.U32) (bn : Bool)
    (bm : Slice Std.U32) (ha : am.length < Std.Usize.max) (hb : bm.length < Std.Usize.max) :
    bigint.add_signed_parts an am bn bm ⦃ r =>
      sval r.1 r.2.val = sval an am.val + sval bn bm.val ∧ Trimmed r.2.val ∧
      (r.1 = true → r.2.val ≠ []) ⦄ := by
  unfold bigint.add_signed_parts
  by_cases hab : an = bn
  · rw [if_pos hab]
    step*
    refine ⟨?_, r_post1, r_post2⟩
    rw [r_post]; simp only [deref_val]
    subst hab
    cases an <;> simp [sval, v_post] <;> omega
  · rw [if_neg hab]
    step*
    all_goals
      refine ⟨?_, r_post1, r_post2⟩
      rw [r_post]; simp only [deref_val]
      cases an <;> cases bn <;> simp [sval] at hab ⊢ <;> omega

-- HEADLINE webfold_bigint.mul_signed_parts_spec
/-- Signed multiplication: `sval r = sval a * sval b` over `ℤ`, normalised result. -/
@[step] theorem mul_signed_parts_spec (an : Bool) (am : Slice Std.U32) (bn : Bool)
    (bm : Slice Std.U32) (hab : am.length + bm.length ≤ 2 ^ 30) :
    bigint.mul_signed_parts an am bn bm ⦃ r =>
      sval r.1 r.2.val = sval an am.val * sval bn bm.val ∧ Trimmed r.2.val ∧
      (r.1 = true → r.2.val ≠ []) ⦄ := by
  unfold bigint.mul_signed_parts
  step with mul_mag_spec am bm hab
  step*
  refine ⟨?_, r_post1, r_post2⟩
  rw [r_post]; simp only [deref_val]
  cases an <;> cases bn <;> simp [sval, v_post]

theorem tdiv_nat (A B : Nat) : Int.tdiv (A : Int) (B : Int) = ((A / B : Nat) : Int) := rfl
theorem tmod_nat (A B : Nat) : Int.tmod (A : Int) (B : Int) = ((A % B : Nat) : Int) := rfl

/-- Signed truncated quotient and remainder from the magnitude quotient and remainder. -/
theorem sval_tdiv_tmod (an bn : Bool) (A B Q R : Nat) (hB : 0 < B) (hA : A = Q * B + R)
    (hR : R < B) :
    (if (an != bn) = true then -(Q : Int) else (Q : Int)) =
      Int.tdiv (if an = true then -(A : Int) else (A : Int)) (if bn = true then -(B : Int) else (B : Int)) ∧
    (if an = true then -(R : Int) else (R : Int)) =
      Int.tmod (if an = true then -(A : Int) else (A : Int)) (if bn = true then -(B : Int) else (B : Int)) := by
  have hQ : Q = A / B := by
    rw [hA, Nat.add_comm, Nat.add_mul_div_right _ _ hB, Nat.div_eq_of_lt hR]; simp
  have hR' : R = A % B := by
    rw [hA, Nat.add_comm, Nat.add_mul_mod_self_right, Nat.mod_eq_of_lt hR]
  subst hQ; subst hR'
  cases an <;> cases bn <;>
    simp [Int.neg_tdiv, Int.tdiv_neg, Int.neg_tmod, Int.tmod_neg, tdiv_nat, tmod_nat]

/-- Truncated division on sign-magnitude pairs: `(Int.tdiv, Int.tmod)` of the denoted integers.
CONDITIONAL: the magnitude division `divrem_mag` is a hypothesis (`hdm`), because Knuth algorithm D
itself is not proved in this package (see `BIGINT-PROOF-STATUS.md`). -/
-- HEADLINE webfold_bigint.divrem_signed_parts_of_divrem_mag
theorem divrem_signed_parts_of_divrem_mag (an : Bool) (am : Slice Std.U32) (bn : Bool)
    (bm : Slice Std.U32) (hb : 0 < val bm.val)
    (hdm : bigint.divrem_mag am bm ⦃ r =>
      val am.val = val r.1.val * val bm.val + val r.2.val ∧ val r.2.val < val bm.val ⦄) :
    bigint.divrem_signed_parts an am bn bm ⦃ r =>
      sval r.1 r.2.1.val = Int.tdiv (sval an am.val) (sval bn bm.val) ∧
      sval r.2.2.1 r.2.2.2.val = Int.tmod (sval an am.val) (sval bn bm.val) ∧
      Trimmed r.2.1.val ∧ Trimmed r.2.2.2.val ∧
      (r.1 = true → r.2.1.val ≠ []) ∧ (r.2.2.1 = true → r.2.2.2.val ≠ []) ⦄ := by
  unfold bigint.divrem_signed_parts
  step with hdm
  step*
  simp only [deref_val] at qn_post rn_post
  have h := sval_tdiv_tmod an bn (val am.val) (val bm.val) (val q.val) (val r.val) hb q_post q_post1
  refine ⟨?_, ?_, qn_post1, rn_post1, qn_post2, rn_post2⟩
  · rw [qn_post]; simpa [sval] using h.1
  · rw [rn_post]; simpa [sval] using h.2

end webfold_bigint
