import BigIntGen
import BigIntVal
import BigIntBasic
import BigIntMul
import BigIntDivSmall
open Aeneas Aeneas.Std Result ControlFlow

namespace webfold_bigint

/-- The digit of byte `b` in radix `radix`: `0-9`, `a-z`, `A-Z` have values 0..35; `none` if the byte
is not alphanumeric or its value is not below `radix` (independent of the Rust). -/
def digr (radix b : Nat) : Option Nat :=
  if 48 ≤ b ∧ b ≤ 57 then (if b - 48 < radix then some (b - 48) else none)
  else if 97 ≤ b ∧ b ≤ 122 then (if b - 87 < radix then some (b - 87) else none)
  else if 65 ≤ b ∧ b ≤ 90 then (if b - 55 < radix then some (b - 55) else none)
  else none

-- HEADLINE webfold_bigint.digit_value_spec
@[step] theorem digit_value_spec (b : Std.U8) (radix : Std.U32) :
    bigint.digit_value b radix ⦃ r => r.map (fun x => x.val) = digr radix.val b.val ⦄ := by
  unfold bigint.digit_value
  have hb := b.hmax
  split_ifs <;> step* <;>
    simp_all [digr, UScalar.le_equiv, UScalar.lt_equiv, UScalar.cast_val_eq] <;>
    first | omega | (split_ifs <;> first | omega | rfl | (simp only [Option.some.injEq]; omega) | rfl)


theorem digr_lt {radix b d : Nat} (h : digr radix b = some d) : d < radix := by
  unfold digr at h
  split_ifs at h <;> first | (simp only [Option.some.injEq] at h; omega) | simp at h

theorem opt_digr {o : Option Std.U32} {d : Std.U32} {radix b : Nat} (h : o = some d)
    (h2 : o.map (fun x => x.val) = digr radix b) : d.val < radix ∧ digr radix b = some d.val := by
  subst h
  simp only [Option.map_some] at h2
  exact ⟨digr_lt h2.symm, h2.symm⟩

/-- `Valid radix l`: every byte of `l` is a digit below `radix`. -/
def Valid (radix : Nat) (l : List Std.U8) : Prop := ∀ b ∈ l, (digr radix b.val).isSome

/-- Fold of the digit values, most significant first, from an accumulator. -/
def foldv (radix : Nat) (acc : Nat) (l : List Std.U8) : Nat :=
  l.foldl (fun a b => a * radix + (digr radix b.val).getD 0) acc

/-- The value of the big-endian digit string `l` in radix `radix`. -/
def valB (radix : Nat) (l : List Std.U8) : Nat := foldv radix 0 l

theorem foldv_eq (radix acc : Nat) (l : List Std.U8) :
    foldv radix acc l = acc * radix ^ l.length + valB radix l := by
  induction l generalizing acc with
  | nil => simp [foldv, valB]
  | cons b l ih =>
    simp only [foldv, valB, List.foldl_cons, List.length_cons] at *
    rw [ih, ih (0 * radix + _)]
    rw [pow_succ]; ring

theorem valB_append (radix : Nat) (l1 l2 : List Std.U8) :
    valB radix (l1 ++ l2) = valB radix l1 * radix ^ l2.length + valB radix l2 := by
  simp only [valB, foldv, List.foldl_append]
  have := foldv_eq radix (List.foldl (fun a b => a * radix + (digr radix b.val).getD 0) 0 l1) l2
  simpa [foldv, valB] using this

theorem valB_snoc (radix : Nat) (l : List Std.U8) (b : Std.U8) :
    valB radix (l ++ [b]) = valB radix l * radix + (digr radix b.val).getD 0 := by
  rw [valB_append]; simp [valB, foldv]

theorem Valid.append {radix : Nat} {l1 l2 : List Std.U8} (h1 : Valid radix l1) (h2 : Valid radix l2) :
    Valid radix (l1 ++ l2) := by
  intro b hb; rcases List.mem_append.1 hb with h | h
  exacts [h1 b h, h2 b h]

theorem valB_lt (radix : Nat) (hr : 2 ≤ radix) (l : List Std.U8) (hv : Valid radix l) :
    valB radix l < radix ^ l.length := by
  induction l using List.reverseRecOn with
  | nil => simp [valB, foldv]
  | append_singleton l b ih =>
    have hl : Valid radix l := fun x hx => hv x (List.mem_append.2 (Or.inl hx))
    have hb : (digr radix b.val).isSome := hv b (by simp)
    have h1 := ih hl
    have hd : (digr radix b.val).getD 0 < radix := by
      obtain ⟨d, hd⟩ := Option.isSome_iff_exists.1 hb
      rw [hd]; simp only [Option.getD_some]
      unfold digr at hd; split_ifs at hd <;> simp_all <;> omega
    rw [valB_snoc]; simp only [List.length_append, List.length_singleton, pow_succ]
    nlinarith

/-- Spec of `digit_char`: lowercase digit characters. -/
def chr36 (d : Nat) : Nat := if d < 10 then 48 + d else 87 + d

-- HEADLINE webfold_bigint.digit_char_spec
@[step] theorem digit_char_spec (d : Std.U32) (hd : d.val < 36) :
    bigint.digit_char d ⦃ r => r.val = chr36 d.val ⦄ := by
  unfold bigint.digit_char
  split_ifs with h
  · step*
    have h' : d.val < 10 := by simpa [UScalar.lt_equiv] using h
    simp only [chr36, if_pos h']
    have hi : i.val = d.val := by rw [i_post, UScalar.cast_val_eq]; simp; omega
    omega
  · step*
    have h' : ¬ d.val < 10 := by simpa [UScalar.lt_equiv] using h
    simp only [chr36, if_neg h']
    have hi : i1.val = d.val - 10 := by
      rw [i1_post, UScalar.cast_val_eq]; simp; omega
    omega

theorem digits_valid_loop_spec (bytes : Slice Std.U8) (radix : Std.U32) (i : Std.Usize)
    (hi : i.val ≤ bytes.length) (hv : Valid radix.val (bytes.val.take i.val)) :
    bigint.digits_valid_loop bytes radix i ⦃ r => (r = true ↔ Valid radix.val bytes.val) ⦄ := by
  unfold bigint.digits_valid_loop
  apply loop.spec_decr_nat
    (measure := fun i => bytes.length - i.val)
    (inv := fun i => i.val ≤ bytes.length ∧ Valid radix.val (bytes.val.take i.val))
  · intro j hj
    obtain ⟨h1, h2⟩ := hj
    unfold bigint.digits_valid_loop.body
    step*
    · -- digit invalid: stop with false
      have hj : j.val < bytes.val.length := by scalar_tac
      refine ⟨fun h => by simp at h, fun hV => ?_⟩
      exfalso
      have := hV bytes.val[j.val] (List.getElem_mem hj)
      have hs : (digr radix.val i2.val) = none := by
        have := o_post; simp_all [Option.isNone_iff_eq_none]
      rw [← i2_post] at this; simp [hs] at this
    · have hj : j.val < bytes.val.length := by scalar_tac
      have hv' : (digr radix.val i2.val).isSome := by
        have := o_post; cases o <;> simp_all <;> (rw [← this]; rfl)
      have hj1 : j.val + 1 = i3.val := by scalar_tac
      refine ⟨by scalar_tac, ?_, by scalar_tac⟩
      have : bytes.val.take i3.val = bytes.val.take j.val ++ [bytes.val[j.val]] := by
        rw [← hj1, List.take_add_one]; simp [List.getElem?_eq_getElem hj]
      rw [this]
      refine h2.append ?_
      intro b hb; simp at hb; subst hb; rw [← i2_post]; exact hv'
    · have hj : bytes.length ≤ j.val := by scalar_tac
      have : bytes.val.take j.val = bytes.val := by
        apply List.take_of_length_le; exact hj
      simp only [true_iff]; rw [← this]; exact h2
  · exact ⟨hi, hv⟩


-- HEADLINE webfold_bigint.digits_valid_spec
@[step] theorem digits_valid_spec (bytes : Slice Std.U8) (radix : Std.U32) :
    bigint.digits_valid bytes radix ⦃ r => (r = true ↔ Valid radix.val bytes.val) ⦄ := by
  unfold bigint.digits_valid
  exact digits_valid_loop_spec bytes radix 0#usize (by simp) (by intro b hb; simp at hb)

theorem zero_prefix_loop_spec (bytes : Slice Std.U8) (i : Std.Usize)
    (hi : i.val ≤ bytes.length) (hz : ∀ b ∈ bytes.val.take i.val, b = 48#u8) :
    bigint.zero_prefix_loop bytes i ⦃ r =>
      r.val ≤ bytes.length ∧ (∀ b ∈ bytes.val.take r.val, b = 48#u8) ∧
      (∀ h : r.val < bytes.val.length, bytes.val[r.val] ≠ 48#u8) ⦄ := by
  unfold bigint.zero_prefix_loop
  apply loop.spec_decr_nat
    (measure := fun i => bytes.length - i.val)
    (inv := fun i => i.val ≤ bytes.length ∧ ∀ b ∈ bytes.val.take i.val, b = 48#u8)
  · intro j hj
    obtain ⟨h1, h2⟩ := hj
    unfold bigint.zero_prefix_loop.body
    step*
    · have hj : j.val < bytes.val.length := by scalar_tac
      have hj1 : j.val + 1 = i3.val := by scalar_tac
      refine ⟨by scalar_tac, ?_, by scalar_tac⟩
      have : bytes.val.take i3.val = bytes.val.take j.val ++ [bytes.val[j.val]] := by
        rw [← hj1, List.take_add_one]; simp [List.getElem?_eq_getElem hj]
      rw [this]
      intro b hb
      rcases List.mem_append.1 hb with h | h
      · exact h2 b h
      · simp at h; subst h; rw [← i2_post]; assumption
  · exact ⟨hi, hz⟩

-- HEADLINE webfold_bigint.zero_prefix_spec
@[step] theorem zero_prefix_spec (bytes : Slice Std.U8) :
    bigint.zero_prefix bytes ⦃ r =>
      r.val ≤ bytes.length ∧ (∀ b ∈ bytes.val.take r.val, b = 48#u8) ∧
      (∀ h : r.val < bytes.val.length, bytes.val[r.val] ≠ 48#u8) ⦄ := by
  unfold bigint.zero_prefix
  exact zero_prefix_loop_spec bytes 0#usize (by simp) (by intro b hb; simp at hb)

theorem U32MAX_cast64 : (UScalar.cast UScalarTy.U64 core.num.U32.MAX).val = 2 ^ 32 - 1 := by
  simp [core.num.U32.MAX, UScalar.cast_val_eq]; rfl

theorem cast64_val (x : Std.U32) : (UScalar.cast UScalarTy.U64 x).val = x.val := by
  rw [UScalar.cast_val_eq]; simp; have := u32_lt x; omega

theorem chunk_for_loop_spec (radix : Std.U32) (k : Std.Usize) (p : Std.U64)
    (h2 : 2 ≤ radix.val) (hp : p.val = radix.val ^ k.val) (hple : p.val ≤ 2 ^ 32 - 1) :
    bigint.chunk_for_loop radix k p ⦃ r =>
      r.2.val = radix.val ^ r.1.val ∧ r.2.val ≤ 2 ^ 32 - 1 ∧ 2 ^ 32 - 1 < r.2.val * radix.val ⦄ := by
  unfold bigint.chunk_for_loop
  apply loop.spec_decr_nat
    (measure := fun q => 2 ^ 32 - q.2.val)
    (inv := fun q => q.2.val = radix.val ^ q.1.val ∧ q.2.val ≤ 2 ^ 32 - 1)
  · intro q hq
    obtain ⟨k0, p0⟩ := q
    obtain ⟨h1, h3⟩ := hq
    dsimp only at h1 h3 ⊢
    have hk : k0.val < p0.val := by
      rw [h1]; exact lt_of_lt_of_le (Nat.lt_two_pow_self) (Nat.pow_le_pow_left h2 _)
    have hk1 : k0.val + 1 ≤ Usize.max := by scalar_tac
    unfold bigint.chunk_for_loop.body
    have hr := u32_lt radix
    step*
    · have hmax := U32MAX_cast64
      have hi1 := cast64_val radix
      have hi3 := cast64_val radix
      rw [← i_post] at hi1; rw [← i3_post] at hi3
      rw [← i2_post] at hmax
      refine ⟨?_, ?_, ?_⟩
      · rw [p1_post, hi3, h1, show k1.val = k0.val + 1 by scalar_tac, pow_succ]
      · have : i1.val = p1.val := by rw [i1_post, p1_post, hi1, hi3]
        have := ‹i1 ≤ i2›; scalar_tac
      · have : i1.val = p1.val := by rw [i1_post, p1_post, hi1, hi3]
        have hle : i1.val ≤ i2.val := by scalar_tac
        have hp0 : 0 < p0.val := by rw [h1]; positivity
        have : p0.val * 2 ≤ p0.val * radix.val := Nat.mul_le_mul_left _ h2
        have : p1.val = p0.val * radix.val := by rw [p1_post, hi3]
        omega
    · refine ⟨h1, h3, ?_⟩
      have hmax := U32MAX_cast64
      have hi1 := cast64_val radix
      rw [← i_post] at hi1; rw [← i2_post] at hmax
      have : ¬ i1.val ≤ i2.val := by have := ‹¬ i1 ≤ i2›; scalar_tac
      have : i1.val = p0.val * radix.val := by rw [i1_post, hi1]
      omega
  · exact ⟨hp, hple⟩

-- HEADLINE webfold_bigint.chunk_for_spec
theorem chunk_for_spec (radix : Std.U32) (h2 : 2 ≤ radix.val) :
    bigint.chunk_for radix ⦃ r =>
      r.1.val = radix.val ^ r.2.val ∧ r.1.val ≤ 2 ^ 32 - 1 ∧ 2 ^ 32 - 1 < r.1.val * radix.val ⦄ := by
  unfold bigint.chunk_for
  step with chunk_for_loop_spec radix 0#usize 1#u64 h2 (by simp) (by simp)
  step*


/-- The digits `bytes[pos .. pos + take]`. -/
def sl (bytes : List Std.U8) (pos take : Nat) : List Std.U8 := (bytes.drop pos).take take

theorem sl_length (bytes : List Std.U8) (pos take : Nat) (h : pos + take ≤ bytes.length) :
    (sl bytes pos take).length = take := by simp [sl]; omega

theorem sl_take_succ (bytes : List Std.U8) (pos take i : Nat) (h : pos + take ≤ bytes.length)
    (hi : i < take) (hp : pos + i < bytes.length) :
    (sl bytes pos take).take (i + 1) = (sl bytes pos take).take i ++ [bytes[pos + i]] := by
  rw [List.take_add_one]
  congr 1
  simp [sl, List.getElem?_take, List.getElem?_drop, hi, List.getElem?_eq_getElem hp]

def GVPost (radix take : Nat) (s : List Std.U8) : Option (Std.U32 × Std.U32) → Prop
  | none => ¬ Valid radix s
  | some (v, c) => Valid radix s ∧ v.val = valB radix s ∧ c.val = radix ^ take

-- HEADLINE webfold_bigint.group_value_loop_spec
theorem group_value_loop_spec (bytes : Slice Std.U8) (pos take : Std.Usize) (radix : Std.U32)
    (val scale : Std.U32) (i : Std.Usize)
    (h2 : 2 ≤ radix.val) (hk : radix.val ^ take.val ≤ 2 ^ 32 - 1)
    (hpt : pos.val + take.val ≤ bytes.length) (hi : i.val ≤ take.val)
    (hval : val.val = valB radix.val ((sl bytes.val pos.val take.val).take i.val))
    (hscale : scale.val = radix.val ^ i.val)
    (hvalid : Valid radix.val ((sl bytes.val pos.val take.val).take i.val)) :
    bigint.group_value_loop bytes pos take radix val scale i ⦃ r =>
      GVPost radix.val take.val (sl bytes.val pos.val take.val) r ⦄ := by
  unfold bigint.group_value_loop
  apply loop.spec_decr_nat
    (measure := fun q => take.val - q.2.2.val)
    (inv := fun q => q.2.2.val ≤ take.val ∧
       q.1.val = valB radix.val ((sl bytes.val pos.val take.val).take q.2.2.val) ∧
       q.2.1.val = radix.val ^ q.2.2.val ∧
       Valid radix.val ((sl bytes.val pos.val take.val).take q.2.2.val))
  · intro q hq
    obtain ⟨v0, c0, j⟩ := q
    obtain ⟨h1, h3, h4, h5⟩ := hq
    dsimp only at h1 h3 h4 h5 ⊢
    unfold bigint.group_value_loop.body
    have hbl : bytes.length = bytes.val.length := rfl
    have hlen := sl_length bytes.val pos.val take.val (by omega)
    by_cases hj : j < take
    · have hjt : j.val < take.val := by scalar_tac
      have hjl : pos.val + j.val < bytes.val.length := by omega
      have hlenj : ((sl bytes.val pos.val take.val).take j.val).length = j.val := by
        simp [hlen]; omega
      have hv0lt : v0.val < radix.val ^ j.val := by
        rw [h3]; have := valB_lt radix.val h2 _ h5; rwa [hlenj] at this
      have hrp : radix.val ^ (j.val + 1) ≤ radix.val ^ take.val :=
        Nat.pow_le_pow_right (by omega) hjt
      have hrp2 : radix.val ^ (j.val + 1) = radix.val ^ j.val * radix.val := pow_succ _ _
      have hm : (v0.val + 1) * radix.val ≤ radix.val ^ j.val * radix.val :=
        Nat.mul_le_mul_right _ hv0lt
      have hmax : U32.max = 2 ^ 32 - 1 := U32_max_eq
      have hpm : radix.val ^ j.val * radix.val ≤ 2 ^ 32 - 1 :=
        calc radix.val ^ j.val * radix.val = radix.val ^ (j.val + 1) := hrp2.symm
          _ ≤ radix.val ^ take.val := hrp
          _ ≤ 2 ^ 32 - 1 := hk
      rw [if_pos hj]
      step*
      · -- invalid digit
        have hj' : j.val < (sl bytes.val pos.val take.val).length := by omega
        intro hV
        have h6 := hV _ (List.getElem_mem hj')
        have h7 : (sl bytes.val pos.val take.val)[j.val] = bytes.val[pos.val + j.val] := by
          simp [sl]
        rw [h7] at h6
        have : digr radix.val i2.val = none := by
          have := o_post; simp_all
        rw [i2_post] at this
        have hi1 : i1.val = pos.val + j.val := i1_post
        simp only [hi1] at this
        simp [this] at h6
      · obtain ⟨hd, hdg⟩ := opt_digr ‹o = some d› o_post
        have : i3.val + d.val ≤ 2 ^ 32 - 1 := by
          have : v0.val * radix.val + radix.val ≤ radix.val ^ j.val * radix.val := by nlinarith [hm]
          omega
        omega
      · obtain ⟨hd, hdg⟩ := opt_digr ‹o = some d› o_post
        have : c0.val * radix.val ≤ 2 ^ 32 - 1 := by rw [h4]; omega
        omega
      · obtain ⟨hd, hdg⟩ := opt_digr ‹o = some d› o_post
        have hsucc := sl_take_succ bytes.val pos.val take.val j.val (by omega) hjt hjl
        have hi2 : i2 = bytes.val[pos.val + j.val] := by
          rw [i2_post]; simp [i1_post]
        rw [hi2] at hdg
        have hi4 : i4.val = j.val + 1 := i4_post
        refine ⟨by omega, ?_, ?_, ?_, by omega⟩
        · rw [hi4, hsucc, valB_snoc, ← h3, hdg]
          simp only [Option.getD_some]; omega
        · rw [scale1_post, h4, hi4, pow_succ]
        · rw [hi4, hsucc]
          refine h5.append ?_
          intro b hb; simp at hb; subst hb; rw [hdg]; rfl
    · rw [if_neg hj]
      step*
      have hjt : j.val = take.val := by have : ¬ j < take := hj; scalar_tac
      have htl : (sl bytes.val pos.val take.val).take j.val = sl bytes.val pos.val take.val := by
        apply List.take_of_length_le; omega
      rw [htl] at h3 h5
      rw [hjt] at h4
      exact ⟨h5, h3, h4⟩
  · exact ⟨hi, hval, hscale, hvalid⟩

end webfold_bigint
