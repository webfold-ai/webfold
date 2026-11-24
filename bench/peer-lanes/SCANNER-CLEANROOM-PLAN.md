# SCANNER-CLEANROOM-PLAN.md — Model the incumbents, prove the model, re-implement from our basis

Author: Clay Townsend, Liam Lloyd, Lucas Rose-Winters · September 2026

Companion to [`INTERNET-SCAN-LANE.md`](INTERNET-SCAN-LANE.md). Supersedes the
fork-sourcing framing this file carried in its first revision.

We are not forking any scanner. We **model the logic** of the incumbents
(RustScan, ZMap/masscan address iteration, ZGrab2 grab state, ZDNS resolution,
recog/nmap fingerprint matching) as an algebraic kernel, **prove the invariants
in Lean 4 via Aeneas**, and then **re-implement from the hashtrinity + apeiron
basis**. Because the shipped code derives from our own primitives and a
behaviour spec, an incumbent's copyleft licence (RustScan GPL, masscan AGPL,
IVRE GPL) governs *its* source, not ours — nothing of theirs is vendored,
forked, or transliterated. This is the same Rust-kernel → Aeneas → Lean pipeline
already in `bench/webfold/proof/` (`extract_algebra.rs` → `WebfoldMath.lean` →
`WebfoldProofs.lean`), extended to the scan surface.

**Provenance rule (clean-room discipline).** The Lean model is specified from
observable behaviour, public protocol specs (RFCs), and published algorithm
descriptions — not by mechanically transliterating GPL/AGPL source. Where an
incumbent's source is read to understand an algorithm, the model records *which
paper/RFC/behaviour* it encodes, not the source expression. A `MODEL-SOURCES.md`
ledger names, per kernel function, the public reference it was built from.

## 1. Why apeiron + hashtrinity are the right basis

The two hard problems in a mass scanner already have proven primitives in the
stack:

- **Address-space iteration.** masscan/ZMap don't scan `0.0.0.0 → 255.255…` in
  order; they walk the space in a permuted sequence so no network sees a burst,
  while still hitting every address exactly once. That is a **bijection over the
  address range**. apeiron's coordinate is exactly that: `a * PHI + b` with an
  odd golden-ratio multiplier is, by `apeiron/src/coord.rs`'s own note, "a
  bijection on `Z/2^64`". The permutation we need is a restriction of that
  bijection to the target range — and its bijectivity is *provable*, which a
  hand-rolled LCG's coverage is not.
- **Target / result space.** hashtrinity is "a `K → V` table where the key is
  its own address … one flat power-of-two array … deterministic layout." The
  scan target set, the dedup of `(ip, port, proto)` observations, and the
  result index are all `K → V` over an address that *is* the key. No separate
  hash map, no random seed, deterministic and replayable.

So the scanner is not a fork of RustScan; it is apeiron's bijection driving
hashtrinity's table, with a proven kernel between them.

## 2. Kernel functions to model + prove (`#![no_std]`, Aeneas-translatable)

Each becomes a small pure function in a `scan_algebra.rs`-style kernel, translated
by Aeneas, with the stated theorem in Lean. Shape mirrors `extract_algebra.rs`.

| Kernel fn | Models (incumbent) | Theorem to prove |
|---|---|---|
| `addr_perm(i, key, n)` | ZMap/masscan cyclic-group / Blackrock address permutation | **Bijection**: `addr_perm(·,key,n)` is a bijection on `[0,n)` ⇒ every target hit exactly once (complete coverage, no repeat). Built on apeiron's odd-multiplier bijection. |
| `blocklist_gate(addr, set)` | opt-out / bogon exclusion | **Absorbing filter**: a blocked addr is never emitted, for any permutation index (composes with `addr_perm` without a hole). |
| `rate_window(sent, t, cap)` | per-network rate limit | **Bound**: emitted count in any window ≤ `cap` (monotone, no overflow). |
| `syn_cookie(seq, ip, port)` | stateless SYN (masscan) — recognise our own replies without per-target state | **Round-trip**: `verify(reply) = true ⇔ reply answers a probe we sent`; collisionless under the guard, like apeiron's `mix2` odd-pair guard. |
| `dedup_key(ip, port, proto)` | result dedup | **Injective** into the hashtrinity address ⇒ no two distinct observations collide; idempotent re-insert. |
| `fp_match(banner, rule)` | recog / nmap-service-probes matching | **Determinism + orthogonality**: match is a pure function of (banner, rule set); a banner matches at most one product class per resolved priority (mirrors `chrome_content_orthogonal`). |

The invariants that matter operationally — *complete coverage*, *no target
scanned twice*, *blocked addresses never touched*, *rate never exceeded*, *no
result miscounted* — are exactly the ones above, and they are the ones a
formal model buys that a fork does not.

## 3. Pipeline (unchanged from bench/webfold/proof/)

1. Write the kernel as `#![no_std]` Rust (`scan_algebra.rs`), pure functions only.
2. `regen.sh`-style Aeneas pass → `ScanMath.lean`.
3. Prove the §2 theorems in `ScanProofs.lean` (same `import Aeneas` setup,
   `leanprover/lean4:v4.31.0`).
4. Production scanner re-implements each surface **calling the same kernel
   functions** the proofs cover — apeiron for `addr_perm`/`syn_cookie` guards,
   hashtrinity for `dedup_key`/result table, `transport` for the packet I/O,
   webfold for L7/DNS/TLS grab. The proven kernel is shared, not re-derived.
5. `MODEL-SOURCES.md` records, per kernel fn, the public spec/RFC/behaviour it
   encodes.

## 4. What each incumbent contributes (as a model source, not code)

| Incumbent | Licence | Contributes to the model | Code taken |
|---|---|---|---|
| ZMap / masscan | Apache / AGPL | address-permutation *idea*, stateless-SYN *idea* | none |
| RustScan | GPL-3.0 | batching / ulimit-aware concurrency *behaviour* | none |
| ZGrab2 | Apache (Go) | per-protocol grab state-machine *shapes* | none |
| ZDNS / hickory | Apache/MIT | resolver behaviour (we already have `dns.rs`) | none |
| recog | BSD-2 | fingerprint DB **as data** (BSD permits ingest) | XML corpus only |
| nmap-service-probes | NPSL | probe/response *format* as reference | none |
| JA4 (client) | BSD-3 | fingerprint construction from public spec | none |

recog is the one place we take a concrete artefact — its BSD-licensed
fingerprint XML — as **data** ingested into our pack format, which BSD allows
with attribution. Everything else is behaviour/spec in, our code out.

## 5. Guardrails (unchanged)

INTERNET-SCAN-LANE §0 still governs runtime: authorized ranges only,
banner/cert/fingerprint observation only (no credential attempts, no exploit
payloads, no vulnerability triggering), no licence-gated DB shipped, redaction
gate (CTI-6 / IS-6) on all persisted output. This document governs *how the
code is derived* (model + prove + re-implement from our basis); those rules
govern *what it may do*.
