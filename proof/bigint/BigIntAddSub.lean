import BigIntGen
import BigIntVal
import BigIntBasic
open Aeneas Aeneas.Std Result ControlFlow

/-!
# `add_mag`, `sub_mag`

Value theorems for the extracted magnitude addition and subtraction. Size hypotheses
(`... < Usize.max`) are the model's allocation bound: `Vec::push` fails at `Usize::MAX` limbs.
-/

namespace webfold_bigint

theorem add_mag_raw_loop_spec (a b : Slice Std.U32) (n : Std.Usize) (out : alloc.vec.Vec Std.U32)
    (carry : Std.U64) (i : Std.Usize)
    (hn : n.val < Std.Usize.max) (hi : i.val ≤ n.val) (hout : out.val.length = i.val)
    (hc : carry.val ≤ 1)
    (hinv : val out.val + 2 ^ (32 * i.val) * carry.val =
      val (a.val.take i.val) + val (b.val.take i.val)) :
    bigint.add_mag_raw_loop a b n out carry i ⦃ r =>
      r.1.val.length = n.val ∧ r.2.val ≤ 1 ∧
      val r.1.val + 2 ^ (32 * n.val) * r.2.val =
        val (a.val.take n.val) + val (b.val.take n.val) ⦄ := by
  unfold bigint.add_mag_raw_loop
  apply loop.spec_decr_nat
    (measure := fun p => n.val - p.2.2.val)
    (inv := fun p => p.2.2.val ≤ n.val ∧ p.1.val.length = p.2.2.val ∧ p.2.1.val ≤ 1 ∧
       val p.1.val + 2 ^ (32 * p.2.2.val) * p.2.1.val =
         val (a.val.take p.2.2.val) + val (b.val.take p.2.2.val))
  · intro p hp
    obtain ⟨o, c, k⟩ := p
    obtain ⟨h1, h2, h3, h4⟩ := hp
    dsimp only at h1 h2 h3 h4 ⊢
    unfold bigint.add_mag_raw_loop.body
    step*
    have hx : i2.val = lm a.val k.val := by rw [i2_post]; simp [i1_post]
    have hy : i4.val = lm b.val k.val := by rw [i4_post]; simp [i3_post]
    have hs : s.val = lm a.val k.val + lm b.val k.val + c.val := by scalar_tac
    have hi6 : i6.val = s.val % 2 ^ 32 := by rw [i6_post]; simp [UScalar.cast_val_eq]
    have hc1 : carry1.val = s.val / 2 ^ 32 := by
      rw [carry1_post, Nat.shiftRight_eq_div_pow]
    have hxa := lm_lt a.val k.val
    have hyb := lm_lt b.val k.val
    have hcarry : carry1.val ≤ 1 := by rw [hc1]; omega
    have hv1 : val out1.val = val o.val + 2 ^ (32 * k.val) * i6.val := by
      rw [out1_post, val_push, h2]
    have hl1 : out1.val.length = o.val.length + 1 := by simp [out1_post]
    have hts1 := val_take_succ a.val k.val
    have hts2 := val_take_succ b.val k.val
    have hw := word_split k.val s.val
    have hP : 2 ^ (32 * i7.val) = 2 ^ (32 * (k.val + 1)) := by rw [i7_post]
    refine ⟨by scalar_tac, by scalar_tac, hcarry, ?_, by scalar_tac⟩
    rw [i7_post, hv1, hi6, hc1, hts1, hts2]
    have : 2 ^ (32 * k.val) * s.val = 2 ^ (32 * k.val) * lm a.val k.val +
        2 ^ (32 * k.val) * lm b.val k.val + 2 ^ (32 * k.val) * c.val := by rw [hs]; ring
    linarith
  · exact ⟨hi, hout, hc, hinv⟩

theorem add_mag_raw_finish (a b : Slice Std.U32) (n : Std.Usize) (out : alloc.vec.Vec Std.U32)
    (carry : Std.U64) (hlen : out.val.length = n.val) (hn : n.val < Std.Usize.max)
    (hc : carry.val ≤ 1)
    (hv : val out.val + 2 ^ (32 * n.val) * carry.val = val a.val + val b.val) :
    (if (carry != 0#u64) = true then do
        let i2 ← lift (UScalar.cast UScalarTy.U32 carry)
        out.push i2
      else ok out) ⦃ r => val r.val = val a.val + val b.val ⦄ := by
  split
  · rename_i hne
    have hne' : carry ≠ 0#u64 := by simpa using hne
    step*
    rw [r_post, val_push, hlen, i2_post]
    have : carry.val = 1 := by
      have : carry.val ≠ 0 := fun h => hne' (UScalar.eq_of_val_eq (by simpa using h))
      scalar_tac
    simp [UScalar.cast_val_eq, this]
    rw [this] at hv
    linarith
  · rename_i hne
    have : carry.val = 0 := by simpa using hne
    rw [WP.spec_ok]
    rw [this] at hv; simpa using hv

theorem add_mag_raw_tail (a b : Slice Std.U32) (n : Std.Usize)
    (hna : a.length ≤ n.val) (hnb : b.length ≤ n.val) (hn : n.val < Std.Usize.max) :
    (do
      let (out, carry) ← bigint.add_mag_raw_loop a b n (alloc.vec.Vec.new Std.U32) 0#u64 0#usize
      if (carry != 0#u64) = true then do
          let i2 ← lift (UScalar.cast UScalarTy.U32 carry)
          out.push i2
        else ok out) ⦃ r => val r.val = val a.val + val b.val ⦄ := by
  have hl := add_mag_raw_loop_spec a b n (alloc.vec.Vec.new Std.U32) 0#u64 0#usize hn
    (by simp) (by simp [alloc.vec.Vec.new]) (by simp) (by simp [alloc.vec.Vec.new])
  obtain ⟨⟨out, carry⟩, hrun, hpost⟩ := WP.spec_imp_exists hl
  obtain ⟨hlen, hc, hv⟩ := hpost
  dsimp only at hlen hc hv
  rw [List.take_of_length_le (by simpa [Slice.length] using hna),
    List.take_of_length_le (by simpa [Slice.length] using hnb)] at hv
  rw [hrun]
  simp only [bind_tc_ok]
  exact add_mag_raw_finish a b n out carry hlen hn hc hv

/-- `add_mag_raw a b` has the value `val a + val b`. -/
@[step] theorem add_mag_raw_spec (a b : Slice Std.U32)
    (ha : a.length < Std.Usize.max) (hb : b.length < Std.Usize.max) :
    bigint.add_mag_raw a b ⦃ r => val r.val = val a.val + val b.val ⦄ := by
  unfold bigint.add_mag_raw
  dsimp only
  by_cases hge : a.len ≥ b.len
  · rw [if_pos hge]
    simp only [bind_tc_ok]
    exact add_mag_raw_tail a b a.len (by simp [Slice.len]) (by simp [Slice.len] at *; scalar_tac) (by scalar_tac)
  · rw [if_neg hge]
    simp only [bind_tc_ok]
    exact add_mag_raw_tail a b b.len (by simp [Slice.len] at *; scalar_tac) (by simp [Slice.len]) (by scalar_tac)

-- HEADLINE webfold_bigint.add_mag_spec
/-- `add_mag a b` terminates with `val r = val a + val b` and no trailing zero limb. -/
@[step] theorem add_mag_spec (a b : Slice Std.U32)
    (ha : a.length < Std.Usize.max) (hb : b.length < Std.Usize.max) :
    bigint.add_mag a b ⦃ r => val r.val = val a.val + val b.val ∧ Trimmed r.val ∧
      r.val.length ≤ max a.length b.length + 1 ⦄ := by
  unfold bigint.add_mag
  step*
  rename_i x
  rw [deref_val] at r_post2
  have hv : val x.val = val a.val + val b.val := r_post2.trans v_post
  refine ⟨hv, r_post3, ?_⟩
  apply len_le_of_trimmed _ _ r_post3
  rw [hv]
  have h1 := val_lt a.val
  have h2 := val_lt b.val
  have hpa : 2 ^ (32 * a.val.length) ≤ 2 ^ (32 * (max a.length b.length)) :=
    Nat.pow_le_pow_right (by norm_num) (by have : a.val.length ≤ max a.length b.length := le_max_left _ _; omega)
  have hpb : 2 ^ (32 * b.val.length) ≤ 2 ^ (32 * (max a.length b.length)) :=
    Nat.pow_le_pow_right (by norm_num) (by have : b.val.length ≤ max a.length b.length := le_max_right _ _; omega)
  have : 2 ^ (32 * (max a.length b.length + 1)) = 2 ^ (32 * (max a.length b.length)) * 2 ^ 32 := by
    rw [← pow_add]; ring_nf
  rw [this]
  have hge : 2 ≤ 2 ^ 32 := by norm_num
  nlinarith

/-! ### Subtraction -/

theorem sub_mag_raw_loop_spec (a b : Slice Std.U32) (out : alloc.vec.Vec Std.U32)
    (borrow : Std.U64) (i : Std.Usize)
    (ha : a.length < Std.Usize.max) (hi : i.val ≤ a.length) (hout : out.val.length = i.val)
    (hb : borrow.val ≤ 1)
    (hinv : val out.val + val (b.val.take i.val) =
      val (a.val.take i.val) + 2 ^ (32 * i.val) * borrow.val) :
    bigint.sub_mag_raw_loop a b out borrow i ⦃ r =>
      r.val.length = a.length ∧ ∃ bo, bo ≤ 1 ∧
      val r.val + val (b.val.take a.length) = val a.val + 2 ^ (32 * a.length) * bo ⦄ := by
  unfold bigint.sub_mag_raw_loop
  apply loop.spec_decr_nat
    (measure := fun p => a.length - p.2.2.val)
    (inv := fun p => p.2.2.val ≤ a.length ∧ p.1.val.length = p.2.2.val ∧ p.2.1.val ≤ 1 ∧
       val p.1.val + val (b.val.take p.2.2.val) =
         val (a.val.take p.2.2.val) + 2 ^ (32 * p.2.2.val) * p.2.1.val)
  · intro p hp
    obtain ⟨o, c, k⟩ := p
    obtain ⟨h1, h2, h3, h4⟩ := hp
    dsimp only at h1 h2 h3 h4 ⊢
    unfold bigint.sub_mag_raw_loop.body
    step*
    · have hlt : k.val < a.val.length := by scalar_tac
      have hx : i3.val = (a.val[k.val]).val := by rw [i3_post]; simp [i2_post]
      have hy : i6.val = lm b.val k.val := by rw [i6_post]; simp [i5_post]
      have hak : (a.val[k.val]).val < 2 ^ 32 := by
        have := (a.val[k.val]).hmax; scalar_tac
      have hyb := lm_lt b.val k.val
      have ht : t.val + lm b.val k.val + c.val = (a.val[k.val]).val + 2 ^ 32 := by
        scalar_tac
      have hi8 : i8.val = t.val % 2 ^ 32 := by rw [i8_post]; simp [UScalar.cast_val_eq]
      have hv1 : val out1.val = val o.val + 2 ^ (32 * k.val) * i8.val := by
        rw [out1_post, val_push, h2]
      have hl1 : out1.val.length = o.val.length + 1 := by simp [out1_post]
      have hts1 := val_take_succ a.val k.val
      have hts2 := val_take_succ b.val k.val
      have hlmk : lm a.val k.val = (a.val[k.val]).val := lm_of_lt _ _ _
      by_cases htb : t ≥ bigint.BASE
      · rw [if_pos htb]
        step*
        refine ⟨by scalar_tac, by scalar_tac, by scalar_tac, ?_, by scalar_tac⟩
        rw [hv1, hi8, i9_post, hts1, hts2, hlmk]
        have := sub_step_nb (2 ^ (32 * k.val)) _ _ _ _ _ _ _ ht hak (by scalar_tac) h4
        have h0 : (0#u64).val = 0 := rfl
        rw [h0, mul_zero, add_zero]
        simp only [mul_zero, add_zero] at this
        linarith
      · rw [if_neg htb]
        step*
        refine ⟨by scalar_tac, by scalar_tac, by scalar_tac, ?_, by scalar_tac⟩
        rw [hv1, hi8, i9_post, hts1, hts2, hlmk]
        have := sub_step_b (2 ^ (32 * k.val)) _ _ _ _ _ _ _ ht (by scalar_tac) h4
        have h1 : (1#u64).val = 1 := rfl
        rw [show 32 * (k.val + 1) = 32 * k.val + 32 by ring, pow_add, h1]
        simp only [mul_one] at this ⊢
        linarith
    · have hk : k.val = a.length := by scalar_tac
      refine ⟨by omega, c.val, h3, ?_⟩
      have e : a.val.take k.val = a.val := by rw [hk]; exact List.take_length
      rw [← hk]; rw [e] at h4; exact h4
  · exact ⟨hi, hout, hb, hinv⟩

/-- `sub_mag_raw a b = a - b` limb-for-limb (`a.length` limbs), when `val b ≤ val a`. -/
@[step] theorem sub_mag_raw_spec (a b : Slice Std.U32) (ha : a.length < Std.Usize.max)
    (hle : val b.val ≤ val a.val) :
    bigint.sub_mag_raw a b ⦃ r => r.val.length = a.length ∧ val r.val + val b.val = val a.val ⦄ := by
  unfold bigint.sub_mag_raw
  have hl := sub_mag_raw_loop_spec a b (alloc.vec.Vec.new Std.U32) 0#u64 0#usize ha (by simp)
    (by simp [alloc.vec.Vec.new]) (by simp) (by simp [alloc.vec.Vec.new])
  refine WP.spec_mono hl ?_
  rintro r ⟨hlen, bo, hbo, hv⟩
  have hva := val_lt a.val
  have hvr := val_lt r.val
  have hlen' : r.val.length = a.val.length := hlen
  have hb : val (b.val.take a.length) = val b.val := by
    apply val_take_of_lt
    have : a.length = a.val.length := rfl
    rw [this]; omega
  rw [hb] at hv
  rw [hlen'] at hvr
  refine ⟨hlen, ?_⟩
  have : a.length = a.val.length := rfl
  rw [this] at hv
  rcases Nat.le_one_iff_eq_zero_or_eq_one.mp hbo with h | h
  · subst h; simpa using hv
  · subst h; simp at hv; omega

-- HEADLINE webfold_bigint.sub_mag_spec
/-- `sub_mag a b` (for `val b ≤ val a`) has `val r + val b = val a` and no trailing zero limb. -/
@[step] theorem sub_mag_spec (a b : Slice Std.U32) (ha : a.length < Std.Usize.max)
    (hle : val b.val ≤ val a.val) :
    bigint.sub_mag a b ⦃ r => val r.val + val b.val = val a.val ∧ Trimmed r.val ∧
      r.val.length ≤ a.length ⦄ := by
  unfold bigint.sub_mag
  step*
  rename_i x
  rw [deref_val] at r_post2
  refine ⟨by rw [r_post2]; exact v_post1, r_post3, ?_⟩
  have h1 := congrArg List.length r_post1
  simp at h1
  have h2 : v.val.length = a.length := v_post
  omega

end webfold_bigint
