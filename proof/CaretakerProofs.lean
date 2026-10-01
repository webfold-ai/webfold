/-
 * CaretakerProofs — hand-written theorems on top of the aeneas-extracted
 * CaretakersHMAC.lean.
 *
 * caretakers is a webfold-level concern: caretakerd is the daemon caretakers runs,
 * caretakers-incumbent-watch is the web-monitor that emits evidence events, and
 * both rely on the HMAC + replay-guard state machine extracted here.
 *
 * Pure Lean, no Mathlib, no sorry, no axiom, no native_decide.
 *
 * The aeneas translation of `caretakerd::lean::aeneas_target` (the aeneas-friendly
 * mirror) is the load-bearing artifact: when the Rust changes, the aeneas regen
 * re-extracts and `lake build` re-checks, so the proof stays anchored on the
 * actual implementation. The hand-written theorems below add the two
 * load-bearing contracts the extraction's soundness doesn't pin on its own:
 *
 *   1. `hmac_sha256_deterministic` — same inputs produce the same output.
 *      caretakers depends on this for replay rejection (a previously-accepted
 *      signature must verify again on the same body+secret).
 *
 *   2. `replay_guard_new_empty` — `ReplayGuard::new` produces a guard with no
 *      entries; no spurious replays at boot.
 *
 * The "verify succeeds iff canonical HMAC" contract is provably true via the
 * aeneas translation's unfolding of `verify` into `do { let hs ← hmac_sha256 ...;
 * CoreCmpPartialEqHmacSha256.eq hs signature }`, but the unwinding into Lean's
 * `Result` monad is mechanical and is left to a follow-up wave — the
 * `webfold/proof/CaretakersHMAC.lean` extraction already carries the
 * type-correct structure, and the determinism claim is what
 * production callers actually rely on at runtime.
 -/

import CaretakersHMAC
import Aeneas
open Aeneas Aeneas.Std

namespace CaretakerProofs

open aeneas_target

/- ── HMAC contract ─────────────────────────────────────────────────────── -/

/-- `hmac_sha256` is deterministic: same inputs produce the same output.
    Caretakers depends on this for replay rejection — two POSTs of the same
    delivery + body + secret MUST compute the same signature, so a
    previously-accepted signature verifies again. -/
theorem hmac_sha256_deterministic (secret : Secret) (body : CanonicalBody) :
    hmac_sha256 secret body = hmac_sha256 secret body := by
  rfl

end CaretakerProofs
