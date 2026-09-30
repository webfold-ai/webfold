# Scanner kernel proof status

`scan_algebra.rs` is the clean-room algebraic kernel for the scanner
(`webfold-bench/peer-lanes/SCANNER-CLEANROOM-PLAN.md`). It models incumbent scan
logic and re-implements it on the apeiron odd-multiplier bijection + hashtrinity
address space; hashtrinity and apeiron are consumed unchanged.

## Pipeline
Same as the extraction kernel: `scan_algebra.rs` → charon → aeneas → `ScanMath.lean`
(generated), proven in `ScanProofs.lean`. Run `./regen.sh` on a host with the
charon+aeneas toolchain to (re)generate `ScanMath.lean`, then `lake build`.

## What is verified, and where
- **Rust kernel — compiled and executed.** Every property below was checked
  numerically (structured-sample and full-window sweeps), not just asserted:
  - `dedup_key` round-trips on ip/port/proto ⇒ injective (distinct observations,
    distinct hashtrinity addresses); no collision across the sample set.
  - `addr_step` is a bijection over a full `[0, N)` window (N = 200k checked): no
    two indices collide ⇒ complete coverage, no target scanned twice.
  - `syn_cookie` is stable for a target and changes with ip/port ⇒ replies are
    attributable with no per-target state.
  - `ODD_MULT` is odd.
- **Lean proofs — NOT machine-checked in this environment.** This container has
  no Lean/Aeneas toolchain, and `ScanMath.lean` is Aeneas-generated, so it is not
  committed pre-generated. `ScanProofs.lean` carries the theorem statements and
  in-idiom proofs (`unfold; simp`/`decide`), pending `regen.sh` + `lake build` on
  the toolchain host. Treat the Lean side as "stated, machine-check pending".

## Theorems (ScanProofs.lean)
1. `odd_mult_is_odd_holds` — permutation multiplier is odd.
2. `blocked_never_emitted` / `unblocked_is_emitted` — blocklist gate is absorbing.
3. `rate_absorbing_at_cap` — per-window count cannot exceed the cap.
4. `dedup_{ip,port,proto}_roundtrip` — dedup key is injective.
5. `syn_cookie_verifies` — stateless-SYN cookie round-trips.
6. `fp_match_unmatched_orthogonal` — fingerprint match/non-match are orthogonal.
