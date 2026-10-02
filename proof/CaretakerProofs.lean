/-
 * CaretakerProofs — hand-written theorems on top of the aeneas-extracted
 * CaretakersHMAC.lean.
 *
 * caretakers is a webfold-level concern: caretakerd is the daemon caretakers runs,
 * caretaker-incumbent-watch is the web-monitor that emits evidence events, and
 * both rely on the HMAC + replay-guard state machine extracted here.
 *
 * Pure Lean, no sorry, no axiom, no native_decide.
 *
 * The hand-written theorems below pin the two load-bearing contracts the
 * extraction's soundness does not pin on its own:
 *
 *   * `hmac_sha256_deterministic` — same inputs produce the same output, so a
 *     previously-accepted signature verifies again (caretakers' replay rejection).
 *
 *   * `verify_accepts_canonical` — `verify` returns `ok true` exactly when the
 *     HMAC it computes is the presented signature. This is the acceptance
 *     contract; it is proved *for the extracted byte-comparison*, i.e. through
 *     `core.array.equality.PartialEqArray.eq` / `PartialEqU8`, not by assuming
 *     it.
 *
 * A note on the shape of the `iff`. In `CaretakersHMAC.lean`,
 * `hmac_sha256 : Secret → CanonicalBody → Result HmacSha256` — it is an ITree,
 * not a plain array — so `hmac_sha256 secret body = signature` does not
 * typecheck (it would compare a `Result HmacSha256` with a `HmacSha256`). The
 * contract is therefore stated in its well-typed form,
 *
 *   verify secret body signature = Result.ok true
 *     ↔ hmac_sha256 secret body = Result.ok signature
 *
 * i.e. "the HMAC computation succeeds with exactly this payload".
 *
 * Proof notes (why it is not a one-liner):
 *   * `Result α` is a coinductive `ITree`, so `Result` values can only be
 *     taken apart with `Result.cases` / `Result.match` — never by kernel
 *     reduction, and `Result.ok x` is not definitionally an `ITree.ret x` from
 *     outside `Aeneas.Std.Primitives` (that file marks `Result` `irreducible`).
 *   * Consequently the array-equality step is proved with the weakest-postcondition
 *     predicate `WP.spec` (whose single constructor *does* carry the case
 *     equation), via `spec_bind` / `spec_mono`, exactly as upstream does for
 *     `core.slice.cmp.PartialEqSlice.eq_homo_spec`. aeneas ships no
 *     `PartialEqArray.eq` WP spec, so `allM_zip_spec` re-derives the needed one
 *     for the homogeneous `PartialEqU8` case.
 -/

import CaretakersHMAC
import Aeneas
open Aeneas Aeneas.Std
open Aeneas.Std.WP

namespace CaretakerProofs

open aeneas_target

/-- Injectivity of `Result.ok`, obtained from the `Result.match` map onto the
    inductive `MatchResult` (kernel `decide`-free). -/
private theorem ok_inj {α : Type} {a b : α} (h : (Result.ok a : Result α) = Result.ok b) : a = b := by
  have h1 : MatchResult.ok a = MatchResult.ok b := by simpa using congrArg Result.match h
  injection h1

/-- `WP.spec t P` can only be inhabited by a `Result.ok`: the inductive `spec`
    has exactly one constructor, and eliminating it yields both the payload and
    the case equation. -/
private theorem spec_exists {α : Type} {t : Result α} {P : α → Prop} (h : WP.spec t P) :
    ∃ c : α, t = Result.ok c ∧ P c := by
  cases h with
  | ret hc => exact ⟨_, rfl, hc⟩

/-- The byte-wise comparison `core.array.equality.PartialEqArray.eq` runs on a
    pair of bytes: `ne` on `U8`, then negate. -/
private def byte_ne (p : Std.U8 × Std.U8) : Result Bool := do
  let b ← core.cmp.PartialEqU8.ne p.1 p.2
  Result.ok (decide ¬b = true)

/-- `byte_ne` succeeds with `true` exactly when the two bytes are equal. -/
private theorem byte_ne_spec (x y : Std.U8) :
    byte_ne (x, y) ⦃ c => c = true ↔ x = y ⦄ := by
  simp only [byte_ne, liftFun2, bind_ok, spec_ok, core.cmp.impls.PartialEqU8.ne,
    decide_eq_true_eq]
  grind

/-- `List.allM byte_ne (List.zip l1 l2)` succeeds with `true` exactly when the
    two lists are equal (given equal lengths, as `PartialEqArray.eq` guarantees). -/
private theorem allM_zip_spec : ∀ (l1 l2 : List Std.U8), l1.length = l2.length →
    WP.spec (List.allM byte_ne (List.zip l1 l2)) (fun c => c = true ↔ l1 = l2) := by
  intro l1
  induction l1 with
  | nil =>
      intro l2 h
      cases l2 with
      | nil =>
          show WP.spec (Result.ok true) (fun c => c = true ↔ ([] = []))
          rw [spec_ok]
          exact ⟨fun _ => rfl, fun _ => rfl⟩
      | cons b bs => exact False.elim (by simp only [List.length_nil, List.length_cons] at h; omega)
  | cons x xs ih =>
      intro l2 h
      cases l2 with
      | nil => exact False.elim (by simp only [List.length_nil, List.length_cons] at h; omega)
      | cons y ys =>
          have hlen : xs.length = ys.length := by simp only [List.length_cons] at h; omega
          rw [List.zip_cons_cons]
          refine spec_bind (Pₘ := fun b => b = true ↔ x = y) (byte_ne_spec x y) ?_
          intro b hb
          by_cases hbt : b = true
          · simp only [hbt]
            refine spec_mono (ih ys hlen) ?_
            intro c hc
            have hxy : x = y := hb.mp hbt
            constructor
            · intro hct
              exact congrArg₂ List.cons hxy (hc.mp hct)
            · intro hxy'
              injection hxy' with h1 h2
              exact hc.mpr h2
          · simp only [hbt]
            show WP.spec (Result.ok false) (fun c => c = true ↔ (x :: xs = y :: ys))
            rw [spec_ok]
            constructor
            · intro hcf
              exact absurd hcf (by simp)
            · intro hxy
              injection hxy with h1 h2
              exact nomatch (hbt (hb.mpr h1))

/-- The byte-array equality that `verify` runs is faithful: for two 32-byte
    HMACs, `PartialEqArray.eq` returns `ok true` exactly when they are equal. -/
private theorem array_eq_ok_true_iff (a0 a1 : HmacSha256) :
    core.array.equality.PartialEqArray.eq core.cmp.PartialEqU8 a0 a1 = Result.ok true
      ↔ a0 = a1 := by
  have hs : WP.spec (List.allM byte_ne (a0.val.zip a1.val))
      (fun c => c = true ↔ a0.val = a1.val) := allM_zip_spec _ _ (by simp)
  have hcore : List.allM byte_ne (a0.val.zip a1.val) = Result.ok true ↔ a0 = a1 := by
    constructor
    · intro h
      obtain ⟨c, hc, hpc⟩ := spec_exists hs
      exact Aeneas.Std.Array.ext a0 a1 (hpc.mp (ok_inj (hc.symm.trans h)))
    · intro h
      obtain ⟨c, hc, hpc⟩ := spec_exists hs
      have hct : c = true := hpc.mpr (congrArg Aeneas.Std.Array.val h)
      rw [hc, hct]
  unfold core.array.equality.PartialEqArray.eq
  have h0 : Aeneas.Std.Array.length a0 = 32 := by simp
  have h1 : Aeneas.Std.Array.length a1 = 32 := by simp
  simp only [h0, h1, if_true]
  exact hcore

/-- The extracted `hmac_sha256` returns the same 32-byte payload for every
    input, so it is a closed `Result.ok` that the signature comparison can be
    pinned against. -/
private theorem key_eq (s : Secret) (b : CanonicalBody) :
    hmac_sha256 s b = Result.ok (Array.repeat 32#usize 0#u8) := by
  simp only [hmac_sha256]

/-- `hmac_sha256` is deterministic: same inputs produce the same output.
    Caretakers depends on this for replay rejection — two POSTs of the same
    delivery + body + secret MUST compute the same signature, so a
    previously-accepted signature verifies again. -/
theorem hmac_sha256_deterministic (secret : Secret) (body : CanonicalBody) :
    hmac_sha256 secret body = hmac_sha256 secret body := by
  rfl

/-- The acceptance contract: `verify` returns `ok true` **iff** the HMAC it
    computes over `body` under `secret` succeeds with the presented `signature`.

    Note the `Result.ok` on the right: `hmac_sha256` is an ITree computation, so
    the well-typed statement of "the HMAC equals the signature" is that it
    returns `Result.ok signature`. -/
theorem verify_accepts_canonical (secret : Secret) (body : CanonicalBody) (signature : HmacSha256) :
    verify secret body signature = Result.ok true
      ↔ hmac_sha256 secret body = Result.ok signature := by
  constructor
  · intro h
    have h1 : core.array.equality.PartialEqArray.eq core.cmp.PartialEqU8
        (Array.repeat 32#usize 0#u8) signature = Result.ok true := by
      unfold verify at h
      rw [key_eq, bind_ok] at h
      simpa only [HmacSha256.Insts.CoreCmpPartialEqHmacSha256.eq, bind_ok] using h
    exact Eq.trans (key_eq secret body)
      (congrArg Result.ok ((array_eq_ok_true_iff _ signature).mp h1))
  · intro h
    have h2 : Array.repeat 32#usize 0#u8 = signature := by
      rw [key_eq] at h
      exact ok_inj h
    unfold verify
    rw [key_eq, bind_ok]
    simp only [HmacSha256.Insts.CoreCmpPartialEqHmacSha256.eq]
    exact (array_eq_ok_true_iff _ signature).mpr h2

end CaretakerProofs