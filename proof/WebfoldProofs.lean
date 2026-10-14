import WebfoldMath
import WebExtractionFlow

open WebfoldModel WebfoldModel.Std Result
open webfold_math
open WebExtraction

namespace WebfoldProofs

/-- Constructive remainder identity; avoids the propext-using generic simp lemma. -/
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
constructive: they typecheck against `Constructive` and use no extra assumptions. -/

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
/-! ## HTTP cache freshness (`src/http_cache/policy.rs`; kernels `cache_entry_stale`,
`cache_expires_at`)

The expiry instant is computed in milliseconds by the kernel. Callers saturate the
second-to-millisecond conversion of `max-age` and `Age` before the call. The proofs avoid
`simp`, `omega` and `rw` with iff lemmas, which introduce `propext`; the audit requires an
empty set of assumptions. -/

/-- Binding a successful result is function application. The generated `do` blocks reduce
    through this equation. -/
private theorem ok_bind {α β : Type} (x : α) (f : α → Result β) :
    (Bind.bind (ok x) f : Result β) = f x :=
  rfl

/-- Theorem C1: an entry is stale exactly when validation is forced, when it has no expiry,
    or when its expiry is at or before now. This is the whole freshness decision. -/
theorem cache_entry_stale_iff (has : Bool) (expires now : Std.U64) (force : Bool) :
    cache_entry_stale has expires now force = ok true ↔
      (force = true ∨ has = false ∨ expires ≤ now) := by
  cases force
  · cases has
    · exact ⟨fun _ => Or.inr (Or.inl rfl), fun _ => rfl⟩
    · constructor
      · intro h
        exact Or.inr (Or.inr (of_decide_eq_true (Result.ok.inj h)))
      · intro h
        rcases h with h | h | h
        · exact absurd h (by decide)
        · exact absurd h (by decide)
        · exact congrArg Result.ok (decide_eq_true h)
  · exact ⟨fun _ => Or.inl rfl, fun _ => rfl⟩

/-- Theorem C2: no entry is fresh past its expiry. At or after the expiry instant, an
    unforced entry with an expiry is stale. -/
theorem cache_no_fresh_past_expiry (expires now : Std.U64) (h : expires ≤ now) :
    cache_entry_stale true expires now false = ok true :=
  congrArg Result.ok (decide_eq_true h)

/-- Theorem C3: an unforced entry with an expiry is fresh exactly while now precedes the expiry. -/
theorem cache_fresh_iff_before_expiry (expires now : Std.U64) :
    cache_entry_stale true expires now false = ok false ↔ now < expires := by
  constructor
  · intro h
    have hn : ¬ expires ≤ now := of_decide_eq_false (Result.ok.inj h)
    exact BitVec.lt_def.mpr (Nat.lt_of_not_le (fun hle => hn (BitVec.le_def.mpr hle)))
  · intro h
    exact congrArg Result.ok
      (decide_eq_false (fun hle => Nat.not_le_of_lt (BitVec.lt_def.mp h) (BitVec.le_def.mp hle)))

/-- Theorem C4: forced validation makes every entry stale, whatever its expiry. -/
theorem cache_forced_stale (has : Bool) (expires now : Std.U64) :
    cache_entry_stale has expires now true = ok true := by
  cases has <;> rfl

/-- Theorem C5: an entry without an expiry is never reused without validation. -/
theorem cache_missing_expiry_stale (expires now : Std.U64) (force : Bool) :
    cache_entry_stale false expires now force = ok true := by
  cases force <;> rfl

/-- Theorem C6: when `max-age` is present, the `Expires` header is not read. -/
theorem cache_max_age_overrides_expires (now max_age date age : Std.U64) (has_date : Bool)
    (has_expires has_expires' : Bool) (expires expires' : Std.U64) :
    cache_expires_at now true max_age has_expires expires has_date date age =
      cache_expires_at now true max_age has_expires' expires' has_date date age := by
  rfl

/-- Theorem C7: `max-age=0` with no `Date` and no `Age` expires at the instant it was
    stored, whatever `Expires` says. -/
theorem cache_max_age_zero_expires_now (now : Std.U64) (has_expires : Bool) (expires : Std.U64) :
    cache_expires_at now true 0#u64 has_expires expires false 0#u64 0#u64 = ok (true, now) := by
  have hle : now.toNat ≤ 18446744073709551615 := Nat.le_of_lt_succ now.isLt
  have hroom : (18446744073709551615#u64 - now) =
      ok (BitVec.ofNat 64 (18446744073709551615 - now.toNat)) := by
    show Std.checkedSub _ _ = _
    unfold Std.checkedSub
    rw [if_pos (show now.toNat ≤ (18446744073709551615#64).toNat from hle)]
    rfl
  have hadd : now + 0#u64 = ok now := by
    show Std.checkedAdd _ _ = _
    unfold Std.checkedAdd
    rw [if_pos (show now.toNat + (0#u64).toNat < 2 ^ 64 from now.isLt)]
    exact congrArg Result.ok (BitVec.eq_of_toNat_eq (mod_of_lt now.isLt))
  have hz : (0#u64 ≤ BitVec.ofNat 64 (18446744073709551615 - now.toNat)) :=
    BitVec.le_def.mpr (Nat.zero_le _)
  have hclamp : cache_clamp_add now 0#u64 = ok now := by
    unfold cache_clamp_add
    rw [hroom, ok_bind]
    try dsimp only
    rw [if_pos hz, hadd]
  have hA : ¬ (false = true) := by decide
  have h1 : cache_apparent_age now false 0#u64 = ok 0#u64 := rfl
  have h2 : cache_max_u64 0#u64 0#u64 = ok 0#u64 := rfl
  have h3 : cache_sat_sub 0#u64 0#u64 = ok 0#u64 := rfl
  unfold cache_expires_at
  rw [h1, ok_bind, h2, ok_bind, if_neg hA, ok_bind]
  try dsimp only
  rw [if_pos (Eq.refl true), ok_bind]
  try dsimp only
  rw [if_pos (Eq.refl true), h3, ok_bind, hclamp, ok_bind]

/-- Theorem C8: a `max-age=0` response is stale at every instant at or after it was stored.
    It is never reused without revalidation. -/
theorem cache_max_age_zero_stale_later (stored later : Std.U64) (has_expires : Bool)
    (expires : Std.U64) (h : stored ≤ later) :
    (do let (has, x) ← cache_expires_at stored true 0#u64 has_expires expires false 0#u64 0#u64
        cache_entry_stale has x later false) = ok true := by
  rw [cache_max_age_zero_expires_now]
  exact cache_no_fresh_past_expiry stored later h

/-! ## WebMCP input validation (`src/webmcp/plan.rs`; kernels `webmcp_coerce_bool`,
`webmcp_values_unique`)

The kernels receive a classification of the JSON scalar. The classifier is production
code, and its exhaustive differential tests live in `src/webmcp/plan.rs`. -/

/-- Theorem W1: boolean coercion is total on its domain. Every classification yields one
    of the three tags 0 (reject), 1 (false) or 2 (true). -/
theorem webmcp_coerce_total (kind : Std.U8) (b : Bool) (number_class text_class : Std.U8) :
    webmcp_coerce_bool kind b number_class text_class = ok 0#u8 ∨
    webmcp_coerce_bool kind b number_class text_class = ok 1#u8 ∨
    webmcp_coerce_bool kind b number_class text_class = ok 2#u8 := by
  unfold webmcp_coerce_bool
  repeat' split
  all_goals first
    | exact Or.inl rfl
    | exact Or.inr (Or.inl rfl)
    | exact Or.inr (Or.inr rfl)

/-- Theorem W2: a JSON boolean coerces to itself. `true` gives 2 and `false` gives 1. -/
theorem webmcp_bool_agrees_json (number_class text_class : Std.U8) :
    webmcp_coerce_bool 0#u8 true number_class text_class = ok 2#u8 ∧
    webmcp_coerce_bool 0#u8 false number_class text_class = ok 1#u8 :=
  ⟨rfl, rfl⟩

/-- Theorem W3: the text tokens "true" and "1" coerce to true, and "false" and "0" to false.
    The classifier maps the case-insensitive spellings onto these two tokens. -/
theorem webmcp_bool_text_tokens (b : Bool) (number_class : Std.U8) :
    webmcp_coerce_bool 2#u8 b number_class 1#u8 = ok 2#u8 ∧
    webmcp_coerce_bool 2#u8 b number_class 2#u8 = ok 1#u8 ∧
    webmcp_coerce_bool 2#u8 b number_class 0#u8 = ok 0#u8 :=
  ⟨rfl, rfl, rfl⟩

/-- Theorem W4: numbers coerce only when integral. Zero is false, other integers are true,
    and a non-integral number is rejected. -/
theorem webmcp_bool_number_tokens (b : Bool) (text_class : Std.U8) :
    webmcp_coerce_bool 1#u8 b 1#u8 text_class = ok 1#u8 ∧
    webmcp_coerce_bool 1#u8 b 2#u8 text_class = ok 2#u8 ∧
    webmcp_coerce_bool 1#u8 b 0#u8 text_class = ok 0#u8 :=
  ⟨rfl, rfl, rfl⟩

/-- Theorem W5: every kind outside the scalar tags (3 and above: null, arrays, objects) is
    rejected. -/
theorem webmcp_coerce_rejects_non_scalar (kind : Std.U8) (b : Bool)
    (number_class text_class : Std.U8) (hk : 3 ≤ kind.toNat) :
    webmcp_coerce_bool kind b number_class text_class = ok 0#u8 := by
  have h0 : ¬ kind = 0#u8 := by
    intro h
    subst h
    revert hk
    decide
  have h1 : ¬ kind = 1#u8 := by
    intro h
    subst h
    revert hk
    decide
  have h2 : ¬ kind = 2#u8 := by
    intro h
    subst h
    revert hk
    decide
  unfold webmcp_coerce_bool
  rw [if_neg h0, if_neg h1, if_neg h2]

/-- Membership by structural recursion. The library's decision instance for `a ∈ l` goes
    through lemmas that depend on `propext`, which the audit does not accept. -/
def memTest {α : Type} [DecidableEq α] (a : α) : List α → Bool
  | [] => false
  | x :: xs => if a = x then true else memTest a xs

private theorem memTest_iff {α : Type} [DecidableEq α] (a : α) (l : List α) :
    memTest a l = true ↔ a ∈ l := by
  induction l with
  | nil => exact ⟨fun h => Bool.noConfusion (show false = true from h), fun h => nomatch h⟩
  | cons x xs ih =>
    rcases Decidable.em (a = x) with h | h
    · have hm : memTest a (x :: xs) = true := if_pos h
      exact ⟨fun _ => by rw [h]; exact List.Mem.head xs, fun _ => hm⟩
    · have hm : memTest a (x :: xs) = memTest a xs := if_neg h
      rw [hm]
      constructor
      · exact fun h' => List.Mem.tail x (ih.mp h')
      · intro hmem
        cases hmem with
        | head _ => exact absurd rfl h
        | tail _ hm' => exact ih.mpr hm'

/-- The number of distinct elements of a list: the set cardinality that `HashSet::len`
    reports for the scalars of a `values` list. -/
def distinctCount {α : Type} [DecidableEq α] : List α → Nat
  | [] => 0
  | a :: l => if memTest a l = true then distinctCount l else distinctCount l + 1

/-- A nodup cons from its parts, built from the `Pairwise` constructor. -/
private theorem nodup_cons_intro {α : Type} {a : α} {l : List α} (ha : ¬ a ∈ l)
    (hl : l.Nodup) : (a :: l).Nodup :=
  List.Pairwise.cons (fun _ hm h => ha (h ▸ hm)) hl

/-- The parts of a nodup cons, read from the `Pairwise` constructor. -/
private theorem nodup_cons_elim {α : Type} {a : α} {l : List α} (h : (a :: l).Nodup) :
    ¬ a ∈ l ∧ l.Nodup := by
  have h' : List.Pairwise (fun x y => x ≠ y) (a :: l) := h
  cases h' with
  | cons hne hl => exact ⟨fun hm => hne a hm rfl, hl⟩

theorem distinctCount_le {α : Type} [DecidableEq α] (l : List α) :
    distinctCount l ≤ l.length := by
  induction l with
  | nil => exact Nat.le_refl 0
  | cons a l ih =>
    have e : distinctCount (a :: l) =
        if memTest a l = true then distinctCount l else distinctCount l + 1 := rfl
    rcases Decidable.em (memTest a l = true) with ha | ha
    · rw [e, if_pos ha, List.length_cons]
      exact Nat.le_succ_of_le ih
    · rw [e, if_neg ha, List.length_cons]
      exact Nat.succ_le_succ ih

/-- The distinct count equals the length exactly when the list has no repeated element. -/
theorem distinctCount_eq_length_iff {α : Type} [DecidableEq α] (l : List α) :
    distinctCount l = l.length ↔ l.Nodup := by
  induction l with
  | nil => exact ⟨fun _ => List.nodup_nil, fun _ => rfl⟩
  | cons a l ih =>
    have e : distinctCount (a :: l) =
        if memTest a l = true then distinctCount l else distinctCount l + 1 := rfl
    rcases Decidable.em (memTest a l = true) with ha | ha
    · have hle := distinctCount_le l
      have ha' : a ∈ l := (memTest_iff a l).mp ha
      rw [e, if_pos ha, List.length_cons]
      constructor
      · intro h
        have hc : l.length + 1 ≤ l.length := h ▸ hle
        exact absurd hc (Nat.not_succ_le_self _)
      · intro h
        exact absurd ha' (nodup_cons_elim h).1
    · have ha' : ¬ a ∈ l := fun hm => ha ((memTest_iff a l).mpr hm)
      rw [e, if_neg ha, List.length_cons]
      constructor
      · intro h
        exact nodup_cons_intro ha' (ih.mp (Nat.succ.inj h))
      · intro h
        rw [ih.mpr (nodup_cons_elim h).2]

/-- Theorem W6: `values()` accepts a list exactly when no scalar repeats. The kernel compares
    the list length with the distinct count, both as u64 values. -/
theorem webmcp_values_accepts_iff_nodup {α : Type} [DecidableEq α] (l : List α)
    (hlen : l.length < 2 ^ 64) :
    webmcp_values_unique (BitVec.ofNat 64 l.length) (BitVec.ofNat 64 (distinctCount l)) =
      ok true ↔ l.Nodup := by
  have hdc : distinctCount l < 2 ^ 64 := Nat.lt_of_le_of_lt (distinctCount_le l) hlen
  have hinj : BitVec.ofNat 64 (distinctCount l) = BitVec.ofNat 64 l.length ↔
      distinctCount l = l.length := by
    constructor
    · intro h
      have h' : distinctCount l % 2 ^ 64 = l.length % 2 ^ 64 := congrArg BitVec.toNat h
      rw [mod_of_lt hdc, mod_of_lt hlen] at h'
      exact h'
    · intro h
      rw [h]
  unfold webmcp_values_unique
  constructor
  · intro h
    exact (distinctCount_eq_length_iff l).mp (hinj.mp (of_decide_eq_true (Result.ok.inj h)))
  · intro h
    exact congrArg Result.ok (decide_eq_true (hinj.mpr ((distinctCount_eq_length_iff l).mpr h)))

end WebfoldProofs
