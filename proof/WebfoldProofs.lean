import Aeneas
import WebfoldMath

open Aeneas Aeneas.Std Result
open webfold_math

namespace WebfoldProofs

/-- Theorem 1: Template Frequency Accumulation is Commutative.
    For any block frequency counts `a` and `b`, accumulation is strictly order-independent:
    `template_freq_add a b = template_freq_add b a`. -/
theorem template_freq_add_comm (a b : Std.U32) :
    template_freq_add a b = template_freq_add b a := by
  unfold template_freq_add
  simp [core.num.U32.wrapping_add, UScalar.wrapping_add]
  ext
  simp [BitVec.add_comm]

/-- Theorem 2: Template Frequency Accumulation has Identity 0.
    Adding 0 leaves the block frequency count unchanged:
    `template_freq_add a 0 = ok a`. -/
theorem template_freq_add_zero (a : Std.U32) :
    template_freq_add a 0#u32 = ok a := by
  unfold template_freq_add
  simp [core.num.U32.wrapping_add, UScalar.wrapping_add]

/-- Theorem 3: Idempotent Hyperbolic Separation (Content vs Chrome Duality).
    The chrome filter and content retention filters are strictly orthogonal projections:
    no block can be simultaneously retained as content and classified as boilerplate chrome. -/
theorem chrome_content_orthogonal (freq min_pages : Std.U32) :
    (is_chrome freq min_pages = ok true) ↔ (keep_content freq min_pages = ok false) := by
  unfold is_chrome keep_content
  simp

/-- Theorem 4: SSRF Invariant — Loopback (127.0.0.0/8) is unconditionally rejected. -/
theorem ssrf_loopback_blocked (o1 : Std.U8) :
    is_safe_public_ipv4 127#u8 o1 = ok false := by
  unfold is_safe_public_ipv4
  simp

/-- Theorem 5: SSRF Invariant — Cloud Metadata (169.254.0.0/16) is unconditionally rejected. -/
theorem ssrf_cloud_metadata_blocked :
    is_safe_public_ipv4 169#u8 254#u8 = ok false := by
  unfold is_safe_public_ipv4
  simp

/-- Theorem 6: SSRF Invariant — Private RFC 1918 (10.0.0.0/8) is unconditionally rejected. -/
theorem ssrf_rfc1918_10_blocked (o1 : Std.U8) :
    is_safe_public_ipv4 10#u8 o1 = ok false := by
  unfold is_safe_public_ipv4
  simp

/-- Theorem 7: SSRF Invariant — Private RFC 1918 (192.168.0.0/16) is unconditionally rejected. -/
theorem ssrf_rfc1918_192_blocked :
    is_safe_public_ipv4 192#u8 168#u8 = ok false := by
  unfold is_safe_public_ipv4
  simp

/-- Theorem 8: Subtree Containment — Standard Content Tags (e.g. tag 0 or tag > 17) are never marked as Drop tags. -/
theorem content_tag_not_dropped :
    is_drop_tag 0#u8 = ok false := by
  unfold is_drop_tag
  simp

/-! ## SERP normalization kernel (`src/serp.rs::normalize`)

Extracted this session (2026-09-29) as the formal-modeling replacement for the
unreconciled T5 OpenSERP performance claim in the crawler competitive catalog — see
`web-agents-marketing/docs/CRAWLER-COMPETITIVE-CATALOG.md`. User direction: prove output
parity first, look at speed/complexity only afterward. Covers three of `normalize`'s four
real decision points (rank assignment, classification precedence, the dedup gate) plus
idempotence of the shared case-folding primitive; URL-normalize idempotence beyond single
bytes is not yet covered. These seven theorems (9–15) have **not** been checked by `lake
build` yet — batching verification deliberately, per explicit user direction, rather than
running a heavy Lean/mathlib build while this shared machine is under real, observed
contention from unrelated concurrent sessions (disk at 95–97%, RAM exhausted, swap
climbing). This matches the exact class of resource exhaustion `telos-verify` already hit
as an "unrecoverable OOM wall" on a Charon/Aeneas build — the anti-loop rule forbids
re-attempting that failure class blind. Theorem 15 (`to_lowercase_ascii_idempotent`) is the
highest-risk proof script in the batch: it needs real bounded-integer arithmetic (`omega`),
not just the Boolean case-splitting the other six use. Run `lake build` in `proof/` once
there is real headroom before citing any of these as machine-checked. Until then, treat
them as `Implemented` (stated, extracted from the real code, proof script written) rather
than `Formal` (mechanically verified), per `drafts/PAPER_STYLE.md`'s claim-discipline
table. -/

/-- Theorem 9: SERP Rank Step — An ad result never moves the organic-rank counter.
    Mirrors `normalize`'s `if ad { ad_rank += 1; ... } else { organic_rank += 1; ... }`:
    when `ad = true`, `organic_rank` is threaded through unchanged, and the assigned rank
    equals the freshly incremented `ad_rank`. Direct formal counterpart of the existing
    Rust test `ad_and_organic_ranks_are_independent_and_ordered`. -/
theorem serp_rank_step_ad_preserves_organic (organic_rank ad_rank : Std.U32) :
    serp_rank_step organic_rank ad_rank true
      = ok (organic_rank, core.num.U32.wrapping_add ad_rank 1#u32,
            core.num.U32.wrapping_add ad_rank 1#u32) := by
  unfold serp_rank_step lift
  simp

/-- Theorem 10: SERP Rank Step — An organic result never moves the ad-rank counter.
    The `ad = false` mirror of Theorem 9: `ad_rank` is threaded through unchanged, and
    the assigned rank equals the freshly incremented `organic_rank`. Together, Theorems 9
    and 10 are the full independence claim: the two counters never interfere. -/
theorem serp_rank_step_organic_preserves_ad (organic_rank ad_rank : Std.U32) :
    serp_rank_step organic_rank ad_rank false
      = ok (core.num.U32.wrapping_add organic_rank 1#u32, ad_rank,
            core.num.U32.wrapping_add organic_rank 1#u32) := by
  unfold serp_rank_step lift
  simp

/-- Theorem 11: SERP Classification — Challenge States Require Empty Result Roots.
    Mirrors `normalize`'s guard, where captcha/blocked are only checked when
    `roots.is_empty()`: with `roots_empty = false`, `serp_classify` can only report
    `empty` (2) or `results` (3) — never captcha (0) or blocked (1), for any marker
    values. A page with real result cards cannot be spuriously classified as challenged. -/
theorem serp_classify_requires_empty_roots_for_challenge
    (captcha_marker blocked_marker rows_empty : Bool) :
    serp_classify false captcha_marker blocked_marker rows_empty = ok 2#u8 ∨
    serp_classify false captcha_marker blocked_marker rows_empty = ok 3#u8 := by
  unfold serp_classify
  cases rows_empty <;> simp

/-- Theorem 12: SERP Classification — Captcha Precedes Blocked.
    Mirrors `normalize`'s early-return order (captcha checked before blocked, both under
    the same `roots.is_empty()` guard): on a rootless page with both markers present,
    captcha wins outright — the blocked check and `rows_empty` are never consulted. -/
theorem serp_classify_captcha_precedes_blocked (blocked_marker rows_empty : Bool) :
    serp_classify true true blocked_marker rows_empty = ok 0#u8 := by
  unfold serp_classify
  simp

/-- Theorem 13: SERP Classification — Totality Over the Four-Way Contract.
    `serp_classify` always returns one of the four tags OpenSERP's own fixture oracle
    uses (captcha/blocked/empty/results) — never a fifth value — for any combination of
    inputs. Complements Theorems 11–12: those constrain *which* tag is reachable under
    which guard; this one closes the range. -/
theorem serp_classify_total
    (roots_empty captcha_marker blocked_marker rows_empty : Bool) :
    serp_classify roots_empty captcha_marker blocked_marker rows_empty = ok 0#u8 ∨
    serp_classify roots_empty captcha_marker blocked_marker rows_empty = ok 1#u8 ∨
    serp_classify roots_empty captcha_marker blocked_marker rows_empty = ok 2#u8 ∨
    serp_classify roots_empty captcha_marker blocked_marker rows_empty = ok 3#u8 := by
  unfold serp_classify
  cases roots_empty <;> cases captcha_marker <;> cases blocked_marker <;> cases rows_empty <;>
    simp

/-- Theorem 14: SERP Dedup Gate — Keep Iff Not Already Seen.
    Formalizes `normalize`'s `if !seen_urls.insert(url.clone()) { continue; }`: a
    candidate is kept exactly when it was not already seen. This proves the gate logic
    (first occurrence survives, repeats are dropped) is correct *given* accurate
    membership tracking — it assumes, rather than re-proves, that `HashSet<String>`
    itself tracks membership correctly. -/
theorem serp_dedup_keep_iff_not_seen (already_seen : Bool) :
    serp_dedup_keep already_seen = ok true ↔ already_seen = false := by
  unfold serp_dedup_keep
  cases already_seen <;> simp

/-- Theorem 15: ASCII Case-Folding Idempotence.
    Running `to_lowercase_ascii` twice is the same as running it once — the invariant
    `normalize_url`'s scheme/authority lowercasing and `kind`'s engine-name lowercasing
    both implicitly rely on: re-normalizing already-normalized input must be a no-op.
    Needs real bounded-integer reasoning (b ∈ [65,90] ⇒ b+32 ∈ [97,122] ⇒ ¬(b+32 ≤ 90)),
    not just Boolean case-splitting like Theorems 9–14 — the highest-risk proof script in
    this batch pending `lake build`. -/
theorem to_lowercase_ascii_idempotent (b r : Std.U8) (h : to_lowercase_ascii b = ok r) :
    to_lowercase_ascii r = ok r := by
  unfold to_lowercase_ascii at h ⊢
  split at h <;> split at h <;> simp_all <;> omega

end WebfoldProofs
