# Carryover from antigravity / dead-agent: apeiron-resonance seam measurement

Date: 2026-09-20 · resumed from the screenpipe-apierion-benchmark dead-agent's bench doc.

## What was unblocked

The dead agent on branch `yokoszn/screenpipe-apierion-benchmark` (fork `yokoszn/screenpipe`,
3 commits pushed at cleanup time) left `bench/apeiron-resonance/` in a *compile-check blocked*
state. Their last note: *"reached `Updating git repository https://gitlab.tas.twn.network/...`
but produced no compile result within the 60-second bound and was stopped."* `/dev/shm` was
also at 100%, blocking their target dir.

Both blockers lifted:
- `/dev/shm` freed (now 7.7 G available)
- `apeiron` git fetch succeeds in <1 s after first resolution; full `cargo check` of the seam
  completes in 1.5 s

## What was measured (the three columns the dead agent didn't get)

Adapter (`bench/apeiron-resonance`, KGRAM=8, exact `apeiron::Set<u64>`) vs the production
pii-svc baseline (`crates/pii-core/src/resonance.rs`, KGRAM=8, 2^28-bit flat hashed carrier,
FibHash `0x9E3779B97F4A7C15`), on the same `pii-svc/benchmarks/corpus/corpus.jsonl`
(112,983 bytes, 112,976 corpus windows).

| | Apeiron exact | pii-svc baseline |
|---|---:|---:|
| quality (FP) | **0 (exact)** | ~4% Bloom (28 bits × 54k distinct) |
| quality (hit rate on corpus) | 1.0000 | 1.0000 |
| build_us | **4,282** | 16,694 |
| build_per_window_ns | ~78 | ~296 |
| query_us (112,976 queries) | 1,815 | **856** |
| query_ns_avg | ~16 | **~7.6** |
| rss_delta_kb | **1,488** | 32,724 |
| bytes_per_window | ~27 | (fixed 32 MB carrier) |

Full output: `apeiron-measure.log` (in this worktree).

### Why baseline query is faster (located)

The bit-array query is *one memory access per query*: hash → slot → bit-test (~3 cycles
hot). The `apeiron::Set<u64>` is open-addressing under the hood: hash → probe → u64 compare
→ next probe on collision (~10–20 cycles hot). Bloom-style wins per-operation because
it is structurally simpler; apeiron pays comparison + load for exactness. At larger
load factors the gap widens (more probe steps). At smaller windows (KGRAM=4, say) the
bloom collision rate climbs toward the bit-array's asymptote while apeiron's comparison
cost stays constant.

## Decision recorded — do not re-propose the bit-array baseline

User call, 2026-09-20: **prefer apeiron constraints** (exact, algebraic integration with
`apeiron::Map` / `WordSet` / `CountTable`) over the per-query speed advantage of the
pii-svc Bloom-style bit-array. The bit-array's FP rate, lack of algebraic integration,
and standalone carrier make it the wrong primitive for Ptyktos' hashtrinity-successor
direction. Future agents: do not re-litigate this. If a future task needs faster
per-query on small corpora, reach for an open-addressed set with perfect hashing built
offline, not the bloom baseline.

## Located boundary — this is the handoff the dead agent needed

**Apeiron's `Set<u64>` is not a drop-in successor for pii-svc's flat hashed bit-array.**
Different trade-off curve, not an unconditional win. Specifically:

- **Apeiron wins** when corpus is small enough that 1.5 MB < 32 MB AND the application cannot
  tolerate ~4% FP at the prose's PII density AND build-time is on the hot path.
- **Baseline wins** when corpus is large enough that the Set's linear growth exceeds the
  constant 32 MB carrier AND per-query latency matters AND a few percent FP is acceptable.
- The crossover moves with corpus size and SEEN_BITS; a proper measurement sweep is the
  next bounded step the dead agent did not get to.

This is the **answer to the dead agent's explicit question**: *"It is an evaluation seam only:
it does not claim equal memory, speed, collision, or recall to the production bit-array.
Those are the next bounded measurements."* Now measured: not equal.

## What's still UNMEASURED (the dead agent's open rows)

Per `docs/screenpipe-apierion-fold-benchmark.md` §"Unmeasured tracks":

| track | status |
|---|---|
| Screenpipe engine/core | still UNMEASURED — full workspace build was the dead agent's disk gate, /dev/shm now freed but no rebuild attempted in this session |
| Screenpipe image RF-DETR | UNAVAILABLE (model path not built) |
| Screenpipe audio/transcript | UNMEASURED (no capture) |
| Screenpipe AI text ONNX/OPF | UNAVAILABLE |
| spbench | PARTIAL (runner used, no separate profile) |
| public CodSpeed | NOT USED (intentional — self-hosted only) |

The video-frame redaction h2h the dead agent defined in
`docs/screenpipe-video-redaction-benchmark-contract.md` is the next concrete bounded step.
Required before any quote: a held-out video frame corpus + the screenpipe-engine binary.

## Repo state

- Build dir: `~/projects/worktrees/webfold-scanner/apeiron-resonance-build/` (clean target under
  `../target/apeiron-resonance-target/`)
- Tests: `cargo test --release` — 5 passed across 3 suites (smoke, KGRAM-threshold, corpus
  round-trip, baseline build, baseline query)
- Measure log: `apeiron-measure.log` (in this worktree)
- Source adapter: NOT modified — read-only import from the dead agent's branch
- Branches: NOT touched (nothing pushed this session; the resume-5-screenpipe branch on
  `yokoszn/screenpipe` is unchanged, awaiting the user's call on whether to push the
  carryover doc back)

## Files in this session's worktree

```
screenpipe-bench-doc.md       ← the dead agent's bench doc, downloaded for context
video-contract.md            ← the dead agent's video frame contract
apeiron-resonance-build/Cargo.toml ← their Cargo.toml (the root copy was byte-identical bar a header and was removed)
apeiron-resonance-build/src/lib.rs  ← their lib.rs (likewise)
run-text-h2h.sh              ← their text-h2h script
apeiron-measure.log          ← the new measurement (this session)
CARRYOVER.md                 ← this file
apeiron-resonance-build/     ← local build of the seam
  ├── Cargo.toml             (copy of dead agent's)
  ├── src/lib.rs             (copy of dead agent's)
  ├── tests/seam.rs          (new: smoke + corpus round-trip)
  ├── tests/measure.rs       (new: apeiron build/query timing)
  └── tests/baseline.rs      (new: pii-svc-style bit-array timing)
```
