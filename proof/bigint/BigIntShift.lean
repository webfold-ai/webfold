import BigIntGen
import BigIntVal
import BigIntBasic
import BigIntMul
open Aeneas Aeneas.Std Result ControlFlow

/-!
# `shl_limbs`, `shl_mag`, `shr_limbs`, `shr_mag`

Bit shifts by `s < 32` on limb vectors, and the limb-plus-bit shifts built from them.
-/

namespace webfold_bigint

theorem shl_limbs_loop_spec (x : Slice Std.U32) (s : Std.U32) (out : alloc.vec.Vec Std.U32)
    (carry : Std.U32) (i : Std.Usize)
    (hs : s.val < 32) (hx : x.length < Std.Usize.max) (hi : i.val ≤ x.length)
    (hout : out.val.length = i.val) (hc : carry.val < 2 ^ s.val)
    (hinv : val out.val + 2 ^ (32 * i.val) * carry.val = val (x.val.take i.val) * 2 ^ s.val) :
    bigint.shl_limbs_loop x s out carry i ⦃ r =>
      r.1.val.length = x.length ∧ r.2.val < 2 ^ s.val ∧
      val r.1.val + 2 ^ (32 * x.length) * r.2.val = val x.val * 2 ^ s.val ⦄ := by
  unfold bigint.shl_limbs_loop
  apply loop.spec_decr_nat
    (measure := fun p => x.length - p.2.2.val)
    (inv := fun p => p.2.2.val ≤ x.length ∧ p.1.val.length = p.2.2.val ∧ p.2.1.val < 2 ^ s.val ∧
       val p.1.val + 2 ^ (32 * p.2.2.val) * p.2.1.val = val (x.val.take p.2.2.val) * 2 ^ s.val)
  · intro p hp
    obtain ⟨o, c, k⟩ := p
    obtain ⟨h1, h2, h3, h4⟩ := hp
    dsimp only at h1 h2 h3 h4 ⊢
    unfold bigint.shl_limbs_loop.body
    step*
    · -- no-overflow side goal of `i4 + c`
      have hxv := u32_lt i2
      have hx3 : i3.val = i2.val := by rw [i3_post]; simp
      have ht : t.val = i2.val * 2 ^ s.val := by
        rw [t_post, hx3, U64_size_eq]; exact shl_t_val _ _ hs hxv
      have hi4 : i4.val = t.val % 2 ^ 32 := by rw [i4_post]; simp [UScalar.cast_val_eq]
      have := shl_lo_add i2.val s.val c.val hs h3
      rw [← ht] at this
      rw [U32_max_eq]
      omega
    · have hklt : k.val < x.length := by scalar_tac
      have hlt : k.val < x.val.length := hklt
      have hxv := u32_lt i2
      have hx3 : i3.val = i2.val := by rw [i3_post]; simp
      have ht : t.val = i2.val * 2 ^ s.val := by
        rw [t_post, hx3, U64_size_eq]; exact shl_t_val _ _ hs hxv
      have hi4 : i4.val = t.val % 2 ^ 32 := by rw [i4_post]; simp [UScalar.cast_val_eq]
      have hi6 : i6.val = t.val / 2 ^ 32 := by rw [i6_post, Nat.shiftRight_eq_div_pow]
      have hc1 : carry1.val = t.val / 2 ^ 32 := by
        have hlt32 : i6.val < 2 ^ 32 := by
          rw [hi6, ht]
          have := shl_hi_lt i2.val s.val hs hxv
          have : 2 ^ s.val ≤ 2 ^ 32 := Nat.pow_le_pow_right (by norm_num) (by omega)
          omega
        have hcv : carry1.val = i6.val % 2 ^ 32 := by
          rw [carry1_post]; simp [UScalar.cast_val_eq]
        rw [hcv, Nat.mod_eq_of_lt hlt32, hi6]
      have hcarry : carry1.val < 2 ^ s.val := by
        rw [hc1, ht]; exact shl_hi_lt _ _ hs hxv
      have hv1 : val out1.val = val o.val + 2 ^ (32 * k.val) * i5.val := by
        rw [out1_post, val_push, h2]
      have hts := val_take_succ x.val k.val
      have hlmk : lm x.val k.val = i2.val := by rw [lm_of_lt _ _ hlt, i2_post]
      have hw := word_split k.val t.val
      have hj : i7.val = k.val + 1 := i7_post
      have hpw : 2 ^ (32 * (k.val + 1)) = 2 ^ (32 * k.val) * 2 ^ 32 := by
        rw [← pow_add]; ring_nf
      refine ⟨by omega, by simp [out1_post]; omega, hcarry, ?_, by omega⟩
      rw [hj, hv1, hts, hlmk, hpw, hc1]
      rw [i5_post, hi4]
      rw [hpw] at hw
      generalize t.val % 2 ^ 32 = lo at *
      generalize t.val / 2 ^ 32 = q at *
      generalize 2 ^ (32 * k.val) = P at *
      nlinarith only [h4, hw, ht]
    · have hk : k.val = x.length := by scalar_tac
      refine ⟨h2.trans hk, h3, ?_⟩
      have e : x.val.take k.val = x.val := by rw [hk]; exact List.take_length
      rw [e, hk] at h4; exact h4
  · exact ⟨hi, hout, hc, hinv⟩

-- HEADLINE webfold_bigint.shl_limbs_spec
/-- `shl_limbs x s`: `val r = val x * 2^s`, one extra limb (`s < 32`). -/
@[step] theorem shl_limbs_spec (x : Slice Std.U32) (s : Std.U32) (hs : s.val < 32)
    (hx : x.length < Std.Usize.max) :
    bigint.shl_limbs x s ⦃ r => val r.val = val x.val * 2 ^ s.val ∧ r.val.length = x.length + 1 ⦄ := by
  unfold bigint.shl_limbs
  step with shl_limbs_loop_spec x s (alloc.vec.Vec.new Std.U32) 0#u32 0#usize hs hx (by simp)
    (by simp [alloc.vec.Vec.new]) (by simp) (by simp [alloc.vec.Vec.new])
  step*
  have hc : carry.val < 2 ^ 32 := u32_lt carry
  rw [r_post, val_push, out_post]
  refine ⟨by omega, by simp [out_post]⟩

/-- `shl_mag x limbs bits`: `val r = val x * 2^(32 limbs + bits)`, `limbs` low zero limbs. -/
-- HEADLINE webfold_bigint.shl_mag_spec
@[step] theorem shl_mag_spec (x : Slice Std.U32) (limbs : Std.Usize) (bits : Std.U32)
    (hs : bits.val < 32) (hx : x.length + limbs.val + 1 < Std.Usize.max) :
    bigint.shl_mag x limbs bits ⦃ r => val r.val = val x.val * 2 ^ (32 * limbs.val + bits.val) ⦄ := by
  unfold bigint.shl_mag
  step*
  · have hl : v.val.length = limbs.val := by rw [v_post]; simp
    simp [hl, v1_post1]; scalar_tac
  · have hl : v.val.length = limbs.val := by rw [v_post]; simp
    rw [r_post, val_append, hl, v_post1, deref_val, v1_post]
    ring

theorem shr_limbs_loop_spec (x : Slice Std.U32) (s : Std.U32) (out : alloc.vec.Vec Std.U32)
    (i : Std.Usize) (start : Nat)
    (hs : s.val < 32) (hx : x.length < Std.Usize.max) (hsi : start ≤ i.val) (hi : i.val ≤ x.length)
    (hout : out.val.length = i.val - start)
    (hinv : val out.val + 2 ^ (32 * (i.val - start)) * (val (x.val.drop i.val) / 2 ^ s.val) =
      val (x.val.drop start) / 2 ^ s.val) :
    bigint.shr_limbs_loop x s out i ⦃ r =>
      r.val.length = x.length - start ∧ val r.val = val (x.val.drop start) / 2 ^ s.val ⦄ := by
  unfold bigint.shr_limbs_loop
  apply loop.spec_decr_nat
    (measure := fun p => x.length - p.2.val)
    (inv := fun p => start ≤ p.2.val ∧ p.2.val ≤ x.length ∧ p.1.val.length = p.2.val - start ∧
       val p.1.val + 2 ^ (32 * (p.2.val - start)) * (val (x.val.drop p.2.val) / 2 ^ s.val) =
         val (x.val.drop start) / 2 ^ s.val)
  · intro p hp
    obtain ⟨o, k⟩ := p
    obtain ⟨h0, h1, h2, h3⟩ := hp
    dsimp only at h0 h1 h2 h3 ⊢
    unfold bigint.shr_limbs_loop.body
    step*
    · -- no-overflow side goal of `i6 + i8`
      have hklt : k.val < x.length := by scalar_tac
      have hlt : k.val < x.val.length := hklt
      have hxi : i4.val = lm x.val k.val := by rw [i4_post, lm_of_lt _ _ hlt]
      have hx1 : i3.val = lm x.val (k.val + 1) := by rw [i3_post, i2_post]
      have hxi' := lm_lt x.val k.val
      have hx1' := lm_lt x.val (k.val + 1)
      have hi5 : i5.val = i4.val := by rw [i5_post]; simp
      have hhi : hi.val = i3.val := by rw [hi_post]; simp
      have hi6 : i6.val = i4.val / 2 ^ s.val := by
        rw [i6_post, hi5, Nat.shiftRight_eq_div_pow]
      have hi7 : i7.val = 32 - s.val := i7_post
      have hi8 : i8.val = i3.val * 2 ^ (32 - s.val) := by
        rw [i8_post, hhi, hi7, U64_size_eq, Nat.shiftLeft_eq]
        apply Nat.mod_eq_of_lt
        have h1 : i3.val < 2 ^ 32 := by rw [hx1]; exact hx1'
        have h2 : 2 ^ (32 - s.val) ≤ 2 ^ 32 := Nat.pow_le_pow_right (by norm_num) (by omega)
        calc i3.val * 2 ^ (32 - s.val) < 2 ^ 32 * 2 ^ (32 - s.val) :=
              Nat.mul_lt_mul_of_pos_right h1 (by positivity)
          _ ≤ 2 ^ 32 * 2 ^ 32 := Nat.mul_le_mul_left _ h2
          _ = 2 ^ 64 := by norm_num
      have hk := shr_limb_val i4.val i3.val s.val hs (by rw [hxi]; exact hxi') (by rw [hx1]; exact hx1')
      rw [hi6, hi8, U64_max_eq]
      have := hk.1
      omega
    · -- main goal
      have hklt : k.val < x.length := by scalar_tac
      have hlt : k.val < x.val.length := hklt
      have hxi : i4.val = lm x.val k.val := by rw [i4_post, lm_of_lt _ _ hlt]
      have hx1 : i3.val = lm x.val (k.val + 1) := by rw [i3_post, i2_post]
      have hxi' := lm_lt x.val k.val
      have hx1' := lm_lt x.val (k.val + 1)
      have hi5 : i5.val = i4.val := by rw [i5_post]; simp
      have hhi : hi.val = i3.val := by rw [hi_post]; simp
      have hi6 : i6.val = i4.val / 2 ^ s.val := by
        rw [i6_post, hi5, Nat.shiftRight_eq_div_pow]
      have hi7 : i7.val = 32 - s.val := i7_post
      have hi8 : i8.val = i3.val * 2 ^ (32 - s.val) := by
        rw [i8_post, hhi, hi7, U64_size_eq, Nat.shiftLeft_eq]
        apply Nat.mod_eq_of_lt
        have h1 : i3.val < 2 ^ 32 := by rw [hx1]; exact hx1'
        have h2 : 2 ^ (32 - s.val) ≤ 2 ^ 32 := Nat.pow_le_pow_right (by norm_num) (by omega)
        calc i3.val * 2 ^ (32 - s.val) < 2 ^ 32 * 2 ^ (32 - s.val) :=
              Nat.mul_lt_mul_of_pos_right h1 (by positivity)
          _ ≤ 2 ^ 32 * 2 ^ 32 := Nat.mul_le_mul_left _ h2
          _ = 2 ^ 64 := by norm_num
      have hk := shr_limb_val i4.val i3.val s.val hs (by rw [hxi]; exact hxi') (by rw [hx1]; exact hx1')
      have hi9 : i9.val = i4.val / 2 ^ s.val + i3.val * 2 ^ (32 - s.val) := by
        rw [i9_post, hi6, hi8]
      have hi10 : i10.val = i4.val / 2 ^ s.val + (i3.val % 2 ^ s.val) * 2 ^ (32 - s.val) := by
        have : i10.val = i9.val % 2 ^ 32 := by rw [i10_post]; simp [UScalar.cast_val_eq]
        rw [this, hi9]; exact hk.2.1
      have hv1 : val out1.val = val o.val + 2 ^ (32 * (k.val - start)) * i10.val := by
        rw [out1_post, val_push, h2]
      have hd0 := val_drop_succ x.val k.val
      have hd1 := val_drop_succ x.val (k.val + 1)
      have hstep := shr_step (lm x.val k.val) (lm x.val (k.val + 1))
        (val (x.val.drop (k.val + 1 + 1))) s.val hs
      rw [← hd1, ← hd0] at hstep
      have hj : i2.val = k.val + 1 := i2_post
      have hpw : 2 ^ (32 * (k.val + 1 - start)) = 2 ^ (32 * (k.val - start)) * 2 ^ 32 := by
        rw [← pow_add]; congr 1; omega
      refine ⟨by omega, by omega, by simp [out1_post]; omega, ?_, by omega⟩
      rw [hj, hpw, hv1, hi10]
      rw [hxi, hx1] at *
      rw [hstep] at h3
      generalize val (List.drop (k.val + 1) x.val) / 2 ^ s.val = q at *
      generalize 2 ^ (32 * (k.val - start)) = P at *
      generalize lm x.val k.val / 2 ^ s.val + lm x.val (k.val + 1) % 2 ^ s.val * 2 ^ (32 - s.val) = L at *
      nlinarith only [h3]
    · have hk : k.val = x.length := by scalar_tac
      have e : x.val.drop k.val = [] := List.drop_of_length_le (by rw [hk])
      rw [e] at h3
      refine ⟨by omega, ?_⟩
      simpa using h3
  · exact ⟨hsi, hi, hout, hinv⟩

-- HEADLINE webfold_bigint.shr_limbs_spec
/-- `shr_limbs x start s`: the value of `x` without its lowest `start` limbs, shifted right by `s`. -/
@[step] theorem shr_limbs_spec (x : Slice Std.U32) (start : Std.Usize) (s : Std.U32)
    (hs : s.val < 32) (hx : x.length < Std.Usize.max) (hst : start.val ≤ x.length) :
    bigint.shr_limbs x start s ⦃ r =>
      val r.val = val (x.val.drop start.val) / 2 ^ s.val ∧ r.val.length = x.length - start.val ⦄ := by
  unfold bigint.shr_limbs
  have := shr_limbs_loop_spec x s (alloc.vec.Vec.new Std.U32) start start.val hs hx le_rfl hst
    (by simp [alloc.vec.Vec.new]) (by simp [alloc.vec.Vec.new])
  refine WP.spec_mono this ?_
  intro r hr
  exact ⟨hr.2, hr.1⟩

/-- `shr_mag x limbs bits`: `val r = val x / 2^(32 limbs + bits)` (floor). -/
-- HEADLINE webfold_bigint.shr_mag_spec
@[step] theorem shr_mag_spec (x : Slice Std.U32) (limbs : Std.Usize) (bits : Std.U32)
    (hs : bits.val < 32) (hx : x.length < Std.Usize.max) (hl : limbs.val ≤ x.length) :
    bigint.shr_mag x limbs bits ⦃ r => val r.val = val x.val / 2 ^ (32 * limbs.val + bits.val) ⦄ := by
  unfold bigint.shr_mag
  have := shr_limbs_spec x limbs bits hs hx hl
  refine WP.spec_mono this ?_
  intro r hr
  rw [hr.1]
  have hsplit := val_split x.val limbs.val hl
  have hlt := val_take_lt_pow x.val limbs.val
  have hpos : 0 < 2 ^ (32 * limbs.val) := by positivity
  have h1 : val x.val / 2 ^ (32 * limbs.val) = val (x.val.drop limbs.val) := by
    rw [hsplit, Nat.add_mul_div_left _ _ hpos, Nat.div_eq_of_lt hlt]; simp
  rw [pow_add, ← Nat.div_div_eq_div_mul, h1]

end webfold_bigint
