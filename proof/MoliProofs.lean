import WebfoldMath
import MoliSpec

/-!
# Refinement of the moli-ported kernels

Each theorem states that the Aeneas extraction of a kernel in `proof/extract_algebra.rs`
computes exactly what `MoliSpec` specifies, for every input. Production calls the same
Rust functions (`src/html_extract.rs` includes the file), and `proof/regen.sh --check`
fails if the Rust and `WebfoldMath.lean` drift apart, so the specifications bind the
shipped code.
-/

open WebfoldModel WebfoldModel.Std Result
open webfold_math
open MoliSpec

namespace MoliProofs

/-! ## Robots exclusion -/

/-- The kernel's encoding of a verdict. -/
def verdictCode : RobotsVerdict → Std.U8
  | .rules => 0#u8
  | .allowAll => 1#u8
  | .disallowAll => 2#u8

/-- The outcome the kernel's `(outcome, status)` arguments denote. -/
def decodeOutcome (outcome : Std.U8) (status : Std.U32) : RobotsOutcome :=
  if outcome = 0#u8 then .response status.toNat
  else if outcome = 1#u8 then .unreachable
  else .redirectLimit

private theorem ge_lit (s : Std.U32) (k : Std.U32) : (s ≥ k) ↔ k.toNat ≤ s.toNat :=
  BitVec.le_def

private theorem le_lit (s : Std.U32) (k : Std.U32) : (s ≤ k) ↔ s.toNat ≤ k.toNat :=
  BitVec.le_def

/-- The verdict the specification gives a response with status `n`, as the kernel encodes it. -/
private theorem spec_response (n : Nat) :
    verdictCode (robotsVerdict (.response n)) =
      if 200 ≤ n ∧ n ≤ 299 then 0#u8 else if 400 ≤ n ∧ n ≤ 499 then 1#u8 else 2#u8 := by
  show verdictCode (if 200 ≤ n ∧ n ≤ 299 then RobotsVerdict.rules
      else if 400 ≤ n ∧ n ≤ 499 then RobotsVerdict.allowAll else RobotsVerdict.disallowAll) = _
  by_cases h1 : 200 ≤ n ∧ n ≤ 299
  · rw [if_pos h1, if_pos h1]; rfl
  · by_cases h2 : 400 ≤ n ∧ n ≤ 499
    · rw [if_neg h1, if_pos h2, if_neg h1, if_pos h2]; rfl
    · rw [if_neg h1, if_neg h2, if_neg h1, if_neg h2]; rfl

/-- Theorem R1: the extracted `robots_verdict` is the RFC 9309 specification, for every
    input. -/
theorem robots_verdict_refines (outcome : Std.U8) (status : Std.U32) :
    robots_verdict outcome status =
      ok (verdictCode (robotsVerdict (decodeOutcome outcome status))) := by
  unfold robots_verdict decodeOutcome
  by_cases h0 : outcome = 0#u8
  · have hne : (outcome != 0#u8) = false := by
      show (!decide (outcome = 0#u8)) = false
      rw [decide_eq_true h0]; rfl
    rw [if_pos h0, spec_response, hne, if_neg Bool.false_ne_true]
    have e200 : (200#u32 : Std.U32).toNat = 200 := rfl
    have e299 : (299#u32 : Std.U32).toNat = 299 := rfl
    have e400 : (400#u32 : Std.U32).toNat = 400 := rfl
    have e499 : (499#u32 : Std.U32).toNat = 499 := rfl
    by_cases a : 200 ≤ status.toNat
    · have ga : status ≥ 200#u32 := (ge_lit _ _).mpr (e200 ▸ a)
      rw [if_pos ga]
      by_cases b : status.toNat ≤ 299
      · rw [if_pos ((le_lit _ _).mpr (e299 ▸ b)), if_pos ⟨a, b⟩]
      · have nb : ¬ status ≤ 299#u32 := fun h => b (e299 ▸ (le_lit _ _).mp h)
        have n1 : ¬ (200 ≤ status.toNat ∧ status.toNat ≤ 299) := fun h => b h.2
        rw [if_neg nb, if_neg n1]
        by_cases c : 400 ≤ status.toNat
        · rw [if_pos ((ge_lit _ _).mpr (e400 ▸ c))]
          by_cases d : status.toNat ≤ 499
          · rw [if_pos ((le_lit _ _).mpr (e499 ▸ d)), if_pos ⟨c, d⟩]
          · have nd : ¬ status ≤ 499#u32 := fun h => d (e499 ▸ (le_lit _ _).mp h)
            rw [if_neg nd, if_neg (fun h => d h.2)]
        · have nc : ¬ status ≥ 400#u32 := fun h => c (e400 ▸ (ge_lit _ _).mp h)
          rw [if_neg nc, if_neg (fun h => c h.1)]
    · have na : ¬ status ≥ 200#u32 := fun h => a (e200 ▸ (ge_lit _ _).mp h)
      have n1 : ¬ (200 ≤ status.toNat ∧ status.toNat ≤ 299) := fun h => a h.1
      rw [if_neg na, if_neg n1]
      by_cases c : 400 ≤ status.toNat
      · rw [if_pos ((ge_lit _ _).mpr (e400 ▸ c))]
        by_cases d : status.toNat ≤ 499
        · rw [if_pos ((le_lit _ _).mpr (e499 ▸ d)), if_pos ⟨c, d⟩]
        · have nd : ¬ status ≤ 499#u32 := fun h => d (e499 ▸ (le_lit _ _).mp h)
          rw [if_neg nd, if_neg (fun h => d h.2)]
      · have nc : ¬ status ≥ 400#u32 := fun h => c (e400 ▸ (ge_lit _ _).mp h)
        rw [if_neg nc, if_neg (fun h => c h.1)]
  · have hne : (outcome != 0#u8) = true := by
      show (!decide (outcome = 0#u8)) = true
      rw [decide_eq_false h0]; rfl
    rw [if_neg h0, hne, if_pos rfl]
    by_cases h1 : outcome = 1#u8
    · rw [if_pos h1]; rfl
    · rw [if_neg h1]; rfl

/-- Theorem R2 (shipped behaviour): a fetch that ended without an answer is never
    allowed, whatever status value accompanies it. -/
theorem robots_kernel_unreachable_disallows (status : Std.U32) :
    robots_verdict 1#u8 status = ok 2#u8 := by
  rw [robots_verdict_refines]; rfl

/-- Theorem R3 (shipped behaviour): a server error never permits a fetch. -/
theorem robots_kernel_server_error_disallows (status : Std.U32) (h : 500 ≤ status.toNat) :
    robots_verdict 0#u8 status = ok 2#u8 := by
  rw [robots_verdict_refines]
  show ok (verdictCode (robotsVerdict (.response status.toNat))) = _
  rw [robots_server_error_disallows _ h]; rfl

/-! ### Reuse of a stored outcome -/

private theorem ok_bind {α β : Type} (x : α) (f : α → Result β) :
    (Result.ok x >>= f) = f x := rfl

private theorem mod_of_lt {a b : Nat} (h : a < b) : a % b = a := by
  cases a with
  | zero => rfl
  | succ a => exact if_neg (Nat.not_le_of_gt h)

/-- `n - s + s = n` when `s ≤ n`, proved without the `propext` the core lemma carries. -/
private theorem sub_add_cancel' : ∀ (n s : Nat), s ≤ n → n - s + s = n
  | n, 0, _ => rfl
  | 0, _ + 1, h => absurd h (Nat.not_succ_le_zero _)
  | n + 1, s + 1, h => by
      rw [Nat.succ_sub_succ, ← Nat.add_assoc, sub_add_cancel' n s (Nat.le_of_succ_le_succ h)]

/-- Cancelling a common left summand from `≤`, without the `propext` of the core lemma. -/
private theorem le_of_add_le_add_left' {a b c : Nat} (h : c + a ≤ c + b) : a ≤ b :=
  Arith.le_of_add_le_add_right c (by rw [Nat.add_comm a c, Nat.add_comm b c]; exact h)

/-- Cancelling a common left summand from `=`, without `propext`. -/
private theorem add_left_cancel' {n m k : Nat} (h : n + m = n + k) : m = k :=
  Nat.le_antisymm (le_of_add_le_add_left' (Nat.le_of_eq h))
    (le_of_add_le_add_left' (Nat.le_of_eq h.symm))

/-- `n + 1 ≠ 0`, without `propext`. -/
private theorem succ_ne_zero' (n : Nat) : n + 1 ≠ 0 := fun h => Nat.noConfusion h

/-- Associativity of multiplication, by induction, without `propext`. -/
private theorem mul_assoc' (a b c : Nat) : a * b * c = a * (b * c) := by
  induction c with
  | zero => rfl
  | succ c ih => rw [Nat.mul_succ, Nat.mul_succ, Nat.mul_add, ih]

/-- For `s ≤ n`: `n - s < t` exactly when `n < s + t`. -/
private theorem sub_lt_iff {n s t : Nat} (h : s ≤ n) : n - s < t ↔ n < s + t := by
  constructor
  · intro hlt
    have := Nat.add_lt_add_right hlt s
    rw [sub_add_cancel' n s h, Nat.add_comm t s] at this
    exact this
  · intro hlt
    have hsum : n - s + s < t + s := by
      rw [sub_add_cancel' n s h, Nat.add_comm t s]
      exact hlt
    exact Nat.lt_of_add_lt_add_right hsum

/-- Theorem R4: the extracted `robots_entry_reusable` decides exactly the specification's
    reuse rule, for every input. -/
theorem robots_entry_reusable_refines (stored now ttl : Std.U64) :
    robots_entry_reusable stored now ttl =
      ok (decide (robotsReusable stored.toNat now.toNat ttl.toNat)) := by
  unfold robots_entry_reusable
  by_cases h : stored.toNat ≤ now.toNat
  · have hge : now ≥ stored := BitVec.le_def.mpr h
    have hsub : now - stored = ok (BitVec.ofNat 64 (now.toNat - stored.toNat)) := by
      show Std.checkedSub _ _ = _
      unfold Std.checkedSub
      rw [if_pos h]
    rw [if_pos hge, hsub, ok_bind]
    have hval : (BitVec.ofNat 64 (now.toNat - stored.toNat)).toNat = now.toNat - stored.toNat :=
      mod_of_lt (Nat.lt_of_le_of_lt (Nat.sub_le _ _) now.isLt)
    by_cases q : now.toNat - stored.toNat < ttl.toNat
    · have hb : BitVec.ofNat 64 (now.toNat - stored.toNat) < ttl :=
        BitVec.lt_def.mpr (by rw [hval]; exact q)
      rw [decide_eq_true hb, decide_eq_true ⟨h, (sub_lt_iff h).mp q⟩]
    · have hb : ¬ BitVec.ofNat 64 (now.toNat - stored.toNat) < ttl :=
        fun hb => q (by have hl := BitVec.lt_def.mp hb; rw [hval] at hl; exact hl)
      rw [decide_eq_false hb, decide_eq_false (fun r => q ((sub_lt_iff h).mpr r.2))]
  · have hng : ¬ now ≥ stored := fun hg => h (BitVec.le_def.mp hg)
    rw [if_neg hng, decide_eq_false (fun r => h r.1)]

/-- Theorem R5 (shipped behaviour): no stored robots outcome is reused once its
    lifetime has passed. -/
theorem robots_kernel_never_reused_past_ttl (stored now ttl : Std.U64)
    (h : stored.toNat + ttl.toNat ≤ now.toNat) :
    robots_entry_reusable stored now ttl = ok false := by
  rw [robots_entry_reusable_refines,
    decide_eq_false (robots_never_reused_past_ttl _ _ _ h)]


/-! ## Calendar arithmetic (`src/http_cache/date.rs`)

`BitVec.toNat_ofNat` and `BitVec.ofNat_toNat` carry `propext`, so the words are unfolded
directly: the natural number of `BitVec.ofNat w n` is `n % 2^w` by definition. -/

private theorem ofNat_toNat_def (w n : Nat) : (BitVec.ofNat w n).toNat = n % 2 ^ w := rfl

private theorem ofNat_lit (w n : Nat) (h : n < 2 ^ w) : (BitVec.ofNat w n).toNat = n :=
  (ofNat_toNat_def w n).trans (mod_of_lt h)

private theorem ofNat_eq_iff {w a b : Nat} (ha : a < 2 ^ w) (hb : b < 2 ^ w) :
    BitVec.ofNat w a = BitVec.ofNat w b ↔ a = b := by
  constructor
  · intro h
    have e := congrArg BitVec.toNat h
    rw [ofNat_lit w a ha, ofNat_lit w b hb] at e
    exact e
  · intro h
    rw [h]

/-- Unsigned words of a width compare as their naturals. -/
private theorem bv_lt_iff {w : Nat} (x y : BitVec w) : x < y ↔ x.toNat < y.toNat :=
  BitVec.lt_def

private theorem bv_le_iff {w : Nat} (x y : BitVec w) : x ≤ y ↔ x.toNat ≤ y.toNat :=
  BitVec.le_def

/-- A `bool` produced by `!=` on words is the negation of equality. -/
private theorem bne_true_iff {α : Type} [DecidableEq α] (x y : α) : (x != y) = true ↔ ¬ x = y := by
  constructor
  · intro e h
    subst h
    have hd : decide (x = x) = true := decide_eq_true rfl
    have e' : (!decide (x = x)) = true := e
    rw [hd] at e'
    exact absurd e' (by decide)
  · intro h
    have hd : decide (x = y) = false := decide_eq_false h
    show (!decide (x = y)) = true
    rw [hd]
    rfl

/-- Checked operations on literal operands whose result is in range, as the kernels use
    them: the literal's natural number is read by `ofNat_lit`. -/
private theorem rem_lit {w k : Nat} (a : BitVec w) (hk : 0 < k) (hk2 : k < 2 ^ w) :
    (a % BitVec.ofNat w k : Result (BitVec w)) = ok (BitVec.ofNat w (a.toNat % k)) := by
  show checkedRem a (BitVec.ofNat w k) = _
  unfold checkedRem
  rw [ofNat_lit w k hk2, if_neg (Nat.ne_of_gt hk)]

private theorem div_lit {w k : Nat} (a : BitVec w) (hk : 0 < k) (hk2 : k < 2 ^ w) :
    (a / BitVec.ofNat w k : Result (BitVec w)) = ok (BitVec.ofNat w (a.toNat / k)) := by
  show checkedDiv a (BitVec.ofNat w k) = _
  unfold checkedDiv
  rw [ofNat_lit w k hk2, if_neg (Nat.ne_of_gt hk)]

private theorem mul_lit {w k : Nat} (a : BitVec w) (hk2 : k < 2 ^ w)
    (h : a.toNat * k < 2 ^ w) :
    (a * BitVec.ofNat w k : Result (BitVec w)) = ok (BitVec.ofNat w (a.toNat * k)) := by
  show checkedMul a (BitVec.ofNat w k) = _
  unfold checkedMul
  rw [ofNat_lit w k hk2, if_pos h]

private theorem sub_lit {w k : Nat} (a : BitVec w) (h : k ≤ a.toNat) :
    (a - BitVec.ofNat w k : Result (BitVec w)) = ok (BitVec.ofNat w (a.toNat - k)) := by
  show checkedSub a (BitVec.ofNat w k) = _
  unfold checkedSub
  rw [ofNat_lit w k ?_]
  · rw [if_pos h]
  · exact Nat.lt_of_le_of_lt h a.isLt

private theorem add_lit {w k : Nat} (a : BitVec w) (h : a.toNat + k < 2 ^ w) :
    (a + BitVec.ofNat w k : Result (BitVec w)) = ok (BitVec.ofNat w (a.toNat + k)) := by
  show checkedAdd a (BitVec.ofNat w k) = _
  unfold checkedAdd
  rw [ofNat_lit w k ?_]
  · rw [if_pos h]
  · exact Nat.lt_of_le_of_lt (Nat.le_add_left k a.toNat) h

private theorem add_ok {w : Nat} (a b : BitVec w) (h : a.toNat + b.toNat < 2 ^ w) :
    (a + b : Result (BitVec w)) = ok (BitVec.ofNat w (a.toNat + b.toNat)) := by
  show checkedAdd a b = _
  unfold checkedAdd
  rw [if_pos h]

private theorem sub_ok {w : Nat} (a b : BitVec w) (h : b.toNat ≤ a.toNat) :
    (a - b : Result (BitVec w)) = ok (BitVec.ofNat w (a.toNat - b.toNat)) := by
  show checkedSub a b = _
  unfold checkedSub
  rw [if_pos h]

private theorem mul_ok {w : Nat} (a b : BitVec w) (h : a.toNat * b.toNat < 2 ^ w) :
    (a * b : Result (BitVec w)) = ok (BitVec.ofNat w (a.toNat * b.toNat)) := by
  show checkedMul a b = _
  unfold checkedMul
  rw [if_pos h]

private theorem nat_beq_zero_of_eq {n : Nat} (h : n = 0) : (n == 0) = true := by
  subst h; rfl

private theorem nat_beq_zero_of_ne {n : Nat} (h : n ≠ 0) : (n == 0) = false := by
  cases n with
  | zero => exact absurd rfl h
  | succ k => rfl

private theorem nat_bne_zero_of_ne {n : Nat} (h : n ≠ 0) : (n != 0) = true := by
  cases n with
  | zero => exact absurd rfl h
  | succ k => rfl

private theorem nat_bne_zero_of_eq {n : Nat} (h : n = 0) : (n != 0) = false := by
  subst h; rfl

/-- Rust `is_leap_year` decides the Gregorian rule for every year. -/
theorem is_leap_year_refines (y : Std.U32) : is_leap_year y = ok (isLeapYear y.toNat) := by
  have lt4 : y.toNat % 4 < 2 ^ 32 := Nat.lt_of_lt_of_le (Nat.mod_lt _ (by decide)) (by decide)
  have lt100 : y.toNat % 100 < 2 ^ 32 :=
    Nat.lt_of_lt_of_le (Nat.mod_lt _ (by decide)) (by decide)
  have lt400 : y.toNat % 400 < 2 ^ 32 :=
    Nat.lt_of_lt_of_le (Nat.mod_lt _ (by decide)) (by decide)
  unfold is_leap_year
  rw [rem_lit y (by decide) (by decide), ok_bind]
  try dsimp only
  by_cases h4 : y.toNat % 4 = 0
  · rw [if_pos ((ofNat_eq_iff lt4 (by decide)).mpr h4)]
    rw [rem_lit y (by decide) (by decide), ok_bind]
    try dsimp only
    by_cases h100 : y.toNat % 100 = 0
    · rw [if_neg (fun e => (bne_true_iff _ _).mp e ((ofNat_eq_iff lt100 (by decide)).mpr h100))]
      rw [rem_lit y (by decide) (by decide), ok_bind]
      try dsimp only
      by_cases h400 : y.toNat % 400 = 0
      · have e1 : decide (BitVec.ofNat 32 (y.toNat % 400) = 0#u32) = true :=
          decide_eq_true ((ofNat_eq_iff lt400 (by decide)).mpr h400)
        rw [e1]
        unfold isLeapYear
        rw [h4, h100, h400]
        rfl
      · have e1 : decide (BitVec.ofNat 32 (y.toNat % 400) = 0#u32) = false :=
          decide_eq_false (fun e => h400 ((ofNat_eq_iff lt400 (by decide)).mp e))
        rw [e1]
        unfold isLeapYear
        rw [h4, h100, nat_beq_zero_of_ne h400]
        rfl
    · rw [if_pos (((bne_true_iff _ _).mpr fun e =>
        h100 ((ofNat_eq_iff lt100 (by decide)).mp e)))]
      unfold isLeapYear
      rw [h4, nat_bne_zero_of_ne h100]
      rfl
  · rw [if_neg (fun e => h4 ((ofNat_eq_iff lt4 (by decide)).mp e))]
    rw [rem_lit y (by decide) (by decide), ok_bind]
    try dsimp only
    by_cases h400 : y.toNat % 400 = 0
    · have e1 : decide (BitVec.ofNat 32 (y.toNat % 400) = 0#u32) = true :=
        decide_eq_true ((ofNat_eq_iff lt400 (by decide)).mpr h400)
      rw [e1]
      unfold isLeapYear
      rw [nat_beq_zero_of_ne h4, h400]
      rfl
    · have e1 : decide (BitVec.ofNat 32 (y.toNat % 400) = 0#u32) = false :=
        decide_eq_false (fun e => h400 ((ofNat_eq_iff lt400 (by decide)).mp e))
      rw [e1]
      unfold isLeapYear
      rw [nat_beq_zero_of_ne h4, nat_beq_zero_of_ne h400]
      rfl


/-- A word whose natural number is `k` is the literal `k`. -/
private theorem bv_eq_of {w k : Nat} (x : BitVec w) (hk : k < 2 ^ w) (h : x.toNat = k) :
    x = BitVec.ofNat w k :=
  BitVec.eq_of_toNat_eq (by rw [ofNat_lit w k hk, h])

private theorem bv_ne_of {w k : Nat} (x : BitVec w) (hk : k < 2 ^ w) (h : x.toNat ≠ k) :
    ¬ x = BitVec.ofNat w k :=
  fun e => h (by rw [e, ofNat_lit w k hk])

/-- Every month number from 1 to 12 is one of the twelve literals. -/
private theorem month_cases (n : Nat) (h1 : 1 ≤ n) (h2 : n ≤ 12) :
    n = 1 ∨ n = 2 ∨ n = 3 ∨ n = 4 ∨ n = 5 ∨ n = 6 ∨ n = 7 ∨ n = 8 ∨ n = 9 ∨ n = 10 ∨
      n = 11 ∨ n = 12 :=
  (by decide : ∀ n, n < 13 → 1 ≤ n → n = 1 ∨ n = 2 ∨ n = 3 ∨ n = 4 ∨ n = 5 ∨ n = 6 ∨
      n = 7 ∨ n = 8 ∨ n = 9 ∨ n = 10 ∨ n = 11 ∨ n = 12) n (Nat.lt_succ_of_le h2) h1

/-- A month number outside 1 to 12 has no length. -/
private theorem monthLength_out (y : Nat) : ∀ n, n = 0 ∨ 12 < n → monthLength y n = 0
  | 0, _ => rfl
  | 1, h => absurd h (by decide)
  | 2, h => absurd h (by decide)
  | 3, h => absurd h (by decide)
  | 4, h => absurd h (by decide)
  | 5, h => absurd h (by decide)
  | 6, h => absurd h (by decide)
  | 7, h => absurd h (by decide)
  | 8, h => absurd h (by decide)
  | 9, h => absurd h (by decide)
  | 10, h => absurd h (by decide)
  | 11, h => absurd h (by decide)
  | 12, h => absurd h (by decide)
  | _ + 13, _ => rfl

private theorem range_contra (n : Nat) (h1 : 1 ≤ n) (h2 : n ≤ 12) (hout : n = 0 ∨ 12 < n) :
    False := by
  rcases hout with h | h
  · rw [h] at h1
    exact absurd h1 (by decide)
  · exact absurd h2 (Nat.not_le_of_gt h)

/-- Rust `days_in_month` is the Gregorian month length, and 0 for a month that names none. -/
theorem days_in_month_refines (y m : Std.U32) :
    days_in_month y m = ok (BitVec.ofNat 32 (monthLength y.toNat m.toNat)) := by
  by_cases hin : 1 ≤ m.toNat ∧ m.toNat ≤ 12
  · rcases month_cases m.toNat hin.1 hin.2 with e | e | e | e | e | e | e | e | e | e | e | e
    · obtain rfl : m = 1#u32 := bv_eq_of m (by decide) e
      unfold days_in_month
      rfl
    · obtain rfl : m = 2#u32 := bv_eq_of m (by decide) e
      unfold days_in_month
      show (do let b ← is_leap_year y; if b then ok 29#u32 else ok 28#u32) =
        ok (BitVec.ofNat 32 (if isLeapYear y.toNat then 29 else 28))
      rw [is_leap_year_refines, ok_bind]
      by_cases hl : isLeapYear y.toNat = true
      · rw [if_pos hl, if_pos hl]
      · rw [if_neg hl, if_neg hl]
    · obtain rfl : m = 3#u32 := bv_eq_of m (by decide) e
      unfold days_in_month
      rfl
    · obtain rfl : m = 4#u32 := bv_eq_of m (by decide) e
      unfold days_in_month
      rfl
    · obtain rfl : m = 5#u32 := bv_eq_of m (by decide) e
      unfold days_in_month
      rfl
    · obtain rfl : m = 6#u32 := bv_eq_of m (by decide) e
      unfold days_in_month
      rfl
    · obtain rfl : m = 7#u32 := bv_eq_of m (by decide) e
      unfold days_in_month
      rfl
    · obtain rfl : m = 8#u32 := bv_eq_of m (by decide) e
      unfold days_in_month
      rfl
    · obtain rfl : m = 9#u32 := bv_eq_of m (by decide) e
      unfold days_in_month
      rfl
    · obtain rfl : m = 10#u32 := bv_eq_of m (by decide) e
      unfold days_in_month
      rfl
    · obtain rfl : m = 11#u32 := bv_eq_of m (by decide) e
      unfold days_in_month
      rfl
    · obtain rfl : m = 12#u32 := bv_eq_of m (by decide) e
      unfold days_in_month
      rfl
  · have hout : m.toNat = 0 ∨ 12 < m.toNat := by
      by_cases h0 : m.toNat = 0
      · exact Or.inl h0
      · exact Or.inr (Nat.lt_of_not_le (fun h12 => hin ⟨Nat.pos_of_ne_zero h0, h12⟩))
    rw [monthLength_out y.toNat m.toNat hout]
    unfold days_in_month
    repeat' split
    all_goals first
      | rfl
      | (rename_i h; subst h; exact absurd hout (by decide))
      | (rename_i h1 h2; exact (range_contra m.toNat ((bv_le_iff _ _).mp h1)
          ((bv_le_iff _ _).mp h2) hout).elim)

/-! ### Days before a month: closed forms, with the leap-year digit from February on. -/

private theorem dbm_1 (y : Nat) : daysBeforeMonth y 1 = 0 := rfl

private theorem dbm_2 (y : Nat) : daysBeforeMonth y 2 = 31 := rfl

private theorem dbm_3 (y : Nat) :
    daysBeforeMonth y 3 = if isLeapYear y then 60 else 59 := by
  have e : daysBeforeMonth y 3 = 0 + monthLength y 1 + monthLength y 2 := rfl
  have ml2 : monthLength y 2 = if isLeapYear y then 29 else 28 := rfl
  rw [e, ml2]
  cases isLeapYear y <;> rfl

private theorem dbm_4 (y : Nat) :
    daysBeforeMonth y 4 = if isLeapYear y then 91 else 90 := by
  have e : daysBeforeMonth y 4 = 0 + monthLength y 1 + monthLength y 2 + monthLength y 3 := rfl
  have ml2 : monthLength y 2 = if isLeapYear y then 29 else 28 := rfl
  rw [e, ml2]
  cases isLeapYear y <;> rfl

private theorem dbm_5 (y : Nat) :
    daysBeforeMonth y 5 = if isLeapYear y then 121 else 120 := by
  have e : daysBeforeMonth y 5 = 0 + monthLength y 1 + monthLength y 2 + monthLength y 3 + monthLength y 4 := rfl
  have ml2 : monthLength y 2 = if isLeapYear y then 29 else 28 := rfl
  rw [e, ml2]
  cases isLeapYear y <;> rfl

private theorem dbm_6 (y : Nat) :
    daysBeforeMonth y 6 = if isLeapYear y then 152 else 151 := by
  have e : daysBeforeMonth y 6 = 0 + monthLength y 1 + monthLength y 2 + monthLength y 3 + monthLength y 4 + monthLength y 5 := rfl
  have ml2 : monthLength y 2 = if isLeapYear y then 29 else 28 := rfl
  rw [e, ml2]
  cases isLeapYear y <;> rfl

private theorem dbm_7 (y : Nat) :
    daysBeforeMonth y 7 = if isLeapYear y then 182 else 181 := by
  have e : daysBeforeMonth y 7 = 0 + monthLength y 1 + monthLength y 2 + monthLength y 3 + monthLength y 4 + monthLength y 5 + monthLength y 6 := rfl
  have ml2 : monthLength y 2 = if isLeapYear y then 29 else 28 := rfl
  rw [e, ml2]
  cases isLeapYear y <;> rfl

private theorem dbm_8 (y : Nat) :
    daysBeforeMonth y 8 = if isLeapYear y then 213 else 212 := by
  have e : daysBeforeMonth y 8 = 0 + monthLength y 1 + monthLength y 2 + monthLength y 3 + monthLength y 4 + monthLength y 5 + monthLength y 6 + monthLength y 7 := rfl
  have ml2 : monthLength y 2 = if isLeapYear y then 29 else 28 := rfl
  rw [e, ml2]
  cases isLeapYear y <;> rfl

private theorem dbm_9 (y : Nat) :
    daysBeforeMonth y 9 = if isLeapYear y then 244 else 243 := by
  have e : daysBeforeMonth y 9 = 0 + monthLength y 1 + monthLength y 2 + monthLength y 3 + monthLength y 4 + monthLength y 5 + monthLength y 6 + monthLength y 7 + monthLength y 8 := rfl
  have ml2 : monthLength y 2 = if isLeapYear y then 29 else 28 := rfl
  rw [e, ml2]
  cases isLeapYear y <;> rfl

private theorem dbm_10 (y : Nat) :
    daysBeforeMonth y 10 = if isLeapYear y then 274 else 273 := by
  have e : daysBeforeMonth y 10 = 0 + monthLength y 1 + monthLength y 2 + monthLength y 3 + monthLength y 4 + monthLength y 5 + monthLength y 6 + monthLength y 7 + monthLength y 8 + monthLength y 9 := rfl
  have ml2 : monthLength y 2 = if isLeapYear y then 29 else 28 := rfl
  rw [e, ml2]
  cases isLeapYear y <;> rfl

private theorem dbm_11 (y : Nat) :
    daysBeforeMonth y 11 = if isLeapYear y then 305 else 304 := by
  have e : daysBeforeMonth y 11 = 0 + monthLength y 1 + monthLength y 2 + monthLength y 3 + monthLength y 4 + monthLength y 5 + monthLength y 6 + monthLength y 7 + monthLength y 8 + monthLength y 9 + monthLength y 10 := rfl
  have ml2 : monthLength y 2 = if isLeapYear y then 29 else 28 := rfl
  rw [e, ml2]
  cases isLeapYear y <;> rfl

private theorem dbm_12 (y : Nat) :
    daysBeforeMonth y 12 = if isLeapYear y then 335 else 334 := by
  have e : daysBeforeMonth y 12 = 0 + monthLength y 1 + monthLength y 2 + monthLength y 3 + monthLength y 4 + monthLength y 5 + monthLength y 6 + monthLength y 7 + monthLength y 8 + monthLength y 9 + monthLength y 10 + monthLength y 11 := rfl
  have ml2 : monthLength y 2 = if isLeapYear y then 29 else 28 := rfl
  rw [e, ml2]
  cases isLeapYear y <;> rfl

/-- Rust `days_before_month` is the sum of the earlier month lengths, for a real month. -/
theorem days_before_month_refines (y m : Std.U32) (h1 : 1 ≤ m.toNat) (h2 : m.toNat ≤ 12) :
    days_before_month y m = ok (BitVec.ofNat 32 (daysBeforeMonth y.toNat m.toNat)) := by
  rcases month_cases m.toNat h1 h2 with e | e | e | e | e | e | e | e | e | e | e | e
  · obtain rfl : m = 1#u32 := bv_eq_of m (by decide) e
    unfold days_before_month
    rw [is_leap_year_refines, ok_bind, ofNat_lit 32 1 (by decide)]
    by_cases hl : isLeapYear y.toNat = true
    · rw [if_pos hl, ok_bind, dbm_1]
      rfl
    · rw [if_neg hl, ok_bind, dbm_1]
      rfl
  · obtain rfl : m = 2#u32 := bv_eq_of m (by decide) e
    unfold days_before_month
    rw [is_leap_year_refines, ok_bind, ofNat_lit 32 2 (by decide)]
    by_cases hl : isLeapYear y.toNat = true
    · rw [if_pos hl, ok_bind, dbm_2]
      rfl
    · rw [if_neg hl, ok_bind, dbm_2]
      rfl
  · obtain rfl : m = 3#u32 := bv_eq_of m (by decide) e
    unfold days_before_month
    rw [is_leap_year_refines, ok_bind, ofNat_lit 32 3 (by decide)]
    by_cases hl : isLeapYear y.toNat = true
    · rw [if_pos hl, ok_bind, dbm_3, if_pos hl]
      rfl
    · rw [if_neg hl, ok_bind, dbm_3, if_neg hl]
      rfl
  · obtain rfl : m = 4#u32 := bv_eq_of m (by decide) e
    unfold days_before_month
    rw [is_leap_year_refines, ok_bind, ofNat_lit 32 4 (by decide)]
    by_cases hl : isLeapYear y.toNat = true
    · rw [if_pos hl, ok_bind, dbm_4, if_pos hl]
      rfl
    · rw [if_neg hl, ok_bind, dbm_4, if_neg hl]
      rfl
  · obtain rfl : m = 5#u32 := bv_eq_of m (by decide) e
    unfold days_before_month
    rw [is_leap_year_refines, ok_bind, ofNat_lit 32 5 (by decide)]
    by_cases hl : isLeapYear y.toNat = true
    · rw [if_pos hl, ok_bind, dbm_5, if_pos hl]
      rfl
    · rw [if_neg hl, ok_bind, dbm_5, if_neg hl]
      rfl
  · obtain rfl : m = 6#u32 := bv_eq_of m (by decide) e
    unfold days_before_month
    rw [is_leap_year_refines, ok_bind, ofNat_lit 32 6 (by decide)]
    by_cases hl : isLeapYear y.toNat = true
    · rw [if_pos hl, ok_bind, dbm_6, if_pos hl]
      rfl
    · rw [if_neg hl, ok_bind, dbm_6, if_neg hl]
      rfl
  · obtain rfl : m = 7#u32 := bv_eq_of m (by decide) e
    unfold days_before_month
    rw [is_leap_year_refines, ok_bind, ofNat_lit 32 7 (by decide)]
    by_cases hl : isLeapYear y.toNat = true
    · rw [if_pos hl, ok_bind, dbm_7, if_pos hl]
      rfl
    · rw [if_neg hl, ok_bind, dbm_7, if_neg hl]
      rfl
  · obtain rfl : m = 8#u32 := bv_eq_of m (by decide) e
    unfold days_before_month
    rw [is_leap_year_refines, ok_bind, ofNat_lit 32 8 (by decide)]
    by_cases hl : isLeapYear y.toNat = true
    · rw [if_pos hl, ok_bind, dbm_8, if_pos hl]
      rfl
    · rw [if_neg hl, ok_bind, dbm_8, if_neg hl]
      rfl
  · obtain rfl : m = 9#u32 := bv_eq_of m (by decide) e
    unfold days_before_month
    rw [is_leap_year_refines, ok_bind, ofNat_lit 32 9 (by decide)]
    by_cases hl : isLeapYear y.toNat = true
    · rw [if_pos hl, ok_bind, dbm_9, if_pos hl]
      rfl
    · rw [if_neg hl, ok_bind, dbm_9, if_neg hl]
      rfl
  · obtain rfl : m = 10#u32 := bv_eq_of m (by decide) e
    unfold days_before_month
    rw [is_leap_year_refines, ok_bind, ofNat_lit 32 10 (by decide)]
    by_cases hl : isLeapYear y.toNat = true
    · rw [if_pos hl, ok_bind, dbm_10, if_pos hl]
      rfl
    · rw [if_neg hl, ok_bind, dbm_10, if_neg hl]
      rfl
  · obtain rfl : m = 11#u32 := bv_eq_of m (by decide) e
    unfold days_before_month
    rw [is_leap_year_refines, ok_bind, ofNat_lit 32 11 (by decide)]
    by_cases hl : isLeapYear y.toNat = true
    · rw [if_pos hl, ok_bind, dbm_11, if_pos hl]
      rfl
    · rw [if_neg hl, ok_bind, dbm_11, if_neg hl]
      rfl
  · obtain rfl : m = 12#u32 := bv_eq_of m (by decide) e
    unfold days_before_month
    rw [is_leap_year_refines, ok_bind, ofNat_lit 32 12 (by decide)]
    by_cases hl : isLeapYear y.toNat = true
    · rw [if_pos hl, ok_bind, dbm_12, if_pos hl]
      rfl
    · rw [if_neg hl, ok_bind, dbm_12, if_neg hl]
      rfl

/-! ### Division facts for the closed-form day count (propext-free) -/

/-- Division is unique: `k * a + b = n` with `b < k` names `n / k = a` and `n % k = b`. -/
private theorem div_unique {k a b n : Nat} (hk : 0 < k) (h : k * a + b = n) (hb : b < k) :
    n / k = a ∧ n % k = b := by
  have e := Arith.div_add_mod n k hk
  have hr := Nat.mod_lt n hk
  have heq : k * (n / k) + n % k = k * a + b := by rw [e, h]
  have hx : n / k = a := by
    cases Nat.lt_trichotomy (n / k) a with
    | inl hlt =>
        have h1 : k * (n / k + 1) ≤ k * a := Nat.mul_le_mul_left k hlt
        rw [Nat.mul_add, Nat.mul_one] at h1
        have h3 : k * a ≤ k * (n / k) + n % k := by
          rw [heq]; exact Nat.le_add_right _ _
        exact absurd (le_of_add_le_add_left' (Nat.le_trans h1 h3)) (Nat.not_le_of_gt hr)
    | inr hge =>
        cases hge with
        | inl heq' => exact heq'
        | inr hlt =>
            have h1 : k * (a + 1) ≤ k * (n / k) := Nat.mul_le_mul_left k hlt
            rw [Nat.mul_add, Nat.mul_one] at h1
            have h3 : k * (n / k) ≤ k * a + b := by
              rw [← heq]; exact Nat.le_add_right _ _
            exact absurd (le_of_add_le_add_left' (Nat.le_trans h1 h3)) (Nat.not_le_of_gt hb)
  refine ⟨hx, ?_⟩
  rw [hx] at heq
  exact add_left_cancel' heq

/-- `(p+1)/k` is `p/k`, plus one exactly when `k` divides `p+1`. -/
private theorem div_succ_step {k p : Nat} (hk : 0 < k) :
    (p + 1) / k = p / k + (if (p + 1) % k = 0 then 1 else 0) := by
  have e := Arith.div_add_mod p k hk
  have hr := Nat.mod_lt p hk
  by_cases hsmall : p % k + 1 < k
  · have hu := div_unique (a := p / k) (b := p % k + 1) hk
      (by rw [← Nat.add_assoc, e]) hsmall
    rw [hu.1, if_neg (by rw [hu.2]; exact succ_ne_zero' _), Nat.add_zero]
  · have hk1 : p % k + 1 = k :=
      Nat.le_antisymm (Nat.succ_le_of_lt hr) (Nat.le_of_not_lt hsmall)
    have hsum : k * (p / k + 1) + 0 = p + 1 := by
      rw [Nat.add_zero, Nat.mul_add, Nat.mul_one]
      calc k * (p / k) + k = k * (p / k) + (p % k + 1) := congrArg (fun z => k * (p / k) + z) hk1.symm
        _ = p + 1 := by rw [← Nat.add_assoc, e]
    have hu := div_unique hk hsum hk
    rw [hu.1, if_pos hu.2]

/-- A divisor of a modulus divides the number: `y % (k*j) = 0` gives `y % k = 0`. -/
private theorem mod_of_mul_zero {k j y : Nat} (hk : 0 < k) (hj : 0 < j)
    (h : y % (k * j) = 0) : y % k = 0 := by
  have e := Arith.div_add_mod y (k * j) (Nat.mul_pos hk hj)
  rw [h, Nat.add_zero] at e
  have e2 : k * (j * (y / (k * j))) + 0 = y := by
    rw [Nat.add_zero, ← mul_assoc']; exact e
  exact (div_unique hk e2 hk).2

/-- The Gregorian leap-year digit balances the 100- and 400-year corrections: the
    leap count over `y` and the divisibility steps of `y` agree. -/
private theorem leap_digit_identity (y : Nat) :
    (if isLeapYear y then 1 else 0) + (if y % 100 = 0 then 1 else 0) =
      (if y % 4 = 0 then 1 else 0) + (if y % 400 = 0 then 1 else 0) := by
  by_cases h4 : y % 4 = 0 <;> by_cases h100 : y % 100 = 0 <;> by_cases h400 : y % 400 = 0
  · have hL : isLeapYear y = true := by
      unfold isLeapYear
      rw [nat_beq_zero_of_eq h4, nat_bne_zero_of_eq h100, nat_beq_zero_of_eq h400]
      rfl
    rw [hL, if_pos rfl, if_pos h100, if_pos h4, if_pos h400]
  · have hL : isLeapYear y = false := by
      unfold isLeapYear
      rw [nat_beq_zero_of_eq h4, nat_bne_zero_of_eq h100, nat_beq_zero_of_ne h400]
      rfl
    rw [hL, if_neg Bool.false_ne_true, if_pos h100, if_pos h4, if_neg h400]
  · exact absurd (mod_of_mul_zero (k := 100) (j := 4) (by decide) (by decide) h400) h100
  · have hL : isLeapYear y = true := by
      unfold isLeapYear
      rw [nat_beq_zero_of_eq h4, nat_bne_zero_of_ne h100]
      rfl
    rw [hL, if_pos rfl, if_neg h100, if_pos h4, if_neg h400]
  · exact absurd (mod_of_mul_zero (k := 4) (j := 100) (by decide) (by decide) h400) h4
  · exact absurd (mod_of_mul_zero (k := 4) (j := 25) (by decide) (by decide) h100) h4
  · exact absurd (mod_of_mul_zero (k := 4) (j := 100) (by decide) (by decide) h400) h4
  · have hL : isLeapYear y = false := by
      unfold isLeapYear
      rw [nat_beq_zero_of_ne h4, nat_beq_zero_of_ne h400]
      rfl
    rw [hL, if_neg Bool.false_ne_true, if_neg h100, if_neg h4, if_neg h400]

/-- A quotient is no larger than the dividend, without `propext` (the core lemma carries it). -/
private theorem div_le_self' (n k : Nat) (hk : 0 < k) : n / k ≤ n := by
  have e := Arith.div_add_mod n k hk
  have h1 : k * (n / k) ≤ n := by
    have h := Nat.le_add_right (k * (n / k)) (n % k)
    rw [e] at h
    exact h
  have h2 : 1 * (n / k) ≤ k * (n / k) :=
    Nat.mul_le_mul_right (n / k) hk
  rw [Nat.one_mul] at h2
  exact Nat.le_trans h2 h1

/-- A quotient times its divisor is no larger than the dividend, without `propext`. -/
private theorem div_mul_le' (m k : Nat) (hk : 0 < k) : m / k * k ≤ m := by
  have e := Arith.div_add_mod m k hk
  have h := Nat.le_add_right (k * (m / k)) (m % k)
  rw [e] at h
  rw [Nat.mul_comm]
  exact h

/-- Two commutations of the four-term leap-day sum, by clean `Nat` rewrites only. -/
private theorem shuffle_leap1 (D L I Q : Nat) :
    D + (365 + L) + 477 + (Q + I) = D + 477 + Q + (365 + (L + I)) := by
  rw [← Nat.add_assoc D 365 L, ← Nat.add_assoc (D + 365 + L + 477) Q I,
    Nat.add_right_comm (D + 365) L 477, Nat.add_right_comm D 365 477,
    Nat.add_right_comm (D + 477 + 365) L Q, Nat.add_right_comm (D + 477) 365 Q,
    ← Nat.add_assoc 365 L I, ← Nat.add_assoc (D + 477 + Q) (365 + L) I,
    ← Nat.add_assoc (D + 477 + Q) 365 L]

private theorem shuffle_leap2 (M Q4 Q400 A4 A400 : Nat) :
    M + Q4 + Q400 + (365 + (A4 + A400)) = M + 365 + (Q4 + A4) + (Q400 + A400) := by
  rw [← Nat.add_assoc 365 A4 A400, ← Nat.add_assoc (M + 365) Q4 A4,
    ← Nat.add_assoc (M + 365 + Q4 + A4) Q400 A400, ← Nat.add_assoc (M + Q4 + Q400) (365 + A4) A400,
    ← Nat.add_assoc (M + Q4 + Q400) 365 A4, Nat.add_right_comm (M + Q4) Q400 365,
    Nat.add_right_comm M Q4 365, Nat.add_right_comm (M + 365 + Q4) Q400 A4]

/-- Cancelling a common right summand from `=`, without `propext`. -/
private theorem add_right_cancel' {a b c : Nat} (h : a + c = b + c) : a = b :=
  add_left_cancel' (n := c) (m := a) (k := b)
    (by rw [Nat.add_comm c a, Nat.add_comm c b]; exact h)

private theorem closed_step_sum (n : Nat) :
    daysToEpochYear n + 477 + (1969 + n) / 100 =
      365 * n + (1969 + n) / 4 + (1969 + n) / 400 := by
  induction n with
  | zero => rfl
  | succ n ih =>
      have e : 1970 + n = (1969 + n) + 1 := by
        show 1969 + 1 + n = _
        exact Nat.add_right_comm 1969 1 n
      have hyr : daysToEpochYear (n + 1) = daysToEpochYear n + (365 +
          (if isLeapYear ((1969 + n) + 1) then 1 else 0)) := by
        show daysToEpochYear n + yearLength (1970 + n) = _
        rw [e]
        unfold yearLength
        cases isLeapYear ((1969 + n) + 1) <;> rfl
      have hp : 1969 + (n + 1) = (1969 + n) + 1 := rfl
      have hlp := leap_digit_identity ((1969 + n) + 1)
      rw [hp, hyr, div_succ_step (k := 100) (p := 1969 + n) (by decide),
        div_succ_step (k := 4) (p := 1969 + n) (by decide),
        div_succ_step (k := 400) (p := 1969 + n) (by decide), Nat.mul_succ]
      calc daysToEpochYear n + (365 + (if isLeapYear ((1969 + n) + 1) then 1 else 0)) + 477 +
            ((1969 + n) / 100 + (if ((1969 + n) + 1) % 100 = 0 then 1 else 0))
          = (daysToEpochYear n + 477 + (1969 + n) / 100) +
            (365 + ((if isLeapYear ((1969 + n) + 1) then 1 else 0) +
              (if ((1969 + n) + 1) % 100 = 0 then 1 else 0))) :=
            shuffle_leap1 _ _ _ _
        _ = (365 * n + (1969 + n) / 4 + (1969 + n) / 400) + (365 +
              ((if ((1969 + n) + 1) % 4 = 0 then 1 else 0) +
                (if ((1969 + n) + 1) % 400 = 0 then 1 else 0))) := by
            rw [ih, hlp]
        _ = 365 * n + 365 + ((1969 + n) / 4 + (if ((1969 + n) + 1) % 4 = 0 then 1 else 0)) +
              ((1969 + n) / 400 + (if ((1969 + n) + 1) % 400 = 0 then 1 else 0)) :=
            shuffle_leap2 _ _ _ _ _

/-- A quotient by a larger divisor is no larger. -/
private theorem le_div_of_mul_le {k m p : Nat} (hk : 0 < k) (h : k * m ≤ p) : m ≤ p / k := by
  cases Nat.lt_or_ge (p / k) m with
  | inl hlt =>
      have h1 : k * (p / k + 1) ≤ k * m := Nat.mul_le_mul_left k hlt
      rw [Nat.mul_add, Nat.mul_one] at h1
      have h2 : k * (p / k) + k ≤ p := Nat.le_trans h1 h
      have e := Arith.div_add_mod p k hk
      have hr := Nat.mod_lt p hk
      have h3 : k * (p / k) + k ≤ k * (p / k) + p % k := by rw [e]; exact h2
      exact absurd (le_of_add_le_add_left' h3) (Nat.not_le_of_gt hr)
  | inr hge => exact hge

private theorem div_le_div_of {p k j : Nat} (hk : 0 < k) (hj : 0 < j) (hkj : k ≤ j) :
    p / j ≤ p / k := by
  apply le_div_of_mul_le hk
  have e := Arith.div_add_mod p j hj
  have hle : j * (p / j) ≤ p := by
    calc j * (p / j) ≤ j * (p / j) + p % j := Nat.le_add_right _ _
      _ = p := e
  exact Nat.le_trans (Nat.mul_le_mul_right (p / j) hkj) hle

/-- The closed form of `days_before_year` for `1970 + n`, with its truncated subtractions
    exact: `365 n + q4 - q100 + q400 - 477` is the year-by-year day count. -/
private theorem closed_plus (n : Nat) :
    365 * n + (1969 + n) / 4 - (1969 + n) / 100 + (1969 + n) / 400 = daysToEpochYear n + 477 := by
  have hCL := closed_step_sum n
  have hq : (1969 + n) / 100 ≤ (1969 + n) / 4 :=
    div_le_div_of (p := 1969 + n) (by decide) (by decide) (by decide)
  have hA : (1969 + n) / 100 ≤ 365 * n + (1969 + n) / 4 :=
    Nat.le_trans hq (Nat.le_add_left _ _)
  have hB : 365 * n + (1969 + n) / 4 - (1969 + n) / 100 + (1969 + n) / 100 =
      365 * n + (1969 + n) / 4 := Arith.sub_add_cancel _ _ hA
  have key : (365 * n + (1969 + n) / 4 - (1969 + n) / 100 + (1969 + n) / 400) + (1969 + n) / 100 =
      (daysToEpochYear n + 477) + (1969 + n) / 100 := by
    calc (365 * n + (1969 + n) / 4 - (1969 + n) / 100 + (1969 + n) / 400) + (1969 + n) / 100
        = (365 * n + (1969 + n) / 4 - (1969 + n) / 100 + (1969 + n) / 100) + (1969 + n) / 400 :=
          Nat.add_right_comm (365 * n + (1969 + n) / 4 - (1969 + n) / 100) ((1969 + n) / 400)
            ((1969 + n) / 100)
      _ = (365 * n + (1969 + n) / 4) + (1969 + n) / 400 := by rw [hB]
      _ = daysToEpochYear n + 477 + (1969 + n) / 100 := hCL.symm
  exact add_right_cancel' key

private theorem closed_nat (n : Nat) :
    365 * n + (1969 + n) / 4 - (1969 + n) / 100 + (1969 + n) / 400 - 477 = daysToEpochYear n := by
  rw [closed_plus, Arith.add_sub_cancel]

/-! ### `ofNat` arithmetic: the kernels' checked operations on in-range literals -/

private theorem sub_ofNat {w n k : Nat} (hk : k ≤ n) (hn : n < 2 ^ w) :
    (BitVec.ofNat w n - BitVec.ofNat w k : Result (BitVec w)) = ok (BitVec.ofNat w (n - k)) := by
  show checkedSub _ _ = _
  unfold checkedSub
  rw [ofNat_lit w n hn, ofNat_lit w k (Nat.lt_of_le_of_lt hk hn), if_pos hk]

private theorem add_ofNat {w n m : Nat} (h : n + m < 2 ^ w) :
    (BitVec.ofNat w n + BitVec.ofNat w m : Result (BitVec w)) = ok (BitVec.ofNat w (n + m)) := by
  show checkedAdd _ _ = _
  unfold checkedAdd
  rw [ofNat_lit w n (Nat.lt_of_le_of_lt (Nat.le_add_right n m) h),
    ofNat_lit w m (Nat.lt_of_le_of_lt (Nat.le_add_left m n) h), if_pos h]

private theorem mul_ofNat {w k m : Nat} (hk : k < 2 ^ w) (hm : m < 2 ^ w) (h : k * m < 2 ^ w) :
    (BitVec.ofNat w k * BitVec.ofNat w m : Result (BitVec w)) = ok (BitVec.ofNat w (k * m)) := by
  show checkedMul _ _ = _
  unfold checkedMul
  rw [ofNat_lit w k hk, ofNat_lit w m hm, if_pos h]

private theorem div_ofNat {w n k : Nat} (hk : 0 < k) (hn : n < 2 ^ w) (hk2 : k < 2 ^ w) :
    (BitVec.ofNat w n / BitVec.ofNat w k : Result (BitVec w)) = ok (BitVec.ofNat w (n / k)) := by
  show checkedDiv _ _ = _
  unfold checkedDiv
  rw [ofNat_lit w n hn, ofNat_lit w k hk2, if_neg (Nat.ne_of_gt hk)]

/-- The `u64` cast of a `u32`, as the extraction writes it. -/
private theorem cast_u64 (y : Std.U32) :
    lift (UScalar.cast .U64 y) = ok (BitVec.ofNat 64 y.toNat) := rfl

/-- Rust `days_before_year` is the day count from the epoch to 1 January of `year`, for every
    year from 1970 to 9999. -/
theorem days_before_year_refines (y : Std.U32) (h1 : 1970 ≤ y.toNat) (h2 : y.toNat ≤ 9999) :
    days_before_year y = ok (BitVec.ofNat 64 (daysBeforeYear y.toNat)) := by
  unfold days_before_year
  by_cases hle : y ≤ 1970#u32
  · rw [if_pos hle]
    have hy : y.toNat = 1970 := Nat.le_antisymm ((bv_le_iff _ _).mp hle) h1
    rw [hy]
    rfl
  · rw [if_neg hle]
    have hY1 : 1971 ≤ y.toNat := Nat.lt_of_not_le (fun h => hle ((bv_le_iff _ _).mpr h))
    obtain ⟨n, hn⟩ : ∃ n, y.toNat = 1970 + n :=
      ⟨y.toNat - 1970, (Arith.sub_add_cancel _ _ h1).symm.trans (Nat.add_comm _ _)⟩
    have hY : 1970 + n ≤ 9999 := hn ▸ h2
    have hn9 : n ≤ 9999 := Nat.le_trans (Nat.le_add_left n 1970) hY
    have h64 : 1970 + n < 2 ^ 64 := Nat.lt_of_le_of_lt hY (by decide)
    have hsub1 : 1970 + n - 1 = 1969 + n := by
      have e : 1970 + n = (1969 + n) + 1 := by
        show 1969 + 1 + n = _
        exact Nat.add_right_comm 1969 1 n
      rw [e, Arith.add_sub_cancel]
    have hsub1970 : 1970 + n - 1970 = n := by
      rw [Nat.add_comm, Arith.add_sub_cancel]
    rw [cast_u64, ok_bind, hn]
    try dsimp only
    rw [sub_ofNat (Nat.le_trans (by decide) (Nat.le_add_right 1970 n)) h64, ok_bind]
    try dsimp only
    rw [sub_ofNat (Nat.le_add_right 1970 n) h64, ok_bind, hsub1970]
    try dsimp only
    rw [mul_ofNat (w := 64) (k := 365) (m := n) (by decide) (Nat.lt_of_le_of_lt hn9 (by decide))
      (Nat.lt_of_le_of_lt (Nat.mul_le_mul_left 365 hn9) (by decide)), ok_bind]
    try dsimp only
    have hp64 : 1969 + n < 2 ^ 64 := Nat.lt_of_le_of_lt (Nat.add_le_add_left hn9 1969) (by decide)
    have hA7 : 365 * n + (1969 + n) / 4 ≤ 10000000 :=
      Nat.le_trans (Nat.add_le_add (Nat.mul_le_mul_left 365 hn9)
        (Nat.le_trans (div_le_self' _ _ (by decide)) (Nat.add_le_add_left hn9 1969))) (by decide)
    have hA : 365 * n + (1969 + n) / 4 < 2 ^ 64 := Nat.lt_of_le_of_lt hA7 (by decide)
    have hq' : (1969 + n) / 100 ≤ 365 * n + (1969 + n) / 4 :=
      Nat.le_trans (div_le_div_of (p := 1969 + n) (by decide) (by decide) (by decide))
        (Nat.le_add_left _ _)
    have hq400 : (1969 + n) / 400 ≤ 10000000 :=
      Nat.le_trans (div_le_self' _ _ (by decide)) (Nat.le_trans (Nat.add_le_add_left hn9 1969) (by decide))
    have hB7 : 365 * n + (1969 + n) / 4 - (1969 + n) / 100 + (1969 + n) / 400 < 2 ^ 64 :=
      Nat.lt_of_le_of_lt (Nat.add_le_add (Nat.le_trans (Nat.sub_le _ _) hA7) hq400) (by decide)
    have hfin : 477 ≤ 365 * n + (1969 + n) / 4 - (1969 + n) / 100 + (1969 + n) / 400 := by
      rw [closed_plus]
      exact Nat.le_add_left _ _
    rw [hsub1, div_ofNat (w := 64) (n := 1969 + n) (k := 4) (by decide) hp64 (by decide), ok_bind]
    try dsimp only
    rw [add_ofNat (w := 64) (n := 365 * n) (m := (1969 + n) / 4)
      (Nat.lt_of_le_of_lt (Nat.add_le_add (Nat.mul_le_mul_left 365 hn9) (Nat.le_trans
        (div_le_self' _ _ (by decide)) (Nat.add_le_add_left hn9 1969))) (by decide)), ok_bind]
    try dsimp only
    rw [div_ofNat (w := 64) (n := 1969 + n) (k := 100) (by decide) hp64 (by decide), ok_bind]
    try dsimp only
    rw [sub_ofNat (w := 64) (n := 365 * n + (1969 + n) / 4) (k := (1969 + n) / 100) hq' hA, ok_bind]
    try dsimp only
    rw [div_ofNat (w := 64) (n := 1969 + n) (k := 400) (by decide) hp64 (by decide), ok_bind]
    try dsimp only
    rw [add_ofNat (w := 64) (n := 365 * n + (1969 + n) / 4 - (1969 + n) / 100)
      (m := (1969 + n) / 400) hB7, ok_bind]
    try dsimp only
    rw [sub_ofNat (w := 64) hfin hB7]
    unfold daysBeforeYear
    rw [hsub1970, closed_nat n]

/-! ### Comparisons with literals and the bounds the day count needs -/

private theorem lt_lit_right {w k : Nat} (x : BitVec w) (hk : k < 2 ^ w) :
    x < BitVec.ofNat w k ↔ x.toNat < k := by
  refine (BitVec.lt_def).trans ?_
  rw [ofNat_lit w k hk]

private theorem lt_lit_left {w k : Nat} (x : BitVec w) (hk : k < 2 ^ w) :
    BitVec.ofNat w k < x ↔ k < x.toNat := by
  refine (BitVec.lt_def).trans ?_
  rw [ofNat_lit w k hk]

private theorem cast_ofNat32 (x : Nat) (h : x < 2 ^ 32) :
    lift (UScalar.cast .U64 (BitVec.ofNat 32 x)) = ok (BitVec.ofNat 64 x) := by
  show ok (BitVec.ofNat 64 (BitVec.ofNat 32 x).toNat) = _
  rw [ofNat_lit 32 x h]

private theorem daysToEpochYear_le (n : Nat) : daysToEpochYear n ≤ 366 * n := by
  induction n with
  | zero => exact Nat.le_refl 0
  | succ n ih =>
      show daysToEpochYear n + yearLength (1970 + n) ≤ 366 * (n + 1)
      have hy : yearLength (1970 + n) ≤ 366 := by
        unfold yearLength
        cases isLeapYear (1970 + n) <;> decide
      rw [Nat.mul_succ]
      exact Nat.add_le_add ih hy

/-- A day count from 1970 to 9999 fits in 64 bits, far below the bound. -/
private theorem daysBeforeYear_small (y : Nat) (h : y ≤ 9999) : daysBeforeYear y ≤ 4000000 := by
  unfold daysBeforeYear
  exact Nat.le_trans (daysToEpochYear_le (y - 1970))
    (Nat.le_trans (Nat.mul_le_mul_left 366 (Nat.le_trans (Nat.sub_le _ _) h)) (by decide))

/-- A day count from the start of a year to the start of a month is below 366. -/
private theorem daysBeforeMonth_small (y m : Nat) (h1 : 1 ≤ m) (h2 : m ≤ 12) :
    daysBeforeMonth y m ≤ 365 := by
  rcases month_cases m h1 h2 with e | e | e | e | e | e | e | e | e | e | e | e <;> rw [e]
  · exact Nat.zero_le _
  · rw [dbm_2]; exact (by decide : 31 ≤ 365)
  all_goals
    first
    | (rw [dbm_3]; split <;> decide)
    | (rw [dbm_4]; split <;> decide)
    | (rw [dbm_5]; split <;> decide)
    | (rw [dbm_6]; split <;> decide)
    | (rw [dbm_7]; split <;> decide)
    | (rw [dbm_8]; split <;> decide)
    | (rw [dbm_9]; split <;> decide)
    | (rw [dbm_10]; split <;> decide)
    | (rw [dbm_11]; split <;> decide)
    | (rw [dbm_12]; split <;> decide)

/-- Rust `days_from_civil` is the day count of a valid calendar date, and `(false, 0)` for
    any other date. -/
theorem days_from_civil_refines (y m d : Std.U32) :
    days_from_civil y m d = ok (if ValidDate y.toNat m.toNat d.toNat then
      (true, BitVec.ofNat 64 (daysFromCivil y.toNat m.toNat d.toNat)) else (false, 0#u64)) := by
  unfold days_from_civil
  by_cases hv : ValidDate y.toNat m.toNat d.toNat
  · rw [if_pos hv]
    obtain ⟨hy1, hy2, hm1, hm2, hd1, hd2⟩ := hv
    replace hy2 : y.toNat ≤ 9999 := hy2
    have ml_lt : monthLength y.toNat m.toNat < 2 ^ 32 :=
      Nat.lt_of_le_of_lt (monthLength_le_31 _ _) (by decide)
    rw [if_neg (fun h => Nat.not_lt_of_le hy1 ((lt_lit_right y (by decide)).mp h)),
      if_neg (fun h => Nat.not_lt_of_le hy2 ((lt_lit_left y (by decide)).mp h)),
      if_neg (fun h => Nat.not_lt_of_le hm1 ((lt_lit_right m (by decide)).mp h)),
      if_neg (fun h => Nat.not_lt_of_le hm2 ((lt_lit_left m (by decide)).mp h)),
      if_neg (fun h => Nat.not_lt_of_le hd1 ((lt_lit_right d (by decide)).mp h)),
      days_in_month_refines, ok_bind]
    try dsimp only
    rw [if_neg (fun h => Nat.not_lt_of_le hd2 ((lt_lit_left d ml_lt).mp h)),
      days_before_year_refines y hy1 hy2, ok_bind]
    try dsimp only
    rw [days_before_month_refines y m hm1 hm2, ok_bind]
    try dsimp only
    have hD := daysBeforeYear_small y.toNat hy2
    have hM := daysBeforeMonth_small y.toNat m.toNat hm1 hm2
    have hd31 : d.toNat - 1 ≤ 31 :=
      Nat.le_trans (Nat.sub_le _ _) (Nat.le_trans hd2 (monthLength_le_31 _ _))
    have hDMle : daysBeforeYear y.toNat + daysBeforeMonth y.toNat m.toNat ≤ 4000000 + 365 :=
      Nat.add_le_add hD hM
    have hDM : daysBeforeYear y.toNat + daysBeforeMonth y.toNat m.toNat < 2 ^ 64 :=
      Nat.lt_of_le_of_lt hDMle (by decide)
    have hDMD : daysBeforeYear y.toNat + daysBeforeMonth y.toNat m.toNat + (d.toNat - 1) < 2 ^ 64 :=
      Nat.lt_of_le_of_lt (Nat.add_le_add hDMle hd31) (by decide)
    have hd64 : d.toNat < 2 ^ 64 := Nat.lt_of_lt_of_le d.isLt (by decide)
    rw [cast_ofNat32 _ (Nat.lt_of_le_of_lt hM (by decide))]
    dsimp only [ok_bind]
    rw [cast_u64]
    dsimp only [ok_bind]
    rw [add_ofNat (w := 64) hDM]
    dsimp only [ok_bind]
    rw [sub_ofNat (w := 64) hd1 hd64]
    dsimp only [ok_bind]
    rw [add_ofNat (w := 64) hDMD]
    rfl
  · rw [if_neg hv]
    by_cases c1 : y.toNat < 1970
    · rw [if_pos ((lt_lit_right y (by decide)).mpr c1)]
    by_cases c2 : 9999 < y.toNat
    · rw [if_neg (fun h => c1 ((lt_lit_right y (by decide)).mp h)),
        if_pos ((lt_lit_left y (by decide)).mpr c2)]
    by_cases c3 : m.toNat < 1
    · rw [if_neg (fun h => c1 ((lt_lit_right y (by decide)).mp h)),
        if_neg (fun h => c2 ((lt_lit_left y (by decide)).mp h)),
        if_pos ((lt_lit_right m (by decide)).mpr c3)]
    by_cases c4 : 12 < m.toNat
    · rw [if_neg (fun h => c1 ((lt_lit_right y (by decide)).mp h)),
        if_neg (fun h => c2 ((lt_lit_left y (by decide)).mp h)),
        if_neg (fun h => c3 ((lt_lit_right m (by decide)).mp h)),
        if_pos ((lt_lit_left m (by decide)).mpr c4)]
    by_cases c5 : d.toNat < 1
    · rw [if_neg (fun h => c1 ((lt_lit_right y (by decide)).mp h)),
        if_neg (fun h => c2 ((lt_lit_left y (by decide)).mp h)),
        if_neg (fun h => c3 ((lt_lit_right m (by decide)).mp h)),
        if_neg (fun h => c4 ((lt_lit_left m (by decide)).mp h)),
        if_pos ((lt_lit_right d (by decide)).mpr c5)]
    have ml_lt : monthLength y.toNat m.toNat < 2 ^ 32 :=
      Nat.lt_of_le_of_lt (monthLength_le_31 _ _) (by decide)
    rw [if_neg (fun h => c1 ((lt_lit_right y (by decide)).mp h)),
      if_neg (fun h => c2 ((lt_lit_left y (by decide)).mp h)),
      if_neg (fun h => c3 ((lt_lit_right m (by decide)).mp h)),
      if_neg (fun h => c4 ((lt_lit_left m (by decide)).mp h)),
      if_neg (fun h => c5 ((lt_lit_right d (by decide)).mp h)),
      days_in_month_refines, ok_bind]
    try dsimp only
    by_cases c6 : monthLength y.toNat m.toNat < d.toNat
    · rw [if_pos ((lt_lit_left d ml_lt).mpr c6)]
    · exfalso
      exact hv ⟨Nat.le_of_not_lt c1, Nat.le_of_not_lt c2, Nat.le_of_not_lt c3,
        Nat.le_of_not_lt c4, Nat.le_of_not_lt c5, Nat.le_of_not_lt c6⟩

/-- A valid calendar date's day count is below 4000400. -/
private theorem daysFromCivil_small (y m d : Nat) (hv : ValidDate y m d) :
    daysFromCivil y m d ≤ 4000400 := by
  obtain ⟨hy1, hy2, hm1, hm2, hd1, hd2⟩ := hv
  have hD := daysBeforeYear_small y (by exact hy2)
  have hM := daysBeforeMonth_small y m hm1 hm2
  have hd : d - 1 ≤ 30 := Nat.le_trans (Nat.sub_le_sub_right (Nat.le_trans hd2 (monthLength_le_31 _ _)) 1)
    (by decide)
  unfold daysFromCivil
  exact Nat.le_trans (Nat.add_le_add (Nat.add_le_add hD hM) hd) (by decide)

/-- The `none` of `httpDateMs` when the time of day is out of range. -/
private theorem httpDateMs_none_of_time {y m d h mi s : Nat} (ht : ¬ ValidTime h mi s) :
    httpDateMs y m d h mi s = none := by
  unfold httpDateMs
  rw [if_neg (fun c => ht c.2)]

/-- Rust `http_date_ms` is the Unix-millisecond instant of the fields, or `(false, 0)`. -/
theorem http_date_ms_refines (y m d h mi s : Std.U32) :
    http_date_ms y m d h mi s = ok (match httpDateMs y.toNat m.toNat d.toNat h.toNat mi.toNat
      s.toNat with
      | none => (false, 0#u64)
      | some v => (true, BitVec.ofNat 64 v)) := by
  unfold http_date_ms
  rw [days_from_civil_refines, ok_bind]
  by_cases hv : ValidDate y.toNat m.toNat d.toNat
  · rw [if_pos hv]
    dsimp only
    by_cases ht : ValidTime h.toNat mi.toNat s.toNat
    · obtain ⟨hh, hmi, hs⟩ := ht
      have hdm := (http_date_some_iff y.toNat m.toNat d.toNat h.toNat mi.toNat s.toNat _).mpr
        ⟨hv, ⟨hh, hmi, hs⟩, rfl⟩
      rw [hdm]
      dsimp only
      have hdays := daysFromCivil_small _ _ _ hv
      have hD86 : daysFromCivil y.toNat m.toNat d.toNat * 86400 ≤ 4000400 * 86400 :=
        Nat.mul_le_mul_right 86400 hdays
      have hH : h.toNat * 3600 ≤ 23 * 3600 := Nat.mul_le_mul_right 3600 hh
      have hMI : mi.toNat * 60 ≤ 59 * 60 := Nat.mul_le_mul_right 60 hmi
      rw [if_neg (fun c => Nat.not_lt_of_le hh ((lt_lit_left h (by decide)).mp c)),
        if_neg (fun c => Nat.not_lt_of_le hmi ((lt_lit_left mi (by decide)).mp c)),
        if_neg (fun c => Nat.not_lt_of_le hs ((lt_lit_left s (by decide)).mp c))]
      rw [mul_ofNat (w := 64) (k := daysFromCivil y.toNat m.toNat d.toNat) (m := 86400)
        (Nat.lt_of_le_of_lt hdays (by decide)) (by decide)
        (Nat.lt_of_le_of_lt hD86 (by decide))]
      dsimp only [ok_bind]
      rw [cast_u64]
      dsimp only [ok_bind]
      rw [mul_ofNat (w := 64) (k := h.toNat) (m := 3600) (Nat.lt_of_le_of_lt hh (by decide))
        (by decide) (Nat.lt_of_le_of_lt hH (by decide))]
      dsimp only [ok_bind]
      rw [add_ofNat (w := 64) (n := daysFromCivil y.toNat m.toNat d.toNat * 86400)
        (m := h.toNat * 3600) (Nat.lt_of_le_of_lt (Nat.add_le_add hD86 hH) (by decide))]
      dsimp only [ok_bind]
      rw [cast_u64]
      dsimp only [ok_bind]
      rw [mul_ofNat (w := 64) (k := mi.toNat) (m := 60) (Nat.lt_of_le_of_lt hmi (by decide))
        (by decide) (Nat.lt_of_le_of_lt hMI (by decide))]
      dsimp only [ok_bind]
      rw [add_ofNat (w := 64) (n := daysFromCivil y.toNat m.toNat d.toNat * 86400 + h.toNat * 3600)
        (m := mi.toNat * 60) (Nat.lt_of_le_of_lt (Nat.add_le_add (Nat.add_le_add hD86 hH) hMI)
          (by decide))]
      dsimp only [ok_bind]
      rw [cast_u64]
      dsimp only [ok_bind]
      rw [add_ofNat (w := 64)
        (n := daysFromCivil y.toNat m.toNat d.toNat * 86400 + h.toNat * 3600 + mi.toNat * 60)
        (m := s.toNat) (Nat.lt_of_le_of_lt
          (Nat.add_le_add (Nat.add_le_add (Nat.add_le_add hD86 hH) hMI) hs) (by decide))]
      dsimp only [ok_bind]
      rw [mul_ofNat (w := 64)
        (k := daysFromCivil y.toNat m.toNat d.toNat * 86400 + h.toNat * 3600 + mi.toNat * 60
          + s.toNat) (m := 1000)
        (Nat.lt_of_le_of_lt (Nat.add_le_add (Nat.add_le_add (Nat.add_le_add hD86 hH) hMI) hs)
          (by decide)) (by decide)
        (Nat.lt_of_le_of_lt (Nat.mul_le_mul_right 1000
          (Nat.add_le_add (Nat.add_le_add (Nat.add_le_add hD86 hH) hMI) hs)) (by decide))]
      dsimp only [ok_bind]
      rfl
    · have hnone := httpDateMs_none_of_time (y := y.toNat) (m := m.toNat) (d := d.toNat)
        (h := h.toNat) (mi := mi.toNat) (s := s.toNat) ht
      rw [hnone]
      dsimp only
      by_cases c1 : 23 < h.toNat
      · rw [if_pos ((lt_lit_left h (by decide)).mpr c1)]
        rfl
      by_cases c2 : 59 < mi.toNat
      · rw [if_neg (fun c => c1 ((lt_lit_left h (by decide)).mp c)),
          if_pos ((lt_lit_left mi (by decide)).mpr c2)]
        rfl
      by_cases c3 : 60 < s.toNat
      · rw [if_neg (fun c => c1 ((lt_lit_left h (by decide)).mp c)),
          if_neg (fun c => c2 ((lt_lit_left mi (by decide)).mp c)),
          if_pos ((lt_lit_left s (by decide)).mpr c3)]
        rfl
      exact absurd ⟨Nat.le_of_not_lt c1, Nat.le_of_not_lt c2, Nat.le_of_not_lt c3⟩ ht
  · rw [if_neg hv]
    unfold httpDateMs
    rw [if_neg (fun c => hv c.1)]
    rfl

/-! ### Consequences for the HTTP-date kernel -/

/-- The Unix-millisecond value of an accepted instant fits in 64 bits. -/
theorem httpDateMs_fits_u64 (y m d h mi s v : Nat) (hv : httpDateMs y m d h mi s = some v) :
    v < 2 ^ 64 := by
  have ⟨hd, ht, hveq⟩ := (http_date_some_iff y m d h mi s v).mp hv
  have hdays := daysFromCivil_small y m d hd
  rw [hveq]
  obtain ⟨hh, hmi, hs⟩ := ht
  exact Nat.lt_of_le_of_lt
    (Nat.mul_le_mul_right 1000 (Nat.add_le_add (Nat.add_le_add (Nat.add_le_add
      (Nat.mul_le_mul_right 86400 hdays) (Nat.mul_le_mul_right 3600 hh))
      (Nat.mul_le_mul_right 60 hmi)) hs)) (by decide)

theorem http_date_kernel_rejects_bad_month (y m d h mi s : Std.U32)
    (hm : m.toNat = 0 ∨ 12 < m.toNat) : http_date_ms y m d h mi s = ok (false, 0#u64) := by
  rw [http_date_ms_refines, MoliSpec.http_date_rejects_bad_month _ _ _ _ _ _ hm]

theorem http_date_kernel_rejects_bad_day (y m d h mi s : Std.U32)
    (hd : d.toNat = 0 ∨ monthLength y.toNat m.toNat < d.toNat) :
    http_date_ms y m d h mi s = ok (false, 0#u64) := by
  rw [http_date_ms_refines, MoliSpec.http_date_rejects_bad_day _ _ _ _ _ _ hd]

theorem http_date_kernel_rejects_bad_time (y m d h mi s : Std.U32)
    (ht : 23 < h.toNat ∨ 59 < mi.toNat ∨ 60 < s.toNat) :
    http_date_ms y m d h mi s = ok (false, 0#u64) := by
  rw [http_date_ms_refines, MoliSpec.http_date_rejects_bad_time _ _ _ _ _ _ ht]

theorem http_date_kernel_rejects_pre_epoch (y m d h mi s : Std.U32) (hy : y.toNat < 1970) :
    http_date_ms y m d h mi s = ok (false, 0#u64) := by
  rw [http_date_ms_refines, MoliSpec.http_date_rejects_pre_epoch _ _ _ _ _ _ hy]

theorem http_date_kernel_feb29_needs_leap_year (y h mi s : Std.U32) (x : Std.U64)
    (hx : http_date_ms y 2#u32 29#u32 h mi s = ok (true, x)) : isLeapYear y.toNat = true := by
  rw [http_date_ms_refines] at hx
  cases hcase : httpDateMs y.toNat (2#u32).toNat (29#u32).toNat h.toNat mi.toNat s.toNat with
  | none =>
      rw [hcase] at hx
      exact absurd (congrArg Prod.fst (Result.ok.inj hx)) Bool.false_ne_true
  | some v =>
      exact MoliSpec.http_date_feb29_needs_leap_year _ _ _ _ _ hcase

/-- RFC 9110 5.6.7's example instant, through the extracted kernel. -/
theorem http_date_kernel_rfc9110_example :
    http_date_ms 1994#u32 11#u32 6#u32 8#u32 49#u32 37#u32 = ok (true, 784111777000#u64) := by
  rw [http_date_ms_refines]
  have ex : httpDateMs (1994#u32).toNat (11#u32).toNat (6#u32).toNat (8#u32).toNat
      (49#u32).toNat (37#u32).toNat = some 784111777000 := MoliSpec.http_date_examples.1
  rw [ex]

/-! ### The RFC 850 two-digit year (RFC 9110 5.6.7) -/

private theorem bv_le_ofNat_iff {w a b : Nat} (ha : a < 2 ^ w) (hb : b < 2 ^ w) :
    BitVec.ofNat w a ≤ BitVec.ofNat w b ↔ a ≤ b := by
  refine (BitVec.le_def).trans ?_
  rw [ofNat_lit w a ha, ofNat_lit w b hb]

/-- The base of the resolved year: `t - t % 100 = 100 * (t / 100)`. -/
private theorem sub_mod_100 (t : Nat) : t - t % 100 = 100 * (t / 100) := by
  have e := Arith.div_add_mod t 100 (by decide)
  calc t - t % 100 = (100 * (t / 100) + t % 100) - t % 100 := by rw [e]
    _ = 100 * (t / 100) := Arith.add_sub_cancel _ _

private theorem rfc850Year_eq (ny yy : Nat) :
    rfc850Year ny yy = if yy ≤ (ny + 50) % 100 then 100 * ((ny + 50) / 100) + yy
      else 100 * ((ny + 50) / 100) + yy - 100 := rfl

private theorem bv_le_ofNat_right {w b : Nat} (x : BitVec w) (hb : b < 2 ^ w) :
    x ≤ BitVec.ofNat w b ↔ x.toNat ≤ b := by
  refine (BitVec.le_def).trans ?_
  rw [ofNat_lit w b hb]

private theorem bv_le_ofNat_left {w b : Nat} (x : BitVec w) (hb : b < 2 ^ w) :
    BitVec.ofNat w b ≤ x ↔ b ≤ x.toNat := by
  refine (BitVec.le_def).trans ?_
  rw [ofNat_lit w b hb]

/-- `a - b < c` from `a < b + c`, for `b ≤ a`. -/
private theorem sub_lt_of_lt_add' {a b c : Nat} (hab : b ≤ a) (h : a < b + c) : a - b < c := by
  have h' : (a - b) + b < c + b := by
    rw [Arith.sub_add_cancel a b hab, Nat.add_comm c b]
    exact h
  exact Nat.lt_of_add_lt_add_right h'

private theorem add_ofNat_var {w n : Nat} (b : BitVec w) (h : n + b.toNat < 2 ^ w) :
    (BitVec.ofNat w n + b : Result (BitVec w)) = ok (BitVec.ofNat w (n + b.toNat)) := by
  show checkedAdd _ _ = _
  unfold checkedAdd
  rw [ofNat_lit w n (Nat.lt_of_le_of_lt (Nat.le_add_right n _) h), if_pos h]

/-- The arithmetic of the valid branch, for a year length `len` that the civil year fixes. -/
private theorem rfc850_body (yy ny : Std.U32) (nd len : Std.U64)
    (hyy99 : yy.toNat ≤ 99)
    (hlen : len.toNat = yearLength ny.toNat)
    (hc : daysBeforeYear ny.toNat ≤ nd.toNat ∧
      nd.toNat < daysBeforeYear ny.toNat + yearLength ny.toNat)
    (hc1 : 1970 ≤ ny.toNat) (hny : ny.toNat ≤ 9999) :
    (do let y ← ok len
        if nd < BitVec.ofNat 64 (daysBeforeYear ny.toNat) then ok (false, 0#u32)
        else do
          let i ← nd - BitVec.ofNat 64 (daysBeforeYear ny.toNat)
          if i ≥ y then ok (false, 0#u32)
          else do
            let top ← ny + 50#u32
            let i1 ← top % 100#u32
            let base ← top - i1
            if yy ≤ i1 then do
                let i2 ← base + yy
                ok (true, i2)
              else do
                let i2 ← base + yy
                let i3 ← i2 - 100#u32
                ok (true, i3)) =
      ok (true, BitVec.ofNat 32 (rfc850Year ny.toNat yy.toNat)) := by
  have hdby := daysBeforeYear_small ny.toNat hny
  have hdby64 : daysBeforeYear ny.toNat < 2 ^ 64 := Nat.lt_of_le_of_lt hdby (by decide)
  have hnd64 : nd.toNat < 2 ^ 64 := nd.isLt
  have hny50 : ny.toNat + 50 < 2 ^ 32 :=
    Nat.lt_of_le_of_lt (Nat.add_le_add_right hny 50) (by decide)
  have hlt : nd.toNat - daysBeforeYear ny.toNat < yearLength ny.toNat :=
    sub_lt_of_lt_add' hc.1 hc.2
  have h100le : 100 ≤ ny.toNat + 50 :=
    Nat.le_trans (by decide : 100 ≤ 1970) (Nat.le_trans hc1 (Nat.le_add_right _ _))
  have hmod_lt : (ny.toNat + 50) % 100 < 2 ^ 32 :=
    Nat.lt_of_lt_of_le (Nat.mod_lt _ (by decide)) (by decide)
  have hsub_le : (ny.toNat + 50) % 100 ≤ ny.toNat + 50 :=
    Nat.le_trans (Nat.le_of_lt (Nat.mod_lt _ (by decide))) h100le
  have hqle : 100 * ((ny.toNat + 50) / 100) ≤ ny.toNat + 50 := by
    rw [Nat.mul_comm]
    exact div_mul_le' _ _ (by decide)
  have hq1 : 1 ≤ (ny.toNat + 50) / 100 :=
    le_div_of_mul_le (k := 100) (m := 1) (p := ny.toNat + 50) (by decide)
      (by rw [Nat.mul_one]; exact h100le)
  have hsum : 100 * ((ny.toNat + 50) / 100) + yy.toNat < 2 ^ 32 :=
    Nat.lt_of_le_of_lt (Nat.add_le_add (Nat.le_trans hqle (Nat.add_le_add_right hny 50)) hyy99)
      (by decide : (9999 + 50 + 99 : Nat) < 2 ^ 32)
  have hk100 : 100 ≤ 100 * ((ny.toNat + 50) / 100) + yy.toNat :=
    Nat.le_trans (Nat.le_of_eq (Nat.mul_one 100).symm)
      (Nat.le_trans (Nat.mul_le_mul_left 100 hq1) (Nat.le_add_right _ _))
  rw [ok_bind]
  try dsimp only
  rw [if_neg (fun c => Nat.not_lt_of_le hc.1 ((lt_lit_right nd hdby64).mp c))]
  rw [sub_lit nd hc.1, ok_bind]
  try dsimp only
  have hcond : ¬ (BitVec.ofNat 64 (nd.toNat - daysBeforeYear ny.toNat) ≥ len) := by
    intro c
    have c' : len.toNat ≤ nd.toNat - daysBeforeYear ny.toNat :=
      (bv_le_ofNat_right len (Nat.lt_of_le_of_lt (Nat.sub_le _ _) hnd64)).mp c
    rw [hlen] at c'
    exact Nat.not_le_of_gt hlt c'
  rw [if_neg hcond]
  rw [add_lit ny hny50, ok_bind]
  try dsimp only
  rw [rem_lit (BitVec.ofNat 32 (ny.toNat + 50)) (by decide) (by decide),
    ofNat_lit 32 (ny.toNat + 50) hny50, ok_bind]
  try dsimp only
  rw [sub_ofNat (w := 32) hsub_le hny50, ok_bind, sub_mod_100]
  try dsimp only
  by_cases hyy' : yy.toNat ≤ (ny.toNat + 50) % 100
  · rw [if_pos ((bv_le_ofNat_right yy hmod_lt).mpr hyy')]
    rw [add_ofNat_var yy hsum]
    try dsimp only [ok_bind]
    rw [rfc850Year_eq, if_pos hyy']
  · rw [if_neg (fun c => hyy' ((bv_le_ofNat_right yy hmod_lt).mp c))]
    rw [add_ofNat_var yy hsum]
    try dsimp only [ok_bind]
    rw [sub_ofNat (w := 32) (n := 100 * ((ny.toNat + 50) / 100) + yy.toNat) (k := 100) hk100 hsum]
    try dsimp only [ok_bind]
    rw [rfc850Year_eq, if_neg hyy']

/-- `a < b + c` from `a - b < c`, for `b ≤ a`. -/
private theorem lt_add_of_sub_lt' {a b c : Nat} (hab : b ≤ a) (h : a - b < c) : a < b + c := by
  have h' := Nat.add_lt_add_right h b
  rw [Arith.sub_add_cancel a b hab, Nat.add_comm c b] at h'
  exact h'

/-- The rejecting path of the kernel: outside the civil year, it returns `(false, 0)`. -/
private theorem rfc850_false_body (yy ny : Std.U32) (nd len : Std.U64)
    (hlen : len.toNat = yearLength ny.toNat)
    (hbad : ¬ (daysBeforeYear ny.toNat ≤ nd.toNat ∧
      nd.toNat < daysBeforeYear ny.toNat + yearLength ny.toNat))
    (hny : ny.toNat ≤ 9999) :
    (do let y ← ok len
        if nd < BitVec.ofNat 64 (daysBeforeYear ny.toNat) then ok (false, 0#u32)
        else do
          let i ← nd - BitVec.ofNat 64 (daysBeforeYear ny.toNat)
          if i ≥ y then ok (false, 0#u32)
          else do
            let top ← ny + 50#u32
            let i1 ← top % 100#u32
            let base ← top - i1
            if yy ≤ i1 then do
                let i2 ← base + yy
                ok (true, i2)
              else do
                let i2 ← base + yy
                let i3 ← i2 - 100#u32
                ok (true, i3)) = ok (false, 0#u32) := by
  have hdby := daysBeforeYear_small ny.toNat hny
  have hdby64 : daysBeforeYear ny.toNat < 2 ^ 64 := Nat.lt_of_le_of_lt hdby (by decide)
  rw [ok_bind]
  try dsimp only
  by_cases c4 : nd.toNat < daysBeforeYear ny.toNat
  · rw [if_pos ((lt_lit_right nd hdby64).mpr c4)]
  · rw [if_neg (fun c => c4 ((lt_lit_right nd hdby64).mp c)), sub_lit nd (Nat.le_of_not_lt c4),
      ok_bind]
    try dsimp only
    have hb : nd.toNat - daysBeforeYear ny.toNat < 2 ^ 64 :=
      Nat.lt_of_le_of_lt (Nat.sub_le _ _) nd.isLt
    by_cases c5 : len.toNat ≤ nd.toNat - daysBeforeYear ny.toNat
    · rw [if_pos ((bv_le_ofNat_right len hb).mpr c5)]
    · exfalso
      apply hbad
      have h1 : nd.toNat - daysBeforeYear ny.toNat < yearLength ny.toNat := by
        rw [← hlen]
        exact Nat.lt_of_not_le c5
      exact ⟨Nat.le_of_not_lt c4, lt_add_of_sub_lt' (Nat.le_of_not_lt c4) h1⟩

/-- Rust `rfc850_year` resolves a two-digit year exactly as `rfc850Resolve` does. -/
theorem rfc850_year_refines (yy ny : Std.U32) (nd : Std.U64) :
    rfc850_year yy ny nd = ok (match rfc850Resolve yy.toNat ny.toNat nd.toNat with
      | none => (false, 0#u32)
      | some Y => (true, BitVec.ofNat 32 Y)) := by
  unfold rfc850_year
  by_cases hres : yy.toNat ≤ 99 ∧ IsCivilYear ny.toNat nd.toNat ∧ ny.toNat ≤ maxYear
  · obtain ⟨hyy, hciv, hny⟩ := hres
    have hr : rfc850Resolve yy.toNat ny.toNat nd.toNat = some (rfc850Year ny.toNat yy.toNat) := by
      unfold rfc850Resolve
      rw [if_pos ⟨hyy, hciv, hny⟩]
    rw [hr]
    try dsimp only
    obtain ⟨hc1, hc2, hc3⟩ := hciv
    have hny' : ny.toNat ≤ 9999 := hny
    rw [if_neg (fun c => Nat.not_lt_of_le hyy ((lt_lit_left yy (by decide)).mp c)),
      if_neg (fun c => Nat.not_lt_of_le hc1 ((lt_lit_right ny (by decide)).mp c)),
      if_neg (fun c => Nat.not_lt_of_le hny' ((lt_lit_left ny (by decide)).mp c)),
      days_before_year_refines ny hc1 hny', ok_bind]
    try dsimp only
    rw [is_leap_year_refines, ok_bind]
    try dsimp only
    by_cases hl : isLeapYear ny.toNat = true
    · rw [if_pos hl]
      rw [rfc850_body yy ny nd 366#u64 hyy (by unfold yearLength; rw [if_pos hl]; rfl) ⟨hc2, hc3⟩ hc1 hny']
    · rw [if_neg hl]
      rw [rfc850_body yy ny nd 365#u64 hyy (by unfold yearLength; rw [if_neg hl]; rfl) ⟨hc2, hc3⟩ hc1 hny']
  · have hr : rfc850Resolve yy.toNat ny.toNat nd.toNat = none := by
      unfold rfc850Resolve
      rw [if_neg hres]
    rw [hr]
    try dsimp only
    by_cases c1 : 99 < yy.toNat
    · rw [if_pos ((lt_lit_left yy (by decide)).mpr c1)]
    by_cases c2 : ny.toNat < 1970
    · rw [if_neg (fun c => c1 ((lt_lit_left yy (by decide)).mp c)),
        if_pos ((lt_lit_right ny (by decide)).mpr c2)]
    by_cases c3 : 9999 < ny.toNat
    · rw [if_neg (fun c => c1 ((lt_lit_left yy (by decide)).mp c)),
        if_neg (fun c => c2 ((lt_lit_right ny (by decide)).mp c)),
        if_pos ((lt_lit_left ny (by decide)).mpr c3)]
    have hyy : yy.toNat ≤ 99 := Nat.le_of_not_lt c1
    have hc1 : 1970 ≤ ny.toNat := Nat.le_of_not_lt c2
    have hny' : ny.toNat ≤ 9999 := Nat.le_of_not_lt c3
    have hbad : ¬ (daysBeforeYear ny.toNat ≤ nd.toNat ∧
        nd.toNat < daysBeforeYear ny.toNat + yearLength ny.toNat) :=
      fun h => hres ⟨hyy, ⟨hc1, h.1, h.2⟩, hny'⟩
    rw [if_neg (fun c => c1 ((lt_lit_left yy (by decide)).mp c)),
      if_neg (fun c => c2 ((lt_lit_right ny (by decide)).mp c)),
      if_neg (fun c => c3 ((lt_lit_left ny (by decide)).mp c)),
      days_before_year_refines ny hc1 hny', ok_bind]
    try dsimp only
    rw [is_leap_year_refines, ok_bind]
    try dsimp only
    by_cases hl : isLeapYear ny.toNat = true
    · rw [if_pos hl]
      rw [rfc850_false_body yy ny nd 366#u64
        (by unfold yearLength; rw [if_pos hl]; rfl) hbad hny']
    · rw [if_neg hl]
      rw [rfc850_false_body yy ny nd 365#u64
        (by unfold yearLength; rw [if_neg hl]; rfl) hbad hny']

/-- A `(true, Y)` answer from the kernel is the spec's resolved year, with `Y` in range. -/
private theorem rfc850_kernel_some {yy ny : Std.U32} {nd : Std.U64} {Y : Std.U32}
    (h : rfc850_year yy ny nd = ok (true, Y)) :
    ∃ Y', rfc850Resolve yy.toNat ny.toNat nd.toNat = some Y' ∧ Y.toNat = Y' := by
  rw [rfc850_year_refines] at h
  cases hr : rfc850Resolve yy.toNat ny.toNat nd.toNat with
  | none =>
      rw [hr] at h
      exact absurd (congrArg Prod.fst (Result.ok.inj h)) Bool.false_ne_true
  | some Y' =>
      rw [hr] at h
      have hY : BitVec.ofNat 32 Y' = Y := congrArg Prod.snd (Result.ok.inj h)
      have hwin := rfc850_resolve_window yy.toNat ny.toNat nd.toNat Y' hr
      have hnyle : ny.toNat ≤ 9999 := by
        unfold rfc850Resolve at hr
        by_cases c : yy.toNat ≤ 99 ∧ IsCivilYear ny.toNat nd.toNat ∧ ny.toNat ≤ maxYear
        · exact c.2.2
        · rw [if_neg c] at hr
          cases hr
      have hlt : Y' < 2 ^ 32 :=
        Nat.lt_of_le_of_lt (Nat.le_trans hwin.2.2.1 (Nat.add_le_add_right hnyle 50)) (by decide)
      refine ⟨Y', rfl, ?_⟩
      rw [← hY, ofNat_lit 32 Y' hlt]

/-- Theorem K1: the kernel never resolves a year more than 50 years in the future. -/
theorem rfc850_kernel_never_far_future (yy ny : Std.U32) (nd : Std.U64) (Y : Std.U32)
    (h : rfc850_year yy ny nd = ok (true, Y)) : Y.toNat ≤ ny.toNat + 50 := by
  obtain ⟨Y', hr, hY⟩ := rfc850_kernel_some h
  rw [hY]
  exact (rfc850_resolve_window _ _ _ _ hr).2.2.1

/-- Theorem K2: the kernel resolves to the most recent year with the written digits that is
    not more than 50 years in the future. -/
theorem rfc850_kernel_most_recent (yy ny : Std.U32) (nd : Std.U64) (Y : Std.U32)
    (h : rfc850_year yy ny nd = ok (true, Y)) :
    ∀ k, 100 * k + yy.toNat ≤ ny.toNat + 50 → 100 * k + yy.toNat ≤ Y.toNat := by
  obtain ⟨Y', hr, hY⟩ := rfc850_kernel_some h
  rw [hY]
  exact (rfc850_resolve_window _ _ _ _ hr).2.2.2

/-- Theorem K3: the resolved year ends in the two digits the date wrote. -/
theorem rfc850_kernel_digits (yy ny : Std.U32) (nd : Std.U64) (Y : Std.U32)
    (h : rfc850_year yy ny nd = ok (true, Y)) : ∃ k, Y.toNat = 100 * k + yy.toNat := by
  obtain ⟨Y', hr, hY⟩ := rfc850_kernel_some h
  rw [hY]
  obtain ⟨k, hk⟩ := (rfc850_resolve_window _ _ _ _ hr).2.1
  exact ⟨k, hk⟩

/-- Theorem K4: a clock whose day is not in the claimed civil year resolves nothing. -/
theorem rfc850_kernel_rejects_wrong_year (yy ny : Std.U32) (nd : Std.U64)
    (h : ¬ IsCivilYear ny.toNat nd.toNat) : rfc850_year yy ny nd = ok (false, 0#u32) := by
  rw [rfc850_year_refines, rfc850_resolve_rejects_wrong_year _ _ _ h]

/-! ### Expiry (RFC 9111 4.2): the revised `cache_expires_at` -/

/-- The optional value a `(has, value)` pair of the kernel decodes to. -/
def optOf (has : Bool) (v : Std.U64) : Option Nat := if has then some v.toNat else none

private theorem nat_max_def (x y : Nat) : max x y = if x ≤ y then y else x := rfl

private theorem nat_min_def (x y : Nat) : min x y = if x ≤ y then x else y := rfl

/-- A word equals the literal of its own natural number. -/
private theorem ofNat_toNat_eq {w : Nat} (x : BitVec w) : BitVec.ofNat w x.toNat = x :=
  BitVec.eq_of_toNat_eq (ofNat_lit w x.toNat x.isLt)

/-- Saturating difference: `a - b` when `b < a`, else 0. -/
theorem cache_sat_sub_refines (a b : Std.U64) :
    cache_sat_sub a b = ok (BitVec.ofNat 64 (a.toNat - b.toNat)) := by
  unfold cache_sat_sub
  by_cases h : b.toNat < a.toNat
  · rw [if_pos ((bv_lt_iff b a).mpr h), sub_ok a b (Nat.le_of_lt h)]
  · rw [if_neg (fun c => h ((bv_lt_iff b a).mp c)),
      Arith.sub_eq_zero_of_le a.toNat b.toNat (Nat.le_of_not_lt h)]

/-- The larger of two words. -/
theorem cache_max_u64_refines (a b : Std.U64) :
    cache_max_u64 a b = ok (BitVec.ofNat 64 (max a.toNat b.toNat)) := by
  unfold cache_max_u64
  by_cases h : b.toNat ≤ a.toNat
  · rw [if_pos ((bv_le_iff b a).mpr h), nat_max_def]
    by_cases h2 : a.toNat ≤ b.toNat
    · rw [if_pos h2, ofNat_toNat_eq b]
      exact congrArg ok (BitVec.eq_of_toNat_eq (Nat.le_antisymm h2 h))
    · rw [if_neg h2, ofNat_toNat_eq a]
  · rw [if_neg (fun c => h ((bv_le_iff b a).mp c)), nat_max_def,
      if_pos (Nat.le_of_lt (Nat.lt_of_not_le h)), ofNat_toNat_eq b]

/-- `now + f` saturated at the maximum word. -/
theorem cache_clamp_add_refines (now f : Std.U64) :
    cache_clamp_add now f = ok (BitVec.ofNat 64 (min (now.toNat + f.toNat) (2 ^ 64 - 1))) := by
  have hnow : now.toNat ≤ 18446744073709551615 := Nat.le_of_lt_succ now.isLt
  have hroom := sub_ok (BitVec.ofNat 64 18446744073709551615) now hnow
  rw [ofNat_lit 64 18446744073709551615 (by decide)] at hroom
  unfold cache_clamp_add
  rw [hroom, ok_bind]
  try dsimp only
  by_cases hf : f.toNat ≤ 18446744073709551615 - now.toNat
  · have hsum : now.toNat + f.toNat ≤ 18446744073709551615 := by
      calc now.toNat + f.toNat ≤ now.toNat + (18446744073709551615 - now.toNat) :=
            Nat.add_le_add_left hf _
        _ = 18446744073709551615 := by
            rw [Nat.add_comm]
            exact Arith.sub_add_cancel _ _ hnow
    rw [if_pos ((bv_le_ofNat_right f (Nat.lt_of_le_of_lt (Nat.sub_le _ _) (by decide))).mpr hf),
      add_ok now f (Nat.lt_of_le_of_lt hsum (by decide)), nat_min_def, if_pos hsum]
  · have hgt : 18446744073709551615 < now.toNat + f.toNat := by
      have h1 : 18446744073709551615 - now.toNat < f.toNat := Nat.lt_of_not_le hf
      have h2 := Nat.add_lt_add_left h1 now.toNat
      have e : now.toNat + (18446744073709551615 - now.toNat) = 18446744073709551615 := by
        rw [Nat.add_comm]
        exact Arith.sub_add_cancel _ _ hnow
      rw [e] at h2
      exact h2
    rw [if_neg (fun c => hf ((bv_le_ofNat_right f (Nat.lt_of_le_of_lt (Nat.sub_le _ _)
      (by decide))).mp c)), nat_min_def, if_neg (Nat.not_le_of_gt hgt)]

/-- The apparent age from `Date`: `now - date` when the header is present and not ahead of the
    clock, else 0. -/
theorem cache_apparent_age_refines (now date : Std.U64) (hd : Bool) :
    cache_apparent_age now hd date = ok (BitVec.ofNat 64 (match optOf hd date with
      | some d => now.toNat - d
      | none => 0)) := by
  unfold cache_apparent_age
  by_cases hd' : hd = true
  · have hopt : optOf hd date = some date.toNat := by
      unfold optOf
      rw [if_pos hd']
    rw [if_pos hd', hopt]
    show _ = ok (BitVec.ofNat 64 (now.toNat - date.toNat))
    by_cases h : date.toNat ≤ now.toNat
    · rw [if_pos ((bv_le_iff date now).mpr h), sub_ok now date h]
    · rw [if_neg (fun c => h ((bv_le_iff date now).mp c)),
        Arith.sub_eq_zero_of_le now.toNat date.toNat (Nat.le_of_lt (Nat.lt_of_not_le h))]
  · have hopt : optOf hd date = none := by
      unfold optOf
      rw [if_neg hd']
    rw [if_neg hd', hopt]

private theorem max_lt64 {x y : Nat} (hx : x < 2 ^ 64) (hy : y < 2 ^ 64) : max x y < 2 ^ 64 := by
  rw [nat_max_def]
  by_cases h : x ≤ y
  · rw [if_pos h]
    exact hy
  · rw [if_neg h]
    exact hx

/-- The apparent age is a 64-bit word. -/
private theorem apparentN_lt (now d : Std.U64) (hd : Bool) :
    (match optOf hd d with
      | some x => now.toNat - x
      | none => 0) < 2 ^ 64 := by
  cases hd
  · show (match (none : Option Nat) with
      | some x => now.toNat - x
      | none => 0) < 2 ^ 64
    exact (by decide : (0 : Nat) < 2 ^ 64)
  · show (match (some d.toNat : Option Nat) with
      | some x => now.toNat - x
      | none => 0) < 2 ^ 64
    exact Nat.lt_of_le_of_lt (Nat.sub_le _ _) now.isLt

/-- A maximum-age response expires `max-age` after receipt, less the response age. -/
theorem cache_expires_at_max_age (now mx d e age : Std.U64) (he hd : Bool) :
    cache_expires_at now true mx he e hd d age = ok (true, BitVec.ofNat 64
      (min (now.toNat + (mx.toNat - max (match optOf hd d with
        | some x => now.toNat - x
        | none => 0) age.toNat)) (2 ^ 64 - 1))) := by
  have hA := apparentN_lt now d hd
  have hM : max (match optOf hd d with
      | some x => now.toNat - x
      | none => 0) age.toNat < 2 ^ 64 :=
    max_lt64 hA age.isLt
  have hb : mx.toNat - max (match optOf hd d with
      | some x => now.toNat - x
      | none => 0) age.toNat < 2 ^ 64 :=
    Nat.lt_of_le_of_lt (Nat.sub_le _ _) mx.isLt
  unfold cache_expires_at
  rw [cache_apparent_age_refines, ok_bind, cache_max_u64_refines, ok_bind,
    ofNat_lit 64 _ hA]
  by_cases hdt : hd = true
  · rw [if_pos hdt, ok_bind]
    try dsimp only
    rw [if_pos rfl, ok_bind]
    try dsimp only
    rw [if_pos rfl, cache_sat_sub_refines, ok_bind, ofNat_lit 64 _ hM]
    try dsimp only
    rw [cache_clamp_add_refines, ok_bind, ofNat_lit 64 _ hb]
  · rw [if_neg hdt, ok_bind]
    try dsimp only
    rw [if_pos rfl, ok_bind]
    try dsimp only
    rw [if_pos rfl, cache_sat_sub_refines, ok_bind, ofNat_lit 64 _ hM]
    try dsimp only
    rw [cache_clamp_add_refines, ok_bind, ofNat_lit 64 _ hb]

/-! ### The complete expiry instant (RFC 9111 4.2.1, spec `expiresAt`)

The kernel's `cache_expires_at` takes `max-age` first, then `Expires` minus the `Date`
(or the receipt time), and subtracts the response age in both branches. The lemmas below
evaluate each branch; `cache_expires_at_refines` combines them with the spec. -/

/-- The tail of the kernel: `now + (lifetime - response age)`, saturated, with the flag. -/
private theorem cache_tail (now L R : Std.U64) :
    (do let f ← cache_sat_sub L R
        let i ← cache_clamp_add now f
        ok (true, i) : Result (Bool × Std.U64)) =
      ok (true, BitVec.ofNat 64 (min (now.toNat + (L.toNat - R.toNat)) (2 ^ 64 - 1))) := by
  have hL : L.toNat - R.toNat < 2 ^ 64 := Nat.lt_of_le_of_lt (Nat.sub_le _ _) L.isLt
  rw [cache_sat_sub_refines, ok_bind]
  try dsimp only
  rw [cache_clamp_add_refines, ok_bind, ofNat_lit 64 _ hL]

/-- Apparent age with a `Date` (not ahead of the clock): `now - date`. -/
private theorem cache_apparent_true (now d : Std.U64) :
    cache_apparent_age now true d = ok (BitVec.ofNat 64 (now.toNat - d.toNat)) := by
  rw [cache_apparent_age_refines]
  rfl

/-- Apparent age without a `Date`: 0. -/
private theorem cache_apparent_false (now d : Std.U64) :
    cache_apparent_age now false d = ok 0#u64 := by
  rw [cache_apparent_age_refines]
  rfl

/-- The response age with a `Date`: the larger of the apparent age and `Age`. -/
private theorem cache_response_true (now d age : Std.U64) :
    cache_max_u64 (BitVec.ofNat 64 (now.toNat - d.toNat)) age =
      ok (BitVec.ofNat 64 (max (now.toNat - d.toNat) age.toNat)) := by
  have hA : now.toNat - d.toNat < 2 ^ 64 := Nat.lt_of_le_of_lt (Nat.sub_le _ _) now.isLt
  rw [cache_max_u64_refines, ofNat_lit 64 _ hA]

/-- The response age without a `Date`: the larger of 0 and `Age`. -/
private theorem cache_response_false (age : Std.U64) :
    cache_max_u64 0#u64 age = ok (BitVec.ofNat 64 (max 0 age.toNat)) := by
  rw [cache_max_u64_refines]
  rfl

/-- `Expires` with a `Date`, and no `max-age`. -/
private theorem cache_expires_true (now mx e d age : Std.U64) :
    cache_expires_at now false mx true e true d age = ok (true, BitVec.ofNat 64
      (min (now.toNat + ((e.toNat - d.toNat) - max (now.toNat - d.toNat) age.toNat))
        (2 ^ 64 - 1))) := by
  have hF : ¬ (false = true) := Bool.false_ne_true
  have hLd : e.toNat - d.toNat < 2 ^ 64 := Nat.lt_of_le_of_lt (Nat.sub_le _ _) e.isLt
  have hR : max (now.toNat - d.toNat) age.toNat < 2 ^ 64 :=
    max_lt64 (Nat.lt_of_le_of_lt (Nat.sub_le _ _) now.isLt) age.isLt
  unfold cache_expires_at
  rw [cache_apparent_true, ok_bind, cache_response_true, ok_bind]
  try dsimp only
  rw [if_pos rfl, ok_bind]
  try dsimp only
  rw [if_neg hF, cache_sat_sub_refines, ok_bind]
  try dsimp only
  have key := cache_tail now (BitVec.ofNat 64 (e.toNat - d.toNat))
    (BitVec.ofNat 64 (max (now.toNat - d.toNat) age.toNat))
  rw [ofNat_lit 64 _ hLd, ofNat_lit 64 _ hR] at key
  exact key

/-- `Expires` without a `Date`: the lifetime is measured from receipt. -/
private theorem cache_expires_false (now mx e d age : Std.U64) :
    cache_expires_at now false mx true e false d age = ok (true, BitVec.ofNat 64
      (min (now.toNat + ((e.toNat - now.toNat) - max 0 age.toNat)) (2 ^ 64 - 1))) := by
  have hF : ¬ (false = true) := Bool.false_ne_true
  have hLd : e.toNat - now.toNat < 2 ^ 64 := Nat.lt_of_le_of_lt (Nat.sub_le _ _) e.isLt
  have hR : max 0 age.toNat < 2 ^ 64 := max_lt64 (by decide) age.isLt
  unfold cache_expires_at
  rw [cache_apparent_false, ok_bind, cache_response_false, ok_bind]
  try dsimp only
  rw [if_neg hF, ok_bind]
  try dsimp only
  rw [if_neg hF, cache_sat_sub_refines, ok_bind]
  try dsimp only
  have key := cache_tail now (BitVec.ofNat 64 (e.toNat - now.toNat))
    (BitVec.ofNat 64 (max 0 age.toNat))
  rw [ofNat_lit 64 _ hLd, ofNat_lit 64 _ hR] at key
  exact key

/-- No `max-age` and no `Expires`: no expiry, with a `Date`. -/
private theorem cache_none_true (now mx e d age : Std.U64) :
    cache_expires_at now false mx false e true d age = ok (false, 0#u64) := by
  have hF : ¬ (false = true) := Bool.false_ne_true
  unfold cache_expires_at
  rw [cache_apparent_true, ok_bind, cache_response_true, ok_bind]
  try dsimp only
  rw [if_pos rfl, ok_bind]
  try dsimp only
  rw [if_neg hF, cache_sat_sub_refines, ok_bind]
  try dsimp only
  rfl

/-- No `max-age` and no `Expires`: no expiry, without a `Date`. -/
private theorem cache_none_false (now mx e d age : Std.U64) :
    cache_expires_at now false mx false e false d age = ok (false, 0#u64) := by
  have hF : ¬ (false = true) := Bool.false_ne_true
  unfold cache_expires_at
  rw [cache_apparent_false, ok_bind, cache_response_false, ok_bind]
  try dsimp only
  rw [if_neg hF, ok_bind]
  try dsimp only
  rw [if_neg hF, cache_sat_sub_refines, ok_bind]
  try dsimp only
  rfl

/-- The kernel's expiry instant agrees with the RFC 9111 4.2.1 specification on every
    input: the first component is whether the spec gives an expiry, and the second is the
    expiry saturated at the largest word. -/
theorem cache_expires_at_refines (now mx e d age : Std.U64) (hm he hd : Bool) :
    cache_expires_at now hm mx he e hd d age = ok (match expiresAt now.toNat
        (optOf hm mx) (optOf he e) (optOf hd d) age.toNat with
      | none => (false, 0#u64)
      | some x => (true, BitVec.ofNat 64 (min x (2 ^ 64 - 1)))) := by
  cases hm
  · cases he
    · cases hd
      · rw [cache_none_false]
        rfl
      · rw [cache_none_true]
        rfl
    · cases hd
      · rw [cache_expires_false]
        rfl
      · rw [cache_expires_true]
        rfl
  · rw [cache_expires_at_max_age]
    cases hd <;> rfl

/-- Worked example: `Expires` 60 s after a `Date` 10 s before receipt, with `Age: 20`,
    leaves 40 s of freshness, so the instant is 140000 ms. -/
theorem cache_kernel_expires_counts_age :
    cache_expires_at 100000#u64 false 0#u64 true 150000#u64 true 90000#u64 20000#u64 =
      ok (true, 140000#u64) := by
  rw [cache_expires_true]
  rfl

/-! ## WebMCP plan acceptance (`src/webmcp`; kernels in `proof/extract_algebra.rs`)

Each kernel takes the observations production makes. A word's `toNat` is the `.val` of
the specification, and `MoliSpec.WebMCP` states what each decision means. -/

private theorem and_false' (x : Bool) : (x && false) = false := by
  cases x <;> rfl

private theorem bv_decide_eq {w : Nat} (x y : BitVec w) :
    decide (x = y) = decide (x.toNat = y.toNat) := by
  by_cases e : x = y
  · rw [decide_eq_true e, decide_eq_true (congrArg BitVec.toNat e)]
  · rw [decide_eq_false e, decide_eq_false (fun h => e (BitVec.eq_of_toNat_eq h))]

private theorem decide_lt_lit {w k : Nat} (x : BitVec w) (hk : k < 2 ^ w) :
    decide (x < BitVec.ofNat w k) = decide (x.toNat < k) := by
  have e : (x < BitVec.ofNat w k) ↔ x.toNat < k :=
    (bv_lt_iff x (BitVec.ofNat w k)).trans (by rw [ofNat_lit w k hk])
  by_cases h : x < BitVec.ofNat w k
  · rw [decide_eq_true h, decide_eq_true (e.mp h)]
  · rw [decide_eq_false h, decide_eq_false (fun h2 => h (e.mpr h2))]

private theorem decide_le_lit {w k : Nat} (x : BitVec w) (hk : k < 2 ^ w) :
    decide (x ≤ BitVec.ofNat w k) = decide (x.toNat ≤ k) := by
  have e : (x ≤ BitVec.ofNat w k) ↔ x.toNat ≤ k :=
    (bv_le_iff x (BitVec.ofNat w k)).trans (by rw [ofNat_lit w k hk])
  by_cases h : x ≤ BitVec.ofNat w k
  · rw [decide_eq_true h, decide_eq_true (e.mp h)]
  · rw [decide_eq_false h, decide_eq_false (fun h2 => h (e.mpr h2))]

/-- A supported kind is a code below 8 (`ControlKind.ofCode` maps 8 and up to unsupported). -/
private theorem ofCode_supported : ∀ n : Nat,
    WebMCP.kindSupported (WebMCP.ControlKind.ofCode n) = decide (n < 8)
  | 0 => rfl
  | 1 => rfl
  | 2 => rfl
  | 3 => rfl
  | 4 => rfl
  | 5 => rfl
  | 6 => rfl
  | 7 => rfl
  | k + 8 => Eq.trans rfl (decide_eq_false (Nat.not_lt.mpr (Nat.le_add_left 8 k))).symm

/-- `readonly` applies to codes 0 and 1 only. -/
private theorem ofCode_readonly : ∀ n : Nat,
    WebMCP.readonlyApplies (WebMCP.ControlKind.ofCode n) = decide (n ≤ 1)
  | 0 => rfl
  | 1 => rfl
  | 2 => rfl
  | 3 => rfl
  | 4 => rfl
  | 5 => rfl
  | 6 => rfl
  | 7 => rfl
  | k + 8 => Eq.trans rfl
      (decide_eq_false (Nat.not_le.mpr (Nat.lt_of_lt_of_le (by decide) (Nat.le_add_left 8 k)))).symm

/-- `required` applies to codes 0 to 4 only. -/
private theorem ofCode_required : ∀ n : Nat,
    WebMCP.requiredApplies (WebMCP.ControlKind.ofCode n) = decide (n ≤ 4)
  | 0 => rfl
  | 1 => rfl
  | 2 => rfl
  | 3 => rfl
  | 4 => rfl
  | 5 => rfl
  | 6 => rfl
  | 7 => rfl
  | k + 8 => Eq.trans rfl
      (decide_eq_false (Nat.not_le.mpr (Nat.lt_of_lt_of_le (by decide) (Nat.le_add_left 8 k)))).symm

/-- A word compared with a literal, as naturals: the literal is at most the word. -/
private theorem lit_le_iff {w k : Nat} (x : BitVec w) (hk : k < 2 ^ w) :
    BitVec.ofNat w k ≤ x ↔ k ≤ x.toNat :=
  (bv_le_iff (BitVec.ofNat w k) x).trans (by rw [ofNat_lit w k hk])

/-- A word at most a literal, as naturals. -/
private theorem le_lit_iff {w k : Nat} (x : BitVec w) (hk : k < 2 ^ w) :
    x ≤ BitVec.ofNat w k ↔ x.toNat ≤ k :=
  (bv_le_iff x (BitVec.ofNat w k)).trans (by rw [ofNat_lit w k hk])

/-- Theorem K1: the extracted `webmcp_control_eligible` is `eligible`, for every input. -/
theorem webmcp_control_eligible_refines (k : Std.U8) (d r req : Bool) :
    webmcp_control_eligible k d r = ok (WebMCP.eligible
      { kind := WebMCP.ControlKind.ofCode k.toNat, disabled := d, readonly := r,
        required := req }) := by
  have hs := ofCode_supported k.toNat
  have hr := ofCode_readonly k.toNat
  unfold webmcp_control_eligible
  unfold WebMCP.eligible
  show _ = ok (WebMCP.kindSupported (WebMCP.ControlKind.ofCode k.toNat) && !d &&
    !(r && WebMCP.readonlyApplies (WebMCP.ControlKind.ofCode k.toNat)))
  rw [hs, hr]
  by_cases hk8 : k ≥ 8#u8
  · have f8 : decide (k.toNat < 8) = false :=
      decide_eq_false (fun h => Nat.not_le.mpr h ((lit_le_iff k (by decide)).mp hk8))
    rw [if_pos hk8, f8]
    rfl
  · have t8 : decide (k.toNat < 8) = true :=
      decide_eq_true (Nat.not_le.mp (fun h => hk8 ((lit_le_iff k (by decide)).mpr h)))
    rw [if_neg hk8, t8]
    by_cases hk1 : k ≤ 1#u8
    · rw [decide_eq_true ((le_lit_iff k (by decide)).mp hk1)]
      cases d <;> cases r <;> (try rw [if_pos hk1]) <;> rfl
    · rw [decide_eq_false (fun h => hk1 ((le_lit_iff k (by decide)).mpr h))]
      cases d <;> cases r <;> (try rw [if_neg hk1]) <;> rfl

/-- Theorem K2: the extracted `webmcp_required_applies` is `requiredApplies`. -/
theorem webmcp_required_applies_refines (k : Std.U8) :
    webmcp_required_applies k = ok (WebMCP.requiredApplies (WebMCP.ControlKind.ofCode k.toNat)) := by
  unfold webmcp_required_applies
  rw [ofCode_required, decide_le_lit k (by decide)]

/-- Theorem K3: the extracted `webmcp_entry_accept` is `entryFields`. -/
theorem webmcp_entry_accept_refines (known valueOk : Bool) :
    webmcp_entry_accept known valueOk = ok (WebMCP.entryFields known valueOk) := by
  cases known <;> cases valueOk <;> rfl

/-- Theorem K4: the extracted `webmcp_choice_accept` is `choiceFields` over the counts. -/
theorem webmcp_choice_accept_refines (m : Bool) (c d h : Std.U64) :
    webmcp_choice_accept m c d h = ok (WebMCP.choiceFields m c.toNat d.toNat h.toNat) := by
  unfold webmcp_choice_accept webmcp_values_unique WebMCP.choiceFields
  cases m
  · show (if c = 1#u64 then ok (decide (h = 1#u64)) else ok false) =
      ok (decide (c.toNat = 1) && decide (h.toNat = 1))
    rw [bv_decide_eq h 1#u64]
    by_cases hc : c = 1#u64
    · have e1 : decide (c.toNat = 1) = true := decide_eq_true (congrArg BitVec.toNat hc)
      rw [if_pos hc, e1]
      rfl
    · have e1 : decide (c.toNat = 1) = false :=
        decide_eq_false (fun e => hc (BitVec.eq_of_toNat_eq (e.trans rfl)))
      rw [if_neg hc, e1]
      rfl
  · show (let b := decide (d = c); if b = true then ok (decide (h = c)) else ok false) =
      ok (decide (d.toNat = c.toNat) && decide (h.toNat = c.toNat))
    rw [bv_decide_eq d c, bv_decide_eq h c]
    cases decide (d.toNat = c.toNat) <;> rfl

/-- Theorem K5: the extracted `webmcp_value_missing` is `missingFields`, for every input. -/
private theorem missingFields_tail (n : Nat) (e c p : Bool) (u : Nat) (h : 6 ≤ n) :
    WebMCP.missingFields n e c p u = true := by
  match n, h with
  | 0, h => exact absurd h (by decide)
  | 1, h => exact absurd h (by decide)
  | 2, h => exact absurd h (by decide)
  | 3, h => exact absurd h (by decide)
  | 4, h => exact absurd h (by decide)
  | 5, h => exact absurd h (by decide)
  | k + 6, _ => rfl

private theorem shape_cases (n : Nat) (h : n < 6) :
    n = 0 ∨ n = 1 ∨ n = 2 ∨ n = 3 ∨ n = 4 ∨ n = 5 :=
  (by decide : ∀ n, n < 6 → n = 0 ∨ n = 1 ∨ n = 2 ∨ n = 3 ∨ n = 4 ∨ n = 5) n h

private theorem bne_zero_eq (u : Std.U64) : (u != 0#u64) = !decide (u.toNat = 0) := by
  show (!decide (u = 0#u64)) = _
  rw [bv_decide_eq u 0#u64]
  rfl

theorem webmcp_value_missing_refines (s : Std.U8) (e c p : Bool) (u : Std.U64) :
    webmcp_value_missing s e c p u = ok (WebMCP.missingFields s.toNat e c p u.toNat) := by
  unfold webmcp_value_missing
  rcases Nat.lt_or_ge s.toNat 6 with hs | hs
  · rcases shape_cases s.toNat hs with h | h | h | h | h | h
    · have q : s = 0#u8 := BitVec.eq_of_toNat_eq (h.trans rfl)
      subst q
      rfl
    · have q : s = 1#u8 := BitVec.eq_of_toNat_eq (h.trans rfl)
      subst q
      cases c <;> rfl
    · have q : s = 2#u8 := BitVec.eq_of_toNat_eq (h.trans rfl)
      subst q
      cases p <;> rfl
    · have q : s = 3#u8 := BitVec.eq_of_toNat_eq (h.trans rfl)
      subst q
      cases c <;> rfl
    · have q : s = 4#u8 := BitVec.eq_of_toNat_eq (h.trans rfl)
      subst q
      rfl
    · have q : s = 5#u8 := BitVec.eq_of_toNat_eq (h.trans rfl)
      subst q
      show ok (u != 0#u64) = ok (!decide (u.toNat = 0))
      rw [bne_zero_eq]
  · have n0 : ¬ s = 0#u8 := fun q => by rw [q] at hs; exact absurd hs (by decide)
    have n1 : ¬ s = 1#u8 := fun q => by rw [q] at hs; exact absurd hs (by decide)
    have n2 : ¬ s = 2#u8 := fun q => by rw [q] at hs; exact absurd hs (by decide)
    have n3 : ¬ s = 3#u8 := fun q => by rw [q] at hs; exact absurd hs (by decide)
    have n4 : ¬ s = 4#u8 := fun q => by rw [q] at hs; exact absurd hs (by decide)
    have n5 : ¬ s = 5#u8 := fun q => by rw [q] at hs; exact absurd hs (by decide)
    rw [if_neg n0, if_neg n1, if_neg n2, if_neg n3, if_neg n4, if_neg n5,
      missingFields_tail _ _ _ _ _ hs]

/-- Theorem K6: the extracted `webmcp_required_met` is `requiredMet`. -/
theorem webmcp_required_met_refines (r p m : Bool) :
    webmcp_required_met r p m = ok (WebMCP.requiredMet r p m) := by
  cases r <;> cases p <;> cases m <;> rfl

/-- Theorem K7: the extracted `webmcp_submit_allowed` is `submitFields`. -/
theorem webmcp_submit_allowed_refines (nv : Bool) (n : Std.U64) :
    webmcp_submit_allowed nv n = ok (WebMCP.submitFields nv n.toNat) := by
  unfold webmcp_submit_allowed WebMCP.submitFields
  cases nv
  · show ok (decide (n = 0#u64)) = ok (false || decide (n.toNat = 0))
    rw [bv_decide_eq n 0#u64]
    rfl
  · rfl

/-! ### Rejections the kernels make

Each statement is an instance of the refinement theorems above, read as the plan decision. -/

/-- An argument naming no parameter is rejected (`entryFields false`). -/
theorem webmcp_kernel_unknown_rejected (v : Bool) : webmcp_entry_accept false v = ok false :=
  rfl

/-- An offered-value failure rejects a multiple choice, and a single choice must be offered. -/
theorem webmcp_kernel_unoffered_rejected (c d h : Std.U64) :
    (h.toNat ≠ c.toNat → webmcp_choice_accept true c d h = ok false) ∧
    (h.toNat ≠ 1 → webmcp_choice_accept false c d h = ok false) := by
  constructor
  · intro hne
    rw [webmcp_choice_accept_refines]
    show ok (decide (d.toNat = c.toNat) && decide (h.toNat = c.toNat)) = ok false
    rw [decide_eq_false hne, and_false']
  · intro hne
    rw [webmcp_choice_accept_refines]
    show ok (decide (c.toNat = 1) && decide (h.toNat = 1)) = ok false
    rw [decide_eq_false hne, and_false']

/-- A repeated value rejects a multiple choice. -/
theorem webmcp_kernel_duplicate_rejected (c d h : Std.U64) (hne : d.toNat ≠ c.toNat) :
    webmcp_choice_accept true c d h = ok false := by
  rw [webmcp_choice_accept_refines]
  show ok (decide (d.toNat = c.toNat) && decide (h.toNat = c.toNat)) = ok false
  rw [decide_eq_false hne]
  rfl

/-- A required lone checkbox left unchecked is missing, so the required rule rejects it. -/
theorem webmcp_kernel_required_flag_unchecked_rejected (e p : Bool) (u : Std.U64) :
    webmcp_value_missing 1#u8 e false p u = ok true ∧
      webmcp_required_met true true true = ok false := by
  constructor
  · rw [webmcp_value_missing_refines]
    rfl
  · rfl

/-- An absent required parameter is rejected whatever its missing observation. -/
theorem webmcp_kernel_required_absent_rejected (m : Bool) :
    webmcp_required_met true false m = ok false :=
  rfl

/-- A required checkbox group with an unchecked required member is missing. -/
theorem webmcp_kernel_checkbox_unmet_rejected (e c p : Bool) (u : Std.U64) (h : u.toNat ≠ 0) :
    webmcp_value_missing 5#u8 e c p u = ok true := by
  rw [webmcp_value_missing_refines]
  show ok (!decide (u.toNat = 0)) = ok true
  rw [decide_eq_false h]
  rfl

/-- A required select whose placeholder is chosen is missing. -/
theorem webmcp_kernel_placeholder_missing (c : Bool) (u : Std.U64) :
    webmcp_value_missing 2#u8 true c true u = ok true := by
  rw [webmcp_value_missing_refines]
  rfl

/-- A disabled control is never eligible. -/
theorem webmcp_kernel_disabled_ineligible (k : Std.U8) (r : Bool) :
    webmcp_control_eligible k true r = ok false := by
  unfold webmcp_control_eligible
  split <;> rfl

/-- `required` does not apply to hidden, range, color or unsupported controls. -/
theorem webmcp_kernel_required_inapplicable :
    (webmcp_required_applies 5#u8 = ok false ∧ webmcp_required_applies 6#u8 = ok false ∧
      webmcp_required_applies 7#u8 = ok false) ∧
    (∀ k : Std.U8, 8 ≤ k.toNat → webmcp_required_applies k = ok false) := by
  refine ⟨⟨rfl, rfl, rfl⟩, ?_⟩
  intro k hk
  rw [webmcp_required_applies_refines, ofCode_required,
    decide_eq_false (Nat.not_le.mpr (Nat.lt_of_lt_of_le (by decide) hk))]

/-- `readonly` excludes no kind it does not apply to: codes 2 to 7 stay eligible. -/
theorem webmcp_kernel_readonly_inert (k : Std.U8) (lo : 2 ≤ k.toNat) (hi : k.toNat ≤ 7) :
    webmcp_control_eligible k false true = ok true := by
  rw [webmcp_control_eligible_refines k false true false]
  have hs : WebMCP.kindSupported (WebMCP.ControlKind.ofCode k.toNat) = true := by
    rw [ofCode_supported, decide_eq_true (Nat.lt_of_le_of_lt hi (by decide))]
  have hr : WebMCP.readonlyApplies (WebMCP.ControlKind.ofCode k.toNat) = false := by
    rw [ofCode_readonly, decide_eq_false (Nat.not_le.mpr (Nat.lt_of_lt_of_le (by decide) lo))]
  rw [WebMCP.webmcp_readonly_inert _ rfl hr hs]

/-- A submission with a missing required control is refused while validation is on. -/
theorem webmcp_kernel_submit_blocked (n : Std.U64) (h : n.toNat ≠ 0) :
    webmcp_submit_allowed false n = ok false := by
  rw [webmcp_submit_allowed_refines]
  show ok (false || decide (n.toNat = 0)) = ok false
  rw [decide_eq_false h]
  rfl

/-- The single-choice kernel decides membership in the enabled choices. -/
theorem webmcp_choice_kernel_single (o : List WebMCP.Text) (t : WebMCP.Text) :
    webmcp_choice_accept false 1#u64 1#u64 (BitVec.ofNat 64 (WebMCP.hits o [t])) =
      ok (WebMCP.memB t o) := by
  have hl : [t].length ≤ 1 := Nat.le_refl 1
  have hlt : WebMCP.hits o [t] < 2 ^ 64 :=
    Nat.lt_of_le_of_lt (Nat.le_trans (WebMCP.hits_le o [t]) hl) (by decide)
  rw [webmcp_choice_accept_refines, ofNat_lit 64 _ hlt, WebMCP.choice_single_fields o t]
  rfl

/-- The single-choice kernel decides the select and radio rules of `argOk`. -/
theorem webmcp_choice_kernel_single_arg (o : List WebMCP.Text) (ph : Bool)
    (t : WebMCP.Text) (b : Option Bool) :
    webmcp_choice_accept false 1#u64 1#u64 (BitVec.ofNat 64 (WebMCP.hits o [t])) =
        ok (WebMCP.argOk (.select o ph) (.scalar t b)) ∧
    webmcp_choice_accept false 1#u64 1#u64 (BitVec.ofNat 64 (WebMCP.hits o [t])) =
        ok (WebMCP.argOk (.radio o) (.scalar t b)) := by
  rw [webmcp_choice_kernel_single o t]
  exact ⟨rfl, rfl⟩

/-- The multiple-choice kernel decides membership and uniqueness for a select and a
    checkbox group. -/
theorem webmcp_choice_kernel_multi (o req : List WebMCP.Text) (vs : List WebMCP.Text)
    (hvs : vs.length < 2 ^ 64) :
    webmcp_choice_accept true (BitVec.ofNat 64 vs.length)
        (BitVec.ofNat 64 (WebMCP.distinctCount vs)) (BitVec.ofNat 64 (WebMCP.hits o vs)) =
      ok (WebMCP.argOk (.multiSelect o) (.array vs)) ∧
    webmcp_choice_accept true (BitVec.ofNat 64 vs.length)
        (BitVec.ofNat 64 (WebMCP.distinctCount vs)) (BitVec.ofNat 64 (WebMCP.hits o vs)) =
      ok (WebMCP.argOk (.checkboxes o req) (.array vs)) := by
  have hd : WebMCP.distinctCount vs < 2 ^ 64 :=
    Nat.lt_of_le_of_lt (WebMCP.distinctCount_le vs) hvs
  have hh : WebMCP.hits o vs < 2 ^ 64 :=
    Nat.lt_of_le_of_lt (WebMCP.hits_le o vs) hvs
  have key : webmcp_choice_accept true (BitVec.ofNat 64 vs.length)
      (BitVec.ofNat 64 (WebMCP.distinctCount vs)) (BitVec.ofNat 64 (WebMCP.hits o vs)) =
      ok (WebMCP.choiceFields true vs.length (WebMCP.distinctCount vs) (WebMCP.hits o vs)) := by
    rw [webmcp_choice_accept_refines, ofNat_lit 64 _ hvs, ofNat_lit 64 _ hd, ofNat_lit 64 _ hh]
  have ms := WebMCP.choice_multi_fields o vs
  refine ⟨?_, ?_⟩
  · rw [key]
    exact congrArg ok ms.symm
  · rw [key]
    exact congrArg ok ms.symm


/-! ## Proxied transfers and the robots gate (`MoliSpec.RobotsGate`)

`proxy_transfer_outcome` decides what one proxied robots.txt transfer denotes, and
`robots_permits` decides whether a verdict lets a request through. Production
(`src/fetch.rs::proxy_fetch`, `src/fetch/native/robots_policy.rs`) calls both. -/

/-- The kernel's encoding of an outcome: 0 for a response, 1 for no definitive answer,
    2 for the redirect limit. -/
def outcomeCode : RobotsOutcome → Std.U8
  | .response _ => 0#u8
  | .unreachable => 1#u8
  | .redirectLimit => 2#u8

/-- The verdict a `robots_permits` encoding denotes: 0 rules, 1 allow all, otherwise
    disallow all. -/
def decodeVerdict (v : Std.U8) : RobotsVerdict :=
  if v = 0#u8 then .rules else if v = 1#u8 then .allowAll else .disallowAll

private theorem u8_one_ne_zero : ¬ (1#u8 = 0#u8) := by decide
private theorem u8_two_ne_zero : ¬ (2#u8 = 0#u8) := by decide
private theorem u8_two_ne_one : ¬ (2#u8 = 1#u8) := by decide

private theorem decodeVerdict_of_zero {v : Std.U8} (h : v = 0#u8) :
    decodeVerdict v = .rules := by
  unfold decodeVerdict
  exact if_pos h

private theorem decodeVerdict_of_one {v : Std.U8} (h0 : ¬ v = 0#u8) (h : v = 1#u8) :
    decodeVerdict v = .allowAll := by
  unfold decodeVerdict
  rw [if_neg h0]
  exact if_pos h

private theorem decodeVerdict_of_other {v : Std.U8} (h0 : ¬ v = 0#u8) (h1 : ¬ v = 1#u8) :
    decodeVerdict v = .disallowAll := by
  unfold decodeVerdict
  rw [if_neg h0, if_neg h1]

/-- The encoding is inverted by `decodeVerdict`. -/
theorem decodeVerdict_verdictCode (v : RobotsVerdict) : decodeVerdict (verdictCode v) = v := by
  cases v with
  | rules => exact decodeVerdict_of_zero rfl
  | allowAll => exact decodeVerdict_of_one u8_one_ne_zero rfl
  | disallowAll => exact decodeVerdict_of_other u8_two_ne_zero u8_two_ne_one

private theorem verdictCode_eq_zero {v : RobotsVerdict} (h : verdictCode v = 0#u8) :
    v = .rules := by
  cases v with
  | rules => rfl
  | allowAll => exact absurd h u8_one_ne_zero
  | disallowAll => exact absurd h u8_two_ne_zero

private theorem decodeOutcome_zero (s : Std.U32) : decodeOutcome 0#u8 s = .response s.toNat := by
  unfold decodeOutcome
  exact if_pos rfl

private theorem decodeOutcome_one (s : Std.U32) : decodeOutcome 1#u8 s = .unreachable := by
  unfold decodeOutcome
  rw [if_neg u8_one_ne_zero]
  exact if_pos rfl

/-- Theorem T1: the extracted `proxy_transfer_outcome` denotes exactly the specification's
    `transferOutcome`, for every completion flag and every status word. -/
theorem proxy_transfer_outcome_refines (c : Bool) (code : Std.U32) :
    proxy_transfer_outcome c code =
      ok (outcomeCode (RobotsGate.transferOutcome c code.toNat)) := by
  have e100 : (100#u32 : Std.U32).toNat = 100 := rfl
  have e407 : (407#u32 : Std.U32).toNat = 407 := rfl
  have e599 : (599#u32 : Std.U32).toNat = 599 := rfl
  unfold proxy_transfer_outcome RobotsGate.transferOutcome
  by_cases hP : c = true ∧ 100 ≤ code.toNat ∧ code.toNat ≤ 599 ∧ code.toNat ≠ 407
  · obtain ⟨hc, h1, h2, h3⟩ := hP
    rw [if_pos (⟨hc, h1, h2, h3⟩ : c = true ∧ 100 ≤ code.toNat ∧ code.toNat ≤ 599 ∧ code.toNat ≠ 407),
      if_pos hc, if_pos ((ge_lit code 100#u32).mpr (e100 ▸ h1)),
      if_pos ((le_lit code 599#u32).mpr (e599 ▸ h2)),
      if_pos ((bne_true_iff code 407#u32).mpr
        (fun e => h3 ((congrArg BitVec.toNat e).trans e407)))]
    rfl
  · rw [if_neg hP]
    show (if c = true then _ else _) = ok 1#u8
    by_cases hc : c = true
    · rw [if_pos hc]
      by_cases h1 : 100 ≤ code.toNat
      · rw [if_pos ((ge_lit code 100#u32).mpr (e100 ▸ h1))]
        by_cases h2 : code.toNat ≤ 599
        · rw [if_pos ((le_lit code 599#u32).mpr (e599 ▸ h2))]
          by_cases h3 : code.toNat = 407
          · rw [if_neg (fun hb => (bne_true_iff code 407#u32).mp hb
              (BitVec.eq_of_toNat_eq (by rw [h3]; exact e407.symm)))]
          · exact absurd ⟨hc, h1, h2, h3⟩ hP
        · rw [if_neg (fun h => h2 (e599 ▸ (le_lit code 599#u32).mp h))]
      · rw [if_neg (fun h => h1 (e100 ▸ (ge_lit code 100#u32).mp h))]
    · rw [if_neg hc]

/-- Theorem T2: the specification's outcome is recovered from the kernel's encoding of
    it, so the verdict computed from the kernel's output is the specification's verdict. -/
theorem proxy_transfer_decodes (c : Bool) (code : Std.U32) :
    decodeOutcome (outcomeCode (RobotsGate.transferOutcome c code.toNat)) code =
      RobotsGate.transferOutcome c code.toNat := by
  unfold RobotsGate.transferOutcome
  by_cases hP : c = true ∧ 100 ≤ code.toNat ∧ code.toNat ≤ 599 ∧ code.toNat ≠ 407
  · rw [if_pos hP]
    exact decodeOutcome_zero code
  · rw [if_neg hP]
    exact decodeOutcome_one code

/-- Theorem T3: a robots.txt verdict computed from a proxied transfer grants rules only
    for a completed 2xx, so no transport invents a permitting answer. -/
theorem robots_kernel_transfer_never_invents_rules (c : Bool) (code : Std.U32) (o : Std.U8)
    (ho : proxy_transfer_outcome c code = ok o) (hv : robots_verdict o code = ok 0#u8) :
    c = true ∧ 200 ≤ code.toNat ∧ code.toNat ≤ 299 := by
  rw [proxy_transfer_outcome_refines] at ho
  have ho' := Result.ok.inj ho
  subst ho'
  rw [robots_verdict_refines, proxy_transfer_decodes] at hv
  exact RobotsGate.transfer_rules_only_from_complete_2xx c code.toNat
    (verdictCode_eq_zero (Result.ok.inj hv))

/-- Theorem T4: a transfer that did not complete is disallowed (with its verdict). -/
theorem robots_kernel_incomplete_transfer_disallows (code : Std.U32) :
    proxy_transfer_outcome false code = ok 1#u8 ∧ robots_verdict 1#u8 code = ok 2#u8 := by
  refine ⟨?_, robots_kernel_unreachable_disallows code⟩
  rw [proxy_transfer_outcome_refines]
  have h : RobotsGate.transferOutcome false code.toNat = .unreachable := by
    unfold RobotsGate.transferOutcome
    exact if_neg (fun h => Bool.false_ne_true h.1)
  exact congrArg (fun x => ok (outcomeCode x)) h

/-- Theorem T5: a proxy's own `407` is never an answer from the origin. -/
theorem robots_kernel_proxy_407_disallows (c : Bool) :
    proxy_transfer_outcome c 407#u32 = ok 1#u8 := by
  rw [proxy_transfer_outcome_refines]
  have h : RobotsGate.transferOutcome c (407#u32).toNat = .unreachable := by
    unfold RobotsGate.transferOutcome
    exact if_neg (fun hP => hP.2.2.2 rfl)
  exact congrArg (fun x => ok (outcomeCode x)) h

/-- Theorem T6: a proxied transfer that reports a server error disallows the origin, for
    the kernel's encoding of any completion flag. -/
theorem robots_kernel_transfer_server_error_disallows (c : Bool) (code : Std.U32)
    (h : 500 ≤ code.toNat) (o : Std.U8) (ho : proxy_transfer_outcome c code = ok o) :
    robots_verdict o code = ok 2#u8 := by
  rw [proxy_transfer_outcome_refines] at ho
  have ho' := Result.ok.inj ho
  subst ho'
  rw [robots_verdict_refines, proxy_transfer_decodes]
  have hd : robotsVerdict (RobotsGate.transferOutcome c code.toNat) = .disallowAll :=
    RobotsGate.transfer_server_error_disallows c code.toNat h
  exact congrArg (fun v => ok (verdictCode v)) hd

/-- Theorem G1: the extracted `robots_permits` is the specification's gate, for every
    verdict code and every answer of the parsed rules. -/
theorem robots_permits_refines (v : Std.U8) (a : Bool) :
    robots_permits v a = ok (RobotsGate.robotsPermits (decodeVerdict v) a) := by
  unfold robots_permits
  by_cases h0 : v = 0#u8
  · rw [if_pos h0, decodeVerdict_of_zero h0]
    rfl
  · by_cases h1 : v = 1#u8
    · rw [if_neg h0, if_pos h1, decodeVerdict_of_one h0 h1]
      rfl
    · rw [if_neg h0, if_neg h1, decodeVerdict_of_other h0 h1]
      rfl

/-- Theorem G2: the verdict-and-gate composition, over the extracted kernels, is the
    specification's gate applied to the specification's verdict of the outcome. -/
theorem robots_kernel_gate_refines (o : Std.U8) (s : Std.U32) (a : Bool) :
    (do let v ← robots_verdict o s; robots_permits v a) =
      ok (RobotsGate.robotsPermits (robotsVerdict (decodeOutcome o s)) a) := by
  rw [robots_verdict_refines, ok_bind, robots_permits_refines, decodeVerdict_verdictCode]

/-- Theorem G3: a disallow-all verdict blocks every request. -/
theorem robots_kernel_disallow_blocks (a : Bool) : robots_permits 2#u8 a = ok false := by
  rw [robots_permits_refines, decodeVerdict_of_other u8_two_ne_zero u8_two_ne_one]
  rfl

/-- Theorem G4: a server error on the origin's own route blocks every request. -/
theorem robots_kernel_server_error_blocks (s : Std.U32) (h : 500 ≤ s.toNat) (a : Bool) :
    (do let v ← robots_verdict 0#u8 s; robots_permits v a) = ok false := by
  rw [robots_kernel_server_error_disallows s h, ok_bind]
  exact robots_kernel_disallow_blocks a

/-- Theorem G5: an unreachable route blocks every request. -/
theorem robots_kernel_unreachable_blocks (s : Std.U32) (a : Bool) :
    (do let v ← robots_verdict 1#u8 s; robots_permits v a) = ok false := by
  rw [robots_kernel_unreachable_disallows s, ok_bind]
  exact robots_kernel_disallow_blocks a


/-! ## Chromium cookie decryption (G9): the kernels of `src/cookie_import/`

Each kernel is in `proof/extract_algebra.rs`; `MoliSpec.CookieImport` states what it must
return. The proofs unfold the extracted code, decide each branch on the words' natural
numbers, and close each leaf by evaluation. -/


private theorem lit_eq {w k : Nat} (x : BitVec w) (hk : k < 2 ^ w) :
    x = BitVec.ofNat w k ↔ x.toNat = k := by
  constructor
  · intro h
    rw [h, ofNat_lit w k hk]
  · intro h
    exact BitVec.eq_of_toNat_eq (by rw [h, ofNat_lit w k hk])

private theorem layout_ge4 : ∀ n : Nat, 4 ≤ n → CookieImport.Layout.ofCode n = .unknown
  | 0, h => absurd h (by decide)
  | 1, h => absurd h (by decide)
  | 2, h => absurd h (by decide)
  | 3, h => absurd h (by decide)
  | _ + 4, _ => rfl

private theorem material_other : ∀ n : Nat, n ≠ 1 → n ≠ 2 → n ≠ 3 →
    CookieImport.Material.ofCode n = .noKey
  | 0, _, _, _ => rfl
  | 1, h, _, _ => absurd rfl h
  | 2, _, h, _ => absurd rfl h
  | 3, _, _, h => absurd rfl h
  | _ + 4, _, _, _ => rfl

private theorem below_four : ∀ n : Nat, n < 4 → n = 0 ∨ n = 1 ∨ n = 2 ∨ n = 3 :=
  (by decide : ∀ n : Nat, n < 4 → n = 0 ∨ n = 1 ∨ n = 2 ∨ n = 3)

/-- The tag code of the three octets, with its conditions on naturals. -/
private theorem tag_code (a b c : Nat) :
    (CookieImport.tagLayout a b c).code = if a = 118 ∧ b = 49 ∧ c = 48 then 1
      else if a = 118 ∧ b = 49 ∧ c = 49 then 2
      else if a = 118 ∧ b = 50 ∧ c = 48 then 3 else 4 := by
  unfold CookieImport.tagLayout
  by_cases h1 : a = 118 ∧ b = 49 ∧ c = 48
  · rw [if_pos h1, if_pos h1]
    rfl
  · rw [if_neg h1, if_neg h1]
    by_cases h2 : a = 118 ∧ b = 49 ∧ c = 49
    · rw [if_pos h2, if_pos h2]
      rfl
    · rw [if_neg h2, if_neg h2]
      by_cases h3 : a = 118 ∧ b = 50 ∧ c = 48
      · rw [if_pos h3, if_pos h3]
        rfl
      · rw [if_neg h3, if_neg h3]
        rfl

/-- Theorem C1: the extracted `cookie_layout` is `layoutFields` over the column length and
    its first three octets, for every input. -/
theorem cookie_layout_refines (n : Std.U64) (a b c : Std.U8) :
    cookie_layout n a b c =
      ok (BitVec.ofNat 8 (CookieImport.layoutFields n.toNat a.toNat b.toNat c.toNat)) := by
  unfold cookie_layout CookieImport.layoutFields
  by_cases h0 : n.toNat = 0
  · rw [if_pos ((lit_eq n (by decide)).mpr h0), if_pos h0]
  · have n0 : ¬ (n = 0#u64) := fun e => h0 ((lit_eq n (by decide)).mp e)
    rw [if_neg n0, if_neg h0]
    by_cases h3 : n.toNat < 3
    · rw [if_pos ((lt_lit_right n (by decide)).mpr h3), if_pos h3]
    · have n3 : ¬ (n < 3#u64) := fun e => h3 ((lt_lit_right n (by decide)).mp e)
      rw [if_neg n3, if_neg h3, tag_code]
      by_cases ha : a.toNat = 118
      · have na : ¬ ((a != 118#u8) = true) :=
          fun e => (bne_true_iff a 118#u8).mp e ((lit_eq a (by decide)).mpr ha)
        rw [if_neg na]
        by_cases hb : b.toNat = 49
        · have eb : b = 49#u8 := (lit_eq b (by decide)).mpr hb
          rw [if_pos eb]
          by_cases hc : c.toNat = 48
          · have ec : c = 48#u8 := (lit_eq c (by decide)).mpr hc
            rw [if_pos ec]
            have p1 : a.toNat = 118 ∧ b.toNat = 49 ∧ c.toNat = 48 := ⟨ha, hb, hc⟩
            rw [if_pos p1]
          · have nc : ¬ (c = 48#u8) := fun e => hc ((lit_eq c (by decide)).mp e)
            rw [if_neg nc]
            have p1 : ¬ (a.toNat = 118 ∧ b.toNat = 49 ∧ c.toNat = 48) :=
              fun p => hc p.2.2
            by_cases hc2 : c.toNat = 49
            · have ec2 : c = 49#u8 := (lit_eq c (by decide)).mpr hc2
              rw [if_pos ec2, if_neg p1, if_pos (And.intro ha (And.intro hb hc2))]
            · have nc2 : ¬ (c = 49#u8) := fun e => hc2 ((lit_eq c (by decide)).mp e)
              have p2 : ¬ (a.toNat = 118 ∧ b.toNat = 49 ∧ c.toNat = 49) :=
                fun p => hc2 p.2.2
              have p3 : ¬ (a.toNat = 118 ∧ b.toNat = 50 ∧ c.toNat = 48) :=
                fun p => absurd (hb.symm.trans p.2.1) (by decide)
              rw [if_neg nc2, if_neg p1, if_neg p2, if_neg p3]
        · have nb : ¬ (b = 49#u8) := fun e => hb ((lit_eq b (by decide)).mp e)
          rw [if_neg nb]
          have p1 : ¬ (a.toNat = 118 ∧ b.toNat = 49 ∧ c.toNat = 48) :=
            fun p => hb p.2.1
          have p2 : ¬ (a.toNat = 118 ∧ b.toNat = 49 ∧ c.toNat = 49) :=
            fun p => hb p.2.1
          by_cases hb50 : b.toNat = 50
          · have eb50 : b = 50#u8 := (lit_eq b (by decide)).mpr hb50
            rw [if_pos eb50]
            by_cases hc : c.toNat = 48
            · have ec : c = 48#u8 := (lit_eq c (by decide)).mpr hc
              rw [if_pos ec, if_neg p1, if_neg p2,
                if_pos (And.intro ha (And.intro hb50 hc))]
            · have nc : ¬ (c = 48#u8) := fun e => hc ((lit_eq c (by decide)).mp e)
              have p3 : ¬ (a.toNat = 118 ∧ b.toNat = 50 ∧ c.toNat = 48) :=
                fun p => hc p.2.2
              rw [if_neg nc, if_neg p1, if_neg p2, if_neg p3]
          · have nb50 : ¬ (b = 50#u8) := fun e => hb50 ((lit_eq b (by decide)).mp e)
            have p3 : ¬ (a.toNat = 118 ∧ b.toNat = 50 ∧ c.toNat = 48) :=
              fun p => hb50 p.2.1
            rw [if_neg nb50, if_neg p1, if_neg p2, if_neg p3]
      · have na : (a != 118#u8) = true :=
          (bne_true_iff a 118#u8).mpr (fun e => ha ((lit_eq a (by decide)).mp e))
        rw [if_pos na]
        have p1 : ¬ (a.toNat = 118 ∧ b.toNat = 49 ∧ c.toNat = 48) := fun p => ha p.1
        have p2 : ¬ (a.toNat = 118 ∧ b.toNat = 49 ∧ c.toNat = 49) := fun p => ha p.1
        have p3 : ¬ (a.toNat = 118 ∧ b.toNat = 50 ∧ c.toNat = 48) := fun p => ha p.1
        rw [if_neg p1, if_neg p2, if_neg p3]

/-- Theorem C2: the extracted `cookie_route` is `routeFields`, for every input. -/
theorem cookie_route_refines (ve : Bool) (l m : Std.U8) :
    cookie_route ve l m =
      ok (BitVec.ofNat 8 (CookieImport.routeFields ve l.toNat m.toNat)) := by
  unfold cookie_route CookieImport.routeFields
  by_cases hl0 : l = 0#u8
  · have e0 : l.toNat = 0 := (lit_eq l (by decide)).mp hl0
    rw [if_pos hl0, e0] <;> rfl
  rw [if_neg hl0]
  by_cases hgt : 3 < l.toNat
  · have g : l > 3#u8 := (lt_lit_left l (by decide)).mpr hgt
    rw [if_pos g, layout_ge4 l.toNat hgt] <;> rfl
  have ng : ¬ (l > 3#u8) := fun h => hgt ((lt_lit_left l (by decide)).mp h)
  rw [if_neg ng]
  have hlt : l.toNat < 4 := Nat.lt_of_le_of_lt (Nat.not_lt.mp hgt) (by decide)
  rcases below_four l.toNat hlt with h | h | h | h
  · exact absurd ((lit_eq l (by decide)).mpr h) hl0
  · have q : l = 1#u8 := (lit_eq l (by decide)).mpr h
    rw [h]
    cases ve
    · rfl
    · rw [if_pos q]
      by_cases hm1 : m = 1#u8
      · rw [if_pos hm1, (lit_eq m (by decide)).mp hm1] <;> rfl
      · by_cases hm2 : m = 2#u8
        · rw [if_neg hm1, if_pos hm2, (lit_eq m (by decide)).mp hm2] <;> rfl
        · by_cases hm3 : m = 3#u8
          · rw [if_neg hm1, if_neg hm2, if_pos hm3, (lit_eq m (by decide)).mp hm3] <;> rfl
          · have k1 : m.toNat ≠ 1 := fun e => hm1 ((lit_eq m (by decide)).mpr e)
            have k2 : m.toNat ≠ 2 := fun e => hm2 ((lit_eq m (by decide)).mpr e)
            have k3 : m.toNat ≠ 3 := fun e => hm3 ((lit_eq m (by decide)).mpr e)
            rw [if_neg hm1, if_neg hm2, if_neg hm3, material_other m.toNat k1 k2 k3] <;> rfl
  · have q : l = 2#u8 := (lit_eq l (by decide)).mpr h
    have nq1 : ¬ (l = 1#u8) := fun e => absurd (e.symm.trans q) (by decide)
    rw [h]
    cases ve
    · rfl
    · rw [if_neg nq1, if_pos q]
      by_cases hm2 : m = 2#u8
      · rw [if_pos hm2, (lit_eq m (by decide)).mp hm2] <;> rfl
      · have k2 : m.toNat ≠ 2 := fun e => hm2 ((lit_eq m (by decide)).mpr e)
        rw [if_neg hm2]
        by_cases hm1 : m = 1#u8
        · rw [(lit_eq m (by decide)).mp hm1] <;> rfl
        · by_cases hm3 : m = 3#u8
          · rw [(lit_eq m (by decide)).mp hm3] <;> rfl
          · have k1 : m.toNat ≠ 1 := fun e => hm1 ((lit_eq m (by decide)).mpr e)
            have k3 : m.toNat ≠ 3 := fun e => hm3 ((lit_eq m (by decide)).mpr e)
            rw [material_other m.toNat k1 k2 k3] <;> rfl
  · have q : l = 3#u8 := (lit_eq l (by decide)).mpr h
    have nq1 : ¬ (l = 1#u8) := fun e => absurd (e.symm.trans q) (by decide)
    have nq2 : ¬ (l = 2#u8) := fun e => absurd (e.symm.trans q) (by decide)
    rw [h]
    cases ve
    · rfl
    · rw [if_neg nq1, if_neg nq2, if_pos q]
      by_cases hm1 : m = 1#u8
      · rw [if_pos hm1, (lit_eq m (by decide)).mp hm1] <;> rfl
      · rw [if_neg hm1]
        by_cases hm2 : m = 2#u8
        · rw [(lit_eq m (by decide)).mp hm2] <;> rfl
        · by_cases hm3 : m = 3#u8
          · rw [(lit_eq m (by decide)).mp hm3] <;> rfl
          · have k1 : m.toNat ≠ 1 := fun e => hm1 ((lit_eq m (by decide)).mpr e)
            have k2 : m.toNat ≠ 2 := fun e => hm2 ((lit_eq m (by decide)).mpr e)
            have k3 : m.toNat ≠ 3 := fun e => hm3 ((lit_eq m (by decide)).mpr e)
            rw [material_other m.toNat k1 k2 k3] <;> rfl

/-- Theorem C3: the extracted `cookie_pkcs7_body_len` is `pkcs7Fields`, for every input. -/
theorem cookie_pkcs7_body_len_refines (n : Std.U64) (p : Std.U8) (r : Std.U64) :
    cookie_pkcs7_body_len n p r = ok (match CookieImport.pkcs7Fields n.toNat p.toNat r.toNat with
      | none => (false, 0#u64)
      | some k => (true, BitVec.ofNat 64 k)) := by
  unfold cookie_pkcs7_body_len CookieImport.pkcs7Fields
  rw [show (lift (UScalar.cast .U64 p) : Result (BitVec 64)) = ok (BitVec.ofNat 64 p.toNat) from rfl,
    ok_bind]
  have pb : p.toNat < 2 ^ 64 := Nat.lt_of_lt_of_le p.isLt (by decide)
  by_cases h1 : 0 < n.toNat
  · have g1 : n > 0#u64 := (lt_lit_left n (by decide)).mpr h1
    rw [if_pos g1, rem_lit (k := 16) n (by decide) (by decide), ok_bind]
    have bd : n.toNat % 16 < 2 ^ 64 := Nat.lt_of_lt_of_le (Nat.mod_lt _ (by decide)) (by decide)
    by_cases h2 : n.toNat % 16 = 0
    · have g2 : BitVec.ofNat 64 (n.toNat % 16) = 0#u64 := (ofNat_eq_iff bd (by decide)).mpr h2
      rw [if_pos g2]
      by_cases h3 : 1 ≤ p.toNat
      · have g3 : p ≥ 1#u8 := (lit_le_iff p (by decide)).mpr h3
        rw [if_pos g3]
        by_cases h4 : p.toNat ≤ 16
        · have g4 : p ≤ 16#u8 := (le_lit_iff p (by decide)).mpr h4
          rw [if_pos g4]
          by_cases h5 : p.toNat ≤ n.toNat
          · have g5 : BitVec.ofNat 64 p.toNat ≤ n := (lit_le_iff n pb).mpr h5
            rw [if_pos g5]
            by_cases h6 : p.toNat ≤ r.toNat
            · have g6 : BitVec.ofNat 64 p.toNat ≤ r := (lit_le_iff r pb).mpr h6
              have hC : 0 < n.toNat ∧ n.toNat % 16 = 0 ∧ 1 ≤ p.toNat ∧ p.toNat ≤ 16 ∧
                  p.toNat ≤ n.toNat ∧ p.toNat ≤ r.toNat := ⟨h1, h2, h3, h4, h5, h6⟩
              rw [if_pos g6, sub_lit n h5, ok_bind, if_pos hC] <;> rfl
            · have ng6 : ¬ (BitVec.ofNat 64 p.toNat ≤ r) := fun e => h6 ((lit_le_iff r pb).mp e)
              have nC : ¬ (0 < n.toNat ∧ n.toNat % 16 = 0 ∧ 1 ≤ p.toNat ∧ p.toNat ≤ 16 ∧
                  p.toNat ≤ n.toNat ∧ p.toNat ≤ r.toNat) := fun c => h6 c.2.2.2.2.2
              rw [if_neg ng6, if_neg nC] <;> rfl
          · have ng5 : ¬ (BitVec.ofNat 64 p.toNat ≤ n) := fun e => h5 ((lit_le_iff n pb).mp e)
            have nC : ¬ (0 < n.toNat ∧ n.toNat % 16 = 0 ∧ 1 ≤ p.toNat ∧ p.toNat ≤ 16 ∧
                p.toNat ≤ n.toNat ∧ p.toNat ≤ r.toNat) := fun c => h5 c.2.2.2.2.1
            rw [if_neg ng5, if_neg nC] <;> rfl
        · have ng4 : ¬ (p ≤ 16#u8) := fun e => h4 ((le_lit_iff p (by decide)).mp e)
          have nC : ¬ (0 < n.toNat ∧ n.toNat % 16 = 0 ∧ 1 ≤ p.toNat ∧ p.toNat ≤ 16 ∧
              p.toNat ≤ n.toNat ∧ p.toNat ≤ r.toNat) := fun c => h4 c.2.2.2.1
          rw [if_neg ng4, if_neg nC] <;> rfl
      · have ng3 : ¬ (p ≥ 1#u8) := fun e => h3 ((lit_le_iff p (by decide)).mp e)
        have nC : ¬ (0 < n.toNat ∧ n.toNat % 16 = 0 ∧ 1 ≤ p.toNat ∧ p.toNat ≤ 16 ∧
            p.toNat ≤ n.toNat ∧ p.toNat ≤ r.toNat) := fun c => h3 c.2.2.1
        rw [if_neg ng3, if_neg nC] <;> rfl
    · have ng2 : ¬ (BitVec.ofNat 64 (n.toNat % 16) = 0#u64) :=
        fun e => h2 ((ofNat_eq_iff bd (by decide)).mp e)
      have nC : ¬ (0 < n.toNat ∧ n.toNat % 16 = 0 ∧ 1 ≤ p.toNat ∧ p.toNat ≤ 16 ∧
          p.toNat ≤ n.toNat ∧ p.toNat ≤ r.toNat) := fun c => h2 c.2.1
      rw [if_neg ng2, if_neg nC] <;> rfl
  · have ng1 : ¬ (n > 0#u64) := fun e => h1 ((lt_lit_left n (by decide)).mp e)
    have nC : ¬ (0 < n.toNat ∧ n.toNat % 16 = 0 ∧ 1 ≤ p.toNat ∧ p.toNat ≤ 16 ∧
        p.toNat ≤ n.toNat ∧ p.toNat ≤ r.toNat) := fun c => h1 c.1
    rw [if_neg ng1, if_neg nC] <;> rfl

/-- Theorem C4: the extracted `cookie_digest_strip` is `digestFields`, for every input. -/
theorem cookie_digest_strip_refines (known : Bool) (v n : Std.U64) (dm : Bool) :
    cookie_digest_strip known v n dm = ok (match CookieImport.digestFields known v.toNat n.toNat dm with
      | none => (false, 0#u64)
      | some k => (true, BitVec.ofNat 64 k)) := by
  unfold cookie_digest_strip CookieImport.digestFields
  cases known
  · rfl
  · rw [if_pos rfl]
    by_cases hv : v.toNat < 24
    · have gv : v < 24#u64 := (lt_lit_right v (by decide)).mpr hv
      rw [if_pos gv, if_pos hv] <;> rfl
    · have nv : ¬ (v < 24#u64) := fun e => hv ((lt_lit_right v (by decide)).mp e)
      rw [if_neg nv, if_neg hv]
      by_cases hl : 32 ≤ n.toNat
      · have gl : n ≥ 32#u64 := (lit_le_iff n (by decide)).mpr hl
        rw [if_pos gl]
        by_cases hd : dm = true
        · have both : 32 ≤ n.toNat ∧ dm = true := ⟨hl, hd⟩
          rw [if_pos hd, if_pos both] <;> rfl
        · have nboth : ¬ (32 ≤ n.toNat ∧ dm = true) := fun c => hd c.2
          rw [if_neg hd, if_neg nboth] <;> rfl
      · have ngl : ¬ (n ≥ 32#u64) := fun e => hl ((lit_le_iff n (by decide)).mp e)
        have nboth : ¬ (32 ≤ n.toNat ∧ dm = true) := fun c => hl c.1
        rw [if_neg ngl, if_neg nboth] <;> rfl

/-! ### The helpers the kernel statements share -/

private theorem route_code_lt (r : CookieImport.Route) : r.code < 2 ^ 8 := by
  cases r <;> decide

private theorem routeFields_lt (ve : Bool) (l m : Nat) :
    CookieImport.routeFields ve l m < 2 ^ 8 :=
  route_code_lt _

private theorem route_code_zero (r : CookieImport.Route) (h : r.code = 0) :
    r = .valueColumn := by
  cases r <;> first | rfl | exact absurd h (by decide)

private theorem route_code_one (r : CookieImport.Route) (h : r.code = 1) :
    r = .cbcPeanuts := by
  cases r <;> first | rfl | exact absurd h (by decide)

private theorem route_code_two (r : CookieImport.Route) (h : r.code = 2) :
    r = .cbcSecretService := by
  cases r <;> first | rfl | exact absurd h (by decide)

private theorem route_code_three (r : CookieImport.Route) (h : r.code = 3) :
    r = .cbcKeychain := by
  cases r <;> first | rfl | exact absurd h (by decide)

private theorem route_code_four (r : CookieImport.Route) (h : r.code = 4) :
    r = .gcm := by
  cases r <;> first | rfl | exact absurd h (by decide)

private theorem material_inv_linux : ∀ n : Nat, CookieImport.Material.ofCode n = .linux → n = 2
  | 0, h => absurd h (by decide)
  | 1, h => absurd h (by decide)
  | 2, _ => rfl
  | 3, h => absurd h (by decide)
  | k + 4, h => nomatch (show CookieImport.Material.noKey = .linux from h)

private theorem material_inv_mac : ∀ n : Nat, CookieImport.Material.ofCode n = .mac → n = 3
  | 0, h => absurd h (by decide)
  | 1, h => absurd h (by decide)
  | 2, h => absurd h (by decide)
  | 3, _ => rfl
  | k + 4, h => nomatch (show CookieImport.Material.noKey = .mac from h)

private theorem material_inv_gcm : ∀ n : Nat, CookieImport.Material.ofCode n = .gcm → n = 1
  | 0, h => absurd h (by decide)
  | 1, _ => rfl
  | 2, h => absurd h (by decide)
  | 3, h => absurd h (by decide)
  | k + 4, h => nomatch (show CookieImport.Material.noKey = .gcm from h)

private theorem layout_inv_v10 : ∀ n : Nat, CookieImport.Layout.ofCode n = .v10 → n = 1
  | 0, h => absurd h (by decide)
  | 1, _ => rfl
  | 2, h => absurd h (by decide)
  | 3, h => absurd h (by decide)
  | k + 4, h => absurd ((layout_ge4 (k + 4) (Nat.le_add_left 4 k)).symm.trans h) (by decide)

private theorem layout_inv_v11 : ∀ n : Nat, CookieImport.Layout.ofCode n = .v11 → n = 2
  | 0, h => absurd h (by decide)
  | 1, h => absurd h (by decide)
  | 2, _ => rfl
  | 3, h => absurd h (by decide)
  | k + 4, h => absurd ((layout_ge4 (k + 4) (Nat.le_add_left 4 k)).symm.trans h) (by decide)

private theorem layout_inv_v20 : ∀ n : Nat, CookieImport.Layout.ofCode n = .v20 → n = 3
  | 0, h => absurd h (by decide)
  | 1, h => absurd h (by decide)
  | 2, h => absurd h (by decide)
  | 3, _ => rfl
  | k + 4, h => absurd ((layout_ge4 (k + 4) (Nat.le_add_left 4 k)).symm.trans h) (by decide)

private theorem layout_inv_plain : ∀ n : Nat, CookieImport.Layout.ofCode n = .plain → n = 0
  | 0, _ => rfl
  | 1, h => absurd h (by decide)
  | 2, h => absurd h (by decide)
  | 3, h => absurd h (by decide)
  | k + 4, h => absurd ((layout_ge4 (k + 4) (Nat.le_add_left 4 k)).symm.trans h) (by decide)

/-- A non-empty layout index is `1`, `2`, `3`, or at least `4`. -/
private theorem route_layout_cases (l : Std.U8) (h0 : l ≠ 0#u8) :
    4 ≤ l.toNat ∨ l.toNat = 1 ∨ l.toNat = 2 ∨ l.toNat = 3 := by
  have hn : l.toNat ≠ 0 := fun e => h0 ((lit_eq l (by decide)).mpr e)
  by_cases hg : 3 < l.toNat
  · exact Or.inl hg
  · have hlt : l.toNat < 4 := Nat.lt_of_le_of_lt (Nat.not_lt.mp hg) (by decide)
    rcases below_four l.toNat hlt with h | h | h | h
    · exact absurd h hn
    · exact Or.inr (Or.inl h)
    · exact Or.inr (Or.inr (Or.inl h))
    · exact Or.inr (Or.inr (Or.inr h))

/-- The route code of a result, as the natural the kernel returns. -/
private theorem route_code_of (ve : Bool) (l m : Std.U8) (c : Nat) (hc : c < 2 ^ 8)
    (h : cookie_route ve l m = ok (BitVec.ofNat 8 c)) :
    (CookieImport.route ve (CookieImport.Material.ofCode m.toNat)
      (CookieImport.Layout.ofCode l.toNat)).code = c := by
  rw [cookie_route_refines] at h
  exact (ofNat_eq_iff (routeFields_lt ve l.toNat m.toNat) hc).mp (Result.ok.inj h)

/-- The layout of an empty column is plain, and the padding of a non-empty list is at most
    its last octet. -/
private theorem lastOf_lt : ∀ l : List Nat, (∀ x ∈ l, x < 256) →
    CookieImport.lastOf l < 256
  | [], _ => by decide
  | [a], h => h a (List.mem_singleton_self a)
  | a :: b :: l, h => lastOf_lt (b :: l) (fun x hx => h x (List.mem_cons_of_mem a hx))

/-- A padded list's body and last octet add up to its length. -/
private theorem padded_length {l b : List Nat} (h : CookieImport.Padded l b) :
    b.length + CookieImport.lastOf l = l.length := by
  obtain ⟨_, _, p, hp1, _, hl⟩ := h
  have hlast : CookieImport.lastOf l = p := by
    rw [hl]
    exact CookieImport.lastOf_padded hp1
  have hlen : l.length = b.length + p := by
    rw [hl, CookieImport.length_append, CookieImport.length_replicate]
  rw [hlast, hlen]

/-- A successful unpadding has a valid pad length. -/
private theorem unpad_fields {l b : List Nat} (h : CookieImport.pkcs7Unpad l = some b) :
    ∃ n, CookieImport.pkcs7Fields l.length (CookieImport.lastOf l)
      (CookieImport.trailRun (CookieImport.lastOf l) l) = some n := by
  unfold CookieImport.pkcs7Unpad at h
  generalize hf : CookieImport.pkcs7Fields l.length (CookieImport.lastOf l)
    (CookieImport.trailRun (CookieImport.lastOf l) l) = o at h
  cases o with
  | none =>
      have e : (none : Option (List Nat)) = some b := h
      exact nomatch e
  | some n => exact ⟨n, rfl⟩

/-- A kernel result of `(true, k)` is the pad length it came from. -/
private theorem pkcs7_some {n r k : Std.U64} {p : Std.U8}
    (h : cookie_pkcs7_body_len n p r = ok (true, k)) :
    ∃ m, CookieImport.pkcs7Fields n.toNat p.toNat r.toNat = some m ∧ k = BitVec.ofNat 64 m := by
  rw [cookie_pkcs7_body_len_refines] at h
  have hm := Result.ok.inj h
  generalize hf : CookieImport.pkcs7Fields n.toNat p.toNat r.toNat = o at hm
  cases o with
  | none =>
      have e : (false, (0#u64 : Std.U64)) = (true, k) := hm
      have e2 : false = true := congrArg Prod.fst e
      exact absurd e2 (by decide)
  | some m =>
      have e : (true, BitVec.ofNat 64 m) = (true, k) := hm
      exact ⟨m, rfl, (congrArg Prod.snd e).symm⟩

/-- A kernel result of `(true, k)` for the digest is the removal it came from. -/
private theorem digest_some {known : Bool} {v n k : Std.U64} {dm : Bool}
    (h : cookie_digest_strip known v n dm = ok (true, k)) :
    ∃ s, CookieImport.digestFields known v.toNat n.toNat dm = some s ∧ k = BitVec.ofNat 64 s := by
  rw [cookie_digest_strip_refines] at h
  have hm := Result.ok.inj h
  generalize hf : CookieImport.digestFields known v.toNat n.toNat dm = o at hm
  cases o with
  | none =>
      have e : (false, (0#u64 : Std.U64)) = (true, k) := hm
      have e2 : false = true := congrArg Prod.fst e
      exact absurd e2 (by decide)
  | some s =>
      have e : (true, BitVec.ofNat 64 s) = (true, k) := hm
      exact ⟨s, rfl, (congrArg Prod.snd e).symm⟩

/-! ### The kernel statements -/

/-- A pad octet of 0 is never accepted: the kernel refuses every such plaintext. -/
theorem cookie_kernel_pad_zero_rejected (n r : Std.U64) :
    cookie_pkcs7_body_len n 0#u8 r = ok (false, 0#u64) := by
  rw [cookie_pkcs7_body_len_refines]
  show ok (match CookieImport.pkcs7Fields n.toNat 0 r.toNat with
    | none => (false, 0#u64) | some k => (true, BitVec.ofNat 64 k)) = _
  rw [CookieImport.pkcs7_fields_rejects_zero] <;> rfl

/-- A pad octet above 16 is never accepted. -/
theorem cookie_kernel_pad_over_16_rejected (n r : Std.U64) (p : Std.U8) (h : 16 < p.toNat) :
    cookie_pkcs7_body_len n p r = ok (false, 0#u64) := by
  rw [cookie_pkcs7_body_len_refines,
    CookieImport.pkcs7_fields_rejects_over_16 n.toNat p.toNat r.toNat h] <;> rfl

/-- A plaintext that is not whole blocks is never accepted. -/
theorem cookie_kernel_pkcs7_partial_block_rejected (n : Std.U64) (p : Std.U8) (r : Std.U64)
    (h : n.toNat % 16 ≠ 0) : cookie_pkcs7_body_len n p r = ok (false, 0#u64) := by
  rw [cookie_pkcs7_body_len_refines,
    CookieImport.pkcs7_fields_rejects_partial_block n.toNat p.toNat r.toNat h] <;> rfl

/-- A padding string with an octet other than its length is never accepted. -/
theorem cookie_kernel_pkcs7_short_run_rejected (n : Std.U64) (p : Std.U8) (r : Std.U64)
    (h : r.toNat < p.toNat) : cookie_pkcs7_body_len n p r = ok (false, 0#u64) := by
  rw [cookie_pkcs7_body_len_refines,
    CookieImport.pkcs7_fields_rejects_short_run n.toNat p.toNat r.toNat h] <;> rfl

/-- An accepted pad removes one to sixteen octets, never more than the plaintext. -/
theorem cookie_kernel_pkcs7_strip_bounded (n : Std.U64) (p : Std.U8) (r k : Std.U64)
    (h : cookie_pkcs7_body_len n p r = ok (true, k)) :
    k.toNat + p.toNat = n.toNat ∧ 1 ≤ p.toNat ∧ p.toNat ≤ 16 := by
  obtain ⟨m, hf, hk⟩ := pkcs7_some h
  obtain ⟨hs, hp1, hp16⟩ := CookieImport.pkcs7_fields_strip n.toNat p.toNat r.toNat m hf
  have hmn : m ≤ n.toNat := by
    rw [← hs]
    exact Nat.le_add_right _ _
  have hmb : m < 2 ^ 64 := Nat.lt_of_le_of_lt hmn n.isLt
  have hkm : k.toNat = m := by
    rw [hk, ofNat_lit 64 m hmb]
  exact ⟨by rw [hkm]; exact hs, hp1, hp16⟩

/-- The kernel accepts exactly the RFC 5652 6.3 padding of a plaintext, and returns its
    body length. -/
theorem cookie_kernel_pkcs7_bytes (l : List Nat) (hl : l.length < 2 ^ 64)
    (hb : ∀ x ∈ l, x < 256) (k : Std.U64) :
    cookie_pkcs7_body_len (BitVec.ofNat 64 l.length) (BitVec.ofNat 8 (CookieImport.lastOf l))
      (BitVec.ofNat 64 (CookieImport.trailRun (CookieImport.lastOf l) l)) = ok (true, k) ↔
    ∃ b, CookieImport.Padded l b ∧ b.length = k.toNat := by
  have hlast8 : CookieImport.lastOf l < 2 ^ 8 := lastOf_lt l hb
  have htr : CookieImport.trailRun (CookieImport.lastOf l) l ≤ l.length :=
    CookieImport.trailRun_le _ l
  have htr64 : CookieImport.trailRun (CookieImport.lastOf l) l < 2 ^ 64 :=
    Nat.lt_of_le_of_lt htr hl
  rw [cookie_pkcs7_body_len_refines, ofNat_lit 64 _ hl, ofNat_lit 8 _ hlast8,
    ofNat_lit 64 _ htr64]
  constructor
  · intro h
    have hm := Result.ok.inj h
    generalize hf : CookieImport.pkcs7Fields l.length (CookieImport.lastOf l)
      (CookieImport.trailRun (CookieImport.lastOf l) l) = o at hm
    cases o with
    | none =>
        have e : (false, (0#u64 : Std.U64)) = (true, k) := hm
        have e2 : false = true := congrArg Prod.fst e
        exact absurd e2 (by decide)
    | some n =>
        have e : (true, BitVec.ofNat 64 n) = (true, k) := hm
        have hk : BitVec.ofNat 64 n = k := congrArg Prod.snd e
        have hsn := (CookieImport.pkcs7_fields_strip _ _ _ n hf).1
        have hu : CookieImport.pkcs7Unpad l = some (l.take n) := by
          unfold CookieImport.pkcs7Unpad
          rw [hf]
        have hpad := CookieImport.pkcs7Unpad_sound hu
        have hbl := padded_length hpad
        have hlen : (l.take n).length = n :=
          CookieImport.add_right_cancel _ (hbl.trans hsn.symm)
        have hn64 : n < 2 ^ 64 := Nat.lt_of_le_of_lt (by rw [← hsn]; exact Nat.le_add_right _ _) hl
        refine ⟨l.take n, hpad, ?_⟩
        rw [← hk, ofNat_lit 64 n hn64]
        exact hlen
  · rintro ⟨b, hpad, hbk⟩
    have hu : CookieImport.pkcs7Unpad l = some b := CookieImport.pkcs7Unpad_complete hpad
    obtain ⟨n, hf⟩ := unpad_fields hu
    have hsn := (CookieImport.pkcs7_fields_strip _ _ _ n hf).1
    have hbl := padded_length hpad
    have hbn : b.length = n := CookieImport.add_right_cancel _ (hbl.trans hsn.symm)
    have hn64 : n < 2 ^ 64 := Nat.lt_of_le_of_lt (by rw [← hsn]; exact Nat.le_add_right _ _) hl
    have hkn : k = BitVec.ofNat 64 n :=
      BitVec.eq_of_toNat_eq (by rw [ofNat_lit 64 n hn64]; exact hbk.symm.trans hbn)
    rw [hf, hkn]

/-- A digest removal below version 24 never removes a digest: the value is returned whole. -/
theorem cookie_kernel_digest_never_below_24 (v n : Std.U64) (dm : Bool) (h : v.toNat < 24) :
    cookie_digest_strip true v n dm = ok (true, 0#u64) := by
  rw [cookie_digest_strip_refines]
  have e : CookieImport.digestFields true v.toNat n.toNat dm = some 0 := by
    unfold CookieImport.digestFields
    rw [if_pos (rfl : true = true), if_pos h]
  rw [e] <;> rfl

/-- A store whose version is unknown is refused: no removal is ever made. -/
theorem cookie_kernel_digest_unknown_version_rejected (v n : Std.U64) (dm : Bool) :
    cookie_digest_strip false v n dm = ok (false, 0#u64) := by
  rw [cookie_digest_strip_refines] <;> rfl

/-- A removal is exactly the digest at version 24 and later, and nothing below. -/
theorem cookie_kernel_digest_exact (known : Bool) (v n k : Std.U64) (dm : Bool)
    (h : cookie_digest_strip known v n dm = ok (true, k)) :
    (k = 0#u64 ∧ v.toNat < 24) ∨ (k = 32#u64 ∧ 24 ≤ v.toNat ∧ 32 ≤ n.toNat ∧ dm = true) := by
  obtain ⟨s, hf, hk⟩ := digest_some h
  obtain ⟨_, hc⟩ := CookieImport.digest_fields_cases known v.toNat n.toNat dm s hf
  rcases hc with ⟨hv, hs0⟩ | ⟨hv, hs32, hn, hdm⟩
  · exact Or.inl ⟨by rw [hk, hs0], hv⟩
  · exact Or.inr ⟨by rw [hk, hs32], hv, hn, hdm⟩

/-- The removal never exceeds the plaintext. -/
theorem cookie_kernel_digest_bounded (known : Bool) (v n k : Std.U64) (dm : Bool)
    (h : cookie_digest_strip known v n dm = ok (true, k)) : k.toNat ≤ n.toNat := by
  obtain ⟨s, hf, hk⟩ := digest_some h
  have hb := CookieImport.digest_fields_bounded known v.toNat n.toNat dm s hf
  have hsb : s < 2 ^ 64 := Nat.lt_of_le_of_lt hb n.isLt
  rw [hk, ofNat_lit 64 s hsb]
  exact hb

/-- An encrypted column whose length is at least 4 is not a known layout: it is refused. -/
theorem cookie_kernel_route_unknown_rejected (ve : Bool) (l m : Std.U8) (h : 4 ≤ l.toNat) :
    cookie_route ve l m = ok 5#u8 := by
  rw [cookie_route_refines]
  unfold CookieImport.routeFields
  rw [layout_ge4 l.toNat h] <;> rfl

/-- A row with both columns non-empty is refused by every route. -/
theorem cookie_kernel_route_both_columns_rejected (l m : Std.U8) (h : l ≠ 0#u8) :
    cookie_route false l m = ok 5#u8 := by
  rw [cookie_route_refines]
  unfold CookieImport.routeFields
  rcases route_layout_cases l h with h4 | h1 | h1 | h1
  · rw [layout_ge4 l.toNat h4] <;> rfl
  · rw [h1] <;> rfl
  · rw [h1] <;> rfl
  · rw [h1] <;> rfl

/-- Without key material no encrypted value is opened. -/
theorem cookie_kernel_route_no_key_rejected (ve : Bool) (l : Std.U8) (h : l ≠ 0#u8) :
    cookie_route ve l 0#u8 = ok 5#u8 := by
  rw [cookie_route_refines]
  unfold CookieImport.routeFields
  rcases route_layout_cases l h with h4 | h1 | h1 | h1
  · rw [layout_ge4 l.toNat h4] <;> rfl
  · rw [h1] <;> cases ve <;> rfl
  · rw [h1] <;> cases ve <;> rfl
  · rw [h1] <;> cases ve <;> rfl

/-- Only an empty `encrypted_value` is read from the `value` column, so the result 0 forces
    the layout to be plain, and the layout plain forces an empty column. -/
theorem cookie_kernel_route_value_column_only_plain (ve : Bool) (l m : Std.U8)
    (h : cookie_route ve l m = ok 0#u8) : l = 0#u8 := by
  have hc := route_code_of ve l m 0 (by decide) h
  have hv := route_code_zero _ hc
  have hpl := (CookieImport.route_value_column_iff ve _ _).mp hv
  exact (lit_eq l (by decide)).mpr (layout_inv_plain l.toNat hpl)

/-- The v11 layout is never opened with AES-256-GCM. -/
theorem cookie_kernel_route_v11_never_gcm (ve : Bool) (m : Std.U8) :
    cookie_route ve 2#u8 m ≠ ok 4#u8 := by
  intro h
  have hc := route_code_of ve 2#u8 m 4 (by decide) h
  have l2 : CookieImport.Layout.ofCode (2#u8 : Std.U8).toNat = .v11 := rfl
  rw [l2] at hc
  exact CookieImport.route_v11_never_gcm ve _ (route_code_four _ hc)

/-- The v20 layout is only ever opened with AES-256-GCM, or refused. -/
theorem cookie_kernel_route_v20_never_cbc (ve : Bool) (m : Std.U8) :
    cookie_route ve 3#u8 m = ok 4#u8 ∨ cookie_route ve 3#u8 m = ok 5#u8 := by
  rw [cookie_route_refines]
  unfold CookieImport.routeFields
  have l3 : CookieImport.Layout.ofCode (3#u8 : Std.U8).toNat = .v20 := rfl
  rw [l3]
  rcases CookieImport.route_v20_gcm_or_rejected ve (CookieImport.Material.ofCode m.toNat) with h | h
  · rw [h]
    exact Or.inl rfl
  · rw [h]
    exact Or.inr rfl

/-- Each key opens only the tag its provider writes, on its platform, in a row whose `value`
    column is empty. -/
theorem cookie_kernel_route_key_tags (ve : Bool) (l m : Std.U8) :
    (cookie_route ve l m = ok 1#u8 → m = 2#u8 ∧ l = 1#u8 ∧ ve = true) ∧
    (cookie_route ve l m = ok 2#u8 → m = 2#u8 ∧ l = 2#u8 ∧ ve = true) ∧
    (cookie_route ve l m = ok 3#u8 → m = 3#u8 ∧ l = 1#u8 ∧ ve = true) ∧
    (cookie_route ve l m = ok 4#u8 → m = 1#u8 ∧ (l = 1#u8 ∨ l = 3#u8) ∧ ve = true) := by
  refine ⟨fun h => ?_, fun h => ?_, fun h => ?_, fun h => ?_⟩
  · obtain ⟨hM, hL, hv⟩ := (CookieImport.route_key_tags ve _ _).1
      (route_code_one _ (route_code_of ve l m 1 (by decide) h))
    exact ⟨(lit_eq m (by decide)).mpr (material_inv_linux _ hM),
      (lit_eq l (by decide)).mpr (layout_inv_v10 _ hL), hv⟩
  · obtain ⟨hM, hL, hv⟩ := (CookieImport.route_key_tags ve _ _).2.1
      (route_code_two _ (route_code_of ve l m 2 (by decide) h))
    exact ⟨(lit_eq m (by decide)).mpr (material_inv_linux _ hM),
      (lit_eq l (by decide)).mpr (layout_inv_v11 _ hL), hv⟩
  · obtain ⟨hM, hL, hv⟩ := (CookieImport.route_key_tags ve _ _).2.2.1
      (route_code_three _ (route_code_of ve l m 3 (by decide) h))
    exact ⟨(lit_eq m (by decide)).mpr (material_inv_mac _ hM),
      (lit_eq l (by decide)).mpr (layout_inv_v10 _ hL), hv⟩
  · obtain ⟨hM, hL, hv⟩ := (CookieImport.route_key_tags ve _ _).2.2.2
      (route_code_four _ (route_code_of ve l m 4 (by decide) h))
    refine ⟨(lit_eq m (by decide)).mpr (material_inv_gcm _ hM), ?_, hv⟩
    rcases hL with hL | hL
    · exact Or.inl ((lit_eq l (by decide)).mpr (layout_inv_v10 _ hL))
    · exact Or.inr ((lit_eq l (by decide)).mpr (layout_inv_v20 _ hL))

/-- A tagged layout reads from its tag: the columns' first three octets. -/
theorem cookie_kernel_layout_tags (n : Std.U64) (h : 3 ≤ n.toNat) :
    cookie_layout n 118#u8 49#u8 48#u8 = ok 1#u8 ∧
    cookie_layout n 118#u8 49#u8 49#u8 = ok 2#u8 ∧
    cookie_layout n 118#u8 50#u8 48#u8 = ok 3#u8 := by
  have hz : ¬ n.toNat = 0 := fun e => by
    rw [e] at h
    exact absurd h (by decide)
  have hlt : ¬ n.toNat < 3 := fun e => Nat.lt_irrefl _ (Nat.lt_of_lt_of_le e h)
  refine ⟨?_, ?_, ?_⟩
  · rw [cookie_layout_refines]
    unfold CookieImport.layoutFields
    rw [if_neg hz, if_neg hlt] <;> rfl
  · rw [cookie_layout_refines]
    unfold CookieImport.layoutFields
    rw [if_neg hz, if_neg hlt] <;> rfl
  · rw [cookie_layout_refines]
    unfold CookieImport.layoutFields
    rw [if_neg hz, if_neg hlt] <;> rfl

/-- An empty column is plain: the layout code is `0` whatever its octets. -/
theorem cookie_kernel_layout_empty (a b c : Std.U8) : cookie_layout 0#u64 a b c = ok 0#u8 := by
  rw [cookie_layout_refines] <;> rfl

/-- A column of one or two octets carries no tag. -/
theorem cookie_kernel_layout_short_unknown (n : Std.U64) (a b c : Std.U8)
    (h1 : 0 < n.toNat) (h2 : n.toNat < 3) : cookie_layout n a b c = ok 4#u8 := by
  have hz : ¬ n.toNat = 0 := fun e => by
    rw [e] at h1
    exact Nat.lt_irrefl 0 h1
  rw [cookie_layout_refines]
  unfold CookieImport.layoutFields
  rw [if_neg hz, if_pos h2] <;> rfl


/-! ## Page ranges and paper geometry (`src/cdp/dispatch.rs`, `src/pdf_out.rs`)

The kernels in `proof/extract_algebra.rs` decide the page selection and the sheet that
`Page.printToPDF` prints; `MoliSpec.PrintPdf` states what they must decide. Binder names
that would shadow the `ok` constructor are written `rok`, `c` and `k` here. -/

/-- A boolean equal to the truth of a proposition, as a `decide`. -/
private theorem bool_eq_decide {b : Bool} {p : Prop} [Decidable p] (h : b = true ↔ p) :
    b = decide p :=
  PrintPdf.bool_eq_of_iff ⟨fun e => decide_eq_true (h.mp e),
    fun e => h.mpr (of_decide_eq_true e)⟩

/-- Equivalent propositions decide to equal booleans. -/
private theorem decide_congr {p q : Prop} [Decidable p] [Decidable q] (h : p ↔ q) :
    decide p = decide q :=
  PrintPdf.bool_eq_of_iff ⟨fun e => decide_eq_true (h.mp (of_decide_eq_true e)),
    fun e => decide_eq_true (h.mpr (of_decide_eq_true e))⟩

/-- Results `ok a` and `ok b` are equal exactly when `a` and `b` are. -/
private theorem ok_eq_iff {α : Type} {a b : α} : (ok a : Result α) = ok b ↔ a = b :=
  ⟨Result.ok.inj, congrArg ok⟩

/-- `n - s + s = n` cancelled through a sum: `a + (side - a) = side` when `a ≤ side`. -/
private theorem add_sub_self' {a side : Nat} (h : a ≤ side) : a + (side - a) = side :=
  (Nat.add_comm a (side - a)).trans (sub_add_cancel' side a h)

/-- For `a ≤ side`: `b < side - a` exactly when `a + b < side`, without `propext`. -/
private theorem lt_sub_iff' {a b side : Nat} (h : a ≤ side) : b < side - a ↔ a + b < side := by
  have e : a + (side - a) = side := add_sub_self' h
  constructor
  · intro hlt
    have hh : a + b < a + (side - a) := Nat.add_lt_add_left hlt a
    rw [e] at hh
    exact hh
  · intro hlt
    have hh : a + b < a + (side - a) := by rw [e]; exact hlt
    exact Nat.lt_of_add_lt_add_left hh

/-- `n - m - k = n - (m + k)`, by induction on `k`, without the `propext` of `Nat.sub_sub`. -/
private theorem sub_sub' : ∀ (n m k : Nat), n - m - k = n - (m + k)
  | _, _, 0 => rfl
  | n, m, k + 1 => congrArg Nat.pred (sub_sub' n m k)

/-- The fill identity: `a + (side - (a + b)) + b = side` when `a + b < side`. -/
private theorem fill_nat {a b side : Nat} (h : a + b < side) :
    a + (side - (a + b)) + b = side := by
  rw [Nat.add_right_comm, Nat.add_comm (a + b) _]
  exact sub_add_cancel' side (a + b) (Nat.le_of_lt h)

/-- Theorem G1: the extracted `pdf_range_ok` is `PrintPdf.rangeOk`, for every input. -/
theorem pdf_range_ok_refines (f l : Std.U32) :
    pdf_range_ok f l = ok (PrintPdf.rangeOk f.toNat l.toNat) := by
  have key : PrintPdf.rangeOk f.toNat l.toNat = decide (1 ≤ f.toNat ∧ f.toNat ≤ l.toNat) :=
    bool_eq_decide (PrintPdf.rangeOk_iff _ _)
  rw [key]
  unfold pdf_range_ok
  by_cases h1 : 1 ≤ f.toNat
  · have g1 : f ≥ 1#u32 := (lit_le_iff f (by decide)).mpr h1
    rw [if_pos g1]
    exact congrArg ok (decide_congr ⟨fun h => ⟨h1, (bv_le_iff f l).mp h⟩,
      fun h => (bv_le_iff f l).mpr h.2⟩)
  · have g1 : ¬ f ≥ 1#u32 := fun h => h1 ((lit_le_iff f (by decide)).mp h)
    rw [if_neg g1]
    exact congrArg ok (decide_eq_false (fun h => h1 h.1)).symm

/-- Theorem G2: the extracted `pdf_range_step` is `PrintPdf.selectStep`, for every input. -/
theorem pdf_range_step_refines (acc : Bool) (f l p : Std.U32) :
    pdf_range_step acc f l p = ok (PrintPdf.selectStep acc f.toNat l.toNat p.toNat) := by
  unfold pdf_range_step PrintPdf.selectStep
  cases acc with
  | true => rfl
  | false =>
      rw [if_neg Bool.false_ne_true]
      by_cases hfp : f.toNat ≤ p.toNat
      · have g : f ≤ p := (bv_le_iff f p).mpr hfp
        rw [if_pos g]
        rw [decide_eq_true hfp]
        exact congrArg ok (decide_congr (bv_le_iff p l))
      · have ng : ¬ f ≤ p := fun h => hfp ((bv_le_iff f p).mp h)
        rw [if_neg ng, decide_eq_false hfp]
        rfl

/-- Theorem G3: the extracted `pdf_select_outcome` is `PrintPdf.outcomeFields`, for every
    input. -/
theorem pdf_select_outcome_refines (rok : Bool) (n : Std.U32) :
    ∃ r, pdf_select_outcome rok n = ok r ∧ r.toNat = PrintPdf.outcomeFields rok n.toNat := by
  cases rok with
  | false => exact ⟨1#u8, rfl, rfl⟩
  | true =>
      unfold pdf_select_outcome PrintPdf.outcomeFields
      by_cases h0 : n.toNat = 0
      · have g : n = 0#u32 := (lit_eq n (by decide)).mpr h0
        refine ⟨2#u8, ?_, ?_⟩
        · rw [if_pos rfl, if_pos g]
        · rw [if_pos h0]; rfl
      · have ng : ¬ n = 0#u32 := fun e => h0 ((lit_eq n (by decide)).mp e)
        refine ⟨0#u8, ?_, ?_⟩
        · rw [if_pos rfl, if_neg ng]
        · rw [if_neg h0]; rfl

/-- Theorem G4: the extracted `pdf_scale_ok` is `PrintPdf.scaleOk`, for every input. -/
theorem pdf_scale_ok_refines (s : Std.U64) :
    pdf_scale_ok s = ok (PrintPdf.scaleOk s.toNat) := by
  have key : PrintPdf.scaleOk s.toNat = decide (100000 ≤ s.toNat ∧ s.toNat ≤ 2000000) :=
    bool_eq_decide (PrintPdf.scaleOk_iff _)
  rw [key]
  unfold pdf_scale_ok
  by_cases h1 : 100000 ≤ s.toNat
  · have g1 : s ≥ 100000#u64 := (lit_le_iff s (by decide)).mpr h1
    rw [if_pos g1]
    exact congrArg ok (decide_congr ⟨fun h => ⟨h1, (le_lit_iff s (by decide)).mp h⟩,
      fun h => (le_lit_iff s (by decide)).mpr h.2⟩)
  · have g1 : ¬ s ≥ 100000#u64 := fun h => h1 ((lit_le_iff s (by decide)).mp h)
    rw [if_neg g1]
    exact congrArg ok (decide_eq_false (fun h => h1 h.1)).symm

/-- Theorem G5: the extracted `pdf_orient` is `PrintPdf.orient`, for every input. -/
theorem pdf_orient_refines (l : Bool) (w h : Std.U64) :
    ∃ a b, pdf_orient l w h = ok (a, b) ∧
      (a.toNat, b.toNat) = PrintPdf.orient l w.toNat h.toNat := by
  cases l with
  | false => exact ⟨w, h, rfl, rfl⟩
  | true => exact ⟨h, w, rfl, rfl⟩

/-- The content extent, exactly: the kernel computes `contentFields` on the nose. -/
private theorem content_exact (side a b : Std.U64) :
    pdf_content_extent side a b = ok (if a.toNat + b.toNat < side.toNat then
      (true, BitVec.ofNat 64 (side.toNat - (a.toNat + b.toNat))) else (false, 0#u64)) := by
  unfold pdf_content_extent
  by_cases h1 : a.toNat < side.toNat
  · have g1 : a < side := (bv_lt_iff a side).mpr h1
    rw [if_pos g1]
    have hsub : side - a = ok (BitVec.ofNat 64 (side.toNat - a.toNat)) :=
      sub_ok side a (Nat.le_of_lt h1)
    have hi : (BitVec.ofNat 64 (side.toNat - a.toNat)).toNat = side.toNat - a.toNat :=
      ofNat_lit 64 _ (Nat.lt_of_le_of_lt (Nat.sub_le _ _) side.isLt)
    rw [hsub, ok_bind]
    by_cases h2 : a.toNat + b.toNat < side.toNat
    · have hb : b.toNat < side.toNat - a.toNat := (lt_sub_iff' (Nat.le_of_lt h1)).mpr h2
      have gb : b < BitVec.ofNat 64 (side.toNat - a.toNat) :=
        (bv_lt_iff b _).mpr (by rw [hi]; exact hb)
      rw [if_pos gb]
      have hsub2 : BitVec.ofNat 64 (side.toNat - a.toNat) - b =
          ok (BitVec.ofNat 64 ((BitVec.ofNat 64 (side.toNat - a.toNat)).toNat - b.toNat)) :=
        sub_ok _ b (by rw [hi]; exact Nat.le_of_lt hb)
      rw [hsub2, ok_bind, if_pos h2, hi, sub_sub']
    · have ngb : ¬ b < BitVec.ofNat 64 (side.toNat - a.toNat) :=
        fun e => h2 ((lt_sub_iff' (Nat.le_of_lt h1)).mp (by
          have := (bv_lt_iff b _).mp e
          rw [hi] at this
          exact this))
      rw [if_neg ngb, if_neg h2]
  · have g1 : ¬ a < side := fun e => h1 ((bv_lt_iff a side).mp e)
    rw [if_neg g1, if_neg (fun h2 => h1 (Nat.lt_of_le_of_lt (Nat.le_add_right _ _) h2))]

/-- Theorem G6: the extracted `pdf_content_extent` is `PrintPdf.contentFields`, for every
    input. -/
theorem pdf_content_extent_refines (side a b : Std.U64) :
    ∃ k c, pdf_content_extent side a b = ok (k, c) ∧
      (k, c.toNat) = PrintPdf.contentFields side.toNat a.toNat b.toNat := by
  unfold PrintPdf.contentFields
  by_cases h2 : a.toNat + b.toNat < side.toNat
  · refine ⟨true, BitVec.ofNat 64 (side.toNat - (a.toNat + b.toNat)), ?_, ?_⟩
    · rw [content_exact, if_pos h2]
    · rw [if_pos h2, ofNat_lit 64 _ (Nat.lt_of_le_of_lt (Nat.sub_le _ _) side.isLt)]
  · refine ⟨false, 0#u64, ?_, ?_⟩
    · rw [content_exact, if_neg h2]
    · rw [if_neg h2]; rfl

/-- The point conversion, exactly: `(true, 72 * micro_in)` below `2^64`, else `(false, 0)`. -/
private theorem points_exact (x : Std.U64) :
    pdf_points x = ok (if x.toNat * 72 < 18446744073709551616 then
      (true, BitVec.ofNat 64 (x.toNat * 72)) else (false, 0#u64)) := by
  unfold pdf_points
  by_cases h1 : x.toNat ≤ 256204778801521550
  · have g1 : x ≤ 256204778801521550#u64 := (le_lit_iff x (by decide)).mpr h1
    rw [if_pos g1]
    have bd : x.toNat * 72 < 18446744073709551616 :=
      Nat.lt_of_le_of_lt (Nat.mul_le_mul_right 72 h1) (by decide)
    rw [mul_lit x (by decide) (Nat.lt_of_lt_of_le bd (by decide)), ok_bind, if_pos bd]
  · have g1 : ¬ x ≤ 256204778801521550#u64 := fun e => h1 ((le_lit_iff x (by decide)).mp e)
    rw [if_neg g1]
    have hc : 256204778801521551 ≤ x.toNat := Nat.lt_of_not_le h1
    have big : 18446744073709551616 ≤ x.toNat * 72 :=
      Nat.le_trans (by decide) (Nat.mul_le_mul_right 72 hc)
    rw [if_neg (fun hlt => Nat.lt_irrefl _ (Nat.lt_of_lt_of_le hlt big))]

/-- Theorem G7: the extracted `pdf_points` is `PrintPdf.pointsFields`, for every input. -/
theorem pdf_points_refines (x : Std.U64) :
    ∃ c y, pdf_points x = ok (c, y) ∧ (c, y.toNat) = PrintPdf.pointsFields x.toNat := by
  unfold PrintPdf.pointsFields PrintPdf.toPoints PrintPdf.pointsPerInch PrintPdf.u64Bound
  by_cases h : x.toNat * 72 < 18446744073709551616
  · refine ⟨true, BitVec.ofNat 64 (x.toNat * 72), ?_, ?_⟩
    · rw [points_exact, if_pos h]
    · rw [if_pos h, ofNat_lit 64 _ (Nat.lt_of_lt_of_le h (by decide))]
  · refine ⟨false, 0#u64, ?_, ?_⟩
    · rw [points_exact, if_neg h]
    · rw [if_neg h]; rfl

/-- The kernel's refusal of a zero first page: `1 <= 0` fails. -/
theorem pdf_kernel_range_zero_rejected (l : Std.U32) : pdf_range_ok 0#u32 l = ok false := by
  rw [pdf_range_ok_refines]
  rfl

/-- A range ending before it starts is refused. -/
theorem pdf_kernel_range_reversed_rejected (f l : Std.U32) (h : l.toNat < f.toNat) :
    pdf_range_ok f l = ok false := by
  rw [pdf_range_ok_refines]
  have hr : PrintPdf.rangeOk f.toNat l.toNat = false := by
    cases hb : PrintPdf.rangeOk f.toNat l.toNat with
    | false => rfl
    | true => exact absurd ((PrintPdf.rangeOk_iff _ _).mp hb).2 (Nat.not_le.mpr h)
  rw [hr]

/-- A page once named stays named as the ranges are folded. -/
theorem pdf_kernel_step_keeps_selected (f l p : Std.U32) :
    pdf_range_step true f l p = ok true := by
  rw [pdf_range_step_refines]
  rfl

/-- One range names a page exactly when the page lies within it. -/
theorem pdf_kernel_step_hit_iff (f l p : Std.U32) :
    pdf_range_step false f l p = ok true ↔ f.toNat ≤ p.toNat ∧ p.toNat ≤ l.toNat := by
  rw [pdf_range_step_refines]
  exact ok_eq_iff.trans ((PrintPdf.selectStep_iff false _ _ _).trans
    ⟨fun h => h.elim (fun e => absurd e Bool.false_ne_true) id, Or.inr⟩)

/-- A syntax error is code `1` whatever the document. -/
theorem pdf_kernel_outcome_syntax (n : Std.U32) : pdf_select_outcome false n = ok 1#u8 := rfl

/-- No page named is code `2`: the request is refused. -/
theorem pdf_kernel_outcome_nothing_selected_refused :
    pdf_select_outcome true 0#u32 = ok 2#u8 := by
  unfold pdf_select_outcome
  rfl

/-- Some page named prints: code `0`. -/
theorem pdf_kernel_outcome_prints (n : Std.U32) (h : 0 < n.toNat) :
    pdf_select_outcome true n = ok 0#u8 := by
  have ng : ¬ n = 0#u32 := fun e => by
    subst e
    exact absurd h (by decide)
  unfold pdf_select_outcome
  rw [if_pos rfl, if_neg ng]

/-- `scale` is accepted exactly within `[0.1, 2]`. -/
theorem pdf_kernel_scale_bounds (s : Std.U64) :
    pdf_scale_ok s = ok true ↔ 100000 ≤ s.toNat ∧ s.toNat ≤ 2000000 := by
  rw [pdf_scale_ok_refines]
  exact ok_eq_iff.trans (PrintPdf.scaleOk_iff _)

/-- A scale outside `[0.1, 2]` is refused. -/
theorem pdf_kernel_scale_out_of_range_refused (s : Std.U64)
    (h : s.toNat < 100000 ∨ 2000000 < s.toNat) : pdf_scale_ok s = ok false := by
  rw [pdf_scale_ok_refines]
  have hf : PrintPdf.scaleOk s.toNat = false := by
    cases hb : PrintPdf.scaleOk s.toNat with
    | false => rfl
    | true =>
        have hh := (PrintPdf.scaleOk_iff _).mp hb
        rcases h with h | h
        · exact absurd hh.1 (Nat.not_le.mpr h)
        · exact absurd hh.2 (Nat.not_le.mpr h)
  rw [hf]

/-- Landscape swaps width and height; portrait keeps them. -/
theorem pdf_kernel_landscape_swaps (w h : Std.U64) :
    pdf_orient true w h = ok (h, w) ∧ pdf_orient false w h = ok (w, h) :=
  ⟨rfl, rfl⟩

/-- A content extent that is returned lies strictly inside the side: the two margins and the
    content fill it, and the content is not empty. -/
theorem pdf_kernel_content_never_reaches_edge (side a b c : Std.U64)
    (h : pdf_content_extent side a b = ok (true, c)) :
    a.toNat + b.toNat < side.toNat ∧ a.toNat + c.toNat + b.toNat = side.toNat ∧
      0 < c.toNat := by
  rw [content_exact] at h
  by_cases h2 : a.toNat + b.toNat < side.toNat
  · rw [if_pos h2] at h
    have ec : BitVec.ofNat 64 (side.toNat - (a.toNat + b.toNat)) = c :=
      congrArg Prod.snd (Result.ok.inj h)
    have hc : c.toNat = side.toNat - (a.toNat + b.toNat) := by
      rw [← ec]
      exact ofNat_lit 64 _ (Nat.lt_of_le_of_lt (Nat.sub_le _ _) side.isLt)
    refine ⟨h2, ?_, ?_⟩
    · rw [hc]
      exact fill_nat h2
    · rw [hc]
      exact PrintPdf.sub_pos_of_lt' h2
  · rw [if_neg h2] at h
    exact absurd (congrArg Prod.fst (Result.ok.inj h) : false = true) Bool.false_ne_true

/-- Margins that leave no room are refused: the content extent is `(false, 0)`. -/
theorem pdf_kernel_margins_refused (side a b : Std.U64) (h : side.toNat ≤ a.toNat + b.toNat) :
    pdf_content_extent side a b = ok (false, 0#u64) := by
  rw [content_exact, if_neg (fun hlt => Nat.lt_irrefl _ (Nat.lt_of_lt_of_le hlt h))]

/-- A point value that fits is exactly `72` times the micro-inch value. -/
theorem pdf_kernel_points_exact (x y : Std.U64) (h : pdf_points x = ok (true, y)) :
    y.toNat = x.toNat * 72 := by
  rw [points_exact] at h
  by_cases hb : x.toNat * 72 < 18446744073709551616
  · rw [if_pos hb] at h
    have ey : BitVec.ofNat 64 (x.toNat * 72) = y := congrArg Prod.snd (Result.ok.inj h)
    rw [← ey]
    exact ofNat_lit 64 _ (Nat.lt_of_lt_of_le hb (by decide))
  · rw [if_neg hb] at h
    exact absurd (congrArg Prod.fst (Result.ok.inj h) : false = true) Bool.false_ne_true

/-- One inch (`1000000` micro-inches) is `72000000` micro-points. -/
theorem pdf_kernel_points_inch : pdf_points 1000000#u64 = ok (true, 72000000#u64) := by
  rw [points_exact]
  rfl

end MoliProofs
