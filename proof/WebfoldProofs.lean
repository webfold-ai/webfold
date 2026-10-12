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

/-- Every input tuple produces a concrete result in the source-shared ARIA policy kernel. -/
theorem aria_policy_result_total
    (explicit_hidden aria_hidden_true include_aria_hidden : Bool) :
    ∃ suppressed,
      aria_hidden_suppressed explicit_hidden aria_hidden_true include_aria_hidden = ok suppressed := by
  refine ⟨explicit_hidden || (aria_hidden_true && !include_aria_hidden), ?_⟩
  cases explicit_hidden <;> cases aria_hidden_true <;> cases include_aria_hidden <;> rfl

/-- The default policy suppresses exactly explicit-hidden or ARIA-hidden input. -/
theorem aria_policy_default_matches_explicit_or_aria
    (explicit_hidden aria_hidden_true : Bool) :
    aria_hidden_suppressed explicit_hidden aria_hidden_true false =
      ok (explicit_hidden || aria_hidden_true) := by
  cases explicit_hidden <;> cases aria_hidden_true <;> rfl

/-- Explicit hidden state remains suppressing for every ARIA flag and policy. -/
theorem aria_policy_explicit_hidden_always_suppressed
    (aria_hidden_true include_aria_hidden : Bool) :
    aria_hidden_suppressed true aria_hidden_true include_aria_hidden = ok true := by
  cases aria_hidden_true <;> cases include_aria_hidden <;> rfl

/-- Opting into ARIA-hidden text still returns the independent explicit-hidden flag. -/
theorem aria_policy_include_returns_explicit_hidden
    (explicit_hidden aria_hidden_true : Bool) :
    aria_hidden_suppressed explicit_hidden aria_hidden_true true = ok explicit_hidden := by
  cases explicit_hidden <;> cases aria_hidden_true <;> rfl

/-- Concrete controls show both a recoverable ARIA-only case and a strict explicit-hidden case. -/
theorem aria_policy_nonvacuous :
    aria_hidden_suppressed false true false = ok true ∧
    aria_hidden_suppressed false true true = ok false ∧
    aria_hidden_suppressed true false true = ok true := by
  exact ⟨rfl, rfl, rfl⟩

/-- Zero is also a left identity for the extracted wrapping counter kernel. -/
theorem template_freq_add_zero_left (a : Std.U32) :
    template_freq_add 0#u32 a = ok a :=
  (template_freq_add_comm 0#u32 a).trans (template_freq_add_zero a)

/-- Associativity when the natural sum fits u32; no rollover is assumed away silently. -/
theorem template_freq_add_assoc_no_overflow (a b c : U32) (h : a.toNat + b.toNat + c.toNat < 2^32) :
    (do let ab ← template_freq_add a b; template_freq_add ab c) =
    (do let bc ← template_freq_add b c; template_freq_add a bc) := by
 apply congrArg Result.ok
 apply BitVec.eq_of_toNat_eq
 change ((a.toNat + b.toNat) % 2^32 + c.toNat) % 2^32 =
   (a.toNat + (b.toNat + c.toNat) % 2^32) % 2^32
 have hab : a.toNat + b.toNat < 2^32 :=
   Nat.lt_of_le_of_lt (Nat.le_add_right _ _) h
 have hbc : b.toNat + c.toNat < 2^32 :=
   Nat.lt_of_le_of_lt (Nat.le_add_left _ _) (by rw [← Nat.add_assoc]; exact h)
 rw [mod_of_lt hab, mod_of_lt hbc]
 exact congrArg (fun n => n % 2^32) (Nat.add_assoc _ _ _)

/-! ## SERP normalization kernel (`src/serp.rs::normalize`)

Covers three of `normalize`'s four decision points (rank assignment, classification
precedence, the dedup gate) plus idempotence of the shared case-folding primitive.
URL-normalize idempotence beyond single bytes is not covered. Theorems S1–S7 are
constructive: they typecheck against `Constructive` and use no axioms. -/

/-- Theorem S1: SERP Rank Step — An ad result never moves the organic-rank counter.
    Mirrors `normalize`'s `if ad { ad_rank += 1; ... } else { organic_rank += 1; ... }`:
    when `ad = true`, `organic_rank` is threaded through unchanged, and the assigned rank
    equals the freshly incremented `ad_rank`. Direct formal counterpart of the existing
    Rust test `ad_and_organic_ranks_are_independent_and_ordered`. -/
theorem serp_rank_step_ad_preserves_organic (organic_rank ad_rank : Std.U32) :
    serp_rank_step organic_rank ad_rank true
      = ok (organic_rank, core.num.U32.wrapping_add ad_rank 1#u32,
            core.num.U32.wrapping_add ad_rank 1#u32) := by
  rfl

/-- Theorem S2: SERP Rank Step — An organic result never moves the ad-rank counter.
    The `ad = false` mirror of Theorem S1: `ad_rank` is threaded through unchanged, and
    the assigned rank equals the freshly incremented `organic_rank`. Together, Theorems S1
    and 10 are the full independence claim: the two counters never interfere. -/
theorem serp_rank_step_organic_preserves_ad (organic_rank ad_rank : Std.U32) :
    serp_rank_step organic_rank ad_rank false
      = ok (core.num.U32.wrapping_add organic_rank 1#u32, ad_rank,
            core.num.U32.wrapping_add organic_rank 1#u32) := by
  rfl

/-- Theorem S3: SERP Classification — Challenge States Require Empty Result Roots.
    Mirrors `normalize`'s guard, where captcha/blocked are only checked when
    `roots.is_empty()`: with `roots_empty = false`, `serp_classify` can only report
    `empty` (2) or `results` (3) — never captcha (0) or blocked (1), for any marker
    values. A page with real result cards cannot be spuriously classified as challenged. -/
theorem serp_classify_requires_empty_roots_for_challenge
    (captcha_marker blocked_marker rows_empty : Bool) :
    serp_classify false captcha_marker blocked_marker rows_empty = ok 2#u8 ∨
    serp_classify false captcha_marker blocked_marker rows_empty = ok 3#u8 := by
  cases rows_empty with
  | false => exact Or.inr rfl
  | true => exact Or.inl rfl

/-- Theorem S4: SERP Classification — Captcha Precedes Blocked.
    Mirrors `normalize`'s early-return order (captcha checked before blocked, both under
    the same `roots.is_empty()` guard): on a rootless page with both markers present,
    captcha wins outright — the blocked check and `rows_empty` are never consulted. -/
theorem serp_classify_captcha_precedes_blocked (blocked_marker rows_empty : Bool) :
    serp_classify true true blocked_marker rows_empty = ok 0#u8 := by
  rfl

/-- Theorem S5: SERP Classification — Totality Over the Four-Way Contract.
    `serp_classify` always returns one of the four tags OpenSERP's own fixture oracle
    uses (captcha/blocked/empty/results) — never a fifth value — for any combination of
    inputs. Complements Theorems S3–S4: those constrain *which* tag is reachable under
    which guard; this one closes the range. -/
theorem serp_classify_total
    (roots_empty captcha_marker blocked_marker rows_empty : Bool) :
    serp_classify roots_empty captcha_marker blocked_marker rows_empty = ok 0#u8 ∨
    serp_classify roots_empty captcha_marker blocked_marker rows_empty = ok 1#u8 ∨
    serp_classify roots_empty captcha_marker blocked_marker rows_empty = ok 2#u8 ∨
    serp_classify roots_empty captcha_marker blocked_marker rows_empty = ok 3#u8 := by
  cases roots_empty <;> cases captcha_marker <;> cases blocked_marker <;> cases rows_empty <;>
    first
    | exact Or.inl rfl
    | exact Or.inr (Or.inl rfl)
    | exact Or.inr (Or.inr (Or.inl rfl))
    | exact Or.inr (Or.inr (Or.inr rfl))

/-- Theorem S6: SERP Dedup Gate — Keep Iff Not Already Seen.
    Formalizes `normalize`'s `if !seen_urls.insert(url.clone()) { continue; }`: a
    candidate is kept exactly when it was not already seen. This proves the gate logic
    (first occurrence survives, repeats are dropped) is correct *given* accurate
    membership tracking — it assumes, rather than re-proves, that `HashSet<String>`
    itself tracks membership correctly. -/
theorem serp_dedup_keep_iff_not_seen (already_seen : Bool) :
    serp_dedup_keep already_seen = ok true ↔ already_seen = false := by
  cases already_seen with
  | false => exact ⟨fun _ => rfl, fun _ => rfl⟩
  | true =>
    exact ⟨fun h => Bool.noConfusion (Result.ok.inj h), fun h => Bool.noConfusion h⟩

/-- Theorem S7: ASCII Case-Folding Idempotence.
    Running `to_lowercase_ascii` twice is the same as running it once — the invariant
    `normalize_url`'s scheme/authority lowercasing and `kind`'s engine-name lowercasing
    both implicitly rely on: re-normalizing already-normalized input must be a no-op.
    Needs real bounded-integer reasoning (b ∈ [65,90] ⇒ b+32 ∈ [97,122] ⇒ ¬(b+32 ≤ 90)),
    not just Boolean case-splitting like Theorems S1–S6. -/
theorem to_lowercase_ascii_idempotent (b r : Std.U8) (h : to_lowercase_ascii b = ok r) :
    to_lowercase_ascii r = ok r := by
  cases (inferInstance : Decidable (65#u8 ≤ b)) with
  | isFalse lower =>
    have hr : b = r := Result.ok.inj ((if_neg lower).symm.trans h)
    subst hr
    exact if_neg lower
  | isTrue lower =>
    cases (inferInstance : Decidable (b ≤ 90#u8)) with
    | isFalse upper =>
      have hr : b = r := Result.ok.inj (((if_pos lower).trans (if_neg upper)).symm.trans h)
      subst hr
      exact (if_pos lower).trans (if_neg upper)
    | isTrue upper =>
      have fits : b.toNat + (32#u8).toNat < 2 ^ 8 :=
        Nat.add_lt_add_right (Nat.lt_of_le_of_lt upper (by decide : 90 < 224)) 32
      have hr : BitVec.ofNat 8 (b.toNat + 32) = r :=
        Result.ok.inj ((((if_pos lower).trans (if_pos upper)).trans (if_pos fits)).symm.trans h)
      subst hr
      have big : 97 ≤ (BitVec.ofNat 8 (b.toNat + 32)).toNat := by
        show 97 ≤ (b.toNat + 32) % 2 ^ 8
        rw [mod_of_lt (show b.toNat + 32 < 2 ^ 8 from fits)]
        exact Nat.add_le_add_right lower 32
      have lower' : 65#u8 ≤ BitVec.ofNat 8 (b.toNat + 32) :=
        Nat.le_trans (by decide : 65 ≤ 97) big
      have upper' : ¬ BitVec.ofNat 8 (b.toNat + 32) ≤ 90#u8 :=
        fun le => absurd (Nat.le_trans big le) (by decide)
      exact (if_pos lower').trans (if_neg upper')
end WebfoldProofs
