import Aeneas
open Aeneas Aeneas.Std Result

/-!
# The value of a limb vector

`val a = sum_i a[i] * 2^(32 i)`: the little-endian base-2^32 denotation of a `Vec<u32>` / `&[u32]`.
Everything here is plain Lean over `Nat` and `List`; it is the specification vocabulary of the
kernel theorems in `BigIntProofs.lean`.
-/

namespace webfold_bigint

theorem U64_size_eq : U64.size = 2 ^ 64 := by scalar_tac
theorem U64_max_eq : U64.max = 2 ^ 64 - 1 := by scalar_tac
theorem U32_max_eq : U32.max = 2 ^ 32 - 1 := by scalar_tac

theorem u32_lt (x : Std.U32) : x.val < 2 ^ 32 := by have := x.hmax; scalar_tac

/-- Value of a little-endian limb list. -/
def val : List Std.U32 → Nat
  | [] => 0
  | x :: xs => x.val + 2 ^ 32 * val xs

/-- Limb `i` as a natural number, zero past the end (what the Rust `limb` reads). -/
def lm (a : List Std.U32) (i : Nat) : Nat :=
  if h : i < a.length then (a[i]).val else 0

/-- No trailing zero limb (the representation invariant of `BigInt::mag`). -/
def Trimmed (a : List Std.U32) : Prop := 0 < a.length → lm a (a.length - 1) ≠ 0

@[simp] theorem val_nil : val [] = 0 := rfl
@[simp] theorem val_cons (x : Std.U32) (xs : List Std.U32) :
    val (x :: xs) = x.val + 2 ^ 32 * val xs := rfl

theorem val_append (a b : List Std.U32) :
    val (a ++ b) = val a + 2 ^ (32 * a.length) * val b := by
  induction a with
  | nil => simp
  | cons x xs ih =>
    simp only [List.cons_append, val_cons, ih, List.length_cons]
    rw [show 32 * (xs.length + 1) = 32 * xs.length + 32 by ring, pow_add]
    ring

theorem val_lt (a : List Std.U32) : val a < 2 ^ (32 * a.length) := by
  induction a with
  | nil => simp
  | cons x xs ih =>
    simp only [val_cons, List.length_cons]
    have hx : x.val < 2 ^ 32 := by have := x.hmax; scalar_tac
    rw [show 32 * (xs.length + 1) = 32 * xs.length + 32 by ring, pow_add]
    nlinarith

theorem val_push (a : List Std.U32) (x : Std.U32) :
    val (a ++ [x]) = val a + 2 ^ (32 * a.length) * x.val := by
  rw [val_append]; simp

theorem val_replicate_zero (n : Nat) : val (List.replicate n (0#u32)) = 0 := by
  induction n with
  | zero => simp
  | succ n ih => simp [List.replicate_succ, ih]

theorem lm_of_lt (a : List Std.U32) (i : Nat) (h : i < a.length) : lm a i = (a[i]).val := by
  simp [lm, h]

theorem lm_of_ge (a : List Std.U32) (i : Nat) (h : a.length ≤ i) : lm a i = 0 := by
  simp [lm]; omega

theorem val_take_succ (a : List Std.U32) (i : Nat) :
    val (a.take (i + 1)) = val (a.take i) + 2 ^ (32 * i) * lm a i := by
  induction a generalizing i with
  | nil => simp [lm]
  | cons x xs ih =>
    cases i with
    | zero => simp [lm]
    | succ i =>
      simp only [List.take_succ_cons, val_cons, ih, lm] at *
      simp only [lm, List.length_cons] at *
      have : (x :: xs)[i + 1]? = xs[i]? := rfl
      by_cases h : i < xs.length
      · have h' : i + 1 < xs.length + 1 := by omega
        simp [h, h']
        rw [show 32 * (i + 1) = 32 * i + 32 by ring, pow_add]; ring
      · have h' : ¬ i + 1 < xs.length + 1 := by omega
        simp [h, h']

theorem val_take_of_lt (a : List Std.U32) (k : Nat) (h : val a < 2 ^ (32 * k)) :
    val (a.take k) = val a := by
  have hsplit := val_append (a.take k) (a.drop k)
  rw [List.take_append_drop] at hsplit
  by_cases hk : a.length ≤ k
  · simp [List.take_of_length_le hk]
  · have hl : (a.take k).length = k := by simp; omega
    rw [hl] at hsplit
    have hz : val (a.drop k) = 0 := by
      by_contra hne
      have : 2 ^ (32 * k) ≤ 2 ^ (32 * k) * val (a.drop k) :=
        Nat.le_mul_of_pos_right _ (Nat.pos_of_ne_zero hne)
      omega
    rw [hz] at hsplit; simp at hsplit; omega

theorem val_set (l : List Std.U32) (i : Nat) (x : Std.U32) (hi : i < l.length) :
    val (l.set i x) + (l[i]).val * 2 ^ (32 * i) = val l + x.val * 2 ^ (32 * i) := by
  induction l generalizing i with
  | nil => simp at hi
  | cons y ys ih =>
    cases i with
    | zero => simp; ring
    | succ i =>
      have hi' : i < ys.length := by simpa using hi
      have := ih i hi'
      simp only [List.set_cons_succ, val_cons, List.getElem_cons_succ]
      rw [show 32 * (i + 1) = 32 * i + 32 by ring, pow_add]
      nlinarith

theorem lm_take (a : List Std.U32) (k i : Nat) (h : i < k) : lm (a.take k) i = lm a i := by
  by_cases hi : i < a.length
  · have hi' : i < (a.take k).length := by simp; omega
    rw [lm_of_lt _ _ hi', lm_of_lt _ _ hi]; simp
  · have hi' : ¬ i < (a.take k).length := by simp; omega
    rw [lm_of_ge _ _ (by omega), lm_of_ge _ _ (by omega)]

/-- A trimmed nonempty limb list is at least `2^(32 (len - 1))`. -/
theorem trimmed_ge (a : List Std.U32) (hT : Trimmed a) (hpos : 0 < a.length) :
    2 ^ (32 * (a.length - 1)) ≤ val a := by
  have hne := hT hpos
  have han : a ≠ [] := by intro h; subst h; simp at hpos
  have hsplit : a = a.dropLast ++ [a.getLast han] := (List.dropLast_append_getLast han).symm
  have hl : lm a (a.length - 1) = (a.getLast han).val := by
    rw [lm_of_lt _ _ (by omega), List.getLast_eq_getElem]
  have hv : val a = val a.dropLast + 2 ^ (32 * (a.length - 1)) * (a.getLast han).val := by
    conv_lhs => rw [hsplit]
    rw [val_push]; simp
  have hpos' : 1 ≤ (a.getLast han).val := by
    rw [← hl]; omega
  rw [hv]
  nlinarith [Nat.zero_le (val a.dropLast)]

theorem val_take_lt_pow (a : List Std.U32) (k : Nat) : val (a.take k) < 2 ^ (32 * k) := by
  have := val_lt (a.take k)
  have hl : (a.take k).length ≤ k := by simp
  calc val (a.take k) < 2 ^ (32 * (a.take k).length) := this
    _ ≤ 2 ^ (32 * k) := Nat.pow_le_pow_right (by norm_num) (by omega)

theorem val_split (a : List Std.U32) (i : Nat) (hi : i ≤ a.length) :
    val a = val (a.take i) + 2 ^ (32 * i) * val (a.drop i) := by
  have h := val_append (a.take i) (a.drop i)
  rw [List.take_append_drop] at h
  have hl : (a.take i).length = i := by simp; omega
  rw [hl] at h; exact h

/-- Two equal-length limb lists agreeing above position `i-1`, with a smaller limb there. -/
theorem val_lt_of_top_diff (x y : List Std.U32) (n i : Nat) (hx : x.length = n) (hy : y.length = n)
    (hi : i ≤ n) (hi0 : 0 < i) (hag : ∀ k, i ≤ k → k < n → lm x k = lm y k)
    (hlt : lm x (i - 1) < lm y (i - 1)) : val x < val y := by
  have hdrop : x.drop i = y.drop i := by
    apply List.ext_getElem
    · simp; omega
    · intro k h1 h2
      have hk : i + k < n := by simp at h1; omega
      have := hag (i + k) (by omega) hk
      rw [lm_of_lt _ _ (by omega), lm_of_lt _ _ (by omega)] at this
      simp
      exact UScalar.eq_of_val_eq this
  have hxs := val_split x i (by omega)
  have hys := val_split y i (by omega)
  have h1 := val_take_succ x (i - 1)
  have h2 := val_take_succ y (i - 1)
  rw [show i - 1 + 1 = i by omega] at h1 h2
  have h3 := val_take_lt_pow x (i - 1)
  have h4 : 2 ^ (32 * (i - 1)) * (lm x (i - 1) + 1) ≤ 2 ^ (32 * (i - 1)) * lm y (i - 1) :=
    Nat.mul_le_mul_left _ hlt
  rw [hxs, hys, hdrop]
  nlinarith [Nat.zero_le (2 ^ (32 * i) * val (y.drop i))]

theorem trimmed_prefix_ge (b : List Std.U32) (lb : Nat) (hl : lb ≤ b.length)
    (hne : 0 < lb → lm b (lb - 1) ≠ 0) (hpos : 0 < lb) : 2 ^ (32 * (lb - 1)) ≤ val (b.take lb) := by
  have hlen : (b.take lb).length = lb := by simp; omega
  have hT : Trimmed (b.take lb) := by
    intro hp
    rw [hlen] at hp ⊢
    rw [lm_take _ _ _ (by omega)]; exact hne hp
  have := trimmed_ge _ hT (by omega)
  rwa [hlen] at this

/-- Equal prefixes have equal values. -/
theorem val_eq_of_lm_eq (x y : List Std.U32) (hlen : x.length = y.length)
    (h : ∀ k, k < x.length → lm x k = lm y k) : val x = val y := by
  have : x = y := by
    apply List.ext_getElem hlen
    intro k h1 h2
    have := h k h1
    rw [lm_of_lt _ _ h1, lm_of_lt _ _ h2] at this
    exact UScalar.eq_of_val_eq this
  rw [this]

theorem lm_lt (a : List Std.U32) (i : Nat) : lm a i < 2 ^ 32 := by
  by_cases h : i < a.length
  · rw [lm_of_lt _ _ h]; have := (a[i]).hmax; scalar_tac
  · rw [lm_of_ge _ _ (by omega)]; norm_num

/-- One limb of a carry chain: `P * s = P * (s % 2^32) + 2^(32 k) * 2^32 * (s / 2^32)` for `P = 2^(32 k)`. -/
theorem word_split (k s : Nat) :
    2 ^ (32 * k) * s = 2 ^ (32 * k) * (s % 2 ^ 32) + 2 ^ (32 * (k + 1)) * (s / 2 ^ 32) := by
  have h := Nat.mod_add_div s (2 ^ 32)
  rw [show 32 * (k + 1) = 32 * k + 32 by ring, pow_add]
  conv_lhs => rw [← h]
  ring

@[simp] theorem deref_val (v : alloc.vec.Vec Std.U32) : (alloc.vec.Vec.deref v).val = v.val := by
  simp [alloc.vec.Vec.deref]

@[simp] theorem deref_length (v : alloc.vec.Vec Std.U32) : (alloc.vec.Vec.deref v).length = v.val.length := by
  simp [Slice.length]

/-- One limb of a borrow chain, borrow-out `0`. -/
theorem sub_step_nb (P ak y c vo ap bp t : Nat) (ht : t + y + c = ak + 2 ^ 32)
    (hak : ak < 2 ^ 32) (hge : 2 ^ 32 ≤ t) (h4 : vo + bp = ap + P * c) :
    (vo + P * (t % 2 ^ 32)) + (bp + P * y) = (ap + P * ak) + P * 2 ^ 32 * 0 := by
  have hm : t % 2 ^ 32 = t - 2 ^ 32 := by omega
  have e : P * (t - 2 ^ 32) + P * 2 ^ 32 + P * y + P * c = P * ak + P * 2 ^ 32 := by
    have : t - 2 ^ 32 + 2 ^ 32 + y + c = ak + 2 ^ 32 := by omega
    calc P * (t - 2 ^ 32) + P * 2 ^ 32 + P * y + P * c
        = P * (t - 2 ^ 32 + 2 ^ 32 + y + c) := by ring
      _ = P * (ak + 2 ^ 32) := by rw [this]
      _ = P * ak + P * 2 ^ 32 := by ring
  rw [hm]; nlinarith

/-- One limb of a borrow chain, borrow-out `1`. -/
theorem sub_step_b (P ak y c vo ap bp t : Nat) (ht : t + y + c = ak + 2 ^ 32)
    (hlt : t < 2 ^ 32) (h4 : vo + bp = ap + P * c) :
    (vo + P * (t % 2 ^ 32)) + (bp + P * y) = (ap + P * ak) + P * 2 ^ 32 * 1 := by
  have hm : t % 2 ^ 32 = t := Nat.mod_eq_of_lt hlt
  have e : P * t + P * y + P * c = P * ak + P * 2 ^ 32 := by
    calc P * t + P * y + P * c = P * (t + y + c) := by ring
      _ = P * (ak + 2 ^ 32) := by rw [ht]
      _ = P * ak + P * 2 ^ 32 := by ring
  rw [hm]; nlinarith

theorem val_eq_zero_iff_aux (l : List Std.U32) (h : val l = 0) : ∀ i (hi : i < l.length), (l[i]).val = 0 := by
  induction l with
  | nil => intro i hi; simp at hi
  | cons x xs ih =>
    intro i hi
    simp only [val_cons] at h
    have hx : x.val = 0 := by omega
    have hxs : val xs = 0 := by
      have : 2 ^ 32 * val xs = 0 := by omega
      simpa using this
    cases i with
    | zero => simpa using hx
    | succ i => simpa using ih hxs i (by simpa using hi)

/-- Above the value's bit width every limb is zero. -/
theorem lm_zero_of_val_lt (l : List Std.U32) (k j : Nat) (h : val l < 2 ^ (32 * k)) (hj : k ≤ j) :
    lm l j = 0 := by
  by_cases hjl : j < l.length
  · have hkl : k ≤ l.length := by omega
    have hs := val_split l k hkl
    have htk := val_take_of_lt l k h
    have hz : val (l.drop k) = 0 := by
      have hpos : 0 < 2 ^ (32 * k) := by positivity
      rw [htk] at hs
      have : 2 ^ (32 * k) * val (l.drop k) = 0 := by omega
      simpa using this
    have hjk : j - k < (l.drop k).length := by simp; omega
    have := val_eq_zero_iff_aux _ hz (j - k) hjk
    rw [lm_of_lt _ _ hjl]
    simpa [List.getElem_drop, show k + (j - k) = j by omega] using this
  · exact lm_of_ge _ _ (by omega)

theorem lm_set_ne (l : List Std.U32) (p q : Nat) (x : Std.U32) (h : q ≠ p) :
    lm (l.set p x) q = lm l q := by
  by_cases hq : q < l.length
  · have hq' : q < (l.set p x).length := by simpa using hq
    rw [lm_of_lt _ _ hq', lm_of_lt _ _ hq]
    simp [List.getElem_set_ne (Ne.symm h)]
  · have hq' : ¬ q < (l.set p x).length := by simpa using hq
    rw [lm_of_ge _ _ (by omega), lm_of_ge _ _ (by omega)]

theorem val_drop_succ (x : List Std.U32) (i : Nat) :
    val (x.drop i) = lm x i + 2 ^ 32 * val (x.drop (i + 1)) := by
  by_cases h : i < x.length
  · rw [List.drop_eq_getElem_cons h, val_cons, lm_of_lt _ _ h]
  · have h1 : x.drop i = [] := List.drop_of_length_le (by omega)
    have h2 : x.drop (i + 1) = [] := List.drop_of_length_le (by omega)
    rw [h1, h2, lm_of_ge _ _ (by omega)]; simp

/-- Right-shift word identity: the shifted limb is `xi / 2^s + (x1 % 2^s) * 2^(32 - s)`. -/
theorem shr_step (xi x1 W s : Nat) (hs : s < 32) :
    (xi + 2 ^ 32 * (x1 + 2 ^ 32 * W)) / 2 ^ s =
      (xi / 2 ^ s + (x1 % 2 ^ s) * 2 ^ (32 - s)) + 2 ^ 32 * ((x1 + 2 ^ 32 * W) / 2 ^ s) := by
  have hB : 2 ^ 32 = 2 ^ s * 2 ^ (32 - s) := by rw [← pow_add]; congr 1; omega
  generalize hd : 2 ^ s = d at *
  generalize he : 2 ^ (32 - s) = e at *
  have hdpos : 0 < d := by rw [← hd]; positivity
  rw [hB]
  have h1 : ∀ a W' : Nat, (a + d * e * W') / d = a / d + e * W' := by
    intro a W'
    rw [show d * e * W' = d * (e * W') by ring, Nat.add_mul_div_left _ _ hdpos]
  rw [h1, h1]
  have hx1 : x1 = d * (x1 / d) + x1 % d := (Nat.div_add_mod x1 d).symm
  have hmul : e * (x1 + d * e * W) = d * e * (x1 / d) + e * (x1 % d) + d * e * (e * W) := by
    conv_lhs => rw [hx1]
    ring
  rw [hmul]
  ring

theorem shl_t_val (xv s : Nat) (hs : s < 32) (hx : xv < 2 ^ 32) :
    (xv <<< s) % 2 ^ 64 = xv * 2 ^ s := by
  rw [Nat.shiftLeft_eq]
  apply Nat.mod_eq_of_lt
  calc xv * 2 ^ s < 2 ^ 32 * 2 ^ s := Nat.mul_lt_mul_of_pos_right hx (by positivity)
    _ ≤ 2 ^ 32 * 2 ^ 31 := Nat.mul_le_mul_left _ (Nat.pow_le_pow_right (by norm_num) (by omega))
    _ < 2 ^ 64 := by norm_num

theorem shl_lo_add (xv s c : Nat) (hs : s < 32) (hc : c < 2 ^ s) :
    xv * 2 ^ s % 2 ^ 32 + c < 2 ^ 32 := by
  have hB : 2 ^ 32 = 2 ^ s * 2 ^ (32 - s) := by rw [← pow_add]; congr 1; omega
  generalize hd : 2 ^ s = d at *
  generalize he : 2 ^ (32 - s) = e at *
  rw [hB, Nat.mul_comm xv d, Nat.mul_mod_mul_left]
  have hdpos : 0 < d := by rw [← hd]; positivity
  have hepos : 0 < e := by rw [← he]; positivity
  have : xv % e < e := Nat.mod_lt _ hepos
  nlinarith

theorem shl_hi_lt (xv s : Nat) (hs : s < 32) (hx : xv < 2 ^ 32) :
    xv * 2 ^ s / 2 ^ 32 < 2 ^ s := by
  have hB : 2 ^ 32 = 2 ^ s * 2 ^ (32 - s) := by rw [← pow_add]; congr 1; omega
  generalize hd : 2 ^ s = d at *
  generalize he : 2 ^ (32 - s) = e at *
  have hdpos : 0 < d := by rw [← hd]; positivity
  have hepos : 0 < e := by rw [← he]; positivity
  rw [hB, Nat.mul_comm xv d, Nat.mul_div_mul_left _ _ hdpos]
  rw [Nat.div_lt_iff_lt_mul hepos]
  rw [hB] at hx; linarith

theorem shr_limb_val (xi x1 s : Nat) (hs : s < 32) (hxi : xi < 2 ^ 32) (hx1 : x1 < 2 ^ 32) :
    xi / 2 ^ s + x1 * 2 ^ (32 - s) < 2 ^ 64 ∧
    (xi / 2 ^ s + x1 * 2 ^ (32 - s)) % 2 ^ 32 = xi / 2 ^ s + (x1 % 2 ^ s) * 2 ^ (32 - s) ∧
    xi / 2 ^ s + (x1 % 2 ^ s) * 2 ^ (32 - s) < 2 ^ 32 := by
  have hB : 2 ^ 32 = 2 ^ s * 2 ^ (32 - s) := by rw [← pow_add]; congr 1; omega
  have hB64 : 2 ^ 64 = 2 ^ 32 * 2 ^ 32 := by norm_num
  generalize hd : 2 ^ s = d at *
  generalize he : 2 ^ (32 - s) = e at *
  have hdpos : 0 < d := by rw [← hd]; positivity
  have hepos : 0 < e := by rw [← he]; positivity
  have h1 : xi / d < e := by
    rw [Nat.div_lt_iff_lt_mul hdpos]; rw [hB] at hxi; linarith
  have h2 : x1 % d < d := Nat.mod_lt _ hdpos
  have h3 : xi / d + (x1 % d) * e < d * e := by nlinarith
  have hx1' : x1 = d * (x1 / d) + x1 % d := (Nat.div_add_mod x1 d).symm
  have h4 : xi / d + x1 * e = (xi / d + (x1 % d) * e) + 2 ^ 32 * (x1 / d) := by
    rw [hB]; conv_lhs => rw [hx1']
    ring
  have h3' : xi / d + (x1 % d) * e < 2 ^ 32 := by rw [hB]; exact h3
  refine ⟨?_, ?_, h3'⟩
  · rw [h4, hB64]
    have hq : x1 / d + 1 ≤ 2 ^ 32 := lt_of_le_of_lt (Nat.div_le_self _ _) hx1
    nlinarith
  · rw [h4, Nat.add_mul_mod_self_left]
    exact Nat.mod_eq_of_lt h3'

theorem lm_replicate_zero (n j : Nat) : lm (List.replicate n (0#u32)) j = 0 := by
  by_cases h : j < n
  · rw [lm_of_lt _ _ (by simpa using h)]; simp
  · exact lm_of_ge _ _ (by simp; omega)

/-- A trimmed limb list whose value is below `2^(32 k)` has at most `k` limbs. -/
theorem len_le_of_trimmed (r : List Std.U32) (k : Nat) (hT : Trimmed r) (h : val r < 2 ^ (32 * k)) :
    r.length ≤ k := by
  by_cases hp : 0 < r.length
  · have := trimmed_ge r hT hp
    by_contra hk
    have h2 : 2 ^ (32 * k) ≤ 2 ^ (32 * (r.length - 1)) :=
      Nat.pow_le_pow_right (by norm_num) (by omega)
    omega
  · omega

theorem len_of_prod (r x y : List Std.U32) (hT : Trimmed r) (hv : val r = val x * val y) :
    r.length ≤ x.length + y.length := by
  apply len_le_of_trimmed r _ hT
  rw [hv, show 32 * (x.length + y.length) = 32 * x.length + 32 * y.length by ring, pow_add]
  exact Nat.mul_lt_mul'' (val_lt x) (val_lt y)

theorem trimmed_cons_tail (x : Std.U32) (xs : List Std.U32) (hT : Trimmed (x :: xs)) : Trimmed xs := by
  intro hp
  have := hT (by simp)
  simp only [List.length_cons, Nat.add_sub_cancel] at this
  have hl : lm (x :: xs) xs.length = lm xs (xs.length - 1) := by
    obtain ⟨k, hk⟩ : ∃ k, xs.length = k + 1 := ⟨xs.length - 1, by omega⟩
    rw [hk]
    simp [lm]
  rw [hl] at this
  exact this

/-- A trimmed list is determined by its value. -/
theorem trimmed_unique (x y : List Std.U32) (hx : Trimmed x) (hy : Trimmed y) (h : val x = val y) :
    x = y := by
  induction x generalizing y with
  | nil =>
    cases y with
    | nil => rfl
    | cons b ys =>
      exfalso
      have hz : val (b :: ys) = 0 := by simpa using h.symm
      have hne := hy (by simp)
      have := val_eq_zero_iff_aux _ hz (ys.length) (by simp)
      rw [lm_of_lt _ _ (by simp)] at hne
      simp at hne this
      exact hne (by simpa [List.getLast_eq_getElem] using this)
  | cons a xs ih =>
    cases y with
    | nil =>
      exfalso
      have hz : val (a :: xs) = 0 := by simpa using h
      have hne := hx (by simp)
      have := val_eq_zero_iff_aux _ hz (xs.length) (by simp)
      rw [lm_of_lt _ _ (by simp)] at hne
      simp at hne this
      exact hne (by simpa [List.getLast_eq_getElem] using this)
    | cons b ys =>
      simp only [val_cons] at h
      have ha := u32_lt a
      have hb := u32_lt b
      have hab : a.val = b.val := by omega
      have hxy : val xs = val ys := by omega
      have := ih ys (trimmed_cons_tail _ _ hx) (trimmed_cons_tail _ _ hy) hxy
      rw [this, UScalar.eq_of_val_eq hab]

end webfold_bigint
