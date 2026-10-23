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


/-! ## Flex layout: resolving flexible lengths (`src/layout/flex.rs`, CSS Flexbox 9.7) (G1)

`MoliSpec.Flex` states one line's resolution. The kernels of `proof/extract_algebra.rs` that
production calls are proved equal to their field functions here; the loop of 9.7 step 5 and the
line are bound to the kernels at the end of the section. Helpers are prefixed `fx_`. -/

/-- The length of a mapped list, by induction (the core lemma routes through `propext`). -/
private theorem fx_length_map {α β : Type} (f : α → β) : ∀ l : List α, (l.map f).length = l.length
  | [] => rfl
  | _ :: r => congrArg Nat.succ (fx_length_map f r)

/-- Word equality as naturals. -/
private theorem fx_eq_iff {w : Nat} (x y : BitVec w) : x = y ↔ x.toNat = y.toNat :=
  ⟨fun h => h ▸ rfl, BitVec.eq_of_toNat_eq⟩

/-- A kernel's result depends only on the natural number of a word. -/
private theorem fx_cong {w : Nat} {α : Type} (F : BitVec w → Result α) {y z : BitVec w}
    (h : y.toNat = z.toNat) : F y = F z :=
  congrArg F (BitVec.eq_of_toNat_eq h)

/-- The capped value of an optional maximum, as the kernel's `if` form. -/
private theorem fx_cap_cont {α : Type} (F : Std.U64 → Result α) (has : Bool) (b x : Std.U64) :
    (if has = true then (if x > b then F b else F x) else F x) =
      F (BitVec.ofNat 64 (Flex.capAt (optOf has b) x.toNat)) := by
  have hx : Flex.capAt (optOf has b) x.toNat < 2 ^ 64 :=
    Nat.lt_of_le_of_lt (Flex.capAt_le (optOf has b) x.toNat) x.isLt
  cases has with
  | false =>
      rw [if_neg Bool.false_ne_true]
      exact fx_cong F (by rw [ofNat_lit 64 _ hx]; rfl)
  | true =>
      rw [if_pos rfl]
      by_cases h : x.toNat ≤ b.toNat
      · have hg : ¬ x > b := fun g =>
          Nat.lt_irrefl _ (Nat.lt_of_lt_of_le ((bv_lt_iff b x).mp g) h)
        rw [if_neg hg]
        exact fx_cong F (by
          rw [ofNat_lit 64 _ hx]
          show x.toNat = (if x.toNat ≤ b.toNat then x.toNat else b.toNat)
          rw [if_pos h])
      · have hg : x > b := (bv_lt_iff b x).mpr (Nat.lt_of_not_le h)
        rw [if_pos hg]
        exact fx_cong F (by
          rw [ofNat_lit 64 _ hx]
          show b.toNat = (if x.toNat ≤ b.toNat then x.toNat else b.toNat)
          rw [if_neg h])

/-- The `clampSize` pick: the value, or the minimum when the value is below it. -/
private theorem fx_pick_nat (lo : Std.U64) (c : Nat) (hc : c < 2 ^ 64) :
    (if lo > BitVec.ofNat 64 c then ok lo else ok (BitVec.ofNat 64 c)) =
      ok (BitVec.ofNat 64 (if lo.toNat ≤ c then c else lo.toNat)) := by
  by_cases h : lo.toNat ≤ c
  · have hg : ¬ lo > BitVec.ofNat 64 c := fun g => by
      have g' := (bv_lt_iff (BitVec.ofNat 64 c) lo).mp g
      rw [ofNat_lit 64 c hc] at g'
      exact Nat.lt_irrefl _ (Nat.lt_of_lt_of_le g' h)
    rw [if_neg hg, if_pos h]
  · have hg : lo > BitVec.ofNat 64 c :=
      (bv_lt_iff (BitVec.ofNat 64 c) lo).mpr (by rw [ofNat_lit 64 c hc]; exact Nat.lt_of_not_le h)
    rw [if_pos hg, if_neg h, ofNat_toNat_eq]

/-- Theorem F1: the extracted `flex_clamp` is `Flex.clampSize` (CSS 2.1 10.4, the minimum wins
    when the bounds cross), for every input. -/
theorem flex_clamp_refines (value lo : Std.U64) (has_hi : Bool) (hi : Std.U64) :
    flex_clamp value lo has_hi hi =
      ok (BitVec.ofNat 64 (Flex.clampSize lo.toNat (optOf has_hi hi) value.toNat)) := by
  unfold flex_clamp
  refine (fx_cap_cont (fun capped => if lo > capped then ok lo else ok capped) has_hi hi value).trans ?_
  exact fx_pick_nat lo _ (Nat.lt_of_le_of_lt (Flex.capAt_le (optOf has_hi hi) value.toNat) value.isLt)

/-- Theorem F2: the extracted `flex_auto_min` is `Flex.autoMin` (CSS Flexbox 4.5), for every
    input: zero for a scroll container, else the capped content size. -/
theorem flex_auto_min_refines (content : Std.U64) (has_spec : Bool) (spec : Std.U64)
    (has_max : Bool) (max : Std.U64) (scroll : Bool) :
    flex_auto_min content has_spec spec has_max max scroll =
      ok (BitVec.ofNat 64 (Flex.autoMin content.toNat (optOf has_spec spec) (optOf has_max max)
        scroll)) := by
  unfold flex_auto_min
  cases scroll with
  | true => rfl
  | false =>
      refine (fx_cap_cont (fun sized => if has_max = true then
          (if sized > max then ok max else ok sized) else ok sized) has_spec spec content).trans ?_
      refine (fx_cap_cont ok has_max max
        (BitVec.ofNat 64 (Flex.capAt (optOf has_spec spec) content.toNat))).trans ?_
      exact congrArg ok (congrArg (BitVec.ofNat 64) (congrArg (Flex.capAt (optOf has_max max))
        (ofNat_lit 64 _ (Nat.lt_of_le_of_lt (Flex.capAt_le (optOf has_spec spec) content.toNat)
          content.isLt))))

/-- Theorem F3: the extracted `flex_inflexible` is `Flex.inflexible` (CSS Flexbox 9.7 step 3),
    for every input. -/
theorem flex_inflexible_refines (grow : Bool) (factor : Std.U32) (base hypo : Std.U64) :
    flex_inflexible grow factor base hypo =
      ok (Flex.inflexible grow factor.toNat base.toNat hypo.toNat) := by
  unfold flex_inflexible Flex.inflexible
  by_cases hf : factor.toNat = 0
  · rw [if_pos ((fx_eq_iff factor 0#u32).mpr hf), if_pos hf]
  · rw [if_neg (fun e => hf ((fx_eq_iff factor 0#u32).mp e)), if_neg hf]
    cases grow with
    | true =>
        rw [if_pos rfl]
        exact congrArg ok (decide_congr (bv_lt_iff hypo base))
    | false =>
        rw [if_neg Bool.false_ne_true]
        exact congrArg ok (decide_congr (bv_lt_iff base hypo))

/-- The saturated magnitude of a word below `2^64`, passed to the kernel's continuation. -/
private theorem fx_mag {α : Type} (F : Std.U32 → Result α) (x : Nat) (hx : x < 2 ^ 64) :
    (if (BitVec.ofNat 64 x : Std.U64) ≤ 4294967295#u64 then
        F (UScalar.cast .U32 (BitVec.ofNat 64 x)) else F 4294967295#u32) =
      F (BitVec.ofNat 32 (Flex.satFree x)) := by
  by_cases hs : x ≤ 4294967295
  · have hle : (BitVec.ofNat 64 x : Std.U64) ≤ 4294967295#u64 :=
      (bv_le_iff _ _).mpr (by rw [ofNat_lit 64 x hx, ofNat_lit 64 4294967295 (by decide)]; exact hs)
    rw [if_pos hle]
    refine fx_cong F ?_
    show (BitVec.ofNat 32 (BitVec.ofNat 64 x).toNat).toNat = (BitVec.ofNat 32 (Flex.satFree x)).toNat
    rw [ofNat_lit 64 x hx, Flex.satFree_of_le hs]
  · have hgt : ¬ ((BitVec.ofNat 64 x : Std.U64) ≤ 4294967295#u64) := fun e => hs (by
      have h2 := (bv_le_iff _ _).mp e
      rw [ofNat_lit 64 x hx, ofNat_lit 64 4294967295 (by decide)] at h2
      exact h2)
    have hsat : Flex.satFree x = 4294967295 := by
      unfold Flex.satFree Flex.freeCap
      rw [if_neg hs]
    rw [if_neg hgt, hsat]

/-- Theorem F4: the extracted `flex_free` is `Flex.freeFields` (steps 1, 4 and 5b), for every
    input: the grow flag and the magnitude, saturated at `u32::MAX`. -/
theorem flex_free_refines (cap used : Std.U64) :
    flex_free cap used =
      ok (decide (used.toNat < cap.toNat),
        BitVec.ofNat 32 (Flex.satFree (Flex.absDiff cap.toNat used.toNat))) := by
  unfold flex_free
  by_cases h : used.toNat ≤ cap.toNat
  · have g : cap ≥ used := (bv_le_iff used cap).mpr h
    have hl : cap.toNat - used.toNat < 2 ^ 64 :=
      Nat.lt_of_le_of_lt (Nat.sub_le _ _) cap.isLt
    rw [if_pos g, sub_ok cap used h, ok_bind]
    refine (fx_mag (fun m => ok (decide (used < cap), m)) (cap.toNat - used.toNat) hl).trans ?_
    rw [Flex.absDiff_of_le h, decide_congr (bv_lt_iff used cap)]
  · have g : ¬ cap ≥ used := fun e => h ((bv_le_iff used cap).mp e)
    have h' : cap.toNat ≤ used.toNat := Nat.le_of_lt (Nat.lt_of_not_le h)
    have hl : used.toNat - cap.toNat < 2 ^ 64 :=
      Nat.lt_of_le_of_lt (Nat.sub_le _ _) used.isLt
    rw [if_neg g, sub_ok used cap h', ok_bind]
    refine (fx_mag (fun m => ok (decide (used < cap), m)) (used.toNat - cap.toNat) hl).trans ?_
    rw [Flex.absDiff_of_ge h', decide_congr (bv_lt_iff used cap)]

/-- The `u32` to `u64` widening is the identity on values. -/
private theorem fx_cast64 (x : Std.U32) :
    (UScalar.cast .U64 x : Std.U64) = BitVec.ofNat 64 x.toNat :=
  rfl

/-- The `u64` to `u32` narrowing of a word below `2^64` is the word of its value below `2^32`. -/
private theorem fx_cast32 (x : Nat) (hx : x < 2 ^ 64) :
    (UScalar.cast .U32 (BitVec.ofNat 64 x) : Std.U32) = BitVec.ofNat 32 x := by
  show BitVec.ofNat 32 (BitVec.ofNat 64 x).toNat = _
  rw [ofNat_lit 64 x hx]

/-- Theorem F5: the extracted `flex_limit_free` is `Flex.limitFree` (step 5b), for every input
    of `u32`, `u32`, `u64`: the product is formed only after the factor sum tests below one. -/
theorem flex_limit_free_refines (rem initial : Std.U32) (fsum : Std.U64) :
    flex_limit_free rem initial fsum =
      ok (BitVec.ofNat 32 (Flex.limitFree rem.toNat initial.toNat fsum.toNat)) := by
  unfold flex_limit_free Flex.limitFree Flex.factorOne
  have hI : initial.toNat ≤ 4294967295 := Nat.le_of_lt_succ initial.isLt
  by_cases hf : fsum.toNat < 1000000
  · have hg : fsum < 1000000#u64 :=
      (bv_lt_iff fsum _).mpr (by rw [ofNat_lit 64 1000000 (by decide)]; exact hf)
    have hP : initial.toNat * fsum.toNat < 2 ^ 64 := by
      have h1 : initial.toNat * fsum.toNat ≤ 4294967295 * 1000000 :=
        Nat.le_trans (Nat.mul_le_mul_left _ (Nat.le_of_lt hf)) (Nat.mul_le_mul_right _ hI)
      exact Nat.lt_of_le_of_lt h1 (by decide)
    have hI64 : initial.toNat < 2 ^ 64 := Nat.lt_of_le_of_lt hI (by decide)
    have hmul : (BitVec.ofNat 64 initial.toNat).toNat * fsum.toNat =
        initial.toNat * fsum.toNat := by
      rw [ofNat_lit 64 _ hI64]
    have hq : initial.toNat * fsum.toNat / 1000000 < 2 ^ 64 :=
      Nat.lt_of_le_of_lt (div_le_self' _ 1000000 (by decide)) hP
    have hR : rem.toNat < 2 ^ 64 := Nat.lt_of_lt_of_le rem.isLt (by decide)
    rw [if_pos hg]
    unfold lift
    rw [fx_cast64 initial, ok_bind, mul_ok (BitVec.ofNat 64 initial.toNat) fsum
      (by rw [hmul]; exact hP), ok_bind, hmul,
      div_lit (BitVec.ofNat 64 (initial.toNat * fsum.toNat)) (by decide) (by decide),
      ok_bind, ofNat_lit 64 _ hP, fx_cast64 rem, ok_bind]
    rw [if_pos hf]
    by_cases hq' : initial.toNat * fsum.toNat / 1000000 < rem.toNat
    · have hlt : (BitVec.ofNat 64 (initial.toNat * fsum.toNat / 1000000) : Std.U64) <
          BitVec.ofNat 64 rem.toNat :=
        (bv_lt_iff _ _).mpr (by rw [ofNat_lit 64 _ hq, ofNat_lit 64 _ hR]; exact hq')
      rw [if_pos hlt, if_pos hq', fx_cast32 _ hq]
    · have hlt : ¬ (BitVec.ofNat 64 (initial.toNat * fsum.toNat / 1000000) : Std.U64) <
          BitVec.ofNat 64 rem.toNat := fun e => hq' (by
        have h2 := (bv_lt_iff _ _).mp e
        rw [ofNat_lit 64 _ hq, ofNat_lit 64 _ hR] at h2
        exact h2)
      rw [if_neg hlt, if_neg hq', ofNat_toNat_eq]
  · have hgt : ¬ fsum < 1000000#u64 := fun e => hf (by
      have h2 := (bv_lt_iff _ _).mp e
      rw [ofNat_lit 64 1000000 (by decide)] at h2
      exact h2)
    rw [if_neg hgt, if_neg hf, ofNat_toNat_eq]

/-- Theorem F6: the extracted `flex_raw_weight` is `Flex.rawWeight` (step 5c), for every input:
    the product of two `u32` values fits `u64`, so the scaled shrink factor is exact. -/
theorem flex_raw_weight_refines (grow : Bool) (factor base : Std.U32) :
    flex_raw_weight grow factor base =
      ok (BitVec.ofNat 64 (Flex.rawWeight grow factor.toNat base.toNat)) := by
  unfold flex_raw_weight Flex.rawWeight Flex.factorOne
  cases grow with
  | true => rfl
  | false =>
      rw [if_neg Bool.false_ne_true]
      unfold lift
      have hF : factor.toNat < 2 ^ 64 := Nat.lt_of_lt_of_le factor.isLt (by decide)
      have hB : base.toNat < 2 ^ 64 := Nat.lt_of_lt_of_le base.isLt (by decide)
      have hFB : factor.toNat * base.toNat < 2 ^ 64 :=
        Nat.lt_of_le_of_lt (Nat.mul_le_mul (Nat.le_of_lt_succ factor.isLt)
          (Nat.le_of_lt_succ base.isLt)) (by decide)
      have hm : (BitVec.ofNat 64 factor.toNat).toNat * (BitVec.ofNat 64 base.toNat).toNat =
          factor.toNat * base.toNat := by
        rw [ofNat_lit 64 _ hF, ofNat_lit 64 _ hB]
      rw [fx_cast64 factor, ok_bind, fx_cast64 base, ok_bind,
        mul_ok (BitVec.ofNat 64 factor.toNat) (BitVec.ofNat 64 base.toNat)
          (by rw [hm]; exact hFB), ok_bind, hm,
        div_lit (BitVec.ofNat 64 (factor.toNat * base.toNat)) (by decide) (by decide),
        ofNat_lit 64 _ hFB]
      rfl

/-- Theorem F7: the extracted `flex_px` is `Flex.pxSnap` (the pixel of a unit edge), for every
    input below the kernel's bound `u + 32 < 2^64`. -/
theorem flex_px_refines (u : Std.U64) (h : u.toNat + 32 < 2 ^ 64) :
    flex_px u = ok (BitVec.ofNat 64 (Flex.pxSnap u.toNat)) := by
  unfold flex_px Flex.pxSnap
  rw [add_lit u h, ok_bind, div_lit (BitVec.ofNat 64 (u.toNat + 32)) (by decide) (by decide),
    ofNat_lit 64 _ h]

/-- Theorem F8: the extracted `flex_freeze` is `Flex.freezeRule` (step 5e), for every input. -/
theorem flex_freeze_refines (smin smax vmin vmax : Std.U64) :
    flex_freeze smin smax vmin vmax =
      ok (Flex.freezeRule smin.toNat smax.toNat vmin.toNat vmax.toNat) := by
  unfold flex_freeze Flex.freezeRule
  by_cases h : smin.toNat = smax.toNat
  · rw [if_pos ((fx_eq_iff smin smax).mpr h), if_pos h]
  · rw [if_neg (fun e => h ((fx_eq_iff smin smax).mp e)), if_neg h]
    by_cases h2 : smax.toNat < smin.toNat
    · rw [if_pos ((bv_lt_iff smax smin).mpr h2), if_pos h2]
      exact congrArg ok (decide_congr (bv_lt_iff (0#u64) vmin))
    · rw [if_neg (fun e => h2 ((bv_lt_iff smax smin).mp e)), if_neg h2]
      exact congrArg ok (decide_congr (bv_lt_iff (0#u64) vmax))

/-- Checked division by a nonzero word, as the quotient of the naturals. -/
private theorem fx_div {w : Nat} (a b : BitVec w) (h : 0 < b.toNat) :
    (a / b : Result (BitVec w)) = ok (BitVec.ofNat w (a.toNat / b.toNat)) := by
  show checkedDiv a b = _
  unfold checkedDiv
  have hne : ¬ b.toNat = 0 := fun e => by
    rw [e] at h
    exact Nat.lt_irrefl 0 h
  rw [if_neg hne]

/-- Saturating difference of two words, as the kernel's `if x > y` branch. -/
private theorem fx_satsub_gt (x y : Std.U64) :
    (if x > y then x - y else ok 0#u64) = ok (BitVec.ofNat 64 (x.toNat - y.toNat)) := by
  by_cases h : y.toNat < x.toNat
  · rw [if_pos ((bv_lt_iff y x).mpr h), sub_ok x y (Nat.le_of_lt h)]
  · have hg : ¬ x > y := fun g => h ((bv_lt_iff y x).mp g)
    rw [if_neg hg, Arith.sub_eq_zero_of_le x.toNat y.toNat (Nat.le_of_not_lt h)]

/-- Saturating difference, as the kernel's `if base >= share` branch. -/
private theorem fx_satsub_ge (x y : Std.U64) :
    (if x ≥ y then x - y else ok 0#u64) = ok (BitVec.ofNat 64 (x.toNat - y.toNat)) := by
  by_cases h : y.toNat ≤ x.toNat
  · rw [if_pos ((bv_le_iff y x).mpr h), sub_ok x y h]
  · have hg : ¬ x ≥ y := fun g => h ((bv_le_iff y x).mp g)
    rw [if_neg hg, Arith.sub_eq_zero_of_le x.toNat y.toNat (Nat.le_of_lt (Nat.lt_of_not_le h))]

/-- Theorem F9: the extracted `flex_reduce` is `Flex.reduceFields` (the weight divided by the
    divisor of the round's total), for every input. -/
theorem flex_reduce_refines (weight total : Std.U64) :
    flex_reduce weight total =
      ok ((Flex.reduceFields weight.toNat total.toNat).1,
        BitVec.ofNat 32 (Flex.reduceFields weight.toNat total.toNat).2) := by
  unfold flex_reduce Flex.reduceFields
  by_cases hw : weight.toNat ≤ total.toNat
  · have gw : weight ≤ total := (bv_le_iff _ _).mpr hw
    rw [if_pos gw, if_pos hw]
    by_cases ht : total.toNat ≤ Flex.freeCap
    · have gt : total ≤ 4294967295#u64 :=
        (bv_le_iff _ _).mpr (by rw [ofNat_lit 64 4294967295 (by decide)]; exact ht)
      have hw1 : weight.toNat / 1 < 2 ^ 64 :=
        Nat.lt_of_le_of_lt (div_le_self' _ 1 (by decide)) weight.isLt
      rw [if_pos gt, ok_bind]
      try dsimp only
      rw [div_lit (k := 1) weight (by decide) (by decide), ok_bind]
      unfold lift
      rw [ok_bind, fx_cast32 _ hw1, Flex.divisor_of_fits ht]
    · have gt : ¬ total ≤ 4294967295#u64 := fun e => ht (by
        have h2 := (bv_le_iff _ _).mp e
        rw [ofNat_lit 64 4294967295 (by decide)] at h2
        exact h2)
      have hdiv32 : total.toNat / 4294967296 < 2 ^ 32 :=
        Nat.lt_of_le_of_lt (Flex.div_le_of_lt_mul (k := 4294967295) (by decide)
        (Nat.lt_of_lt_of_eq total.isLt (by decide))) (by decide)
      have hdivlt : total.toNat / 4294967296 < 2 ^ 64 := Nat.lt_of_lt_of_le hdiv32 (by decide)
      have hD : total.toNat / 4294967296 + 1 < 2 ^ 64 :=
        Nat.lt_of_le_of_lt (Nat.succ_le_of_lt hdiv32) (by decide)
      have hDpos : 0 < total.toNat / 4294967296 + 1 := Nat.succ_pos _
      have hwD : weight.toNat / (total.toNat / 4294967296 + 1) < 2 ^ 64 :=
        Nat.lt_of_le_of_lt (div_le_self' _ (total.toNat / 4294967296 + 1) (Nat.succ_pos _)) weight.isLt
      have hc : Flex.freeCap + 1 = 4294967296 := rfl
      rw [if_neg gt, div_lit (k := 4294967296) total (by decide) (by decide), ok_bind]
      try dsimp only
      rw [add_lit (BitVec.ofNat 64 (total.toNat / 4294967296))
        (by rw [ofNat_lit 64 _ hdivlt]; exact Nat.lt_of_le_of_lt (Nat.succ_le_of_lt hdiv32) (by decide)),
        ok_bind]
      try dsimp only
      rw [ofNat_lit 64 _ hdivlt, fx_div weight (BitVec.ofNat 64 (total.toNat / 4294967296 + 1))
        (by rw [ofNat_lit 64 _ hD]; exact hDpos), ok_bind, ofNat_lit 64 _ hD]
      try dsimp only
      unfold lift
      rw [ok_bind, fx_cast32 _ hwD]
      unfold Flex.divisorOf
      rw [if_neg ht, hc]
  · have gw : ¬ weight ≤ total := fun e => hw ((bv_le_iff _ _).mp e)
    rw [if_neg gw, if_neg hw]


/-- A cumulative part never exceeds the free space (for any total, a zero total gives zero). -/
private theorem fx_pre_le_free (R Q T : Nat) (hQ : Q ≤ T) : Flex.pre R Q T ≤ R := by
  by_cases hT0 : 0 < T
  · exact Flex.pre_le_of_le hT0 hQ
  · have hz : T = 0 := Nat.eq_zero_of_le_zero (Nat.le_of_not_lt hT0)
    unfold Flex.pre
    rw [if_pos hz]
    exact Nat.zero_le _

/-- Theorem F10: the extracted `flex_share` is `Flex.shareFields` (9.7 step 5c, cumulative
    rounding), for every `u32` input, including a zero total and `before + weight > total`. -/
theorem flex_share_refines (free before weight total : Std.U32) :
    flex_share free before weight total =
      ok ((Flex.shareFields free.toNat before.toNat weight.toNat total.toNat).1,
        BitVec.ofNat 32 (Flex.shareFields free.toNat before.toNat weight.toNat total.toNat).2) := by
  unfold flex_share Flex.shareFields
  unfold lift
  refine (ok_bind _ _).trans ?_
  refine (ok_bind _ _).trans ?_
  refine (ok_bind _ _).trans ?_
  refine (ok_bind _ _).trans ?_
  rw [fx_cast64 free, fx_cast64 before, fx_cast64 weight, fx_cast64 total]
  have hR : free.toNat < 2 ^ 32 := free.isLt
  have hP : before.toNat < 2 ^ 32 := before.isLt
  have hW : weight.toNat < 2 ^ 32 := weight.isLt
  have hT : total.toNat < 2 ^ 32 := total.isLt
  have hR64 : free.toNat < 2 ^ 64 := Nat.lt_of_lt_of_le hR (by decide)
  have hP64 : before.toNat < 2 ^ 64 := Nat.lt_of_lt_of_le hP (by decide)
  have hW64 : weight.toNat < 2 ^ 64 := Nat.lt_of_lt_of_le hW (by decide)
  have hT64 : total.toNat < 2 ^ 64 := Nat.lt_of_lt_of_le hT (by decide)
  have hPW : before.toNat + weight.toNat < 2 ^ 64 :=
    Nat.lt_of_lt_of_le (Nat.add_lt_add hP hW) (by decide)
  rw [add_ok (BitVec.ofNat 64 before.toNat) (BitVec.ofNat 64 weight.toNat)
    (by rw [ofNat_lit 64 _ hP64, ofNat_lit 64 _ hW64]; exact hPW)]
  refine (ok_bind _ _).trans ?_
  rw [ofNat_lit 64 _ hP64, ofNat_lit 64 _ hW64]
  by_cases hPWT : before.toNat + weight.toNat ≤ total.toNat
  · have hle : (BitVec.ofNat 64 (before.toNat + weight.toNat) : Std.U64) ≤
        BitVec.ofNat 64 total.toNat :=
      (bv_le_iff _ _).mpr (by rw [ofNat_lit 64 _ hPW, ofNat_lit 64 _ hT64]; exact hPWT)
    rw [if_pos hle, if_pos hPWT]
    have hQ32 : before.toNat + weight.toNat < 2 ^ 32 := Nat.lt_of_le_of_lt hPWT hT
    have hdiv : total.toNat / 2 < 2 ^ 64 :=
      Nat.lt_of_le_of_lt (div_le_self' _ 2 (by decide)) hT64
    have hb1 : free.toNat * (before.toNat + weight.toNat) < 2 ^ 64 :=
      Nat.lt_of_le_of_lt (Nat.mul_le_mul (Nat.le_of_lt_succ hR) (Nat.le_of_lt_succ hQ32))
        (by decide)
    have hb2 : free.toNat * (before.toNat + weight.toNat) + total.toNat / 2 < 2 ^ 64 :=
      Nat.lt_of_le_of_lt (Nat.add_le_add
        (Nat.mul_le_mul (Nat.le_of_lt_succ hR) (Nat.le_of_lt_succ hQ32))
        (Nat.le_of_lt_succ (Nat.lt_of_le_of_lt (div_le_self' _ 2 (by decide)) hT))) (by decide)
    have hb3 : free.toNat * before.toNat < 2 ^ 64 :=
      Nat.lt_of_le_of_lt (Nat.mul_le_mul (Nat.le_of_lt_succ hR) (Nat.le_of_lt_succ hP))
        (by decide)
    have hb4 : free.toNat * before.toNat + total.toNat / 2 < 2 ^ 64 :=
      Nat.lt_of_le_of_lt (Nat.add_le_add
        (Nat.mul_le_mul (Nat.le_of_lt_succ hR) (Nat.le_of_lt_succ hP))
        (Nat.le_of_lt_succ (Nat.lt_of_le_of_lt (div_le_self' _ 2 (by decide)) hT))) (by decide)
    have hpre1 : Flex.pre free.toNat (before.toNat + weight.toNat) total.toNat < 2 ^ 64 :=
      Nat.lt_of_le_of_lt (fx_pre_le_free _ _ _ hPWT) hR64
    have hpre0 : Flex.pre free.toNat before.toNat total.toNat < 2 ^ 64 :=
      Nat.lt_of_le_of_lt (fx_pre_le_free _ _ _ (Nat.le_trans (Nat.le_add_right _ _) hPWT)) hR64
    have hmono : Flex.pre free.toNat before.toNat total.toNat ≤
        Flex.pre free.toNat (before.toNat + weight.toNat) total.toNat :=
      Flex.pre_mono free.toNat total.toNat (Nat.le_add_right _ _)
    have hsub : (BitVec.ofNat 64 (Flex.pre free.toNat before.toNat total.toNat)).toNat ≤
        (BitVec.ofNat 64 (Flex.pre free.toNat (before.toNat + weight.toNat) total.toNat)).toNat := by
      rw [ofNat_lit 64 _ hpre0, ofNat_lit 64 _ hpre1]
      exact hmono
    by_cases hT0 : total.toNat = 0
    · have hPW0 : before.toNat + weight.toNat = 0 := Nat.le_zero.mp (hT0 ▸ hPWT)
      have hP0 : before.toNat = 0 :=
        Nat.le_zero.mp (Nat.le_trans (Nat.le_add_right _ _) (Nat.le_of_eq hPW0))
      have hz : (BitVec.ofNat 64 total.toNat : Std.U64) = 0#u64 :=
        (fx_eq_iff _ _).mpr (by rw [ofNat_lit 64 _ hT64]; exact hT0)
      have hpreHi : (free.toNat * (before.toNat + weight.toNat) + total.toNat / 2) / 1 =
          Flex.pre free.toNat (before.toNat + weight.toNat) total.toNat := by
        unfold Flex.pre
        rw [if_pos hT0, hPW0, hT0, Nat.mul_zero]
        try rfl
      have hpreLo : (free.toNat * before.toNat + total.toNat / 2) / 1 =
          Flex.pre free.toNat before.toNat total.toNat := by
        unfold Flex.pre
        rw [if_pos hT0, hP0, hT0, Nat.mul_zero]
        try rfl
      rw [if_pos hz]
      refine (ok_bind _ _).trans ?_
      rw [mul_ok (BitVec.ofNat 64 free.toNat) (BitVec.ofNat 64 (before.toNat + weight.toNat))
        (by rw [ofNat_lit 64 _ hR64, ofNat_lit 64 _ hPW]; exact hb1)]
      refine (ok_bind _ _).trans ?_
      rw [ofNat_lit 64 _ hR64, ofNat_lit 64 _ hPW]
      rw [div_lit (k := 2) (BitVec.ofNat 64 total.toNat) (by decide) (by decide)]
      refine (ok_bind _ _).trans ?_
      rw [ofNat_lit 64 _ hT64]
      rw [add_ok (BitVec.ofNat 64 (free.toNat * (before.toNat + weight.toNat)))
        (BitVec.ofNat 64 (total.toNat / 2))
        (by rw [ofNat_lit 64 _ hb1, ofNat_lit 64 _ hdiv]; exact hb2)]
      refine (ok_bind _ _).trans ?_
      rw [ofNat_lit 64 _ hb1, ofNat_lit 64 _ hdiv]
      rw [fx_div (BitVec.ofNat 64 (free.toNat * (before.toNat + weight.toNat) + total.toNat / 2))
        (BitVec.ofNat 64 1) (by decide)]
      refine (ok_bind _ _).trans ?_
      rw [ofNat_lit 64 _ hb2, ofNat_lit 64 1 (by decide), hpreHi]
      rw [mul_ok (BitVec.ofNat 64 free.toNat) (BitVec.ofNat 64 before.toNat)
        (by rw [ofNat_lit 64 _ hR64, ofNat_lit 64 _ hP64]; exact hb3)]
      refine (ok_bind _ _).trans ?_
      rw [ofNat_lit 64 _ hR64, ofNat_lit 64 _ hP64]
      rw [add_ok (BitVec.ofNat 64 (free.toNat * before.toNat))
        (BitVec.ofNat 64 (total.toNat / 2))
        (by rw [ofNat_lit 64 _ hb3, ofNat_lit 64 _ hdiv]; exact hb4)]
      refine (ok_bind _ _).trans ?_
      rw [ofNat_lit 64 _ hb3, ofNat_lit 64 _ hdiv]
      rw [fx_div (BitVec.ofNat 64 (free.toNat * before.toNat + total.toNat / 2))
        (BitVec.ofNat 64 1) (by decide)]
      refine (ok_bind _ _).trans ?_
      rw [ofNat_lit 64 _ hb4, ofNat_lit 64 1 (by decide), hpreLo]
      rw [sub_ok (BitVec.ofNat 64 (Flex.pre free.toNat (before.toNat + weight.toNat) total.toNat))
        (BitVec.ofNat 64 (Flex.pre free.toNat before.toNat total.toNat)) hsub]
      refine (ok_bind _ _).trans ?_
      rw [ofNat_lit 64 _ hpre1, ofNat_lit 64 _ hpre0]
      refine (ok_bind _ _).trans ?_
      rw [fx_cast32 _ (Nat.lt_of_le_of_lt (Nat.sub_le _ _) hpre1)]
      try rfl
    · have htpos : 0 < total.toNat := Nat.pos_of_ne_zero hT0
      have hz : ¬ ((BitVec.ofNat 64 total.toNat : Std.U64) = 0#u64) := fun e => hT0 (by
        have h2 := (fx_eq_iff _ _).mp e
        rw [ofNat_lit 64 _ hT64] at h2
        exact h2)
      have hpreHi : (free.toNat * (before.toNat + weight.toNat) + total.toNat / 2) /
          total.toNat = Flex.pre free.toNat (before.toNat + weight.toNat) total.toNat := by
        unfold Flex.pre
        rw [if_neg hT0]
      have hpreLo : (free.toNat * before.toNat + total.toNat / 2) / total.toNat =
          Flex.pre free.toNat before.toNat total.toNat := by
        unfold Flex.pre
        rw [if_neg hT0]
      rw [if_neg hz]
      refine (ok_bind _ _).trans ?_
      have hb1' := hb1
      rw [mul_ok (BitVec.ofNat 64 free.toNat) (BitVec.ofNat 64 (before.toNat + weight.toNat))
        (by rw [ofNat_lit 64 _ hR64, ofNat_lit 64 _ hPW]; exact hb1)]
      refine (ok_bind _ _).trans ?_
      rw [ofNat_lit 64 _ hR64, ofNat_lit 64 _ hPW]
      rw [div_lit (k := 2) (BitVec.ofNat 64 total.toNat) (by decide) (by decide)]
      refine (ok_bind _ _).trans ?_
      rw [ofNat_lit 64 _ hT64]
      rw [add_ok (BitVec.ofNat 64 (free.toNat * (before.toNat + weight.toNat)))
        (BitVec.ofNat 64 (total.toNat / 2))
        (by rw [ofNat_lit 64 _ hb1, ofNat_lit 64 _ hdiv]; exact hb2)]
      refine (ok_bind _ _).trans ?_
      rw [ofNat_lit 64 _ hb1, ofNat_lit 64 _ hdiv]
      rw [fx_div (BitVec.ofNat 64 (free.toNat * (before.toNat + weight.toNat) + total.toNat / 2))
        (BitVec.ofNat 64 total.toNat) (by rw [ofNat_lit 64 _ hT64]; exact htpos)]
      refine (ok_bind _ _).trans ?_
      rw [ofNat_lit 64 _ hb2, ofNat_lit 64 _ hT64, hpreHi]
      rw [mul_ok (BitVec.ofNat 64 free.toNat) (BitVec.ofNat 64 before.toNat)
        (by rw [ofNat_lit 64 _ hR64, ofNat_lit 64 _ hP64]; exact hb3)]
      refine (ok_bind _ _).trans ?_
      rw [ofNat_lit 64 _ hR64, ofNat_lit 64 _ hP64]
      rw [add_ok (BitVec.ofNat 64 (free.toNat * before.toNat))
        (BitVec.ofNat 64 (total.toNat / 2))
        (by rw [ofNat_lit 64 _ hb3, ofNat_lit 64 _ hdiv]; exact hb4)]
      refine (ok_bind _ _).trans ?_
      rw [ofNat_lit 64 _ hb3, ofNat_lit 64 _ hdiv]
      rw [fx_div (BitVec.ofNat 64 (free.toNat * before.toNat + total.toNat / 2))
        (BitVec.ofNat 64 total.toNat) (by rw [ofNat_lit 64 _ hT64]; exact htpos)]
      refine (ok_bind _ _).trans ?_
      rw [ofNat_lit 64 _ hb4, ofNat_lit 64 _ hT64, hpreLo]
      rw [sub_ok (BitVec.ofNat 64 (Flex.pre free.toNat (before.toNat + weight.toNat) total.toNat))
        (BitVec.ofNat 64 (Flex.pre free.toNat before.toNat total.toNat)) hsub]
      refine (ok_bind _ _).trans ?_
      rw [ofNat_lit 64 _ hpre1, ofNat_lit 64 _ hpre0]
      refine (ok_bind _ _).trans ?_
      rw [fx_cast32 _ (Nat.lt_of_le_of_lt (Nat.sub_le _ _) hpre1)]
      try rfl
  · have hle' : ¬ ((BitVec.ofNat 64 (before.toNat + weight.toNat) : Std.U64) ≤
        BitVec.ofNat 64 total.toNat) := fun e => hPWT (by
      have h2 := (bv_le_iff _ _).mp e
      rw [ofNat_lit 64 _ hPW, ofNat_lit 64 _ hT64] at h2
      exact h2)
    rw [if_neg hle', if_neg hPWT]
    try rfl

/-- A clamped value stays below `2^64` when its inputs do. -/
private theorem fx_clamp_lt (lo v : Nat) (hi : Option Nat) (hlo : lo < 2 ^ 64) (hv : v < 2 ^ 64) :
    Flex.clampSize lo hi v < 2 ^ 64 := by
  unfold Flex.clampSize
  by_cases h : lo ≤ Flex.capAt hi v
  · rw [if_pos h]
    exact Nat.lt_of_le_of_lt (Flex.capAt_le hi v) hv
  · rw [if_neg h]
    exact hlo

/-- Theorem F11: the extracted `flex_target` is `Flex.targetFields` (steps 5c and 5d), for
    every input whose checked sums stay below `2^64`: growing, the clamped `base + share` and
    its violations; shrinking, the clamped saturating `base - share` and its violations, the
    saturating differences being taken as minima. -/
theorem flex_target_refines (grow : Bool) (base share lo : Std.U64) (has_hi : Bool) (hi : Std.U64)
    (hg : grow = true → base.toNat + share.toNat < 2 ^ 64)
    (hs : grow = false →
      Flex.clampSize lo.toNat (optOf has_hi hi) (base.toNat - share.toNat) + share.toNat < 2 ^ 64) :
    flex_target grow base share lo has_hi hi =
      ok (BitVec.ofNat 64 (Flex.targetFields grow base.toNat share.toNat lo.toNat
          (optOf has_hi hi)).1,
        BitVec.ofNat 64 (Flex.targetFields grow base.toNat share.toNat lo.toNat
          (optOf has_hi hi)).2.1,
        BitVec.ofNat 64 (Flex.targetFields grow base.toNat share.toNat lo.toNat
          (optOf has_hi hi)).2.2) := by
  have hlo : lo.toNat < 2 ^ 64 := Nat.lt_of_lt_of_le lo.isLt (by decide)
  cases grow with
  | true =>
      have hb : base.toNat + share.toNat < 2 ^ 64 := hg rfl
      unfold flex_target Flex.targetFields
      try dsimp only
      rw [if_pos rfl, add_ok base share hb]
      refine (ok_bind _ _).trans ?_
      rw [flex_clamp_refines]
      refine (ok_bind _ _).trans ?_
      rw [ofNat_lit 64 _ hb]
      have hC : Flex.clampSize lo.toNat (optOf has_hi hi) (base.toNat + share.toNat) < 2 ^ 64 :=
        fx_clamp_lt _ _ _ hlo hb
      by_cases hcs : base.toNat + share.toNat < Flex.clampSize lo.toNat (optOf has_hi hi)
          (base.toNat + share.toNat)
      · rw [if_pos ((bv_lt_iff _ _).mpr (by rw [ofNat_lit 64 _ hb, ofNat_lit 64 _ hC]; exact hcs))]
        refine (ok_bind _ _).trans ?_
        rw [sub_ok (BitVec.ofNat 64 (Flex.clampSize lo.toNat (optOf has_hi hi)
              (base.toNat + share.toNat)))
            (BitVec.ofNat 64 (base.toNat + share.toNat))
            (by rw [ofNat_lit 64 _ hb, ofNat_lit 64 _ hC]; exact Nat.le_of_lt hcs)]
        refine (ok_bind _ _).trans ?_
        rw [sub_ok (BitVec.ofNat 64 (base.toNat + share.toNat))
          (BitVec.ofNat 64 (base.toNat + share.toNat)) (Nat.le_refl _)]
        refine (ok_bind _ _).trans ?_
        rw [ofNat_lit 64 _ hC, ofNat_lit 64 _ hb, Nat.sub_self,
          Arith.sub_eq_zero_of_le (base.toNat + share.toNat)
            (Flex.clampSize lo.toNat (optOf has_hi hi) (base.toNat + share.toNat)) (Nat.le_of_lt hcs)]
        rfl
      · have hle : Flex.clampSize lo.toNat (optOf has_hi hi) (base.toNat + share.toNat) ≤
            base.toNat + share.toNat := Nat.le_of_not_lt hcs
        rw [if_neg (fun e => hcs (by
            have h2 := (bv_lt_iff _ _).mp e
            rw [ofNat_lit 64 _ hb, ofNat_lit 64 _ hC] at h2
            exact h2))]
        refine (ok_bind _ _).trans ?_
        rw [sub_ok (BitVec.ofNat 64 (Flex.clampSize lo.toNat (optOf has_hi hi)
              (base.toNat + share.toNat)))
            (BitVec.ofNat 64 (Flex.clampSize lo.toNat (optOf has_hi hi)
              (base.toNat + share.toNat))) (Nat.le_refl _)]
        refine (ok_bind _ _).trans ?_
        rw [sub_ok (BitVec.ofNat 64 (base.toNat + share.toNat))
          (BitVec.ofNat 64 (Flex.clampSize lo.toNat (optOf has_hi hi)
            (base.toNat + share.toNat)))
          (by rw [ofNat_lit 64 _ hb, ofNat_lit 64 _ hC]; exact hle)]
        refine (ok_bind _ _).trans ?_
        rw [ofNat_lit 64 _ hC, ofNat_lit 64 _ hb, Nat.sub_self,
          Arith.sub_eq_zero_of_le (Flex.clampSize lo.toNat (optOf has_hi hi)
            (base.toNat + share.toNat)) (base.toNat + share.toNat) hle]
        rfl
  | false =>
      have hs' := hs rfl
      unfold flex_target Flex.targetFields
      try dsimp only
      rw [if_neg Bool.false_ne_true]
      by_cases hsb : share.toNat < base.toNat
      · rw [if_pos ((bv_lt_iff share base).mpr hsb)]
        refine (ok_bind _ _).trans ?_
        rw [sub_ok base share (Nat.le_of_lt hsb)]
        refine (ok_bind _ _).trans ?_
        have hd : base.toNat - share.toNat < 2 ^ 64 :=
          Nat.lt_of_le_of_lt (Nat.sub_le _ _) base.isLt
        rw [flex_clamp_refines, ofNat_lit 64 _ hd]
        refine (ok_bind _ _).trans ?_
        have hC0 : Flex.clampSize lo.toNat (optOf has_hi hi) (base.toNat - share.toNat) < 2 ^ 64 :=
          fx_clamp_lt _ _ _ hlo hd
        rw [add_ok (BitVec.ofNat 64 (Flex.clampSize lo.toNat (optOf has_hi hi)
            (base.toNat - share.toNat))) share
          (by rw [ofNat_lit 64 _ hC0]; exact hs')]
        refine (ok_bind _ _).trans ?_
        rw [ofNat_lit 64 _ hC0]
        by_cases hcab : base.toNat < Flex.clampSize lo.toNat (optOf has_hi hi)
            (base.toNat - share.toNat) + share.toNat
        · rw [if_pos ((bv_lt_iff _ _).mpr (by rw [ofNat_lit 64 _ hs']; exact hcab))]
          refine (ok_bind _ _).trans ?_
          rw [sub_ok (BitVec.ofNat 64 (Flex.clampSize lo.toNat (optOf has_hi hi)
              (base.toNat - share.toNat) + share.toNat)) base
              (by rw [ofNat_lit 64 _ hs']; exact Nat.le_of_lt hcab)]
          refine (ok_bind _ _).trans ?_
          rw [sub_ok base base (Nat.le_refl _)]
          refine (ok_bind _ _).trans ?_
          rw [ofNat_lit 64 _ hs', Nat.sub_self, Arith.sub_eq_zero_of_le base.toNat
            (Flex.clampSize lo.toNat (optOf has_hi hi) (base.toNat - share.toNat) + share.toNat)
            (Nat.le_of_lt hcab)]
          rfl
        · have hcle : Flex.clampSize lo.toNat (optOf has_hi hi) (base.toNat - share.toNat) +
              share.toNat ≤ base.toNat := Nat.le_of_not_lt hcab
          rw [if_neg (fun e => hcab (by
              have h2 := (bv_lt_iff _ _).mp e
              rw [ofNat_lit 64 _ hs'] at h2
              exact h2))]
          refine (ok_bind _ _).trans ?_
          rw [sub_ok (BitVec.ofNat 64 (Flex.clampSize lo.toNat (optOf has_hi hi)
              (base.toNat - share.toNat) + share.toNat))
              (BitVec.ofNat 64 (Flex.clampSize lo.toNat (optOf has_hi hi)
              (base.toNat - share.toNat) + share.toNat)) (Nat.le_refl _)]
          refine (ok_bind _ _).trans ?_
          rw [sub_ok base (BitVec.ofNat 64 (Flex.clampSize lo.toNat (optOf has_hi hi)
              (base.toNat - share.toNat) + share.toNat))
            (by rw [ofNat_lit 64 _ hs']; exact hcle)]
          refine (ok_bind _ _).trans ?_
          rw [ofNat_lit 64 _ hs', Nat.sub_self, Arith.sub_eq_zero_of_le
            (Flex.clampSize lo.toNat (optOf has_hi hi) (base.toNat - share.toNat) + share.toNat)
            base.toNat hcle]
          rfl
      · have hbs : base.toNat - share.toNat = 0 :=
          Arith.sub_eq_zero_of_le _ _ (Nat.le_of_not_lt hsb)
        rw [if_neg (fun e => hsb ((bv_lt_iff _ _).mp e))]
        refine (ok_bind _ _).trans ?_
        rw [sub_ok base base (Nat.le_refl _)]
        refine (ok_bind _ _).trans ?_
        have hbb : base.toNat - base.toNat < 2 ^ 64 :=
          Nat.lt_of_le_of_lt (Nat.sub_le _ _) base.isLt
        rw [flex_clamp_refines, ofNat_lit 64 _ hbb, Nat.sub_self, hbs]
        refine (ok_bind _ _).trans ?_
        rw [hbs] at hs'
        have hC0 : Flex.clampSize lo.toNat (optOf has_hi hi) 0 < 2 ^ 64 :=
          fx_clamp_lt _ _ _ hlo (by decide)
        rw [add_ok (BitVec.ofNat 64 (Flex.clampSize lo.toNat (optOf has_hi hi) 0)) share
          (by rw [ofNat_lit 64 _ hC0]; exact hs')]
        refine (ok_bind _ _).trans ?_
        rw [ofNat_lit 64 _ hC0]
        by_cases hcab : base.toNat < Flex.clampSize lo.toNat (optOf has_hi hi) 0 + share.toNat
        · rw [if_pos ((bv_lt_iff _ _).mpr (by rw [ofNat_lit 64 _ hs']; exact hcab))]
          refine (ok_bind _ _).trans ?_
          rw [sub_ok (BitVec.ofNat 64 (Flex.clampSize lo.toNat (optOf has_hi hi) 0 + share.toNat))
              base (by rw [ofNat_lit 64 _ hs']; exact Nat.le_of_lt hcab)]
          refine (ok_bind _ _).trans ?_
          rw [sub_ok base base (Nat.le_refl _)]
          refine (ok_bind _ _).trans ?_
          rw [ofNat_lit 64 _ hs', Nat.sub_self, Arith.sub_eq_zero_of_le base.toNat
            (Flex.clampSize lo.toNat (optOf has_hi hi) 0 + share.toNat) (Nat.le_of_lt hcab)]
          rfl
        · have hcle : Flex.clampSize lo.toNat (optOf has_hi hi) 0 + share.toNat ≤ base.toNat :=
            Nat.le_of_not_lt hcab
          rw [if_neg (fun e => hcab (by
              have h2 := (bv_lt_iff _ _).mp e
              rw [ofNat_lit 64 _ hs'] at h2
              exact h2))]
          refine (ok_bind _ _).trans ?_
          rw [sub_ok (BitVec.ofNat 64 (Flex.clampSize lo.toNat (optOf has_hi hi) 0 + share.toNat))
              (BitVec.ofNat 64 (Flex.clampSize lo.toNat (optOf has_hi hi) 0 + share.toNat))
              (Nat.le_refl _)]
          refine (ok_bind _ _).trans ?_
          rw [sub_ok base (BitVec.ofNat 64 (Flex.clampSize lo.toNat (optOf has_hi hi) 0 + share.toNat))
              (by rw [ofNat_lit 64 _ hs']; exact hcle)]
          refine (ok_bind _ _).trans ?_
          rw [ofNat_lit 64 _ hs', Nat.sub_self, Arith.sub_eq_zero_of_le
            (Flex.clampSize lo.toNat (optOf has_hi hi) 0 + share.toNat) base.toNat hcle]
          rfl


/-! ### Kernel consequences (the transfers the G1 line rests on) -/

/-- The kernel's clamp is at least its minimum (CSS 2.1 10.4; `Flex.clamp_ge_lo`). -/
theorem flex_kernel_clamp_ge_lo (value lo : Std.U64) (has_hi : Bool) (hi r : Std.U64)
    (h : flex_clamp value lo has_hi hi = ok r) : lo.toNat ≤ r.toNat := by
  rw [flex_clamp_refines] at h
  rw [← Result.ok.inj h, ofNat_lit 64 _ (fx_clamp_lt _ _ _ lo.isLt value.isLt)]
  exact Flex.clamp_ge_lo _ _ _

/-- With a maximum at least the minimum, the kernel's clamp is at most the maximum
    (`Flex.clamp_le_hi`). -/
theorem flex_kernel_clamp_le_hi (value lo hi r : Std.U64) (hlh : lo.toNat ≤ hi.toNat)
    (h : flex_clamp value lo true hi = ok r) : r.toNat ≤ hi.toNat := by
  rw [flex_clamp_refines] at h
  rw [← Result.ok.inj h, ofNat_lit 64 _ (fx_clamp_lt _ _ _ lo.isLt value.isLt)]
  exact Flex.clamp_le_hi _ _ _ hlh

/-- The kernel's automatic minimum never exceeds a definite maximum (`Flex.autoMin_le_max`). -/
theorem flex_kernel_auto_min_le_max (content spec max r : Std.U64) (has_spec : Bool)
    (scroll : Bool) (h : flex_auto_min content has_spec spec true max scroll = ok r) :
    r.toNat ≤ max.toNat := by
  rw [flex_auto_min_refines] at h
  have key : Flex.autoMin content.toNat (optOf has_spec spec) (optOf true max) scroll ≤
      max.toNat := Flex.autoMin_le_max _ _ _ _
  rw [← Result.ok.inj h, ofNat_lit 64 _ (Nat.lt_of_le_of_lt key max.isLt)]
  exact key

/-- A scroll container's automatic minimum size is zero (`Flex.autoMin_scroll`). -/
theorem flex_kernel_auto_min_scroll_zero (content spec max r : Std.U64) (has_spec has_max : Bool)
    (h : flex_auto_min content has_spec spec has_max max true = ok r) : r = 0#u64 := by
  rw [flex_auto_min_refines] at h
  rw [← Result.ok.inj h]
  rfl

/-- The grow mode is the test `used < cap` (`Flex.free_grow_iff`). -/
theorem flex_kernel_free_mode (cap used : Std.U64) (g : Bool) (m : Std.U32)
    (h : flex_free cap used = ok (g, m)) : g = true ↔ used.toNat < cap.toNat := by
  rw [flex_free_refines] at h
  have e : decide (used.toNat < cap.toNat) = g := congrArg Prod.fst (Result.ok.inj h)
  constructor
  · intro hg
    rw [← e] at hg
    exact of_decide_eq_true hg
  · intro hl
    rw [← e]
    exact decide_eq_true hl

/-- Step 5b never hands out more than the remaining free space, and exactly it once the
    unfrozen factors reach one (`Flex.limitFree_le`, `Flex.limitFree_of_ge`). -/
theorem flex_kernel_limit_free_le (rem initial : Std.U32) (fsum : Std.U64) (r : Std.U32)
    (h : flex_limit_free rem initial fsum = ok r) :
    r.toNat ≤ rem.toNat ∧ (Flex.factorOne ≤ fsum.toNat → r.toNat = rem.toNat) := by
  rw [flex_limit_free_refines] at h
  have hr : r.toNat = Flex.limitFree rem.toNat initial.toNat fsum.toNat := by
    rw [← Result.ok.inj h, ofNat_lit 32 _ (Nat.lt_of_le_of_lt (Flex.limitFree_le _ _ _) rem.isLt)]
  refine ⟨?_, fun hge => ?_⟩
  · rw [hr]
    exact Flex.limitFree_le _ _ _
  · rw [hr, Flex.limitFree_of_ge hge]

/-- A weight no larger than the round's total is kept, and its quotient fits `u32`
    (`Flex.reduce_total_fits`). -/
theorem flex_kernel_reduce_fits (weight total : Std.U64) (r : Std.U32) (hw : weight ≤ total)
    (h : flex_reduce weight total = ok (true, r)) : r.toNat ≤ 4294967295 := by
  rw [flex_reduce_refines] at h
  have hle : weight.toNat ≤ total.toNat := (bv_le_iff _ _).mp hw
  have e2 : BitVec.ofNat 32 (Flex.reduceFields weight.toNat total.toNat).2 = r :=
    congrArg Prod.snd (Result.ok.inj h)
  rw [← e2]
  exact Nat.le_of_lt_succ (BitVec.isLt _)

/-- Shares are proportional to the weights, within one unit (`Flex.share_proportional`). -/
theorem flex_kernel_share_proportional (free before weight total s : Std.U32)
    (hT : 0 < total.toNat) (hfit : before.toNat + weight.toNat ≤ total.toNat)
    (h : flex_share free before weight total = ok (true, s)) :
    s.toNat * total.toNat < free.toNat * weight.toNat + total.toNat ∧
      free.toNat * weight.toNat < s.toNat * total.toNat + total.toNat := by
  rw [flex_share_refines] at h
  have hsf : Flex.shareFields free.toNat before.toNat weight.toNat total.toNat =
      (true, Flex.shareOf free.toNat before.toNat weight.toNat total.toNat) := by
    unfold Flex.shareFields
    rw [if_pos hfit]
  rw [hsf] at h
  have e2 : BitVec.ofNat 32 (Flex.shareOf free.toNat before.toNat weight.toNat total.toNat) = s :=
    congrArg Prod.snd (Result.ok.inj h)
  have hle : Flex.shareOf free.toNat before.toNat weight.toNat total.toNat ≤ free.toNat :=
    Nat.le_trans (Nat.sub_le _ _) (Flex.pre_le_of_le hT hfit)
  have hs : s.toNat = Flex.shareOf free.toNat before.toNat weight.toNat total.toNat := by
    rw [← e2, ofNat_lit 32 _ (Nat.lt_of_le_of_lt hle free.isLt)]
  rw [hs]
  exact Flex.share_proportional free.toNat before.toNat weight.toNat hT

/-- A zero flex factor sum of violations freezes every item (`Flex.freeze_zero_total`). -/
theorem flex_kernel_freeze_zero_total (smin smax vmin vmax : Std.U64) (h : smin.toNat = smax.toNat) :
    flex_freeze smin smax vmin vmax = ok true := by
  rw [flex_freeze_refines]
  rw [Flex.freeze_zero_total _ _ (h)]

/-- A positive total violation freezes the items with a min violation (`Flex.freeze_positive_total`). -/
theorem flex_kernel_freeze_positive_total (smin smax vmin vmax : Std.U64)
    (h : smax.toNat < smin.toNat) :
    flex_freeze smin smax vmin vmax = ok (decide (0 < vmin.toNat)) := by
  rw [flex_freeze_refines, Flex.freeze_positive_total _ _ h]

/-- A negative total violation freezes the items with a max violation
    (`Flex.freeze_negative_total`). -/
theorem flex_kernel_freeze_negative_total (smin smax vmin vmax : Std.U64)
    (h : smin.toNat < smax.toNat) :
    flex_freeze smin smax vmin vmax = ok (decide (0 < vmax.toNat)) := by
  rw [flex_freeze_refines, Flex.freeze_negative_total _ _ h]


/-! ## The shipped line over the kernels (`src/layout/flex.rs` `resolve_units`) (G1)

Each kernel is read as its `ok` value in naturals (`FlexLine.v*`); the model `FlexLine.m*` mirrors
the production loop with those values and the spec's list structure. The binding theorems say
the model equals `Flex.resolveSlots` and `Flex.resolveLine` under the size bounds production
guarantees, so the shipped line inherits the spec's properties. -/

namespace FlexLine

/-- The clamp's `ok` value as a natural (`flex_clamp`, read with `has_hi` as `hi.isSome`). -/
def vClamp (v lo : Nat) (hi : Option Nat) : Nat :=
  match flex_clamp (BitVec.ofNat 64 v) (BitVec.ofNat 64 lo) hi.isSome
      (BitVec.ofNat 64 (hi.getD 0)) with
  | .ok r => r.toNat
  | .fail _ => 0

/-- The automatic minimum's `ok` value (`flex_auto_min`). -/
def vAutoMin (content : Nat) (spec max : Option Nat) (scroll : Bool) : Nat :=
  match flex_auto_min (BitVec.ofNat 64 content) spec.isSome (BitVec.ofNat 64 (spec.getD 0))
      max.isSome (BitVec.ofNat 64 (max.getD 0)) scroll with
  | .ok r => r.toNat
  | .fail _ => 0

/-- The inflexibility test's `ok` value (`flex_inflexible`). -/
def vInfl (g : Bool) (f base hypo : Nat) : Bool :=
  match flex_inflexible g (BitVec.ofNat 32 f) (BitVec.ofNat 64 base) (BitVec.ofNat 64 hypo) with
  | .ok b => b
  | .fail _ => false

/-- The free space's `ok` value (`flex_free`): the grow flag and the magnitude. -/
def vFree (cap used : Nat) : Bool × Nat :=
  match flex_free (BitVec.ofNat 64 cap) (BitVec.ofNat 64 used) with
  | .ok (b, m) => (b, m.toNat)
  | .fail _ => (false, 0)

/-- Step 5b's `ok` value (`flex_limit_free`). -/
def vLimit (rem initial fsum : Nat) : Nat :=
  match flex_limit_free (BitVec.ofNat 32 rem) (BitVec.ofNat 32 initial) (BitVec.ofNat 64 fsum) with
  | .ok r => r.toNat
  | .fail _ => 0

/-- The raw weight's `ok` value (`flex_raw_weight`). -/
def vRaw (g : Bool) (f base : Nat) : Nat :=
  match flex_raw_weight g (BitVec.ofNat 32 f) (BitVec.ofNat 32 base) with
  | .ok r => r.toNat
  | .fail _ => 0

/-- The reduced weight's `ok` value (`flex_reduce`). -/
def vReduce (w total : Nat) : Nat :=
  match flex_reduce (BitVec.ofNat 64 w) (BitVec.ofNat 64 total) with
  | .ok (_, r) => r.toNat
  | .fail _ => 0

/-- The share's `ok` value (`flex_share`). -/
def vShare (R P w T : Nat) : Nat :=
  match flex_share (BitVec.ofNat 32 R) (BitVec.ofNat 32 P) (BitVec.ofNat 32 w)
      (BitVec.ofNat 32 T) with
  | .ok (_, s) => s.toNat
  | .fail _ => 0

/-- The target and violations' `ok` values (`flex_target`). -/
def vTarget (g : Bool) (base share lo : Nat) (hi : Option Nat) : Nat × Nat × Nat :=
  match flex_target g (BitVec.ofNat 64 base) (BitVec.ofNat 64 share) (BitVec.ofNat 64 lo)
      hi.isSome (BitVec.ofNat 64 (hi.getD 0)) with
  | .ok (c, a, b) => (c.toNat, a.toNat, b.toNat)
  | .fail _ => (0, 0, 0)

/-- The freeze rule's `ok` value (`flex_freeze`). -/
def vFreeze (smin smax vmin vmax : Nat) : Bool :=
  match flex_freeze (BitVec.ofNat 64 smin) (BitVec.ofNat 64 smax) (BitVec.ofNat 64 vmin)
      (BitVec.ofNat 64 vmax) with
  | .ok b => b
  | .fail _ => false

/-- The pixel of a unit edge (`flex_px`). -/
def vPx (u : Nat) : Nat :=
  match flex_px (BitVec.ofNat 64 u) with
  | .ok r => r.toNat
  | .fail _ => 0

/-- A bound option as the kernels' `(has, value)` pair reads back: `optOf` of the views. -/
private theorem fx_optOf_view (hi : Option Nat) (h : ∀ x, hi = some x → x < 2 ^ 64) :
    optOf hi.isSome (BitVec.ofNat 64 (hi.getD 0)) = hi := by
  cases hi with
  | none => rfl
  | some x =>
      show (if true = true then some (BitVec.ofNat 64 x).toNat else none) = some x
      rw [if_pos rfl, ofNat_lit 64 x (h x rfl)]

/-- The clamp view is the spec's clamp under the word bounds. -/
theorem vClamp_eq (v lo : Nat) (hi : Option Nat) (hv : v < 2 ^ 64) (hlo : lo < 2 ^ 64)
    (hh : ∀ x, hi = some x → x < 2 ^ 64) : vClamp v lo hi = Flex.clampSize lo hi v := by
  unfold vClamp
  rw [flex_clamp_refines]
  have e : optOf hi.isSome (BitVec.ofNat 64 (hi.getD 0)) = hi := fx_optOf_view hi hh
  have hc : Flex.clampSize lo hi v < 2 ^ 64 := by
    unfold Flex.clampSize
    by_cases h : lo ≤ Flex.capAt hi v
    · rw [if_pos h]
      exact Nat.lt_of_le_of_lt (Flex.capAt_le hi v) hv
    · rw [if_neg h]
      exact hlo
  have e2 : (BitVec.ofNat 64 (Flex.clampSize (BitVec.ofNat 64 lo).toNat
      (optOf hi.isSome (BitVec.ofNat 64 (hi.getD 0))) (BitVec.ofNat 64 v).toNat)).toNat =
      Flex.clampSize lo hi v := by
    rw [e, ofNat_lit 64 v hv, ofNat_lit 64 lo hlo]
    exact ofNat_lit 64 _ hc
  dsimp only
  exact e2

end FlexLine


namespace FlexLine

/-- The automatic minimum view is the spec's `autoMin` under the word bounds. -/
theorem vAutoMin_eq (content : Nat) (spec max : Option Nat) (scroll : Bool) (hc : content < 2 ^ 64)
    (hs : ∀ x, spec = some x → x < 2 ^ 64) (hm : ∀ x, max = some x → x < 2 ^ 64) :
    vAutoMin content spec max scroll = Flex.autoMin content spec max scroll := by
  unfold vAutoMin
  rw [flex_auto_min_refines]
  dsimp only
  rw [ofNat_lit 64 content hc, fx_optOf_view spec hs, fx_optOf_view max hm,
    ofNat_lit 64 _ (Nat.lt_of_le_of_lt (Flex.autoMin_le_content _ _ _ _) hc)]

/-- The inflexibility view is the spec's test under the word bounds. -/
theorem vInfl_eq (g : Bool) (f base hypo : Nat) (hf : f < 2 ^ 32) (hb : base < 2 ^ 64)
    (hh : hypo < 2 ^ 64) : vInfl g f base hypo = Flex.inflexible g f base hypo := by
  unfold vInfl
  rw [flex_inflexible_refines]
  dsimp only
  rw [ofNat_lit 64 base hb, ofNat_lit 64 hypo hh]
  rw [ofNat_lit 32 f hf]

/-- The free space view is the spec's `freeFields` under the word bounds. -/
theorem vFree_eq (cap used : Nat) (hc : cap < 2 ^ 64) (hu : used < 2 ^ 64) :
    vFree cap used = Flex.freeFields cap used := by
  unfold vFree Flex.freeFields
  rw [flex_free_refines]
  dsimp only
  rw [ofNat_lit 64 cap hc, ofNat_lit 64 used hu,
    ofNat_lit 32 _ (Nat.lt_of_le_of_lt (Flex.satFree_le_cap _) (by decide))]

/-- The step 5b view is the spec's `limitFree` under the word bounds. -/
theorem vLimit_eq (rem initial fsum : Nat) (hr : rem < 2 ^ 32) (hi : initial < 2 ^ 32)
    (hf : fsum < 2 ^ 64) : vLimit rem initial fsum = Flex.limitFree rem initial fsum := by
  unfold vLimit
  rw [flex_limit_free_refines]
  dsimp only
  rw [ofNat_lit 32 rem hr, ofNat_lit 32 initial hi, ofNat_lit 64 fsum hf,
    ofNat_lit 32 _ (Nat.lt_of_le_of_lt (Flex.limitFree_le _ _ _) hr)]

/-- A raw weight is below `2^64` when its factor and base are words. -/
theorem rawWeight_lt (g : Bool) (f base : Nat) (hf : f < 2 ^ 32) (hb : base < 2 ^ 32) :
    Flex.rawWeight g f base < 2 ^ 64 := by
  unfold Flex.rawWeight
  cases g with
  | true => exact Nat.lt_of_lt_of_le hf (by decide)
  | false =>
      have hfb : f * base < 2 ^ 64 :=
        Nat.lt_of_le_of_lt (Nat.mul_le_mul (Nat.le_of_lt_succ hf) (Nat.le_of_lt_succ hb))
          (by decide)
      exact Nat.lt_of_le_of_lt (div_le_self' _ Flex.factorOne (by unfold Flex.factorOne; decide)) hfb

/-- The raw weight view is the spec's `rawWeight` under the word bounds. -/
theorem vRaw_eq (g : Bool) (f base : Nat) (hf : f < 2 ^ 32) (hb : base < 2 ^ 32) :
    vRaw g f base = Flex.rawWeight g f base := by
  unfold vRaw
  rw [flex_raw_weight_refines]
  dsimp only
  rw [ofNat_lit 32 f hf, ofNat_lit 32 base hb, ofNat_lit 64 _ (rawWeight_lt g f base hf hb)]

/-- A reduced weight is below `2^32` (`Flex.reduce_total_fits`). -/
theorem reduceFields_snd_lt (w total : Nat) : (Flex.reduceFields w total).2 < 2 ^ 32 := by
  unfold Flex.reduceFields
  by_cases h : w ≤ total
  · rw [if_pos h]
    exact Nat.lt_of_le_of_lt (Nat.le_trans (Flex.div_mono (Flex.divisorOf total)
      (Flex.divisor_pos total) h) (Flex.reduce_total_fits total)) (by decide)
  · rw [if_neg h]
    exact by decide

/-- The reduce view is the spec's reduced weight under the word bounds. -/
theorem vReduce_eq (w total : Nat) (hw : w < 2 ^ 64) (ht : total < 2 ^ 64) :
    vReduce w total = (Flex.reduceFields w total).2 := by
  unfold vReduce
  rw [flex_reduce_refines]
  dsimp only
  rw [ofNat_lit 64 w hw, ofNat_lit 64 total ht, ofNat_lit 32 _ (reduceFields_snd_lt w total)]

end FlexLine


namespace FlexLine

/-- The freeze view is the spec's `freezeRule` under the word bounds. -/
theorem vFreeze_eq (smin smax vmin vmax : Nat) (h1 : smin < 2 ^ 64) (h2 : smax < 2 ^ 64)
    (h3 : vmin < 2 ^ 64) (h4 : vmax < 2 ^ 64) :
    vFreeze smin smax vmin vmax = Flex.freezeRule smin smax vmin vmax := by
  unfold vFreeze
  rw [flex_freeze_refines]
  dsimp only
  rw [ofNat_lit 64 smin h1, ofNat_lit 64 smax h2, ofNat_lit 64 vmin h3, ofNat_lit 64 vmax h4]

/-- The pixel view is the spec's `pxSnap` below the kernel's bound. -/
theorem vPx_eq (u : Nat) (h : u + 32 < 2 ^ 64) : vPx u = Flex.pxSnap u := by
  have hu : u < 2 ^ 64 := Nat.lt_of_le_of_lt (Nat.le_add_right u 32) h
  unfold vPx
  rw [flex_px_refines (BitVec.ofNat 64 u) (by rw [ofNat_lit 64 u hu]; exact h)]
  dsimp only
  rw [ofNat_lit 64 u hu]
  exact ofNat_lit 64 _ (Nat.lt_of_le_of_lt (div_le_self' _ 64 (by decide)) h)

/-- A clamped value at most `8589934590` when its minimum and value are (no `max`, which the
    core order lemmas route through `propext`). -/
theorem clampSize_le_big (lo : Nat) (hi : Option Nat) (v : Nat) (hl : lo ≤ 4294967295)
    (hv : v ≤ 8589934590) : Flex.clampSize lo hi v ≤ 8589934590 := by
  unfold Flex.clampSize
  by_cases h : lo ≤ Flex.capAt hi v
  · rw [if_pos h]
    exact Nat.le_trans (Flex.capAt_le hi v) hv
  · rw [if_neg h]
    exact Nat.le_trans hl (by decide)

/-- Every component of a target is below `2^64` when the sizes are at most `freeCap`. -/
theorem targetFields_lt (g : Bool) (base share lo : Nat) (hi : Option Nat)
    (hb : base ≤ 4294967295) (hs : share ≤ 4294967295) (hl : lo ≤ 4294967295) :
    (Flex.targetFields g base share lo hi).1 < 2 ^ 64 ∧
      (Flex.targetFields g base share lo hi).2.1 < 2 ^ 64 ∧
      (Flex.targetFields g base share lo hi).2.2 < 2 ^ 64 := by
  have hsum : base + share ≤ 8589934590 := Nat.le_trans (Nat.add_le_add hb hs) (by decide)
  have h1 : (8589934590 : Nat) < 2 ^ 64 := by decide
  have h2 : (8589934590 + 4294967295 : Nat) < 2 ^ 64 := by decide
  have h3 : (4294967295 : Nat) < 2 ^ 64 := by decide
  cases g with
  | true =>
      unfold Flex.targetFields
      rw [if_pos rfl]
      have hc := clampSize_le_big lo hi (base + share) hl hsum
      exact ⟨Nat.lt_of_le_of_lt hc h1,
        Nat.lt_of_le_of_lt (Nat.sub_le _ _) (Nat.lt_of_le_of_lt hc h1),
        Nat.lt_of_le_of_lt (Nat.sub_le _ _) (Nat.lt_of_le_of_lt hsum h1)⟩
  | false =>
      unfold Flex.targetFields
      rw [if_neg Bool.false_ne_true]
      have hc := clampSize_le_big lo hi (base - share) hl
        (Nat.le_trans (Nat.sub_le _ _) (Nat.le_trans hb (by decide)))
      exact ⟨Nat.lt_of_le_of_lt hc h1,
        Nat.lt_of_le_of_lt (Nat.le_trans (Nat.sub_le _ _) (Nat.add_le_add hc hs)) h2,
        Nat.lt_of_le_of_lt (Nat.le_trans (Nat.sub_le _ _) hb) h3⟩

/-- The target view is the spec's `targetFields` for sizes at most `freeCap`. -/
theorem vTarget_eq (g : Bool) (base share lo : Nat) (hi : Option Nat) (hb : base ≤ 4294967295)
    (hs : share ≤ 4294967295) (hl : lo ≤ 4294967295) (hh : ∀ x, hi = some x → x < 2 ^ 64) :
    vTarget g base share lo hi = Flex.targetFields g base share lo hi := by
  have hsum : base + share ≤ 8589934590 := Nat.le_trans (Nat.add_le_add hb hs) (by decide)
  have hbb : base < 2 ^ 64 := Nat.lt_of_le_of_lt hb (by decide)
  have hss : share < 2 ^ 64 := Nat.lt_of_le_of_lt hs (by decide)
  have hll : lo < 2 ^ 64 := Nat.lt_of_le_of_lt hl (by decide)
  have hgrow : g = true → base + share < 2 ^ 64 := fun _ =>
    Nat.lt_of_le_of_lt hsum (by decide)
  have hshrink : g = false → Flex.clampSize lo hi (base - share) + share < 2 ^ 64 := fun _ =>
    Nat.lt_of_le_of_lt (Nat.add_le_add (clampSize_le_big lo hi (base - share) hl
      (Nat.le_trans (Nat.sub_le _ _) (Nat.le_trans hb (by decide)))) hs) (by decide)
  unfold vTarget
  rw [flex_target_refines g (BitVec.ofNat 64 base) (BitVec.ofNat 64 share) (BitVec.ofNat 64 lo)
    hi.isSome (BitVec.ofNat 64 (hi.getD 0))
    (fun h => by rw [ofNat_lit 64 base hbb, ofNat_lit 64 share hss]; exact hgrow h)
    (fun h => by
      rw [ofNat_lit 64 base hbb, ofNat_lit 64 share hss, fx_optOf_view hi hh,
        ofNat_lit 64 lo hll]
      exact hshrink h)]
  dsimp only
  have e : optOf hi.isSome (BitVec.ofNat 64 (hi.getD 0)) = hi := fx_optOf_view hi hh
  obtain ⟨t1, t2, t3⟩ := targetFields_lt g base share lo hi hb hs hl
  rw [e, ofNat_lit 64 base hbb, ofNat_lit 64 share hss, ofNat_lit 64 lo hll,
    ofNat_lit 64 _ t1, ofNat_lit 64 _ t2, ofNat_lit 64 _ t3]

end FlexLine


namespace FlexLine

/-- The bounds production guarantees: every size is a word at most `freeCap`. The line length is
    bounded separately by `MaxItems`, so every sum below is a `u64`. -/
def ItemsOk (items : List Flex.Item) : Prop :=
  ∀ it, it ∈ items → it.base ≤ 4294967295 ∧ it.lo ≤ 4294967295 ∧
    (∀ h, it.hi = some h → h ≤ 4294967295) ∧ it.grow ≤ 4294967295 ∧ it.shrink ≤ 4294967295

/-- The slots' bounds: their items are as above, and their targets are at most `2 * freeCap`
    (a clamped sum of two sizes). -/
def SlotsOk (ss : List Flex.Slot) : Prop :=
  ∀ s, s ∈ ss → s.item.base ≤ 4294967295 ∧ s.item.lo ≤ 4294967295 ∧
    (∀ h, s.item.hi = some h → h ≤ 4294967295) ∧ s.item.grow ≤ 4294967295 ∧
    s.item.shrink ≤ 4294967295 ∧ s.target ≤ 8589934590

/-- The raw weight of a slot (`Flex.Slot.rawU`), read through the kernel. -/
def mRaw (g : Bool) (s : Flex.Slot) : Nat :=
  if s.frozen then 0 else vRaw g (s.item.factor g) s.item.base

/-- The reduced weight of a slot under the round's total (`flex_reduce`). -/
def mWeight (g : Bool) (total : Nat) (s : Flex.Slot) : Nat :=
  vReduce (mRaw g s) total

/-- The cumulative shares of the round, in line order: each slot's share through `flex_share`,
    with `P` the weight before it. -/
def mShares (R T total : Nat) (g : Bool) : Nat → List Flex.Slot → List (Flex.Slot × Nat)
  | _, [] => []
  | P, s :: r =>
      (s, vShare R P (mWeight g total s) T) :: mShares R T total g (P + mWeight g total s) r

/-- The shares of one round, as the production loop computes them (9.7 step 5b and 5c). -/
def mRoundShares (g : Bool) (cap fixed R0 : Nat) (ss : List Flex.Slot) :
    List (Flex.Slot × Nat) :=
  let rem := (vFree cap (fixed + Flex.sumBy Flex.Slot.size ss)).2
  let R := vLimit rem R0 (Flex.sumBy (Flex.Slot.factorU g) ss)
  let total := Flex.sumBy (mRaw g) ss
  let T := Flex.sumBy (mWeight g total) ss
  mShares R T total g 0 ss

/-- The target and violations of an unfrozen slot through `flex_target` (step 5c and 5d); frozen
    slots contribute nothing. -/
def mVT (g : Bool) (e : Flex.Slot × Nat) : Nat × Nat × Nat :=
  if e.1.frozen then (0, 0, 0)
  else vTarget g e.1.item.base e.2 e.1.item.lo e.1.item.hi

/-- The freeze decision of one slot through `flex_freeze` (step 5e). -/
def mStep (g : Bool) (smin smax : Nat) (e : Flex.Slot × Nat) : Flex.Slot :=
  if e.1.frozen then e.1
  else if vFreeze smin smax (mVT g e).2.1 (mVT g e).2.2 then
    ⟨e.1.item, true, (mVT g e).1⟩
  else e.1

/-- One pass of the loop of 9.7 step 5 (`Flex.round`). -/
def mRound (g : Bool) (cap fixed R0 : Nat) (ss : List Flex.Slot) : List Flex.Slot :=
  let es := mRoundShares g cap fixed R0 ss
  let smin := Flex.sumBy (fun e => (mVT g e).2.1) es
  let smax := Flex.sumBy (fun e => (mVT g e).2.2) es
  es.map (mStep g smin smax)

/-- The loop with fuel, as the production loop runs it (`Flex.resolve`). -/
def mResolve (g : Bool) (cap fixed R0 : Nat) : Nat → List Flex.Slot → List Flex.Slot
  | 0, ss => ss
  | f + 1, ss =>
      if Flex.sumBy Flex.Slot.unfrozen ss = 0 then ss
      else mResolve g cap fixed R0 f (mRound g cap fixed R0 ss)

/-- The grow mode through `flex_free` (step 1, the hypothetical sizes as `flex_clamp`). -/
def mGrow (cap fixed : Nat) (items : List Flex.Item) : Bool :=
  (vFree cap (fixed + Flex.sumBy (fun it => vClamp it.base it.lo it.hi) items)).1

/-- The slot of an item after step 3 (`flex_inflexible`). -/
def mInitSlot (g : Bool) (it : Flex.Item) : Flex.Slot :=
  if vInfl g (it.factor g) it.base (vClamp it.base it.lo it.hi) then
    ⟨it, true, vClamp it.base it.lo it.hi⟩
  else ⟨it, false, it.base⟩

/-- The slots after step 3. -/
def mInitSlots (cap fixed : Nat) (items : List Flex.Item) : List Flex.Slot :=
  items.map (mInitSlot (mGrow cap fixed items))

/-- The step 4 free space (`flex_free` of the frozen targets and the flex base sizes). -/
def mInitial (cap fixed : Nat) (items : List Flex.Item) : Nat :=
  (vFree cap (fixed + Flex.sumBy Flex.Slot.size (mInitSlots cap fixed items))).2

/-- The resolved slots of a line, as the production loop computes them. -/
def mResolveSlots (cap fixed : Nat) (items : List Flex.Item) : List Flex.Slot :=
  mResolve (mGrow cap fixed items) cap fixed (mInitial cap fixed items) items.length
    (mInitSlots cap fixed items)

/-- The used main size of a resolved slot: its target when frozen, else its clamped base. -/
def mFinal (s : Flex.Slot) : Nat :=
  if s.frozen then s.target else vClamp s.item.base s.item.lo s.item.hi

/-- The main sizes of a line as the shipped code computes them. -/
def mResolveLine (cap fixed : Nat) (items : List Flex.Item) : List Nat :=
  (mResolveSlots cap fixed items).map mFinal

end FlexLine


namespace FlexLine

/-- The share view is the spec's `shareOf` when the slot fits the round's total. -/
theorem vShare_eq (R P w T : Nat) (hR : R < 2 ^ 32) (hT : T < 2 ^ 32) (hPW : P + w ≤ T) :
    vShare R P w T = Flex.shareOf R P w T := by
  have hP : P < 2 ^ 32 := Nat.lt_of_le_of_lt (Nat.le_trans (Nat.le_add_right P w) hPW) hT
  have hw : w < 2 ^ 32 := Nat.lt_of_le_of_lt (Nat.le_trans (Nat.le_add_left w P) hPW) hT
  have hsf : Flex.shareFields R P w T = (true, Flex.shareOf R P w T) := by
    unfold Flex.shareFields
    rw [if_pos hPW]
  have hb : Flex.shareOf R P w T < 2 ^ 32 :=
    Nat.lt_of_le_of_lt (Nat.le_trans (Nat.sub_le _ _) (fx_pre_le_free R (P + w) T hPW)) hR
  unfold vShare
  rw [flex_share_refines]
  dsimp only
  rw [ofNat_lit 32 R hR, ofNat_lit 32 P hP, ofNat_lit 32 w hw, ofNat_lit 32 T hT, hsf]
  dsimp only
  rw [ofNat_lit 32 _ hb]

/-- The cumulative shares of a round equal `withShares` when every slot fits the total. -/
theorem mShares_eq (g : Bool) (R T total q : Nat) (hR : R < 2 ^ 32) (hT : T < 2 ^ 32)
    (ss : List Flex.Slot) (hW : ∀ s, s ∈ ss → mWeight g total s = s.weight g q) :
    ∀ P, P + Flex.sumBy (fun s => s.weight g q) ss ≤ T →
      mShares R T total g P ss = Flex.withShares g R T q P ss := by
  induction ss with
  | nil => intro P _; rfl
  | cons s r ih =>
      intro P hfit
      have hs : mWeight g total s = s.weight g q := hW s (List.Mem.head r)
      have hfit' : P + s.weight g q ≤ T := by
        have h1 : P + (s.weight g q + Flex.sumBy (fun s => s.weight g q) r) ≤ T := hfit
        rw [← Nat.add_assoc] at h1
        exact Nat.le_trans (Nat.le_add_right _ _) h1
      have hrest : P + s.weight g q + Flex.sumBy (fun s => s.weight g q) r ≤ T := by
        have h1 : P + (s.weight g q + Flex.sumBy (fun s => s.weight g q) r) ≤ T := hfit
        rw [← Nat.add_assoc] at h1
        exact h1
      show (s, vShare R P (mWeight g total s) T) ::
          mShares R T total g (P + mWeight g total s) r =
        (s, Flex.shareOf R P (s.weight g q) T) ::
          Flex.withShares g R T q (P + s.weight g q) r
      rw [hs, vShare_eq R P (s.weight g q) T hR hT hfit', ih (fun t ht => hW t (List.Mem.tail s ht))
        (P + s.weight g q) hrest]

/-- A sum of words each at most `c` is at most the length times `c`. -/
theorem sumBy_le_const {α : Type} (f : α → Nat) (c : Nat) :
    ∀ l : List α, (∀ a, a ∈ l → f a ≤ c) → Flex.sumBy f l ≤ l.length * c
  | [], _ => Nat.zero_le _
  | a :: r, h => by
      have ha : f a ≤ c := h a (List.Mem.head r)
      have hr := sumBy_le_const f c r (fun b hb => h b (List.Mem.tail a hb))
      show f a + Flex.sumBy f r ≤ (r.length + 1) * c
      rw [Flex.add_mul', Nat.one_mul, Nat.add_comm (r.length * c) c]
      exact Nat.add_le_add ha hr

/-- A sum of at most `2^31` words, each at most `8589934590`, stays below `2^64`. -/
theorem sumBy_lt_word {α : Type} (f : α → Nat) (l : List α) (hl : l.length ≤ 2147483648)
    (hf : ∀ a, a ∈ l → f a ≤ 8589934590) : Flex.sumBy f l < 2 ^ 64 :=
  Nat.lt_of_le_of_lt (Nat.le_trans (sumBy_le_const f 8589934590 l hf)
    (Nat.mul_le_mul_right _ hl)) (by decide)

end FlexLine


namespace FlexLine

/-- A line holds at most `2^18` items: every `u64` weight sum of the shipped code is then below
    `2^63`, since each scaled shrink weight is below `2^45`. -/
def MaxItems : Nat := 262144

theorem factor_le (g : Bool) (s : Flex.Slot) (ss : List Flex.Slot) (hs : s ∈ ss)
    (hss : SlotsOk ss) : s.item.factor g ≤ 4294967295 := by
  have h := hss s hs
  unfold Flex.Item.factor
  cases g with
  | true => exact h.2.2.2.1
  | false => exact h.2.2.2.2.1

theorem factor_lt (g : Bool) (s : Flex.Slot) (ss : List Flex.Slot) (hs : s ∈ ss)
    (hss : SlotsOk ss) : s.item.factor g < 2 ^ 32 :=
  Nat.lt_of_le_of_lt (factor_le g s ss hs hss) (by decide)

theorem base_lt (s : Flex.Slot) (ss : List Flex.Slot) (hs : s ∈ ss) (hss : SlotsOk ss) :
    s.item.base < 2 ^ 32 :=
  Nat.lt_of_le_of_lt (hss s hs).1 (by decide)

theorem size_le (s : Flex.Slot) (ss : List Flex.Slot) (hs : s ∈ ss) (hss : SlotsOk ss) :
    Flex.Slot.size s ≤ 8589934590 := by
  have h := hss s hs
  unfold Flex.Slot.size
  by_cases hf : s.frozen = true
  · rw [if_pos hf]
    exact h.2.2.2.2.2
  · rw [if_neg hf]
    exact Nat.le_trans h.1 (by decide)

theorem factorU_le (g : Bool) (s : Flex.Slot) (ss : List Flex.Slot) (hs : s ∈ ss)
    (hss : SlotsOk ss) : Flex.Slot.factorU g s ≤ 4294967295 := by
  unfold Flex.Slot.factorU
  by_cases hf : s.frozen = true
  · rw [if_pos hf]
    exact Nat.zero_le _
  · rw [if_neg hf]
    exact factor_le g s ss hs hss

/-- A scaled shrink weight is below `2^45`. -/
theorem rawWeight_lt45 (g : Bool) (f b : Nat) (hf : f ≤ 4294967295) (hb : b ≤ 4294967295) :
    Flex.rawWeight g f b < 35184372088832 := by
  unfold Flex.rawWeight Flex.factorOne
  cases g with
  | true => exact Nat.lt_of_le_of_lt hf (by decide)
  | false =>
      exact Nat.lt_of_le_of_lt (Flex.div_mono Flex.factorOne (by decide)
        (Nat.mul_le_mul hf hb)) (by decide)

theorem rawU_le (g : Bool) (s : Flex.Slot) (ss : List Flex.Slot) (hs : s ∈ ss)
    (hss : SlotsOk ss) : Flex.Slot.rawU g s ≤ 35184372088832 := by
  unfold Flex.Slot.rawU
  by_cases hf : s.frozen = true
  · rw [if_pos hf]
    exact Nat.zero_le _
  · rw [if_neg hf]
    exact Nat.le_of_lt (rawWeight_lt45 g _ _ (factor_le g s ss hs hss)
      (Nat.le_trans (hss s hs).1 (by decide)))

/-- The raw weight view agrees with `Flex.Slot.rawU` for a slot whose factor and base are words. -/
theorem mRaw_eq (g : Bool) (s : Flex.Slot) (hf : s.item.factor g < 2 ^ 32)
    (hb : s.item.base < 2 ^ 32) : mRaw g s = Flex.Slot.rawU g s := by
  unfold mRaw Flex.Slot.rawU
  by_cases h : s.frozen = true
  · rw [if_pos h, if_pos h]
  · rw [if_neg h, if_neg h, vRaw_eq g _ _ hf hb]

/-- The total weight of a line stays below `2^63` (`MaxItems` items of at most `2^45`). -/
theorem rawTotal_lt (g : Bool) (ss : List Flex.Slot) (hss : SlotsOk ss)
    (hlen : ss.length ≤ MaxItems) : Flex.sumBy (Flex.Slot.rawU g) ss < 2 ^ 64 := by
  have h := sumBy_le_const (Flex.Slot.rawU g) 35184372088832 ss
    (fun t ht => rawU_le g t ss ht hss)
  have h2 : ss.length * 35184372088832 ≤ MaxItems * 35184372088832 :=
    Nat.mul_le_mul_right _ hlen
  exact Nat.lt_of_le_of_lt (Nat.le_trans h h2) (by unfold MaxItems; decide)

/-- The reduced weight of a slot under the round's total is its weight in the round
    (`Flex.reduce_calls`, and `Flex.Slot.weight` is zero for a frozen slot). -/
theorem mWeight_eq (g : Bool) (ss : List Flex.Slot) (s : Flex.Slot) (hs : s ∈ ss)
    (hss : SlotsOk ss) (hlen : ss.length ≤ MaxItems) :
    mWeight g (Flex.sumBy (Flex.Slot.rawU g) ss) s = s.weight g (Flex.divisorFor g ss) := by
  have htot : Flex.sumBy (Flex.Slot.rawU g) ss < 2 ^ 64 := rawTotal_lt g ss hss hlen
  have hraw : Flex.Slot.rawU g s < 2 ^ 64 :=
    Nat.lt_of_le_of_lt (rawU_le g s ss hs hss) (by decide)
  unfold mWeight
  by_cases hf : s.frozen = true
  · have hm : mRaw g s = 0 := by
      unfold mRaw
      rw [if_pos hf]
    have hz : s.weight g (Flex.divisorFor g ss) = 0 := by
      unfold Flex.Slot.weight
      rw [if_pos hf]
    rw [hm, hz, vReduce_eq 0 _ (by decide) htot]
    unfold Flex.reduceFields
    rw [if_pos (Nat.zero_le _)]
    exact Flex.zero_div' _ (Flex.divisor_pos _)
  · have hf' : s.frozen = false := Bool.eq_false_iff.mpr hf
    have hm : mRaw g s = Flex.Slot.rawU g s :=
      mRaw_eq g s (factor_lt g s ss hs hss) (base_lt s ss hs hss)
    have hr : Flex.Slot.rawU g s = Flex.rawWeight g (s.item.factor g) s.item.base := by
      unfold Flex.Slot.rawU
      rw [if_neg hf]
    have hc : (Flex.reduceFields (Flex.rawWeight g (s.item.factor g) s.item.base)
        (Flex.sumBy (Flex.Slot.rawU g) ss)).2 = s.weight g (Flex.divisorFor g ss) :=
      congrArg Prod.snd (Flex.reduce_calls g hs hf')
    rw [hm, vReduce_eq (Flex.Slot.rawU g s) _ hraw htot, hr]
    exact hc

end FlexLine


namespace FlexLine

/-- A round's share is at most its remaining free space (the share fits, `Flex.pre_le`). -/
theorem roundShare_le (g : Bool) (cap fixed R0 : Nat) (ss : List Flex.Slot) (e : Flex.Slot × Nat)
    (he : e ∈ Flex.roundShares g cap fixed R0 ss) :
    e.2 ≤ Flex.roundFree g cap fixed R0 ss := by
  obtain ⟨P, hP⟩ := Flex.roundShares_calls g cap fixed R0 ss e he
  unfold Flex.shareFields at hP
  by_cases hfit : P + e.1.weight g (Flex.divisorFor g ss) ≤ Flex.weightTotal g ss
  · rw [if_pos hfit] at hP
    have e2 : Flex.shareOf (Flex.roundFree g cap fixed R0 ss) P
        (e.1.weight g (Flex.divisorFor g ss)) (Flex.weightTotal g ss) = e.2 :=
      congrArg Prod.snd hP
    rw [← e2]
    exact Nat.le_trans (Nat.sub_le _ _) (fx_pre_le_free _ _ _ hfit)
  · rw [if_neg hfit] at hP
    exact absurd (congrArg Prod.fst hP) Bool.false_ne_true

/-- The round's shares are bounded by the free space, which is at most `freeCap`. -/
theorem roundShare_le_free (g : Bool) (cap fixed R0 : Nat) (ss : List Flex.Slot)
    (e : Flex.Slot × Nat) (he : e ∈ Flex.roundShares g cap fixed R0 ss) :
    e.2 ≤ 4294967295 :=
  Nat.le_trans (roundShare_le g cap fixed R0 ss e he) (Flex.round_inputs_fit g cap fixed R0 ss).1

/-- The loop's rounds keep every size within its word bound. -/
theorem mRoundShares_eq (g : Bool) (cap fixed R0 : Nat) (ss : List Flex.Slot) (hss : SlotsOk ss)
    (hlen : ss.length ≤ MaxItems) (hcap : cap ≤ 4294967295) (hfixed : fixed ≤ 4294967295)
    (hR0 : R0 ≤ 4294967295) :
    mRoundShares g cap fixed R0 ss =
      Flex.withShares g (Flex.roundFree g cap fixed R0 ss) (Flex.weightTotal g ss)
        (Flex.divisorFor g ss) 0 ss := by
  have hsz : Flex.sumBy Flex.Slot.size ss ≤ ss.length * 8589934590 :=
    sumBy_le_const _ _ ss (fun s hs => size_le s ss hs hss)
  have hfa : Flex.sumBy (Flex.Slot.factorU g) ss ≤ ss.length * 4294967295 :=
    sumBy_le_const _ _ ss (fun s hs => factorU_le g s ss hs hss)
  have hl1 : ss.length * 8589934590 ≤ MaxItems * 8589934590 := Nat.mul_le_mul_right _ hlen
  have hl2 : ss.length * 4294967295 ≤ MaxItems * 4294967295 := Nat.mul_le_mul_right _ hlen
  have hsz_lt : fixed + Flex.sumBy Flex.Slot.size ss < 2 ^ 64 :=
    Nat.lt_of_le_of_lt (Nat.add_le_add hfixed (Nat.le_trans hsz hl1))
      (by unfold MaxItems; decide)
  have hfa_lt : Flex.sumBy (Flex.Slot.factorU g) ss < 2 ^ 64 :=
    Nat.lt_of_le_of_lt (Nat.le_trans hfa hl2) (by unfold MaxItems; decide)
  have hcap64 : cap < 2 ^ 64 := Nat.lt_of_le_of_lt hcap (by decide)
  have hrem : (Flex.freeFields cap (fixed + Flex.sumBy Flex.Slot.size ss)).2 < 2 ^ 32 := by
    unfold Flex.freeFields
    exact Nat.lt_of_le_of_lt (Flex.satFree_le_cap _) (by unfold Flex.freeCap; decide)
  have hR0_32 : R0 < 2 ^ 32 := Nat.lt_of_le_of_lt hR0 (by decide)
  unfold mRoundShares
  dsimp only
  rw [vFree_eq cap _ hcap64 hsz_lt, vLimit_eq _ R0 _ hrem hR0_32 hfa_lt]
  have e1 : Flex.sumBy (mRaw g) ss = Flex.sumBy (Flex.Slot.rawU g) ss :=
    Flex.sumBy_eq_mem (fun s hs => mRaw_eq g s (factor_lt g s ss hs hss) (base_lt s ss hs hss))
  rw [e1]
  have e2 : Flex.sumBy (mWeight g (Flex.sumBy (Flex.Slot.rawU g) ss)) ss =
      Flex.weightTotal g ss := by
    unfold Flex.weightTotal
    exact Flex.sumBy_eq_mem (fun s hs => mWeight_eq g ss s hs hss hlen)
  rw [e2]
  have hfit := Flex.round_inputs_fit g cap fixed R0 ss
  exact mShares_eq g _ _ _ _ (Nat.lt_of_le_of_lt (Flex.limitFree_le _ _ _) hrem)
    (Nat.lt_of_le_of_lt hfit.2 (by unfold Flex.freeCap; decide)) ss
    (fun s hs => mWeight_eq g ss s hs hss hlen) 0
    (by rw [Nat.zero_add]; unfold Flex.weightTotal; exact Nat.le_refl _)

/-- The target view of an unfrozen slot is its `Flex.evalT`. -/
theorem mVT_eq (g : Bool) (e : Flex.Slot × Nat) (hf : e.1.frozen = false)
    (hs : e.2 ≤ 4294967295) (hb : e.1.item.base ≤ 4294967295) (hl : e.1.item.lo ≤ 4294967295)
    (hh : ∀ x, e.1.item.hi = some x → x ≤ 4294967295) :
    mVT g e = Flex.evalT g e := by
  unfold mVT Flex.evalT
  rw [hf, if_neg Bool.false_ne_true]
  exact vTarget_eq g _ _ _ _ hb hs hl (fun x hx => Nat.lt_of_le_of_lt (hh x hx) (by decide))

/-- The min violation of a slot, as the step uses it, is the view's. -/
theorem mVT_vmin (g : Bool) (e : Flex.Slot × Nat) (hf : e.1.frozen = false)
    (hs : e.2 ≤ 4294967295) (hb : e.1.item.base ≤ 4294967295) (hl : e.1.item.lo ≤ 4294967295)
    (hh : ∀ x, e.1.item.hi = some x → x ≤ 4294967295) :
    (mVT g e).2.1 = Flex.vminOf g e := by
  rw [mVT_eq g e hf hs hb hl hh]
  unfold Flex.vminOf
  rw [hf, if_neg Bool.false_ne_true]

/-- The max violation of a slot, as the step uses it, is the view's. -/
theorem mVT_vmax (g : Bool) (e : Flex.Slot × Nat) (hf : e.1.frozen = false)
    (hs : e.2 ≤ 4294967295) (hb : e.1.item.base ≤ 4294967295) (hl : e.1.item.lo ≤ 4294967295)
    (hh : ∀ x, e.1.item.hi = some x → x ≤ 4294967295) :
    (mVT g e).2.2 = Flex.vmaxOf g e := by
  rw [mVT_eq g e hf hs hb hl hh]
  unfold Flex.vmaxOf
  rw [hf, if_neg Bool.false_ne_true]

/-- The freeze decision of an unfrozen slot is the spec's `stepSlot`. -/
theorem mStep_eq (g : Bool) (smin smax : Nat) (e : Flex.Slot × Nat) (hf : e.1.frozen = false)
    (hs : e.2 ≤ 4294967295) (hb : e.1.item.base ≤ 4294967295) (hl : e.1.item.lo ≤ 4294967295)
    (hh : ∀ x, e.1.item.hi = some x → x ≤ 4294967295)
    (h1 : smin < 2 ^ 64) (h2 : smax < 2 ^ 64) (h3 : (Flex.vminOf g e) < 2 ^ 64)
    (h4 : (Flex.vmaxOf g e) < 2 ^ 64) :
    mStep g smin smax e = Flex.stepSlot g smin smax e := by
  unfold mStep Flex.stepSlot
  rw [mVT_vmin g e hf hs hb hl hh, mVT_vmax g e hf hs hb hl hh, mVT_eq g e hf hs hb hl hh,
    hf, if_neg Bool.false_ne_true, if_neg Bool.false_ne_true]
  rw [vFreeze_eq smin smax (Flex.vminOf g e) (Flex.vmaxOf g e) h1 h2 h3 h4]

end FlexLine


namespace FlexLine

/-- A slot as the line's invariant reads it: word bounds on the items and a target at most
    `2 * freeCap`. -/
def SlotTuple (s : Flex.Slot) : Prop :=
  s.item.base ≤ 4294967295 ∧ s.item.lo ≤ 4294967295 ∧
    (∀ h, s.item.hi = some h → h ≤ 4294967295) ∧ s.item.grow ≤ 4294967295 ∧
    s.item.shrink ≤ 4294967295 ∧ s.target ≤ 8589934590

/-- The components of a target: at most `2 * freeCap`, and the violations at most `3 * freeCap`. -/
theorem targetFields_le (g : Bool) (base share lo : Nat) (hi : Option Nat)
    (hb : base ≤ 4294967295) (hs : share ≤ 4294967295) (hl : lo ≤ 4294967295) :
    (Flex.targetFields g base share lo hi).1 ≤ 8589934590 ∧
      (Flex.targetFields g base share lo hi).2.1 ≤ 12884901885 ∧
      (Flex.targetFields g base share lo hi).2.2 ≤ 12884901885 := by
  have hsum : base + share ≤ 8589934590 := Nat.le_trans (Nat.add_le_add hb hs) (by decide)
  cases g with
  | true =>
      unfold Flex.targetFields
      rw [if_pos rfl]
      have hc := clampSize_le_big lo hi (base + share) hl hsum
      exact ⟨hc, Nat.le_trans (Nat.sub_le _ _) (Nat.le_trans hc (by decide)),
        Nat.le_trans (Nat.le_trans (Nat.sub_le _ _) hsum) (by decide)⟩
  | false =>
      unfold Flex.targetFields
      rw [if_neg Bool.false_ne_true]
      have hc := clampSize_le_big lo hi (base - share) hl
        (Nat.le_trans (Nat.sub_le _ _) (Nat.le_trans hb (by decide)))
      exact ⟨hc, Nat.le_trans (Nat.sub_le _ _) (Nat.le_trans (Nat.add_le_add hc hs) (by decide)),
        Nat.le_trans (Nat.sub_le _ _) (Nat.le_trans hb (by decide))⟩

theorem vminOf_le (g : Bool) (e : Flex.Slot × Nat) (hE : SlotTuple e.1) (hs : e.2 ≤ 4294967295) :
    Flex.vminOf g e ≤ 12884901885 := by
  unfold Flex.vminOf Flex.evalT
  by_cases hf : e.1.frozen = true
  · rw [if_pos hf]
    exact Nat.zero_le _
  · rw [if_neg hf]
    exact (targetFields_le g _ _ _ _ hE.1 hs hE.2.1).2.1

theorem vmaxOf_le (g : Bool) (e : Flex.Slot × Nat) (hE : SlotTuple e.1) (hs : e.2 ≤ 4294967295) :
    Flex.vmaxOf g e ≤ 12884901885 := by
  unfold Flex.vmaxOf Flex.evalT
  by_cases hf : e.1.frozen = true
  · rw [if_pos hf]
    exact Nat.zero_le _
  · rw [if_neg hf]
    exact (targetFields_le g _ _ _ _ hE.1 hs hE.2.1).2.2

/-- The sums of the violations of a line of at most `MaxItems` slots stay below `2^64`. -/
theorem sum_vminOf_lt (g : Bool) (es : List (Flex.Slot × Nat)) (hlen : es.length ≤ MaxItems)
    (h : ∀ e, e ∈ es → Flex.vminOf g e ≤ 12884901885) :
    Flex.sumBy (Flex.vminOf g) es < 2 ^ 64 :=
  Nat.lt_of_le_of_lt (Nat.le_trans (sumBy_le_const (Flex.vminOf g) 12884901885 es h)
    (Nat.mul_le_mul_right _ hlen)) (by unfold MaxItems; decide)

theorem sum_vmaxOf_lt (g : Bool) (es : List (Flex.Slot × Nat)) (hlen : es.length ≤ MaxItems)
    (h : ∀ e, e ∈ es → Flex.vmaxOf g e ≤ 12884901885) :
    Flex.sumBy (Flex.vmaxOf g) es < 2 ^ 64 :=
  Nat.lt_of_le_of_lt (Nat.le_trans (sumBy_le_const (Flex.vmaxOf g) 12884901885 es h)
    (Nat.mul_le_mul_right _ hlen)) (by unfold MaxItems; decide)

/-- The violations of a slot, read through the view, are the spec's (for every slot). -/
theorem mVT_vmin' (g : Bool) (e : Flex.Slot × Nat) (hE : SlotTuple e.1) (hs : e.2 ≤ 4294967295) :
    (mVT g e).2.1 = Flex.vminOf g e := by
  by_cases hf : e.1.frozen = true
  · unfold mVT Flex.vminOf
    rw [if_pos hf, if_pos hf]
  · exact mVT_vmin g e (Bool.eq_false_iff.mpr hf) hs hE.1 hE.2.1 hE.2.2.1

theorem mVT_vmax' (g : Bool) (e : Flex.Slot × Nat) (hE : SlotTuple e.1) (hs : e.2 ≤ 4294967295) :
    (mVT g e).2.2 = Flex.vmaxOf g e := by
  by_cases hf : e.1.frozen = true
  · unfold mVT Flex.vmaxOf
    rw [if_pos hf, if_pos hf]
  · exact mVT_vmax g e (Bool.eq_false_iff.mpr hf) hs hE.1 hE.2.1 hE.2.2.1

/-- Stepping a slot keeps its tuple (its new target is a clamped target). -/
theorem step_slotTuple (g : Bool) (smin smax : Nat) (e : Flex.Slot × Nat) (hE : SlotTuple e.1)
    (hs : e.2 ≤ 4294967295) : SlotTuple (Flex.stepSlot g smin smax e) := by
  unfold Flex.stepSlot
  by_cases hf : e.1.frozen = true
  · rw [if_pos hf]
    exact hE
  · rw [if_neg hf]
    by_cases hz : Flex.freezeRule smin smax (Flex.vminOf g e) (Flex.vmaxOf g e) = true
    · rw [if_pos hz]
      unfold SlotTuple
      exact ⟨hE.1, hE.2.1, hE.2.2.1, hE.2.2.2.1, hE.2.2.2.2.1,
        (targetFields_le g _ _ _ _ hE.1 hs hE.2.1).1⟩
    · rw [if_neg hz]
      exact hE

theorem round_length (g : Bool) (cap fixed R0 : Nat) (ss : List Flex.Slot) :
    (Flex.round g cap fixed R0 ss).length = ss.length := by
  have h := congrArg List.length (Flex.roundShares_fst g cap fixed R0 ss)
  rw [fx_length_map] at h
  unfold Flex.round Flex.roundStep
  rw [fx_length_map]
  exact h

/-- A round keeps every slot within its bounds. -/
theorem round_slotsOk (g : Bool) (cap fixed R0 : Nat) (ss : List Flex.Slot) (hss : SlotsOk ss) :
    ∀ s, s ∈ Flex.round g cap fixed R0 ss → SlotTuple s := by
  intro s hs
  unfold Flex.round Flex.roundStep at hs
  obtain ⟨e, he, hse⟩ := Flex.exists_of_mem_map _ hs
  rw [← hse]
  exact step_slotTuple g _ _ e (hss e.1 (Flex.mem_roundShares he))
    (roundShare_le_free g cap fixed R0 ss e he)

/-- One round as the production loop computes it equals the spec's `Flex.round`. -/
theorem mRound_eq (g : Bool) (cap fixed R0 : Nat) (ss : List Flex.Slot) (hss : SlotsOk ss)
    (hlen : ss.length ≤ MaxItems) (hcap : cap ≤ 4294967295) (hfixed : fixed ≤ 4294967295)
    (hR0 : R0 ≤ 4294967295) :
    mRound g cap fixed R0 ss = Flex.round g cap fixed R0 ss := by
  have hR : mRoundShares g cap fixed R0 ss = Flex.roundShares g cap fixed R0 ss :=
    mRoundShares_eq g cap fixed R0 ss hss hlen hcap hfixed hR0
  have hmem : ∀ e, e ∈ Flex.roundShares g cap fixed R0 ss →
      SlotTuple e.1 ∧ e.2 ≤ 4294967295 := fun e he =>
    ⟨hss e.1 (Flex.mem_roundShares he), roundShare_le_free g cap fixed R0 ss e he⟩
  have hlenE : (Flex.roundShares g cap fixed R0 ss).length ≤ MaxItems := by
    have h := congrArg List.length (Flex.roundShares_fst g cap fixed R0 ss)
    rw [fx_length_map] at h
    rw [h]
    exact hlen
  unfold mRound Flex.round Flex.roundStep
  dsimp only
  rw [hR]
  have hs1 : Flex.sumBy (fun e => (mVT g e).2.1) (Flex.roundShares g cap fixed R0 ss) =
      Flex.sumBy (Flex.vminOf g) (Flex.roundShares g cap fixed R0 ss) :=
    Flex.sumBy_eq_mem (fun e he => mVT_vmin' g e (hmem e he).1 (hmem e he).2)
  have hs2 : Flex.sumBy (fun e => (mVT g e).2.2) (Flex.roundShares g cap fixed R0 ss) =
      Flex.sumBy (Flex.vmaxOf g) (Flex.roundShares g cap fixed R0 ss) :=
    Flex.sumBy_eq_mem (fun e he => mVT_vmax' g e (hmem e he).1 (hmem e he).2)
  rw [hs1, hs2]
  have h1 : Flex.sumBy (Flex.vminOf g) (Flex.roundShares g cap fixed R0 ss) < 2 ^ 64 :=
    sum_vminOf_lt g _ hlenE (fun e he => vminOf_le g e (hmem e he).1 (hmem e he).2)
  have h2 : Flex.sumBy (Flex.vmaxOf g) (Flex.roundShares g cap fixed R0 ss) < 2 ^ 64 :=
    sum_vmaxOf_lt g _ hlenE (fun e he => vmaxOf_le g e (hmem e he).1 (hmem e he).2)
  refine Flex.map_congr_mem ?_
  intro e he
  by_cases hf : e.1.frozen = true
  · unfold mStep Flex.stepSlot
    rw [if_pos hf, if_pos hf]
  · have hf' : e.1.frozen = false := Bool.eq_false_iff.mpr hf
    have hE := (hmem e he).1
    have hs := (hmem e he).2
    exact mStep_eq g _ _ e hf' hs hE.1 hE.2.1 hE.2.2.1 h1 h2
      (Nat.lt_of_le_of_lt (vminOf_le g e hE hs) (by decide))
      (Nat.lt_of_le_of_lt (vmaxOf_le g e hE hs) (by decide))

/-- The loop with fuel, as the production loop runs it, equals the spec's `Flex.resolve`. -/
theorem mResolve_eq (g : Bool) (cap fixed R0 : Nat) (hcap : cap ≤ 4294967295)
    (hfixed : fixed ≤ 4294967295) (hR0 : R0 ≤ 4294967295) :
    ∀ (f : Nat) (ss : List Flex.Slot), SlotsOk ss → ss.length ≤ MaxItems →
      mResolve g cap fixed R0 f ss = Flex.resolve g cap fixed R0 f ss := by
  intro f
  induction f with
  | zero => intro ss _ _; rfl
  | succ f ih =>
      intro ss hss hlen
      unfold mResolve Flex.resolve
      by_cases hz : Flex.sumBy Flex.Slot.unfrozen ss = 0
      · rw [if_pos hz, if_pos hz]
      · rw [if_neg hz, if_neg hz, mRound_eq g cap fixed R0 ss hss hlen hcap hfixed hR0]
        exact ih _ (fun s hs => round_slotsOk g cap fixed R0 ss hss s hs)
          (by rw [round_length]; exact hlen)

end FlexLine


namespace FlexLine

/-- A clamped value at most `freeCap` when its minimum and value are. -/
theorem clampSize_le_free (lo : Nat) (hi : Option Nat) (v : Nat) (hl : lo ≤ 4294967295)
    (hv : v ≤ 4294967295) : Flex.clampSize lo hi v ≤ 4294967295 := by
  unfold Flex.clampSize
  by_cases h : lo ≤ Flex.capAt hi v
  · rw [if_pos h]
    exact Nat.le_trans (Flex.capAt_le hi v) hv
  · rw [if_neg h]
    exact hl

/-- The grow mode of the shipped line is the spec's (`flex_free` of the hypothetical sizes). -/
theorem mGrow_eq (cap fixed : Nat) (items : List Flex.Item) (hitems : ItemsOk items)
    (hlen : items.length ≤ MaxItems) (hcap : cap ≤ 4294967295) (hfixed : fixed ≤ 4294967295) :
    mGrow cap fixed items = Flex.growMode cap fixed items := by
  have hs0 : Flex.sumBy (fun it => vClamp it.base it.lo it.hi) items ≤
      items.length * 4294967295 := by
    refine sumBy_le_const _ 4294967295 items (fun it hi => ?_)
    have h := hitems it hi
    rw [vClamp_eq it.base it.lo it.hi (Nat.lt_of_le_of_lt h.1 (by decide))
      (Nat.lt_of_le_of_lt h.2.1 (by decide))
      (fun x hx => Nat.lt_of_le_of_lt (h.2.2.1 x hx) (by decide))]
    exact clampSize_le_free _ _ _ h.2.1 h.1
  have hfx : fixed + Flex.sumBy (fun it => vClamp it.base it.lo it.hi) items < 2 ^ 64 :=
    Nat.lt_of_le_of_lt (Nat.add_le_add hfixed (Nat.le_trans hs0 (Nat.mul_le_mul_right _ hlen)))
      (by unfold MaxItems; decide)
  unfold mGrow Flex.growMode
  rw [vFree_eq cap _ (Nat.lt_of_le_of_lt hcap (by decide)) hfx]
  have hsum : Flex.sumBy (fun it => vClamp it.base it.lo it.hi) items =
      Flex.sumBy Flex.Item.hypo items :=
    Flex.sumBy_eq_mem (fun it hi => by
      have h := hitems it hi
      rw [vClamp_eq it.base it.lo it.hi (Nat.lt_of_le_of_lt h.1 (by decide))
        (Nat.lt_of_le_of_lt h.2.1 (by decide))
        (fun x hx => Nat.lt_of_le_of_lt (h.2.2.1 x hx) (by decide))]
      rfl)
  rw [hsum]

/-- The slot of an item in the shipped code is the spec's `initSlot`. -/
theorem mInitSlot_eq (g : Bool) (it : Flex.Item) (hitem : it.base ≤ 4294967295 ∧
    it.lo ≤ 4294967295 ∧ (∀ h, it.hi = some h → h ≤ 4294967295) ∧
    it.grow ≤ 4294967295 ∧ it.shrink ≤ 4294967295) :
    mInitSlot g it = Flex.initSlot g it := by
  have hclamp : Flex.clampSize it.lo it.hi it.base ≤ 4294967295 :=
    clampSize_le_free _ _ _ hitem.2.1 hitem.1
  have hfac : it.factor g < 2 ^ 32 := by
    unfold Flex.Item.factor
    cases g with
    | true => exact Nat.lt_of_le_of_lt hitem.2.2.2.1 (by decide)
    | false => exact Nat.lt_of_le_of_lt hitem.2.2.2.2 (by decide)
  unfold mInitSlot Flex.initSlot
  rw [vClamp_eq it.base it.lo it.hi (Nat.lt_of_le_of_lt hitem.1 (by decide))
    (Nat.lt_of_le_of_lt hitem.2.1 (by decide))
    (fun x hx => Nat.lt_of_le_of_lt (hitem.2.2.1 x hx) (by decide)),
    vInfl_eq g _ _ _ hfac (Nat.lt_of_le_of_lt hitem.1 (by decide))
      (Nat.lt_of_le_of_lt hclamp (by decide))]
  rfl

/-- Every slot of the initial line is within the bounds. -/
theorem initSlot_tuple (g : Bool) (it : Flex.Item) (hitem : it.base ≤ 4294967295 ∧
    it.lo ≤ 4294967295 ∧ (∀ h, it.hi = some h → h ≤ 4294967295) ∧
    it.grow ≤ 4294967295 ∧ it.shrink ≤ 4294967295) :
    SlotTuple (Flex.initSlot g it) := by
  have hclamp : Flex.clampSize it.lo it.hi it.base ≤ 4294967295 :=
    clampSize_le_free _ _ _ hitem.2.1 hitem.1
  unfold Flex.initSlot
  by_cases h : Flex.inflexible g (it.factor g) it.base it.hypo = true
  · rw [if_pos h]
    exact ⟨hitem.1, hitem.2.1, hitem.2.2.1, hitem.2.2.2.1, hitem.2.2.2.2,
      Nat.le_trans hclamp (by decide)⟩
  · rw [if_neg h]
    exact ⟨hitem.1, hitem.2.1, hitem.2.2.1, hitem.2.2.2.1, hitem.2.2.2.2,
      Nat.le_trans hitem.1 (by decide)⟩

/-- The initial slots of the shipped line equal the spec's `initSlots`. -/
theorem mInitSlots_eq (cap fixed : Nat) (items : List Flex.Item) (hitems : ItemsOk items)
    (hlen : items.length ≤ MaxItems) (hcap : cap ≤ 4294967295) (hfixed : fixed ≤ 4294967295) :
    mInitSlots cap fixed items = Flex.initSlots cap fixed items := by
  unfold mInitSlots Flex.initSlots
  rw [mGrow_eq cap fixed items hitems hlen hcap hfixed]
  exact Flex.map_congr_mem (fun it hi => mInitSlot_eq _ it (hitems it hi))

end FlexLine


namespace FlexLine

theorem initSlot_size_le (g : Bool) (it : Flex.Item) (hitem : it.base ≤ 4294967295 ∧
    it.lo ≤ 4294967295 ∧ (∀ h, it.hi = some h → h ≤ 4294967295) ∧
    it.grow ≤ 4294967295 ∧ it.shrink ≤ 4294967295) :
    Flex.Slot.size (Flex.initSlot g it) ≤ 4294967295 := by
  unfold Flex.initSlot
  by_cases h : Flex.inflexible g (it.factor g) it.base it.hypo = true
  · rw [if_pos h]
    show Flex.Item.hypo it ≤ 4294967295
    unfold Flex.Item.hypo
    exact clampSize_le_free _ _ _ hitem.2.1 hitem.1
  · rw [if_neg h]
    show it.base ≤ 4294967295
    exact hitem.1

/-- The initial free space of the shipped line is the spec's `initialFree`. -/
theorem mInitial_eq (cap fixed : Nat) (items : List Flex.Item) (hitems : ItemsOk items)
    (hlen : items.length ≤ MaxItems) (hcap : cap ≤ 4294967295) (hfixed : fixed ≤ 4294967295) :
    mInitial cap fixed items = Flex.initialFree cap fixed items := by
  unfold mInitial Flex.initialFree
  rw [mInitSlots_eq cap fixed items hitems hlen hcap hfixed]
  have hmem : ∀ s ∈ Flex.initSlots cap fixed items, Flex.Slot.size s ≤ 4294967295 := by
    intro s hs
    obtain ⟨it, hit, rfl⟩ := Flex.mem_initSlots hs
    exact initSlot_size_le _ it (hitems it hit)
  have hl : (Flex.initSlots cap fixed items).length ≤ MaxItems := by
    unfold Flex.initSlots
    rw [fx_length_map]
    exact hlen
  have hs0 := sumBy_le_const Flex.Slot.size 4294967295 (Flex.initSlots cap fixed items) hmem
  have hlt : fixed + Flex.sumBy Flex.Slot.size (Flex.initSlots cap fixed items) < 2 ^ 64 :=
    Nat.lt_of_le_of_lt (Nat.add_le_add hfixed (Nat.le_trans hs0 (Nat.mul_le_mul_right _ hl)))
      (by unfold MaxItems; decide)
  rw [vFree_eq cap _ (Nat.lt_of_le_of_lt hcap (by decide)) hlt]

/-- The resolved slots of the shipped line are the spec's `resolveSlots`. -/
theorem mResolveSlots_eq (cap fixed : Nat) (items : List Flex.Item) (hitems : ItemsOk items)
    (hlen : items.length ≤ MaxItems) (hcap : cap ≤ 4294967295) (hfixed : fixed ≤ 4294967295) :
    mResolveSlots cap fixed items = Flex.resolveSlots cap fixed items := by
  unfold mResolveSlots Flex.resolveSlots
  rw [mGrow_eq cap fixed items hitems hlen hcap hfixed,
    mInitial_eq cap fixed items hitems hlen hcap hfixed,
    mInitSlots_eq cap fixed items hitems hlen hcap hfixed]
  have hss : SlotsOk (Flex.initSlots cap fixed items) := by
    intro s hs
    obtain ⟨it, hit, rfl⟩ := Flex.mem_initSlots hs
    exact initSlot_tuple _ it (hitems it hit)
  have hR0 : Flex.initialFree cap fixed items ≤ 4294967295 := by
    unfold Flex.initialFree Flex.freeFields
    exact Nat.le_trans (Flex.satFree_le_cap _) (by unfold Flex.freeCap; decide)
  have hlenS : (Flex.initSlots cap fixed items).length ≤ MaxItems := by
    unfold Flex.initSlots
    rw [fx_length_map]
    exact hlen
  exact mResolve_eq (Flex.growMode cap fixed items) cap fixed (Flex.initialFree cap fixed items)
    hcap hfixed hR0 items.length (Flex.initSlots cap fixed items) hss hlenS

/-- The shipped line's main sizes are the spec's `resolveLine`: the binding. -/
theorem mResolveLine_eq (cap fixed : Nat) (items : List Flex.Item) (hitems : ItemsOk items)
    (hlen : items.length ≤ MaxItems) (hcap : cap ≤ 4294967295) (hfixed : fixed ≤ 4294967295) :
    mResolveLine cap fixed items = Flex.resolveLine cap fixed items := by
  unfold mResolveLine Flex.resolveLine
  rw [mResolveSlots_eq cap fixed items hitems hlen hcap hfixed]
  refine Flex.map_congr_mem ?_
  intro s hs
  have hit : s.item ∈ items := by
    have hmap := Flex.resolveSlots_items cap fixed items
    rw [← hmap]
    exact Flex.mem_map_of_mem _ hs
  have hb := hitems s.item hit
  unfold mFinal Flex.Slot.final
  by_cases hf : s.frozen = true
  · rw [if_pos hf, if_pos hf]
  · rw [if_neg hf, if_neg hf]
    rw [vClamp_eq s.item.base s.item.lo s.item.hi (Nat.lt_of_le_of_lt hb.1 (by decide))
      (Nat.lt_of_le_of_lt hb.2.1 (by decide))
      (fun x hx => Nat.lt_of_le_of_lt (hb.2.2.1 x hx) (by decide))]
    rfl

/-- The binding (G1): the shipped line equals the spec's `Flex.resolveLine`, for every line of
    word-bounded items (at most `MaxItems`) in a container whose room and fixed space are
    words. The loop is `Flex.resolve` with fuel the item count, and each round is `Flex.round`
    through the kernels. -/
theorem flex_line_binding (cap fixed : Nat) (items : List Flex.Item) (hitems : ItemsOk items)
    (hlen : items.length ≤ MaxItems) (hcap : cap ≤ 4294967295) (hfixed : fixed ≤ 4294967295) :
    mResolveLine cap fixed items = Flex.resolveLine cap fixed items :=
  mResolveLine_eq cap fixed items hitems hlen hcap hfixed

/-- The shipped line never grows past the room (`Flex.flex_grow_never_exceeds_free_space`). -/
theorem flex_shipped_grow_never_exceeds_free_space (cap fixed : Nat) (items : List Flex.Item)
    (hitems : ItemsOk items) (hlen : items.length ≤ MaxItems) (hcap : cap ≤ 4294967295)
    (hfixed : fixed ≤ 4294967295) (hg : mGrow cap fixed items = true) :
    fixed + Flex.sumBy id (mResolveLine cap fixed items) ≤ cap := by
  rw [flex_line_binding cap fixed items hitems hlen hcap hfixed]
  exact Flex.flex_grow_never_exceeds_free_space cap fixed items
    (by rw [← mGrow_eq cap fixed items hitems hlen hcap hfixed]; exact hg)

/-- The shipped line never shrinks below the room (`Flex.flex_shrink_never_exceeds_free_space`). -/
theorem flex_shipped_shrink_never_exceeds_free_space (cap fixed : Nat) (items : List Flex.Item)
    (hitems : ItemsOk items) (hlen : items.length ≤ MaxItems) (hcap : cap ≤ 4294967295)
    (hfixed : fixed ≤ 4294967295) (hg : mGrow cap fixed items = false) :
    cap ≤ fixed + Flex.sumBy id (mResolveLine cap fixed items) := by
  rw [flex_line_binding cap fixed items hitems hlen hcap hfixed]
  exact Flex.flex_shrink_never_exceeds_free_space cap fixed items
    (by rw [← mGrow_eq cap fixed items hitems hlen hcap hfixed]; exact hg)

/-- Every shipped item stays between its used min and a definite max (`Flex.flex_min_max_respected`). -/
theorem flex_shipped_min_max_respected (cap fixed : Nat) (items : List Flex.Item)
    (hitems : ItemsOk items) (hlen : items.length ≤ MaxItems) (hcap : cap ≤ 4294967295)
    (hfixed : fixed ≤ 4294967295) :
    ∀ s, s ∈ mResolveSlots cap fixed items →
      s.item.lo ≤ s.final ∧ ∀ h, s.item.hi = some h → s.item.lo ≤ h → s.final ≤ h := by
  intro s hs
  rw [mResolveSlots_eq cap fixed items hitems hlen hcap hfixed] at hs
  exact Flex.flex_min_max_respected cap fixed items s hs

end FlexLine


namespace FlexLine

/-- Growing, the target and its violations keep the exact identity (`Flex.target_exact_grow`). -/
theorem flex_kernel_target_exact_grow (base share lo : Nat) (hi : Option Nat)
    (hb : base ≤ 4294967295) (hs : share ≤ 4294967295) (hl : lo ≤ 4294967295)
    (hh : ∀ x, hi = some x → x ≤ 4294967295) :
    (vTarget true base share lo hi).1 + (vTarget true base share lo hi).2.2 =
      base + share + (vTarget true base share lo hi).2.1 := by
  rw [vTarget_eq true base share lo hi hb hs hl (fun x hx => Nat.lt_of_le_of_lt (hh x hx) (by decide))]
  exact Flex.target_exact_grow base share lo hi

/-- Shrinking, the target and its violations keep the exact identity (`Flex.target_exact_shrink`). -/
theorem flex_kernel_target_exact_shrink (base share lo : Nat) (hi : Option Nat)
    (hb : base ≤ 4294967295) (hs : share ≤ 4294967295) (hl : lo ≤ 4294967295)
    (hh : ∀ x, hi = some x → x ≤ 4294967295) :
    (vTarget false base share lo hi).1 + share + (vTarget false base share lo hi).2.2 =
      base + (vTarget false base share lo hi).2.1 := by
  rw [vTarget_eq false base share lo hi hb hs hl (fun x hx => Nat.lt_of_le_of_lt (hh x hx) (by decide))]
  exact Flex.target_exact_shrink base share lo hi

/-- A target moves in one direction only: one of its violations is zero (`Flex.target_one_sided`). -/
theorem flex_kernel_target_one_sided (g : Bool) (base share lo : Nat) (hi : Option Nat)
    (hb : base ≤ 4294967295) (hs : share ≤ 4294967295) (hl : lo ≤ 4294967295)
    (hh : ∀ x, hi = some x → x ≤ 4294967295) :
    (vTarget g base share lo hi).2.1 = 0 ∨ (vTarget g base share lo hi).2.2 = 0 := by
  rw [vTarget_eq g base share lo hi hb hs hl (fun x hx => Nat.lt_of_le_of_lt (hh x hx) (by decide))]
  exact Flex.target_one_sided g base share lo hi

/-- A target never falls below the used minimum (`Flex.target_ge_lo`). -/
theorem flex_kernel_target_ge_lo (g : Bool) (base share lo : Nat) (hi : Option Nat)
    (hb : base ≤ 4294967295) (hs : share ≤ 4294967295) (hl : lo ≤ 4294967295)
    (hh : ∀ x, hi = some x → x ≤ 4294967295) :
    lo ≤ (vTarget g base share lo hi).1 := by
  rw [vTarget_eq g base share lo hi hb hs hl (fun x hx => Nat.lt_of_le_of_lt (hh x hx) (by decide))]
  exact Flex.target_ge_lo g base share lo hi

/-- Shrinking by at least the base size, the negative target is floored at the min and the whole
    overshoot is recorded as a min violation (`Flex.target_shrink_overshoot`). -/
theorem flex_kernel_shrink_overshoot (base share lo : Nat) (hi : Option Nat) (h : base ≤ share)
    (hb : base ≤ 4294967295) (hs : share ≤ 4294967295) (hl : lo ≤ 4294967295)
    (hh : ∀ x, hi = some x → x ≤ 4294967295) :
    vTarget false base share lo hi = (lo, lo + share - base, 0) := by
  rw [vTarget_eq false base share lo hi hb hs hl (fun x hx => Nat.lt_of_le_of_lt (hh x hx) (by decide))]
  exact Flex.target_shrink_overshoot lo hi h

/-- The painted widths of consecutive sizes placed from unit position `o`, read through the
    kernel `vPx`: each width is the kernel's snapped end edge minus its snapped start edge. -/
def vWidths : Nat → List Nat → List Nat
  | _, [] => []
  | o, u :: r => (vPx (o + u) - vPx o) :: vWidths (o + u) r

/-- Kernel-level tiling: the kernel's painted widths add up to the snapped extent, so the painted
    items tile the line with no gap and no overlap (the induction of `Flex.px_widths_sum`, with
    every `vPx` rewritten by `vPx_eq`). -/
theorem vWidths_sum : ∀ (o : Nat) (l : List Nat), o + Flex.sumBy id l + 32 < 2 ^ 64 →
    Flex.sumBy id (vWidths o l) + vPx o = vPx (o + Flex.sumBy id l)
  | o, [], _ => by
      show 0 + vPx o = vPx (o + 0)
      rw [Nat.zero_add, Nat.add_zero]
  | o, u :: r, h => by
      have h' : o + (u + Flex.sumBy id r) + 32 < 2 ^ 64 := h
      have hO : o + 32 < 2 ^ 64 :=
        Nat.lt_of_le_of_lt (Nat.add_le_add_right (Nat.le_add_right o (u + Flex.sumBy id r)) 32) h'
      have hOu : o + u + 32 < 2 ^ 64 :=
        Nat.lt_of_le_of_lt
          (Nat.add_le_add_right (Nat.add_le_add_left (Nat.le_add_right u (Flex.sumBy id r)) o) 32) h'
      have e : o + u + Flex.sumBy id r = o + (u + Flex.sumBy id r) := Nat.add_assoc o u _
      have h2 : o + u + Flex.sumBy id r + 32 < 2 ^ 64 := by rw [e]; exact h'
      have ih := vWidths_sum (o + u) r h2
      have hBA : vPx o ≤ vPx (o + u) := by
        rw [vPx_eq o hO, vPx_eq (o + u) hOu]
        exact Flex.pxSnap_mono (Nat.le_add_right o u)
      show (vPx (o + u) - vPx o + Flex.sumBy id (vWidths (o + u) r)) + vPx o =
        vPx (o + (u + Flex.sumBy id r))
      rw [Nat.add_right_comm (vPx (o + u) - vPx o) _ (vPx o), Arith.sub_add_cancel _ _ hBA,
        Nat.add_comm (vPx (o + u)) _, ih]
      exact congrArg vPx e

/-- The kernel's snapped widths of consecutive sizes add up to the snapped extent: the painted
    items tile the line with no gap and no overlap (`Flex.px_widths_sum`, stated over the
    kernel's own width list `vWidths`). -/
theorem flex_kernel_px_tiles (o : Nat) (l : List Nat) (h : o + Flex.sumBy id l + 32 < 2 ^ 64) :
    Flex.sumBy id (vWidths o l) + vPx o = vPx (o + Flex.sumBy id l) :=
  vWidths_sum o l h

/-- Each snapped width is within one pixel of its exact size (`Flex.px_width_close`). -/
theorem flex_kernel_px_width_close (o u : Nat) (h : o + u + 32 < 2 ^ 64) :
    (vPx (o + u) - vPx o) * 64 < u + 64 ∧ u < (vPx (o + u) - vPx o) * 64 + 64 := by
  have ho : o + 32 < 2 ^ 64 :=
    Nat.lt_of_le_of_lt (by rw [Nat.add_right_comm]; exact Nat.le_add_right _ _) h
  rw [vPx_eq o ho, vPx_eq (o + u) h]
  exact Flex.px_width_close o u

/-- Consecutive shares telescope to the whole free space: two shares of a round whose weights
    total `T` add up to `R` (`Flex.pre_full`, `Flex.pre_zero`). -/
theorem flex_kernel_share_telescope (R w1 w2 : Nat) (hT : 0 < w1 + w2) (hR : R < 2 ^ 32)
    (hw : w1 + w2 < 2 ^ 32) :
    vShare R 0 w1 (w1 + w2) + vShare R w1 w2 (w1 + w2) = R := by
  rw [vShare_eq R 0 w1 (w1 + w2) hR hw (by rw [Nat.zero_add]; exact Nat.le_add_right _ _),
    vShare_eq R w1 w2 (w1 + w2) hR hw (Nat.le_refl _)]
  unfold Flex.shareOf
  have hx : Flex.pre R w1 (w1 + w2) ≤ R := Flex.pre_le_of_le hT (Nat.le_add_right _ _)
  rw [Flex.pre_zero, Nat.zero_add, Nat.sub_zero, Flex.pre_full R hT,
    Flex.absorb (Flex.pre R w1 (w1 + w2)) R, Arith.sub_eq_zero_of_le _ _ hx, Nat.add_zero]

/-- A shipped line whose grow factors fill the room fills it exactly (`Flex.flex_grow_fills`). -/
theorem flex_shipped_grow_fills (cap fixed : Nat) (items : List Flex.Item)
    (hitems : ItemsOk items) (hlen : items.length ≤ MaxItems) (hcap : cap ≤ 4294967295)
    (hfixed : fixed ≤ 4294967295) (hg : mGrow cap fixed items = true)
    (hgrow : ∀ it, it ∈ items → it.grow = 0 ∨ (Flex.factorOne ≤ it.grow ∧ it.hi = none))
    (hsome : ∃ it, it ∈ items ∧ it.grow ≠ 0)
    (hsum : Flex.sumBy Flex.Item.grow items ≤ Flex.freeCap)
    (hroom : cap ≤ fixed + Flex.freeCap) :
    fixed + Flex.sumBy id (mResolveLine cap fixed items) = cap := by
  rw [flex_line_binding cap fixed items hitems hlen hcap hfixed]
  exact Flex.flex_grow_fills cap fixed items (by rw [← mGrow_eq cap fixed items hitems hlen hcap hfixed]; exact hg)
    hgrow hsome hsum hroom

/-- A shipped shrinking line fits the room (`Flex.flex_shrink_fits`). -/
theorem flex_shipped_shrink_fits (cap fixed : Nat) (items : List Flex.Item)
    (hitems : ItemsOk items) (hlen : items.length ≤ MaxItems) (hcap : cap ≤ 4294967295)
    (hfixed : fixed ≤ 4294967295) (hg : mGrow cap fixed items = false)
    (hshrink : ∀ it, it ∈ items → it.shrink = 0 ∨ Flex.factorOne ≤ it.shrink)
    (hroom : fixed + Flex.sumBy (fun it => if it.shrink = 0 then it.hypo else it.lo) items ≤ cap)
    (hsum : Flex.sumBy (fun it => Flex.rawWeight false it.shrink it.base) items ≤ Flex.freeCap)
    (hfree : Flex.absDiff cap (fixed + Flex.sumBy Flex.Slot.size (Flex.initSlots cap fixed items))
      ≤ Flex.freeCap) :
    fixed + Flex.sumBy id (mResolveLine cap fixed items) = cap := by
  rw [flex_line_binding cap fixed items hitems hlen hcap hfixed]
  exact Flex.flex_shrink_fits cap fixed items
    (by rw [← mGrow_eq cap fixed items hitems hlen hcap hfixed]; exact hg)
    hshrink hroom hsum hfree

end FlexLine


namespace FlexLine

/-- A shipped growing line is proportional to its grow factors (`Flex.flex_grow_proportional`). -/
theorem flex_shipped_grow_proportional (cap fixed : Nat) (items : List Flex.Item)
    (hitems : ItemsOk items) (hlen : items.length ≤ MaxItems) (hcap : cap ≤ 4294967295)
    (hfixed : fixed ≤ 4294967295) (hg : mGrow cap fixed items = true)
    (hgrow : ∀ it, it ∈ items → it.grow = 0 ∨ (it.hi = none ∧ it.lo ≤ it.base)) :
    mResolveSlots cap fixed items =
      (Flex.roundShares true cap fixed (Flex.initialFree cap fixed items)
        (Flex.initSlots cap fixed items)).map
        (fun e => if e.1.frozen then e.1 else ⟨e.1.item, true, e.1.item.base + e.2⟩) := by
  rw [mResolveSlots_eq cap fixed items hitems hlen hcap hfixed]
  exact Flex.flex_grow_proportional cap fixed items
    (by rw [← mGrow_eq cap fixed items hitems hlen hcap hfixed]; exact hg) hgrow

/-- A shipped shrinking line is proportional to its shrink weights (`Flex.flex_shrink_proportional`). -/
theorem flex_shipped_shrink_proportional (cap fixed : Nat) (items : List Flex.Item)
    (hitems : ItemsOk items) (hlen : items.length ≤ MaxItems) (hcap : cap ≤ 4294967295)
    (hfixed : fixed ≤ 4294967295) (hg : mGrow cap fixed items = false)
    (hfit : ∀ e, e ∈ Flex.roundShares false cap fixed (Flex.initialFree cap fixed items)
      (Flex.initSlots cap fixed items) → e.1.frozen = false →
      e.1.item.hi = none ∧ e.1.item.lo + e.2 ≤ e.1.item.base) :
    mResolveSlots cap fixed items =
      (Flex.roundShares false cap fixed (Flex.initialFree cap fixed items)
        (Flex.initSlots cap fixed items)).map
        (fun e => if e.1.frozen then e.1 else ⟨e.1.item, true, e.1.item.base - e.2⟩) := by
  rw [mResolveSlots_eq cap fixed items hitems hlen hcap hfixed]
  exact Flex.flex_shrink_proportional cap fixed items
    (by rw [← mGrow_eq cap fixed items hitems hlen hcap hfixed]; exact hg) hfit

end FlexLine


namespace FlexLine

/-- The shipped round's shares add up to the round's free space whenever some unfrozen item has
    a positive weight (`Flex.roundShares_sum_eq`, through `mRoundShares_eq`): the line hands out
    exactly the space it has, with no residue. -/
theorem flex_shipped_round_shares_sum (g : Bool) (cap fixed R0 : Nat) (ss : List Flex.Slot)
    (hss : SlotsOk ss) (hlen : ss.length ≤ MaxItems) (hcap : cap ≤ 4294967295)
    (hfixed : fixed ≤ 4294967295) (hR0 : R0 ≤ 4294967295) (hT : 0 < Flex.weightTotal g ss) :
    Flex.sumBy Prod.snd (mRoundShares g cap fixed R0 ss) = Flex.roundFree g cap fixed R0 ss := by
  rw [mRoundShares_eq g cap fixed R0 ss hss hlen hcap hfixed hR0]
  exact Flex.roundShares_sum_eq hT

/-- The shipped round never hands out more than its free space (`Flex.roundShares_sum_le`). -/
theorem flex_shipped_round_shares_le (g : Bool) (cap fixed R0 : Nat) (ss : List Flex.Slot)
    (hss : SlotsOk ss) (hlen : ss.length ≤ MaxItems) (hcap : cap ≤ 4294967295)
    (hfixed : fixed ≤ 4294967295) (hR0 : R0 ≤ 4294967295) :
    Flex.sumBy Prod.snd (mRoundShares g cap fixed R0 ss) ≤ Flex.roundFree g cap fixed R0 ss := by
  rw [mRoundShares_eq g cap fixed R0 ss hss hlen hcap hfixed hR0]
  exact Flex.roundShares_sum_le g cap fixed R0 ss

/-- Every shipped round with an unfrozen item freezes at least one item, so the loop of
    step 5 ends (`Flex.round_progress`, through `mRound_eq`). -/
theorem flex_shipped_round_progress (g : Bool) (cap fixed R0 : Nat) (ss : List Flex.Slot)
    (hss : SlotsOk ss) (hlen : ss.length ≤ MaxItems) (hcap : cap ≤ 4294967295)
    (hfixed : fixed ≤ 4294967295) (hR0 : R0 ≤ 4294967295)
    (h : Flex.sumBy Flex.Slot.unfrozen ss ≠ 0) :
    Flex.sumBy Flex.Slot.unfrozen (mRound g cap fixed R0 ss) <
      Flex.sumBy Flex.Slot.unfrozen ss := by
  rw [mRound_eq g cap fixed R0 ss hss hlen hcap hfixed hR0]
  exact Flex.round_progress g cap fixed R0 ss h

end FlexLine














-- TEXT-SECTION-BEGIN

/-! ## Text: bidi reordering (UAX #9 rule L2) and line breaking (UAX #14, CSS Text 3)

Each text kernel of `proof/extract_algebra.rs` is shown to compute the `MoliSpec.Text`
function it refines. Widths are `u64`; the `MoliSpec.Text.sat` saturation at `2^64 - 1` is
exactly where `line_seg_step` and `line_advance` saturate. -/


/-- Membership in a mapped list, without the `propext` of `List.mem_map`. -/
private theorem tx_mem_map {α β : Type} (f : α → β) :
    ∀ (l : List α) (y : β), y ∈ l.map f → ∃ x, x ∈ l ∧ f x = y
  | [], _, h => by cases h
  | x :: xs, y, h => by
      cases h with
      | head _ => exact ⟨x, .head xs, rfl⟩
      | tail _ h' =>
          obtain ⟨z, hz, hfz⟩ := tx_mem_map f xs y h'
          exact ⟨z, .tail x hz, hfz⟩

/-- The length of a mapped list, without the `propext` of `List.length_map`. -/
private theorem tx_length_map {α β : Type} (f : α → β) : ∀ (l : List α),
    (l.map f).length = l.length
  | [] => rfl
  | _ :: xs => congrArg Nat.succ (tx_length_map f xs)

/-- `map` over an append, without the `propext` of `List.map_append`. -/
private theorem tx_map_append {α β : Type} (f : α → β) : ∀ (a b : List α),
    (a ++ b).map f = a.map f ++ b.map f
  | [], _ => rfl
  | x :: xs, b => congrArg (List.cons (f x)) (tx_map_append f xs b)

/-- A residue mod 2 fits a byte. -/
private theorem tx_mod2_lt (x : Nat) : x % 2 < 2 ^ 8 :=
  Nat.lt_of_lt_of_le (Nat.mod_lt _ (by decide)) (by decide)

/-- A word whose natural number is `x.toNat` is `x`. -/
private theorem tx_ofNat_toNat {w : Nat} (x : BitVec w) : BitVec.ofNat w x.toNat = x :=
  BitVec.eq_of_toNat_eq (by rw [ofNat_lit w x.toNat x.isLt])

/-- `Nat.ble` decides `≤`, without `propext`. -/
private theorem tx_ble_eq_decide (a b : Nat) : Nat.ble a b = decide (a ≤ b) :=
  bool_eq_decide ⟨Nat.le_of_ble_eq_true, Nat.ble_eq_true_of_le⟩

/-- `Nat.blt` decides `<`, without `propext`. -/
private theorem tx_blt_eq_decide (a b : Nat) : Nat.blt a b = decide (a < b) :=
  bool_eq_decide ⟨Nat.le_of_ble_eq_true, Nat.ble_eq_true_of_le⟩

/-- `Nat.beq` relates a number to itself, by induction (the core lemma carries `propext`). -/
private theorem tx_beq_self : ∀ (n : Nat), Nat.beq n n = true
  | 0 => rfl
  | k + 1 => tx_beq_self k

/-- `Nat.beq` decides `=`, without `propext`. -/
private theorem tx_beq_eq_decide (a b : Nat) : Nat.beq a b = decide (a = b) :=
  bool_eq_decide ⟨Nat.eq_of_beq_eq_true, fun h => by subst h; exact tx_beq_self a⟩

/-- A word equals the literal `k` exactly when its natural number is `k`. -/
private theorem tx_eq_lit_iff {w k : Nat} (x : BitVec w) (hk : k < 2 ^ w) :
    x = BitVec.ofNat w k ↔ x.toNat = k :=
  ⟨fun e => by rw [e, ofNat_lit w k hk], bv_eq_of x hk⟩

/-- `x != k` for a literal `k` in range, as the proposition `x.toNat ≠ k`. -/
private theorem tx_bne_iff {w k : Nat} (x : BitVec w) (hk : k < 2 ^ w) :
    (x != BitVec.ofNat w k) = true ↔ x.toNat ≠ k :=
  (bne_true_iff x _).trans
    ⟨fun h e => h ((tx_eq_lit_iff x hk).mpr e), fun h e => h ((tx_eq_lit_iff x hk).mp e)⟩

/-- `x == k` for a literal `k` in range, as the proposition `x.toNat = k`. -/
private theorem tx_beq_lit_true {w k : Nat} (x : BitVec w) (hk : k < 2 ^ w) :
    (x == BitVec.ofNat w k) = true ↔ x.toNat = k := by
  show decide (x = BitVec.ofNat w k) = true ↔ _
  exact ⟨fun h => (tx_eq_lit_iff x hk).mp (of_decide_eq_true h),
    fun h => decide_eq_true ((tx_eq_lit_iff x hk).mpr h)⟩

/-- Rule L2 highest-level step: `bidi_level_max` is `MoliSpec.Text.maxStep`. -/
theorem bidi_level_max_refines (acc level : Std.U8) :
    bidi_level_max acc level =
      ok (BitVec.ofNat 8 (MoliSpec.Text.maxStep acc.toNat level.toNat)) := by
  unfold bidi_level_max MoliSpec.Text.maxStep
  cases hb : Nat.ble level.toNat acc.toNat with
  | true =>
      have h : level ≤ acc := (bv_le_iff level acc).mpr (Nat.le_of_ble_eq_true hb)
      rw [if_pos h]
      show ok acc = ok (BitVec.ofNat 8 acc.toNat)
      rw [tx_ofNat_toNat]
  | false =>
      have h : ¬ level ≤ acc := fun e =>
        absurd (Nat.ble_eq_true_of_le ((bv_le_iff level acc).mp e)) (by rw [hb]; decide)
      rw [if_neg h]
      show ok level = ok (BitVec.ofNat 8 level.toNat)
      rw [tx_ofNat_toNat]

/-- Rule L2 lowest-level step: `bidi_level_min` is `MoliSpec.Text.minStep`. -/
theorem bidi_level_min_refines (acc level : Std.U8) :
    bidi_level_min acc level =
      ok (BitVec.ofNat 8 (MoliSpec.Text.minStep acc.toNat level.toNat)) := by
  unfold bidi_level_min MoliSpec.Text.minStep
  cases hb : Nat.ble acc.toNat level.toNat with
  | true =>
      have h : acc ≤ level := (bv_le_iff acc level).mpr (Nat.le_of_ble_eq_true hb)
      rw [if_pos h]
      show ok acc = ok (BitVec.ofNat 8 acc.toNat)
      rw [tx_ofNat_toNat]
  | false =>
      have h : ¬ acc ≤ level := fun e =>
        absurd (Nat.ble_eq_true_of_le ((bv_le_iff acc level).mp e)) (by rw [hb]; decide)
      rw [if_neg h]
      show ok level = ok (BitVec.ofNat 8 level.toNat)
      rw [tx_ofNat_toNat]

/-- The lowest odd level: `bidi_lowest_odd` is `MoliSpec.Text.lowestOdd`, and the even branch
    never overflows, since an even byte is at most 254. -/
theorem bidi_lowest_odd_refines (m : Std.U8) :
    bidi_lowest_odd m = ok (BitVec.ofNat 8 (MoliSpec.Text.lowestOdd m.toNat)) := by
  unfold bidi_lowest_odd
  rw [rem_lit m (by decide) (by decide), ok_bind]
  unfold MoliSpec.Text.lowestOdd MoliSpec.Text.isRtl
  rw [tx_beq_eq_decide]
  by_cases h1 : m.toNat % 2 = 1
  · have e : BitVec.ofNat 8 (m.toNat % 2) = 1#u8 := (ofNat_eq_iff (tx_mod2_lt _) (by decide)).mpr h1
    rw [if_pos e, decide_eq_true h1]
    show ok m = ok (BitVec.ofNat 8 m.toNat)
    rw [tx_ofNat_toNat]
  · have e : ¬ BitVec.ofNat 8 (m.toNat % 2) = 1#u8 := fun q =>
      h1 ((ofNat_eq_iff (tx_mod2_lt _) (by decide)).mp q)
    have hne : m.toNat ≠ 255 := fun q => h1 (by rw [q])
    have hlt : m.toNat < 255 := Nat.lt_of_le_of_ne (Nat.le_of_lt_succ m.isLt) hne
    have hb : m.toNat + 1 < 2 ^ 8 := Nat.lt_of_lt_of_le (Nat.succ_lt_succ hlt) (by decide)
    rw [if_neg e, add_lit m hb, decide_eq_false h1]
    rfl

/-- Rule L2 pass gate: `bidi_pass_runs` is `MoliSpec.Text.passRuns`. -/
theorem bidi_pass_runs_refines (lo k : Std.U8) :
    bidi_pass_runs lo k = ok (MoliSpec.Text.passRuns lo.toNat k.toNat) := by
  unfold bidi_pass_runs MoliSpec.Text.passRuns
  rw [tx_ble_eq_decide]
  exact congrArg ok (decide_congr (bv_le_iff lo k))

/-- Rule L2 membership: `bidi_in_pass` is `MoliSpec.Text.inPass`. -/
theorem bidi_in_pass_refines (pass level : Std.U8) :
    bidi_in_pass pass level = ok (MoliSpec.Text.inPass pass.toNat level.toNat) := by
  unfold bidi_in_pass MoliSpec.Text.inPass
  rw [tx_ble_eq_decide]
  exact congrArg ok (decide_congr (bv_le_iff pass level))

/-- Right-to-left levels: `bidi_is_rtl` is `MoliSpec.Text.isRtl`. -/
theorem bidi_is_rtl_refines (level : Std.U8) :
    bidi_is_rtl level = ok (MoliSpec.Text.isRtl level.toNat) := by
  unfold bidi_is_rtl MoliSpec.Text.isRtl
  rw [rem_lit level (by decide) (by decide), ok_bind, tx_beq_eq_decide]
  exact congrArg ok (decide_congr (ofNat_eq_iff (tx_mod2_lt _) (by decide)))

/-- The `white-space` code table: `WhiteSpace.ofCode n` wraps exactly when `n` is neither `pre`
    (1) nor `nowrap` (2). -/
private theorem wraps_ofCode (n : Nat) :
    (MoliSpec.Text.WhiteSpace.ofCode n).wraps = decide (n ≠ 1 ∧ n ≠ 2) := by
  match n with
  | 0 => rfl
  | 1 => rfl
  | 2 => rfl
  | 3 => rfl
  | 4 => rfl
  | 5 => rfl
  | k + 6 => rfl

/-- `white-space` collapses for `WhiteSpace.ofCode n` exactly when `n` is not 1, 3 or 5. -/
private theorem collapses_ofCode (n : Nat) :
    (MoliSpec.Text.WhiteSpace.ofCode n).collapses = decide (n ≠ 1 ∧ n ≠ 3 ∧ n ≠ 5) := by
  match n with
  | 0 => rfl
  | 1 => rfl
  | 2 => rfl
  | 3 => rfl
  | 4 => rfl
  | 5 => rfl
  | k + 6 => rfl

/-- `break-spaces` (code 5) is the only value whose end-of-line spaces do not hang. -/
private theorem hang_ofCode (n : Nat) :
    (MoliSpec.Text.WhiteSpace.ofCode n).endSpacesHang = decide (n ≠ 5) := by
  match n with
  | 0 => rfl
  | 1 => rfl
  | 2 => rfl
  | 3 => rfl
  | 4 => rfl
  | 5 => rfl
  | k + 6 => rfl

/-- The wrap kernel: `ws_wraps` is `(WhiteSpace.ofCode ws).wraps`. -/
theorem ws_wraps_refines (ws : Std.U8) :
    ws_wraps ws = ok (MoliSpec.Text.WhiteSpace.ofCode ws.toNat).wraps := by
  rw [wraps_ofCode]
  unfold ws_wraps
  by_cases h1 : ws.toNat = 1
  · rw [if_neg (fun q => (tx_bne_iff (k := 1) ws (by decide)).mp q h1),
      decide_eq_false (fun q => q.1 h1)]
  · rw [if_pos ((tx_bne_iff (k := 1) ws (by decide)).mpr h1)]
    exact congrArg ok (bool_eq_decide ⟨fun q => ⟨h1, (tx_bne_iff (k := 2) ws (by decide)).mp q⟩,
      fun q => (tx_bne_iff (k := 2) ws (by decide)).mpr q.2⟩)

/-- The collapse kernel: `ws_collapses` is `(WhiteSpace.ofCode ws).collapses`. -/
theorem ws_collapses_refines (ws : Std.U8) :
    ws_collapses ws = ok (MoliSpec.Text.WhiteSpace.ofCode ws.toNat).collapses := by
  rw [collapses_ofCode]
  unfold ws_collapses
  by_cases h1 : ws.toNat = 1
  · rw [if_neg (fun q => (tx_bne_iff (k := 1) ws (by decide)).mp q h1),
      decide_eq_false (fun q => q.1 h1)]
  · rw [if_pos ((tx_bne_iff (k := 1) ws (by decide)).mpr h1)]
    by_cases h3 : ws.toNat = 3
    · rw [if_neg (fun q => (tx_bne_iff (k := 3) ws (by decide)).mp q h3),
        decide_eq_false (fun q => q.2.1 h3)]
    · rw [if_pos ((tx_bne_iff (k := 3) ws (by decide)).mpr h3)]
      exact congrArg ok (bool_eq_decide ⟨fun q => ⟨h1, h3, (tx_bne_iff (k := 5) ws (by decide)).mp q⟩,
        fun q => (tx_bne_iff (k := 5) ws (by decide)).mpr q.2.2⟩)

/-- The hang kernel: `ws_end_spaces_hang` is `(WhiteSpace.ofCode ws).endSpacesHang`. -/
theorem ws_end_spaces_hang_refines (ws : Std.U8) :
    ws_end_spaces_hang ws = ok (MoliSpec.Text.WhiteSpace.ofCode ws.toNat).endSpacesHang := by
  rw [hang_ofCode]
  unfold ws_end_spaces_hang
  exact congrArg ok (bool_eq_decide ⟨fun q => (tx_bne_iff (k := 5) ws (by decide)).mp q,
    fun q => (tx_bne_iff (k := 5) ws (by decide)).mpr q⟩)

/-- The document white-space kernel: `css_doc_white_space` is `MoliSpec.Text.docWhiteSpace`. -/
theorem css_doc_white_space_refines (c : Std.U32) :
    css_doc_white_space c = ok (MoliSpec.Text.docWhiteSpace c.toNat) := by
  unfold css_doc_white_space MoliSpec.Text.docWhiteSpace
  rw [tx_beq_eq_decide, tx_beq_eq_decide, tx_beq_eq_decide, tx_beq_eq_decide]
  by_cases h1 : c.toNat = 32
  · rw [if_pos ((tx_eq_lit_iff (k := 32) c (by decide)).mpr h1), decide_eq_true h1]
    rfl
  · rw [if_neg (fun q => h1 ((tx_eq_lit_iff (k := 32) c (by decide)).mp q)), decide_eq_false h1]
    by_cases h2 : c.toNat = 9
    · rw [if_pos ((tx_eq_lit_iff (k := 9) c (by decide)).mpr h2), decide_eq_true h2]
      rfl
    · rw [if_neg (fun q => h2 ((tx_eq_lit_iff (k := 9) c (by decide)).mp q)), decide_eq_false h2]
      by_cases h3 : c.toNat = 10
      · rw [if_pos ((tx_eq_lit_iff (k := 10) c (by decide)).mpr h3), decide_eq_true h3]
        rfl
      · rw [if_neg (fun q => h3 ((tx_eq_lit_iff (k := 10) c (by decide)).mp q)),
          decide_eq_false h3]
        exact congrArg ok (decide_congr (tx_eq_lit_iff (k := 13) c (by decide)))

/-- The opportunity kernel: `soft_wrap` is `softWrap` of the governing `white-space`. -/
theorem soft_wrap_refines (ws : Std.U8) (u : Bool) :
    soft_wrap ws u = ok (MoliSpec.Text.softWrap (MoliSpec.Text.WhiteSpace.ofCode ws.toNat) u) := by
  unfold soft_wrap MoliSpec.Text.softWrap
  rw [ws_wraps_refines, ok_bind]
  generalize (MoliSpec.Text.WhiteSpace.ofCode ws.toNat).wraps = b
  cases b <;> cases u <;> rfl

/-- A width fits a 64-bit word below `2^64 - 1`, or equals it. -/
private theorem tx_le_max (x : Std.U64) : x.toNat ≤ 2 ^ 64 - 1 :=
  Nat.le_pred_of_lt x.isLt

/-- The saturated add of two widths, as `line_seg_step` and `line_advance` compute it: the
    checked room `MAX - b`, then the sum or `MAX`. This is `MoliSpec.Text.sat (2^64-1)` of the
    exact sum. -/
private theorem tx_sat_add (a b : Std.U64) :
    ((18446744073709551615#u64 - b) >>= fun i =>
        if a ≤ i then a + b else ok 18446744073709551615#u64 : Result Std.U64) =
      ok (BitVec.ofNat 64 (MoliSpec.Text.sat (2 ^ 64 - 1) (a.toNat + b.toNat))) := by
  have hb : b.toNat ≤ 18446744073709551615 := Nat.le_of_lt_succ b.isLt
  have hroom := sub_ok (BitVec.ofNat 64 18446744073709551615) b hb
  rw [ofNat_lit 64 18446744073709551615 (by decide)] at hroom
  rw [hroom, ok_bind]
  by_cases hf : a.toNat ≤ 18446744073709551615 - b.toNat
  · have hle : a ≤ BitVec.ofNat 64 (18446744073709551615 - b.toNat) :=
   (bv_le_iff _ _).mpr (by rw [ofNat_lit 64 _ (Nat.lt_of_le_of_lt (Nat.sub_le _ _) (by decide))]; exact hf)
    have hsum : a.toNat + b.toNat ≤ 2 ^ 64 - 1 := by
      have h := Nat.add_le_add_right hf b.toNat
      rw [sub_add_cancel' _ _ hb] at h
      exact h
    have hlt : a.toNat + b.toNat < 2 ^ 64 := Nat.lt_of_le_of_lt hsum (by decide)
    rw [if_pos hle, add_ok a b hlt, MoliSpec.Text.sat_of_le hsum]
  · have hle : ¬ a ≤ BitVec.ofNat 64 (18446744073709551615 - b.toNat) := fun q => by
      have h := (bv_le_iff a _).mp q
      rw [ofNat_lit 64 _ (Nat.lt_of_le_of_lt (Nat.sub_le _ _) (by decide))] at h
      exact hf h
    have hgt : 2 ^ 64 - 1 < a.toNat + b.toNat := by
      have h := (sub_lt_iff hb).mp (Nat.lt_of_not_le hf)
      rw [Nat.add_comm b.toNat a.toNat] at h
      exact h
    rw [if_neg hle, MoliSpec.Text.sat_of_gt hgt]

/-- The seg step: `line_seg_step` is `MoliSpec.Text.segStepSat (2^64-1)`, for every input. -/
theorem line_seg_step_refines (w : Std.U64) (hang : Bool) (rw : Std.U64) (rs : Bool) :
    line_seg_step w hang rw rs =
      ok (BitVec.ofNat 64 (MoliSpec.Text.segStepSat (2 ^ 64 - 1) w.toNat hang (rw.toNat, rs)).1,
        (MoliSpec.Text.segStepSat (2 ^ 64 - 1) w.toNat hang (rw.toNat, rs)).2) := by
  unfold line_seg_step
  cases rs with
  | true =>
      rw [if_pos rfl]
      have hb : rw.toNat ≤ 18446744073709551615 := Nat.le_of_lt_succ rw.isLt
      have hroom := sub_ok (BitVec.ofNat 64 18446744073709551615) rw hb
      rw [ofNat_lit 64 18446744073709551615 (by decide)] at hroom
      rw [hroom, ok_bind]
      by_cases hf : w.toNat ≤ 18446744073709551615 - rw.toNat
      · have hle : w ≤ BitVec.ofNat 64 (18446744073709551615 - rw.toNat) :=
   (bv_le_iff _ _).mpr (by rw [ofNat_lit 64 _ (Nat.lt_of_le_of_lt (Nat.sub_le _ _) (by decide))]; exact hf)
        have hsum : w.toNat + rw.toNat ≤ 2 ^ 64 - 1 := by
          have h := Nat.add_le_add_right hf rw.toNat
          rw [sub_add_cancel' _ _ hb] at h
          exact h
        have hlt : w.toNat + rw.toNat < 2 ^ 64 := Nat.lt_of_le_of_lt hsum (by decide)
        rw [if_pos hle, add_ok w rw hlt, ok_bind]
        show ok (BitVec.ofNat 64 (w.toNat + rw.toNat), true) =
          ok (BitVec.ofNat 64 (MoliSpec.Text.sat (2 ^ 64 - 1) (w.toNat + rw.toNat)), true)
        rw [MoliSpec.Text.sat_of_le hsum]
      · have hle : ¬ w ≤ BitVec.ofNat 64 (18446744073709551615 - rw.toNat) := fun q => by
          have h := (bv_le_iff w _).mp q
          rw [ofNat_lit 64 _ (Nat.lt_of_le_of_lt (Nat.sub_le _ _) (by decide))] at h
          exact hf h
        have hgt : 2 ^ 64 - 1 < w.toNat + rw.toNat := by
          have h := (sub_lt_iff hb).mp (Nat.lt_of_not_le hf)
          rw [Nat.add_comm rw.toNat w.toNat] at h
          exact h
        rw [if_neg hle]
        show ok (18446744073709551615#u64, true) =
          ok (BitVec.ofNat 64 (MoliSpec.Text.sat (2 ^ 64 - 1) (w.toNat + rw.toNat)), true)
        rw [MoliSpec.Text.sat_of_gt hgt]
  | false =>
      rw [if_neg (by decide)]
      cases hang with
      | true =>
          rw [if_pos rfl]
          rfl
      | false =>
          rw [if_neg (by decide)]
          show ok (w, true) = ok (BitVec.ofNat 64 (MoliSpec.Text.sat (2 ^ 64 - 1) w.toNat), true)
          rw [MoliSpec.Text.sat_of_le (tx_le_max w), tx_ofNat_toNat]

/-- The break decision: `line_break_before` is `MoliSpec.Text.breakBefore`, exactly (no
    precondition): an overflowing sum counts as larger than any `avail`. -/
theorem line_break_before_refines (e o : Bool) (lw sw avail : Std.U64) :
    line_break_before e o lw sw avail =
      ok (MoliSpec.Text.breakBefore e o lw.toNat sw.toNat avail.toNat) := by
  unfold line_break_before
  cases e with
  | true =>
      rw [if_pos rfl]
      rfl
  | false =>
      rw [if_neg (by decide)]
      cases o with
      | false =>
          rw [if_neg (by decide)]
          rfl
      | true =>
          rw [if_pos rfl]
          have hb : sw.toNat ≤ 18446744073709551615 := Nat.le_of_lt_succ sw.isLt
          have hroom := sub_ok (BitVec.ofNat 64 18446744073709551615) sw hb
          rw [ofNat_lit 64 18446744073709551615 (by decide)] at hroom
          rw [hroom, ok_bind]
          show (if lw ≤ BitVec.ofNat 64 (18446744073709551615 - sw.toNat)
              then (do let i1 ← lw + sw; ok (decide (avail < i1)))
              else ok true : Result Bool) = ok (MoliSpec.Text.breakBefore false true lw.toNat
              sw.toNat avail.toNat)
          unfold MoliSpec.Text.breakBefore
          rw [tx_blt_eq_decide]
          show (if lw ≤ BitVec.ofNat 64 (18446744073709551615 - sw.toNat)
              then (do let i1 ← lw + sw; ok (decide (avail < i1)))
              else ok true : Result Bool) = ok (decide (avail.toNat < lw.toNat + sw.toNat))
          by_cases hf : lw.toNat ≤ 18446744073709551615 - sw.toNat
          · have hle : lw ≤ BitVec.ofNat 64 (18446744073709551615 - sw.toNat) :=
   (bv_le_iff _ _).mpr (by rw [ofNat_lit 64 _ (Nat.lt_of_le_of_lt (Nat.sub_le _ _) (by decide))]; exact hf)
            have hsum : lw.toNat + sw.toNat ≤ 2 ^ 64 - 1 := by
              have h := Nat.add_le_add_right hf sw.toNat
              rw [sub_add_cancel' _ _ hb] at h
              exact h
            have hlt : lw.toNat + sw.toNat < 2 ^ 64 := Nat.lt_of_le_of_lt hsum (by decide)
            rw [if_pos hle, add_ok lw sw hlt, ok_bind]
            exact congrArg ok (decide_congr (lt_lit_right avail hlt))
          · have hle : ¬ lw ≤ BitVec.ofNat 64 (18446744073709551615 - sw.toNat) := fun q => by
              have h := (bv_le_iff lw _).mp q
              rw [ofNat_lit 64 _ (Nat.lt_of_le_of_lt (Nat.sub_le _ _) (by decide))] at h
              exact hf h
            have hgt : 2 ^ 64 - 1 < lw.toNat + sw.toNat := by
              have h := (sub_lt_iff hb).mp (Nat.lt_of_not_le hf)
              rw [Nat.add_comm sw.toNat lw.toNat] at h
              exact h
            rw [if_neg hle]
            exact congrArg ok (decide_eq_true (Nat.lt_of_le_of_lt (tx_le_max avail) hgt)).symm

/-- The advance: `line_advance` is `MoliSpec.Text.sat (2^64-1)` of `MoliSpec.Text.advance`. -/
theorem line_advance_refines (broke : Bool) (lw w : Std.U64) :
    line_advance broke lw w =
      ok (BitVec.ofNat 64 (MoliSpec.Text.sat (2 ^ 64 - 1) (MoliSpec.Text.advance broke lw.toNat
        w.toNat))) := by
  unfold line_advance
  cases broke with
  | true =>
      rw [if_pos rfl, ok_bind]
      show ((18446744073709551615#u64 - w) >>= fun i =>
          if (0#u64) ≤ i then 0#u64 + w else ok 18446744073709551615#u64 : Result Std.U64) = _
      rw [tx_sat_add]
      rfl
  | false =>
      rw [if_neg (by decide), ok_bind]
      show ((18446744073709551615#u64 - w) >>= fun i =>
          if lw ≤ i then lw + w else ok 18446744073709551615#u64 : Result Std.U64) = _
      rw [tx_sat_add]
      rfl


/-! ### Kernel properties (CSS Text 3 section 5.1, UAX #14, the `white-space` table) -/

/-- `nowrap` and `pre` never offer a soft wrap opportunity, whatever UAX #14 allows
    (`MoliSpec.Text.no_wrap_no_opportunity`). -/
theorem ws_kernel_nowrap_pre_never_wrap (u : Bool) :
    soft_wrap 1#u8 u = ok false ∧ soft_wrap 2#u8 u = ok false := by
  constructor
  · rw [soft_wrap_refines]
    cases u <;> rfl
  · rw [soft_wrap_refines]
    cases u <;> rfl

/-- Where a `white-space` value wraps, the kernel's opportunities are exactly those of UAX #14
    (`MoliSpec.Text.wrap_opportunity_uax14`). -/
theorem soft_wrap_kernel_uax14_when_wrapping (ws : Std.U8) (u : Bool)
    (h : ws_wraps ws = ok true) : soft_wrap ws u = ok u := by
  rw [ws_wraps_refines] at h
  have hw : (MoliSpec.Text.WhiteSpace.ofCode ws.toNat).wraps = true := Result.ok.inj h
  rw [soft_wrap_refines, MoliSpec.Text.wrap_opportunity_uax14 _ u hw]

/-- No-break spaces (U+00A0, U+2007, U+202F), U+3000 and form feed are not document white
    space, and the ASCII white space characters are (`MoliSpec.Text.nbsp_not_white_space`,
    `MoliSpec.Text.docWhiteSpace_cases`). -/
theorem css_kernel_nbsp_not_white_space :
    css_doc_white_space 0xA0 = ok false ∧ css_doc_white_space 0x2007 = ok false ∧
    css_doc_white_space 0x202F = ok false ∧ css_doc_white_space 0x3000 = ok false ∧
    css_doc_white_space 0x0C = ok false ∧ css_doc_white_space 0x20 = ok true ∧
    css_doc_white_space 0x09 = ok true ∧ css_doc_white_space 0x0A = ok true ∧
    css_doc_white_space 0x0D = ok true := by
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩ <;>
    (rw [css_doc_white_space_refines]; rfl)

/-- `pre-line` collapses spaces and tabs; `pre-wrap` and `break-spaces` preserve them, and
    `break-spaces` keeps its end-of-line spaces as content (`MoliSpec.Text.pre_line_collapses`). -/
theorem ws_kernel_pre_line_collapses :
    ws_collapses 4#u8 = ok true ∧ ws_collapses 3#u8 = ok false ∧
    ws_collapses 5#u8 = ok false ∧ ws_end_spaces_hang 5#u8 = ok false := by
  refine ⟨?_, ?_, ?_, ?_⟩
  · rw [ws_collapses_refines]; rfl
  · rw [ws_collapses_refines]; rfl
  · rw [ws_collapses_refines]; rfl
  · rw [ws_end_spaces_hang_refines]; rfl

/-- On a non-empty line at an opportunity, the kernel breaks exactly when the segment does not
    fit beside the line (`MoliSpec.Text.breakBefore_iff`). -/
theorem line_kernel_break_iff_overflow (lw sw avail : Std.U64) :
    line_break_before false true lw sw avail = ok true ↔ avail.toNat < lw.toNat + sw.toNat := by
  rw [line_break_before_refines]
  exact (ok_eq_iff).trans (MoliSpec.Text.breakBefore_iff true lw.toNat sw.toNat avail.toNat rfl)

/-- Without an opportunity before an atom, the kernel never breaks there. -/
theorem line_kernel_never_breaks_without_opportunity (e : Bool) (lw sw avail : Std.U64) :
    line_break_before e false lw sw avail = ok false := by
  rw [line_break_before_refines]
  cases e <;> rfl

/-- The first atom of a line never breaks: the line is empty, so no break is taken. -/
theorem line_kernel_never_breaks_empty_line (o : Bool) (lw sw avail : Std.U64) :
    line_break_before true o lw sw avail = ok false := by
  rw [line_break_before_refines]
  cases o <;> rfl

/-! ### Rule L2 as the shipped loop runs it

The shipped code (`src/layout/bidi.rs`) scans the line's levels with `bidi_level_max` and
`bidi_level_min`, takes `bidi_lowest_odd`, and then runs the passes from the highest level down
while `bidi_pass_runs` holds, each pass reversing the maximal runs that `bidi_in_pass` marks.
The models below follow that loop with the kernel calls themselves. -/

namespace TextBidi

/-- The highest-level scan: `bidi_level_max` folded over the levels after the first. -/
def scanMax : Std.U8 → List Std.U8 → Result Std.U8
  | m, [] => ok m
  | m, y :: ys => do
      let m' ← bidi_level_max m y
      scanMax m' ys

/-- The shipped highest level of a line (0 for an empty line). -/
def shipMax : List Std.U8 → Result Std.U8
  | [] => ok 0#u8
  | x :: xs => scanMax x xs

/-- The lowest-level scan: `bidi_level_min` folded over the levels after the first. -/
def scanMin : Std.U8 → List Std.U8 → Result Std.U8
  | m, [] => ok m
  | m, y :: ys => do
      let m' ← bidi_level_min m y
      scanMin m' ys

/-- The shipped lowest level of a line (0 for an empty line). -/
def shipMin : List Std.U8 → Result Std.U8
  | [] => ok 0#u8
  | x :: xs => scanMin x xs

/-- The entries of a line: the resolved level and the logical index of each character. -/
def indexedU : Nat → List Std.U8 → List (Std.U8 × Nat)
  | _, [] => []
  | i, x :: xs => (x, i) :: indexedU (i + 1) xs

/-- Reversal of the runs of one pass, with the run test given by a kernel result (the loop of
    `src/layout/bidi.rs`, the same shape as `MoliSpec.Text.revRuns`). -/
def revRunsR {α : Type} (p : α → Result Bool) (acc : List α) : List α → Result (List α)
  | [] => ok acc
  | x :: xs => do
      let b ← p x
      if b then revRunsR p (x :: acc) xs
      else do
        let r ← revRunsR p [] xs
        ok (acc ++ x :: r)

/-- One pass of the shipped loop at level `k`: reverse each run of entries that
    `bidi_in_pass` marks. -/
def shipPass (k : Std.U8) (l : List (Std.U8 × Nat)) : Result (List (Std.U8 × Nat)) :=
  revRunsR (fun e => bidi_in_pass k e.1) [] l

/-- The shipped pass loop: the passes from level `hi` down to the lowest odd level, each taken
    while `bidi_pass_runs` holds (`while k >= 1 && bidi_pass_runs(lo, k) { ...; k -= 1 }`, with
    the level `k` counting down from `hi`). -/
def shipPasses (lo : Std.U8) : Nat → List (Std.U8 × Nat) → Result (List (Std.U8 × Nat))
  | 0, l => ok l
  | hi + 1, l => do
      let r ← bidi_pass_runs lo (BitVec.ofNat 8 (hi + 1))
      if r then do
        let l' ← shipPass (BitVec.ofNat 8 (hi + 1)) l
        shipPasses lo hi l'
      else ok l

/-- The shipped rule L2 of one line: the logical indices in visual order, from the levels in
    logical order (after rule L1). -/
def shipL2 (levels : List Std.U8) : Result (List Nat) := do
  let mx ← shipMax levels
  let mn ← shipMin levels
  let lo ← bidi_lowest_odd mn
  let l ← shipPasses lo mx.toNat (indexedU 0 levels)
  ok (l.map Prod.snd)

/-- An entry as the specification's pair of natural numbers. -/
def toP (e : Std.U8 × Nat) : Nat × Nat := (e.1.toNat, e.2)

/-- A scan step of two bytes is a byte. -/
private theorem maxStep_lt {m y : Nat} (hm : m < 2 ^ 8) (hy : y < 2 ^ 8) :
    MoliSpec.Text.maxStep m y < 2 ^ 8 := by
  unfold MoliSpec.Text.maxStep
  cases hb : Nat.ble y m with
  | true => exact hm
  | false => exact hy

private theorem minStep_lt {m y : Nat} (hm : m < 2 ^ 8) (hy : y < 2 ^ 8) :
    MoliSpec.Text.minStep m y < 2 ^ 8 := by
  unfold MoliSpec.Text.minStep
  cases hb : Nat.ble m y with
  | true => exact hm
  | false => exact hy

/-- The lowest odd level of a byte is a byte: an even one is at most 254. -/
private theorem lowestOdd_lt {m : Nat} (hm : m < 2 ^ 8) : MoliSpec.Text.lowestOdd m < 2 ^ 8 := by
  unfold MoliSpec.Text.lowestOdd MoliSpec.Text.isRtl
  cases hb : Nat.beq (m % 2) 1 with
  | true => exact hm
  | false =>
      have hne : m ≠ 255 := fun q => by
        subst q
        exact absurd hb (by decide)
      have h255 : m < 255 := Nat.lt_of_le_of_ne (Nat.le_of_lt_succ hm) hne
      exact Nat.lt_of_le_of_lt (Nat.succ_le_of_lt h255) (by decide)

/-- The naturals of a list of bytes are below `2^8`. -/
private theorem toNat_mem_lt (xs : List Std.U8) :
    ∀ y, y ∈ xs.map (fun x => x.toNat) → y < 2 ^ 8 := by
  intro y hy
  obtain ⟨x, _, hfx⟩ := tx_mem_map _ xs y hy
  rw [← hfx]
  exact x.isLt

private theorem maxFrom_lt (m : Nat) : ∀ (ys : List Nat), m < 2 ^ 8 →
    (∀ y, y ∈ ys → y < 2 ^ 8) → MoliSpec.Text.maxFrom m ys < 2 ^ 8
  | [], hm, _ => hm
  | y :: ys, hm, hy =>
      maxFrom_lt (MoliSpec.Text.maxStep m y) ys (maxStep_lt hm (hy y (.head ys)))
        (fun z hz => hy z (.tail y hz))

private theorem minFrom_lt (m : Nat) : ∀ (ys : List Nat), m < 2 ^ 8 →
    (∀ y, y ∈ ys → y < 2 ^ 8) → MoliSpec.Text.minFrom m ys < 2 ^ 8
  | [], hm, _ => hm
  | y :: ys, hm, hy =>
      minFrom_lt (MoliSpec.Text.minStep m y) ys (minStep_lt hm (hy y (.head ys)))
        (fun z hz => hy z (.tail y hz))

/-- The highest level of a line is a byte. -/
private theorem maxLevel_lt (levels : List Std.U8) :
    MoliSpec.Text.maxLevel (levels.map (fun x => x.toNat)) < 2 ^ 8 := by
  cases levels with
  | nil => exact (by decide : (0 : Nat) < 2 ^ 8)
  | cons x xs => exact maxFrom_lt _ _ x.isLt (toNat_mem_lt xs)

/-- The lowest level of a line is a byte. -/
private theorem minLevel_lt (levels : List Std.U8) :
    MoliSpec.Text.minLevel (levels.map (fun x => x.toNat)) < 2 ^ 8 := by
  cases levels with
  | nil => exact (by decide : (0 : Nat) < 2 ^ 8)
  | cons x xs => exact minFrom_lt _ _ x.isLt (toNat_mem_lt xs)

/-- The highest-level scan computes `maxFrom` of the levels, as a byte. -/
theorem scanMax_eq : ∀ (m : Std.U8) (ys : List Std.U8),
    scanMax m ys = ok (BitVec.ofNat 8 (MoliSpec.Text.maxFrom m.toNat (ys.map (fun x => x.toNat))))
  | m, [] => by
      show ok m = ok (BitVec.ofNat 8 m.toNat)
      rw [tx_ofNat_toNat]
  | m, y :: ys => by
      show (bidi_level_max m y >>= fun m' => scanMax m' ys) = _
      rw [bidi_level_max_refines, ok_bind, scanMax_eq _ ys,
        ofNat_lit 8 _ (maxStep_lt m.isLt y.isLt)]
      rfl

/-- The lowest-level scan computes `minFrom` of the levels, as a byte. -/
theorem scanMin_eq : ∀ (m : Std.U8) (ys : List Std.U8),
    scanMin m ys = ok (BitVec.ofNat 8 (MoliSpec.Text.minFrom m.toNat (ys.map (fun x => x.toNat))))
  | m, [] => by
      show ok m = ok (BitVec.ofNat 8 m.toNat)
      rw [tx_ofNat_toNat]
  | m, y :: ys => by
      show (bidi_level_min m y >>= fun m' => scanMin m' ys) = _
      rw [bidi_level_min_refines, ok_bind, scanMin_eq _ ys,
        ofNat_lit 8 _ (minStep_lt m.isLt y.isLt)]
      rfl

theorem shipMax_eq (levels : List Std.U8) :
    shipMax levels =
      ok (BitVec.ofNat 8 (MoliSpec.Text.maxLevel (levels.map (fun x => x.toNat)))) := by
  cases levels with
  | nil => rfl
  | cons x xs => exact scanMax_eq x xs

theorem shipMin_eq (levels : List Std.U8) :
    shipMin levels =
      ok (BitVec.ofNat 8 (MoliSpec.Text.minLevel (levels.map (fun x => x.toNat)))) := by
  cases levels with
  | nil => rfl
  | cons x xs => exact scanMin_eq x xs

/-- The shipped reversal computes the specification's `revRuns`, for a test given by kernel
    results that agree with the specification's test. -/
theorem revRunsR_ok {α : Type} (p : α → Result Bool) (q : α → Bool) (hp : ∀ x, p x = ok (q x)) :
    ∀ (l acc : List α), revRunsR p acc l = ok (MoliSpec.Text.revRuns q acc l)
  | [], _ => rfl
  | x :: xs, acc => by
      show (p x >>= fun b => if b = true then revRunsR p (x :: acc) xs
        else (revRunsR p [] xs >>= fun r => ok (acc ++ x :: r))) = _
      rw [hp x, ok_bind]
      cases hq : q x with
      | true =>
          rw [if_pos rfl, MoliSpec.Text.revRuns_in q acc x xs hq]
          exact revRunsR_ok p q hp xs (x :: acc)
      | false =>
          rw [if_neg (by decide), revRunsR_ok p q hp xs [], ok_bind,
            MoliSpec.Text.revRuns_out q acc x xs hq]

/-- Mapping a reversal through `f` is the reversal of the mapped list, when the two tests agree
    through `f`. -/
theorem revRuns_map {α β : Type} (f : α → β) (pA : α → Bool) (pB : β → Bool)
    (h : ∀ x, pA x = pB (f x)) : ∀ (l acc : List α),
    (MoliSpec.Text.revRuns pA acc l).map f = MoliSpec.Text.revRuns pB (acc.map f) (l.map f)
  | [], _ => rfl
  | x :: xs, acc => by
      cases hx : pA x with
      | true =>
          have hB : pB (f x) = true := by rw [← h x, hx]
          rw [MoliSpec.Text.revRuns_in pA acc x xs hx, revRuns_map f pA pB h xs (x :: acc),
            List.map_cons, List.map_cons, MoliSpec.Text.revRuns_in pB (acc.map f) (f x)
              (xs.map f) hB]
          try rfl
      | false =>
          have hB : pB (f x) = false := by rw [← h x, hx]
          rw [MoliSpec.Text.revRuns_out pA acc x xs hx, tx_map_append, List.map_cons,
            revRuns_map f pA pB h xs [], List.map_nil, List.map_cons,
            MoliSpec.Text.revRuns_out pB (acc.map f) (f x) (xs.map f) hB]
          try rfl

/-- The shipped pass at level `k`: the reversal of the runs at `k` or higher. -/
theorem shipPass_spec (k : Std.U8) (l : List (Std.U8 × Nat)) :
    shipPass k l =
      ok (MoliSpec.Text.revRuns (fun e => MoliSpec.Text.inPass k.toNat e.1.toNat) [] l) := by
  unfold shipPass
  exact revRunsR_ok (fun e => bidi_in_pass k e.1) (fun e => MoliSpec.Text.inPass k.toNat e.1.toNat)
    (fun e => bidi_in_pass_refines k e.1) l []

/-- The shipped pass, on the specification's entries, is `MoliSpec.Text.pass`. -/
theorem shipPass_map (k : Std.U8) (l : List (Std.U8 × Nat)) :
    (MoliSpec.Text.revRuns (fun e => MoliSpec.Text.inPass k.toNat e.1.toNat) [] l).map toP =
      MoliSpec.Text.pass k.toNat (l.map toP) :=
  revRuns_map toP _ (fun p => MoliSpec.Text.inPass k.toNat p.1) (fun _ => rfl) l []

/-- The shipped pass loop computes the specification's `passes` on the mapped entries. -/
theorem shipPasses_spec (lo : Std.U8) : ∀ (n : Nat) (l : List (Std.U8 × Nat)), n < 2 ^ 8 →
    ∃ L', shipPasses lo n l = ok L' ∧
      L'.map toP = MoliSpec.Text.passes lo.toNat n (l.map toP)
  | 0, l, _ => ⟨l, rfl, rfl⟩
  | n + 1, l, hn => by
      have hk : (BitVec.ofNat 8 (n + 1)).toNat = n + 1 := ofNat_lit 8 (n + 1) hn
      have hstep : shipPasses lo (n + 1) l =
          (bidi_pass_runs lo (BitVec.ofNat 8 (n + 1)) >>= fun r =>
            if r = true then (shipPass (BitVec.ofNat 8 (n + 1)) l >>= fun l' =>
              shipPasses lo n l') else ok l) := rfl
      rw [hstep, bidi_pass_runs_refines, ok_bind, hk]
      cases hpr : MoliSpec.Text.passRuns lo.toNat (n + 1) with
      | true =>
          rw [if_pos rfl, shipPass_spec, ok_bind]
          obtain ⟨L', hL, hm⟩ := shipPasses_spec lo n
            (MoliSpec.Text.revRuns (fun e => MoliSpec.Text.inPass (BitVec.ofNat 8 (n + 1)).toNat
              e.1.toNat) [] l) (Nat.lt_trans (Nat.lt_succ_self n) hn)
          refine ⟨L', hL, ?_⟩
          rw [hm, shipPass_map, hk]
          show MoliSpec.Text.passes lo.toNat n (MoliSpec.Text.pass (n + 1) (l.map toP)) =
            cond (MoliSpec.Text.passRuns lo.toNat (n + 1))
              (MoliSpec.Text.passes lo.toNat n (MoliSpec.Text.pass (n + 1) (l.map toP)))
              (l.map toP)
          rw [hpr]
          rfl
      | false =>
          rw [if_neg (by decide)]
          refine ⟨l, rfl, ?_⟩
          show l.map toP = cond (MoliSpec.Text.passRuns lo.toNat (n + 1))
            (MoliSpec.Text.passes lo.toNat n (MoliSpec.Text.pass (n + 1) (l.map toP)))
            (l.map toP)
          rw [hpr]
          rfl


/-- Projecting the second component through `toP` (without the `propext` of `List.map_map`). -/
private theorem tx_map_snd_toP : ∀ (L : List (Std.U8 × Nat)),
    (L.map toP).map Prod.snd = L.map Prod.snd
  | [] => rfl
  | e :: es => congrArg (List.cons e.2) (tx_map_snd_toP es)

/-- The indexed entries of the shipped loop, as the specification's indexed pairs. -/
private theorem indexedU_map : ∀ (i : Nat) (l : List Std.U8),
    (indexedU i l).map toP = MoliSpec.Text.indexed i (l.map (fun x => x.toNat))
  | _, [] => rfl
  | i, x :: xs => by
      rw [indexedU, List.map_cons, indexedU_map (i + 1) xs]
      rfl

/-- Rule L2, as the shipped code computes it, is the specification's `l2Order` on the levels, for
    every line (`MoliSpec.Text.l2Order`, UAX #9 rule L2). -/
theorem bidi_l2_binding (levels : List Std.U8) :
    shipL2 levels = ok (MoliSpec.Text.l2Order (levels.map (fun x => x.toNat))) := by
  have hmin := minLevel_lt levels
  have hmax := maxLevel_lt levels
  unfold shipL2
  rw [shipMax_eq, ok_bind, shipMin_eq, ok_bind, bidi_lowest_odd_refines, ok_bind,
    ofNat_lit 8 _ hmin, ofNat_lit 8 _ hmax]
  obtain ⟨L', hL, hm⟩ := shipPasses_spec
    (BitVec.ofNat 8 (MoliSpec.Text.lowestOdd (MoliSpec.Text.minLevel (levels.map (fun x => x.toNat)))))
    (MoliSpec.Text.maxLevel (levels.map (fun x => x.toNat))) (indexedU 0 levels) hmax
  rw [hL, ok_bind]
  refine congrArg ok ?_
  rw [ofNat_lit 8 _ (lowestOdd_lt hmin)] at hm
  have hsnd : L'.map Prod.snd = (L'.map toP).map Prod.snd := (tx_map_snd_toP L').symm
  rw [hsnd, hm, MoliSpec.Text.l2Order, indexedU_map]

/-- The shipped visual order is a permutation of the logical indices. -/
theorem bidi_shipped_l2_perm (levels : List Std.U8) (L : List Nat) (h : shipL2 levels = ok L) :
    List.Perm L (List.range' 0 levels.length) := by
  rw [bidi_l2_binding] at h
  rw [← Result.ok.inj h]
  have hp := MoliSpec.Text.l2_perm (levels.map (fun x => x.toNat))
  rw [tx_length_map] at hp
  exact hp

/-- A line with no right-to-left level is drawn in logical order: the identity shortcut is rule
    L2 (`MoliSpec.Text.l2_no_rtl_identity`). -/
theorem bidi_shipped_all_even_identity (levels : List Std.U8)
    (h : ∀ x, x ∈ levels → bidi_is_rtl x = ok false) :
    shipL2 levels = ok (List.range' 0 levels.length) := by
  rw [bidi_l2_binding]
  have hrtl : ∀ x, x ∈ levels.map (fun x => x.toNat) → MoliSpec.Text.isRtl x = false := by
    intro x hx
    obtain ⟨u, hu, hfu⟩ := tx_mem_map _ levels x hx
    subst hfu
    exact Result.ok.inj ((bidi_is_rtl_refines u).symm.trans (h u hu))
  rw [MoliSpec.Text.l2_no_rtl_identity _ hrtl, tx_length_map]

end TextBidi

/-! ### Line breaking as the shipped code runs it

The shipped layout (`src/layout/inline.rs`) computes each atom's segment width with a
right-to-left scan (`line_seg_step`), then makes one decision per atom from left to right
(`line_break_before`, `line_advance`). The models below are those two scans, built from the
kernels, and they equal the first-fit breaker of `MoliSpec.Text` with saturated widths. -/

namespace TextLine

/-- An atom of an inline formatting context as the layout holds it: its advance, the soft wrap
    opportunity before it, and whether it is a hanging space. -/
structure ShipAtom where
  w : Std.U64
  opp : Bool
  hang : Bool

/-- The specification's atom of a shipped atom. -/
def toSpec (a : ShipAtom) : MoliSpec.Text.Atom := ⟨a.w.toNat, a.opp, a.hang⟩

/-- A shipped segment width, as the specification's pair of a natural number and a flag. -/
def toPS (s : Std.U64 × Bool) : Nat × Bool := (s.1.toNat, s.2)

/-- The state the segment before an atom reads from the one after it: nothing when the next atom
    opens a segment, otherwise that atom's segment. -/
def restOf : List ShipAtom → List (Std.U64 × Bool) → Std.U64 × Bool
  | [], _ => (0#u64, false)
  | _ :: _, [] => (0#u64, false)
  | b :: _, s :: _ => if b.opp then (0#u64, false) else s

/-- The right-to-left segment scan of the shipped layout: one `line_seg_step` per atom, from the
    last atom to the first. Entry `i` of the result is the segment width state of atom `i`. -/
def shipSegs : List ShipAtom → Result (List (Std.U64 × Bool))
  | [] => ok []
  | a :: as => do
      let rs ← shipSegs as
      let s ← line_seg_step a.w a.hang (restOf as rs).1 (restOf as rs).2
      ok (s :: rs)

/-- The forward decisions of the shipped layout: each atom takes `line_break_before` with the
    width of its segment, then the line advances by `line_advance`. -/
def shipFill (avail : Std.U64) :
    Bool → Std.U64 → List (ShipAtom × (Std.U64 × Bool)) → Result (List Bool)
  | _, _, [] => ok []
  | e, lw, (a, s) :: ps => do
      let b ← line_break_before e a.opp lw s.1 avail
      let lw' ← line_advance b lw a.w
      let bs ← shipFill avail false lw' ps
      ok (b :: bs)

/-- The line breaks of a paragraph in the shipped layout. -/
def shipBreaks (avail : Std.U64) (atoms : List ShipAtom) : Result (List Bool) := do
  let segs ← shipSegs atoms
  shipFill avail true 0 (atoms.zip segs)

/-- The segment states of the specification, one for each suffix of the atoms. -/
def specSegs : List MoliSpec.Text.Atom → List (Nat × Bool)
  | [] => []
  | a :: as => MoliSpec.Text.segStateSat (2 ^ 64 - 1) (a :: as) :: specSegs as

/-- The shipped entries agree with the specification's suffix states: the width of each
    shipped segment is the saturated width of the specification's segment. -/
def Corr : List (ShipAtom × (Std.U64 × Bool)) → List MoliSpec.Text.Atom → Prop
  | [], [] => True
  | [], _ :: _ => False
  | _ :: _, [] => False
  | (a, s) :: ps, x :: xs =>
      toSpec a = x ∧ s.1.toNat = (MoliSpec.Text.segStateSat (2 ^ 64 - 1) (x :: xs)).1 ∧
        Corr ps xs

/-- The shipped `restOf` is the specification's continuation state. -/
private theorem restOf_spec : ∀ (as : List ShipAtom) (S : List (Std.U64 × Bool)),
    S.map toPS = specSegs (as.map toSpec) →
      toPS (restOf as S) = MoliSpec.Text.contStateSat (2 ^ 64 - 1) (as.map toSpec)
  | [], _, _ => rfl
  | b :: bs, [], h => by
      exact absurd h (by intro e; cases e)
  | b :: bs, s0 :: S', h => by
      have h' : toPS s0 :: S'.map toPS =
          MoliSpec.Text.segStateSat (2 ^ 64 - 1) (toSpec b :: bs.map toSpec) ::
            specSegs (bs.map toSpec) := h
      have h0 : toPS s0 = MoliSpec.Text.segStateSat (2 ^ 64 - 1) (toSpec b :: bs.map toSpec) :=
        (List.cons.inj h').1
      show toPS (if b.opp then (0#u64, false) else s0) = cond b.opp (0, false)
        (MoliSpec.Text.segStateSat (2 ^ 64 - 1) (toSpec b :: bs.map toSpec))
      cases hbo : b.opp with
      | true => rw [if_pos rfl]; rfl
      | false =>
          rw [if_neg (by decide), h0]
          rfl

end TextLine

namespace TextLine

/-- A saturated width, read back from its word, is the saturated width. -/
private theorem tx_toNat_sat (x : Nat) :
    (BitVec.ofNat 64 (MoliSpec.Text.sat (2 ^ 64 - 1) x)).toNat =
      MoliSpec.Text.sat (2 ^ 64 - 1) x :=
  ofNat_lit 64 _ (Nat.lt_of_le_of_lt (MoliSpec.Text.sat_le _ _) (by decide))

/-- The first component of a segment step is a saturated width, below `2^64`. -/
private theorem seg_fst_lt (w : Nat) (hang : Bool) (r : Nat × Bool) :
    (MoliSpec.Text.segStepSat (2 ^ 64 - 1) w hang r).1 < 2 ^ 64 := by
  obtain ⟨n, seen⟩ := r
  cases seen with
  | true =>
      exact Nat.lt_of_le_of_lt (MoliSpec.Text.sat_le _ _) (by decide)
  | false =>
      cases hang with
      | true => exact Nat.lt_of_le_of_lt (Nat.zero_le (2 ^ 64 - 1)) (by decide)
      | false => exact Nat.lt_of_le_of_lt (MoliSpec.Text.sat_le _ _) (by decide)

/-- The shipped segment scan agrees with the specification's suffix states. -/
private theorem shipSegs_spec : ∀ (atoms : List ShipAtom), ∃ S, shipSegs atoms = ok S ∧
    S.map toPS = specSegs (atoms.map toSpec)
  | [] => ⟨[], rfl, rfl⟩
  | a :: as => by
      obtain ⟨S, hS, hm⟩ := shipSegs_spec as
      have hrest := restOf_spec as S hm
      have hrest' : ((restOf as S).1.toNat, (restOf as S).2) =
          MoliSpec.Text.contStateSat (2 ^ 64 - 1) (as.map toSpec) := hrest
      have hstep := line_seg_step_refines a.w a.hang (restOf as S).1 (restOf as S).2
      refine ⟨(BitVec.ofNat 64 (MoliSpec.Text.segStepSat (2 ^ 64 - 1) a.w.toNat a.hang
        ((restOf as S).1.toNat, (restOf as S).2)).1,
        (MoliSpec.Text.segStepSat (2 ^ 64 - 1) a.w.toNat a.hang
          ((restOf as S).1.toNat, (restOf as S).2)).2) :: S, ?_, ?_⟩
      · show (shipSegs as >>= fun rs => line_seg_step a.w a.hang (restOf as rs).1
          (restOf as rs).2 >>= fun s => ok (s :: rs)) = _
        rw [hS, ok_bind, hstep, ok_bind]
      · have hsv : toPS ((BitVec.ofNat 64 (MoliSpec.Text.segStepSat (2 ^ 64 - 1) a.w.toNat a.hang
            ((restOf as S).1.toNat, (restOf as S).2)).1,
            (MoliSpec.Text.segStepSat (2 ^ 64 - 1) a.w.toNat a.hang
              ((restOf as S).1.toNat, (restOf as S).2)).2)) =
            MoliSpec.Text.segStateSat (2 ^ 64 - 1) (toSpec a :: as.map toSpec) := by
          show ((BitVec.ofNat 64 (MoliSpec.Text.segStepSat (2 ^ 64 - 1) a.w.toNat a.hang
              ((restOf as S).1.toNat, (restOf as S).2)).1).toNat,
            (MoliSpec.Text.segStepSat (2 ^ 64 - 1) a.w.toNat a.hang
              ((restOf as S).1.toNat, (restOf as S).2)).2) = _
          rw [ofNat_lit 64 _ (seg_fst_lt a.w.toNat a.hang ((restOf as S).1.toNat, (restOf as S).2)),
            hrest']
          rfl
        rw [List.map_cons, hm, hsv]
        rfl

/-- The shipped entries carry the specification's segment widths for their own suffixes. -/
private theorem corr_zip : ∀ (atoms : List ShipAtom) (S : List (Std.U64 × Bool)),
    S.map toPS = specSegs (atoms.map toSpec) → Corr (atoms.zip S) (atoms.map toSpec)
  | [], _, _ => trivial
  | _ :: _, [], h => by
      exact absurd h (by intro e; cases e)
  | a :: as, s :: S', h => by
      have h' : toPS s :: S'.map toPS =
          MoliSpec.Text.segStateSat (2 ^ 64 - 1) (toSpec a :: as.map toSpec) ::
            specSegs (as.map toSpec) := h
      obtain ⟨h1, h2⟩ := List.cons.inj h'
      exact ⟨rfl, congrArg Prod.fst h1, corr_zip as S' h2⟩

/-- The forward decisions of the shipped layout are the saturated first-fit decisions. -/
private theorem shipFill_spec (avail : Std.U64) :
    ∀ (ps : List (ShipAtom × (Std.U64 × Bool))) (xs : List MoliSpec.Text.Atom),
      Corr ps xs → ∀ (e : Bool) (lw : Std.U64),
        shipFill avail e lw ps = ok (MoliSpec.Text.fillSat (2 ^ 64 - 1) avail.toNat e lw.toNat xs)
  | [], [], _, _, _ => rfl
  | (a, s) :: ps, x :: xs, h, e, lw => by
      obtain ⟨hx, hs, hc⟩ := h
      subst hx
      rw [shipFill, line_break_before_refines, ok_bind, hs]
      rw [line_advance_refines, ok_bind]
      rw [shipFill_spec avail ps xs hc false _, ok_bind, tx_toNat_sat]
      rfl

/-- The shipped line breaks are the specification's saturated fill, for every width. -/
theorem line_fill_binding (atoms : List ShipAtom) (avail : Std.U64) :
    shipBreaks avail atoms =
      ok (MoliSpec.Text.fillSat (2 ^ 64 - 1) avail.toNat true 0 (atoms.map toSpec)) := by
  obtain ⟨S, hS, hm⟩ := shipSegs_spec atoms
  unfold shipBreaks
  rw [hS, ok_bind]
  exact shipFill_spec avail (atoms.zip S) (atoms.map toSpec) (corr_zip atoms S hm) true 0

/-- The saturated fill never breaks where the specification's breaker has no opportunity. -/
private theorem fillSat_breaks_at (M avail : Nat) : ∀ (atoms : List MoliSpec.Text.Atom)
    (e : Bool) (lw : Nat),
    MoliSpec.Text.BreaksAt atoms (MoliSpec.Text.fillSat M avail e lw atoms)
  | [], _, _ => rfl
  | _ :: as, _, _ =>
      ⟨fun h => MoliSpec.Text.breakBefore_opp h, fillSat_breaks_at M avail as _ _⟩

/-- Saturation changes nothing while the whole paragraph fits below the saturation point. -/
private theorem fillSat_eq_fill_of_le (M avail : Nat) : ∀ (atoms : List MoliSpec.Text.Atom)
    (e : Bool) (lw : Nat), lw + MoliSpec.Text.sumW atoms ≤ M →
    MoliSpec.Text.fillSat M avail e lw atoms = MoliSpec.Text.fill avail e lw atoms
  | [], _, _, _ => rfl
  | a :: as, e, lw, h => by
      have hsum : MoliSpec.Text.sumW (a :: as) = a.w + MoliSpec.Text.sumW as := rfl
      have hseg : MoliSpec.Text.segContent (a :: as) ≤ M :=
        Nat.le_trans (MoliSpec.Text.segContent_le _)
          (Nat.le_trans (Nat.le_add_left _ lw) h)
      have hadv : ∀ b : Bool, MoliSpec.Text.advance b lw a.w ≤ lw + a.w := by
        intro b
        cases b with
        | true => exact Nat.add_le_add_right (Nat.zero_le lw) a.w
        | false => exact Nat.le_refl _
      have hw : a.w ≤ MoliSpec.Text.sumW (a :: as) := by
        rw [hsum]
        exact Nat.le_add_right _ _
      have hle : lw + a.w ≤ M := Nat.le_trans (Nat.add_le_add_left hw lw) h
      have hkey : ∀ b : Bool, MoliSpec.Text.advance b lw a.w + MoliSpec.Text.sumW as ≤ M := by
        intro b
        have h1 : MoliSpec.Text.advance b lw a.w + MoliSpec.Text.sumW as ≤
            lw + a.w + MoliSpec.Text.sumW as := Nat.add_le_add_right (hadv b) _
        have h2 : lw + a.w + MoliSpec.Text.sumW as = lw + MoliSpec.Text.sumW (a :: as) := by
          rw [hsum, Nat.add_assoc]
        rw [h2] at h1
        exact Nat.le_trans h1 h
      have hsat : ∀ b : Bool, MoliSpec.Text.sat M (MoliSpec.Text.advance b lw a.w) =
          MoliSpec.Text.advance b lw a.w := fun b =>
        MoliSpec.Text.sat_of_le (Nat.le_trans (hadv b) hle)
      show MoliSpec.Text.breakBefore e a.opp lw (MoliSpec.Text.segStateSat M (a :: as)).1 avail ::
          MoliSpec.Text.fillSat M avail false (MoliSpec.Text.sat M
            (MoliSpec.Text.advance (MoliSpec.Text.breakBefore e a.opp lw
              (MoliSpec.Text.segStateSat M (a :: as)).1 avail) lw a.w)) as =
        MoliSpec.Text.breakBefore e a.opp lw (MoliSpec.Text.segContent (a :: as)) avail ::
          MoliSpec.Text.fill avail false (MoliSpec.Text.advance (MoliSpec.Text.breakBefore e a.opp
            lw (MoliSpec.Text.segContent (a :: as)) avail) lw a.w) as
      rw [MoliSpec.Text.segStateSat_content, MoliSpec.Text.sat_of_le hseg, hsat,
        fillSat_eq_fill_of_le M avail as false _ (hkey _)]

/-- The saturated fill keeps every break at a soft wrap opportunity. -/
theorem line_shipped_breaks_at_opportunities (atoms : List ShipAtom) (avail : Std.U64)
    (bs : List Bool) (h : shipBreaks avail atoms = ok bs) :
    MoliSpec.Text.BreaksAt (atoms.map toSpec) bs := by
  rw [line_fill_binding] at h
  rw [← Result.ok.inj h]
  exact fillSat_breaks_at _ _ _ _ _

/-- The first atom of a paragraph never breaks. -/
theorem line_shipped_first_never_breaks (a : ShipAtom) (as : List ShipAtom) (avail : Std.U64)
    (bs : List Bool) (h : shipBreaks avail (a :: as) = ok bs) : ∃ rest, bs = false :: rest := by
  rw [line_fill_binding] at h
  have hb := Result.ok.inj h
  subst hb
  exact ⟨_, rfl⟩

/-- A paragraph whose total width is within the available width is never broken. -/
theorem line_shipped_fits_no_break (atoms : List ShipAtom) (avail : Std.U64) (bs : List Bool)
    (h : shipBreaks avail atoms = ok bs)
    (hfit : MoliSpec.Text.sumW (atoms.map toSpec) ≤ avail.toNat) :
    MoliSpec.Text.allFalse bs := by
  rw [line_fill_binding] at h
  have hM : 0 + MoliSpec.Text.sumW (atoms.map toSpec) ≤ 2 ^ 64 - 1 := by
    rw [Nat.zero_add]
    exact Nat.le_trans hfit (Nat.le_pred_of_lt avail.isLt)
  rw [← Result.ok.inj h, fillSat_eq_fill_of_le _ _ _ true 0 hM]
  exact MoliSpec.Text.fill_fits_no_break avail.toNat _ true 0 (by rw [Nat.zero_add]; exact hfit)

/-- Where the saturation point is not reached, the shipped breaks are `breakLines`. -/
theorem line_fill_breakLines (atoms : List ShipAtom) (avail : Std.U64)
    (h : avail.toNat < 2 ^ 64 - 1) :
    shipBreaks avail atoms = ok (MoliSpec.Text.breakLines avail.toNat (atoms.map toSpec)) := by
  rw [line_fill_binding, MoliSpec.Text.breakLines_sat h]

end TextLine
-- TEXT-SECTION-END

/-! ## CDP bindings (G6): `Runtime.addBinding`, `Runtime.bindingCalled` routing, exposed arguments

The three kernels of `proof/extract_algebra.rs` (`binding_add_decision`, `binding_call_route`,
`binding_arg_form`) equal the codes of `MoliSpec.Binding` (`addCode`, `routeCode`, `argFormCode`).
The `binding_kernel_*` theorems read each kernel outcome off that specification. -/

private theorem bnd_below_fourteen (n : Nat) (hn : n < 14) :
    n = 0 ∨ n = 1 ∨ n = 2 ∨ n = 3 ∨ n = 4 ∨ n = 5 ∨ n = 6 ∨ n = 7 ∨ n = 8 ∨ n = 9 ∨
      n = 10 ∨ n = 11 ∨ n = 12 ∨ n = 13 := by
  match n, hn with
  | 0, _ => exact (Or.inl rfl)
  | 1, _ => exact (Or.inr (Or.inl rfl))
  | 2, _ => exact (Or.inr (Or.inr (Or.inl rfl)))
  | 3, _ => exact (Or.inr (Or.inr (Or.inr (Or.inl rfl))))
  | 4, _ => exact (Or.inr (Or.inr (Or.inr (Or.inr (Or.inl rfl)))))
  | 5, _ => exact (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inl rfl))))))
  | 6, _ => exact (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inl rfl)))))))
  | 7, _ => exact (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inl rfl))))))))
  | 8, _ => exact (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inl rfl)))))))))
  | 9, _ => exact (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inl rfl))))))))))
  | 10, _ => exact (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inl rfl)))))))))))
  | 11, _ => exact (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inl rfl))))))))))))
  | 12, _ => exact (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inl rfl)))))))))))))
  | 13, _ => exact (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr (Or.inr rfl)))))))))))))
  | k + 14, h => exact absurd h (Nat.not_lt.mpr (Nat.le_add_left 14 k))

private theorem bnd_argForm_big : ∀ n : Nat, 14 ≤ n → MoliSpec.Binding.argFormCode n = 3
  | 0, h => absurd h (by decide)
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
  | 13, h => absurd h (by decide)
  | k + 14, _ => rfl

/-- The three codes the specification reads off `argFormCode`: string 0, number 1, bool 2. -/
private theorem bnd_argForm_char (n : Nat) :
    (MoliSpec.Binding.argFormCode n = 0 ↔ n = 8) ∧
      (MoliSpec.Binding.argFormCode n = 1 ↔ n = 3) ∧
      (MoliSpec.Binding.argFormCode n = 2 ↔ n = 2) := by
  match n with
  | 0 => exact ⟨by decide, by decide, by decide⟩
  | 1 => exact ⟨by decide, by decide, by decide⟩
  | 2 => exact ⟨by decide, by decide, by decide⟩
  | 3 => exact ⟨by decide, by decide, by decide⟩
  | 4 => exact ⟨by decide, by decide, by decide⟩
  | 5 => exact ⟨by decide, by decide, by decide⟩
  | 6 => exact ⟨by decide, by decide, by decide⟩
  | 7 => exact ⟨by decide, by decide, by decide⟩
  | 8 => exact ⟨by decide, by decide, by decide⟩
  | 9 => exact ⟨by decide, by decide, by decide⟩
  | 10 => exact ⟨by decide, by decide, by decide⟩
  | 11 => exact ⟨by decide, by decide, by decide⟩
  | 12 => exact ⟨by decide, by decide, by decide⟩
  | 13 => exact ⟨by decide, by decide, by decide⟩
  | k + 14 =>
      rw [bnd_argForm_big (k + 14) (Nat.le_add_left 14 k)]
      have hk : ∀ c, c < 14 → k + 14 ≠ c := fun c hc =>
        Nat.ne_of_gt (Nat.lt_of_lt_of_le hc (Nat.le_add_left 14 k))
      exact ⟨⟨fun h => absurd h (by decide), fun h => absurd h (hk 8 (by decide))⟩,
        ⟨fun h => absurd h (by decide), fun h => absurd h (hk 3 (by decide))⟩,
        ⟨fun h => absurd h (by decide), fun h => absurd h (hk 2 (by decide))⟩⟩

private theorem bnd_nat_three (s : Nat) : s = 1 ∨ s = 2 ∨ (s ≠ 1 ∧ s ≠ 2) := by
  by_cases h1 : s = 1
  · exact Or.inl h1
  by_cases h2 : s = 2
  · exact Or.inr (Or.inl h2)
  exact Or.inr (Or.inr ⟨h1, h2⟩)

private theorem bnd_slot_code_lt (s : MoliSpec.Binding.Slot) : s.code < 256 := by
  cases s <;> decide

private theorem bnd_route_code_lt (r : MoliSpec.Binding.Route) : r.code < 256 := by
  cases r <;> decide

private theorem bnd_form_code_lt (f : MoliSpec.Binding.Form) : f.code < 256 := by
  cases f <;> decide

private theorem bnd_routeCode_lt (s a : Nat) (f sb : Bool) (c : Nat) (cb : Bool) :
    MoliSpec.Binding.routeCode s a f sb c cb < 256 := by
  unfold MoliSpec.Binding.routeCode
  exact bnd_route_code_lt _

private theorem bnd_formCode_lt (n : Nat) : MoliSpec.Binding.argFormCode n < 256 := by
  unfold MoliSpec.Binding.argFormCode
  exact bnd_form_code_lt _

private theorem bnd_u8_eq_iff (x c : Nat) (hx : x < 256) (hc : c < 256) :
    BitVec.ofNat 8 x = BitVec.ofNat 8 c ↔ x = c :=
  ofNat_eq_iff hx hc

private theorem bnd_ok_iff {α : Type} (a b : α) :
    (Result.ok a : Result α) = Result.ok b ↔ a = b :=
  ⟨fun h => Result.ok.inj h, fun h => congrArg Result.ok h⟩

/-! ### `Runtime.addBinding` -/

/-- `binding_add_decision` is `addCode`. -/
theorem binding_add_decision_refines (wt hi found isMain hn nameIsMain already : Bool) :
    binding_add_decision wt hi found isMain hn nameIsMain already =
      ok (BitVec.ofNat 8 (MoliSpec.Binding.addCode wt hi found isMain hn nameIsMain already)) := by
  cases wt <;> cases hi <;> cases found <;> cases isMain <;> cases hn <;> cases nameIsMain <;>
    cases already <;> rfl

private theorem bnd_addCode_lt (wt hi found isMain hn nameIsMain already : Bool) :
    MoliSpec.Binding.addCode wt hi found isMain hn nameIsMain already < 256 := by
  cases wt <;> cases hi <;> cases found <;> cases isMain <;> cases hn <;> cases nameIsMain <;>
    cases already <;> decide

private theorem bnd_addCode_true_ne (wt hi found isMain hn nameIsMain : Bool) :
    MoliSpec.Binding.addCode wt hi found isMain hn nameIsMain true ≠ 0 := by
  cases wt <;> cases hi <;> cases found <;> cases isMain <;> cases hn <;> cases nameIsMain <;>
    decide

/-- Both context parameters are refused (-32602), whatever the other inputs. -/
theorem binding_kernel_exclusive_refused (found isMain nameIsMain already : Bool) :
    binding_add_decision true true found isMain true nameIsMain already = ok 3#u8 := by
  rw [binding_add_decision_refines] <;> rfl

/-- An unknown `executionContextId` is refused (-32602). -/
theorem binding_kernel_unknown_context_refused (isMain nameIsMain already : Bool) :
    binding_add_decision true true false isMain false nameIsMain already = ok 4#u8 := by
  rw [binding_add_decision_refines] <;> rfl

/-- Parameters of the wrong type are refused (-32602). -/
theorem binding_kernel_malformed_refused (hi found isMain hn nameIsMain already : Bool) :
    binding_add_decision false hi found isMain hn nameIsMain already = ok 2#u8 := by
  rw [binding_add_decision_refines] <;> rfl

/-- A name that is not the main world's name leaves the main world unchanged. -/
theorem binding_kernel_named_other_world_not_main (found isMain already : Bool) :
    binding_add_decision true false found isMain true false already = ok 1#u8 := by
  rw [binding_add_decision_refines]
  cases already <;> rfl

/-- An accepted `addBinding` never installs a main-world function when the name is active. -/
theorem binding_kernel_no_reinstall (wt hi found isMain hn nameIsMain : Bool) :
    binding_add_decision wt hi found isMain hn nameIsMain true ≠ ok 0#u8 := by
  rw [binding_add_decision_refines]
  intro h
  have he := (ofNat_eq_iff (bnd_addCode_lt wt hi found isMain hn nameIsMain true) (by decide)).mp
    (Result.ok.inj h)
  exact bnd_addCode_true_ne wt hi found isMain hn nameIsMain he

/-- The kernel's answer, chained to the spec's form: `binding_add_decision` is `addOutcomeCode` of
    `addDecision` on the parameters read off the request and the page state. -/
theorem binding_kernel_add_decision (known : Nat → Bool) (mainId : Nat) (alreadyInMain : Bool)
    (p : MoliSpec.Binding.AddParams) :
    binding_add_decision p.wellTyped p.ctxId.isSome (MoliSpec.Binding.idFound known p.ctxId)
      (MoliSpec.Binding.idIsMain mainId p.ctxId) p.ctxName.isSome
      (MoliSpec.Binding.nameIsMain p.ctxName) alreadyInMain =
      ok (BitVec.ofNat 8 (MoliSpec.Binding.addOutcomeCode mainId alreadyInMain
        (MoliSpec.Binding.addDecision known p))) := by
  rw [binding_add_decision_refines, MoliSpec.Binding.addCode_spec]

/-! ### `Runtime.bindingCalled` routing -/

private theorem bnd_route1 (a : Nat) (f sb : Bool) (cs : Nat) (b3 : Bool) :
    MoliSpec.Binding.routeCode 1 a f sb cs b3 = (MoliSpec.Binding.cdpRoute a f sb).code := rfl

private theorem bnd_route2 (a : Nat) (f sb : Bool) (cs : Nat) (b3 : Bool) :
    MoliSpec.Binding.routeCode 2 a f sb cs b3 =
      (MoliSpec.Binding.wireRoute (MoliSpec.Binding.Slot.ofCode cs) b3).code := rfl

private theorem bnd_ofCode_none (s : Nat) (h1 : s ≠ 1) (h2 : s ≠ 2) :
    MoliSpec.Binding.Slot.ofCode s = .none := by
  match s with
  | 0 => rfl
  | 1 => exact absurd rfl h1
  | 2 => exact absurd rfl h2
  | k + 3 => rfl

private theorem bnd_ofCode_cdp (n : Nat) (h : MoliSpec.Binding.Slot.ofCode n = .cdp) : n = 1 := by
  match n, h with
  | 0, h => cases h
  | 1, _ => rfl
  | 2, h => cases h
  | k + 3, h => cases h

private theorem bnd_ne_one_of_none (s : Nat) (h : MoliSpec.Binding.Slot.ofCode s = .none) :
    s ≠ 1 := fun e => by
  subst e
  exact MoliSpec.Binding.Slot.noConfusion h

private theorem bnd_ne_two_of_none (s : Nat) (h : MoliSpec.Binding.Slot.ofCode s = .none) :
    s ≠ 2 := fun e => by
  subst e
  exact MoliSpec.Binding.Slot.noConfusion h

private theorem bnd_routeCode_none (s a : Nat) (f sb : Bool) (cs : Nat) (csb : Bool)
    (h1 : s ≠ 1) (h2 : s ≠ 2) : MoliSpec.Binding.routeCode s a f sb cs csb = 0 := by
  unfold MoliSpec.Binding.routeCode
  rw [bnd_ofCode_none s h1 h2]
  rfl

/-- A call to a V8 binding function with an argument count other than one: invalid arguments. -/
private theorem bnd_cdp_bad (a : Nat) (h : a ≠ 1) (f sb : Bool) (cs : Nat) (b3 : Bool) :
    MoliSpec.Binding.routeCode 1 a f sb cs b3 = 3 := by
  rw [bnd_route1]
  unfold MoliSpec.Binding.cdpRoute
  rw [decide_eq_false h]
  cases f <;> rfl

private theorem bnd_cdp_false (a : Nat) (sb : Bool) (cs : Nat) (b3 : Bool) :
    MoliSpec.Binding.routeCode 1 a false sb cs b3 = 3 := by
  rw [bnd_route1]
  unfold MoliSpec.Binding.cdpRoute
  generalize decide (a = 1) = d
  cases d <;> rfl

private theorem bnd_cdp_le3 (a : Nat) (f sb : Bool) :
    (MoliSpec.Binding.cdpRoute a f sb).code ≤ 3 := by
  unfold MoliSpec.Binding.cdpRoute
  generalize decide (a = 1) = d
  cases d <;> cases f <;> cases sb <;> decide

private theorem bnd_code_zero_notBinding (r : MoliSpec.Binding.Route) (h : r.code = 0) :
    r = .notBinding := by
  cases r <;> first | rfl | exact absurd h (by decide)

private theorem bnd_cdp_nz (a : Nat) (f sb : Bool) (h : (MoliSpec.Binding.cdpRoute a f sb).code = 0) :
    False :=
  MoliSpec.Binding.cdpRoute_ne_notBinding a f sb (bnd_code_zero_notBinding _ h)

private theorem bnd_wire_nz (x : MoliSpec.Binding.Slot) (cb : Bool)
    (h : (MoliSpec.Binding.wireRoute x cb).code = 0) : False :=
  MoliSpec.Binding.wireRoute_ne_notBinding x cb (bnd_code_zero_notBinding _ h)

private theorem bnd_wire_ne_one (x : MoliSpec.Binding.Slot) (cb : Bool) :
    (MoliSpec.Binding.wireRoute x cb).code ≠ 1 := by
  cases x <;> cases cb <;> decide

private theorem bnd_wire_nocarrier (x : MoliSpec.Binding.Slot) (cb : Bool) (h : x ≠ .cdp) :
    (MoliSpec.Binding.wireRoute x cb).code = 6 := by
  cases x <;> first | rfl | exact absurd rfl h

private theorem bnd_ofCode_ne_cdp (n : Nat) (h : n ≠ 1) :
    MoliSpec.Binding.Slot.ofCode n ≠ .cdp :=
  fun e => h (bnd_ofCode_cdp n e)

/-- `binding_call_route` is `routeCode` on the decoded slots (`routeCode_spec`). -/
theorem binding_call_route_refines (slot : Std.U8) (argc : Std.U32) (b1 b2 : Bool)
    (cs : Std.U8) (b3 : Bool) :
    binding_call_route slot argc b1 b2 cs b3 =
      ok (BitVec.ofNat 8 (MoliSpec.Binding.routeCode slot.toNat argc.toNat b1 b2 cs.toNat b3)) := by
  unfold binding_call_route
  rcases bnd_nat_three slot.toNat with hs | hs | ⟨hs1, hs2⟩
  · have e : slot = 1#u8 := (lit_eq slot (by decide)).mpr hs
    rw [if_pos e, hs]
    by_cases ha : argc = 1#u32
    · have ha' : argc.toNat = 1 := (lit_eq argc (by decide)).mp ha
      rw [if_pos ha, ha']
      cases b1 <;> cases b2 <;> rfl
    · have ha' : argc.toNat ≠ 1 := fun e' => ha ((lit_eq argc (by decide)).mpr e')
      rw [if_neg ha, bnd_cdp_bad argc.toNat ha' b1 b2 cs.toNat b3] <;> rfl
  · have e : slot = 2#u8 := (lit_eq slot (by decide)).mpr hs
    have ne : ¬ slot = 1#u8 := fun h => by
      have h' := (lit_eq slot (by decide)).mp h
      rw [hs] at h'
      exact absurd h' (by decide)
    rw [if_neg ne, if_pos e, hs, bnd_route2]
    by_cases hc : cs = 1#u8
    · have hc' : cs.toNat = 1 := (lit_eq cs (by decide)).mp hc
      rw [if_pos hc, hc']
      cases b3 <;> rfl
    · have hc' : cs.toNat ≠ 1 := fun e' => hc ((lit_eq cs (by decide)).mpr e')
      rw [if_neg hc, bnd_wire_nocarrier _ b3 (bnd_ofCode_ne_cdp cs.toNat hc')] <;> rfl
  · have ne1 : ¬ slot = 1#u8 := fun h => hs1 ((lit_eq slot (by decide)).mp h)
    have ne2 : ¬ slot = 2#u8 := fun h => hs2 ((lit_eq slot (by decide)).mp h)
    rw [if_neg ne1, if_neg ne2,
      bnd_routeCode_none slot.toNat argc.toNat b1 b2 cs.toNat b3 hs1 hs2] <;> rfl

/-- `binding_arg_form` is `argFormCode`. -/
theorem binding_arg_form_refines (kind : Std.U8) :
    binding_arg_form kind = ok (BitVec.ofNat 8 (MoliSpec.Binding.argFormCode kind.toNat)) := by
  unfold binding_arg_form
  by_cases h0 : kind = 0#u8
  · rw [if_pos h0, (lit_eq kind (by decide)).mp h0] <;> rfl
  rw [if_neg h0]
  by_cases h1 : kind = 1#u8
  · rw [if_pos h1, (lit_eq kind (by decide)).mp h1] <;> rfl
  rw [if_neg h1]
  by_cases h2 : kind = 2#u8
  · rw [if_pos h2, (lit_eq kind (by decide)).mp h2] <;> rfl
  rw [if_neg h2]
  by_cases h3 : kind = 3#u8
  · rw [if_pos h3, (lit_eq kind (by decide)).mp h3] <;> rfl
  rw [if_neg h3]
  by_cases h4 : kind = 4#u8
  · rw [if_pos h4, (lit_eq kind (by decide)).mp h4] <;> rfl
  rw [if_neg h4]
  by_cases h5 : kind = 5#u8
  · rw [if_pos h5, (lit_eq kind (by decide)).mp h5] <;> rfl
  rw [if_neg h5]
  by_cases h6 : kind = 6#u8
  · rw [if_pos h6, (lit_eq kind (by decide)).mp h6] <;> rfl
  rw [if_neg h6]
  by_cases h7 : kind = 7#u8
  · rw [if_pos h7, (lit_eq kind (by decide)).mp h7] <;> rfl
  rw [if_neg h7]
  by_cases h8 : kind = 8#u8
  · rw [if_pos h8, (lit_eq kind (by decide)).mp h8] <;> rfl
  rw [if_neg h8]
  by_cases h9 : kind = 9#u8
  · rw [if_pos h9, (lit_eq kind (by decide)).mp h9] <;> rfl
  rw [if_neg h9]
  by_cases h10 : kind = 10#u8
  · rw [if_pos h10, (lit_eq kind (by decide)).mp h10] <;> rfl
  rw [if_neg h10]
  by_cases h11 : kind = 11#u8
  · rw [if_pos h11, (lit_eq kind (by decide)).mp h11] <;> rfl
  rw [if_neg h11]
  by_cases h12 : kind = 12#u8
  · rw [if_pos h12, (lit_eq kind (by decide)).mp h12] <;> rfl
  rw [if_neg h12]
  by_cases h13 : kind = 13#u8
  · rw [if_pos h13, (lit_eq kind (by decide)).mp h13] <;> rfl
  rw [if_neg h13]
  have hb : 14 ≤ kind.toNat := by
    apply Nat.not_lt.mp
    intro hlt
    rcases bnd_below_fourteen kind.toNat hlt with e | e | e | e | e | e | e | e | e | e | e | e | e | e <;>
      first
      | exact h0 ((lit_eq kind (by decide)).mpr e)
      | exact h1 ((lit_eq kind (by decide)).mpr e)
      | exact h2 ((lit_eq kind (by decide)).mpr e)
      | exact h3 ((lit_eq kind (by decide)).mpr e)
      | exact h4 ((lit_eq kind (by decide)).mpr e)
      | exact h5 ((lit_eq kind (by decide)).mpr e)
      | exact h6 ((lit_eq kind (by decide)).mpr e)
      | exact h7 ((lit_eq kind (by decide)).mpr e)
      | exact h8 ((lit_eq kind (by decide)).mpr e)
      | exact h9 ((lit_eq kind (by decide)).mpr e)
      | exact h10 ((lit_eq kind (by decide)).mpr e)
      | exact h11 ((lit_eq kind (by decide)).mpr e)
      | exact h12 ((lit_eq kind (by decide)).mpr e)
      | exact h13 ((lit_eq kind (by decide)).mpr e)
  rw [bnd_argForm_big kind.toNat hb] <;> rfl

/-- A call to a binding slot routes to the V8 binding, notifies only when subscribed (exactly one
    string argument), and throws otherwise. -/
theorem binding_kernel_route_binding (carrier n : Nat) (p : MoliSpec.Binding.Page)
    (argc : Std.U32) (fs : Bool) :
    binding_call_route (BitVec.ofNat 8 (p.slot n).code) argc fs (p.sub n)
        (BitVec.ofNat 8 (p.slot carrier).code) (p.sub carrier) =
      ok (BitVec.ofNat 8 (MoliSpec.Binding.route carrier p n argc.toNat fs).code) := by
  rw [binding_call_route_refines, ofNat_lit 8 (p.slot n).code (bnd_slot_code_lt _),
    ofNat_lit 8 (p.slot carrier).code (bnd_slot_code_lt _), MoliSpec.Binding.routeCode_spec]

/-- Exactly the one-string call of a V8 binding function is routed to it (code 1 or 2). -/
private theorem bnd_cdp_emit (a : Nat) (f sb : Bool)
    (h : (MoliSpec.Binding.cdpRoute a f sb).code = 1) : a = 1 ∧ f = true ∧ sb = true := by
  unfold MoliSpec.Binding.cdpRoute at h
  by_cases ha : a = 1
  · have hd : decide (a = 1) = true := decide_eq_true ha
    rw [hd] at h
    cases f <;> cases sb <;> first | exact ⟨ha, rfl, rfl⟩ | exact absurd h (by decide)
  · have hd : decide (a = 1) = false := decide_eq_false ha
    rw [hd] at h
    cases f <;> cases sb <;> exact absurd h (by decide)

private theorem bnd_emit_nat (s a : Nat) (f sb : Bool) (c : Nat) (cb : Bool)
    (h : MoliSpec.Binding.routeCode s a f sb c cb = 1) : s = 1 ∧ a = 1 ∧ f = true ∧ sb = true := by
  rcases bnd_nat_three s with hs | hs | ⟨hs1, hs2⟩
  · subst hs
    rw [bnd_route1] at h
    obtain ⟨ha, hf, hsb⟩ := bnd_cdp_emit a f sb h
    exact ⟨rfl, ha, hf, hsb⟩
  · subst hs
    rw [bnd_route2] at h
    exact absurd h (bnd_wire_ne_one _ _)
  · rw [bnd_routeCode_none s a f sb c cb hs1 hs2] at h
    exact absurd h (by decide)

/-- Result 1 (emit) requires the V8 binding, subscribed, one argument and a string. -/
theorem binding_kernel_emit_requires (slot : Std.U8) (argc : Std.U32) (fs sb : Bool)
    (cs : Std.U8) (cb : Bool)
    (h : binding_call_route slot argc fs sb cs cb = ok 1#u8) :
    slot = 1#u8 ∧ sb = true ∧ argc = 1#u32 ∧ fs = true := by
  rw [binding_call_route_refines] at h
  have hn := (ofNat_eq_iff (bnd_routeCode_lt _ _ _ _ _ _) (by decide)).mp (Result.ok.inj h)
  obtain ⟨hs, ha, hf, hsb⟩ := bnd_emit_nat _ _ _ _ _ _ hn
  exact ⟨(lit_eq slot (by decide)).mpr hs, hsb, (lit_eq argc (by decide)).mpr ha, hf⟩

private theorem bnd_wire_four (x : MoliSpec.Binding.Slot) (cb : Bool)
    (h : (MoliSpec.Binding.wireRoute x cb).code = 4) : x = .cdp ∧ cb = true := by
  cases x <;> cases cb <;> first | exact ⟨rfl, rfl⟩ | exact absurd h (by decide)

private theorem bnd_wire_nat (s a : Nat) (f sb : Bool) (c : Nat) (cb : Bool)
    (h : MoliSpec.Binding.routeCode s a f sb c cb = 4) :
    s = 2 ∧ c = 1 ∧ cb = true := by
  rcases bnd_nat_three s with hs | hs | ⟨hs1, hs2⟩
  · subst hs
    rw [bnd_route1] at h
    have hle := bnd_cdp_le3 a f sb
    rw [h] at hle
    exact absurd hle (by decide)
  · subst hs
    rw [bnd_route2] at h
    obtain ⟨hx, hcb⟩ := bnd_wire_four _ cb h
    exact ⟨rfl, bnd_ofCode_cdp c hx, hcb⟩
  · rw [bnd_routeCode_none s a f sb c cb hs1 hs2] at h
    exact absurd h (by decide)

/-- Result 4 (wire) requires an exposed function, a subscribed V8 carrier. -/
theorem binding_kernel_wire_requires (slot : Std.U8) (argc : Std.U32) (fs sb : Bool)
    (cs : Std.U8) (cb : Bool)
    (h : binding_call_route slot argc fs sb cs cb = ok 4#u8) :
    slot = 2#u8 ∧ cs = 1#u8 ∧ cb = true := by
  rw [binding_call_route_refines] at h
  have hn := (ofNat_eq_iff (bnd_routeCode_lt _ _ _ _ _ _) (by decide)).mp (Result.ok.inj h)
  obtain ⟨hs, hc, hcb⟩ := bnd_wire_nat _ _ _ _ _ _ hn
  exact ⟨(lit_eq slot (by decide)).mpr hs, (lit_eq cs (by decide)).mpr hc, hcb⟩

/-- A subscribed V8 binding call of one string notifies; unsubscribed it returns silently. -/
theorem binding_kernel_unsubscribed_silent (cs : Std.U8) (cb : Bool) :
    binding_call_route 1#u8 1#u32 true false cs cb = ok 2#u8 := by
  rw [binding_call_route_refines] <;> rfl

/-- An exposed call whose carrier is not a function throws (code 6). -/
theorem binding_kernel_no_carrier_throws (cs : Std.U8)
    (hcs : MoliSpec.Binding.Slot.ofCode cs.toNat = .none) (argc : Std.U32) (fs sb cb : Bool) :
    binding_call_route 2#u8 argc fs sb cs cb = ok 6#u8 := by
  rw [binding_call_route_refines]
  have h2 : (2#u8 : Std.U8).toNat = 2 := rfl
  have hnc : MoliSpec.Binding.Slot.ofCode cs.toNat ≠ .cdp := by
    rw [hcs]
    exact fun h => MoliSpec.Binding.Slot.noConfusion h
  rw [h2, bnd_route2, bnd_wire_nocarrier _ cb hnc] <;> rfl

/-- The kernel answers 0 (no binding) exactly for a slot that decodes to none. -/
theorem binding_kernel_typeof_agrees (slot : Std.U8) (argc : Std.U32) (fs sb : Bool)
    (cs : Std.U8) (cb : Bool) :
    binding_call_route slot argc fs sb cs cb = ok 0#u8 ↔
      MoliSpec.Binding.Slot.ofCode slot.toNat = .none := by
  rw [binding_call_route_refines]
  constructor
  · intro h
    have hn := (ofNat_eq_iff (bnd_routeCode_lt _ _ _ _ _ _) (by decide)).mp (Result.ok.inj h)
    rcases bnd_nat_three slot.toNat with hs | hs | ⟨hs1, hs2⟩
    · exfalso
      rw [hs, bnd_route1] at hn
      exact bnd_cdp_nz argc.toNat fs sb hn
    · exfalso
      rw [hs, bnd_route2] at hn
      exact bnd_wire_nz _ cb hn
    · exact bnd_ofCode_none _ hs1 hs2
  · intro h
    rw [bnd_routeCode_none slot.toNat argc.toNat fs sb cs.toNat cb
      (bnd_ne_one_of_none _ h) (bnd_ne_two_of_none _ h)] <;> rfl

/-- A V8 binding call that is not exactly one string throws (code 3), whatever else holds. -/
theorem binding_kernel_bad_args_throw (argc : Std.U32) (fs sb : Bool) (cs : Std.U8) (cb : Bool)
    (h : argc ≠ 1#u32 ∨ fs = false) :
    binding_call_route 1#u8 argc fs sb cs cb = ok 3#u8 := by
  rw [binding_call_route_refines]
  have h1 : (1#u8 : Std.U8).toNat = 1 := rfl
  rw [h1]
  rcases h with h | h
  · have h' : argc.toNat ≠ 1 := fun e => h ((lit_eq argc (by decide)).mpr e)
    rw [bnd_cdp_bad argc.toNat h' fs sb cs.toNat cb] <;> rfl
  · subst h
    rw [bnd_cdp_false argc.toNat sb cs.toNat cb] <;> rfl

/-! ### Exposed-call argument forms -/

/-- The string, number and boolean kinds have the raw forms 0, 1 and 2, and nothing else does. -/
theorem binding_kernel_arg_string_raw_iff (k : Std.U8) :
    (binding_arg_form k = ok 0#u8 ↔ k = 8#u8) ∧ (binding_arg_form k = ok 1#u8 ↔ k = 3#u8) ∧
      (binding_arg_form k = ok 2#u8 ↔ k = 2#u8) := by
  rw [binding_arg_form_refines]
  have hlt := bnd_formCode_lt k.toNat
  have hk := bnd_argForm_char k.toNat
  exact ⟨(bnd_ok_iff _ _).trans ((bnd_u8_eq_iff _ 0 hlt (by decide)).trans
      (hk.1.trans (lit_eq k (by decide)).symm)),
    (bnd_ok_iff _ _).trans ((bnd_u8_eq_iff _ 1 hlt (by decide)).trans
      (hk.2.1.trans (lit_eq k (by decide)).symm)),
    (bnd_ok_iff _ _).trans ((bnd_u8_eq_iff _ 2 hlt (by decide)).trans
      (hk.2.2.trans (lit_eq k (by decide)).symm))⟩

/-- Special values are v-tagged: undefined, symbol, null, NaN, the infinities and -0. -/
theorem binding_kernel_arg_special_tagged :
    binding_arg_form 0#u8 = ok 3#u8 ∧ binding_arg_form 1#u8 = ok 4#u8 ∧
      binding_arg_form 4#u8 = ok 5#u8 ∧ binding_arg_form 5#u8 = ok 6#u8 ∧
      binding_arg_form 6#u8 = ok 7#u8 ∧ binding_arg_form 7#u8 = ok 8#u8 ∧
      binding_arg_form 10#u8 = ok 3#u8 :=
  ⟨by rw [binding_arg_form_refines] <;> rfl, by rw [binding_arg_form_refines] <;> rfl,
    by rw [binding_arg_form_refines] <;> rfl, by rw [binding_arg_form_refines] <;> rfl,
    by rw [binding_arg_form_refines] <;> rfl, by rw [binding_arg_form_refines] <;> rfl,
    by rw [binding_arg_form_refines] <;> rfl⟩

/-! ## Held CDP methods (`MoliSpec.HeldCdp`)

Each `cdp_*` kernel of `proof/extract_algebra.rs` denotes the decision of `MoliSpec.HeldCdp`.
Production (`src/cdp/`) calls the kernels. Kernels over one `u8` code or over Booleans are
checked on every input by `decide`, through `okVal`, which reads a result as an option. The
kernels over `u32` and `u64` words are proved by case analysis. -/

/-- The value of a result, when it is one. -/
private def okVal {α : Type} : Result α → Option α
  | .ok v => some v
  | .fail _ => none

private theorem okVal_eq_ok {α : Type} {x : Result α} {v : α} (h : okVal x = some v) :
    x = ok v := by
  cases x with
  | ok w => exact congrArg ok (Option.some.inj h)
  | fail e => exact absurd (show (some v : Option α) = none from h.symm) (Option.some_ne_none v)

set_option maxRecDepth 8000 in
private theorem cdp_nav_table : ∀ n, n < 256 → ∀ p l r : Bool,
    okVal (cdp_nav_event_delivered (BitVec.ofNat 8 n) p l r) =
      some (HeldCdp.deliveredCode n p l r) := by
  decide

set_option maxRecDepth 8000 in
private theorem cdp_lifecycle_replayed_table : ∀ n, n < 256 →
    okVal (cdp_lifecycle_replayed (BitVec.ofNat 8 n)) = some (HeldCdp.replayedCode n) := by
  decide

private theorem cdp_target_start_paused_table : ∀ a w n : Bool,
    okVal (cdp_target_start_paused a w n) = some (HeldCdp.startPaused a w n) := by
  decide

private theorem cdp_debugger_release_table : ∀ p : Bool,
    okVal (cdp_debugger_release p) = some (HeldCdp.releases p) := by
  decide

private theorem cdp_focus_effective_table : ∀ s e : Bool,
    okVal (cdp_focus_effective s e) = some (HeldCdp.effective s e) := by
  decide

private theorem cdp_focus_change_table : ∀ ws we ns ne : Bool,
    okVal (cdp_focus_change ws we ns ne) =
      some (BitVec.ofNat 8 (HeldCdp.focusChange ws we ns ne)) := by
  decide

set_option maxRecDepth 8000 in
private theorem cdp_download_params_table : ∀ n, n < 256 → ∀ hp kc : Bool,
    okVal (cdp_download_params (BitVec.ofNat 8 n) hp kc) =
      some (BitVec.ofNat 8 (HeldCdp.paramsCode n hp kc)) := by
  decide

set_option maxRecDepth 8000 in
private theorem cdp_download_route_table : ∀ n, n < 256 →
    okVal (cdp_download_route (BitVec.ofNat 8 n)) =
      some (BitVec.ofNat 8 (HeldCdp.routeCode n)) := by
  decide

private theorem cdp_is_download_table : ∀ a r d h : Bool,
    okVal (cdp_is_download a r d h) = some (HeldCdp.isDownload a r d h) := by
  decide

set_option maxRecDepth 8000 in
private theorem cdp_name_byte_table : ∀ n, n < 256 →
    okVal (cdp_download_name_byte (BitVec.ofNat 8 n)) =
      some (BitVec.ofNat 8 (HeldCdp.nameByte n)) := by
  decide

set_option maxRecDepth 8000 in
private theorem cdp_safe_table : ∀ x, x < 256 → HeldCdp.unsafeByte x = false →
    x ≠ 47 ∧ x ≠ 92 ∧ 32 ≤ x := by
  decide

set_option maxRecDepth 8000 in
private theorem cdp_log_entry_table : ∀ n, n < 256 →
    okVal (cdp_log_entry (BitVec.ofNat 8 n)) = some (HeldCdp.logEntryCode n) := by
  decide

private theorem cdp_cache_read_allowed_table : ∀ d p c : Bool,
    okVal (cdp_cache_read_allowed d p c) = some (HeldCdp.readAllowed d p c) := by
  decide

private theorem cdp_cache_write_allowed_table : ∀ d p c k : Bool,
    okVal (cdp_cache_write_allowed d p c k) = some (HeldCdp.writeAllowed d p c k) := by
  decide

private theorem cdp_cache_request_headers_table : ∀ d ph cc : Bool,
    okVal (cdp_cache_request_headers d ph cc) =
      some (BitVec.ofNat 8 (HeldCdp.noCacheHeaders d ph cc)) := by
  decide

private theorem cdp_stream_enable_replays_table : ∀ w : Bool,
    okVal (cdp_stream_enable_replays w) = some (HeldCdp.enableReplays w) := by
  decide

private theorem cdp_mixed_content_table : ∀ cs ut tl up ip : Bool,
    okVal (cdp_mixed_content cs ut tl up ip) =
      some (BitVec.ofNat 8 (HeldCdp.mixedStatus cs ut tl up ip)) := by
  decide

private theorem cdp_cookie_verdict_table : ∀ s sn os : Bool,
    okVal (cdp_cookie_verdict s sn os) =
      some (BitVec.ofNat 8 (HeldCdp.cookieVerdict s sn os)) := by
  decide

/-- Theorem C1: `cdp_nav_event_delivered` is `HeldCdp.deliveredCode` on every event code. -/
theorem cdp_nav_event_delivered_refines (e : Std.U8) (p l r : Bool) :
    cdp_nav_event_delivered e p l r = ok (HeldCdp.deliveredCode e.toNat p l r) := by
  apply okVal_eq_ok
  have h := cdp_nav_table e.toNat e.isLt p l r
  rw [ofNat_toNat_eq] at h
  exact h

/-- Theorem C2: `cdp_lifecycle_replayed` is `HeldCdp.replayedCode`. -/
theorem cdp_lifecycle_replayed_refines (e : Std.U8) :
    cdp_lifecycle_replayed e = ok (HeldCdp.replayedCode e.toNat) := by
  apply okVal_eq_ok
  have h := cdp_lifecycle_replayed_table e.toNat e.isLt
  rw [ofNat_toNat_eq] at h
  exact h

/-- Theorem C3: `cdp_target_start_paused` is `HeldCdp.startPaused`. -/
theorem cdp_target_start_paused_refines (a w n : Bool) :
    cdp_target_start_paused a w n = ok (HeldCdp.startPaused a w n) :=
  okVal_eq_ok (cdp_target_start_paused_table a w n)

/-- Theorem C4: `cdp_debugger_release` is `HeldCdp.releases`. -/
theorem cdp_debugger_release_refines (p : Bool) :
    cdp_debugger_release p = ok (HeldCdp.releases p) :=
  okVal_eq_ok (cdp_debugger_release_table p)

/-- Theorem C5: `cdp_focus_effective` is `HeldCdp.effective`. -/
theorem cdp_focus_effective_refines (s e : Bool) :
    cdp_focus_effective s e = ok (HeldCdp.effective s e) :=
  okVal_eq_ok (cdp_focus_effective_table s e)

/-- Theorem C6: `cdp_focus_change` is `HeldCdp.focusChange`, as a code. -/
theorem cdp_focus_change_refines (ws we ns ne : Bool) :
    cdp_focus_change ws we ns ne = ok (BitVec.ofNat 8 (HeldCdp.focusChange ws we ns ne)) :=
  okVal_eq_ok (cdp_focus_change_table ws we ns ne)

/-- Theorem C7: `cdp_download_params` is `HeldCdp.paramsCode`, as a code. -/
theorem cdp_download_params_refines (b : Std.U8) (hp kc : Bool) :
    cdp_download_params b hp kc = ok (BitVec.ofNat 8 (HeldCdp.paramsCode b.toNat hp kc)) := by
  apply okVal_eq_ok
  have h := cdp_download_params_table b.toNat b.isLt hp kc
  rw [ofNat_toNat_eq] at h
  exact h

/-- Theorem C8: `cdp_download_route` is `HeldCdp.routeCode`, as a code. -/
theorem cdp_download_route_refines (b : Std.U8) :
    cdp_download_route b = ok (BitVec.ofNat 8 (HeldCdp.routeCode b.toNat)) := by
  apply okVal_eq_ok
  have h := cdp_download_route_table b.toNat b.isLt
  rw [ofNat_toNat_eq] at h
  exact h

/-- Theorem C9: `cdp_is_download` is `HeldCdp.isDownload`. -/
theorem cdp_is_download_refines (a r d h : Bool) :
    cdp_is_download a r d h = ok (HeldCdp.isDownload a r d h) :=
  okVal_eq_ok (cdp_is_download_table a r d h)

/-- Theorem C10: `cdp_download_name_byte` is `HeldCdp.nameByte`, as a byte. -/
theorem cdp_download_name_byte_refines (b : Std.U8) :
    cdp_download_name_byte b = ok (BitVec.ofNat 8 (HeldCdp.nameByte b.toNat)) := by
  apply okVal_eq_ok
  have h := cdp_name_byte_table b.toNat b.isLt
  rw [ofNat_toNat_eq] at h
  exact h

/-- A byte of a sanitized download name is never `/`, `\`, or below 32: the read-out of
    `HeldCdp.nameByte_safe` for the kernel's `u8`. -/
theorem cdp_download_name_byte_safe (b : Std.U8) (r : Std.U8)
    (h : cdp_download_name_byte b = ok r) :
    r.toNat ≠ 47 ∧ r.toNat ≠ 92 ∧ 32 ≤ r.toNat := by
  rw [cdp_download_name_byte_refines] at h
  have hr := Result.ok.inj h
  have hsafe := HeldCdp.nameByte_safe b.toNat
  have hb : b.toNat < 256 := b.isLt
  have hlt : HeldCdp.nameByte b.toNat < 256 := by
    unfold HeldCdp.nameByte
    split
    · decide
    · exact hb
  have hv : r.toNat = HeldCdp.nameByte b.toNat := by
    rw [← hr]
    exact ofNat_lit 8 _ hlt
  rw [hv]
  exact cdp_safe_table _ hlt hsafe

/-- A byte equals `46` (`.`) exactly when its natural number does. -/
private theorem decide_u8_dot (x : Std.U8) : decide (x = 46#u8) = decide (x.toNat = 46) := by
  by_cases h : x = 46#u8
  · rw [decide_eq_true h, decide_eq_true ((lit_eq x (by decide)).mp h)]
  · rw [decide_eq_false h, decide_eq_false (fun e => h ((lit_eq x (by decide)).mpr e))]

/-- Theorem C11: `cdp_download_name_fallback` is `HeldCdp.fallback` on the length and the first
    two bytes. -/
theorem cdp_download_name_fallback_refines (len : Std.U64) (first second : Std.U8) :
    cdp_download_name_fallback len first second =
      ok (HeldCdp.fallback len.toNat first.toNat second.toNat) := by
  unfold cdp_download_name_fallback HeldCdp.fallback
  by_cases h0 : len.toNat = 0
  · rw [if_pos ((lit_eq len (by decide)).mpr h0), h0]
    try rfl
  · rw [if_neg (fun h => h0 ((lit_eq len (by decide)).mp h))]
    by_cases h1 : len.toNat = 1
    · rw [if_pos ((lit_eq len (by decide)).mpr h1), h1, decide_u8_dot first]
      generalize decide (first.toNat = 46) = x
      generalize decide (second.toNat = 46) = y
      cases x <;> cases y <;> rfl
    · rw [if_neg (fun h => h1 ((lit_eq len (by decide)).mp h))]
      by_cases h2 : len.toNat = 2
      · rw [if_pos ((lit_eq len (by decide)).mpr h2), h2]
        by_cases hf : first.toNat = 46
        · rw [if_pos ((lit_eq first (by decide)).mpr hf), hf, decide_u8_dot second]
          try rfl
        · rw [if_neg (fun e => hf ((lit_eq first (by decide)).mp e)), decide_eq_false hf]
          try rfl
      · rw [if_neg (fun h => h2 ((lit_eq len (by decide)).mp h)),
          decide_eq_false h0, decide_eq_false h1, decide_eq_false h2]
        try rfl

/-- `cdp_download_name_fallback` gives `HeldCdp.fallbackList` of the sanitized name. -/
theorem cdp_download_name_fallback_fallbackList (len : Std.U64) (first second : Std.U8)
    (l : List Nat) (hl : len.toNat = l.length) (h0 : first.toNat = HeldCdp.byteAt l 0)
    (h1 : second.toNat = HeldCdp.byteAt l 1) :
    cdp_download_name_fallback len first second = ok (HeldCdp.fallbackList l) := by
  rw [cdp_download_name_fallback_refines, hl, h0, h1, HeldCdp.fallback_spec l]

/-- Theorem C12: `cdp_cache_read_allowed` is `HeldCdp.readAllowed`. -/
theorem cdp_cache_read_allowed_refines (d p c : Bool) :
    cdp_cache_read_allowed d p c = ok (HeldCdp.readAllowed d p c) :=
  okVal_eq_ok (cdp_cache_read_allowed_table d p c)

/-- Theorem C13: `cdp_cache_write_allowed` is `HeldCdp.writeAllowed`. -/
theorem cdp_cache_write_allowed_refines (d p c k : Bool) :
    cdp_cache_write_allowed d p c k = ok (HeldCdp.writeAllowed d p c k) :=
  okVal_eq_ok (cdp_cache_write_allowed_table d p c k)

/-- Theorem C14: `cdp_cache_request_headers` is `HeldCdp.noCacheHeaders`, as a code. -/
theorem cdp_cache_request_headers_refines (d ph cc : Bool) :
    cdp_cache_request_headers d ph cc = ok (BitVec.ofNat 8 (HeldCdp.noCacheHeaders d ph cc)) :=
  okVal_eq_ok (cdp_cache_request_headers_table d ph cc)

/-- Theorem C15: `cdp_perf_counter_step` is `HeldCdp.counterStep`: a saturating add while
    enabled and the identity while disabled. -/
theorem cdp_perf_counter_step_refines (enabled : Bool) (acc inc : Std.U64) :
    cdp_perf_counter_step enabled acc inc =
      ok (BitVec.ofNat 64 (HeldCdp.counterStep enabled acc.toNat inc.toNat)) := by
  cases enabled
  · exact congrArg ok (ofNat_toNat_eq acc).symm
  · have hinc : inc.toNat ≤ 18446744073709551615 := Nat.le_of_lt_succ inc.isLt
    have hroom := sub_ok (BitVec.ofNat 64 18446744073709551615) inc hinc
    rw [ofNat_lit 64 18446744073709551615 (by decide)] at hroom
    unfold cdp_perf_counter_step HeldCdp.counterStep
    rw [hroom, ok_bind]
    by_cases hf : acc.toNat ≤ 18446744073709551615 - inc.toNat
    · have hsum : acc.toNat + inc.toNat ≤ HeldCdp.u64Max :=
        Nat.le_trans (Nat.add_le_add_right hf inc.toNat)
          (Nat.le_of_eq (Arith.sub_add_cancel 18446744073709551615 inc.toNat hinc))
      have hd : decide (acc.toNat + inc.toNat ≤ HeldCdp.u64Max) = true := decide_eq_true hsum
      rw [if_pos ((bv_le_ofNat_right acc (Nat.lt_of_le_of_lt (Nat.sub_le _ _)
        (by decide))).mpr hf), add_ok acc inc (Nat.lt_of_le_of_lt hsum (by decide)), hd]
      try rfl
    · have hnot : ¬ (acc.toNat + inc.toNat ≤ HeldCdp.u64Max) := fun h =>
        hf (Arith.le_of_add_le_add_right inc.toNat (Nat.le_trans h
          (Nat.le_of_eq (Arith.sub_add_cancel 18446744073709551615 inc.toNat hinc).symm)))
      have hd : decide (acc.toNat + inc.toNat ≤ HeldCdp.u64Max) = false := decide_eq_false hnot
      rw [if_neg (fun c => hf ((bv_le_ofNat_right acc (Nat.lt_of_le_of_lt (Nat.sub_le _ _)
        (by decide))).mp c)), hd]
      try rfl

/-- Theorem C16: `cdp_stream_enable_replays` is `HeldCdp.enableReplays`. -/
theorem cdp_stream_enable_replays_refines (w : Bool) :
    cdp_stream_enable_replays w = ok (HeldCdp.enableReplays w) :=
  okVal_eq_ok (cdp_stream_enable_replays_table w)

/-- Theorem C17: `cdp_stream_evicts` is `HeldCdp.evicts`: a full store drops its oldest entry. -/
theorem cdp_stream_evicts_refines (len cap : Std.U32) :
    cdp_stream_evicts len cap = ok (HeldCdp.evicts len.toNat cap.toNat) := by
  unfold cdp_stream_evicts HeldCdp.evicts
  by_cases h : cap ≤ len
  · rw [decide_eq_true h, decide_eq_true ((bv_le_iff cap len).mp h)]
  · rw [decide_eq_false h, decide_eq_false (fun e => h ((bv_le_iff cap len).mpr e))]

/-- Theorem C18: `cdp_download_progress` is `HeldCdp.progressCode`, as a code. -/
theorem cdp_download_progress_refines (received total : Std.U64) (finished canceled : Bool) :
    cdp_download_progress received total finished canceled =
      ok (BitVec.ofNat 8 (HeldCdp.progressCode received.toNat total.toNat finished canceled)) := by
  unfold cdp_download_progress HeldCdp.progressCode
  cases canceled
  · cases finished
    · rfl
    · by_cases ht : total = 0#u64
      · have ht' : total.toNat = 0 := (lit_eq total (by decide)).mp ht
        rw [if_pos ht, ht']
        try rfl
      · have ht' : total.toNat ≠ 0 := fun h => ht ((lit_eq total (by decide)).mpr h)
        rw [if_neg ht]
        by_cases hr : received = total
        · have hr' : received.toNat = total.toNat := congrArg BitVec.toNat hr
          rw [if_pos hr, hr', decide_eq_false ht', decide_eq_true rfl]
          try rfl
        · have hr' : received.toNat ≠ total.toNat := fun h => hr (BitVec.eq_of_toNat_eq h)
          rw [if_neg hr, decide_eq_false ht', decide_eq_false hr']
          try rfl
  · rfl

/-- The progress code is a byte. -/
private theorem progressCode_lt (r t : Nat) (f c : Bool) :
    HeldCdp.progressCode r t f c < 256 := by
  cases c
  · cases f
    · show (0 : Nat) < 256
      decide
    · unfold HeldCdp.progressCode
      generalize (decide (t = 0) || decide (r = t)) = b
      cases b <;> decide
  · show (2 : Nat) < 256
    decide

/-- A download is reported completed only when it finished, was not canceled, and its body is
    whole (`HeldCdp.completed_whole`). -/
theorem cdp_progress_completed_whole (r t : Std.U64) (f c : Bool)
    (h : cdp_download_progress r t f c = ok 1#u8) :
    f = true ∧ c = false ∧ (t.toNat = 0 ∨ r.toNat = t.toNat) := by
  rw [cdp_download_progress_refines] at h
  have h1 := Result.ok.inj h
  have hv : HeldCdp.progressCode r.toNat t.toNat f c = 1 := by
    have h2 := congrArg BitVec.toNat h1
    rw [ofNat_lit 8 _ (progressCode_lt r.toNat t.toNat f c)] at h2
    exact h2
  exact HeldCdp.completed_whole r.toNat t.toNat f c hv

/-- A short body (a known total not reached) never completes (`HeldCdp.short_body_not_completed`). -/
theorem cdp_progress_short_body_not_completed (r t : Std.U64) (f c : Bool)
    (h0 : t.toNat ≠ 0) (hs : r.toNat ≠ t.toNat) :
    cdp_download_progress r t f c ≠ ok 1#u8 :=
  fun h => (cdp_progress_completed_whole r t f c h).2.2.elim h0 hs

/-- Theorem C19: `cdp_log_entry` is `HeldCdp.logEntryCode`. -/
theorem cdp_log_entry_refines (s : Std.U8) :
    cdp_log_entry s = ok (HeldCdp.logEntryCode s.toNat) := by
  apply okVal_eq_ok
  have h := cdp_log_entry_table s.toNat s.isLt
  rw [ofNat_toNat_eq] at h
  exact h

/-- Theorem C20: `cdp_mixed_content` is `HeldCdp.mixedStatus`, as a code. -/
theorem cdp_mixed_content_refines (cs ut tl up ip : Bool) :
    cdp_mixed_content cs ut tl up ip = ok (BitVec.ofNat 8 (HeldCdp.mixedStatus cs ut tl up ip)) :=
  okVal_eq_ok (cdp_mixed_content_table cs ut tl up ip)

/-- Theorem C21: `cdp_cookie_verdict` is `HeldCdp.cookieVerdict`, as a code. -/
theorem cdp_cookie_verdict_refines (s sn os : Bool) :
    cdp_cookie_verdict s sn os = ok (BitVec.ofNat 8 (HeldCdp.cookieVerdict s sn os)) :=
  okVal_eq_ok (cdp_cookie_verdict_table s sn os)

/-! ### Corollaries of the kernel refinements -/

set_option maxRecDepth 8000 in
private theorem cdp_no_page_table : ∀ n, n < 13 → n ≠ 2 → n ≠ 4 → ∀ l r : Bool,
    HeldCdp.deliveredCode n false l r = false := by
  decide

set_option maxRecDepth 8000 in
private theorem cdp_lifecycle_needs_table : ∀ n, n < 13 →
    (n = 1 ∨ n = 5 ∨ n = 7 ∨ n = 9 ∨ n = 11 ∨ n = 12) → ∀ p l r : Bool,
    (p && l) = false → HeldCdp.deliveredCode n p l r = false := by
  decide

/-- A page event is never delivered to a session without `Page.enable`. -/
theorem no_page_event_without_enable_kernel (e : Std.U8) (l r : Bool) (hc : e.toNat < 13)
    (h2 : e.toNat ≠ 2) (h4 : e.toNat ≠ 4) :
    cdp_nav_event_delivered e false l r = ok false :=
  (cdp_nav_event_delivered_refines e false l r).trans
    (congrArg ok (cdp_no_page_table e.toNat hc h2 h4 l r))

/-- A lifecycle event needs both `Page.enable` and the lifecycle switch. -/
theorem lifecycle_needs_both_kernel (e : Std.U8) (p l r : Bool)
    (hd : e.toNat = 1 ∨ e.toNat = 5 ∨ e.toNat = 7 ∨ e.toNat = 9 ∨ e.toNat = 11 ∨ e.toNat = 12)
    (h : (p && l) = false) :
    cdp_nav_event_delivered e p l r = ok false :=
  (cdp_nav_event_delivered_refines e p l r).trans
    (congrArg ok (cdp_lifecycle_needs_table e.toNat (by rcases hd with h | h | h | h | h | h <;> rw [h] <;> decide) hd p l r h))

/-- `Page.setLifecycleEventsEnabled` never replays `init`. -/
theorem cdp_lifecycle_replayed_init : cdp_lifecycle_replayed 1#u8 = ok false :=
  (cdp_lifecycle_replayed_refines 1#u8).trans (congrArg ok (by decide))

/-- `allow` and `allowAndName` without a `downloadPath` are refused with code 3. -/
theorem writing_needs_path_kernel (b : Std.U8) (hb : b = 1#u8 ∨ b = 2#u8) :
    cdp_download_params b false true = ok 3#u8 := by
  rw [cdp_download_params_refines]
  rcases hb with rfl | rfl
  · exact congrArg ok (by decide)
  · exact congrArg ok (by decide)

/-- A behavior outside the four is refused with code 2. -/
theorem unknown_behavior_refused_kernel (b : Std.U8) (hb : 4 ≤ b.toNat) (hp : Bool) :
    cdp_download_params b hp true = ok 2#u8 :=
  (cdp_download_params_refines b hp true).trans
    (congrArg (fun x => ok (BitVec.ofNat 8 x)) (HeldCdp.unknown_behavior_refused b.toNat hp hb))

/-- An unknown browser context is refused with code 1, first. -/
theorem unknown_context_refused_kernel (b : Std.U8) (hp : Bool) :
    cdp_download_params b hp false = ok 1#u8 :=
  (cdp_download_params_refines b hp false).trans
    (congrArg (fun x => ok (BitVec.ofNat 8 x)) (HeldCdp.unknown_context_refused b.toNat hp))

/-- `deny` never writes. -/
theorem deny_never_writes_kernel : cdp_download_route 0#u8 = ok 0#u8 := by
  rw [cdp_download_route_refines]
  have h : HeldCdp.routeCode (0#u8).toNat = 0 := by decide
  rw [h]

/-- `default` (webfold's deny) never writes. -/
theorem default_never_writes_kernel : cdp_download_route 3#u8 = ok 0#u8 := by
  rw [cdp_download_route_refines]
  have h : HeldCdp.routeCode (3#u8).toNat = 0 := by decide
  rw [h]

/-- With the cache disabled a stored response is never read. -/
theorem disabled_cache_read_never (p c : Bool) : cdp_cache_read_allowed true p c = ok false :=
  (cdp_cache_read_allowed_refines true p c).trans (congrArg ok rfl)

/-- The cache disabled flag does not stop storing (`disabled_still_stores`). -/
theorem disabled_cache_still_stores (d p c k : Bool) :
    cdp_cache_write_allowed d p c k = cdp_cache_write_allowed false p c k := by
  rw [cdp_cache_write_allowed_refines, cdp_cache_write_allowed_refines]
  rfl

/-- With the cache disabled the request gets both no-cache headers. -/
theorem disabled_cache_adds_headers :
    cdp_cache_request_headers true false false = ok 3#u8 :=
  (cdp_cache_request_headers_refines true false false).trans
    (congrArg (fun x => ok (BitVec.ofNat 8 x)) (by decide))

/-- With the cache enabled no header is added. -/
theorem enabled_cache_adds_nothing (ph cc : Bool) :
    cdp_cache_request_headers false ph cc = ok 0#u8 :=
  (cdp_cache_request_headers_refines false ph cc).trans
    (congrArg (fun x => ok (BitVec.ofNat 8 x)) (by cases ph <;> cases cc <;> rfl))

/-- A performance counter never goes back and never passes `u64::MAX`. -/
theorem cdp_perf_counter_monotone (acc inc r : Std.U64)
    (h : cdp_perf_counter_step true acc inc = ok r) :
    acc.toNat ≤ r.toNat ∧ r.toNat ≤ HeldCdp.u64Max := by
  rw [cdp_perf_counter_step_refines] at h
  have hr := Result.ok.inj h
  have hc : HeldCdp.counterStep true acc.toNat inc.toNat ≤ HeldCdp.u64Max :=
    HeldCdp.counterStep_bounded true acc.toNat inc.toNat (Nat.le_of_lt_succ acc.isLt)
  have hlt : HeldCdp.counterStep true acc.toNat inc.toNat < 2 ^ 64 :=
    Nat.lt_of_le_of_lt hc (by decide)
  have hv : r.toNat = HeldCdp.counterStep true acc.toNat inc.toNat := by
    rw [← hr]
    exact ofNat_lit 64 _ hlt
  rw [hv]
  exact ⟨HeldCdp.counterStep_monotone true acc.toNat inc.toNat (Nat.le_of_lt_succ acc.isLt), hc⟩

/-- A disabled performance counter does not move. -/
theorem cdp_perf_counter_disabled (acc inc : Std.U64) :
    cdp_perf_counter_step false acc inc = ok acc := by
  rw [cdp_perf_counter_step_refines]
  exact congrArg ok (ofNat_toNat_eq acc)

/-- `Log.enable` and `Audits.enable` replay once per enabled period: enabling twice is not a
    second replay. -/
theorem cdp_stream_no_double_replay : cdp_stream_enable_replays true = ok false :=
  (cdp_stream_enable_replays_refines true).trans (congrArg ok rfl)

/-- A store that does not evict is below its capacity, so the push keeps the store at or below
    1000 entries (`HeldCdp.push_bounded`). -/
theorem cdp_stream_no_evict_below_cap (len : Std.U32)
    (h : cdp_stream_evicts len 1000#u32 = ok false) : len.toNat < 1000 := by
  rw [cdp_stream_evicts_refines] at h
  have h' := Result.ok.inj h
  refine Nat.lt_of_not_le (fun hc => ?_)
  have hle : (1000#u32).toNat ≤ len.toNat := hc
  unfold HeldCdp.evicts at h'
  rw [decide_eq_true hle] at h'
  exact absurd h' (by decide)

/-- `Runtime.consoleAPICalled` is not a `Log` entry. -/
theorem console_api_not_logged : cdp_log_entry 13#u8 = ok false :=
  (cdp_log_entry_refines 13#u8).trans (congrArg ok (by decide))

/-- An uncaught exception is not a `Log` entry. -/
theorem exception_not_logged : cdp_log_entry 14#u8 = ok false :=
  (cdp_log_entry_refines 14#u8).trans (congrArg ok (by decide))

/-- The CDP LogEntry sources are all logged. -/
theorem cdp_log_sources_logged (s : Std.U8) (h : s.toNat < 13) : cdp_log_entry s = ok true :=
  (cdp_log_entry_refines s).trans (congrArg ok (HeldCdp.cdp_sources_logged s.toNat h))

/-- A top-level or trustworthy or insecure-client request is never mixed content. -/
theorem cdp_mixed_content_top_level (cs ut up ip : Bool) :
    cdp_mixed_content cs ut true up ip = ok 0#u8 :=
  (cdp_mixed_content_refines cs ut true up ip).trans
    (congrArg ok (congrArg (BitVec.ofNat 8) (HeldCdp.top_level_not_mixed cs ut up ip)))

theorem cdp_mixed_content_trustworthy (cs tl up ip : Bool) :
    cdp_mixed_content cs true tl up ip = ok 0#u8 :=
  (cdp_mixed_content_refines cs true tl up ip).trans
    (congrArg ok (congrArg (BitVec.ofNat 8) (HeldCdp.trustworthy_not_mixed cs tl up ip)))

theorem cdp_mixed_content_insecure_client (ut tl up ip : Bool) :
    cdp_mixed_content false ut tl up ip = ok 0#u8 :=
  (cdp_mixed_content_refines false ut tl up ip).trans
    (congrArg ok (congrArg (BitVec.ofNat 8) (HeldCdp.insecure_client_not_mixed ut tl up ip)))

/-- A mixed request is upgraded or blocked, never loaded as it is. -/
theorem cdp_mixed_content_resolved (up ip : Bool) :
    cdp_mixed_content true false false up ip = ok 1#u8 ∨
      cdp_mixed_content true false false up ip = ok 2#u8 := by
  rcases (HeldCdp.mixed_resolved up ip).1 with h | h
  · exact Or.inl ((cdp_mixed_content_refines true false false up ip).trans
      (congrArg ok (congrArg (BitVec.ofNat 8) h)))
  · exact Or.inr ((cdp_mixed_content_refines true false false up ip).trans
      (congrArg ok (congrArg (BitVec.ofNat 8) h)))

/-- A SameSite=None cookie without Secure is excluded from an insecure origin's page. -/
theorem cdp_cookie_samesite_none_insecure (os : Bool) :
    cdp_cookie_verdict false true os = ok 1#u8 :=
  (cdp_cookie_verdict_refines false true os).trans
    (congrArg ok (congrArg (BitVec.ofNat 8) (HeldCdp.samesite_none_insecure_excluded os).1))

/-- A Secure cookie from an insecure origin is excluded. -/
theorem cdp_cookie_secure_from_insecure (sn : Bool) :
    cdp_cookie_verdict true sn false = ok 2#u8 :=
  (cdp_cookie_verdict_refines true sn false).trans
    (congrArg ok (congrArg (BitVec.ofNat 8) (HeldCdp.secure_from_insecure_excluded sn)))

/-- Every JavaScript value kind (by its spec code) reaches the form `serializeAsCallArgument`
    gives it, through the kernel. -/
theorem binding_kernel_arg_form_kind (k : MoliSpec.Binding.JsKind) :
    binding_arg_form (BitVec.ofNat 8 k.code) =
      ok (BitVec.ofNat 8 (MoliSpec.Binding.argForm k).code) := by
  have hk : k.code < 2 ^ 8 := by cases k <;> decide
  have hx : (BitVec.ofNat 8 k.code).toNat = k.code := (lit_eq (BitVec.ofNat 8 k.code) hk).mp rfl
  rw [binding_arg_form_refines, hx, MoliSpec.Binding.argFormCode_spec]

/-! ## Grid layout kernels (`src/layout/grid/`, CSS Grid Layout 1) (G1)
    Propext-free refinements (no simp/omega/propext in the proof terms). -/


private theorem gx_cast64 (x : Std.U32) :
    (UScalar.cast .U64 x : Std.U64) = BitVec.ofNat 64 x.toNat :=
  rfl

private theorem gx_div {w : Nat} (a b : BitVec w) (h : 0 < b.toNat) :
    (a / b : Result (BitVec w)) = ok (BitVec.ofNat w (a.toNat / b.toNat)) := by
  show checkedDiv a b = _
  unfold checkedDiv
  have hne : ¬ b.toNat = 0 := fun e => by
    rw [e] at h
    exact Nat.lt_irrefl 0 h
  rw [if_neg hne]

private theorem gx_mul32 (a b : Std.U32) : a.toNat * b.toNat < 2 ^ 64 :=
  Nat.lt_of_le_of_lt (Nat.mul_le_mul (Nat.le_pred_of_lt a.isLt) (Nat.le_pred_of_lt b.isLt))
    (by decide)

theorem grid_track_limit_refines (base : Std.U64) (has_limit : Bool) (limit : Std.U64) :
    grid_track_limit base has_limit limit =
      ok (BitVec.ofNat 64 (Grid.limitFields base.toNat has_limit limit.toNat)) := by
  cases has_limit with
  | true => exact congrArg ok (ofNat_toNat_eq limit).symm
  | false => exact congrArg ok (ofNat_toNat_eq base).symm

theorem grid_fr_leftover_refines (space used : Std.U64) :
    grid_fr_leftover space used = ok (BitVec.ofNat 64 (Grid.leftoverOf space.toNat used.toNat)) := by
  unfold grid_fr_leftover Grid.leftoverOf
  by_cases h : used ≤ space
  · rw [if_pos h]
    exact sub_ok space used ((bv_le_iff used space).mp h)
  · rw [if_neg h]
    have hn : ¬ used.toNat ≤ space.toNat := fun e => h ((bv_le_iff used space).mpr e)
    have hle : space.toNat ≤ used.toNat := Nat.le_of_lt (Nat.lt_of_not_le hn)
    rw [Arith.sub_eq_zero_of_le space.toNat used.toNat hle]

theorem grid_fr_total_refines (flex_sum : Std.U64) :
    grid_fr_total flex_sum = ok (BitVec.ofNat 64 (Grid.frTotal flex_sum.toNat)) := by
  unfold grid_fr_total Grid.frTotal
  by_cases h : flex_sum < 1000000#64
  · have hn : flex_sum.toNat < Flex.factorOne := by
      have e := (bv_lt_iff flex_sum (1000000#64)).mp h
      rw [ofNat_lit 64 1000000 (by decide)] at e
      exact e
    rw [if_pos h, if_pos hn]
    rfl
  · have hn : ¬ flex_sum.toNat < Flex.factorOne := fun e => h ((bv_lt_iff _ _).mpr (by
      rw [ofNat_lit 64 1000000 (by decide)]
      exact e))
    rw [if_neg h, if_neg hn, ofNat_toNat_eq]

theorem grid_next_start_refines (start size gap : Std.U64)
    (h : start.toNat + size.toNat + gap.toNat < 2 ^ 64) :
    grid_next_start start size gap =
      ok (BitVec.ofNat 64 (Grid.nextStart start.toNat size.toNat gap.toNat)) := by
  have h1 : start.toNat + size.toNat < 2 ^ 64 := Nat.lt_of_le_of_lt (Nat.le_add_right _ _) h
  have e1 : (BitVec.ofNat 64 (start.toNat + size.toNat) : Std.U64).toNat =
      start.toNat + size.toNat := ofNat_lit 64 _ h1
  unfold grid_next_start Grid.nextStart
  rw [add_ok start size h1, ok_bind]
  rw [add_ok (BitVec.ofNat 64 (start.toNat + size.toNat)) gap (by rw [e1]; exact h)]
  rw [e1]


private theorem gx_ofCode_zero (v : Nat) : Grid.Breadth.ofCode 0 v = .fixed v := rfl

private theorem gx_ofCode_ne (c v : Nat) (hc : ¬ c = 0) (u : Nat) :
    Grid.Breadth.ofCode c v ≠ .fixed u := by
  unfold Grid.Breadth.ofCode
  rw [if_neg hc]
  by_cases h2 : c = 2
  · rw [if_pos h2]
    intro e
    cases e
  · rw [if_neg h2]
    by_cases h3 : c = 3
    · rw [if_pos h3]
      intro e
      cases e
    · rw [if_neg h3]
      by_cases h4 : c = 4
      · rw [if_pos h4]
        intro e
        cases e
      · rw [if_neg h4]
        intro e
        cases e

private theorem gx_base_none (x : Grid.Breadth) (hx : ∀ w, x ≠ .fixed w) :
    Grid.baseInit x = 0 := by
  cases x with
  | fixed w => exact absurd rfl (hx w)
  | auto => rfl
  | minContent => rfl
  | maxContent => rfl
  | flex _ => rfl

private theorem gx_limit_none (m x : Grid.Breadth) (hx : ∀ w, x ≠ .fixed w) :
    Grid.limitInit ⟨m, x⟩ = none := by
  cases x with
  | fixed w => exact absurd rfl (hx w)
  | auto => rfl
  | minContent => rfl
  | maxContent => rfl
  | flex _ => rfl

private theorem gx_limit_fixed (m : Grid.Breadth) (u : Nat) :
    Grid.limitInit ⟨m, .fixed u⟩ = some (Grid.maxN (Grid.baseInit m) u) := rfl

private theorem gx_init_closed (a b c d : Nat) :
    Grid.initFields a b c d = ((if a = 0 then b else 0), (if c = 0 then true else false),
      (if c = 0 then Grid.maxN (if a = 0 then b else 0) d else 0)) := by
  unfold Grid.initFields Grid.init
  by_cases ha : a = 0
  · subst ha
    by_cases hc : c = 0
    · subst hc
      rfl
    · rw [gx_ofCode_zero b, gx_limit_none (Grid.Breadth.fixed b) (Grid.Breadth.ofCode c d)
        (fun w => gx_ofCode_ne c d hc w), if_neg hc, if_neg hc]
      rfl
  · by_cases hc : c = 0
    · subst hc
      rw [gx_ofCode_zero d, gx_limit_fixed (Grid.Breadth.ofCode a b) d,
        gx_base_none (Grid.Breadth.ofCode a b) (fun w => gx_ofCode_ne a b ha w), if_neg ha]
      rfl
    · rw [gx_base_none (Grid.Breadth.ofCode a b) (fun w => gx_ofCode_ne a b ha w),
        gx_limit_none (Grid.Breadth.ofCode a b) (Grid.Breadth.ofCode c d)
          (fun w => gx_ofCode_ne c d hc w), if_neg ha, if_neg hc, if_neg hc]
      rfl


private theorem gx_toNat_of_eq {w : Nat} (x : BitVec w) (k : Nat) (hk : k < 2 ^ w)
    (e : x = BitVec.ofNat w k) : x.toNat = k := by
  rw [e, ofNat_lit w k hk]

theorem grid_track_init_refines (min_kind : Std.U8) (min_val : Std.U64) (max_kind : Std.U8)
    (max_val : Std.U64) :
    grid_track_init min_kind min_val max_kind max_val =
      ok (BitVec.ofNat 64 (Grid.initFields min_kind.toNat min_val.toNat max_kind.toNat
          max_val.toNat).1,
        (Grid.initFields min_kind.toNat min_val.toNat max_kind.toNat max_val.toNat).2.1,
        BitVec.ofNat 64 (Grid.initFields min_kind.toNat min_val.toNat max_kind.toNat
          max_val.toNat).2.2) := by
  rw [gx_init_closed]
  unfold grid_track_init
  by_cases hm : min_kind.toNat = 0 <;> by_cases hx : max_kind.toNat = 0
  · rw [if_pos (bv_eq_of min_kind (by decide) hm), if_pos hm]
    refine (ok_bind _ _).trans ?_
    dsimp only
    rw [if_pos (bv_eq_of max_kind (by decide) hx), if_pos hx, if_pos hx]
    by_cases hb : min_val ≤ max_val
    · rw [if_pos hb, Grid.maxN, if_pos ((bv_le_iff _ _).mp hb), ofNat_toNat_eq, ofNat_toNat_eq]
    · rw [if_neg hb, Grid.maxN, if_neg (fun e => hb ((bv_le_iff _ _).mpr e)), ofNat_toNat_eq]
  · rw [if_pos (bv_eq_of min_kind (by decide) hm), if_pos hm]
    refine (ok_bind _ _).trans ?_
    dsimp only
    rw [
      if_neg (fun e => hx (gx_toNat_of_eq max_kind 0 (by decide) e)), if_neg hx, if_neg hx,
      ofNat_toNat_eq]
  · rw [if_neg (fun e => hm (gx_toNat_of_eq min_kind 0 (by decide) e)), if_neg hm]
    refine (ok_bind _ _).trans ?_
    dsimp only
    rw [if_pos (bv_eq_of max_kind (by decide) hx), if_pos hx, if_pos hx,
      if_pos ((bv_le_iff (0#64) max_val).mpr (Nat.zero_le _)), Grid.maxN,
      if_pos (Nat.zero_le _), ofNat_toNat_eq]
  · rw [if_neg (fun e => hm (gx_toNat_of_eq min_kind 0 (by decide) e)), if_neg hm]
    refine (ok_bind _ _).trans ?_
    dsimp only
    rw [if_neg (fun e => hx (gx_toNat_of_eq max_kind 0 (by decide) e)), if_neg hx, if_neg hx]


private theorem gx_dec {p q : Prop} [Decidable p] [Decidable q] (h : p → q) (h' : q → p) :
    decide p = decide q := by
  by_cases hp : p
  · rw [decide_eq_true hp, decide_eq_true (h hp)]
  · rw [decide_eq_false hp, decide_eq_false (fun hq => hp (h' hq))]

private theorem gx_lt_ofNat_r {w : Nat} (x : BitVec w) (b : Nat) (hb : b < 2 ^ w) :
    (x < BitVec.ofNat w b) ↔ x.toNat < b :=
  ⟨fun h => by
      have e := (bv_lt_iff _ _).mp h
      rw [ofNat_lit w b hb] at e
      exact e,
    fun h => (bv_lt_iff _ _).mpr (by rw [ofNat_lit w b hb]; exact h)⟩

private theorem gx_lt_ofNat_l {w : Nat} (a : Nat) (ha : a < 2 ^ w) (y : BitVec w) :
    (BitVec.ofNat w a < y) ↔ a < y.toNat :=
  ⟨fun h => by
      have e := (bv_lt_iff _ _).mp h
      rw [ofNat_lit w a ha] at e
      exact e,
    fun h => (bv_lt_iff _ _).mpr (by rw [ofNat_lit w a ha]; exact h)⟩

private theorem gx_le_ofNat_l {w : Nat} (a : Nat) (ha : a < 2 ^ w) (y : BitVec w) :
    (BitVec.ofNat w a ≤ y) ↔ a ≤ y.toNat :=
  ⟨fun h => by
      have e := (bv_le_iff _ _).mp h
      rw [ofNat_lit w a ha] at e
      exact e,
    fun h => (bv_le_iff _ _).mpr (by rw [ofNat_lit w a ha]; exact h)⟩

private theorem gx_lt_ofNat {w : Nat} (a b : Nat) (ha : a < 2 ^ w) (hb : b < 2 ^ w) :
    ((BitVec.ofNat w a : BitVec w) < BitVec.ofNat w b) ↔ a < b :=
  (gx_lt_ofNat_l a ha _).trans (by
    rw [ofNat_lit w b hb])

private theorem gx_le_ofNat {w : Nat} (a b : Nat) (ha : a < 2 ^ w) (hb : b < 2 ^ w) :
    ((BitVec.ofNat w a : BitVec w) ≤ BitVec.ofNat w b) ↔ a ≤ b :=
  (gx_le_ofNat_l a ha _).trans (by
    rw [ofNat_lit w b hb])

theorem grid_fr_violates_refines (leftover total base flex : Std.U32) (frozen : Bool) :
    grid_fr_violates leftover total base flex frozen =
      ok (Grid.violatesOf leftover.toNat total.toNat base.toNat flex.toNat frozen) := by
  unfold grid_fr_violates Grid.violatesOf
  cases frozen with
  | true => rfl
  | false =>
    rw [if_neg Bool.false_ne_true]
    have hLF : leftover.toNat * flex.toNat < 2 ^ 64 := gx_mul32 leftover flex
    have hBT : base.toNat * total.toNat < 2 ^ 64 := gx_mul32 base total
    have hL : (BitVec.ofNat 64 leftover.toNat : Std.U64).toNat = leftover.toNat :=
      ofNat_lit 64 _ (Nat.lt_of_lt_of_le leftover.isLt (by decide))
    have hF : (BitVec.ofNat 64 flex.toNat : Std.U64).toNat = flex.toNat :=
      ofNat_lit 64 _ (Nat.lt_of_lt_of_le flex.isLt (by decide))
    have hB : (BitVec.ofNat 64 base.toNat : Std.U64).toNat = base.toNat :=
      ofNat_lit 64 _ (Nat.lt_of_lt_of_le base.isLt (by decide))
    have hT : (BitVec.ofNat 64 total.toNat : Std.U64).toNat = total.toNat :=
      ofNat_lit 64 _ (Nat.lt_of_lt_of_le total.isLt (by decide))
    refine (ok_bind _ _).trans ?_
    refine (ok_bind _ _).trans ?_
    rw [gx_cast64 leftover, gx_cast64 flex,
      mul_ok (BitVec.ofNat 64 leftover.toNat) (BitVec.ofNat 64 flex.toNat)
        (by rw [hL, hF]; exact hLF)]
    refine (ok_bind _ _).trans ?_
    refine (ok_bind _ _).trans ?_
    refine (ok_bind _ _).trans ?_
    rw [gx_cast64 base, gx_cast64 total,
      mul_ok (BitVec.ofNat 64 base.toNat) (BitVec.ofNat 64 total.toNat)
        (by rw [hB, hT]; exact hBT)]
    refine (ok_bind _ _).trans ?_
    rw [hL, hF, hB, hT]
    exact congrArg ok (gx_dec (fun e => (gx_lt_ofNat _ _ hLF hBT).mp e)
      (fun e => (gx_lt_ofNat _ _ hLF hBT).mpr e))


theorem grid_fr_size_refines (frozen : Bool) (base share : Std.U64) :
    grid_fr_size frozen base share =
      ok (BitVec.ofNat 64 (Grid.frSizeOf frozen base.toNat share.toNat)) := by
  cases frozen with
  | true => exact congrArg ok (ofNat_toNat_eq base).symm
  | false =>
    show (if base ≤ share then ok share else ok base) =
      ok (BitVec.ofNat 64 (if base.toNat ≤ share.toNat then share.toNat else base.toNat))
    by_cases h : base ≤ share
    · rw [if_pos h, if_pos ((bv_le_iff base share).mp h), ofNat_toNat_eq]
    · rw [if_neg h, if_neg (fun e => h ((bv_le_iff base share).mpr e)), ofNat_toNat_eq]

theorem grid_ratio_le_refines (n1 d1 n2 d2 : Std.U32) :
    grid_ratio_le n1 d1 n2 d2 = ok (Grid.ratioLe (n1.toNat, d1.toNat) (n2.toNat, d2.toNat)) := by
  unfold grid_ratio_le Grid.ratioLe
  have h1 : n1.toNat * d2.toNat < 2 ^ 64 := gx_mul32 n1 d2
  have h2 : n2.toNat * d1.toNat < 2 ^ 64 := gx_mul32 n2 d1
  have e1 : (BitVec.ofNat 64 n1.toNat : Std.U64).toNat = n1.toNat :=
    ofNat_lit 64 _ (Nat.lt_of_lt_of_le n1.isLt (by decide))
  have e2 : (BitVec.ofNat 64 d2.toNat : Std.U64).toNat = d2.toNat :=
    ofNat_lit 64 _ (Nat.lt_of_lt_of_le d2.isLt (by decide))
  have e3 : (BitVec.ofNat 64 n2.toNat : Std.U64).toNat = n2.toNat :=
    ofNat_lit 64 _ (Nat.lt_of_lt_of_le n2.isLt (by decide))
  have e4 : (BitVec.ofNat 64 d1.toNat : Std.U64).toNat = d1.toNat :=
    ofNat_lit 64 _ (Nat.lt_of_lt_of_le d1.isLt (by decide))
  refine (ok_bind _ _).trans ?_
  refine (ok_bind _ _).trans ?_
  rw [gx_cast64 n1, gx_cast64 d2, mul_ok (BitVec.ofNat 64 n1.toNat) (BitVec.ofNat 64 d2.toNat)
    (by rw [e1, e2]; exact h1)]
  refine (ok_bind _ _).trans ?_
  refine (ok_bind _ _).trans ?_
  refine (ok_bind _ _).trans ?_
  rw [gx_cast64 n2, gx_cast64 d1, mul_ok (BitVec.ofNat 64 n2.toNat) (BitVec.ofNat 64 d1.toNat)
    (by rw [e3, e4]; exact h2)]
  refine (ok_bind _ _).trans ?_
  rw [e1, e2, e3, e4]
  exact congrArg ok (gx_dec (fun e => (gx_le_ofNat _ _ h1 h2).mp e)
    (fun e => (gx_le_ofNat _ _ h1 h2).mpr e))

theorem grid_row_from_refines (r0 c0 r : Std.U32) :
    grid_row_from r0 c0 r = ok (BitVec.ofNat 32 (Grid.rowFrom r0.toNat c0.toNat r.toNat)) := by
  unfold grid_row_from Grid.rowFrom
  by_cases h : r.toNat = r0.toNat
  · rw [if_pos (BitVec.eq_of_toNat_eq h), if_pos h, ofNat_toNat_eq]
  · rw [if_neg (fun e => h (congrArg BitVec.toNat e)), if_neg h]

theorem grid_locked_start_refines (cs r c : Std.U32) (h : r.toNat + 1 < 2 ^ 32) :
    grid_locked_start cs r c =
      ok (BitVec.ofNat 32 (Grid.lockedStart cs.toNat r.toNat c.toNat)) := by
  unfold grid_locked_start Grid.lockedStart
  by_cases hc : cs < c
  · rw [if_pos hc, add_lit r h, if_pos ((bv_lt_iff _ _).mp hc)]
  · rw [if_neg hc, if_neg (fun e => hc ((bv_lt_iff _ _).mpr e)), ofNat_toNat_eq]

theorem grid_max_refines (a b : Std.U64) :
    grid_max a b = ok (BitVec.ofNat 64 (Grid.maxN a.toNat b.toNat)) := by
  unfold grid_max Grid.maxN
  by_cases h : a ≤ b
  · rw [if_pos h, if_pos ((bv_le_iff a b).mp h), ofNat_toNat_eq]
  · rw [if_neg h, if_neg (fun e => h ((bv_le_iff a b).mpr e)), ofNat_toNat_eq]

theorem grid_self_mode_refines (self_code items_code : Std.U8) :
    grid_self_mode self_code items_code =
      ok (BitVec.ofNat 8 (Grid.selfMode self_code.toNat items_code.toNat)) := by
  unfold grid_self_mode Grid.selfMode
  by_cases hs : self_code.toNat = 0
  · rw [if_pos (bv_eq_of self_code (by decide) hs), if_pos hs]
    by_cases hi : items_code.toNat = 0
    · rw [if_pos (bv_eq_of items_code (by decide) hi), if_pos hi]
    · rw [if_neg (fun e => hi (congrArg BitVec.toNat e)), if_neg hi, ofNat_toNat_eq]
  · rw [if_neg (fun e => hs (congrArg BitVec.toNat e)), if_neg hs, ofNat_toNat_eq]

theorem grid_stretches_refines (mode : Std.U8) (auto_size ratio : Bool) :
    grid_stretches mode auto_size ratio = ok (Grid.stretches mode.toNat auto_size ratio) := by
  unfold grid_stretches Grid.stretches
  cases auto_size with
  | false => rfl
  | true =>
    by_cases h2 : mode.toNat = 2
    · rw [if_pos (bv_eq_of mode (by decide) h2), decide_eq_true h2]
      rfl
    · rw [if_neg (fun e => h2 (congrArg BitVec.toNat e)), decide_eq_false h2]
      by_cases h1 : mode.toNat = 1
      · rw [if_pos (bv_eq_of mode (by decide) h1), decide_eq_true h1]
        cases ratio <;> rfl
      · rw [if_neg (fun e => h1 (congrArg BitVec.toNat e)), decide_eq_false h1]
        rfl

theorem grid_meet_refines (a n b m : Std.U32) (h1 : b.toNat + m.toNat < 2 ^ 32)
    (h2 : a.toNat + n.toNat < 2 ^ 32) :
    grid_meet a n b m = ok (Grid.meet a.toNat n.toNat b.toNat m.toNat) := by
  unfold grid_meet Grid.meet
  rw [add_ok b m h1]
  refine (ok_bind _ _).trans ?_
  by_cases hab : a.toNat < b.toNat + m.toNat
  · rw [if_pos ((gx_lt_ofNat_r a _ h1).mpr hab), add_ok a n h2]
    refine (ok_bind _ _).trans ?_
    rw [decide_eq_true hab]
    exact congrArg ok (gx_dec (fun e => (gx_lt_ofNat_r b _ h2).mp e)
      (fun e => (gx_lt_ofNat_r b _ h2).mpr e))
  · rw [if_neg (fun e => hab ((gx_lt_ofNat_r a _ h1).mp e)), decide_eq_false hab]
    rfl

theorem grid_fits_refines (c n cols : Std.U32) (h : c.toNat + n.toNat < 2 ^ 32) :
    grid_fits c n cols = ok (Grid.fitsCols c.toNat n.toNat cols.toNat) := by
  unfold grid_fits Grid.fitsCols
  rw [add_ok c n h]
  refine (ok_bind _ _).trans ?_
  exact congrArg ok (gx_dec (fun e => (gx_le_ofNat_l _ h cols).mp e)
    (fun e => (gx_le_ofNat_l _ h cols).mpr e))


private theorem gx_fr_sum (n flex d : Std.U32) : n.toNat * flex.toNat + d.toNat / 2 < 2 ^ 64 :=
  Nat.lt_of_le_of_lt (Nat.add_le_add (Nat.mul_le_mul (Nat.le_pred_of_lt n.isLt)
    (Nat.le_pred_of_lt flex.isLt)) (Nat.le_trans (div_le_self' d.toNat 2 (by decide))
    (Nat.le_pred_of_lt d.isLt))) (by decide)

private theorem gx_le_ofNat_r {w : Nat} (x : BitVec w) (b : Nat) (hb : b < 2 ^ w) :
    (x ≤ BitVec.ofNat w b) ↔ x.toNat ≤ b :=
  ⟨fun h => by
      have e := (bv_le_iff _ _).mp h
      rw [ofNat_lit w b hb] at e
      exact e,
    fun h => (bv_le_iff _ _).mpr (by rw [ofNat_lit w b hb]; exact h)⟩

private theorem gx_ofNat_eq0 {q : Nat} (hq : q < 2 ^ 64) (e : (BitVec.ofNat 64 q : Std.U64) = 0#64) :
    q = 0 := by
  have h := congrArg BitVec.toNat e
  rw [ofNat_lit 64 q hq] at h
  exact h

private theorem gx_maxN_ok (base : Std.U64) (q : Nat) (hq : q < 2 ^ 64) :
    (if base ≤ BitVec.ofNat 64 q then ok (BitVec.ofNat 64 q) else ok base) =
      ok (BitVec.ofNat 64 (Grid.maxN base.toNat q)) := by
  unfold Grid.maxN
  by_cases h : base.toNat ≤ q
  · rw [if_pos ((gx_le_ofNat_r base q hq).mpr h), if_pos h]
  · rw [if_neg (fun e => h ((gx_le_ofNat_r base q hq).mp e)), if_neg h, ofNat_toNat_eq]

theorem grid_fr_apply_refines (base : Std.U64) (n d flex : Std.U32) (hd : 0 < d.toNat) :
    grid_fr_apply base n d flex =
      ok (BitVec.ofNat 64 (Grid.frApply (n.toNat, d.toNat) base.toNat flex.toNat)) := by
  unfold grid_fr_apply Grid.frApply
  have hprod : n.toNat * flex.toNat < 2 ^ 64 :=
    Nat.lt_of_le_of_lt (Nat.le_add_right _ _) (gx_fr_sum n flex d)
  have hsum : n.toNat * flex.toNat + d.toNat / 2 < 2 ^ 64 := gx_fr_sum n flex d
  have hn : (BitVec.ofNat 64 n.toNat : Std.U64).toNat = n.toNat :=
    ofNat_lit 64 _ (Nat.lt_of_lt_of_le n.isLt (by decide))
  have hf : (BitVec.ofNat 64 flex.toNat : Std.U64).toNat = flex.toNat :=
    ofNat_lit 64 _ (Nat.lt_of_lt_of_le flex.isLt (by decide))
  have hdd : (BitVec.ofNat 64 d.toNat : Std.U64).toNat = d.toNat :=
    ofNat_lit 64 _ (Nat.lt_of_lt_of_le d.isLt (by decide))
  have hA : (BitVec.ofNat 64 (n.toNat * flex.toNat) : Std.U64).toNat = n.toNat * flex.toNat :=
    ofNat_lit 64 _ hprod
  have hB : (BitVec.ofNat 64 (d.toNat / 2) : Std.U64).toNat = d.toNat / 2 :=
    ofNat_lit 64 _ (Nat.lt_of_le_of_lt (div_le_self' d.toNat 2 (by decide))
      (Nat.lt_of_lt_of_le d.isLt (by decide)))
  have hS : (BitVec.ofNat 64 (n.toNat * flex.toNat + d.toNat / 2) : Std.U64).toNat =
      n.toNat * flex.toNat + d.toNat / 2 := ofNat_lit 64 _ hsum
  have hQ : (n.toNat * flex.toNat + d.toNat / 2) / d.toNat < 2 ^ 64 :=
    Nat.lt_of_le_of_lt (div_le_self' _ _ hd) hsum
  refine (ok_bind _ _).trans ?_
  refine (ok_bind _ _).trans ?_
  rw [gx_cast64 n, gx_cast64 flex, mul_ok (BitVec.ofNat 64 n.toNat) (BitVec.ofNat 64 flex.toNat)
    (by rw [hn, hf]; exact hprod), hn, hf]
  refine (ok_bind _ _).trans ?_
  refine (ok_bind _ _).trans ?_
  rw [gx_cast64 d, div_lit (BitVec.ofNat 64 d.toNat) (by decide) (by decide), hdd]
  refine (ok_bind _ _).trans ?_
  rw [add_ok (BitVec.ofNat 64 (n.toNat * flex.toNat)) (BitVec.ofNat 64 (d.toNat / 2))
    (by rw [hA, hB]; exact hsum), hA, hB]
  refine (ok_bind _ _).trans ?_
  refine (ok_bind _ _).trans ?_
  rw [gx_div (BitVec.ofNat 64 (n.toNat * flex.toNat + d.toNat / 2))
    (BitVec.ofNat 64 d.toNat) (by rw [hdd]; exact hd), hS, hdd]
  refine (ok_bind _ _).trans ?_
  exact gx_maxN_ok base _ hQ

theorem grid_span_size_refines (sum : Std.U64) (n : Std.U32) (gap : Std.U64)
    (h : sum.toNat + (n.toNat - 1) * gap.toNat < 2 ^ 64) :
    grid_span_size sum n gap =
      ok (BitVec.ofNat 64 (Grid.spanSizeOf sum.toNat n.toNat gap.toNat)) := by
  unfold grid_span_size Grid.spanSizeOf
  by_cases hn : n.toNat = 0
  · rw [if_pos (bv_eq_of n (by decide) hn)]
    refine (ok_bind _ _).trans ?_
    dsimp only
    have hz : (BitVec.ofNat 64 ((0#64 : Std.U64).toNat * gap.toNat) : Std.U64).toNat = 0 := by
      show (BitVec.ofNat 64 (0 * gap.toNat)).toNat = 0
      rw [Nat.zero_mul]
      rfl
    rw [mul_ok (0#64) gap (by show 0 * gap.toNat < 2 ^ 64; rw [Nat.zero_mul]; decide)]
    refine (ok_bind _ _).trans ?_
    rw [add_ok sum (BitVec.ofNat 64 ((0#64 : Std.U64).toNat * gap.toNat))
      (by rw [hz, Nat.add_zero]; exact sum.isLt), hz, hn, Nat.zero_sub, Nat.zero_mul, Nat.add_zero]
  · rw [if_neg (fun e => hn (congrArg BitVec.toNat e))]
    have hone : (BitVec.ofNat 32 1 : Std.U32).toNat = 1 := ofNat_lit 32 1 (by decide)
    have hle1 : (BitVec.ofNat 32 1 : Std.U32).toNat ≤ n.toNat := by
      rw [hone]
      exact Nat.pos_of_ne_zero hn
    have hM1 : (BitVec.ofNat 32 (n.toNat - 1) : Std.U32).toNat = n.toNat - 1 :=
      ofNat_lit 32 _ (Nat.lt_of_le_of_lt (Nat.sub_le _ _) n.isLt)
    have hP : (n.toNat - 1) * gap.toNat < 2 ^ 64 :=
      Nat.lt_of_le_of_lt (Nat.le_add_left _ _) h
    have hPb : (BitVec.ofNat 64 ((n.toNat - 1) * gap.toNat) : Std.U64).toNat =
        (n.toNat - 1) * gap.toNat := ofNat_lit 64 _ hP
    have hMb : (BitVec.ofNat 64 (n.toNat - 1) : Std.U64).toNat = n.toNat - 1 :=
      ofNat_lit 64 _ (Nat.lt_of_le_of_lt (Nat.sub_le _ _) (Nat.lt_of_lt_of_le n.isLt (by decide)))
    rw [sub_ok n (BitVec.ofNat 32 1) hle1]
    refine (ok_bind _ _).trans ?_
    refine (ok_bind _ _).trans ?_
    dsimp only
    rw [gx_cast64, hone, hM1, mul_ok (BitVec.ofNat 64 (n.toNat - 1)) gap
      (by rw [hMb]; exact hP)]
    refine (ok_bind _ _).trans ?_
    rw [hMb, add_ok sum (BitVec.ofNat 64 ((n.toNat - 1) * gap.toNat)) (by rw [hPb]; exact h), hPb]


theorem grid_auto_repeat_refines (avail gap base unit : Std.U64)
    (h : avail.toNat + gap.toNat < 2 ^ 64) :
    grid_auto_repeat avail gap base unit =
      ok (BitVec.ofNat 64 (Grid.autoRepeat avail.toNat gap.toNat base.toNat unit.toNat)) := by
  unfold grid_auto_repeat Grid.autoRepeat
  by_cases hu : unit.toNat = 0
  · rw [if_pos (bv_eq_of unit (by decide) hu), if_pos hu]
  · rw [if_neg (fun e => hu (congrArg BitVec.toNat e)), if_neg hu, add_ok avail gap h]
    refine (ok_bind _ _).trans ?_
    dsimp only
    have hA : (BitVec.ofNat 64 (avail.toNat + gap.toNat) : Std.U64).toNat =
        avail.toNat + gap.toNat := ofNat_lit 64 _ h
    have hu' : 0 < unit.toNat := Nat.pos_of_ne_zero hu
    have hq' : avail.toNat + gap.toNat - base.toNat < 2 ^ 64 :=
      Nat.lt_of_le_of_lt (Nat.sub_le _ _) h
    have hAb : (BitVec.ofNat 64 (avail.toNat + gap.toNat - base.toNat) : Std.U64).toNat =
        avail.toNat + gap.toNat - base.toNat := ofNat_lit 64 _ hq'
    have hqq : (avail.toNat + gap.toNat - base.toNat) / unit.toNat < 2 ^ 64 :=
      Nat.lt_of_le_of_lt (div_le_self' _ _ hu') hq'
    by_cases hb : base.toNat ≤ avail.toNat + gap.toNat
    · rw [if_pos ((gx_le_ofNat_r base _ h).mpr hb)]
      rw [sub_ok (BitVec.ofNat 64 (avail.toNat + gap.toNat)) base (by rw [hA]; exact hb), hA]
      refine (ok_bind _ _).trans ?_
      rw [gx_div (BitVec.ofNat 64 (avail.toNat + gap.toNat - base.toNat)) unit hu', hAb]
      refine (ok_bind _ _).trans ?_
      by_cases hq : (avail.toNat + gap.toNat - base.toNat) / unit.toNat = 0
      · rw [if_pos (congrArg (BitVec.ofNat 64) hq), if_pos hq]
      · rw [if_neg (fun e => hq (gx_ofNat_eq0 hqq e)), if_neg hq]
    · rw [if_neg (fun e => hb ((gx_le_ofNat_r base _ h).mp e))]
      refine (ok_bind _ _).trans ?_
      rw [gx_div (BitVec.ofNat 64 0) unit hu']
      refine (ok_bind _ _).trans ?_
      have hz0 : avail.toNat + gap.toNat - base.toNat = 0 :=
        Arith.sub_eq_zero_of_le _ _ (Nat.le_of_lt (Nat.lt_of_not_le hb))
      have hz1 : (BitVec.ofNat 64 0 : Std.U64).toNat / unit.toNat = 0 := by
        show 0 / unit.toNat = 0
        exact Flex.zero_div' _ hu'
      rw [hz1, if_pos rfl, hz0, Flex.zero_div' _ hu', if_pos rfl]


private theorem gx_absDiff_lt (a b : Nat) (h : a < b) : Flex.absDiff a b = b - a := by
  unfold Flex.absDiff
  rw [Arith.sub_eq_zero_of_le a b (Nat.le_of_lt h), Nat.zero_add]

private theorem gx_absDiff_ge (a b : Nat) (h : b ≤ a) : Flex.absDiff a b = a - b := by
  unfold Flex.absDiff
  rw [Arith.sub_eq_zero_of_le b a h, Nat.add_zero]

theorem grid_align_offset_refines (mode : Std.U8) (safe : Bool) (area size : Std.U64) :
    grid_align_offset mode safe area size =
      ok ((Grid.alignOffset mode.toNat safe area.toNat size.toNat).1,
        BitVec.ofNat 64 (Grid.alignOffset mode.toNat safe area.toNat size.toNat).2) := by
  unfold grid_align_offset Grid.alignOffset
  by_cases hao : area.toNat < size.toNat
  · rw [if_pos ((bv_lt_iff area size).mpr hao), sub_ok size area (Nat.le_of_lt hao)]
    refine (ok_bind _ _).trans ?_
    refine (ok_bind _ _).trans ?_
    dsimp only
    rw [decide_eq_true hao, gx_absDiff_lt _ _ hao]
    have hS : size.toNat - area.toNat < 2 ^ 64 :=
      Nat.lt_of_le_of_lt (Nat.sub_le _ _) size.isLt
    cases safe with
    | true => rfl
    | false =>
      rw [if_neg Bool.false_ne_true, if_neg (show ¬ ((false && true) = true) from by decide)]
      by_cases m4 : mode.toNat = 4
      · rw [if_pos (bv_eq_of mode (by decide) m4), if_pos m4]
      · rw [if_neg (fun e => m4 (congrArg BitVec.toNat e)), if_neg m4]
        by_cases m5 : mode.toNat = 5
        · rw [if_pos (bv_eq_of mode (by decide) m5), if_pos m5]
          refine (ok_bind _ _).trans ?_
          rw [ofNat_lit 64 _ hS]
          rfl
        · rw [if_neg (fun e => m5 (congrArg BitVec.toNat e)), if_neg m5]
  · rw [if_neg (fun e => hao ((bv_lt_iff area size).mp e)),
      sub_ok area size (Nat.le_of_not_lt hao)]
    refine (ok_bind _ _).trans ?_
    dsimp only
    refine (ok_bind _ _).trans ?_
    dsimp only
    rw [decide_eq_false hao, gx_absDiff_ge _ _ (Nat.le_of_not_lt hao)]
    have hS : area.toNat - size.toNat < 2 ^ 64 :=
      Nat.lt_of_le_of_lt (Nat.sub_le _ _) area.isLt
    cases safe with
    | true =>
      rw [if_pos (rfl : true = true), if_neg Bool.false_ne_true,
        if_neg (show ¬ ((true && false) = true) from by decide)]
      by_cases m4 : mode.toNat = 4
      · rw [if_pos (bv_eq_of mode (by decide) m4), if_pos m4]
      · rw [if_neg (fun e => m4 (congrArg BitVec.toNat e)), if_neg m4]
        by_cases m5 : mode.toNat = 5
        · rw [if_pos (bv_eq_of mode (by decide) m5), if_pos m5]
          refine (ok_bind _ _).trans ?_
          rw [ofNat_lit 64 _ hS]
          rfl
        · rw [if_neg (fun e => m5 (congrArg BitVec.toNat e)), if_neg m5]
    | false =>
      rw [if_neg Bool.false_ne_true, if_neg (show ¬ ((false && false) = true) from by decide)]
      by_cases m4 : mode.toNat = 4
      · rw [if_pos (bv_eq_of mode (by decide) m4), if_pos m4]
      · rw [if_neg (fun e => m4 (congrArg BitVec.toNat e)), if_neg m4]
        by_cases m5 : mode.toNat = 5
        · rw [if_pos (bv_eq_of mode (by decide) m5), if_pos m5]
          refine (ok_bind _ _).trans ?_
          rw [ofNat_lit 64 _ hS]
          rfl
        · rw [if_neg (fun e => m5 (congrArg BitVec.toNat e)), if_neg m5]



private theorem gx_sub1_add (o k : Nat) (hk : k ≠ 0) : o + (k - 1) = o + k - 1 := by
  cases k with
  | zero => exact absurd rfl hk
  | succ m => rfl

theorem grid_line_refines (origin lines : Std.U32) (neg : Bool) (k : Std.U32)
    (h1 : origin.toNat + lines.toNat < 2 ^ 32) (h2 : origin.toNat + k.toNat < 2 ^ 32) :
    grid_line origin lines neg k =
      ok ((Grid.lineFields origin.toNat lines.toNat neg k.toNat).1,
        BitVec.ofNat 32 (Grid.lineFields origin.toNat lines.toNat neg k.toNat).2) := by
  unfold grid_line Grid.lineFields Grid.lineIndex
  by_cases hk : k.toNat = 0
  · rw [if_pos (bv_eq_of k (by decide) hk), if_pos hk]
  · rw [if_neg (fun e => hk (congrArg BitVec.toNat e)), if_neg hk]
    cases neg with
    | true =>
      rw [if_pos (rfl : true = true), if_pos (rfl : true = true), add_ok origin lines h1]
      refine (ok_bind _ _).trans ?_
      by_cases hkl : k.toNat ≤ origin.toNat + lines.toNat
      · rw [if_pos ((gx_le_ofNat_r k _ h1).mpr hkl), if_pos hkl,
          sub_ok (BitVec.ofNat 32 (origin.toNat + lines.toNat)) k
            (by rw [ofNat_lit 32 _ h1]; exact hkl), ofNat_lit 32 _ h1]
        refine (ok_bind _ _).trans ?_
        rfl
      · rw [if_neg (fun e => hkl ((gx_le_ofNat_r k _ h1).mp e)), if_neg hkl]

    | false =>
      rw [if_neg Bool.false_ne_true, if_neg Bool.false_ne_true,
        sub_ok k (BitVec.ofNat 32 1) (by rw [ofNat_lit 32 1 (by decide)]; exact Nat.pos_of_ne_zero hk)]
      refine (ok_bind _ _).trans ?_
      rw [ofNat_lit 32 1 (by decide), add_ok origin (BitVec.ofNat 32 (k.toNat - 1))
        (by rw [ofNat_lit 32 _ (Nat.lt_of_le_of_lt (Nat.sub_le _ _) k.isLt)]
            exact Nat.lt_of_le_of_lt (Nat.add_le_add_left (Nat.sub_le _ _) _) h2)]
      refine (ok_bind _ _).trans ?_
      rw [ofNat_lit 32 _ (Nat.lt_of_le_of_lt (Nat.sub_le _ _) k.isLt),
        gx_sub1_add origin.toNat k.toNat hk]



private theorem gx_eq_of {w k : Nat} (x : BitVec w) (hk : k < 2 ^ w) (h : x.toNat = k) :
    x = BitVec.ofNat w k :=
  bv_eq_of x hk h

private theorem gx_ne_of {w k : Nat} (x : BitVec w) (hk : k < 2 ^ w) (h : ¬ x.toNat = k) :
    ¬ x = BitVec.ofNat w k :=
  fun e => h (by rw [e, ofNat_lit w k hk])

theorem grid_axis_place_refines (sk : Std.U8) (sv : Std.U32) (ek : Std.U8) (ev : Std.U32) :
    grid_axis_place sk sv ek ev =
      ok ((Grid.placeFields sk.toNat sv.toNat ek.toNat ev.toNat).1,
        BitVec.ofNat 32 (Grid.placeFields sk.toNat sv.toNat ek.toNat ev.toNat).2.1,
        BitVec.ofNat 32 (Grid.placeFields sk.toNat sv.toNat ek.toNat ev.toNat).2.2) := by
  unfold grid_axis_place Grid.placeFields Grid.Edge.ofCode Grid.axisPlace Grid.spanOf
  by_cases a1 : sk.toNat = 1
  · rw [if_pos (bv_eq_of sk (by decide) a1), if_pos a1]
    by_cases c1 : ek.toNat = 1
    · rw [if_pos (bv_eq_of ek (by decide) c1), if_pos c1]
      try dsimp only
      by_cases lt : sv.toNat < ev.toNat
      · rw [if_pos ((bv_lt_iff sv ev).mpr lt), if_pos lt, sub_ok ev sv (Nat.le_of_lt lt)]
        refine (ok_bind _ _).trans ?_
        try dsimp only
        rw [ofNat_toNat_eq]
      · rw [if_neg (fun e => lt ((bv_lt_iff sv ev).mp e)), if_neg lt]
        by_cases gt : ev.toNat < sv.toNat
        · rw [if_pos ((bv_lt_iff ev sv).mpr gt), if_pos gt, sub_ok sv ev (Nat.le_of_lt gt)]
          refine (ok_bind _ _).trans ?_
          try dsimp only
          rw [ofNat_toNat_eq]
        · rw [if_neg (fun e => gt ((bv_lt_iff ev sv).mp e)), if_neg gt]
          try dsimp only
          rw [ofNat_toNat_eq]
    · rw [if_neg (gx_ne_of _ (by decide) c1), if_neg c1]
      try dsimp only
      by_cases c2 : ek.toNat = 2
      · rw [if_pos (bv_eq_of ek (by decide) c2), if_pos c2]
        try dsimp only
        by_cases z : ev.toNat = 0
        · rw [if_pos (bv_eq_of ev (by decide) z), if_pos z]
          try dsimp only
          rw [ofNat_toNat_eq]
        · rw [if_neg (gx_ne_of _ (by decide) z), if_neg z]
          try dsimp only
          rw [ofNat_toNat_eq, ofNat_toNat_eq]
      · rw [if_neg (gx_ne_of _ (by decide) c2), if_neg c2]
        try dsimp only
        rw [ofNat_toNat_eq]
  · rw [if_neg (gx_ne_of _ (by decide) a1), if_neg a1]
    by_cases a2 : sk.toNat = 2
    · rw [if_pos (bv_eq_of sk (by decide) a2), if_pos a2]
      try dsimp only
      by_cases z : sv.toNat = 0
      · rw [if_pos (bv_eq_of sv (by decide) z)]
        refine (ok_bind _ _).trans ?_
        try dsimp only
        by_cases c1 : ek.toNat = 1
        · rw [if_pos (bv_eq_of ek (by decide) c1), if_pos c1]
          try dsimp only
          rw [if_pos z]
          by_cases h : 1 < ev.toNat
          · rw [if_pos ((bv_lt_iff (1#32) ev).mpr h), sub_ok ev (1#32) (Nat.le_of_lt h)]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            try rfl
          · rw [if_neg (fun e => h ((bv_lt_iff (1#32) ev).mp e)),
              Arith.sub_eq_zero_of_le ev.toNat 1 (Nat.le_of_not_lt h)]
            try dsimp only
            try rfl
        · rw [if_neg (gx_ne_of ek (by decide) c1), if_neg c1]
          by_cases c2 : ek.toNat = 2
          · rw [if_pos c2]
            try dsimp only
            rw [if_pos z]
            try rfl
          · rw [if_neg c2]
            try dsimp only
            rw [if_pos z]
            try rfl
      · rw [if_neg (gx_ne_of sv (by decide) z)]
        refine (ok_bind _ _).trans ?_
        try dsimp only
        by_cases c1 : ek.toNat = 1
        · rw [if_pos (bv_eq_of ek (by decide) c1), if_pos c1]
          try dsimp only
          rw [if_neg z]
          by_cases lt : sv.toNat < ev.toNat
          · rw [if_pos ((bv_lt_iff sv ev).mpr lt), sub_ok ev sv (Nat.le_of_lt lt)]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [ofNat_toNat_eq]
          · rw [if_neg (fun e => lt ((bv_lt_iff sv ev).mp e)),
              Arith.sub_eq_zero_of_le ev.toNat sv.toNat (Nat.le_of_not_lt lt)]
            try dsimp only
            rw [ofNat_toNat_eq]
        · rw [if_neg (gx_ne_of ek (by decide) c1), if_neg c1]
          by_cases c2 : ek.toNat = 2
          · rw [if_pos c2]
            try dsimp only
            rw [if_neg z]
            try dsimp only
            rw [ofNat_toNat_eq]
          · rw [if_neg c2]
            try dsimp only
            rw [if_neg z]
            try dsimp only
            rw [ofNat_toNat_eq]
    · rw [if_neg (gx_ne_of _ (by decide) a2), if_neg a2]
      try dsimp only
      by_cases c1 : ek.toNat = 1
      · rw [if_pos (bv_eq_of ek (by decide) c1), if_pos c1]
        try dsimp only
        by_cases hpos : 0 < ev.toNat
        · rw [if_pos ((bv_lt_iff (0#32) ev).mpr hpos), sub_ok ev (1#32) (by exact hpos)]
          refine (ok_bind _ _).trans ?_
          try dsimp only
          try rfl
        · rw [if_neg (fun e => hpos ((bv_lt_iff (0#32) ev).mp e)),
            Arith.sub_eq_zero_of_le ev.toNat 1 (Nat.le_trans (Nat.le_of_not_lt hpos) (by decide))]
          try dsimp only
          try rfl
      · rw [if_neg (gx_ne_of _ (by decide) c1), if_neg c1]
        try dsimp only
        by_cases c2 : ek.toNat = 2
        · rw [if_pos (bv_eq_of ek (by decide) c2), if_pos c2]
          try dsimp only
          by_cases z : ev.toNat = 0
          · rw [if_pos (bv_eq_of ev (by decide) z), if_pos z]
            try dsimp only
            try rfl
          · rw [if_neg (gx_ne_of _ (by decide) z), if_neg z]
            try dsimp only
            rw [ofNat_toNat_eq]
        · rw [if_neg (gx_ne_of _ (by decide) c2), if_neg c2]
          try dsimp only
          try rfl


theorem grid_axis_deficit_refines (sk : Std.U8) (sv : Std.U32) (ek : Std.U8) (ev : Std.U32) :
    grid_axis_deficit sk sv ek ev =
      ok (BitVec.ofNat 32 (Grid.deficitFields sk.toNat sv.toNat ek.toNat ev.toNat)) := by
  unfold grid_axis_deficit Grid.deficitFields Grid.Edge.ofCode Grid.axisDeficit Grid.spanOf
  by_cases a1 : sk.toNat = 1
  · rw [if_pos (bv_eq_of sk (by decide) a1), if_pos a1]
    try dsimp only
    try rfl
  · rw [if_neg (gx_ne_of sk (by decide) a1), if_neg a1]
    by_cases a2 : sk.toNat = 2
    · rw [if_pos (bv_eq_of sk (by decide) a2), if_pos a2]
      try dsimp only
      by_cases c1 : ek.toNat = 1
      · rw [if_pos (bv_eq_of ek (by decide) c1), if_pos c1]
        try dsimp only
        by_cases z : sv.toNat = 0
        · rw [if_pos (bv_eq_of sv (by decide) z)]
          refine (ok_bind _ _).trans ?_
          try dsimp only
          rw [if_pos z]
          by_cases h : ev.toNat < 1
          · rw [if_pos ((bv_lt_iff ev (1#32)).mpr h), sub_ok (1#32) ev (Nat.le_of_lt h)]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            try rfl
          · rw [if_neg (fun e => h ((bv_lt_iff ev (1#32)).mp e)),
              Arith.sub_eq_zero_of_le 1 ev.toNat (Nat.le_of_not_lt h)]
            try rfl
        · rw [if_neg (gx_ne_of sv (by decide) z)]
          refine (ok_bind _ _).trans ?_
          try dsimp only
          rw [if_neg z]
          by_cases lt : ev.toNat < sv.toNat
          · rw [if_pos ((bv_lt_iff ev sv).mpr lt), sub_ok sv ev (Nat.le_of_lt lt)]
            try dsimp only
            try rfl
          · rw [if_neg (fun e => lt ((bv_lt_iff ev sv).mp e)),
              Arith.sub_eq_zero_of_le sv.toNat ev.toNat (Nat.le_of_not_lt lt)]
            try rfl
      · rw [if_neg (gx_ne_of ek (by decide) c1), if_neg c1]
        try dsimp only
        by_cases c2 : ek.toNat = 2
        · rw [if_pos c2]
          try dsimp only
          try rfl
        · rw [if_neg c2]
          try dsimp only
          try rfl
    · rw [if_neg (gx_ne_of sk (by decide) a2), if_neg a2]
      try dsimp only
      by_cases c1 : ek.toNat = 1
      · rw [if_pos (bv_eq_of ek (by decide) c1), if_pos c1]
        try dsimp only
        by_cases z : ev.toNat = 0
        · rw [if_pos (bv_eq_of ev (by decide) z), z]
          try rfl
        · rw [if_neg (gx_ne_of ev (by decide) z),
            Arith.sub_eq_zero_of_le 1 ev.toNat (Nat.pos_of_ne_zero z)]
          try rfl
      · rw [if_neg (gx_ne_of ek (by decide) c1), if_neg c1]
        try dsimp only
        by_cases c2 : ek.toNat = 2
        · rw [if_pos c2]
          try dsimp only
          try rfl
        · rw [if_neg c2]
          try dsimp only
          try rfl



private theorem gx_base_fixed (k : Nat) (h : k = 0) (m : Grid.Breadth) (base : Nat)
    (c : Grid.Contrib) : Grid.baseAfter ⟨Grid.Breadth.ofCode k 0, m⟩ base c = base := by
  subst h
  rfl

private theorem gx_base_minC (k : Nat) (h : k = 2) (m : Grid.Breadth) (base : Nat)
    (c : Grid.Contrib) :
    Grid.baseAfter ⟨Grid.Breadth.ofCode k 0, m⟩ base c = Grid.maxN base c.minC := by
  subst h
  rfl

private theorem gx_base_maxC (k : Nat) (h : k = 3) (m : Grid.Breadth) (base : Nat)
    (c : Grid.Contrib) :
    Grid.baseAfter ⟨Grid.Breadth.ofCode k 0, m⟩ base c = Grid.maxN base c.maxC := by
  subst h
  rfl

private theorem gx_base_else (k : Nat) (h0 : ¬ k = 0) (h2 : ¬ k = 2) (h3 : ¬ k = 3) (m : Grid.Breadth)
    (base : Nat) (c : Grid.Contrib) :
    Grid.baseAfter ⟨Grid.Breadth.ofCode k 0, m⟩ base c = Grid.maxN base c.minimum := by
  unfold Grid.Breadth.ofCode
  rw [if_neg h0, if_neg h2, if_neg h3]
  by_cases h4 : k = 4
  · rw [if_pos h4]
    rfl
  · rw [if_neg h4]
    rfl

private theorem gx_limit_unch (k : Nat) (h : k = 0 ∨ k = 4) (m : Grid.Breadth) (l : Option Nat)
    (c : Grid.Contrib) : Grid.limitAfter ⟨m, Grid.Breadth.ofCode k 0⟩ l c = l := by
  rcases h with h | h
  · subst h
    rfl
  · subst h
    rfl

private theorem gx_limit_minC (k : Nat) (h : k = 2) (m : Grid.Breadth) (l : Option Nat)
    (c : Grid.Contrib) :
    Grid.limitAfter ⟨m, Grid.Breadth.ofCode k 0⟩ l c = Grid.raiseLimit l c.minC := by
  subst h
  rfl

private theorem gx_limit_else (k : Nat) (h0 : ¬ k = 0) (h4 : ¬ k = 4) (h2 : ¬ k = 2) (m : Grid.Breadth)
    (l : Option Nat) (c : Grid.Contrib) :
    Grid.limitAfter ⟨m, Grid.Breadth.ofCode k 0⟩ l c = Grid.raiseLimit l c.maxC := by
  unfold Grid.Breadth.ofCode
  rw [if_neg h0, if_neg h2]
  by_cases h3 : k = 3
  · rw [if_pos h3]
    rfl
  · rw [if_neg h3, if_neg h4]
    rfl


private theorem gx_contrib_closed (mk xk base : Nat) (has : Bool) (l mn mc mx : Nat) :
    Grid.contributeFields mk xk base has l mn mc mx =
      (if (if xk = 0 ∨ xk = 4 then has else true) = true then
        ((if mk = 0 then base else if mk = 2 then Grid.maxN base mc else if mk = 3 then
          Grid.maxN base mx else Grid.maxN base mn),
          true,
          Grid.maxN ((if mk = 0 then base else if mk = 2 then Grid.maxN base mc else if mk = 3 then
            Grid.maxN base mx else Grid.maxN base mn))
            (if xk = 0 ∨ xk = 4 then l else if has = true then
              Grid.maxN l (if xk = 2 then mc else mx) else (if xk = 2 then mc else mx)))
      else
        ((if mk = 0 then base else if mk = 2 then Grid.maxN base mc else if mk = 3 then
          Grid.maxN base mx else Grid.maxN base mn), false, 0)) := by
  unfold Grid.contributeFields Grid.contribute Grid.Sizes.ofFields Grid.Sizes.fields
  by_cases hm0 : mk = 0
  · rw [gx_base_fixed mk hm0, if_pos hm0]
    by_cases hx : xk = 0 ∨ xk = 4
    · rw [gx_limit_unch xk hx, if_pos hx, if_pos hx]
      cases has <;> rfl
    · have h0 : ¬ xk = 0 := fun h => hx (Or.inl h)
      have h4 : ¬ xk = 4 := fun h => hx (Or.inr h)
      by_cases hx2 : xk = 2
      · rw [gx_limit_minC xk hx2, if_neg hx, if_neg hx, if_pos hx2]
        cases has <;> rfl
      · rw [gx_limit_else xk h0 h4 hx2, if_neg hx, if_neg hx, if_neg hx2]
        cases has <;> rfl
  · by_cases hm2 : mk = 2
    · rw [gx_base_minC mk hm2, if_neg hm0, if_pos hm2]
      by_cases hx : xk = 0 ∨ xk = 4
      · rw [gx_limit_unch xk hx, if_pos hx, if_pos hx]
        cases has <;> rfl
      · have h0 : ¬ xk = 0 := fun h => hx (Or.inl h)
        have h4 : ¬ xk = 4 := fun h => hx (Or.inr h)
        by_cases hx2 : xk = 2
        · rw [gx_limit_minC xk hx2, if_neg hx, if_neg hx, if_pos hx2]
          cases has <;> rfl
        · rw [gx_limit_else xk h0 h4 hx2, if_neg hx, if_neg hx, if_neg hx2]
          cases has <;> rfl
    · by_cases hm3 : mk = 3
      · rw [gx_base_maxC mk hm3, if_neg hm0, if_neg hm2, if_pos hm3]
        by_cases hx : xk = 0 ∨ xk = 4
        · rw [gx_limit_unch xk hx, if_pos hx, if_pos hx]
          cases has <;> rfl
        · have h0 : ¬ xk = 0 := fun h => hx (Or.inl h)
          have h4 : ¬ xk = 4 := fun h => hx (Or.inr h)
          by_cases hx2 : xk = 2
          · rw [gx_limit_minC xk hx2, if_neg hx, if_neg hx, if_pos hx2]
            cases has <;> rfl
          · rw [gx_limit_else xk h0 h4 hx2, if_neg hx, if_neg hx, if_neg hx2]
            cases has <;> rfl
      · rw [gx_base_else mk hm0 hm2 hm3, if_neg hm0, if_neg hm2, if_neg hm3]
        by_cases hx : xk = 0 ∨ xk = 4
        · rw [gx_limit_unch xk hx, if_pos hx, if_pos hx]
          cases has <;> rfl
        · have h0 : ¬ xk = 0 := fun h => hx (Or.inl h)
          have h4 : ¬ xk = 4 := fun h => hx (Or.inr h)
          by_cases hx2 : xk = 2
          · rw [gx_limit_minC xk hx2, if_neg hx, if_neg hx, if_pos hx2]
            cases has <;> rfl
          · rw [gx_limit_else xk h0 h4 hx2, if_neg hx, if_neg hx, if_neg hx2]
            cases has <;> rfl

private theorem gx_maxN_lt' (a b : Std.U64) : Grid.maxN a.toNat b.toNat < 2 ^ 64 := by
  unfold Grid.maxN
  by_cases h : a.toNat ≤ b.toNat
  · rw [if_pos h]
    exact b.isLt
  · rw [if_neg h]
    exact a.isLt

private theorem gx_maxN_ofNat (a b : Std.U64) :
    (BitVec.ofNat 64 (Grid.maxN a.toNat b.toNat)).toNat = Grid.maxN a.toNat b.toNat :=
  ofNat_lit 64 _ (gx_maxN_lt' a b)


set_option maxHeartbeats 4000000 in
theorem grid_track_contribute_refines (min_kind max_kind : Std.U8) (base : Std.U64)
    (has_limit : Bool) (limit minimum min_c max_c : Std.U64) :
    grid_track_contribute min_kind max_kind base has_limit limit minimum min_c max_c =
      ok (BitVec.ofNat 64 (Grid.contributeFields min_kind.toNat max_kind.toNat base.toNat
          has_limit limit.toNat minimum.toNat min_c.toNat max_c.toNat).1,
        (Grid.contributeFields min_kind.toNat max_kind.toNat base.toNat has_limit limit.toNat
          minimum.toNat min_c.toNat max_c.toNat).2.1,
        BitVec.ofNat 64 (Grid.contributeFields min_kind.toNat max_kind.toNat base.toNat
          has_limit limit.toNat minimum.toNat min_c.toNat max_c.toNat).2.2) := by
  rw [gx_contrib_closed]
  unfold grid_track_contribute
  by_cases hm0 : min_kind.toNat = 0
  · by_cases hx0 : max_kind.toNat = 0
    · by_cases hh : has_limit = true
      · rw [if_pos (bv_eq_of min_kind (by decide) hm0)]
        refine (ok_bind _ _).trans ?_
        try dsimp only
        rw [if_pos hm0]
        rw [if_pos (bv_eq_of max_kind (by decide) hx0)]
        refine (ok_bind _ _).trans ?_
        try dsimp only
        rw [if_pos (Or.inl hx0), if_pos (Or.inl hx0)]
        rw [if_pos hh]
        rw [grid_max_refines]
        refine (ok_bind _ _).trans ?_
        try dsimp only
        rw [if_pos hh]
        try rw [gx_maxN_ofNat]
        try rw [gx_maxN_ofNat]
        try rw [ofNat_toNat_eq]
        try rw [ofNat_toNat_eq]
        try rw [ofNat_toNat_eq]
        try rfl
      · rw [if_pos (bv_eq_of min_kind (by decide) hm0)]
        refine (ok_bind _ _).trans ?_
        try dsimp only
        rw [if_pos hm0]
        rw [if_pos (bv_eq_of max_kind (by decide) hx0)]
        refine (ok_bind _ _).trans ?_
        try dsimp only
        rw [if_pos (Or.inl hx0), if_pos (Or.inl hx0)]
        rw [if_neg hh]
        rw [if_neg hh]
        try rw [gx_maxN_ofNat]
        try rw [gx_maxN_ofNat]
        try rw [ofNat_toNat_eq]
        try rw [ofNat_toNat_eq]
        try rw [ofNat_toNat_eq]
        try rfl
    · by_cases hx4 : max_kind.toNat = 4
      · by_cases hh : has_limit = true
        · rw [if_pos (bv_eq_of min_kind (by decide) hm0)]
          refine (ok_bind _ _).trans ?_
          try dsimp only
          rw [if_pos hm0]
          rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_pos (bv_eq_of max_kind (by decide) hx4)]
          refine (ok_bind _ _).trans ?_
          try dsimp only
          rw [if_pos (Or.inr hx4), if_pos (Or.inr hx4)]
          rw [if_pos hh]
          rw [grid_max_refines]
          refine (ok_bind _ _).trans ?_
          try dsimp only
          rw [if_pos hh]
          try rw [gx_maxN_ofNat]
          try rw [gx_maxN_ofNat]
          try rw [ofNat_toNat_eq]
          try rw [ofNat_toNat_eq]
          try rw [ofNat_toNat_eq]
          try rfl
        · rw [if_pos (bv_eq_of min_kind (by decide) hm0)]
          refine (ok_bind _ _).trans ?_
          try dsimp only
          rw [if_pos hm0]
          rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_pos (bv_eq_of max_kind (by decide) hx4)]
          refine (ok_bind _ _).trans ?_
          try dsimp only
          rw [if_pos (Or.inr hx4), if_pos (Or.inr hx4)]
          rw [if_neg hh]
          rw [if_neg hh]
          try rw [gx_maxN_ofNat]
          try rw [gx_maxN_ofNat]
          try rw [ofNat_toNat_eq]
          try rw [ofNat_toNat_eq]
          try rw [ofNat_toNat_eq]
          try rfl
      · by_cases hx2 : max_kind.toNat = 2
        · by_cases hh : has_limit = true
          · have hxq : ¬ (max_kind.toNat = 0 ∨ max_kind.toNat = 4) := fun h => h.elim hx0 hx4
            rw [if_pos (bv_eq_of min_kind (by decide) hm0)]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_pos hm0]
            rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_neg (gx_ne_of max_kind (by decide) hx4), if_pos (bv_eq_of max_kind (by decide) hx2)]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_neg hxq, if_neg hxq, if_pos hx2]
            rw [if_pos hh]
            rw [grid_max_refines]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_pos (rfl : true = true)]
            rw [grid_max_refines]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_pos hh]
            rw [if_pos (rfl : true = true)]
            try rw [gx_maxN_ofNat]
            try rw [gx_maxN_ofNat]
            try rw [ofNat_toNat_eq]
            try rw [ofNat_toNat_eq]
            try rw [ofNat_toNat_eq]
            try rfl
          · have hxq : ¬ (max_kind.toNat = 0 ∨ max_kind.toNat = 4) := fun h => h.elim hx0 hx4
            rw [if_pos (bv_eq_of min_kind (by decide) hm0)]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_pos hm0]
            rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_neg (gx_ne_of max_kind (by decide) hx4), if_pos (bv_eq_of max_kind (by decide) hx2)]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_neg hxq, if_neg hxq, if_pos hx2]
            rw [if_neg hh]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_pos (rfl : true = true)]
            rw [grid_max_refines]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_neg hh]
            rw [if_pos (rfl : true = true)]
            try rw [gx_maxN_ofNat]
            try rw [gx_maxN_ofNat]
            try rw [ofNat_toNat_eq]
            try rw [ofNat_toNat_eq]
            try rw [ofNat_toNat_eq]
            try rfl
        · by_cases hh : has_limit = true
          · have hxq : ¬ (max_kind.toNat = 0 ∨ max_kind.toNat = 4) := fun h => h.elim hx0 hx4
            rw [if_pos (bv_eq_of min_kind (by decide) hm0)]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_pos hm0]
            rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_neg (gx_ne_of max_kind (by decide) hx4), if_neg (gx_ne_of max_kind (by decide) hx2)]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_neg hxq, if_neg hxq, if_neg hx2]
            rw [if_pos hh]
            rw [grid_max_refines]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_pos (rfl : true = true)]
            rw [grid_max_refines]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_pos hh]
            rw [if_pos (rfl : true = true)]
            try rw [gx_maxN_ofNat]
            try rw [gx_maxN_ofNat]
            try rw [ofNat_toNat_eq]
            try rw [ofNat_toNat_eq]
            try rw [ofNat_toNat_eq]
            try rfl
          · have hxq : ¬ (max_kind.toNat = 0 ∨ max_kind.toNat = 4) := fun h => h.elim hx0 hx4
            rw [if_pos (bv_eq_of min_kind (by decide) hm0)]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_pos hm0]
            rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_neg (gx_ne_of max_kind (by decide) hx4), if_neg (gx_ne_of max_kind (by decide) hx2)]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_neg hxq, if_neg hxq, if_neg hx2]
            rw [if_neg hh]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_pos (rfl : true = true)]
            rw [grid_max_refines]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_neg hh]
            rw [if_pos (rfl : true = true)]
            try rw [gx_maxN_ofNat]
            try rw [gx_maxN_ofNat]
            try rw [ofNat_toNat_eq]
            try rw [ofNat_toNat_eq]
            try rw [ofNat_toNat_eq]
            try rfl
  · by_cases hm2 : min_kind.toNat = 2
    · by_cases hx0 : max_kind.toNat = 0
      · by_cases hh : has_limit = true
        · rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_pos (bv_eq_of min_kind (by decide) hm2)]
          rw [grid_max_refines base min_c]
          refine (ok_bind _ _).trans ?_
          try dsimp only
          rw [if_neg hm0, if_pos hm2]
          rw [if_pos (bv_eq_of max_kind (by decide) hx0)]
          refine (ok_bind _ _).trans ?_
          try dsimp only
          rw [if_pos (Or.inl hx0), if_pos (Or.inl hx0)]
          rw [if_pos hh]
          rw [grid_max_refines]
          refine (ok_bind _ _).trans ?_
          try dsimp only
          rw [if_pos hh]
          try rw [gx_maxN_ofNat]
          try rw [gx_maxN_ofNat]
          try rw [ofNat_toNat_eq]
          try rw [ofNat_toNat_eq]
          try rw [ofNat_toNat_eq]
          try rfl
        · rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_pos (bv_eq_of min_kind (by decide) hm2)]
          rw [grid_max_refines base min_c]
          refine (ok_bind _ _).trans ?_
          try dsimp only
          rw [if_neg hm0, if_pos hm2]
          rw [if_pos (bv_eq_of max_kind (by decide) hx0)]
          refine (ok_bind _ _).trans ?_
          try dsimp only
          rw [if_pos (Or.inl hx0), if_pos (Or.inl hx0)]
          rw [if_neg hh]
          rw [if_neg hh]
          try rw [gx_maxN_ofNat]
          try rw [gx_maxN_ofNat]
          try rw [ofNat_toNat_eq]
          try rw [ofNat_toNat_eq]
          try rw [ofNat_toNat_eq]
          try rfl
      · by_cases hx4 : max_kind.toNat = 4
        · by_cases hh : has_limit = true
          · rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_pos (bv_eq_of min_kind (by decide) hm2)]
            rw [grid_max_refines base min_c]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_neg hm0, if_pos hm2]
            rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_pos (bv_eq_of max_kind (by decide) hx4)]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_pos (Or.inr hx4), if_pos (Or.inr hx4)]
            rw [if_pos hh]
            rw [grid_max_refines]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_pos hh]
            try rw [gx_maxN_ofNat]
            try rw [gx_maxN_ofNat]
            try rw [ofNat_toNat_eq]
            try rw [ofNat_toNat_eq]
            try rw [ofNat_toNat_eq]
            try rfl
          · rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_pos (bv_eq_of min_kind (by decide) hm2)]
            rw [grid_max_refines base min_c]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_neg hm0, if_pos hm2]
            rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_pos (bv_eq_of max_kind (by decide) hx4)]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_pos (Or.inr hx4), if_pos (Or.inr hx4)]
            rw [if_neg hh]
            rw [if_neg hh]
            try rw [gx_maxN_ofNat]
            try rw [gx_maxN_ofNat]
            try rw [ofNat_toNat_eq]
            try rw [ofNat_toNat_eq]
            try rw [ofNat_toNat_eq]
            try rfl
        · by_cases hx2 : max_kind.toNat = 2
          · by_cases hh : has_limit = true
            · have hxq : ¬ (max_kind.toNat = 0 ∨ max_kind.toNat = 4) := fun h => h.elim hx0 hx4
              rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_pos (bv_eq_of min_kind (by decide) hm2)]
              rw [grid_max_refines base min_c]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_neg hm0, if_pos hm2]
              rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_neg (gx_ne_of max_kind (by decide) hx4), if_pos (bv_eq_of max_kind (by decide) hx2)]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_neg hxq, if_neg hxq, if_pos hx2]
              rw [if_pos hh]
              rw [grid_max_refines]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_pos (rfl : true = true)]
              rw [grid_max_refines]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_pos hh]
              rw [if_pos (rfl : true = true)]
              try rw [gx_maxN_ofNat]
              try rw [gx_maxN_ofNat]
              try rw [ofNat_toNat_eq]
              try rw [ofNat_toNat_eq]
              try rw [ofNat_toNat_eq]
              try rfl
            · have hxq : ¬ (max_kind.toNat = 0 ∨ max_kind.toNat = 4) := fun h => h.elim hx0 hx4
              rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_pos (bv_eq_of min_kind (by decide) hm2)]
              rw [grid_max_refines base min_c]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_neg hm0, if_pos hm2]
              rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_neg (gx_ne_of max_kind (by decide) hx4), if_pos (bv_eq_of max_kind (by decide) hx2)]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_neg hxq, if_neg hxq, if_pos hx2]
              rw [if_neg hh]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_pos (rfl : true = true)]
              rw [grid_max_refines]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_neg hh]
              rw [if_pos (rfl : true = true)]
              try rw [gx_maxN_ofNat]
              try rw [gx_maxN_ofNat]
              try rw [ofNat_toNat_eq]
              try rw [ofNat_toNat_eq]
              try rw [ofNat_toNat_eq]
              try rfl
          · by_cases hh : has_limit = true
            · have hxq : ¬ (max_kind.toNat = 0 ∨ max_kind.toNat = 4) := fun h => h.elim hx0 hx4
              rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_pos (bv_eq_of min_kind (by decide) hm2)]
              rw [grid_max_refines base min_c]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_neg hm0, if_pos hm2]
              rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_neg (gx_ne_of max_kind (by decide) hx4), if_neg (gx_ne_of max_kind (by decide) hx2)]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_neg hxq, if_neg hxq, if_neg hx2]
              rw [if_pos hh]
              rw [grid_max_refines]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_pos (rfl : true = true)]
              rw [grid_max_refines]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_pos hh]
              rw [if_pos (rfl : true = true)]
              try rw [gx_maxN_ofNat]
              try rw [gx_maxN_ofNat]
              try rw [ofNat_toNat_eq]
              try rw [ofNat_toNat_eq]
              try rw [ofNat_toNat_eq]
              try rfl
            · have hxq : ¬ (max_kind.toNat = 0 ∨ max_kind.toNat = 4) := fun h => h.elim hx0 hx4
              rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_pos (bv_eq_of min_kind (by decide) hm2)]
              rw [grid_max_refines base min_c]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_neg hm0, if_pos hm2]
              rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_neg (gx_ne_of max_kind (by decide) hx4), if_neg (gx_ne_of max_kind (by decide) hx2)]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_neg hxq, if_neg hxq, if_neg hx2]
              rw [if_neg hh]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_pos (rfl : true = true)]
              rw [grid_max_refines]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_neg hh]
              rw [if_pos (rfl : true = true)]
              try rw [gx_maxN_ofNat]
              try rw [gx_maxN_ofNat]
              try rw [ofNat_toNat_eq]
              try rw [ofNat_toNat_eq]
              try rw [ofNat_toNat_eq]
              try rfl
    · by_cases hm3 : min_kind.toNat = 3
      · by_cases hx0 : max_kind.toNat = 0
        · by_cases hh : has_limit = true
          · rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_neg (gx_ne_of min_kind (by decide) hm2), if_pos (bv_eq_of min_kind (by decide) hm3)]
            rw [grid_max_refines base max_c]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_neg hm0, if_neg hm2, if_pos hm3]
            rw [if_pos (bv_eq_of max_kind (by decide) hx0)]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_pos (Or.inl hx0), if_pos (Or.inl hx0)]
            rw [if_pos hh]
            rw [grid_max_refines]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_pos hh]
            try rw [gx_maxN_ofNat]
            try rw [gx_maxN_ofNat]
            try rw [ofNat_toNat_eq]
            try rw [ofNat_toNat_eq]
            try rw [ofNat_toNat_eq]
            try rfl
          · rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_neg (gx_ne_of min_kind (by decide) hm2), if_pos (bv_eq_of min_kind (by decide) hm3)]
            rw [grid_max_refines base max_c]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_neg hm0, if_neg hm2, if_pos hm3]
            rw [if_pos (bv_eq_of max_kind (by decide) hx0)]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_pos (Or.inl hx0), if_pos (Or.inl hx0)]
            rw [if_neg hh]
            rw [if_neg hh]
            try rw [gx_maxN_ofNat]
            try rw [gx_maxN_ofNat]
            try rw [ofNat_toNat_eq]
            try rw [ofNat_toNat_eq]
            try rw [ofNat_toNat_eq]
            try rfl
        · by_cases hx4 : max_kind.toNat = 4
          · by_cases hh : has_limit = true
            · rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_neg (gx_ne_of min_kind (by decide) hm2), if_pos (bv_eq_of min_kind (by decide) hm3)]
              rw [grid_max_refines base max_c]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_neg hm0, if_neg hm2, if_pos hm3]
              rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_pos (bv_eq_of max_kind (by decide) hx4)]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_pos (Or.inr hx4), if_pos (Or.inr hx4)]
              rw [if_pos hh]
              rw [grid_max_refines]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_pos hh]
              try rw [gx_maxN_ofNat]
              try rw [gx_maxN_ofNat]
              try rw [ofNat_toNat_eq]
              try rw [ofNat_toNat_eq]
              try rw [ofNat_toNat_eq]
              try rfl
            · rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_neg (gx_ne_of min_kind (by decide) hm2), if_pos (bv_eq_of min_kind (by decide) hm3)]
              rw [grid_max_refines base max_c]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_neg hm0, if_neg hm2, if_pos hm3]
              rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_pos (bv_eq_of max_kind (by decide) hx4)]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_pos (Or.inr hx4), if_pos (Or.inr hx4)]
              rw [if_neg hh]
              rw [if_neg hh]
              try rw [gx_maxN_ofNat]
              try rw [gx_maxN_ofNat]
              try rw [ofNat_toNat_eq]
              try rw [ofNat_toNat_eq]
              try rw [ofNat_toNat_eq]
              try rfl
          · by_cases hx2 : max_kind.toNat = 2
            · by_cases hh : has_limit = true
              · have hxq : ¬ (max_kind.toNat = 0 ∨ max_kind.toNat = 4) := fun h => h.elim hx0 hx4
                rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_neg (gx_ne_of min_kind (by decide) hm2), if_pos (bv_eq_of min_kind (by decide) hm3)]
                rw [grid_max_refines base max_c]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_neg hm0, if_neg hm2, if_pos hm3]
                rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_neg (gx_ne_of max_kind (by decide) hx4), if_pos (bv_eq_of max_kind (by decide) hx2)]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_neg hxq, if_neg hxq, if_pos hx2]
                rw [if_pos hh]
                rw [grid_max_refines]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_pos (rfl : true = true)]
                rw [grid_max_refines]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_pos hh]
                rw [if_pos (rfl : true = true)]
                try rw [gx_maxN_ofNat]
                try rw [gx_maxN_ofNat]
                try rw [ofNat_toNat_eq]
                try rw [ofNat_toNat_eq]
                try rw [ofNat_toNat_eq]
                try rfl
              · have hxq : ¬ (max_kind.toNat = 0 ∨ max_kind.toNat = 4) := fun h => h.elim hx0 hx4
                rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_neg (gx_ne_of min_kind (by decide) hm2), if_pos (bv_eq_of min_kind (by decide) hm3)]
                rw [grid_max_refines base max_c]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_neg hm0, if_neg hm2, if_pos hm3]
                rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_neg (gx_ne_of max_kind (by decide) hx4), if_pos (bv_eq_of max_kind (by decide) hx2)]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_neg hxq, if_neg hxq, if_pos hx2]
                rw [if_neg hh]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_pos (rfl : true = true)]
                rw [grid_max_refines]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_neg hh]
                rw [if_pos (rfl : true = true)]
                try rw [gx_maxN_ofNat]
                try rw [gx_maxN_ofNat]
                try rw [ofNat_toNat_eq]
                try rw [ofNat_toNat_eq]
                try rw [ofNat_toNat_eq]
                try rfl
            · by_cases hh : has_limit = true
              · have hxq : ¬ (max_kind.toNat = 0 ∨ max_kind.toNat = 4) := fun h => h.elim hx0 hx4
                rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_neg (gx_ne_of min_kind (by decide) hm2), if_pos (bv_eq_of min_kind (by decide) hm3)]
                rw [grid_max_refines base max_c]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_neg hm0, if_neg hm2, if_pos hm3]
                rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_neg (gx_ne_of max_kind (by decide) hx4), if_neg (gx_ne_of max_kind (by decide) hx2)]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_neg hxq, if_neg hxq, if_neg hx2]
                rw [if_pos hh]
                rw [grid_max_refines]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_pos (rfl : true = true)]
                rw [grid_max_refines]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_pos hh]
                rw [if_pos (rfl : true = true)]
                try rw [gx_maxN_ofNat]
                try rw [gx_maxN_ofNat]
                try rw [ofNat_toNat_eq]
                try rw [ofNat_toNat_eq]
                try rw [ofNat_toNat_eq]
                try rfl
              · have hxq : ¬ (max_kind.toNat = 0 ∨ max_kind.toNat = 4) := fun h => h.elim hx0 hx4
                rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_neg (gx_ne_of min_kind (by decide) hm2), if_pos (bv_eq_of min_kind (by decide) hm3)]
                rw [grid_max_refines base max_c]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_neg hm0, if_neg hm2, if_pos hm3]
                rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_neg (gx_ne_of max_kind (by decide) hx4), if_neg (gx_ne_of max_kind (by decide) hx2)]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_neg hxq, if_neg hxq, if_neg hx2]
                rw [if_neg hh]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_pos (rfl : true = true)]
                rw [grid_max_refines]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_neg hh]
                rw [if_pos (rfl : true = true)]
                try rw [gx_maxN_ofNat]
                try rw [gx_maxN_ofNat]
                try rw [ofNat_toNat_eq]
                try rw [ofNat_toNat_eq]
                try rw [ofNat_toNat_eq]
                try rfl
      · by_cases hx0 : max_kind.toNat = 0
        · by_cases hh : has_limit = true
          · rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_neg (gx_ne_of min_kind (by decide) hm2), if_neg (gx_ne_of min_kind (by decide) hm3)]
            rw [grid_max_refines base minimum]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_neg hm0, if_neg hm2, if_neg hm3]
            rw [if_pos (bv_eq_of max_kind (by decide) hx0)]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_pos (Or.inl hx0), if_pos (Or.inl hx0)]
            rw [if_pos hh]
            rw [grid_max_refines]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_pos hh]
            try rw [gx_maxN_ofNat]
            try rw [gx_maxN_ofNat]
            try rw [ofNat_toNat_eq]
            try rw [ofNat_toNat_eq]
            try rw [ofNat_toNat_eq]
            try rfl
          · rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_neg (gx_ne_of min_kind (by decide) hm2), if_neg (gx_ne_of min_kind (by decide) hm3)]
            rw [grid_max_refines base minimum]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_neg hm0, if_neg hm2, if_neg hm3]
            rw [if_pos (bv_eq_of max_kind (by decide) hx0)]
            refine (ok_bind _ _).trans ?_
            try dsimp only
            rw [if_pos (Or.inl hx0), if_pos (Or.inl hx0)]
            rw [if_neg hh]
            rw [if_neg hh]
            try rw [gx_maxN_ofNat]
            try rw [gx_maxN_ofNat]
            try rw [ofNat_toNat_eq]
            try rw [ofNat_toNat_eq]
            try rw [ofNat_toNat_eq]
            try rfl
        · by_cases hx4 : max_kind.toNat = 4
          · by_cases hh : has_limit = true
            · rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_neg (gx_ne_of min_kind (by decide) hm2), if_neg (gx_ne_of min_kind (by decide) hm3)]
              rw [grid_max_refines base minimum]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_neg hm0, if_neg hm2, if_neg hm3]
              rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_pos (bv_eq_of max_kind (by decide) hx4)]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_pos (Or.inr hx4), if_pos (Or.inr hx4)]
              rw [if_pos hh]
              rw [grid_max_refines]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_pos hh]
              try rw [gx_maxN_ofNat]
              try rw [gx_maxN_ofNat]
              try rw [ofNat_toNat_eq]
              try rw [ofNat_toNat_eq]
              try rw [ofNat_toNat_eq]
              try rfl
            · rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_neg (gx_ne_of min_kind (by decide) hm2), if_neg (gx_ne_of min_kind (by decide) hm3)]
              rw [grid_max_refines base minimum]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_neg hm0, if_neg hm2, if_neg hm3]
              rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_pos (bv_eq_of max_kind (by decide) hx4)]
              refine (ok_bind _ _).trans ?_
              try dsimp only
              rw [if_pos (Or.inr hx4), if_pos (Or.inr hx4)]
              rw [if_neg hh]
              rw [if_neg hh]
              try rw [gx_maxN_ofNat]
              try rw [gx_maxN_ofNat]
              try rw [ofNat_toNat_eq]
              try rw [ofNat_toNat_eq]
              try rw [ofNat_toNat_eq]
              try rfl
          · by_cases hx2 : max_kind.toNat = 2
            · by_cases hh : has_limit = true
              · have hxq : ¬ (max_kind.toNat = 0 ∨ max_kind.toNat = 4) := fun h => h.elim hx0 hx4
                rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_neg (gx_ne_of min_kind (by decide) hm2), if_neg (gx_ne_of min_kind (by decide) hm3)]
                rw [grid_max_refines base minimum]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_neg hm0, if_neg hm2, if_neg hm3]
                rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_neg (gx_ne_of max_kind (by decide) hx4), if_pos (bv_eq_of max_kind (by decide) hx2)]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_neg hxq, if_neg hxq, if_pos hx2]
                rw [if_pos hh]
                rw [grid_max_refines]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_pos (rfl : true = true)]
                rw [grid_max_refines]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_pos hh]
                rw [if_pos (rfl : true = true)]
                try rw [gx_maxN_ofNat]
                try rw [gx_maxN_ofNat]
                try rw [ofNat_toNat_eq]
                try rw [ofNat_toNat_eq]
                try rw [ofNat_toNat_eq]
                try rfl
              · have hxq : ¬ (max_kind.toNat = 0 ∨ max_kind.toNat = 4) := fun h => h.elim hx0 hx4
                rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_neg (gx_ne_of min_kind (by decide) hm2), if_neg (gx_ne_of min_kind (by decide) hm3)]
                rw [grid_max_refines base minimum]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_neg hm0, if_neg hm2, if_neg hm3]
                rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_neg (gx_ne_of max_kind (by decide) hx4), if_pos (bv_eq_of max_kind (by decide) hx2)]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_neg hxq, if_neg hxq, if_pos hx2]
                rw [if_neg hh]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_pos (rfl : true = true)]
                rw [grid_max_refines]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_neg hh]
                rw [if_pos (rfl : true = true)]
                try rw [gx_maxN_ofNat]
                try rw [gx_maxN_ofNat]
                try rw [ofNat_toNat_eq]
                try rw [ofNat_toNat_eq]
                try rw [ofNat_toNat_eq]
                try rfl
            · by_cases hh : has_limit = true
              · have hxq : ¬ (max_kind.toNat = 0 ∨ max_kind.toNat = 4) := fun h => h.elim hx0 hx4
                rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_neg (gx_ne_of min_kind (by decide) hm2), if_neg (gx_ne_of min_kind (by decide) hm3)]
                rw [grid_max_refines base minimum]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_neg hm0, if_neg hm2, if_neg hm3]
                rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_neg (gx_ne_of max_kind (by decide) hx4), if_neg (gx_ne_of max_kind (by decide) hx2)]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_neg hxq, if_neg hxq, if_neg hx2]
                rw [if_pos hh]
                rw [grid_max_refines]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_pos (rfl : true = true)]
                rw [grid_max_refines]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_pos hh]
                rw [if_pos (rfl : true = true)]
                try rw [gx_maxN_ofNat]
                try rw [gx_maxN_ofNat]
                try rw [ofNat_toNat_eq]
                try rw [ofNat_toNat_eq]
                try rw [ofNat_toNat_eq]
                try rfl
              · have hxq : ¬ (max_kind.toNat = 0 ∨ max_kind.toNat = 4) := fun h => h.elim hx0 hx4
                rw [if_neg (gx_ne_of min_kind (by decide) hm0), if_neg (gx_ne_of min_kind (by decide) hm2), if_neg (gx_ne_of min_kind (by decide) hm3)]
                rw [grid_max_refines base minimum]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_neg hm0, if_neg hm2, if_neg hm3]
                rw [if_neg (gx_ne_of max_kind (by decide) hx0), if_neg (gx_ne_of max_kind (by decide) hx4), if_neg (gx_ne_of max_kind (by decide) hx2)]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_neg hxq, if_neg hxq, if_neg hx2]
                rw [if_neg hh]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_pos (rfl : true = true)]
                rw [grid_max_refines]
                refine (ok_bind _ _).trans ?_
                try dsimp only
                rw [if_neg hh]
                rw [if_pos (rfl : true = true)]
                try rw [gx_maxN_ofNat]
                try rw [gx_maxN_ofNat]
                try rw [ofNat_toNat_eq]
                try rw [ofNat_toNat_eq]
                try rw [ofNat_toNat_eq]
                try rfl


theorem grid_len_refines (pct : Bool) (value : Std.U64) (definite : Bool) (basis : Std.U64)
    (h : basis.toNat * value.toNat < 2 ^ 64) :
    grid_len pct value definite basis =
      ok ((Grid.lenFields pct value.toNat definite basis.toNat).1,
        BitVec.ofNat 64 (Grid.lenFields pct value.toNat definite basis.toNat).2) := by
  cases pct with
  | false =>
      show ok (true, value) = ok (true, BitVec.ofNat 64 value.toNat)
      rw [ofNat_toNat_eq]
  | true =>
      cases definite with
      | false => rfl
      | true =>
          unfold grid_len
          rw [mul_ok basis value h, ok_bind, div_lit (BitVec.ofNat 64 (basis.toNat * value.toNat))
            (by decide) (by decide), ok_bind, ofNat_lit 64 _ h]
          rfl

/-! ## Shaping kernels (`MoliSpec.Shaping`): lookup types, lookup flags, ligature steps,
    feature codes, scale, mark attachment and spacing. -/

/-- A word equals the literal `k` exactly when its natural number is `k`. -/
private theorem bv_eq_lit_iff {w k : Nat} (x : BitVec w) (hk : k < 2 ^ w) :
    x = BitVec.ofNat w k ↔ x.toNat = k :=
  ⟨fun h => by rw [h, ofNat_lit w k hk], bv_eq_of x hk⟩

/-- `Nat.beq` is decidable equality of naturals. -/
private theorem nat_beq_decide (x y : Nat) : Nat.beq x y = decide (x = y) := by
  by_cases h : x = y
  · subst h
    rw [decide_eq_true rfl]
    exact Shaping.beq_self x
  · rw [decide_eq_false h]
    cases hb : Nat.beq x y with
    | false => rfl
    | true => exact absurd (Nat.eq_of_beq_eq_true hb) h

/-- Equality of two in-range literal words is `Nat.beq` of their naturals. -/
private theorem decide_ofNat_eq {w n k : Nat} (hn : n < 2 ^ w) (hk : k < 2 ^ w) :
    decide (BitVec.ofNat w n = BitVec.ofNat w k) = Nat.beq n k := by
  rw [nat_beq_decide]
  exact decide_congr (ofNat_eq_iff hn hk)

/-- Division of a word by a nonzero word. -/
private theorem div_ok {w : Nat} (a b : BitVec w) (h : b.toNat ≠ 0) :
    (a / b : Result (BitVec w)) = ok (BitVec.ofNat w (a.toNat / b.toNat)) := by
  show checkedDiv a b = _
  unfold checkedDiv
  rw [if_neg h]

/-- Multiplication with a literal on the left, in range. -/
private theorem mul_lit_l {w k : Nat} (b : BitVec w) (hk : k < 2 ^ w)
    (h : k * b.toNat < 2 ^ w) :
    (BitVec.ofNat w k * b : Result (BitVec w)) = ok (BitVec.ofNat w (k * b.toNat)) := by
  show checkedMul (BitVec.ofNat w k) b = _
  unfold checkedMul
  rw [ofNat_lit w k hk, if_pos h]

/-- A quotient by a positive number is at most the dividend (core Nat lemmas only). -/
private theorem div_le_nat (n k : Nat) (hk : 0 < k) : n / k ≤ n := by
  have h1 : n / k * 1 ≤ n / k * k := Nat.mul_le_mul_left (n / k) hk
  rw [Nat.mul_one] at h1
  exact Nat.le_trans h1 (MoliSpec.Flex.div_mul_le' n k hk)

/-- A `bne` of two unequal values is `true`. -/
private theorem bne_true_of_ne {α : Type} [DecidableEq α] {a b : α} (h : a ≠ b) :
    (a != b) = true :=
  congrArg (fun x : Bool => !x) (decide_eq_false h)

/-- Any natural number's remainder by two is below `2^16`. -/
private theorem lt16_mod2 (n : Nat) : n % 2 < 2 ^ 16 :=
  Nat.lt_of_lt_of_le (Nat.mod_lt _ (by decide)) (by decide)

/-- A bit of a `u16` flag: `(flag / k) % 2`, with `k` a literal, continued by `f`. -/
private theorem bit_bind16 {α : Type} (flag : Std.U16) (k : Nat) (hk : 0 < k)
    (hk2 : k < 2 ^ 16) (f : Std.U16 → Result α) :
    (do let i ← flag / BitVec.ofNat 16 k
        let i1 ← i % BitVec.ofNat 16 2
        f i1)
      = f (BitVec.ofNat 16 (flag.toNat / k % 2)) := by
  have hb : flag.toNat / k < 2 ^ 16 := Nat.lt_of_le_of_lt (div_le_nat flag.toNat k hk) flag.isLt
  rw [div_lit flag hk hk2, ok_bind, rem_lit _ (by decide) (by decide), ok_bind,
    ofNat_lit 16 (flag.toNat / k) hb]

/-- Lookup type after Extension resolution (`MoliSpec.Shaping.effType`): the type `k` of an
    Extension is read as the extension type, or `0` when that names the Extension again. -/
private theorem lookup_core (k : Nat) (hk : k < 2 ^ 16) (t e : Std.U16) :
    (Result.ok (BitVec.ofNat 16 k) >>= fun ext =>
        if t = ext then (if e = ext then ok (0#u16) else ok e) else ok t : Result Std.U16)
      = ok (BitVec.ofNat 16
          (cond (Nat.beq t.toNat k) (cond (Nat.beq e.toNat k) 0 e.toNat) t.toNat)) := by
  rw [ok_bind]
  by_cases ht : t.toNat = k
  · rw [if_pos ((bv_eq_lit_iff t hk).mpr ht), ht, Shaping.beq_self]
    by_cases he : e.toNat = k
    · rw [if_pos ((bv_eq_lit_iff e hk).mpr he), he, Shaping.beq_self]
      rfl
    · have hne : Nat.beq e.toNat k = false := by
        rw [nat_beq_decide, decide_eq_false he]
      rw [if_neg (fun h => he ((bv_eq_lit_iff e hk).mp h)), hne]
      exact congrArg ok (ofNat_toNat_eq e).symm
  · have hne : Nat.beq t.toNat k = false := by
      rw [nat_beq_decide, decide_eq_false ht]
    rw [if_neg (fun h => ht ((bv_eq_lit_iff t hk).mp h)), hne]
    exact congrArg ok (ofNat_toNat_eq t).symm

/-- The extracted `font_lookup_type` is `MoliSpec.Shaping.effType` for every input. -/
theorem font_lookup_type_refines (gpos : Bool) (t e : Std.U16) :
    font_lookup_type gpos t e = ok (BitVec.ofNat 16 (Shaping.effType gpos t.toNat e.toNat)) := by
  cases gpos
  · exact lookup_core 7 (by decide) t e
  · exact lookup_core 9 (by decide) t e

/-- The extracted `i2 != i3` of the mark-filter branch (`i3` the cast of a byte) is `!Nat.beq`. -/
private theorem bne_cast_nat (p : Nat) (mac : Std.U8) (hp : p < 2 ^ 16) :
    (BitVec.ofNat 16 p != UScalar.cast .U16 mac) = !Nat.beq p mac.toNat := by
  have hm16 : mac.toNat < 2 ^ 16 := Nat.lt_of_lt_of_le mac.isLt (by decide)
  have hcast : UScalar.cast .U16 mac = BitVec.ofNat 16 mac.toNat := rfl
  rw [hcast, nat_beq_decide]
  by_cases h : p = mac.toNat
  · rw [decide_eq_true h, h]
    exact congrArg (fun x : Bool => !x) (decide_eq_true rfl)
  · rw [decide_eq_false h]
    have hne : (BitVec.ofNat 16 p != BitVec.ofNat 16 mac.toNat) = true :=
      bne_true_of_ne (fun e => h ((ofNat_eq_iff hp hm16).mp e))
    rw [hne]
    rfl

/-- The extracted `font_glyph_skipped` is `MoliSpec.Shaping.skipped` for every input. -/
theorem font_glyph_skipped_refines (flag : Std.U16) (cls mac : Std.U8) (inSet : Bool) :
    font_glyph_skipped flag cls mac inSet
      = ok (Shaping.skipped flag.toNat cls.toNat mac.toNat inSet) := by
  have hc := cls.isLt
  unfold font_glyph_skipped
  by_cases h1 : cls.toNat = 1
  · have e1 := (bv_eq_lit_iff cls (by decide)).mpr h1
    rw [if_pos e1, bit_bind16 flag 2 (by decide) (by decide)]
    have hs : Shaping.skipped flag.toNat cls.toNat mac.toNat inSet
        = Nat.beq (flag.toNat / 2 % 2) 1 := by
      unfold Shaping.skipped Shaping.bit
      rw [h1]
      rfl
    rw [hs, decide_ofNat_eq (lt16_mod2 _) (by decide)]
  have n1 : ¬ cls = 1#u8 := fun h => h1 ((bv_eq_lit_iff cls (by decide)).mp h)
  by_cases h2 : cls.toNat = 2
  · have e2 := (bv_eq_lit_iff cls (by decide)).mpr h2
    rw [if_neg n1, if_pos e2, bit_bind16 flag 4 (by decide) (by decide)]
    have hs : Shaping.skipped flag.toNat cls.toNat mac.toNat inSet
        = Nat.beq (flag.toNat / 4 % 2) 1 := by
      unfold Shaping.skipped Shaping.bit
      rw [nat_beq_decide cls.toNat 1, decide_eq_false h1, h2]
      rfl
    rw [hs, decide_ofNat_eq (lt16_mod2 _) (by decide)]
  have n2 : ¬ cls = 2#u8 := fun h => h2 ((bv_eq_lit_iff cls (by decide)).mp h)
  by_cases h3 : cls.toNat = 3
  · have e3 := (bv_eq_lit_iff cls (by decide)).mpr h3
    rw [if_neg n1, if_neg n2, if_pos e3, bit_bind16 flag 16 (by decide) (by decide)]
    have hs : Shaping.skipped flag.toNat cls.toNat mac.toNat inSet
        = (Nat.beq (flag.toNat / 8 % 2) 1 || cond (Nat.beq (flag.toNat / 16 % 2) 1)
            (!inSet) (!Nat.beq (flag.toNat / 256) 0 && !Nat.beq (flag.toNat / 256) mac.toNat)) := by
      unfold Shaping.skipped Shaping.bit
      rw [h3]
      rfl
    rw [hs]
    by_cases hB : flag.toNat / 16 % 2 = 1
    · have hBb : Nat.beq (flag.toNat / 16 % 2) 1 = true := by
        rw [nat_beq_decide]; exact decide_eq_true hB
      rw [if_pos ((ofNat_eq_iff (lt16_mod2 _)
        (by decide)).mpr hB), hBb, cond_true]
      cases inSet
      · rw [if_neg (by decide), ok_bind]
        dsimp only
        rw [bit_bind16 flag 8 (by decide) (by decide)]
        by_cases hA : flag.toNat / 8 % 2 = 1
        · rw [if_pos ((ofNat_eq_iff (lt16_mod2 _)
            (by decide)).mpr hA)]
          have hAb : Nat.beq (flag.toNat / 8 % 2) 1 = true := by
            rw [nat_beq_decide]; exact decide_eq_true hA
          rw [hAb]; rfl
        · rw [if_neg (fun h => hA ((ofNat_eq_iff (lt16_mod2 _)
            (by decide)).mp h))]
          have hAb : Nat.beq (flag.toNat / 8 % 2) 1 = false := by
            rw [nat_beq_decide]; exact decide_eq_false hA
          rw [hAb]; rfl
      · rw [if_pos (by decide), ok_bind]
        dsimp only
        rw [bit_bind16 flag 8 (by decide) (by decide)]
        by_cases hA : flag.toNat / 8 % 2 = 1
        · rw [if_pos ((ofNat_eq_iff (lt16_mod2 _)
            (by decide)).mpr hA)]
          have hAb : Nat.beq (flag.toNat / 8 % 2) 1 = true := by
            rw [nat_beq_decide]; exact decide_eq_true hA
          rw [hAb]; rfl
        · rw [if_neg (fun h => hA ((ofNat_eq_iff (lt16_mod2 _)
            (by decide)).mp h))]
          have hAb : Nat.beq (flag.toNat / 8 % 2) 1 = false := by
            rw [nat_beq_decide]; exact decide_eq_false hA
          rw [hAb]; rfl
    · have hBf : Nat.beq (flag.toNat / 16 % 2) 1 = false := by
        rw [nat_beq_decide]; exact decide_eq_false hB
      rw [if_neg (fun h => hB ((ofNat_eq_iff (lt16_mod2 _)
        (by decide)).mp h)), hBf, cond_false]
      by_cases hP : flag.toNat / 256 = 0
      · have hPb : Nat.beq (flag.toNat / 256) 0 = true := by
          rw [nat_beq_decide]; exact decide_eq_true hP
        rw [div_lit flag (by decide) (by decide), ok_bind, hP, if_neg (by decide), ok_bind]
        dsimp only
        rw [bit_bind16 flag 8 (by decide) (by decide)]
        by_cases hA : flag.toNat / 8 % 2 = 1
        · rw [if_pos ((ofNat_eq_iff (lt16_mod2 _)
            (by decide)).mpr hA)]
          have hAb : Nat.beq (flag.toNat / 8 % 2) 1 = true := by
            rw [nat_beq_decide]; exact decide_eq_true hA
          rw [hAb] <;> rfl
        · rw [if_neg (fun h => hA ((ofNat_eq_iff (lt16_mod2 _)
            (by decide)).mp h))]
          have hAb : Nat.beq (flag.toNat / 8 % 2) 1 = false := by
            rw [nat_beq_decide]; exact decide_eq_false hA
          rw [hAb] <;> rfl
      · have hPne : (BitVec.ofNat 16 (flag.toNat / 256) != BitVec.ofNat 16 0) = true :=
          bne_true_of_ne (fun h => hP ((ofNat_eq_iff (Nat.lt_of_le_of_lt (div_le_nat flag.toNat 256 (by decide)) flag.isLt) (by decide)).mp h))
        have hPb : Nat.beq (flag.toNat / 256) 0 = false := by
          rw [nat_beq_decide]; exact decide_eq_false hP
        rw [div_lit flag (by decide) (by decide), ok_bind, if_pos hPne]
        unfold lift
        rw [ok_bind, ok_bind]
        dsimp only
        rw [bit_bind16 flag 8 (by decide) (by decide)]
        by_cases hA : flag.toNat / 8 % 2 = 1
        · rw [if_pos ((ofNat_eq_iff (lt16_mod2 _)
            (by decide)).mpr hA)]
          have hAb : Nat.beq (flag.toNat / 8 % 2) 1 = true := by
            rw [nat_beq_decide]; exact decide_eq_true hA
          rw [hAb] <;> rfl
        · rw [if_neg (fun h => hA ((ofNat_eq_iff (lt16_mod2 _)
            (by decide)).mp h))]
          have hAb : Nat.beq (flag.toNat / 8 % 2) 1 = false := by
            rw [nat_beq_decide]; exact decide_eq_false hA
          rw [hAb, hPb, bne_cast_nat (flag.toNat / 256) mac
            (Nat.lt_of_le_of_lt (div_le_nat flag.toNat 256 (by decide)) flag.isLt)]
          rfl
  · have n3 : ¬ cls = 3#u8 := fun h => h3 ((bv_eq_lit_iff cls (by decide)).mp h)
    rw [if_neg n1, if_neg n2, if_neg n3]
    have hs : Shaping.skipped flag.toNat cls.toNat mac.toNat inSet = false := by
      unfold Shaping.skipped
      rw [nat_beq_decide cls.toNat 1, decide_eq_false h1, nat_beq_decide cls.toNat 2,
        decide_eq_false h2, nat_beq_decide cls.toNat 3, decide_eq_false h3]
      rfl
    rw [hs]

/-- The extracted `font_lig_step` is `MoliSpec.Shaping.ligStep` for every input. -/
theorem font_lig_step_refines (i s e : Bool) :
    font_lig_step i s e = ok (BitVec.ofNat 8 (Shaping.ligStep i s e)) := by
  cases i <;> cases s <;> cases e <;> rfl

/-- The feature codes outside the table decode to a feature that is off
    (`MoliSpec.Shaping.Feat.ofCode`, with `dlig`, `hlig` and the unknown tags off). -/
private theorem tail_off (n : Nat) (z : Bool) (h0 : n ≠ 0) (h1 : n ≠ 1) (h2 : n ≠ 2)
    (h3 : n ≠ 3) (h4 : n ≠ 4) (h5 : n ≠ 5) (h8 : n ≠ 8) (h9 : n ≠ 9) (h10 : n ≠ 10) :
    Shaping.featureOn (Shaping.Feat.ofCode n) z = false := by
  match n, h0, h1, h2, h3, h4, h5, h8, h9, h10 with
  | 0, h, _, _, _, _, _, _, _, _ => exact absurd rfl h
  | 1, _, h, _, _, _, _, _, _, _ => exact absurd rfl h
  | 2, _, _, h, _, _, _, _, _, _ => exact absurd rfl h
  | 3, _, _, _, h, _, _, _, _, _ => exact absurd rfl h
  | 4, _, _, _, _, h, _, _, _, _ => exact absurd rfl h
  | 5, _, _, _, _, _, h, _, _, _ => exact absurd rfl h
  | 6, _, _, _, _, _, _, _, _, _ => rfl
  | 7, _, _, _, _, _, _, _, _, _ => rfl
  | 8, _, _, _, _, _, _, h, _, _ => exact absurd rfl h
  | 9, _, _, _, _, _, _, _, h, _ => exact absurd rfl h
  | 10, _, _, _, _, _, _, _, _, h => exact absurd rfl h
  | k + 11, _, _, _, _, _, _, _, _, _ => rfl

/-- The extracted `font_feature_on` is `MoliSpec.Shaping.featureOn` of the decoded tag. -/
theorem font_feature_on_refines (c : Std.U8) (z : Bool) :
    font_feature_on c z = ok (Shaping.featureOn (Shaping.Feat.ofCode c.toNat) z) := by
  have hc := c.isLt
  unfold font_feature_on
  by_cases h3 : c.toNat = 3
  · rw [if_pos ((bv_eq_lit_iff c (by decide)).mpr h3), h3] <;> rfl
  have n3 : ¬ c = 3#u8 := fun h => h3 ((bv_eq_lit_iff c (by decide)).mp h)
  rw [if_neg n3]
  by_cases h4 : c.toNat = 4
  · rw [if_pos ((bv_eq_lit_iff c (by decide)).mpr h4), h4] <;> rfl
  have n4 : ¬ c = 4#u8 := fun h => h4 ((bv_eq_lit_iff c (by decide)).mp h)
  rw [if_neg n4]
  by_cases h0 : c.toNat = 0
  · rw [if_pos ((bv_eq_lit_iff c (by decide)).mpr h0), h0] <;> rfl
  have n0 : ¬ c = 0#u8 := fun h => h0 ((bv_eq_lit_iff c (by decide)).mp h)
  rw [if_neg n0]
  by_cases h1 : c.toNat = 1
  · rw [if_pos ((bv_eq_lit_iff c (by decide)).mpr h1), h1] <;> rfl
  have n1 : ¬ c = 1#u8 := fun h => h1 ((bv_eq_lit_iff c (by decide)).mp h)
  rw [if_neg n1]
  by_cases h2 : c.toNat = 2
  · rw [if_pos ((bv_eq_lit_iff c (by decide)).mpr h2), h2] <;> rfl
  have n2 : ¬ c = 2#u8 := fun h => h2 ((bv_eq_lit_iff c (by decide)).mp h)
  rw [if_neg n2]
  by_cases h5 : c.toNat = 5
  · rw [if_pos ((bv_eq_lit_iff c (by decide)).mpr h5), h5] <;> rfl
  have n5 : ¬ c = 5#u8 := fun h => h5 ((bv_eq_lit_iff c (by decide)).mp h)
  rw [if_neg n5]
  by_cases h8 : c.toNat = 8
  · rw [if_pos ((bv_eq_lit_iff c (by decide)).mpr h8), h8] <;> rfl
  have n8 : ¬ c = 8#u8 := fun h => h8 ((bv_eq_lit_iff c (by decide)).mp h)
  rw [if_neg n8]
  by_cases h9 : c.toNat = 9
  · rw [if_pos ((bv_eq_lit_iff c (by decide)).mpr h9), h9] <;> rfl
  have n9 : ¬ c = 9#u8 := fun h => h9 ((bv_eq_lit_iff c (by decide)).mp h)
  rw [if_neg n9]
  by_cases h10 : c.toNat = 10
  · have e10 : c = 10#u8 := (bv_eq_lit_iff c (by decide)).mpr h10
    subst e10
    rfl
  have n10 : ¬ c = 10#u8 := fun h => h10 ((bv_eq_lit_iff c (by decide)).mp h)
  rw [decide_eq_false n10]
  exact congrArg ok (tail_off c.toNat z h0 h1 h2 h3 h4 h5 h8 h9 h10).symm

/-- The extracted `font_scale` is `MoliSpec.Shaping.scaleN` under the bounds of
    `MoliSpec.Shaping.scale_fits_u64`. -/
theorem font_scale_refines (mag size64 upem : Std.U64) (hm : mag.toNat < 1048576)
    (hs : size64.toNat < 4294967296) (hu : upem.toNat < 65536) :
    font_scale mag size64 upem
      = ok (BitVec.ofNat 64 (Shaping.scaleN mag.toNat size64.toNat upem.toNat)) := by
  have hB : 2 * mag.toNat * size64.toNat + upem.toNat < 2 ^ 64 :=
    Shaping.scale_fits_u64 hm hs hu
  have hm2 : 2 * mag.toNat < 2 ^ 64 :=
    Nat.lt_of_le_of_lt (Nat.mul_le_mul_left 2 (Nat.le_of_lt_succ hm)) (by decide)
  have hA : 2 * mag.toNat * size64.toNat < 2 ^ 64 :=
    Nat.lt_of_le_of_lt (Nat.le_add_right _ _) hB
  have hu2 : 2 * upem.toNat < 2 ^ 64 :=
    Nat.lt_of_le_of_lt (Nat.mul_le_mul_left 2 (Nat.le_of_lt_succ hu)) (by decide)
  unfold font_scale
  unfold Shaping.scaleN
  by_cases hz : upem.toNat = 0
  · rw [if_pos ((bv_eq_lit_iff upem (by decide)).mpr hz), nat_beq_decide, decide_eq_true hz]
    rfl
  rw [if_neg (fun h => hz ((bv_eq_lit_iff upem (by decide)).mp h)), nat_beq_decide,
    decide_eq_false hz, cond_false, mul_lit_l mag (by decide) hm2, ok_bind,
    mul_ok (BitVec.ofNat 64 (2 * mag.toNat)) size64
      (by rw [ofNat_lit 64 _ hm2]; exact hA), ok_bind, ofNat_lit 64 _ hm2,
    add_ok (BitVec.ofNat 64 (2 * mag.toNat * size64.toNat)) upem
      (by rw [ofNat_lit 64 _ hA]; exact hB), ok_bind, ofNat_lit 64 _ hA,
    mul_lit_l upem (by decide) hu2, ok_bind,
    div_ok (BitVec.ofNat 64 (2 * mag.toNat * size64.toNat + upem.toNat))
      (BitVec.ofNat 64 (2 * upem.toNat))
      (by rw [ofNat_lit 64 _ hu2]; exact Nat.ne_of_gt (Nat.mul_pos (by decide) (Nat.pos_of_ne_zero hz)))]
  rw [ofNat_lit 64 _ hB, ofNat_lit 64 _ hu2]

/-- The extracted `font_mark_base_candidate` is `MoliSpec.Shaping.baseCand`. -/
theorem font_mark_base_candidate_refines (c : Std.U8) :
    font_mark_base_candidate c = ok (Shaping.baseCand c.toNat) := by
  unfold font_mark_base_candidate Shaping.baseCand
  by_cases h : c.toNat = 3
  · have e : c = 3#u8 := (bv_eq_lit_iff c (by decide)).mpr h
    subst e
    rfl
  have hne : (c != 3#u8) = true := bne_true_of_ne (fun e => h ((bv_eq_lit_iff c (by decide)).mp e))
  rw [hne, nat_beq_decide, decide_eq_false h] <;> rfl

/-- The extracted `font_mark_attach` is `MoliSpec.Shaping.attaches`. -/
theorem font_mark_attach_refines (a b c d : Bool) :
    font_mark_attach a b c d = ok (Shaping.attaches a b c d) := by
  cases a <;> cases b <;> cases c <;> cases d <;> rfl

/-- The extracted `font_spacing_after` is `MoliSpec.Shaping.spAfter`. -/
theorem font_spacing_after_refines (l n : Bool) :
    font_spacing_after l n = ok (Shaping.spAfter l n) := by
  cases l <;> cases n <;> rfl

/-! ### Kernel-level consequences -/

/-- A lig step past the end of the input fails with code `0`: no component is read past the
    input (`MoliSpec.Shaping.match_step_out`). -/
theorem font_lig_step_out_of_bounds (s e : Bool) : font_lig_step false s e = ok 0#u8 := by
  rw [font_lig_step_refines] <;> rfl

/-- An Extension subtable never resolves to an Extension (`MoliSpec.Shaping.effType_not_ext`). -/
private theorem effType_lt (gpos : Bool) (t e : Nat) (ht : t < 2 ^ 16) (he : e < 2 ^ 16) :
    Shaping.effType gpos t e < 2 ^ 16 := by
  unfold Shaping.effType
  cases hb : Nat.beq t (Shaping.extOf gpos)
  · exact ht
  · cases he' : Nat.beq e (Shaping.extOf gpos)
    · exact he
    · show (0 : Nat) < 2 ^ 16
      decide

theorem font_lookup_type_not_ext (gpos : Bool) (t e r : Std.U16)
    (h : font_lookup_type gpos t e = ok r) : Nat.beq r.toNat (Shaping.extOf gpos) = false := by
  rw [font_lookup_type_refines] at h
  have hr : r = BitVec.ofNat 16 (Shaping.effType gpos t.toNat e.toNat) :=
    (Result.ok.inj h).symm
  rw [hr, ofNat_lit 16 _ (effType_lt gpos _ _ t.isLt e.isLt)]
  exact Shaping.effType_not_ext gpos t.toNat e.toNat

/-- A glyph flag of zero skips nothing (`MoliSpec.Shaping.skipped_flag_zero`). -/
theorem font_glyph_skipped_flag_zero (cls mac : Std.U8) (inSet : Bool) :
    font_glyph_skipped 0#u16 cls mac inSet = ok false := by
  rw [font_glyph_skipped_refines]
  exact congrArg ok (Shaping.skipped_flag_zero cls.toNat mac.toNat inSet)

/-- Discretionary ligatures `dlig` and `hlig` are never applied (`MoliSpec.Shaping.feature_dlig_off`). -/
theorem font_feature_dlig_hlig_off (z : Bool) :
    font_feature_on 6#u8 z = ok false ∧ font_feature_on 7#u8 z = ok false := by
  rw [font_feature_on_refines, font_feature_on_refines]
  exact ⟨congrArg ok (Shaping.feature_dlig_off z).1, congrArg ok (Shaping.feature_dlig_off z).2⟩

/-- Optional ligatures `liga` and `clig` are on exactly when the spacing is zero
    (`MoliSpec.Shaping.feature_optional_spacing`). -/
theorem font_feature_optional_spacing (z : Bool) :
    font_feature_on 3#u8 z = ok z ∧ font_feature_on 4#u8 z = ok z := by
  rw [font_feature_on_refines, font_feature_on_refines]
  exact ⟨congrArg ok (Shaping.feature_optional_spacing z).1,
    congrArg ok (Shaping.feature_optional_spacing z).2⟩

/-- Required features are always on (`MoliSpec.Shaping.feature_required`). -/
theorem font_feature_required (z : Bool) :
    font_feature_on 0#u8 z = ok true ∧ font_feature_on 1#u8 z = ok true ∧
    font_feature_on 2#u8 z = ok true ∧ font_feature_on 9#u8 z = ok true ∧
    font_feature_on 10#u8 z = ok true := by
  obtain ⟨h0, h2, h1, h9, h10⟩ := Shaping.feature_required z
  rw [font_feature_on_refines, font_feature_on_refines, font_feature_on_refines,
    font_feature_on_refines, font_feature_on_refines]
  exact ⟨congrArg ok h0, congrArg ok h1, congrArg ok h2, congrArg ok h9, congrArg ok h10⟩

/-- A scaled length is within half a 1/64 px of the exact quotient (`MoliSpec.Shaping.scale_near`). -/
theorem font_scale_near (mag size64 upem r : Std.U64) (hm : mag.toNat < 1048576)
    (hs : size64.toNat < 4294967296) (hu : upem.toNat < 65536) (hpos : 0 < upem.toNat)
    (h : font_scale mag size64 upem = ok r) :
    r.toNat * (2 * upem.toNat) ≤ 2 * mag.toNat * size64.toNat + upem.toNat ∧
    2 * mag.toNat * size64.toNat + upem.toNat < (r.toNat + 1) * (2 * upem.toNat) := by
  rw [font_scale_refines mag size64 upem hm hs hu] at h
  have hr : r = BitVec.ofNat 64 (Shaping.scaleN mag.toNat size64.toNat upem.toNat) :=
    (Result.ok.inj h).symm
  have hB : 2 * mag.toNat * size64.toNat + upem.toNat < 2 ^ 64 :=
    Shaping.scale_fits_u64 hm hs hu
  have hlt : Shaping.scaleN mag.toNat size64.toNat upem.toNat < 2 ^ 64 := by
    unfold Shaping.scaleN
    cases hb : Nat.beq upem.toNat 0
    · exact Nat.lt_of_le_of_lt (div_le_nat _ _ (Nat.mul_pos (by decide) hpos)) hB
    · show (0 : Nat) < 2 ^ 64
      decide
  rw [hr, ofNat_lit 64 _ hlt]
  exact Shaping.scale_near _ _ _ hpos

/-- A mark attaches only when both its anchors and the base are present
    (`MoliSpec.Shaping.attaches_iff`). -/
theorem font_mark_attach_only_when (a b c d : Bool) (h : font_mark_attach a b c d = ok true) :
    a = true ∧ b = true ∧ c = true ∧ d = true := by
  rw [font_mark_attach_refines] at h
  exact Shaping.attaches_iff a b c d (Result.ok.inj h)

/-- Letter-spacing is not placed inside a cluster: a glyph followed by a continuation takes
    none unless it is the last glyph (`MoliSpec.Shaping.spAfter`). -/
theorem font_spacing_after_continuation (last : Bool) :
    font_spacing_after last true = ok last := by
  rw [font_spacing_after_refines]
  cases last <;> rfl

/-! ## Float layout kernels (`src/layout/float.rs`, CSS 2.1 9.5 to 9.5.2) (G1)
    Propext-free refinements (no simp/omega/propext in the proof terms). Each kernel of
    `proof/extract_algebra_parts/float.rs` computes its `MoliSpec.Floats` field function for every
    input whose lengths are at most `Flex.freeCap`, so every sum of two or three of them fits `u64`. -/

private theorem fl_ite_true {α : Type} (a b : α) : (if (true : Bool) = true then a else b) = a :=
  rfl

private theorem fl_ite_false {α : Type} (a b : α) :
    (if (false : Bool) = true then a else b) = b :=
  rfl

private theorem fl_sum2 {x y : Nat} (hx : x ≤ Flex.freeCap) (hy : y ≤ Flex.freeCap) :
    x + y < 2 ^ 64 :=
  Nat.lt_of_le_of_lt (Nat.add_le_add hx hy) (by decide)

private theorem fl_sum3 {x y z : Nat} (hx : x ≤ Flex.freeCap) (hy : y ≤ Flex.freeCap)
    (hz : z ≤ Flex.freeCap) : x + y + z < 2 ^ 64 :=
  Floats.sum3_fits_u64 hx hy hz

/-- A `u8` literal is its natural, and a word equals a literal exactly when its natural does. -/
private theorem fl_eq_iff {w k : Nat} (x : BitVec w) (hk : k < 2 ^ w) :
    x = BitVec.ofNat w k ↔ x.toNat = k :=
  ⟨fun e => by rw [e, ofNat_lit w k hk], fun e => bv_eq_of x hk e⟩

private theorem fl_maxN_lt {a b : Nat} (ha : a < 2 ^ 64) (hb : b < 2 ^ 64) :
    Grid.maxN a b < 2 ^ 64 := by
  unfold Grid.maxN
  by_cases h : a ≤ b
  · rw [if_pos h]; exact hb
  · rw [if_neg h]; exact ha

private theorem fl_minN_lt {a b : Nat} (ha : a < 2 ^ 64) (hb : b < 2 ^ 64) :
    Floats.minN a b < 2 ^ 64 := by
  unfold Floats.minN
  by_cases h : a ≤ b
  · rw [if_pos h]; exact ha
  · rw [if_neg h]; exact hb

theorem float_max_refines (a b : Std.U64) :
    float_max a b = ok (BitVec.ofNat 64 (Grid.maxN a.toNat b.toNat)) := by
  unfold float_max Grid.maxN
  by_cases h : a.toNat ≤ b.toNat
  · rw [if_pos ((bv_le_iff a b).mpr h), if_pos h]
    exact congrArg ok (ofNat_toNat_eq b).symm
  · rw [if_neg (fun e => h ((bv_le_iff a b).mp e)), if_neg h]
    exact congrArg ok (ofNat_toNat_eq a).symm

theorem float_meets_refines (y h top bottom : Std.U64)
    (hy : y.toNat ≤ Flex.freeCap) (hh : h.toNat ≤ Flex.freeCap) :
    float_meets y h top bottom = ok (Floats.meetsF y.toNat h.toNat top.toNat bottom.toNat) := by
  have hs := fl_sum2 hy hh
  unfold float_meets Floats.meetsF
  by_cases hyb : y.toNat < bottom.toNat
  · rw [if_pos ((bv_lt_iff y bottom).mpr hyb), decide_eq_true hyb, Bool.true_and]
    by_cases ht : top.toNat ≤ y.toNat
    · rw [if_pos ((bv_le_iff top y).mpr ht), decide_eq_true ht, Bool.true_or]
    · rw [if_neg (fun e => ht ((bv_le_iff top y).mp e)), decide_eq_false ht, Bool.false_or,
        add_ok y h hs, ok_bind]
      exact congrArg ok (gx_dec (fun e => (gx_lt_ofNat_r top _ hs).mp e)
        (fun e => (gx_lt_ofNat_r top _ hs).mpr e))
  · rw [if_neg (fun e => hyb ((bv_lt_iff y bottom).mp e)), decide_eq_false hyb, Bool.false_and]

theorem float_on_side_refines (left fl : Bool) :
    float_on_side left fl = ok (Floats.onSide left ⟨fl, 0, 0, 0, 0⟩) := by
  unfold float_on_side Floats.onSide
  cases left with
  | false => cases fl <;> rfl
  | true => rfl


theorem float_edge_refines (sel meets : Bool) (acc inset w : Std.U64)
    (hi : inset.toNat ≤ Flex.freeCap) (hw : w.toNat ≤ Flex.freeCap) :
    float_edge sel meets acc inset w =
      ok (BitVec.ofNat 64 (Floats.edgeStep sel meets acc.toNat inset.toNat w.toNat)) := by
  have hs := fl_sum2 hi hw
  unfold float_edge Floats.edgeStep
  cases sel with
  | false => exact congrArg ok (ofNat_toNat_eq acc).symm
  | true =>
      cases meets with
      | false => exact congrArg ok (ofNat_toNat_eq acc).symm
      | true =>
          rw [add_ok inset w hs, ok_bind, float_max_refines, ofNat_lit 64 _ hs]
          rfl

theorem float_side_base_refines (left : Bool) (a b : Std.U64) :
    float_side_base left a b =
      ok (BitVec.ofNat 64 (Floats.sideBase ⟨a.toNat, b.toNat⟩ left)) := by
  unfold float_side_base Floats.sideBase
  cases left with
  | false => exact congrArg ok (ofNat_toNat_eq b).symm
  | true => exact congrArg ok (ofNat_toNat_eq a).symm

theorem float_fits_refines (l need r bfc_w : Std.U64)
    (hl : l.toNat ≤ Flex.freeCap) (hn : need.toNat ≤ Flex.freeCap)
    (hr : r.toNat ≤ Flex.freeCap) :
    float_fits l need r bfc_w = ok (Floats.fitsF l.toNat need.toNat r.toNat bfc_w.toNat) := by
  have h2 := fl_sum2 hl hn
  have h3 := fl_sum3 hl hn hr
  have e1 : (BitVec.ofNat 64 (l.toNat + need.toNat)).toNat = l.toNat + need.toNat :=
    ofNat_lit 64 _ h2
  unfold float_fits Floats.fitsF
  rw [add_ok l need h2, ok_bind, add_ok (BitVec.ofNat 64 (l.toNat + need.toNat)) r
    (by rw [e1]; exact h3), ok_bind, e1]
  exact congrArg ok (gx_dec (fun e => (gx_le_ofNat_l _ h3 bfc_w).mp e)
    (fun e => (gx_le_ofNat_l _ h3 bfc_w).mpr e))

theorem float_band_ok_refines (any fits : Bool) :
    float_band_ok any fits = ok (Floats.okF any fits) := by
  unfold float_band_ok Floats.okF
  cases any <;> cases fits <;> rfl

theorem float_lower_refines (has : Bool) (acc : Std.U64) (meets : Bool) (bottom : Std.U64) :
    float_lower has acc meets bottom =
      ok ((Floats.lowerStep has acc.toNat meets bottom.toNat).1,
        BitVec.ofNat 64 (Floats.lowerStep has acc.toNat meets bottom.toNat).2) := by
  unfold float_lower Floats.lowerStep
  cases meets with
  | false => exact congrArg ok (congrArg (Prod.mk has) (ofNat_toNat_eq acc).symm)
  | true =>
      cases has with
      | false => exact congrArg ok (congrArg (Prod.mk true) (ofNat_toNat_eq bottom).symm)
      | true =>
          by_cases h : acc.toNat ≤ bottom.toNat
          · have hm1 : BitVec.ofNat 64 (Floats.minN acc.toNat bottom.toNat) = acc := by
              unfold Floats.minN
              rw [if_pos h, ofNat_toNat_eq]
            rw [if_pos ((bv_le_iff acc bottom).mpr h)]
            exact congrArg ok (congrArg (Prod.mk true) hm1.symm)
          · have hm2 : BitVec.ofNat 64 (Floats.minN acc.toNat bottom.toNat) = bottom := by
              unfold Floats.minN
              rw [if_neg h, ofNat_toNat_eq]
            rw [if_neg (fun e => h ((bv_le_iff acc bottom).mp e))]
            exact congrArg ok (congrArg (Prod.mk true) hm2.symm)

theorem float_clears_refines (code : Std.U8) (left : Bool) :
    float_clears code left = ok (Floats.clears code.toNat left) := by
  unfold float_clears Floats.clears
  by_cases h3 : code.toNat = 3
  · rw [if_pos ((fl_eq_iff (k := 3) code (by decide)).mpr h3), decide_eq_true h3, Bool.true_or]
  · rw [if_neg (fun e => h3 ((fl_eq_iff (k := 3) code (by decide)).mp e)), decide_eq_false h3,
      Bool.false_or]
    cases left with
    | true =>
        exact congrArg ok (gx_dec (fun e => (fl_eq_iff (k := 1) code (by decide)).mp e)
          (fun e => (fl_eq_iff (k := 1) code (by decide)).mpr e))
    | false =>
        exact congrArg ok (gx_dec (fun e => (fl_eq_iff (k := 2) code (by decide)).mp e)
          (fun e => (fl_eq_iff (k := 2) code (by decide)).mpr e))


theorem float_clear_step_refines (code : Std.U8) (left : Bool) (acc bottom : Std.U64) :
    float_clear_step code left acc bottom =
      ok (BitVec.ofNat 64 (Floats.clearStep code.toNat left acc.toNat bottom.toNat)) := by
  unfold float_clear_step Floats.clearStep
  rw [float_clears_refines]
  refine (ok_bind _ _).trans ?_
  by_cases hc : Floats.clears code.toNat left = true
  · rw [if_pos hc, if_pos hc, float_max_refines]
  · rw [if_neg hc, if_neg hc]
    exact congrArg ok (ofNat_toNat_eq acc).symm


theorem float_start_refines (y0 tm cy : Std.U64) :
    float_start y0 tm cy = ok (BitVec.ofNat 64 (Floats.startOf y0.toNat tm.toNat cy.toNat)) := by
  unfold float_start Floats.startOf
  rw [float_max_refines]
  refine (ok_bind _ _).trans ?_
  rw [float_max_refines, ofNat_lit 64 _ (fl_maxN_lt y0.isLt tm.isLt)]


theorem float_avail_refines (bfc_w l r : Std.U64) (hl : l.toNat ≤ Flex.freeCap)
    (hr : r.toNat ≤ Flex.freeCap) :
    float_avail bfc_w l r = ok (BitVec.ofNat 64 (Floats.availOf bfc_w.toNat l.toNat r.toNat)) := by
  have hs := fl_sum2 hl hr
  unfold float_avail Floats.availOf
  rw [add_ok l r hs, ok_bind]
  by_cases hlt : l.toNat + r.toNat < bfc_w.toNat
  · have hsl : l.toNat ≤ bfc_w.toNat := Nat.le_trans (Nat.le_add_right _ _) (Nat.le_of_lt hlt)
    have hb : bfc_w.toNat - l.toNat < 2 ^ 64 := Nat.lt_of_le_of_lt (Nat.sub_le _ _) bfc_w.isLt
    have e2 : (BitVec.ofNat 64 (bfc_w.toNat - l.toNat)).toNat = bfc_w.toNat - l.toNat :=
      ofNat_lit 64 _ hb
    rw [if_pos ((gx_lt_ofNat_l _ hs bfc_w).mpr hlt), sub_ok bfc_w l hsl, ok_bind,
      sub_ok (BitVec.ofNat 64 (bfc_w.toNat - l.toNat)) r
        (by rw [e2]; exact Floats.le_sub_of_add_le' (by rw [Nat.add_comm]; exact Nat.le_of_lt hlt)),
      e2]
  · rw [if_neg (fun e => hlt ((gx_lt_ofNat_l _ hs bfc_w).mp e))]
    have hz : bfc_w.toNat - l.toNat - r.toNat = 0 :=
      Floats.avail_zero bfc_w.toNat l.toNat r.toNat (Nat.le_of_not_lt hlt)
    rw [hz]


theorem float_x_refines (left : Bool) (bfc_w inset w : Std.U64) (hi : inset.toNat ≤ Flex.freeCap)
    (hw : w.toNat ≤ Flex.freeCap) :
    float_x left bfc_w inset w =
      ok ((Floats.xOf left bfc_w.toNat inset.toNat w.toNat).1,
        BitVec.ofNat 64 (Floats.xOf left bfc_w.toNat inset.toNat w.toNat).2) := by
  have hs := fl_sum2 hi hw
  have e1 : (BitVec.ofNat 64 (inset.toNat + w.toNat)).toNat = inset.toNat + w.toNat :=
    ofNat_lit 64 _ hs
  unfold float_x
  cases left with
  | true => exact congrArg ok (congrArg (Prod.mk true) (ofNat_toNat_eq inset).symm)
  | false =>
      by_cases hle : inset.toNat + w.toNat ≤ bfc_w.toNat
      · have hx : Floats.xOf false bfc_w.toNat inset.toNat w.toNat =
            (true, bfc_w.toNat - (inset.toNat + w.toNat)) := if_pos hle
        rw [hx, add_ok inset w hs, ok_bind,
          if_pos ((gx_le_ofNat_l _ hs bfc_w).mpr hle),
          sub_ok bfc_w (BitVec.ofNat 64 (inset.toNat + w.toNat))
            (by rw [e1]; exact hle), ok_bind, e1]
        rfl
      · have hx : Floats.xOf false bfc_w.toNat inset.toNat w.toNat =
            (false, inset.toNat + w.toNat - bfc_w.toNat) := if_neg hle
        rw [hx, add_ok inset w hs, ok_bind,
          if_neg (fun e => hle ((gx_le_ofNat_l _ hs bfc_w).mp e)),
          sub_ok (BitVec.ofNat 64 (inset.toNat + w.toNat)) bfc_w
            (by rw [e1]; exact Nat.le_of_lt (Nat.lt_of_not_le hle)), ok_bind, e1]
        rfl


theorem float_line_top_refines (empty : Bool) (used avail w top bottom : Std.U64)
    (hu : used.toNat ≤ Flex.freeCap) (hw : w.toNat ≤ Flex.freeCap) :
    float_line_top empty used avail w top bottom =
      ok (BitVec.ofNat 64 (Floats.floatLineTop empty used.toNat avail.toNat w.toNat top.toNat
        bottom.toNat)) := by
  have hs := fl_sum2 hu hw
  unfold float_line_top Floats.floatLineTop
  cases empty with
  | true => exact congrArg ok (ofNat_toNat_eq top).symm
  | false =>
      by_cases hle : used.toNat + w.toNat ≤ avail.toNat
      · rw [add_ok used w hs, ok_bind, if_pos ((gx_le_ofNat_l _ hs avail).mpr hle),
          Bool.false_or, decide_eq_true hle]
        exact congrArg ok (ofNat_toNat_eq top).symm
      · rw [add_ok used w hs, ok_bind, if_neg (fun e => hle ((gx_le_ofNat_l _ hs avail).mp e)),
          Bool.false_or, decide_eq_false hle]
        exact congrArg ok (ofNat_toNat_eq bottom).symm


theorem float_shrink_fit_refines (min_c avail pref : Std.U64) :
    float_shrink_fit min_c avail pref =
      ok (BitVec.ofNat 64 (Floats.shrinkFit min_c.toNat avail.toNat pref.toNat)) := by
  have hm := fl_maxN_lt min_c.isLt avail.isLt
  unfold float_shrink_fit Floats.shrinkFit
  rw [float_max_refines]
  refine (ok_bind _ _).trans ?_
  by_cases h : Grid.maxN min_c.toNat avail.toNat ≤ pref.toNat
  · rw [if_pos ((gx_le_ofNat_l _ hm pref).mpr h)]
    unfold Floats.minN
    rw [if_pos h]
  · rw [if_neg (fun e => h ((gx_le_ofNat_l _ hm pref).mp e))]
    unfold Floats.minN
    rw [if_neg h]
    exact congrArg ok (ofNat_toNat_eq pref).symm


theorem float_bfc_root_refines (root floated abs_pos inline_block flow_root flex_item
    overflow_visible : Bool) :
    float_bfc_root root floated abs_pos inline_block flow_root flex_item overflow_visible =
      ok (Floats.bfcRoot root floated abs_pos inline_block flow_root flex_item
        overflow_visible) := by
  unfold float_bfc_root Floats.bfcRoot
  cases root <;> cases floated <;> cases abs_pos <;> cases inline_block <;> cases flow_root <;>
    cases flex_item <;> cases overflow_visible <;> rfl

theorem float_auto_height_refines (bfc_root : Bool) (content fb : Std.U64) :
    float_auto_height bfc_root content fb =
      ok (BitVec.ofNat 64 (Floats.autoHeight bfc_root content.toNat fb.toNat)) := by
  unfold float_auto_height Floats.autoHeight
  cases bfc_root with
  | false => exact congrArg ok (ofNat_toNat_eq content).symm
  | true =>
      rw [float_max_refines]
      rfl

theorem float_effective_refines (code : Std.U8) (disp_none abs_pos : Bool) :
    float_effective code disp_none abs_pos =
      ok (BitVec.ofNat 8 (Floats.floatEff code.toNat disp_none abs_pos)) := by
  unfold float_effective Floats.floatEff
  cases disp_none with
  | true => rfl
  | false =>
      cases abs_pos with
      | true => rfl
      | false =>
          by_cases h1 : code.toNat = 1
          · rw [if_pos ((fl_eq_iff (k := 1) code (by decide)).mpr h1), decide_eq_true h1,
              Bool.true_or]
            exact congrArg ok (ofNat_toNat_eq code).symm
          · rw [if_neg (fun e => h1 ((fl_eq_iff (k := 1) code (by decide)).mp e)),
              decide_eq_false h1, Bool.false_or]
            by_cases h2 : code.toNat = 2
            · rw [if_pos ((fl_eq_iff (k := 2) code (by decide)).mpr h2), decide_eq_true h2]
              exact congrArg ok (ofNat_toNat_eq code).symm
            · rw [if_neg (fun e => h2 ((fl_eq_iff (k := 2) code (by decide)).mp e)),
                decide_eq_false h2]
              rfl


theorem float_clear_effective_refines (code : Std.U8) (block_level : Bool) :
    float_clear_effective code block_level =
      ok (BitVec.ofNat 8 (Floats.clearEff code.toNat block_level)) := by
  unfold float_clear_effective Floats.clearEff
  cases block_level with
  | false => rfl
  | true =>
      by_cases h : code.toNat ≤ 3
      · rw [if_pos ((gx_le_ofNat_r code 3 (by decide)).mpr h), decide_eq_true h]
        exact congrArg ok (ofNat_toNat_eq code).symm
      · rw [if_neg (fun e => h ((gx_le_ofNat_r code 3 (by decide)).mp e)), decide_eq_false h]
        rfl

end MoliProofs
