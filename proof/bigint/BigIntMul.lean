import BigIntGen
import BigIntVal
import BigIntBasic
open Aeneas Aeneas.Std Result ControlFlow

/-!
# `mul_row`, `mul_school`, `mul_small_add`, `shift_limbs`
-/

namespace webfold_bigint

theorem mul_row_loop_spec (b : Slice Std.U32) (i : Std.Usize) (x : Std.U64)
    (out : alloc.vec.Vec Std.U32) (carry : Std.U64) (j : Std.Usize) (out0 : List Std.U32)
    (hx : x.val < 2 ^ 32) (hj : j.val ≤ b.length) (hi : i.val + b.length < out.val.length)
    (hlen : out.val.length = out0.length) (hc : carry.val < 2 ^ 32)
    (hinv : val out.val + 2 ^ (32 * (i.val + j.val)) * carry.val =
      val out0 + 2 ^ (32 * i.val) * x.val * val (b.val.take j.val))
    (hpos : ∀ q, i.val + j.val ≤ q → lm out.val q = lm out0 q) :
    bigint.mul_row_loop out b i x carry j ⦃ r =>
      r.1.val.length = out0.length ∧ r.2.val < 2 ^ 32 ∧
      val r.1.val + 2 ^ (32 * (i.val + b.length)) * r.2.val =
        val out0 + 2 ^ (32 * i.val) * x.val * val b.val ∧
      ∀ q, i.val + b.length ≤ q → lm r.1.val q = lm out0 q ⦄ := by
  unfold bigint.mul_row_loop
  apply loop.spec_decr_nat
    (measure := fun p => b.length - p.2.2.val)
    (inv := fun p => p.2.2.val ≤ b.length ∧ p.1.val.length = out0.length ∧ p.2.1.val < 2 ^ 32 ∧
       val p.1.val + 2 ^ (32 * (i.val + p.2.2.val)) * p.2.1.val =
         val out0 + 2 ^ (32 * i.val) * x.val * val (b.val.take p.2.2.val) ∧
       ∀ q, i.val + p.2.2.val ≤ q → lm p.1.val q = lm out0 q)
  · intro p hp
    obtain ⟨o, c, k⟩ := p
    obtain ⟨h1, h2, h3, h4, h5⟩ := hp
    dsimp only at h1 h2 h3 h4 h5 ⊢
    unfold bigint.mul_row_loop.body
    step*
    · have hklt : k.val < b.length := by scalar_tac
      have hlt : k.val < b.val.length := hklt
      have hipos : i5.val < o.val.length := by have := i5_post; omega
      have hbk : (b.val[k.val]).val < 2 ^ 32 := u32_lt _
      have hov : (o.val[i5.val]).val < 2 ^ 32 := u32_lt _
      have hx3 : i3.val = (b.val[k.val]).val := by rw [i3_post]; simp [i2_post]
      have hx7 : i7.val = (o.val[i5.val]).val := by rw [i7_post]; simp [i6_post]
      have ht : t.val = x.val * (b.val[k.val]).val + (o.val[i5.val]).val + c.val := by
        scalar_tac
      have hi9 : i9.val = t.val % 2 ^ 32 := by rw [i9_post]; simp [UScalar.cast_val_eq]
      have hc1 : carry1.val = t.val / 2 ^ 32 := by rw [carry1_post, Nat.shiftRight_eq_div_pow]
      have hset : (index_mut_back i9).val = o.val.set i5.val i9 := by
        rw [index_mut_back_post, alloc.vec.Vec.set_val_eq]
      have hlenset : (index_mut_back i9).val.length = o.val.length := by rw [hset]; simp
      have hvs := val_set o.val i5.val i9 hipos
      have hw := word_split i5.val t.val
      have hts := val_take_succ b.val k.val
      have hlmk : lm b.val k.val = (b.val[k.val]).val := lm_of_lt _ _ _
      have hmul : x.val * (b.val[k.val]).val ≤ (2 ^ 32 - 1) * (2 ^ 32 - 1) :=
        Nat.mul_le_mul (by omega) (by omega)
      have hcarry : carry1.val < 2 ^ 32 := by
        rw [hc1]
        have : t.val < 2 ^ 32 * 2 ^ 32 := by rw [ht]; omega
        omega
      have hj1 : j1.val = k.val + 1 := j1_post
      have hi5 : i5.val = i.val + k.val := i5_post
      have hpos' : ∀ q, i.val + j1.val ≤ q → lm (index_mut_back i9).val q = lm out0 q := by
        intro q hq
        rw [hset, lm_set_ne _ _ _ _ (by omega)]
        exact h5 q (by omega)
      refine ⟨by omega, by omega, hcarry, ?_, hpos', by omega⟩
      rw [hj1, hts, hlmk, hset, hc1]
      have hpw : 2 ^ (32 * i5.val) = 2 ^ (32 * (i.val + k.val)) := by rw [hi5]
      have hpw2 : 2 ^ (32 * (i5.val + 1)) = 2 ^ (32 * (i.val + k.val)) * 2 ^ 32 := by
        rw [hi5, ← pow_add]; ring_nf
      rw [hpw, hi9] at hvs
      rw [hpw, hpw2] at hw
      have hP : 2 ^ (32 * (i.val + k.val)) = 2 ^ (32 * i.val) * 2 ^ (32 * k.val) := by
        rw [← pow_add]; ring_nf
      have hP2 : 2 ^ (32 * (i.val + (k.val + 1))) = 2 ^ (32 * (i.val + k.val)) * 2 ^ 32 := by
        rw [← pow_add]; ring_nf
      have e3 : 2 ^ (32 * (i.val + k.val)) * t.val =
          2 ^ (32 * (i.val + k.val)) * (x.val * (b.val[k.val]).val) +
          2 ^ (32 * (i.val + k.val)) * (o.val[i5.val]).val +
          2 ^ (32 * (i.val + k.val)) * c.val := by rw [ht]; ring
      generalize t.val % 2 ^ 32 = m at *
      generalize t.val / 2 ^ 32 = q at *
      generalize (b.val[k.val]).val = bk at *
      generalize (o.val[i5.val]).val = ov at *
      rw [hP] at hvs hw h4 e3
      rw [hP] at hP2
      rw [hP2]
      linarith only [hvs, hw, h4, e3]
    · have hk : k.val = b.length := by scalar_tac
      have e : b.val.take k.val = b.val := by rw [hk]; exact List.take_length
      rw [e] at h4
      refine ⟨h2, h3, ?_, fun q hq => h5 q (by omega)⟩
      rw [← hk]; exact h4
  · refine ⟨hj, hlen, hc, hinv, hpos⟩

/-- `mul_row`: adds `2^(32 i) * xi * b` into `out`, provided the slot above the row is zero. -/
@[step] theorem mul_row_spec (out : alloc.vec.Vec Std.U32) (xi : Std.U32) (b : Slice Std.U32)
    (i : Std.Usize) (hi : i.val + b.length < out.val.length)
    (hz : lm out.val (i.val + b.length) = 0) :
    bigint.mul_row out xi b i ⦃ r =>
      r.val.length = out.val.length ∧
      val r.val = val out.val + 2 ^ (32 * i.val) * xi.val * val b.val ⦄ := by
  unfold bigint.mul_row
  step*
  have hxv : x.val = xi.val := by rw [x_post]; simp
  step with mul_row_loop_spec b i x out 0#u64 0#usize out.val (by rw [hxv]; exact u32_lt xi)
    (by simp) hi rfl (by simp) (by simp) (fun q _ => rfl)
  step*
  have hi2 : i2.val = i.val + b.length := by rw [i2_post]; simp [Slice.len]
  have hlt : i2.val < out1.val.length := by omega
  have hset : (index_mut_back i3).val = out1.val.set i2.val i3 := by
    rw [index_mut_back_post, alloc.vec.Vec.set_val_eq]
  have hvs := val_set out1.val i2.val i3 hlt
  have hz1 : (out1.val[i2.val]).val = 0 := by
    have h1 := out1_post3 (i.val + b.length) le_rfl
    rw [hz] at h1
    have hlt' : i.val + b.length < out1.val.length := by omega
    rw [lm_of_lt _ _ hlt'] at h1
    have e : (out1.val[i2.val]).val = (out1.val[i.val + b.length]).val := by simp [hi2]
    rw [e]; exact h1
  have hi3 : i3.val = carry.val := by
    rw [i3_post]; simp [UScalar.cast_val_eq]; omega
  have hx2 : x.val = xi.val := hxv
  have hpw : 2 ^ (32 * i2.val) = 2 ^ (32 * (i.val + b.length)) := by rw [hi2]
  rw [hz1, hi3, hpw] at hvs
  simp only [zero_mul, add_zero] at hvs
  rw [hx2] at out1_post2
  refine ⟨by rw [hset]; simp; omega, ?_⟩
  rw [hset]
  linarith

theorem mul_school_loop_spec (a b : Slice Std.U32) (out : alloc.vec.Vec Std.U32) (i : Std.Usize)
    (hab : a.length + b.length < Std.Usize.max) (hlen : out.val.length = a.length + b.length)
    (hi : i.val ≤ a.length) (hv : val out.val = val (a.val.take i.val) * val b.val) :
    bigint.mul_school_loop a b out i ⦃ r =>
      r.val.length = a.length + b.length ∧ val r.val = val a.val * val b.val ⦄ := by
  unfold bigint.mul_school_loop
  apply loop.spec_decr_nat
    (measure := fun p => a.length - p.2.val)
    (inv := fun p => p.2.val ≤ a.length ∧ p.1.val.length = a.length + b.length ∧
       val p.1.val = val (a.val.take p.2.val) * val b.val)
  · intro p hp
    obtain ⟨o, k⟩ := p
    obtain ⟨h1, h2, h3⟩ := hp
    dsimp only at h1 h2 h3 ⊢
    unfold bigint.mul_school_loop.body
    step*
    · have hklt : k.val < a.length := by scalar_tac
      have hbound : val o.val < 2 ^ (32 * (k.val + b.length)) := by
        rw [h3]
        have e1 := val_take_lt_pow a.val k.val
        have e2 : val b.val < 2 ^ (32 * b.length) := val_lt b.val
        rw [show 32 * (k.val + b.length) = 32 * k.val + 32 * b.length by ring, pow_add]
        exact Nat.mul_lt_mul'' e1 e2
      exact lm_zero_of_val_lt _ _ _ hbound le_rfl
    · have hklt : k.val < a.length := by scalar_tac
      have hlt : k.val < a.val.length := hklt
      have hts := val_take_succ a.val k.val
      have hlmk : lm a.val k.val = (a.val[k.val]).val := lm_of_lt _ _ _
      have hi2 : i2 = a.val[k.val] := i2_post
      refine ⟨by omega, by omega, ?_, by omega⟩
      rw [out1_post1, i3_post, hts, hlmk, h3, hi2]
      ring
    · have hk : k.val = a.length := by scalar_tac
      refine ⟨h2, ?_⟩
      rw [h3, hk]
      have : a.val.take a.length = a.val := List.take_length
      rw [this]
  · exact ⟨hi, hlen, hv⟩

-- HEADLINE webfold_bigint.mul_school_spec
/-- `mul_school a b`: `val r = val a * val b`, trimmed. -/
@[step] theorem mul_school_spec (a b : Slice Std.U32) (hab : a.length + b.length < Std.Usize.max) :
    bigint.mul_school a b ⦃ r => val r.val = val a.val * val b.val ∧ Trimmed r.val ⦄ := by
  unfold bigint.mul_school
  step*
  step with mul_school_loop_spec a b out 0#usize hab (by rw [out_post]; simp; scalar_tac)
    (by simp) (by rw [out_post]; simp [val_replicate_zero])
  step*
  rename_i x
  rw [deref_val] at r_post2
  exact ⟨by rw [r_post2]; assumption, r_post3⟩

/-! ### `mul_small_add`, `shift_limbs` -/

/-- The tail shared by the carry-propagating kernels: push the final carry limb when nonzero. -/
theorem push_carry_spec (out : alloc.vec.Vec Std.U32) (carry : Std.U64) (n : Nat) (V : Nat)
    (hlen : out.val.length = n) (hn : n < Std.Usize.max) (hc : carry.val < 2 ^ 32)
    (hv : val out.val + 2 ^ (32 * n) * carry.val = V) :
    (if (carry != 0#u64) = true then do
        let i ← lift (UScalar.cast UScalarTy.U32 carry)
        out.push i
      else ok out) ⦃ r => val r.val = V ⦄ := by
  split
  · rename_i hne
    have hne' : carry.val ≠ 0 := fun h => by
      have : carry = 0#u64 := UScalar.eq_of_val_eq (by simpa using h)
      simp [this] at hne
    step*
    rw [r_post, val_push, hlen, i_post]
    simp [UScalar.cast_val_eq]
    rw [show (4294967296 : Nat) = 2 ^ 32 by norm_num, Nat.mod_eq_of_lt hc]
    exact hv
  · rename_i hne
    have : carry.val = 0 := by simpa using hne
    rw [WP.spec_ok]
    rw [this] at hv; simpa using hv

theorem mul_small_add_loop_spec (a : Slice Std.U32) (m : Std.U32) (out : alloc.vec.Vec Std.U32)
    (carry : Std.U64) (i : Std.Usize) (add : Nat)
    (ha : a.length < Std.Usize.max) (hi : i.val ≤ a.length) (hout : out.val.length = i.val)
    (hc : carry.val < 2 ^ 32)
    (hinv : val out.val + 2 ^ (32 * i.val) * carry.val = val (a.val.take i.val) * m.val + add) :
    bigint.mul_small_add_loop a m out carry i ⦃ r =>
      r.1.val.length = a.length ∧ r.2.val < 2 ^ 32 ∧
      val r.1.val + 2 ^ (32 * a.length) * r.2.val = val a.val * m.val + add ⦄ := by
  unfold bigint.mul_small_add_loop
  apply loop.spec_decr_nat
    (measure := fun p => a.length - p.2.2.val)
    (inv := fun p => p.2.2.val ≤ a.length ∧ p.1.val.length = p.2.2.val ∧ p.2.1.val < 2 ^ 32 ∧
       val p.1.val + 2 ^ (32 * p.2.2.val) * p.2.1.val = val (a.val.take p.2.2.val) * m.val + add)
  · intro p hp
    obtain ⟨o, c, k⟩ := p
    obtain ⟨h1, h2, h3, h4⟩ := hp
    dsimp only at h1 h2 h3 h4 ⊢
    unfold bigint.mul_small_add_loop.body
    step*
    · have hklt : k.val < a.length := by scalar_tac
      have hlt : k.val < a.val.length := hklt
      have hak : (a.val[k.val]).val < 2 ^ 32 := u32_lt _
      have hm := u32_lt m
      have hx3 : i3.val = (a.val[k.val]).val := by rw [i3_post]; simp [i2_post]
      have hx4 : i4.val = m.val := by rw [i4_post]; simp
      have ht : t.val = (a.val[k.val]).val * m.val + c.val := by scalar_tac
      have hi6 : i6.val = t.val % 2 ^ 32 := by rw [i6_post]; simp [UScalar.cast_val_eq]
      have hc1 : carry1.val = t.val / 2 ^ 32 := by rw [carry1_post, Nat.shiftRight_eq_div_pow]
      have hmul : (a.val[k.val]).val * m.val ≤ (2 ^ 32 - 1) * (2 ^ 32 - 1) :=
        Nat.mul_le_mul (by omega) (by omega)
      have hcarry : carry1.val < 2 ^ 32 := by
        rw [hc1]
        have : t.val < 2 ^ 32 * 2 ^ 32 := by rw [ht]; omega
        omega
      have hv1 : val out1.val = val o.val + 2 ^ (32 * k.val) * i6.val := by
        rw [out1_post, val_push, h2]
      have hts := val_take_succ a.val k.val
      have hlmk : lm a.val k.val = (a.val[k.val]).val := lm_of_lt _ _ _
      have hw := word_split k.val t.val
      refine ⟨by omega, by simp [out1_post]; omega, hcarry, ?_, by omega⟩
      have hj : i7.val = k.val + 1 := i7_post
      have hpw : 2 ^ (32 * (k.val + 1)) = 2 ^ (32 * k.val) * 2 ^ 32 := by
        rw [← pow_add]; ring_nf
      have e3 : 2 ^ (32 * k.val) * t.val =
          2 ^ (32 * k.val) * ((a.val[k.val]).val * m.val) + 2 ^ (32 * k.val) * c.val := by
        rw [ht]; ring
      rw [hj, hv1, hi6, hc1, hts, hlmk]
      rw [hpw] at hw ⊢
      generalize t.val % 2 ^ 32 = mm at *
      generalize t.val / 2 ^ 32 = q at *
      generalize (a.val[k.val]).val = ak at *
      generalize 2 ^ (32 * k.val) = P at *
      nlinarith only [h4, hw, e3]
    · have hk : k.val = a.length := by scalar_tac
      refine ⟨h2.trans hk, h3, ?_⟩
      have e : a.val.take k.val = a.val := by rw [hk]; exact List.take_length
      rw [e, hk] at h4; exact h4
  · exact ⟨hi, hout, hc, hinv⟩

/-- `mul_small_add a m add`: `val r = val a * m + add`. -/
-- HEADLINE webfold_bigint.mul_small_add_spec
@[step] theorem mul_small_add_spec (a : Slice Std.U32) (m add : Std.U32)
    (ha : a.length < Std.Usize.max) :
    bigint.mul_small_add a m add ⦃ r => val r.val = val a.val * m.val + add.val ⦄ := by
  unfold bigint.mul_small_add
  step*
  have hcv : carry.val = add.val := by rw [carry_post]; simp
  step with mul_small_add_loop_spec a m (alloc.vec.Vec.new Std.U32) carry 0#usize add.val ha (by simp)
    (by simp [alloc.vec.Vec.new]) (by rw [hcv]; exact u32_lt add)
    (by simp [alloc.vec.Vec.new, hcv])
  exact push_carry_spec out carry1 a.length _ out_post (by scalar_tac) out_post1 out_post2

/-- `shift_limbs z k` is `z * 2^(32 k)`. -/
-- HEADLINE webfold_bigint.shift_limbs_spec
@[step] theorem shift_limbs_spec (z : Slice Std.U32) (k : Std.Usize)
    (hz : z.length + k.val < Std.Usize.max) :
    bigint.shift_limbs z k ⦃ r => val r.val = 2 ^ (32 * k.val) * val z.val ∧
      r.val.length = k.val + z.length ⦄ := by
  unfold bigint.shift_limbs
  step*
  have hl : v.val.length = k.val := by rw [v_post]; simp
  rw [r_post, val_append, hl, v_post1]
  refine ⟨by simp, ?_⟩
  simp [hl, Slice.length]

end webfold_bigint
