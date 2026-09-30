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
7. `cidr_host_roundtrip` — CIDR host index injective ⇒ distinct addresses per block.
8. `shard_in_range` / `shard_owns_self` — worker shards partition the index space
   (total function into `[0, workers)`, each index owned once; zero coordination).
9. `probe_ip_roundtrip` / `probe_port_roundtrip` — ip×port grid linearization is
   a bijection (round-trips when `port_i < n_ports`).
10. `classify_syn_ack_open` / `classify_rst_closed` / `classify_silent_filtered`
    — TCP result classification is total and deterministic: exactly one of
    open/closed/filtered, SYN-ACK first.
11. `retry_absorbing` — no attempt past `max`; `retry_measure_decreases` —
    `retries_left` strictly decreases while retrying ⇒ the retry loop terminates.
12. `backoff_le_cap` — capped exponential backoff never exceeds the cap.

Numerically confirmed for the address-plane set too: CIDR host round-trip over
1000 hosts across aligned/unaligned bases; shard cover across 1/2/7/16/64
workers over 100k indices; grid round-trip over an ip×port sample. And for the
probe-lifecycle set: classification exhaustive over all four (syn_ack, rst)
inputs; retry measure strictly decreasing for every `attempt < max` up to 50;
backoff ≤ cap and monotone over 40 attempts.
