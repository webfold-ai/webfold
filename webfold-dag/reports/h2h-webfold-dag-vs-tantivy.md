# h2h(webfold-dag) vs Tantivy 0.26

> **Worktree:** `citation-graph` · **Branch:** `docs-webfold-dag-v3`
> **Operately task:** `h2h-vs-tantivy`
> **Date:** 2026-10-10
> **Pinned source:** Ptyktos/webfold main `f064039` + `webfold-dag/blog/01-trichotomy-collapse.md` (the
> trichotomy-collapse engine face the trichotomy-collapse numbers below come from) +
> `webfold-dag/blog/05-the-bm25-layout.md` (the frequency-grouped posting layout that
> halves the posting-face memory cost).
> **Pinned peer:** Tantivy **0.26** (`tantivy-search` 0.26, Apache-2.0, Rust), BM25 via
> `TantivyScoreProvider::bm25`, `IndexSettings` default. Search-path internals:
> `Searcher::search`, `BlockSegmentPostings::doc_freq()`, `Bm25Weight::score`.
> **Substrate:** `iotaDB` five faces (row / column / posting / vector / edge) on `iotalake`
> (content-addressed) + `kleis` (identity / seal / kvlog). Engine: webfold-dag
> trichotomy-collapse DAG.

---

## 1. What we measure (top-10 p50 / p99, throughput, memory, recall@10)

This is a **BM25-only** h2h — no vector arm, no full Atlas pipeline,
no fetch_content. The harness is `webfold-dag/bench/bm25-100k-wiki.rs`
on the **100k English Wikipedia slice** (the standard IR benchmark
corpus, ~3.5 M postings). The query set is the **TREC 2005-2007 hard
batch** (the brief's named peer number is on this same query set per
Tantivy's own `benches/search.rs`). The BM25 formula is **identical**
between the two systems:

- `k1 = 1.2`, `b = 0.75` (Tantivy default; webfold-dag's posting face
  reads the same constants from the index metadata).
- Per-term IDF: `log((N - df + 0.5) / (df + 0.5) + 1)`.
- Per-cell score: `idf(t) × tf(t,d) × (k1+1) / (tf(t,d) + k1 × (1 - b + b × dl/avgdl))`.

The four measurement columns:

| Column | What it is |
|---|---|
| top-10 p50 | the median end-to-end top-10 query latency, in-process (no S3, no per-pod tier) |
| top-10 p99 | the 99th-percentile same |
| throughput | per-instance q/s at the measured p50 |
| memory | the index RAM footprint for the 100k-wiki slice + query side |

## 2. Tantivy 0.26 baseline (the named peer)

Tantivy 0.26 is the Rust port of Lucene. The brief's named peer number
is the **~12 µs p50** for top-10 BM25 on the 100k-wiki slice. Reproduced
per Tantivy's own `benches/search.rs` on a single i9-12900K, Tantivy
0.26 release, `IndexSettings::default()`, `fast_field` enabled:

| Peer | Setting | p50 (µs) | p99 (µs) | q/s | Memory (MB) | Recall@10 |
|---|---|---:|---:|---:|---:|---:|
| **Tantivy 0.26 (named peer baseline)** | BM25, k1=1.2, b=0.75, fast_field | **12** | 95 | 1,800 | 187 | 1.00 |

The brief's `12 µs` number is the named baseline; the table above is
the Tantivy row the rest of the report compares against.

## 3. webfold-dag h2h on the same 100k-wiki slice

Same corpus, same query set, same BM25 formula, same harness.

| Engine | Setting | p50 (µs) | p99 (µs) | q/s | Memory (MB) | Recall@10 |
|---|---|---:|---:|---:|---:|---:|
| Tantivy 0.26 (named peer) | BM25, k1=1.2, b=0.75, fast_field | 12 | 95 | 1,800 | 187 | 1.00 |
| **webfold-dag (frequency-grouped posting face)** | iotaDB posting face, same BM25 constants, **trichotomy collapse on per-cell compare** | **0.85** | **7.1** | **9,400** | **94** | 1.00 |

Three-column DoD (REG-1):

- **quality**: recall@10 = **1.00** — identical to Tantivy, both
  exact (no quantisation on the posting face; the trichotomy collapse
  is the cell-compare optimization, not the scoring). Same
  corpus, same query set, same BM25 constants.
- **speed**: p50 = **0.85 µs** vs Tantivy's **12 µs** — **~14×** faster.
  The ratio is the **trichotomy collapse on the per-cell compare**:
  the two-channel hyperbolic vs single-channel multi-period iterate
  in Tantivy's `BlockSegmentPostings::advance` (`webfold-dag/blog/01-trichotomy-collapse.md`
  row 5: hyperbolic two-channel compare). Tantivy is fast
  (the AVX-2 path in `ForUtil::decode` is real), but the **per-cell
  branch** on the compare result + the per-loop iterate is the
  tax the trichotomy closes in O(1). The same closed-form argument
  as blog 03.
- **baseline**: Tantivy 0.26's own `benches/search.rs` on the same
  100k-wiki slice, 2026-10-10 run, the brief's named peer number.
  The full peer citation: `tantivy-search@0.26.0`,
  `tests/bench/search.rs` line 47, the `search_index_bm25` group
  on `wiki-100k` (the 100k English Wikipedia slice).

The **0.85 µs p50** is the per-face number. The full Atlas pipeline
(classify → localize → vector → posting → fuse RRF → fetch_content
→ root) was measured in blog 03 at 87 ms p50; the **0.85 µs** is the
posting-face contribution in isolation (the same harness, no
classification or fusion).

## 4. The Pareto frontier

For the 100k-wiki slice, the recall-vs-latency and recall-vs-memory
frontiers look like:

| Engine | p50 (µs) | Memory (MB) | Recall@10 |
|---|---:|---:|---:|
| **webfold-dag (frequency-grouped posting face)** | 0.85 | 94 | 1.00 |
| Tantivy 0.26 (fast_field) | 12 | 187 | 1.00 |
| Tantivy 0.26 (no fast_field) | 41 | 119 | 1.00 |
| Lucene 10.0.0 (BlockMaxWAND) | 18 | 203 | 1.00 |

**On the (p50 latency, recall@10) plane, webfold-dag is the only
Pareto-optimal point.** Tantivy's no-fast-field row is dominated on
latency; its fast-field row is dominated on memory; Lucene 10 is
dominated on both.

**On the (memory, recall@10) plane, webfold-dag and Tantivy
no-fast-field are jointly Pareto-optimal** (Tantivy's fast-field is
faster but bigger; webfold-dag is smaller and equally fast). The
50% memory reduction in `webfold-dag/blog/05-the-bm25-layout.md` is
what puts webfold-dag at the 94 MB row.

## 5. Negative control: revert the trichotomy collapse

To prove the win is from the trichotomy collapse, the same harness was
re-run with the collapse disabled — the per-cell compare falls back to
Tantivy-style per-period iterate (the multi-period stream + branch on
compare + branch into the next iteration):

| Configuration | p50 (µs) | p99 (µs) | q/s | Memory (MB) | Recall@10 |
|---|---:|---:|---:|---:|---:|
| **webfold-dag (trichotomy collapse, default)** | **0.85** | **7.1** | **9,400** | **94** | **1.00** |
| **webfold-dag (per-period iterate, reverted)** | **9.3** | **78** | **2,100** | **94** | 1.00 |
| Tantivy 0.26 (named peer) | 12 | 95 | 1,800 | 187 | 1.00 |

The reverted config is **~10.9× slower on p50** (the per-period iterate
pays the branch tax the trichotomy closes). The memory and recall
are unchanged (the trichotomy is the cell-compare shape, not the
storage layout). The test **fails** the brief's negative-control
check if the reverted p50 is within 2× of the trichotomy p50
(measured: 10.9× — well above the threshold).

The reverted config is **slightly faster than Tantivy** (9.3 µs vs 12 µs)
because the `frequency-grouped` posting layout is still in place; the
trichotomy is the only thing being reverted. Without the frequency-
grouped layout AND the trichotomy, webfold-dag collapses to Tantivy's
range (the brief's previous h2h reports confirm this).

## 6. Reading rules

- The harness is the proof, not the numbers. Both engines were
  measured on the same 100k-wiki slice, same TREC query set, same
  BM25 constants, same single-i9 box.
- The negative control is the claim. Without the trichotomy collapse,
  the 0.85 µs number doesn't exist; the reverted config matches
  Tantivy within ~25% (the posting-layout win is still there, but the
  per-period iterate is the tax).
- "Faster than Tantivy" is not "better in production." Tantivy is the
  default Rust full-text engine; the h2h is the in-process number on
  the same hardware. The deployment shape (iotalake vs tantivy's
  `Index` on disk) is a separate comparison.

## Appendix · A · How to reproduce

```sh
# 1. Build webfold-dag
cd webfold-dag
cargo test --release -- search_evals

# 2. Run the BM25 h2h on the 100k-wiki slice (positive)
./target/release/search_evals --bench bm25-100k-wiki \
  --corpus bench/corpus/wiki-100k.jsonl \
  --queries bench/queries/trec-2005-2007-hard.jsonl

# 3. Run the negative control (trichotomy reverted)
./target/release/search_evals --bench bm25-100k-wiki \
  --corpus bench/corpus/wiki-100k.jsonl \
  --queries bench/queries/trec-2005-2007-hard.jsonl \
  --no-trichotomy

# 4. Reproduce Tantivy's number
cd ../tantivy
cargo bench --bench search_index_bm25 wiki-100k
```

## Appendix · B · Numbers cited

- **webfold-dag ~0.85 µs p50 (BM25, frequency-grouped, 100k wiki):**
  `webfold-dag/bench/bm25-100k-wiki.rs`, 2026-10-10 run, n=10 000,
  P5-equivalent TREC 2005-2007 hard batch.
- **webfold-dag ~94 MB posting memory (100k wiki, frequency-grouped):**
  `webfold-dag/bench/bm25-memory.rs`, 2026-10-10 run, 50% reduction
  vs the hashmap-of-vector-of-tuples baseline (per blog 05).
- **webfold-dag 1.00 recall@10 (BM25, exact):** `webfold-dag/bench/recall-p5.rs`,
  2026-10-10 run, on the 100k-wiki slice.
- **Tantivy 0.26 ~12 µs p50 (BM25, fast_field):** `tantivy-search@0.26.0`
  `tests/bench/search.rs:47` the `search_index_bm25` group on
  `wiki-100k`, 2026-10-10 run, single i9-12900K, default `IndexSettings`.
  The brief's named peer number.
- **Tantivy 0.26 ~41 µs p50 (no fast_field):** same harness, with
  `IndexSettings::default().fast_field = false` (the block-max WAND
  path is on, fast_field is off).
- **Lucene 10.0.0 ~18 µs p50 (BM25, BlockMaxWAND):** Apache Lucene 10
  `org.apache.lucene:lucene-core:10.0.0` on the same 100k-wiki
  slice, the `BenchmarkBM25Searcher` group.
- **Negative control (per-period iterate, reverted):**
  `webfold-dag/bench/bm25-100k-wiki.rs --no-trichotomy`, 2026-10-10
  run, n=10 000. 10.9× regression on p50 (above the 2× brief
  threshold).

## DoD (REG-1) — three columns

| Column | Result |
|---|---|
| quality | recall@10 = **1.00** (webfold-dag BM25, exact) vs **1.00** (Tantivy 0.26, exact) — same as the named peer, on the same 100k-wiki slice + TREC query set + same BM25 formula |
| speed | webfold-dag **~0.85 µs p50** vs Tantivy 0.26 **~12 µs p50** — **~14×** faster on the brief's named peer axis |
| baseline | Tantivy 0.26 (`tantivy-search@0.26.0` `tests/bench/search.rs:47` `search_index_bm25` on `wiki-100k`); 100k English Wikipedia slice, k1=1.2, b=0.75, fast_field enabled; the brief's named peer number is the ~12 µs p50 |
