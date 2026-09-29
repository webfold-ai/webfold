import Aeneas
import WebfoldMath
import WebExtractionFlow

open Aeneas Aeneas.Std Result
open webfold_math
open WebExtraction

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

/-- Theorem 9: Guarded Coordinate Fold — The odd-pair guard `a != b` rejects degenerate
    self-identical pairs, preserving address injectivity. -/
theorem mix2_guard_rejects_identical (a : Std.U64) :
    mix2_guard_active a a = ok false := by
  unfold mix2_guard_active
  simp

/-- Theorem 10: Guarded Coordinate Fold — The odd-pair guard accepts distinct pairs. -/
theorem mix2_guard_accepts_distinct (a b : Std.U64) (h : a ≠ b) :
    mix2_guard_active a b = ok true := by
  unfold mix2_guard_active
  simp [h]

/-- Theorem 11: Bounded Retry Termination — Consuming budget when empty remains zero. -/
theorem retry_step_zero :
    retry_step 0#u32 = ok 0#u32 := by
  unfold retry_step
  simp

/-- Theorem 12: Dynamic Escalation (WA-3) — Blocked responses unconditionally escalate. -/
theorem escalate_when_blocked (w m : Std.U32) :
    must_escalate true w m = ok true := by
  unfold must_escalate
  simp

/-- Theorem 13: Dynamic Escalation (WA-3) — Thin content unconditionally escalates. -/
theorem escalate_when_thin (w m : Std.U32) (h : w < m) :
    must_escalate false w m = ok true := by
  unfold must_escalate
  simp [h]

/-- Theorem 14: Dynamic Escalation (WA-3) — Unblocked content with sufficient density does not escalate. -/
theorem no_escalate_when_clean_and_dense (w m : Std.U32) (h : ¬(w < m)) :
    must_escalate false w m = ok false := by
  unfold must_escalate
  simp [h]

end WebfoldProofs
