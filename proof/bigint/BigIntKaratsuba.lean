import BigIntGen
import BigIntVal
import BigIntBasic
import BigIntAddSub
import BigIntMul
open Aeneas Aeneas.Std Result ControlFlow

/-!
# `mul_mag` (schoolbook below the threshold, Karatsuba above)

`val (mul_mag a b) = val a * val b`, by strong induction on `a.length + b.length`: every recursive
call of the extracted `bigint.mul_mag` is on strictly smaller total length.
-/

namespace webfold_bigint

/-- The length arithmetic of one Karatsuba step. -/
theorem kara_arith (la lb n m ma mb : Nat) (hla : 1 ≤ la) (hlb : 1 ≤ lb) (hsum : la + lb ≤ n)
    (hs : 32 ≤ min la lb) (hm : m = max la lb / 2) (hma : ma = min m la) (hmb : mb = min m lb) :
    1 ≤ ma ∧ 1 ≤ mb ∧ ma ≤ la ∧ mb ≤ lb ∧ ma + mb < la + lb ∧ (la - ma) + (lb - mb) < la + lb ∧
    max ma (la - ma) + 1 + (max mb (lb - mb) + 1) < la + lb ∧ 2 * m ≤ la + lb := by
  omega

/-- Splitting a limb list at `ma = min m len`: the high part sits at `2^(32 m)` either way. -/
theorem split_val (A : List Std.U32) (m ma : Nat) (h : ma = min m A.length) :
    val A = val (A.take ma) + 2 ^ (32 * m) * val (A.drop ma) := by
  by_cases hm : m ≤ A.length
  · have : ma = m := by omega
    subst this
    exact val_split A ma (by omega)
  · have : ma = A.length := by omega
    subst this
    simp

set_option maxHeartbeats 2000000 in
theorem mul_mag_spec_aux (n : Nat) : n ≤ 2 ^ 30 → ∀ (ain bin : Slice Std.U32),
    ain.length + bin.length = n →
    bigint.mul_mag ain bin ⦃ r => val r.val = val ain.val * val bin.val ∧ Trimmed r.val ∧
      r.val.length ≤ ain.length + bin.length ⦄ := by
  induction n using Nat.strong_induction_on with
  | _ n ih =>
    intro hn31 ain bin hn
    have ih' : ∀ x y : Slice Std.U32, x.length + y.length < n →
        bigint.mul_mag x y ⦃ r => val r.val = val x.val * val y.val ∧ Trimmed r.val ∧
          r.val.length ≤ x.length + y.length ⦄ :=
      fun x y h => ih _ h (by omega) x y rfl
    clear ih
    unfold bigint.mul_mag
    step with trim_spec' ain
    step with trim_spec' bin
    have hNil : ∀ v : alloc.vec.Vec Std.U32, v.len = 0#usize → v.val = [] := by
      intro v hv
      have : v.val.length = 0 := by have := congrArg UScalar.val hv; simpa using this
      exact List.length_eq_zero_iff.mp this
    by_cases ha0 : a.len = 0#usize
    · rw [if_pos ha0, WP.spec_ok]
      have := hNil a ha0
      rw [this] at a_post1; simp at a_post1
      refine ⟨?_, by simp [alloc.vec.Vec.new, Trimmed], by simp [alloc.vec.Vec.new]⟩
      simp [alloc.vec.Vec.new, a_post1]
    rw [if_neg ha0]
    by_cases hb0 : b.len = 0#usize
    · rw [if_pos hb0, WP.spec_ok]
      have := hNil b hb0
      rw [this] at b_post1; simp at b_post1
      refine ⟨?_, by simp [alloc.vec.Vec.new, Trimmed], by simp [alloc.vec.Vec.new]⟩
      simp [alloc.vec.Vec.new, b_post1]
    rw [if_neg hb0]
    have hla : a.val.length = a.len.val := by simp
    have hlb : b.val.length = b.len.val := by simp
    have hla1 : 1 ≤ a.val.length := by
      have : a.len ≠ 0#usize := ha0
      have : a.len.val ≠ 0 := fun h => this (UScalar.eq_of_val_eq (by simpa using h))
      omega
    have hlb1 : 1 ≤ b.val.length := by
      have : b.len ≠ 0#usize := hb0
      have : b.len.val ≠ 0 := fun h => this (UScalar.eq_of_val_eq (by simpa using h))
      omega
    have hainl : ain.length = ain.val.length := rfl
    have hbinl : bin.length = bin.val.length := rfl
    have hU : 2 ^ 32 - 1 ≤ Std.Usize.max := by scalar_tac
    step as ⟨shorter, hshorter⟩
    by_cases hth : shorter < bigint.KARATSUBA_THRESHOLD
    · rw [if_pos hth]
      step*
      · simp only [deref_length]; scalar_tac
      · simp only [deref_val] at r_post
        rw [a_post1, b_post1] at r_post
        exact ⟨r_post, r_post1, len_of_prod _ _ _ r_post1 r_post⟩
    · rw [if_neg hth]
      have hthv : 32 ≤ shorter.val := by
        have := hth; rw [not_lt] at this
        have h32 : bigint.KARATSUBA_THRESHOLD.val = 32 := KARATSUBA_THRESHOLD_val
        scalar_tac
      step as ⟨longer, hlonger⟩
      step as ⟨m, hm⟩
      step as ⟨ma, hma⟩
      step as ⟨mb, hmb⟩
      have hk := kara_arith a.val.length b.val.length n m.val ma.val mb.val hla1 hlb1
        (by omega) (by omega) (by omega) (by omega) (by omega)
      obtain ⟨hk1, hk2, hk3, hk4, hk5, hk6, hk7, hk8⟩ := hk
      have hma' : ma.val = min m.val a.val.length := by rw [hma, hla]
      have hmb' : mb.val = min m.val b.val.length := by rw [hmb, hlb]
      clear hshorter hlonger hm hma hmb
      step*
      all_goals try (simp only [deref_length] at *; clear ih' hNil; omega)
      · -- z0 ≤ z1_full
        simp only [deref_val] at *
        rw [z0_post, z1_full_post, v_post, v1_post]
        nlinarith only [Nat.zero_le (val a0.val * val b1.val), Nat.zero_le (val a1.val * val b0.val),
          Nat.zero_le (val a1.val * val b1.val)]
      · -- z2 ≤ z1_full - z0
        simp only [deref_val] at *
        have e1 : val v2.val + val a0.val * val b0.val =
            (val a0.val + val a1.val) * (val b0.val + val b1.val) := by
          rw [← v_post, ← v1_post, ← z1_full_post, ← z0_post]; exact v2_post
        rw [z2_post]
        nlinarith only [e1, Nat.zero_le (val a0.val * val b1.val), Nat.zero_le (val a1.val * val b0.val)]
      · -- the value
        have hlaA : a.len.val = a.val.length := hla.symm
        have hlbB : b.len.val = b.val.length := hlb.symm
        simp only [deref_val] at *
        have e0 : a0.val = a.val.take ma.val := by rw [a0_post]; simp
        have e1 : a1.val = a.val.drop ma.val := by rw [a1_post, hlaA]; simp
        have f0 : b0.val = b.val.take mb.val := by rw [b0_post]; simp
        have f1 : b1.val = b.val.drop mb.val := by rw [b1_post, hlbB]; simp
        have hA := split_val a.val m.val ma.val hma'
        have hB := split_val b.val m.val mb.val hmb'
        rw [← e0, ← e1] at hA
        rw [← f0, ← f1] at hB
        have hz1 : val z1.val = val a0.val * val b1.val + val a1.val * val b0.val := by
          have e1 : val v2.val + val a0.val * val b0.val =
              (val a0.val + val a1.val) * (val b0.val + val b1.val) := by
            rw [← v_post, ← v1_post, ← z1_full_post, ← z0_post]; exact v2_post
          have e2 : val z1.val + val a1.val * val b1.val = val v2.val := by
            rw [← z2_post]; exact z1_post
          nlinarith only [e1, e2]
        have hpw : 2 ^ (32 * i10.val) = 2 ^ (32 * m.val) * 2 ^ (32 * m.val) := by
          rw [i10_post, ← pow_add]; ring_nf
        have hval : val r.val = val ain.val * val bin.val := by
          rw [← a_post1, ← b_post1, hA, hB, r_post, sum_post, v3_post, v4_post, hpw, hz1, z0_post, z2_post]
          ring
        exact ⟨hval, r_post1, len_of_prod _ _ _ r_post1 hval⟩

-- HEADLINE webfold_bigint.mul_mag_spec
/-- `mul_mag a b = a * b` (schoolbook below the threshold, Karatsuba above), trimmed.
The size hypothesis is the model's bound: `a.length + b.length ≤ 2^30` limbs
(the BigInt size cap is `2^15` limbs per operand). -/
theorem mul_mag_spec (a b : Slice Std.U32) (hab : a.length + b.length ≤ 2 ^ 30) :
    bigint.mul_mag a b ⦃ r => val r.val = val a.val * val b.val ∧ Trimmed r.val ∧
      r.val.length ≤ a.length + b.length ⦄ :=
  mul_mag_spec_aux _ hab a b rfl

-- HEADLINE webfold_bigint.karatsuba_eq_schoolbook
/-- Karatsuba (`mul_mag`) and schoolbook (`mul_school`) return the very same limb list. -/
theorem karatsuba_eq_schoolbook (a b : Slice Std.U32) (hab : a.length + b.length ≤ 2 ^ 30) :
    ∃ r1 r2, bigint.mul_mag a b = ok r1 ∧ bigint.mul_school a b = ok r2 ∧ r1.val = r2.val := by
  have h1 := mul_mag_spec a b hab
  have h2 := mul_school_spec a b (by scalar_tac)
  obtain ⟨r1, hr1, p1⟩ := WP.spec_imp_exists h1
  obtain ⟨r2, hr2, p2⟩ := WP.spec_imp_exists h2
  exact ⟨r1, r2, hr1, hr2, trimmed_unique _ _ p1.2.1 p2.2 (p1.1.trans p2.1.symm)⟩

end webfold_bigint
