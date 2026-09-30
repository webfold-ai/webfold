import WebfoldMath
import WebExtractionFlow

open WebfoldModel WebfoldModel.Std Result
open webfold_math
open WebExtraction

namespace WebfoldProofs

/-- Constructive remainder identity; avoids the axioms in the generic simp lemma. -/
private theorem mod_of_lt {a b : Nat} (h : a < b) : a % b = a := by
  cases a with
  | zero => rfl
  | succ a => exact if_neg (Nat.not_le_of_gt h)

/-- Theorem 1: Template Frequency Accumulation is Commutative.
    For any block frequency counts `a` and `b`, accumulation is strictly order-independent:
    `template_freq_add a b = template_freq_add b a`. -/
theorem template_freq_add_comm (a b : Std.U32) :
    template_freq_add a b = template_freq_add b a := by
  exact congrArg (fun n => ok (BitVec.ofNat 32 n)) (Nat.add_comm a.toNat b.toNat)

/-- Theorem 2: Template Frequency Accumulation has Identity 0.
    Adding 0 leaves the block frequency count unchanged:
    `template_freq_add a 0 = ok a`. -/
theorem template_freq_add_zero (a : Std.U32) :
    template_freq_add a 0#u32 = ok a := by
  apply congrArg Result.ok
  apply BitVec.eq_of_toNat_eq
  exact mod_of_lt a.isLt

/-- Theorem 3: Complementary content/chrome decisions.
    The chrome filter and content retention filters are strictly orthogonal projections:
    no block can be simultaneously retained as content and classified as boilerplate chrome. -/
theorem chrome_content_orthogonal (freq min_pages : Std.U32) :
    (is_chrome freq min_pages = ok true) ↔ (keep_content freq min_pages = ok false) := by
  constructor
  · intro h
    have ge : min_pages.toNat ≤ freq.toNat := of_decide_eq_true (Result.ok.inj h)
    exact congrArg Result.ok (decide_eq_false (Nat.not_lt_of_ge ge))
  · intro h
    have nlt : ¬ freq.toNat < min_pages.toNat := of_decide_eq_false (Result.ok.inj h)
    exact congrArg Result.ok (decide_eq_true (Nat.le_of_not_gt nlt))

/-- Theorem 4: SSRF Invariant — Loopback (127.0.0.0/8) is unconditionally rejected. -/
theorem ssrf_loopback_blocked (o1 : Std.U8) :
    is_safe_public_ipv4 127#u8 o1 = ok false := by
  rfl

/-- Theorem 5: SSRF Invariant — Cloud Metadata (169.254.0.0/16) is unconditionally rejected. -/
theorem ssrf_cloud_metadata_blocked :
    is_safe_public_ipv4 169#u8 254#u8 = ok false := by
  rfl

/-- Theorem 6: SSRF Invariant — Private RFC 1918 (10.0.0.0/8) is unconditionally rejected. -/
theorem ssrf_rfc1918_10_blocked (o1 : Std.U8) :
    is_safe_public_ipv4 10#u8 o1 = ok false := by
  rfl

/-- Theorem 7: SSRF Invariant — Private RFC 1918 (192.168.0.0/16) is unconditionally rejected. -/
theorem ssrf_rfc1918_192_blocked :
    is_safe_public_ipv4 192#u8 168#u8 = ok false := by
  rfl

/-- Theorem 8: The content-tag sentinel 0 is not classified as a drop tag. -/
theorem content_tag_not_dropped :
    is_drop_tag 0#u8 = ok false := by
  rfl

/-- Theorem 9: Guard predicate — equal coordinates are rejected. This is not hash injectivity. -/
theorem mix2_guard_rejects_identical (a : Std.U64) :
    mix2_guard_active a a = ok false := by
  exact congrArg (fun b => ok (!b)) (decide_eq_true (Eq.refl a))

/-- Theorem 10: Guarded Coordinate Fold — The odd-pair guard accepts distinct pairs. -/
theorem mix2_guard_accepts_distinct (a b : Std.U64) (h : a ≠ b) :
    mix2_guard_active a b = ok true := by
  exact congrArg (fun b => ok (!b)) (decide_eq_false h)

/-- Theorem 11: Retry boundary — consuming budget when empty remains zero. -/
theorem retry_step_zero :
    retry_step 0#u32 = ok 0#u32 := by
  rfl

/-- Theorem 12: Dynamic Escalation (WA-3) — Blocked responses unconditionally escalate. -/
theorem escalate_when_blocked (w m : Std.U32) :
    must_escalate true w m = ok true := by
  rfl

/-- Theorem 13: Dynamic Escalation (WA-3) — Thin content unconditionally escalates. -/
theorem escalate_when_thin (w m : Std.U32) (h : w < m) :
    must_escalate false w m = ok true := by
  exact congrArg Result.ok (decide_eq_true h)

/-- Theorem 14: Dynamic Escalation (WA-3) — Unblocked content with sufficient density does not escalate. -/
theorem no_escalate_when_clean_and_dense (w m : Std.U32) (h : ¬(w < m)) :
    must_escalate false w m = ok false := by
  exact congrArg Result.ok (decide_eq_false h)

/-- The runtime/model counter contract is explicitly modular at the u32 boundary. -/
theorem frequency_rollover : template_freq_add 4294967295#u32 1#u32 = ok 0#u32 := rfl

/-- Checked arithmetic preserves Rust's failure branches rather than silently wrapping. -/
theorem checked_byte_add_overflow :
    Std.checkedAdd 255#u8 1#u8 = Result.fail Error.integerOverflow := rfl

theorem checked_byte_sub_underflow :
    Std.checkedSub 0#u8 1#u8 = Result.fail Error.integerOverflow := rfl

theorem retry_one : retry_step 1#u32 = ok 0#u32 := rfl

/-- The checked addition in ASCII normalization cannot overflow on its guarded branch. -/
theorem ascii_lowercase_total (b : Std.U8) : ∃ value, to_lowercase_ascii b = ok value := by
  cases (inferInstance : Decidable (65#u8 ≤ b)) with
  | isFalse lower => exact ⟨b, if_neg lower⟩
  | isTrue lower =>
    cases (inferInstance : Decidable (b ≤ 90#u8)) with
    | isFalse upper => exact ⟨b, (if_pos lower).trans (if_neg upper)⟩
    | isTrue upper =>
      refine ⟨BitVec.ofNat 8 (b.toNat + 32), ?_⟩
      apply (if_pos lower).trans
      apply (if_pos upper).trans
      apply if_pos
      exact Nat.add_lt_add_right (Nat.lt_of_le_of_lt upper (by decide : 90 < 224)) 32

end WebfoldProofs
