import BigIntParse
import BigIntMul
open Aeneas Aeneas.Std Result ControlFlow

namespace webfold_bigint

-- HEADLINE webfold_bigint.group_value_spec
@[step] theorem group_value_spec (bytes : Slice Std.U8) (pos take : Std.Usize) (radix : Std.U32)
    (h2 : 2 ≤ radix.val) (hk : radix.val ^ take.val ≤ 2 ^ 32 - 1)
    (hpt : pos.val + take.val ≤ bytes.length) :
    bigint.group_value bytes pos take radix ⦃ r =>
      GVPost radix.val take.val (sl bytes.val pos.val take.val) r ⦄ := by
  unfold bigint.group_value
  exact group_value_loop_spec bytes pos take radix 0#u32 1#u32 0#usize h2 hk hpt (by simp)
    (by simp [valB, foldv]) (by simp) (by intro b hb; simp at hb)


/-- `push_carry_spec` with the length bound. -/
theorem push_carry_len_spec (out : alloc.vec.Vec Std.U32) (carry : Std.U64) (n : Nat) (V : Nat)
    (hlen : out.val.length = n) (hn : n < Std.Usize.max) (hc : carry.val < 2 ^ 32)
    (hv : val out.val + 2 ^ (32 * n) * carry.val = V) :
    (if (carry != 0#u64) = true then do
        let i ← lift (UScalar.cast UScalarTy.U32 carry)
        out.push i
      else ok out) ⦃ r => val r.val = V ∧ r.val.length ≤ n + 1 ⦄ := by
  split
  · rename_i hne
    have hne' : carry.val ≠ 0 := fun h => by
      have : carry = 0#u64 := UScalar.eq_of_val_eq (by simpa using h)
      simp [this] at hne
    step*
    refine ⟨?_, ?_⟩
    · rw [r_post, val_push, hlen, i_post]
      simp [UScalar.cast_val_eq]
      rw [show (4294967296 : Nat) = 2 ^ 32 by norm_num, Nat.mod_eq_of_lt hc]
      exact hv
    · rw [r_post]; simp [hlen]
  · rename_i hne
    have : carry.val = 0 := by simpa using hne
    rw [WP.spec_ok]
    rw [this] at hv; exact ⟨by simpa using hv, by omega⟩

/-- `mul_small_add` with the length bound `r.length <= a.length + 1`. -/
-- HEADLINE webfold_bigint.mul_small_add_len_spec
theorem mul_small_add_len_spec (a : Slice Std.U32) (m add : Std.U32)
    (ha : a.length < Std.Usize.max) :
    bigint.mul_small_add a m add ⦃ r =>
      val r.val = val a.val * m.val + add.val ∧ r.val.length ≤ a.length + 1 ⦄ := by
  unfold bigint.mul_small_add
  step*
  have hcv : carry.val = add.val := by rw [carry_post]; simp
  step with mul_small_add_loop_spec a m (alloc.vec.Vec.new Std.U32) carry 0#usize add.val ha (by simp)
    (by simp [alloc.vec.Vec.new]) (by rw [hcv]; exact u32_lt add)
    (by simp [alloc.vec.Vec.new, hcv])
  exact push_carry_len_spec out carry1 a.length _ out_post (by scalar_tac) out_post1 out_post2

/-- What `parse_mag` guarantees about the digits `bytes`. `Ok`: valid, value, and the cap held.
`Syntax`: some byte is not a digit. `TooLarge`: a valid prefix pushed the limb count over the cap. -/
def PMPost (radix cap : Nat) (bytes : List Std.U8) : bigint.MagParse → Prop
  | .Ok m => Valid radix bytes ∧ val m.val = valB radix bytes ∧ m.val.length * 32 ≤ cap
  | .Syntax => ¬ Valid radix bytes
  | .TooLarge => ∃ n ≤ bytes.length, Valid radix (bytes.take n)

-- HEADLINE webfold_bigint.parse_mag_loop_spec
theorem parse_mag_loop_spec (bytes : Slice Std.U8) (radix : Std.U32) (k : Std.Usize)
    (cap_bits : Std.U64) (mag : alloc.vec.Vec Std.U32) (pos take : Std.Usize)
    (h2 : 2 ≤ radix.val) (hk : radix.val ^ k.val ≤ 2 ^ 32 - 1) (hcap : cap_bits.val + 32 < 2 ^ 32)
    (hmc : mag.val.length * 32 ≤ cap_bits.val)
    (hpos : pos.val ≤ bytes.length)
    (hv : Valid radix.val (bytes.val.take pos.val))
    (hval : val mag.val = valB radix.val (bytes.val.take pos.val))
    (ht : 0 < take.val ∧ take.val ≤ k.val)
    (hsh : pos.val = bytes.length ∨ ∃ c, bytes.length = pos.val + take.val + k.val * c) :
    bigint.parse_mag_loop bytes radix k cap_bits mag pos take ⦃ r =>
      PMPost radix.val cap_bits.val bytes.val r ⦄ := by
  unfold bigint.parse_mag_loop
  apply loop.spec_decr_nat
    (measure := fun q => bytes.length - q.2.1.val)
    (inv := fun q => q.2.1.val ≤ bytes.length ∧
      Valid radix.val (bytes.val.take q.2.1.val) ∧
      val q.1.val = valB radix.val (bytes.val.take q.2.1.val) ∧
      q.1.val.length * 32 ≤ cap_bits.val ∧
      (0 < q.2.2.val ∧ q.2.2.val ≤ k.val) ∧
      (q.2.1.val = bytes.length ∨ ∃ c, bytes.length = q.2.1.val + q.2.2.val + k.val * c))
  · intro q hq
    obtain ⟨m0, p0, t0⟩ := q
    obtain ⟨h1, h3, h4, h5, h6, h7⟩ := hq
    dsimp only at h1 h3 h4 h5 h6 h7 ⊢
    unfold bigint.parse_mag_loop.body
    have hbl : bytes.length = bytes.val.length := rfl
    have hlen : (bytes.len : Std.Usize).val = bytes.length := by simp
    by_cases hp : p0 < bytes.len
    · have hp' : p0.val < bytes.length := by scalar_tac
      have hsh' : ∃ c, bytes.length = p0.val + t0.val + k.val * c := by
        rcases h7 with h | h
        · omega
        · exact h
      obtain ⟨c, hc⟩ := hsh'
      have hpt : p0.val + t0.val ≤ bytes.length := by omega
      have hkt : radix.val ^ t0.val ≤ 2 ^ 32 - 1 :=
        le_trans (Nat.pow_le_pow_right (by omega) h6.2) hk
      simp only [hp, if_true]
      step*
      · have h0 := o_post
        rw [‹o = none›] at h0
        show ¬ Valid radix.val bytes.val
        intro hV; apply h0
        intro b hb; exact hV b (List.mem_of_mem_drop (List.mem_of_mem_take hb))
      · obtain ⟨v, sc⟩ := vs
        have h0 := o_post
        rw [‹o = some (v, sc)›] at h0
        obtain ⟨hvalid, hv1, hsc⟩ := h0
        have sc_eq := hsc
        have hm0 : m0.deref.length = m0.val.length := by simp [alloc.vec.Vec.deref, Slice.length]
        step with mul_small_add_len_spec m0.deref sc v (by scalar_tac)
        step*
        · -- TooLarge
          have hd0 : m0.deref.val = m0.val := by simp [alloc.vec.Vec.deref]
          have hrl : r.val.length ≤ m0.val.length + 1 := by simpa [hm0] using r_post1
          have hi4 : i4.val = r.val.length := by
            rw [i4_post, UScalar.cast_val_eq]
            have hh : r.len.val = r.val.length := by simp
            rw [hh]; simp; omega
          have hsl : (sl bytes.val p0.val t0.val).length = t0.val :=
            sl_length bytes.val p0.val t0.val (by omega)
          have hspl : bytes.val.take i1.val =
              bytes.val.take p0.val ++ sl bytes.val p0.val t0.val := by
            rw [i1_post]; exact List.take_add ..
          have hVt : Valid radix.val (bytes.val.take i1.val) := by
            rw [hspl]; exact h3.append hvalid
          have hvt : valB radix.val (bytes.val.take i1.val) =
              valB radix.val (bytes.val.take p0.val) * radix.val ^ t0.val +
                valB radix.val (sl bytes.val p0.val t0.val) := by
            rw [hspl, valB_append, hsl]
          have hi1l : i1.val ≤ bytes.length := by omega
          exact ⟨i1.val, hi1l, hVt⟩
        · -- continue
          have hd0 : m0.deref.val = m0.val := by simp [alloc.vec.Vec.deref]
          have hrl : r.val.length ≤ m0.val.length + 1 := by simpa [hm0] using r_post1
          have hi4 : i4.val = r.val.length := by
            rw [i4_post, UScalar.cast_val_eq]
            have hh : r.len.val = r.val.length := by simp
            rw [hh]; simp; omega
          have hsl : (sl bytes.val p0.val t0.val).length = t0.val :=
            sl_length bytes.val p0.val t0.val (by omega)
          have hspl : bytes.val.take i1.val =
              bytes.val.take p0.val ++ sl bytes.val p0.val t0.val := by
            rw [i1_post]; exact List.take_add ..
          have hVt : Valid radix.val (bytes.val.take i1.val) := by
            rw [hspl]; exact h3.append hvalid
          have hvt : valB radix.val (bytes.val.take i1.val) =
              valB radix.val (bytes.val.take p0.val) * radix.val ^ t0.val +
                valB radix.val (sl bytes.val p0.val t0.val) := by
            rw [hspl, valB_append, hsl]
          have hi1l : i1.val ≤ bytes.length := by omega
          refine ⟨hi1l, hVt, ?_, ?_, by have := h6.1; have := h6.2; omega, le_refl _, ?_, ?_⟩
          · rw [hvt, r_post, hd0, ← h4, sc_eq, hv1]
          · have : i5.val ≤ cap_bits.val := by have := ‹¬ i5 > cap_bits›; scalar_tac
            omega
          · rcases c with _ | c'
            · left; omega
            · right; exact ⟨c', by rw [Nat.mul_succ] at hc; omega⟩
          · have := ht.1; omega
    · have hp' : ¬ p0.val < bytes.length := by scalar_tac
      have hpe : p0.val = bytes.length := by omega
      simp only [hp]
      step*
      have htk : bytes.val.take p0.val = bytes.val := by
        apply List.take_of_length_le; omega
      rw [htk] at h3 h4
      exact ⟨h3, h4, h5⟩
  · exact ⟨hpos, hv, hval, hmc, ht, hsh⟩

/-- The shape invariant at the start: the first group takes `len % k` digits (or `k`). -/
theorem parse_shape (len k first : Nat) (hk : 0 < k)
    (hf : first = if len % k = 0 then k else len % k) :
    0 < first ∧ first ≤ k ∧ (0 = len ∨ ∃ c, len = 0 + first + k * c) := by
  have hlt := Nat.mod_lt len hk
  have hdm := Nat.div_add_mod len k
  by_cases h0 : len % k = 0
  · rw [if_pos h0] at hf; rw [hf]
    refine ⟨hk, le_refl _, ?_⟩
    by_cases hl : len = 0
    · left; omega
    · right
      have hq : 0 < len / k := by
        rcases Nat.eq_zero_or_pos (len / k) with h | h
        · rw [h] at hdm; omega
        · exact h
      refine ⟨len / k - 1, ?_⟩
      obtain ⟨q, hq'⟩ : ∃ q, len / k = q + 1 := ⟨len / k - 1, by omega⟩
      rw [hq'] at hdm ⊢; simp only [Nat.add_sub_cancel]
      rw [Nat.mul_succ] at hdm; omega
  · rw [if_neg h0] at hf; rw [hf]
    refine ⟨by omega, by omega, Or.inr ⟨len / k, ?_⟩⟩
    omega

-- HEADLINE webfold_bigint.parse_mag_spec
theorem parse_mag_spec (bytes : Slice Std.U8) (radix : Std.U32) (k : Std.Usize) (cap_bits : Std.U64)
    (h2 : 2 ≤ radix.val) (hk0 : 0 < k.val) (hk : radix.val ^ k.val ≤ 2 ^ 32 - 1)
    (hcap : cap_bits.val + 32 < 2 ^ 32) :
    bigint.parse_mag bytes radix k cap_bits ⦃ r => PMPost radix.val cap_bits.val bytes.val r ⦄ := by
  unfold bigint.parse_mag
  have hkne : k ≠ 0#usize := by
    intro h; rw [h] at hk0; simp at hk0
  step*
  have hbl : (bytes.len : Std.Usize).val = bytes.val.length := by simp
  have hlenb : bytes.length = bytes.val.length := rfl
  have key : ∀ take : Std.Usize, (0 < take.val ∧ take.val ≤ k.val ∧
      (0 = bytes.val.length ∨ ∃ c, bytes.val.length = 0 + take.val + k.val * c)) →
      bigint.parse_mag_loop bytes radix k cap_bits (alloc.vec.Vec.new Std.U32) 0#usize take ⦃ r =>
        PMPost radix.val cap_bits.val bytes.val r ⦄ := by
    intro take ⟨h1, h2', h3⟩
    refine parse_mag_loop_spec bytes radix k cap_bits _ 0#usize take h2 hk hcap (by simp [alloc.vec.Vec.new])
      (by simp) (by simp [Valid]) (by simp [alloc.vec.Vec.new, valB, foldv]) ⟨h1, h2'⟩ ?_
    rcases h3 with h | h
    · left; simpa [hlenb] using h
    · right; exact ⟨h.choose, by simpa [hlenb] using h.choose_spec⟩
  by_cases h0 : r = 0#usize
  · simp only [h0, if_true, bind_tc_ok]
    apply key
    have := parse_shape bytes.val.length k.val k.val hk0 (by
      have : bytes.val.length % k.val = 0 := by rw [← hbl, ← r_post, h0]; simp
      simp [this])
    exact this
  · simp only [h0, if_false, bind_tc_ok]
    apply key
    have hr' : r.val = bytes.val.length % k.val := by rw [r_post, hbl]
    have hr0 : r.val ≠ 0 := fun h => h0 (UScalar.eq_of_val_eq (by simpa using h))
    have := parse_shape bytes.val.length k.val r.val hk0 (by
      have : bytes.val.length % k.val ≠ 0 := by rw [← hr']; exact hr0
      simp [this, hr'])
    exact this

end webfold_bigint
