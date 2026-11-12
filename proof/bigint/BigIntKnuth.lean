import BigIntGen
import BigIntVal
import BigIntBasic
import BigIntMul
open Aeneas Aeneas.Std Result ControlFlow

/-!
# Knuth algorithm D: the multiply-subtract (`mul_sub`) and add-back (`add_back`) steps

Additive value specifications of the two loops of `divrem_loop` that touch the window
`u[j ..= j+n]`. `mul_sub_spec`: `u' + 2^(32 j) * qhat * v = u + 2^(32 (j+n+1)) * borrow` with the
limbs outside the window unchanged; `add_back_spec`: `u' + 2^(32 (j+n+1)) * f = u + 2^(32 j) * v`.

NOT proved here (see `BigIntObligations.lean` and `../BIGINT-PROOF-STATUS.md`): the quotient-digit
estimate `qhat_estimate` (Knuth's Theorem B), the `divrem_loop` invariant and `divrem_mag` itself.
-/

namespace webfold_bigint

/-- One limb of the fused multiply-subtract chain of Knuth D4 (pure arithmetic). -/
theorem mul_sub_step_arith (vS vO v0 P4 pj R qh VT i1 c bo p plo uo limb carry1 BO : Nat)
    (hvs : vS + uo * P4 = vO + limb * P4)
    (h5 : vO + pj * (qh * VT) = v0 + P4 * (bo + c))
    (hw : P4 * p = P4 * plo + P4 * 2 ^ 32 * carry1)
    (hp : p = qh * i1 + c)
    (hL : limb + plo + bo = uo + 2 ^ 32 * BO)
    (hpj : pj * R = P4) :
    vS + pj * (qh * (VT + R * i1)) = v0 + P4 * 2 ^ 32 * (BO + carry1) := by
  have e4 : pj * (qh * (VT + R * i1)) = pj * (qh * VT) + P4 * (qh * i1) := by
    rw [← hpj]; ring
  have e1 : P4 * p = P4 * (qh * i1) + P4 * c := by rw [hp]; ring
  have eL : P4 * limb + P4 * plo + P4 * bo = P4 * uo + P4 * 2 ^ 32 * BO := by
    have := congrArg (fun z => P4 * z) hL
    nlinarith only [this]
  rw [e4]
  nlinarith only [hvs, h5, hw, e1, eL]

theorem mul_sub_loop_spec (v : Slice Std.U32) (qhat : Std.U64) (j n : Std.Usize)
    (u : alloc.vec.Vec Std.U32) (borrow carry : Std.U64) (i : Std.Usize) (u0 : List Std.U32)
    (hq : qhat.val < 2 ^ 32) (hnv : n.val ≤ v.length) (hju : j.val + n.val < u0.length)
    (hlen : u.val.length = u0.length) (hi : i.val ≤ n.val) (hb : borrow.val ≤ 1)
    (hc : carry.val < 2 ^ 32)
    (hinv : val u.val + 2 ^ (32 * j.val) * (qhat.val * val (v.val.take i.val)) =
      val u0 + 2 ^ (32 * (j.val + i.val)) * (borrow.val + carry.val))
    (hpos : ∀ k, (k < j.val ∨ j.val + i.val ≤ k) → lm u.val k = lm u0 k) :
    bigint.mul_sub_loop u v qhat j n borrow carry i ⦃ r =>
      r.1.val.length = u0.length ∧ r.2.1.val ≤ 1 ∧ r.2.2.val < 2 ^ 32 ∧
      val r.1.val + 2 ^ (32 * j.val) * (qhat.val * val (v.val.take n.val)) =
        val u0 + 2 ^ (32 * (j.val + n.val)) * (r.2.1.val + r.2.2.val) ∧
      (∀ k, (k < j.val ∨ j.val + n.val ≤ k) → lm r.1.val k = lm u0 k) ⦄ := by
  unfold bigint.mul_sub_loop
  apply loop.spec_decr_nat
    (measure := fun p => n.val - p.2.2.2.val)
    (inv := fun p => p.2.2.2.val ≤ n.val ∧ p.1.val.length = u0.length ∧ p.2.1.val ≤ 1 ∧
       p.2.2.1.val < 2 ^ 32 ∧
       val p.1.val + 2 ^ (32 * j.val) * (qhat.val * val (v.val.take p.2.2.2.val)) =
         val u0 + 2 ^ (32 * (j.val + p.2.2.2.val)) * (p.2.1.val + p.2.2.1.val) ∧
       (∀ k, (k < j.val ∨ j.val + p.2.2.2.val ≤ k) → lm p.1.val k = lm u0 k))
  · intro p hp
    obtain ⟨o, bo, c, k⟩ := p
    obtain ⟨h1, h2, h3, h4, h5, h6⟩ := hp
    dsimp only at h1 h2 h3 h4 h5 h6 ⊢
    unfold bigint.mul_sub_loop.body
    step*
    have hkn : k.val < n.val := by have := ‹k < n›; scalar_tac
    have hkv : k.val < v.val.length := by
      have : n.val ≤ v.val.length := hnv
      omega
    have hi4 : i4.val = k.val + j.val := i4_post
    have hlt4 : i4.val < o.val.length := by omega
    have hvk := u32_lt i1
    have hi2 : i2.val = i1.val := by rw [i2_post]; simp
    have hqv : qhat.val * i2.val ≤ (2 ^ 32 - 1) * (2 ^ 32 - 1) :=
      Nat.mul_le_mul (by omega) (by omega)
    have hp : p.val = qhat.val * i1.val + c.val := by rw [p_post, i3_post, hi2]
    have hplt : p.val < 2 ^ 32 * 2 ^ 32 := by rw [hp]; rw [hi2] at hqv; omega
    have hc1 : carry1.val = p.val / 2 ^ 32 := by rw [carry1_post, Nat.shiftRight_eq_div_pow]
    have hcarry : carry1.val < 2 ^ 32 := by
      rw [hc1]; omega
    have hlo : i8.val = p.val % 2 ^ 32 := by rw [i8_post, BASE_val]; norm_num
    have hpos4 : lm o.val i4.val = lm u0 i4.val := h6 _ (Or.inr (by omega))
    have huo : (o.val[i4.val]).val = lm u0 i4.val := by
      rw [← hpos4, lm_of_lt _ _ hlt4]
    have hi6 : i6.val = lm u0 i4.val := by rw [i6_post]; simp [i5_post, huo]
    have hu32 := lm_lt u0 i4.val
    have ht : t.val + i8.val + bo.val = lm u0 i4.val + 2 ^ 32 := by
      have := i7_post; have := i9_post; have := t_post
      rw [BASE_val] at *
      omega
    have hi10 : i10.val = t.val % 2 ^ 32 := by rw [i10_post]; simp [UScalar.cast_val_eq]
    have hset : (index_mut_back i10).val = o.val.set i4.val i10 := by
      rw [index_mut_back_post, alloc.vec.Vec.set_val_eq]
    have hvs := val_set o.val i4.val i10 hlt4
    have hlenset : (index_mut_back i10).val.length = o.val.length := by rw [hset]; simp
    have hts := val_take_succ v.val k.val
    have hlmk : lm v.val k.val = i1.val := by rw [lm_of_lt _ _ hkv, i1_post]
    have hw := word_split i4.val p.val
    have hk1 : k.val + 1 ≤ n.val := by omega
    have hP4 : 2 ^ (32 * (j.val + k.val)) = 2 ^ (32 * i4.val) := by rw [hi4]; ring_nf
    have hpw : 2 ^ (32 * j.val) * 2 ^ (32 * k.val) = 2 ^ (32 * i4.val) := by
      rw [← pow_add, hi4]; ring_nf
    have hpw2 : 2 ^ (32 * (j.val + (k.val + 1))) = 2 ^ (32 * i4.val) * 2 ^ 32 := by
      rw [← pow_add]; congr 1; omega
    have hpw3 : 2 ^ (32 * (k.val + 1)) = 2 ^ (32 * k.val) * 2 ^ 32 := by
      rw [← pow_add]; ring_nf
    have hpw4 : 2 ^ (32 * (i4.val + 1)) = 2 ^ (32 * i4.val) * 2 ^ 32 := by
      rw [← pow_add]; ring_nf
    have hposnew : ∀ q, (q < j.val ∨ j.val + (k.val + 1) ≤ q) →
        lm (index_mut_back i10).val q = lm u0 q := by
      intro q hq
      rw [hset, lm_set_ne _ _ _ _ (by omega)]
      exact h6 q (by omega)
    by_cases htb : t ≥ bigint.BASE
    · have hL : i10.val + p.val % 2 ^ 32 + bo.val = lm u0 i4.val + 2 ^ 32 * 0 := by
        have hge : t.val ≥ 2 ^ 32 := by have := htb; scalar_tac
        rw [hi10, ← hlo]; omega
      rw [if_pos htb]
      step*
      have hj : i11.val = k.val + 1 := i11_post
      have hbo' : ((0#u64).val) = 0 := by rfl
      refine ⟨by omega, by rw [hlenset]; exact h2, by have := hbo'; omega, hcarry, ?_, ?_, by omega⟩
      · rw [hj, hts, hlmk, hset, hpw2, hbo', hc1]
        rw [hpw4] at hw
        rw [hP4] at h5
        rw [huo] at hvs
        exact mul_sub_step_arith _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ hvs h5 hw hp hL hpw
      · intro q hq; exact hposnew q (by rw [hj] at hq; exact hq)
    · have hL : i10.val + p.val % 2 ^ 32 + bo.val = lm u0 i4.val + 2 ^ 32 * 1 := by
        have hge : t.val < 2 ^ 32 := by have := htb; scalar_tac
        rw [hi10, ← hlo]; omega
      rw [if_neg htb]
      step*
      have hj : i11.val = k.val + 1 := i11_post
      have hbo' : ((1#u64).val) = 1 := by rfl
      refine ⟨by omega, by rw [hlenset]; exact h2, by have := hbo'; omega, hcarry, ?_, ?_, by omega⟩
      · rw [hj, hts, hlmk, hset, hpw2, hbo', hc1]
        rw [hpw4] at hw
        rw [hP4] at h5
        rw [huo] at hvs
        exact mul_sub_step_arith _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ hvs h5 hw hp hL hpw
      · intro q hq; exact hposnew q (by rw [hj] at hq; exact hq)
  · exact ⟨hi, hlen, hb, hc, hinv, hpos⟩

-- HEADLINE webfold_bigint.mul_sub_spec
/-- Knuth D4: `u[j..=j+n] -= qhat * v`, borrowing out of the top limb exactly when the product
exceeds the window. Additive form: `val u' + 2^(32 j) * qhat * val v + ... = val u + 2^(32 (j+n+1)) * borrow`. -/
@[step] theorem mul_sub_spec (u : alloc.vec.Vec Std.U32) (v : Slice Std.U32) (qhat : Std.U64)
    (j n : Std.Usize) (hq : qhat.val < 2 ^ 32) (hnv : n.val ≤ v.length)
    (hju : j.val + n.val < u.val.length) :
    bigint.mul_sub u v qhat j n ⦃ r =>
      r.1.val.length = u.val.length ∧
      (∀ k, (k < j.val ∨ j.val + n.val < k) → lm r.1.val k = lm u.val k) ∧
      val r.1.val + 2 ^ (32 * j.val) * (qhat.val * val (v.val.take n.val)) =
        val u.val + 2 ^ (32 * (j.val + n.val + 1)) * (if r.2 = true then 1 else 0) ⦄ := by
  unfold bigint.mul_sub
  step with mul_sub_loop_spec v qhat j n u 0#u64 0#u64 0#usize u.val hq hnv hju rfl (by simp)
    (by simp) (by simp) (by simp) (fun k _ => rfl)
  step*
  have hlt : i.val < u1.val.length := by omega
  have hset : (index_mut_back i5).val = u1.val.set i.val i5 := by
    rw [index_mut_back_post, alloc.vec.Vec.set_val_eq]
  have hvs := val_set u1.val i.val i5 hlt
  have hpos : lm u1.val i.val = lm u.val i.val := u1_post4 _ (Or.inr (by omega))
  have huo : (u1.val[i.val]).val = lm u.val i.val := by
    rw [← hpos, lm_of_lt _ _ hlt]
  have hi2 : i2.val = lm u.val i.val := by rw [i2_post]; simp [i1_post, huo]
  have hu32 := lm_lt u.val i.val
  have ht : t.val + carry.val + borrow.val = lm u.val i.val + 2 ^ 32 := by
    have := i3_post; have := i4_post; have := t_post
    rw [BASE_val] at *
    omega
  have hi5 : i5.val = t.val % 2 ^ 32 := by rw [i5_post]; simp [UScalar.cast_val_eq]
  refine ⟨by rw [hset]; simp; omega, ?_, ?_⟩
  · intro k hk
    rw [hset, lm_set_ne _ _ _ _ (by omega)]
    exact u1_post4 k (by omega)
  · rw [hset]
    have hpw : 2 ^ (32 * (j.val + n.val + 1)) = 2 ^ (32 * i.val) * 2 ^ 32 := by
      rw [i_post, ← pow_add]; ring_nf
    rw [huo] at hvs
    rw [hpw]
    have hP : 2 ^ (32 * (j.val + n.val)) = 2 ^ (32 * i.val) := by rw [i_post]
    rw [hP] at u1_post3
    by_cases htb : t < bigint.BASE
    · have hlt' : t.val < 2 ^ 32 := by have := htb; scalar_tac
      have hL : i5.val + carry.val + borrow.val = lm u.val i.val + 2 ^ 32 * 1 := by
        rw [hi5, Nat.mod_eq_of_lt hlt']; omega
      have eL := congrArg (fun z => 2 ^ (32 * i.val) * z) hL
      simp [htb]
      nlinarith only [hvs, u1_post3, eL]
    · have hge : 2 ^ 32 ≤ t.val := by have := htb; scalar_tac
      have hL : i5.val + carry.val + borrow.val = lm u.val i.val + 2 ^ 32 * 0 := by
        have : t.val < 2 ^ 32 + 2 ^ 32 := by omega
        rw [hi5]; omega
      have eL := congrArg (fun z => 2 ^ (32 * i.val) * z) hL
      simp [htb]
      nlinarith only [hvs, u1_post3, eL]



theorem add_back_loop_spec (v : Slice Std.U32) (j n : Std.Usize) (u : alloc.vec.Vec Std.U32)
    (c : Std.U64) (i : Std.Usize) (u0 : List Std.U32)
    (hnv : n.val ≤ v.length) (hju : j.val + n.val < u0.length)
    (hlen : u.val.length = u0.length) (hi : i.val ≤ n.val) (hc : c.val ≤ 1)
    (hinv : val u.val + 2 ^ (32 * (j.val + i.val)) * c.val =
      val u0 + 2 ^ (32 * j.val) * val (v.val.take i.val))
    (hpos : ∀ k, (k < j.val ∨ j.val + i.val ≤ k) → lm u.val k = lm u0 k) :
    bigint.add_back_loop u v j n c i ⦃ r =>
      r.1.val.length = u0.length ∧ r.2.val ≤ 1 ∧
      val r.1.val + 2 ^ (32 * (j.val + n.val)) * r.2.val =
        val u0 + 2 ^ (32 * j.val) * val (v.val.take n.val) ∧
      (∀ k, (k < j.val ∨ j.val + n.val ≤ k) → lm r.1.val k = lm u0 k) ⦄ := by
  unfold bigint.add_back_loop
  apply loop.spec_decr_nat
    (measure := fun p => n.val - p.2.2.val)
    (inv := fun p => p.2.2.val ≤ n.val ∧ p.1.val.length = u0.length ∧ p.2.1.val ≤ 1 ∧
       val p.1.val + 2 ^ (32 * (j.val + p.2.2.val)) * p.2.1.val =
         val u0 + 2 ^ (32 * j.val) * val (v.val.take p.2.2.val) ∧
       (∀ k, (k < j.val ∨ j.val + p.2.2.val ≤ k) → lm p.1.val k = lm u0 k))
  · intro p hp
    obtain ⟨o, c, k⟩ := p
    obtain ⟨h1, h2, h3, h4, h5⟩ := hp
    dsimp only at h1 h2 h3 h4 h5 ⊢
    unfold bigint.add_back_loop.body
    step*
    · have hkn : k.val < n.val := by have := ‹k < n›; scalar_tac
      have hkv : k.val < v.val.length := by
        have : n.val ≤ v.val.length := hnv
        omega
      have hi1 : i1.val = k.val + j.val := i1_post
      have hlt1 : i1.val < o.val.length := by omega
      have hpos1 : lm o.val i1.val = lm u0 i1.val := h5 _ (Or.inr (by omega))
      have huo : (o.val[i1.val]).val = lm u0 i1.val := by rw [← hpos1, lm_of_lt _ _ hlt1]
      have hxi := u32_lt i4
      have hi3 : i3.val = lm u0 i1.val := by rw [i3_post]; simp [i2_post, huo]
      have hi5 : i5.val = lm v.val k.val := by rw [i5_post, i4_post]; simp [lm_of_lt _ _ hkv]
      have hvk := lm_lt v.val k.val
      have hu32 := lm_lt u0 i1.val
      have hsum : sum.val = lm u0 i1.val + lm v.val k.val + c.val := by
        have := i6_post; have := sum_post; omega
      have hi7 : i7.val = sum.val % 2 ^ 32 := by rw [i7_post]; simp [UScalar.cast_val_eq]
      have hc1 : c1.val = sum.val / 2 ^ 32 := by rw [c1_post, Nat.shiftRight_eq_div_pow]
      have hc1le : c1.val ≤ 1 := by rw [hc1]; omega
      have hset : (index_mut_back i7).val = o.val.set i1.val i7 := by
        rw [index_mut_back_post, alloc.vec.Vec.set_val_eq]
      have hvs := val_set o.val i1.val i7 hlt1
      rw [huo] at hvs
      have hlenset : (index_mut_back i7).val.length = o.val.length := by rw [hset]; simp
      have hts := val_take_succ v.val k.val
      have hw := word_split i1.val sum.val
      have hj : i8.val = k.val + 1 := i8_post
      have hpw : 2 ^ (32 * j.val) * 2 ^ (32 * k.val) = 2 ^ (32 * i1.val) := by
        rw [← pow_add, hi1]; ring_nf
      have hpw2 : 2 ^ (32 * (j.val + (k.val + 1))) = 2 ^ (32 * i1.val) * 2 ^ 32 := by
        rw [← pow_add]; congr 1; omega
      have hpw4 : 2 ^ (32 * (i1.val + 1)) = 2 ^ (32 * i1.val) * 2 ^ 32 := by
        rw [← pow_add]; ring_nf
      have hP4 : 2 ^ (32 * (j.val + k.val)) = 2 ^ (32 * i1.val) := by rw [hi1]; ring_nf
      refine ⟨by omega, by rw [hlenset]; exact h2, hc1le, ?_, ?_, by omega⟩
      · rw [hj, hts, hset, hpw2, hc1]
        rw [hP4] at h4
        rw [hpw4] at hw
        rw [hi7] at hvs
        have e5 : 2 ^ (32 * j.val) * (val (v.val.take k.val) + 2 ^ (32 * k.val) * lm v.val k.val) =
            2 ^ (32 * j.val) * val (v.val.take k.val) +
            2 ^ (32 * i1.val) * lm v.val k.val := by rw [← hpw]; ring
        have e6 : 2 ^ (32 * i1.val) * sum.val = 2 ^ (32 * i1.val) * lm u0 i1.val +
            2 ^ (32 * i1.val) * lm v.val k.val + 2 ^ (32 * i1.val) * c.val := by rw [hsum]; ring
        rw [e5]
        nlinarith only [hvs, h4, hw, e6]
      · intro q hq
        rw [hj] at hq
        rw [hset, lm_set_ne _ _ _ _ (by omega)]
        exact h5 q (by omega)
  · exact ⟨hi, hlen, hc, hinv, hpos⟩

-- HEADLINE webfold_bigint.add_back_spec
/-- Knuth D6: `u[j..=j+n] += v`, discarding the carry out of the top limb (`f` below). -/
@[step] theorem add_back_spec (u : alloc.vec.Vec Std.U32) (v : Slice Std.U32) (j n : Std.Usize)
    (hnv : n.val ≤ v.length) (hju : j.val + n.val < u.val.length) :
    bigint.add_back u v j n ⦃ r =>
      r.val.length = u.val.length ∧
      (∀ k, (k < j.val ∨ j.val + n.val < k) → lm r.val k = lm u.val k) ∧
      ∃ f, f ≤ 1 ∧ val r.val + 2 ^ (32 * (j.val + n.val + 1)) * f =
        val u.val + 2 ^ (32 * j.val) * val (v.val.take n.val) ⦄ := by
  unfold bigint.add_back
  step with add_back_loop_spec v j n u 0#u64 0#usize u.val hnv hju rfl (by simp) (by simp)
    (by simp) (fun k _ => rfl)
  step*
  have hlt : i.val < u1.val.length := by omega
  have hset : (index_mut_back i4).val = u1.val.set i.val i4 := by
    rw [index_mut_back_post, alloc.vec.Vec.set_val_eq]
  have hvs := val_set u1.val i.val i4 hlt
  have hpos : lm u1.val i.val = lm u.val i.val := u1_post3 _ (Or.inr (by omega))
  have huo : (u1.val[i.val]).val = lm u.val i.val := by rw [← hpos, lm_of_lt _ _ hlt]
  have hi2 : i2.val = lm u.val i.val := by rw [i2_post]; simp [i1_post, huo]
  have hu32 := lm_lt u.val i.val
  have hi4 : i4.val = i3.val % 2 ^ 32 := by rw [i4_post]; simp [UScalar.cast_val_eq]
  refine ⟨by rw [hset]; simp; omega, ?_, ?_⟩
  · intro k hk
    rw [hset, lm_set_ne _ _ _ _ (by omega)]
    exact u1_post3 k (by omega)
  · refine ⟨i3.val / 2 ^ 32, by omega, ?_⟩
    rw [hset]
    have hw := word_split i.val i3.val
    have hpw : 2 ^ (32 * (j.val + n.val + 1)) = 2 ^ (32 * i.val) * 2 ^ 32 := by
      rw [i_post, ← pow_add]; ring_nf
    have hP : 2 ^ (32 * (j.val + n.val)) = 2 ^ (32 * i.val) := by rw [i_post]
    have hpw4 : 2 ^ (32 * (i.val + 1)) = 2 ^ (32 * i.val) * 2 ^ 32 := by
      rw [← pow_add]; ring_nf
    rw [huo, hi4] at hvs
    rw [hP] at u1_post2
    rw [hpw4] at hw
    rw [hpw]
    have e6 : 2 ^ (32 * i.val) * i3.val = 2 ^ (32 * i.val) * lm u.val i.val +
        2 ^ (32 * i.val) * c.val := by rw [i3_post, hi2]; ring
    nlinarith only [hvs, u1_post2, hw, e6]


end webfold_bigint
