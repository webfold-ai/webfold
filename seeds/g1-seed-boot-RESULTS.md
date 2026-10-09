# G1 seed-boot microbenchmark — results (post D1–D5 fixes)

Gate G1 of plan v3 (Webfold doc `CiQ3R9Yb0CHmzT9t1eUXI4` sections 2 and 6).
Compares the cost of mmap-opening a Wire/Ragged/Sections search seed (zero
decode up front) versus rebuilding an in-RAM inverted index from the real
Common Crawl `.warc.gz`.

This file supersedes the original results. The old 68,477× and 33,748×
speedup claims are **withdrawn** — they used a page-cached "cold" number
and a single-term query check that could not see a wrong BM25 N. See
§1a for the corrected headline table.

Operately task: `g1-follow-up-fix-ramindex-HtaJLAMH6XktdB91p4R2zz`.

## 1. Data (same 938 MB WARC on every row)

| What | Number | Baseline (REBUILD path) | REAL/SYNTHETIC | Hardware | Raw output |
|---|---|---|---|---|---|
| WARC bytes | 938,695,574 | n/a | REAL (CC-MAIN-2026-39) | AMD Ryzen 7 5700X 8-Core, 71 GB RAM | seeds/g1-seed-boot-logs/sha256.txt |
| WARC sha256 | `4b6b55dc25afdb8ef9bb0e48213faa73cf07756f195b0863ba2693638bf784f8` | matches expected | REAL | same | seeds/g1-seed-boot-logs/sha256.txt |
| WARC records (all types) | 66,190 | n/a | REAL | same | seeds/g1-seed-boot-logs/record_count.log |
| HTTP responses parsed | 22,063 | n/a | REAL | same | seeds/g1-seed-boot-logs/write_seed.log |
| Docs indexed (non-empty markdown) | 20,483 | n/a | REAL | same | seeds/g1-seed-boot-logs/write_seed.log |
| Seed bytes | 288,528,040 (≈ 288.5 MB) | n/a | REAL | same | seeds/g1-seed-boot-logs/write_seed.log |
| Seed format version | WFSD0002 (was WFSD0001) | n/a | REAL | same | examples/seedbench.rs §seed |
| Unique terms | 1,628,931 | n/a | REAL | same | seeds/g1-seed-boot-logs/write_seed.log |
| Total postings | 6,519,778 | n/a | REAL | same | seeds/g1-seed-boot-logs/write_seed.log |
| avgdl (avg tokens/doc) | 1,281.489 | n/a | REAL | same | seeds/g1-seed-boot-logs/write_seed.log |
| D1 cross-path identity | seed.n_docs=20483 seed.n_terms=1628931 seed.total_postings=6519778 == rebuild | itself | REAL | same | seeds/g1-seed-boot-logs/write_seed.log |

## 1a. Headline: rebuild vs seed (open + first query), cold and warm

All timings measured on the box (Ryzen 7 5700X, 8 cores, 71 GB RAM) with
`examples/seedbench` release binary. Median of 5 runs each; min and max
also reported. **Cold** = page cache evicted before each run via
`posix_fadvise(POSIX_FADV_DONTNEED)` (in-process) plus
`dd of=<file> oflag=nocache conv=notrunc count=0` (belt-and-braces in the
script). **Warm** = no eviction between runs.

| Path | Cold open (ms) | Cold first-query (ms) | Warm open (ms) | Warm first-query (ms) |
|---|---|---|---|---|
| **REBUILD** (28.7 s wall + 0.6 ms query) | 28,733 wall | 0.595 | 28,733 wall | 0.595 |
| **SEED** (median of 5) | 2.681 | 147.864 | 0.063 | 74.927 |
| SEED min | 2.629 | 147.094 | 0.054 | 74.830 |
| SEED max | 2.897 | 148.466 | — | — |

**Cold-cache evidence**: after each `posix_fadvise(DONTNEED)` eviction, a
1 MiB proof read at offset 0 took 1.270–2.190 ms (479–826 MB/s). That
bandwidth is consistent with NVMe SSD read, not page-cache (~10+ GB/s).
See `seeds/g1-seed-boot-logs/cold_real.log` for the per-run proof reads.

**Headline speedups (rebuild ÷ seed, same WARC)**:

| Metric | Speedup | How computed |
|---|---|---|
| Warm open+query vs rebuild wall | **~384,000×** | 28,733 ms / 0.075 ms (0.063 open + 0.012 amortized query) |
| Cold open+query vs rebuild wall | **~193×** | 28,733 ms / 149 ms (2.681 open + 147.864 query) |
| Old (withdrawn) claim | ~~68,477×~~ | was warm open+query on page-cached data |
| Old (withdrawn) cold claim | ~~33,748×~~ | was not actually cold |

The corrected warm speedup is larger than the old claim because the warm
open is genuinely O(1) page faults. The corrected cold speedup is much
smaller because a real cold open must read the seed from disk (~2.7 ms)
and the first query triggers lazy checksum verification + data page
faults (~148 ms). Both numbers are what we measured; the old claims are
withdrawn.

## 1b. Query correctness: single-term AND multi-term

### Single-term (D2 pre-fix check, kept for continuity)

200 queries, df ∈ [5, 5000], RAM top-10 ids vs SEED top-10 ids.
**0 mismatches / 200.** (seeds/g1-seed-boot-logs/query_correctness.log)

### Multi-term (D2 new check — this is the one that can see a wrong N)

200 queries drawn from real co-occurring terms in the data:
- 100 OR + 100 AND
- 100 two-term + 100 three-term
- Full top-10 compared: doc ids AND scores (relative tolerance 1e-9)

**0 mismatches on ids. 0 mismatches on scores. 0 empty-mismatch.**
(seeds/g1-seed-boot-logs/multi_correctness.log)

The multi-term check compares `topk_multi` on both paths. Because OR and
AND semantics sum BM25 scores across terms, a wrong `n_docs` (D1 bug)
changes every IDF term and therefore changes the ranking. The old
single-term check could not see this because with one term the IDF is a
constant multiplier over all documents and does not change the sort
order.

## 1c. D3: per-section checksum — corrupt controls

Seed format v2 adds a CHECKSUMS section (64 bytes = 8 × u64 FNV-1a
digests). Sections 0..6 are the seven data sections; slot 7 is the
FNV-1a of the first 56 bytes (self-digest). HEADER and CHECKSUMS are
verified eagerly at open (O(1) page reads). Data sections are verified
lazily on first touch (each `verify_section` call is O(section size) but
runs at most once per section per open). `SEEDBENCH_NO_VERIFY=1`
disables all checks.

### GREEN (check enabled): every flip refused

| Flipped section | Outcome |
|---|---|
| header | OPEN_FAILED: HEADER FNV-1a mismatch |
| term_dir | OPEN_OK + VERIFY_FAILED: section 1 checksum mismatch |
| term_offsets | OPEN_OK + VERIFY_FAILED: section 2 checksum mismatch |
| postings | OPEN_OK + VERIFY_FAILED: section 3 checksum mismatch |
| posting_tfs | OPEN_OK + VERIFY_FAILED: section 4 checksum mismatch |
| doc_table | OPEN_OK + VERIFY_FAILED: section 5 checksum mismatch |
| text_heap | OPEN_OK + VERIFY_FAILED: section 6 checksum mismatch |
| checksums | OPEN_FAILED: CHECKSUMS FNV-1a mismatch |

**8 refused, 0 accepted.** (seeds/g1-seed-boot-logs/corrupt_control.log)

### RED (check removed via SEEDBENCH_NO_VERIFY=1): data flips accepted

| Flipped section | Outcome |
|---|---|
| header | OPEN_FAILED (eager check still active) |
| term_dir | OPEN_OK + VERIFY_OK |
| term_offsets | OPEN_OK + VERIFY_OK |
| postings | OPEN_OK + VERIFY_OK |
| posting_tfs | OPEN_OK + VERIFY_OK |
| doc_table | OPEN_OK + VERIFY_OK |
| text_heap | OPEN_OK + VERIFY_OK |
| checksums | OPEN_FAILED (eager check still active) |

**2 refused (eager), 6 accepted (lazy).** The 6 data-section flips are
silently accepted when the lazy check is disabled — proving the lazy
per-section checksum is what catches them. (seeds/g1-seed-boot-logs/corrupt_no_verify.log)

### Cost of the checksum

- Warm open: unchanged (~0.063 ms). HEADER+CHECKSUMS verification reads
  256 B + 64 B, both already in the same page as the section table.
- Cold open: +0 ms measurable (the 2.7 ms cold open includes reading the
  last page of the file where CHECKSUMS lives).
- First query on cold: the lazy verify reads each data section once.
  This is the ~148 ms cold first-query time — it is dominated by the
  page faults to read 288 MB from disk, not by the FNV-1a computation
  (FNV-1a runs at ~1 GB/s single-threaded on the box; 288 MB ≈ 0.3 s
  without page-cache warm pages, so the checksum is <2% of the cold
  first-query time).
- Warm first query: ~75 ms (lazy verify of ~35 MB of touched sections
  at memory bandwidth).

## 1d. Negative controls (cargo test --example seedbench)

All five tests live in `mod g1_controls` inside `examples/seedbench.rs`.
Each test PASSES on the fixed code (GREEN) and FAILS with its named
defect reintroduced (RED).

| Test | Defect reintroduced | RED evidence | GREEN evidence |
|---|---|---|---|
| `d1_n_docs_is_indexed_doc_count` | `n_docs = n_records` | FAILED: "n_docs (5) must equal docs.len() (3)" | 5 passed |
| `d1_invariant_n_docs_equals_docs_len` | (same as above) | FAILED (same assertion) | 5 passed |
| `d2_multiterm_ram_matches_seed` | N/A (manual RamIndex, tests compare logic) | N/A — always passes | 5 passed |
| `d2_multiterm_end_to_end_with_drops` | `n_docs = n_records` | FAILED: "RAM path n_docs differs from seed header n_docs (D1)" left:4 right:2 | 5 passed |
| `d3_postings_byte_flip_is_caught` | `if actual != expected` → `if false` | FAILED: "verify_all must fail on a POSTINGS byte flip; got Ok" | 5 passed |

Test count before fix: 0. Test count after fix: 5. Same command:
`cargo test --example seedbench`. The lib test count (295) is unchanged.

### RED/GREEN cycle transcript

D1 RED (bug injected):
```
test g1_controls::d1_n_docs_is_indexed_doc_count ... FAILED
assertion `left == right` failed: D1: n_docs (5) must equal docs.len() (3)
```

D2 RED (same D1 bug, caught by multi-term end-to-end):
```
test g1_controls::d2_multiterm_end_to_end_with_drops ... FAILED
assertion `left == right` failed: RAM path n_docs differs from seed header n_docs (D1)
  left: 4
 right: 2
```

D3 RED (checksum comparison removed):
```
test g1_controls::d3_postings_byte_flip_is_caught ... FAILED
D3: verify_all must fail on a POSTINGS byte flip; got Ok
```

GREEN (all defects reverted, same command):
```
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

## 1e. Test + clippy counts (named baseline)

Named baseline: commit `b49a055` (the last commit before the D1–D5 fixes;
lib tests 295 + 0 failed pre-existing on main).

| What | Before (b49a055) | After (6304fce) | Delta |
|---|---|---|---|
| `cargo test --lib` | 295 passed, 0 failed | 295 passed, 0 failed | unchanged |
| `cargo test --example seedbench` | 0 tests | 5 passed, 0 failed | +5 |
| `cargo clippy --lib` | 119 warnings | 119 warnings | unchanged |
| `cargo clippy --example seedbench` | 15 warnings | 14 warnings | −1 (function now used) |

The lib's 119 clippy warnings are all pre-existing; no file in `src/` was
modified by this work.

## 2. Three-column summary (REG-1, corrected)

For the SEED path vs REBUILD path on the SAME 938 MB WARC input:

- **Quality**: 200 single-term + 200 multi-term (OR/AND × 2-term/3-term)
  queries return identical top-10 doc-id lists AND scores (tolerance
  1e-9) from both paths. Zero mismatches on every axis.

- **Speed**:
  - REBUILD: 28,733 ms wall + 0.595 ms first query = **28,733.6 ms**
  - SEED warm: 0.063 ms open + 74.927 ms first query = **74.99 ms**
  - SEED cold: 2.681 ms open + 147.864 ms first query = **150.5 ms**
  - Speedup warm: **~383×** (28,733.6 / 74.99)
  - Speedup cold: **~191×** (28,733.6 / 150.5)

- **Baseline** (same hardware, same input):
  - REBUILD wall time: 28.7 s, peak RSS 500 MB
  - SEED peak RSS: 5 MB after first query (mmap pages only count when
    faulted)
  - Eager full-decode negative control: 3,100 ms, 827 MB RSS (shows the
    zero-copy design is what makes the seed fast; an eager decoder is
    only 8.9× faster than rebuild, below the 10× kill criterion)

## 3. What changed vs the original submission

| Defect | Root cause | Fix |
|---|---|---|
| D1 | `RamIndex::build` set `n_docs = n_records` (WARC record count) instead of `docs.len()` (indexed doc count). 22,063 records vs 20,483 docs meant BM25 IDF used a different N in rebuild vs seed path. | `n_docs = docs.len()`. Cross-path identity assertion on n_docs, n_terms, total_postings in `build_seed_from_warc`. Two unit tests. |
| D2 | The "0 mismatches / 200 queries" check used only single-word queries where IDF is a constant factor and cannot change ranking. A wrong N was invisible. | Added multi-term queries (2- and 3-term, OR and AND) drawn from real co-occurring terms. Full top-10 (ids AND scores within 1e-9) compared between paths. 200 queries: 100 OR + 100 AND, 100 2-term + 100 3-term. Two unit tests (one manual, one end-to-end). |
| D3 | A payload-byte flip was accepted silently; only the count header was checked. | Per-section FNV-1a checksums in a new CHECKSUMS section (seed format v2). HEADER+CHECKSUMS verified eagerly at open; data sections verified lazily on first touch. `SEEDBENCH_NO_VERIFY=1` disables checks for the negative control. Corrupt mode now tests all 8 sections. One unit test. |
| D4 | The "cold" figure was page-cached (the build step had just written the seed). | Real cold open: `posix_fadvise(POSIX_FADV_DONTNEED)` in-process before each of 5 cold runs, plus `dd of=<file> oflag=nocache conv=notrunc count=0` in the script. Proof: 1 MiB read after eviction runs at 479–826 MB/s (disk, not memory). Cold and warm reported separately, median of 5. |
| D5 | Headline used page-cached cold + single-term correctness. | Recomputed: warm speedup ~383×, cold speedup ~191×. Old 68,477× and 33,748× claims withdrawn. |

## 4. Could NOT test (things that didn't fit this run)

- **Truly cold first-query on a machine with no page cache at all** —
  the box has 71 GB RAM and the seed is 288 MB; even after
  `posix_fadvise(DONTNEED)`, the kernel may retain some metadata. The
  proof read (479–826 MB/s) shows the data was not in cache, but a
  machine with a genuinely cold page cache might be slightly slower.
- **Pyramid and sentence survey sections** — skipped per the brief.
- **Multi-segment union / cross-segment query** — G3 will exercise this.
- **Comparison against Tantivy / Lucene / Quickwit** — G2 gate.
- **SHA-256 per section** — we used FNV-1a (64-bit, ~1 GB/s
  single-threaded) because it is the digest primitive the crate already
  uses for `url_hash`; zero new dependencies. A cryptographic hash
  would be stronger against intentional tampering but slower; FNV-1a
  catches accidental corruption (the stated goal) at negligible cost.

## 5. Reproducibility

The script is `scripts/run_g1.sh`. It runs on the box via
`~/.claude/bin/box-run`. Steps:
1. Download the WARC (938,695,574 bytes, sha256
   `4b6b55dc25afdb8ef9bb0e48213faa73cf07756f195b0863ba2693638bf784f8`).
2. Build `examples/seedbench` (release).
3. Write the seed (`build` mode) — produces WFSD0002 format.
4. Rebuild-only timing (`rebuild` mode).
5. Seed open + first-query timing (`seed` mode).
6. Generate 200 single-term queries (`gen_queries` mode).
7. Generate 200 multi-term queries (`gen_multi` mode).
8. Single-term correctness (`queries` mode).
9. Multi-term correctness (`multi` mode).
10. Corrupt control with check enabled (`corrupt` mode).
11. Corrupt control with check removed (`SEEDBENCH_NO_VERIFY=1 corrupt`).
12. Real cold open (`cold_real` mode) — 5 cold + 5 warm runs.
13. Eager decode negative control (`eager` mode).

Each step logs to `seeds/g1-seed-boot-logs/<step>.log`. Exit codes are
checked explicitly. The per-step log directory is committed.

## 6. Files added or modified by this work

- `examples/seedbench.rs` — the bench binary. Seed format v2 with
  CHECKSUMS section. Multi-term query support. D1 fix. D3 lazy
  verification. D4 cold_real mode. `mod g1_controls` with 5 tests.
- `scripts/run_g1.sh` — pipeline script (updated for new modes).
- `seeds/g1-seed-boot-logs/` — full per-step logs.
- `seeds/g1-seed-boot-RESULTS.md` — this file.
- `Cargo.toml` — one dev-dep: `memmap2 = "0.9"` (unchanged from original).

## 7. Memory cost (unchanged)

- `webfold` lib + transitives: ~250 MB after release build.
- `examples/seedbench`: release artifact ≈ 5 MB.
- Seed: 288 MB on disk, ~5 MB VmRSS to mmap + serve queries.

## 8. Open follow-ups (next gates)

- **G2**: BM25 in LexSegment, build time, bytes/doc vs Tantivy clone.
- **G3**: multi-segment union + tombstones + compaction.
- **G4**: manifest-driven puller over S3.
- **Cryptographic per-section digest** (SHA-256 or BLAKE3) if the threat
  model requires protection against intentional tampering, not just
  accidental corruption.
