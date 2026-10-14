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

end MoliProofs
