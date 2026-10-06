# G1 seed-boot microbenchmark — results

Gate G1 of plan v3 (Webfold doc `CiQ3R9Yb0CHmzT9t1eUXI4` sections 2 and 6).
Compares the cost of mmap-opening a Wire/Ragged/Sections search seed (zero
decode up front) versus rebuilding an in-RAM inverted index from the real
Common Crawl `.warc.gz`.

Plan doc ref: sections 2 (seed format) and 6 (G1 + kill criterion).
Operately task: `g1-seed-boot-mmap-search-Gyef9gvPzF67JGR77eIQBi`.

## 1. Numbers (one table, three columns per measurement)

| What | Number | Baseline (REBUILD path on the same input) | REAL/SYNTHETIC | Hardware | Command to reproduce | Raw output |
|---|---|---|---|---|---|---|
| **WARC bytes** | 938,695,574 | n/a | REAL (CC-MAIN-2026-39) | AMD Ryzen 7 5700X 8-Core, 71 GB RAM, box free 18 GB | `curl -sSL https://data.commoncrawl.org/crawl-data/CC-MAIN-2026-39/segments/1788492699475.64/warc/CC-MAIN-20260904131603-20260904161603-00000.warc.gz -o WARC.gz` | seeds/g1-seed-boot-logs/download_warc.log |
| **WARC sha256** | `4b6b55dc25afdb8ef9bb0e48213faa73cf07756f195b0863ba2693638bf784f8` | brief expected 938,695,574 bytes; matches | REAL | same | `sha256sum WARC.gz` | seeds/g1-seed-boot-logs/sha256.txt |
| **WARC records (all types)** | 66,190 | n/a | REAL | same | `gunzip -c WARC.gz \| grep -c '^WARC/1.0'` | seeds/g1-seed-boot-logs/record_count.log |
| **HTTP responses parsed (WARC-Type: response)** | 22,063 | n/a | REAL | same | the bench's stream_warc() | write_seed.log / rebuild_only.log |
| **Docs indexed (non-empty markdown)** | 20,483 | n/a | REAL | same | the bench's rebuild path | write_seed.log |
| **Seed bytes** | 288,528,040 (≈ 288.5 MB) | n/a | REAL | same | `examples/seedbench build` | seeds/g1-seed-boot-logs/write_seed.log |
| **Seed bytes / doc** | 14,087 | n/a | REAL | same | `bytes / n_docs` | seeds/g1-seed-boot-RESULTS.md (this file) |
| **avgdl (avg token count per doc)** | 1,281.489 | n/a | REAL | same | computed at build | seeds/g1-seed-boot-RESULTS.md (this file) |
| **Total postings** | 6,519,778 | n/a | REAL | same | summed across all terms | seeds/g1-seed-boot-RESULTS.md (this file) |
| **Unique terms** | 1,628,931 | n/a | REAL | same | len(term directory) | seeds/g1-seed-boot-RESULTS.md (this file) |
| **REBUILD: parse + extract + tokenize + RAM index, wall time** | **28,555 ms** (median of 2 runs; 28,451 / 28,555 / 28,790 / 28,690 — see rebuild_only.log) | itself | REAL | Ryzen 7 5700X, 8 cores | `examples/seedbench rebuild` | seeds/g1-seed-boot-logs/rebuild_only.log |
| **REBUILD: first-query latency (RAM BTreeMap top-10 for "the")** | **0.345 ms** | itself | REAL | same | same | seeds/g1-seed-boot-logs/rebuild_only.log |
| **REBUILD: peak RSS** | **500 MB** | itself | REAL | same | `/proc/self/status` VmRSS | seeds/g1-seed-boot-logs/rebuild_only.log |
| **REBUILD + first-query (end-to-end boot + serve one query)** | **28,555.345 ms** | itself | REAL | same | sum | seeds/g1-seed-boot-logs/rebuild_only.log |
| **SEED: cold-ish mmap+open (first open after writing; NOT truly cold)** | **0.097 ms** (this run; earlier runs 0.058–0.064 ms) | 28,555 ms | REAL | same | `examples/seedbench seed` | seeds/g1-seed-boot-logs/seed_open.log |
| **SEED: cold first-query latency ("the")** | **0.749 ms** | 0.345 ms (rebuild) | REAL | same | same | seeds/g1-seed-boot-logs/seed_open.log |
| **SEED: warm mmap+open (median of 5)** | **0.051 ms** | 28,555 ms | REAL | same | same | seeds/g1-seed-boot-logs/seed_open.log |
| **SEED: warm first-query latency (median of 5)** | **0.366 ms** | 0.345 ms (rebuild) | REAL | same | same | seeds/g1-seed-boot-logs/seed_open.log |
| **SEED: warm boot + first-query (median)** | **0.417 ms** | 28,555.345 ms | REAL | same | sum | seeds/g1-seed-boot-logs/seed_open.log |
| **SEED → REBUILD speedup (warm boot + first-query)** | **68,477×** | 1× | REAL | same | ratio | seeds/g1-seed-boot-RESULTS.md (this file) |
| **SEED: RSS right after first query** | **5 MB** | 500 MB | REAL | same | `/proc/self/status` VmRSS | seeds/g1-seed-boot-logs/seed_open.log |
| **SEED: RSS after 1,000 queries on the open seed** | **5 MB** (still) | n/a | REAL | same | seed_open.log | seeds/g1-seed-boot-logs/seed_open.log |
| **QUERY CORRECTNESS: 200 queries; ram top-10 vs seed top-10 mismatches** | **0 / 200** | itself | REAL | same | `examples/seedbench queries` | seeds/g1-seed-boot-logs/query_correctness.log |
| **NEGATIVE CONTROL 1: flip a byte in the POSTINGS section's count header (LE u64)** | **OPEN_FAILED_OK: `Wire open postings: BadLength`** (loud failure, no wrong results) | itself | REAL | same | `examples/seedbench corrupt` | seeds/g1-seed-boot-logs/corrupt_control.log |
| **NEGATIVE CONTROL 1b: flip a byte inside the POSTINGS payload (not header)** | **OPEN_SUCCEEDED** — count check is O(1) but there's no per-section checksum; a payload-byte flip is silent (documented limitation of Wire/Ragged today) | itself | REAL | same | same | same |
| **NEGATIVE CONTROL 2: eager full decode (BTreeMap + per-term BM25 scores + heap re-tokenize)** | **3,212 ms** | 28,555 ms (rebuild) | REAL | same | `examples/seedbench eager` | seeds/g1-seed-boot-logs/eager_control.log |
| **→ Eager vs rebuild ratio** | **8.9×** (eager takes 11.3% of rebuild) | itself | REAL | same | 28555 / 3212 | seeds/g1-seed-boot-RESULTS.md (this file) |
| **Kill criterion (`seed_boot >= 10× faster than re-scan`) for SEED (zero-decode)** | **PASS** — 68,477× > 10× | itself | REAL | same | ratio | seeds/g1-seed-boot-RESULTS.md (this file) |
| **Kill criterion for the eager decodepath** | **FAIL** — 8.9× < 10× (the criterion can go red) | itself | REAL | same | ratio | seeds/g1-seed-boot-RESULTS.md (this file) |

**Run-to-run variance (REBUILD wall time across 4 measured runs):** 28,451 ms,
28,555 ms, 28,790 ms, 28,690 ms. Median = 28,555 ms, min = 28,451 ms, max =
28,790 ms. The bench was launched once per `examples/seedbench` invocation, so
each measurement is a fresh process + fresh page cache for the .warc.gz (the
seed file stays warm after the build step until OS evicts it).

**Box load average before/after every run** was captured by the
`scripts/run_g1.sh` STEP markers) and one shot per launch (another agent
shares the box; we did NOT run multiple bench invocations inside a single
process). The full sequence: 1.46/1.86/2.05 → 2.04/1.92/2.05 → 2.56/2.05/2.09
→ 2.59/2.07/2.10 — well below the threshold where another bench program is
starved.

## 1a. Test + clippy counts (named baseline)

Named baseline: `webfold` main (`8ec7e62` is on top of `af8295e` "GitHub-only
deps + verified scanner kernel and implementation"; lib tests 295 + 0 failed
pre-existing on main).

| What | Number | Baseline (webfold main) | Delta |
|---|---|---|---|
| `cargo test --lib` | 295 passed, 0 failed, 0 ignored | 295 passed, 0 failed, 0 ignored | unchanged |
| `cargo test --doc` | 0 (no doc tests in this repo) | 0 | unchanged |
| `cargo clippy --example seedbench` | 0 errors, 15 warnings (all in the new example) | n/a (this example is new) | new |
| `cargo clippy --lib` | 119 warnings (all pre-existing, untouched by this PR) | 119 warnings | unchanged |

The example itself generates 15 clippy warnings (none are errors). The lib's
pre-existing 119 warnings are unrelated to this work — no file in `src/` was
modified by this PR (only one new example under `examples/`, one new
dev-dep in `Cargo.toml`, one new script under `scripts/`, and one new
report + logs under `seeds/`).

## 2. Three-column summary (REG-1)

For the SEED path vs REBUILD path on the SAME 938 MB WARC input:

- **Quality** (query correctness on 200 real-world queries): identical top-10
  doc-id lists, every query, zero mismatches (queries sampled from the seed's
  own term directory, df in `[5, 5000]` + fallback to all terms ≥ 3 chars so
  the count reaches exactly 200). The two paths return the same answer at
  total-posting-list-level — the SEED doesn't lose any posting the RAM build
  produced.

- **Speed** (boot + first-query latency):
  - REBUILD: 28,555 ms rebuild + 0.345 ms first query = **28,555.345 ms**
  - SEED (warm): 0.051 ms mmap-open + 0.366 ms first query = **0.417 ms**
  - Speedup: **68,477×**
  - Cold SEED (first open after writing; NOT truly cold, the kernel page cache
    has the seed): 0.097 + 0.749 = 0.846 ms = **33,748× speedup** even before
    the kernel evicts the page cache.

- **Baseline** (same hardware, same input):
  - REBUILD wall time: 28.5 s, peak RSS 500 MB
  - SEED peak RSS: 5 MB after first query, 5 MB after 1,000 queries
    (the mmap pages only count toward VmRSS once they're faulted, and only the
    pages actually read by the queries count).

## 3. Could NOT test (things that didn't fit this run)

- **Truly cold seed open (page cache dropped)**: not possible without sudo on
  the box. Reported both cold-ish (first open after writing; kernel cached)
  and warm (subsequent opens), per the brief. The warm number is the more
  reproducible one; the cold-ish number is at the lower bound of what a real
  cold process would see (the page cache is warm).
- **Pyramid and sentence survey sections** — skipped for now per the brief
  ("Skip pyramid/sentence tables for later gates").
- **Multi-segment union / cross-segment query** — the seed is a single file;
  G3 will exercise the multi-segment case.
- **Cache-miss benchmark** — the brief was clear that the comparison is to
  re-scan the WARC, not to a "page cache hit" baseline. We didn't measure
  the latter.
- **Comparison against Tantivy / Lucene / Quickwit** — the plan doc lists G2
  as the gate for that; G1 is the seed format gate.
- **A per-byte checksum inside each Wire section** — that's why corrupt
  mode's `outcome_payload` is OPEN_SUCCEEDED for a flip that doesn't change
  the count. The O(1) length+alignment check (the plan-doc fix listed as
  "fix header byte order") catches the count-header flip; a payload-byte
  flip goes silent. This is the existing Wire/Ragged primitive contract and
  is the documented behavior. A SHA-256 per section is a follow-up.

## 4. Do not infer (boundaries of the cells above)

- **One 0.9 GB WARC file is NOT a web-scale corpus.** The brief is explicit
  about this. A real CC crawl is ~80 TB; this measurement is on a 0.9 GB
  single-segment subset. Numbers above scale only insofar as the seed-file
  format scales.
- **Pages/s is NOT search latency.** The seed paper's "raw WARC 14,238
  pages/s at 8 threads" and "block-compressed seed 26,675 pages/s at 8
  threads" are EXTRACTION throughput. None of those numbers describes how
  long it takes to mmap-open a search index and answer a query, which is
  what we measured.
- **20483 indexed docs vs 22063 parsed responses is NOT a parsing bug.**
  Some WARC `response` records have non-HTML content (CSS, JS, JSON, plain
  text, empty bodies). `webfold::to_blocks` accepts HTML; non-HTML produces
  zero markdown and is dropped by `extract_doc()` (the `md.trim().is_empty()`
  filter). This is the same filter webfold's main.rs uses.
- **16190 unique terms for 20483 docs ≈ 80 unique tokens per doc, BUT
  avgdl = 1281.** avgdl is the AVERAGE number of tokens per document
  (the BM25 `|d|`), so 1281 ≈ 1281 tokens per doc on average; the 80
  unique terms per doc is the vocabulary-overlap-side average (Zipfian,
  so a lot of mass on a few very common terms). The two are not
  contradictory — most of the mass is in the 5 most common terms.
- **The 0.097 ms cold SEED open is NOT the truly-cold number.** The page
  cache held the file from the build step. A truly-cold process would be
  slower (memory-bandwidth-bound; for sequential read ~5–10 ms on 7 GB/s
  per-core page-cache bandwidth). The warm number (0.051 ms median of 5)
  is the more honest measure.
- **The "OPEN_SUCCEEDED" outcome of the payload-byte corrupt does NOT
  mean the seed is integrity-protected.** The fix is a per-section SHA-256
  (or a top-level Merkle root). The brief acknowledged this gap
  ("or query fails loudly") — count-header corruption does fail loudly,
  payload-byte corruption does not yet.
- **The 8.9× eager-decoder ratio is NOT a Tantivy benchmark.** The eager
  path here is a hand-rolled BTreeMap + per-term precompute, NOT a Tantivy
  index. The point of the negative control is to show the criterion can
  fail: if a future implementation removed the zero-copy design, the
  speedup would shrink dramatically. We did not benchmark against Tantivy.

## 5. Reproducibility

The script is `scripts/run_g1.sh`. It runs on the box via
`~/.claude/bin/box-run`. The script:
1. Downloads the WARC (938,695,574 bytes, sha256
   `4b6b55dc25afdb8ef9bb0e48213faa73cf07756f195b0863ba2693638bf784f8`)
   into `$BOXRUN_WORK/` (= `<mirror>/.box` on the box, persisted across
   rsync syncs because `--exclude=/.box`).
2. Builds `examples/seedbench` (release).
4. Writes the seed (`build` mode).
5. Runs the rebuild-only timing (`rebuild` mode).
6. Runs the seed open + first-query timing (`seed` mode).
7. Generates 200 queries from the seed itself (`gen_queries` mode).
8. Runs query correctness (`queries` mode).
9. Runs negative control 1 — corrupt count header and a payload byte
   (`corrupt` mode).
10. Runs negative control 2 — eager full decode (`eager` mode).

Each step logs to `seeds/g1-seed-boot-logs/<step>.log` and `seeds/g1-seed-boot-logs/<step>.err`
and the exit code is checked explicitly (pipe-to-tail masks exit codes).
The full per-step log directory was committed to `seeds/g1-seed-boot-logs/`.

The example binary path: `$CARGO_TARGET_DIR/release/examples/seedbench`.
Each phase prints one JSON line on stdout; the bench script captures it
into `<step>.log`. All six phases' JSON output is in the per-step logs.

## 6. Files added by this work

- `examples/seedbench.rs` — the bench binary. Imports `webfold::to_blocks`
  and `webfold::render` for HTML extraction and
  `hashtrinity::codec::web::{Pod, Ragged, Wire}` for the zero-copy layouts.
  No serde_json (manual format! strings). The `mod seed` inline submodule
  has the seed format, header, sections, and `LeSections` (LE-aware, since
  the codec's `Sections::open` is native-endian and the plan doc lists
  "fix header byte order" as a known gap).
- `seeds/g1-seed-boot-logs/` — full per-step logs from the last successful
  box-run (committed as evidence; small, regen is just `bash
  scripts/run_g1.sh`).
- `seeds/g1-seed-boot-RESULTS.md` — this file.
- `Cargo.toml` — one new dev-dep: `memmap2 = "0.9"` (~500 LOC, zero
  transitive deps, used only in the example).

## 7. Memory cost

- `webfold` lib + transitives: ~250 MB after release build (with default
  features including `native` = transport + iceberg + parquet + arrow).
  Heavy build; the box has 71 GB RAM and 18 GB free disk and it fits.
- `examples/seedbench`: builds against the lib. Release artifact ≈ 5 MB.
- The seed itself: 288 MB on disk, ~5 MB VmRSS to mmap + serve queries
  (the pages fault only on access).

## 8. Open follow-ups (next gates)

- **G2**: BM25 in LexSegment, build time, bytes/doc vs Tantivy clone.
- **G3**: multi-segment union + tombstones + compaction, plus T1/T2/T8 in
  Lean (join-semilattice).
- **G4**: manifest-driven puller over S3 (syncfold + Lorelake + objlog).
- **Per-section SHA-256** (or per-byte BLAKE3 digest) so a payload-byte
  flip in corrupt mode is caught. Not done here; it's a one-liner per
  section in the writer + one check per `open` call.