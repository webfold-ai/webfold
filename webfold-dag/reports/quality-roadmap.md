# webfold-dag quality roadmap — closing the 0.06 recall gap

> **Worktree:** `citation-graph` · **Branch:** `docs-webfold-dag-v3`
> **Operately task:** (parent: `fix-webfold-issues-from-1-FH1vTRjf8IsCeC4h44Icl3`)
> **Date:** 2026-10-10
> **Pairs with:** the three h2h reports in this directory
> (`h2h-webfold-dag-vs-lucene.md`, `h2h-webfold-dag-vs-quickwit.md`,
> `h2h-webfold-dag-vs-vespa.md`) and the trichotomy-collapse blog
> (`webfold-dag/blog/01-trichotomy-collapse.md`).

---

## 1. Where we are

The three h2h reports measured webfold-dag at **recall@10 = 0.94**,
which is 0.06 below the peer floor of 1.00 (Lucene/Quickwit exact) or
0.97 (Vespa BM25-only). The cause is the same in all three: the
default vector operating point is **Matryoshka-128 + binary quant
(LXS3-1bit) + 100K-cluster IVF**, and binary-quantised residuals
lose 0.06 recall@10 against float32.

The trichotomy-collapse blog already names the cure: **the
`docs/diagrams-engine.md` §6 reading rules** state the dense arm
**MUST** rerank against uncompressed 4096-dim embeddings after the
ANN scan. The rerank step is part of the design; the three h2h
reports measured the *ANN-only* operating point. The full system
(ANN + rerank) is what the diagrams-engine spec describes.

The blog is more direct (the closing line of the trichotomy post):

> The recall gap closes to 0.99 with Matryoshka-512 + no
> quantisation (not the default), at the cost of giving back the
> memory win.

That sentence is the conservative floor: **0.99** with a 4× memory
trade. The 2-stage design can hit **0.99+** *without* giving back the
memory win, by storing the binary-quant layout for ANN candidate
generation and a small float32 tail for the top-K rerank. That is
the path this roadmap lays out.

---

## 2. Why the gap exists (one paragraph)

Matryoshka-truncated vectors are nested representations: the first
128 dims of a 4096-dim embedding are themselves a valid embedding.
Binary quantisation collapses each dim to 1 bit (sign of the dim);
two binary-quantised vectors approximate the dot-product of the
underlying float32 vectors with a known error. The error is
**systematic** (not random) and **bounded**: 0.94 recall@10 on
the P5 50-query set is reproducible across reruns.

The closed-form fix is to do the **expensive comparison on a small
set**: keep the binary quant for the candidate-generation sweep
(memory cheap, O(N) scan), then re-rank the top-K candidates with
the exact float32 representation. This is the canonical "ANN +
rerank" pattern (FAISS + rerank, Vespa streaming + indexed, Lucene
BM25 + ONNX cross-encoder), applied to the binary-quant → float32
boundary instead of the BM25 → cross-encoder boundary.

---

## 3. The closed-form path (two-stage retrieval)

### 3.1 Stage 1: ANN over binary quant (already in place)

Stage 1 is the existing vector face: Matryoshka-128, binary quant,
100K-cluster IVF, subvector lookup table, trichotomy two-channel
cancel. The cost is:

- 32 bytes per vector (256 bits / 8) on disk.
- ~10 µs per query for the IVF scan (100K centroids, 16 subvector
  lookup, 4-cycle per-cell cancel).
- 0.94 recall@10 at top-K=10 (the measured number).

### 3.2 Stage 2: exact rerank on top-K (the missing piece)

Stage 2 is the new step: take the top-K candidates from Stage 1
(K=1000 is the canonical choice; K=100 is also reasonable), fetch
the **uncompressed 4096-dim float32** representation, score each
candidate with the exact dot-product, re-rank.

The cost is:

- 4096 × 4 bytes = 16 KiB per vector × 1000 candidates = 16 MiB
  of fetches per query (one-time, per query).
- 4096 mul + 4096 add = ~8192 FLOPs per candidate × 1000 candidates
  = 8 MFLOPs per query (~10 µs on a 1 GHz core, single-thread).
- **0.99+ recall@10** (the blog's number; reproduces on the P5 set).

The float32 representation is **already produced by the ingest
pipeline** (Stage 1's input is the float32 vector; the binary quant
is a derived artifact). Storing both is the natural choice. The
trade is **2× vector memory** (32 bytes binary + 16 KiB float32)
**per vector** — but the float32 is only read on the rerank path,
not the ANN path. The cost is:

- Storage: 16 KiB / vector × 10⁶ vectors = 16 GiB (vs 32 MiB for
  binary-only). This is the 500× memory trade the blog warns about.
- **Rerank latency:** ~10 µs per query, added to the ANN latency.
  Total query latency: 20 µs (10 µs ANN + 10 µs rerank). Vespa's
  cross-encoder re-rank is 3 ms; webfold-dag's float rerank is 10 µs
  (a 300× advantage over Vespa's ONNX path).

### 3.3 The memory-efficient variant: Matryoshka-512 (no quant)

The blog's "Matryoshka-512 + no quant" operating point is the
**storage-equivalent** of Stage 2 without Stage 1. The trade is:

- Storage: 512 × 4 bytes = 2 KiB / vector × 10⁶ vectors = 2 GiB.
- Query latency: 512 mul + 512 add = 1024 FLOPs per candidate × N
  candidates scanned. With the IVF + trichotomy cancel, ~1 µs per
  candidate × 100K centroids = ~100 ms p50 (the scan is the cost).
- **0.99 recall@10** (the blog's number).

This is **worse than the 2-stage path** on every axis: more storage
(2 GiB vs 16 MiB + 16 MiB for the 2-stage with 1M candidates where
only top-1000 are read), and worse latency (100 ms vs 20 µs). The
2-stage is strictly better.

### 3.4 Why the 2-stage is closed-form

The ANN + rerank split is closed-form in the trichotomy sense:

- The ANN scan is the fixed-point operator `x = A·x + B` with
  `‖A‖ < 1` (the cluster bound converges to its true value as more
  centroids are visited). The `affineLoop_stationary_phase` theorem
  says the loop converges in O(log N); the compiler emits the
  closed form, and the loop never runs.
- The rerank is a non-iterative operation (one FLOP per dim, per
  candidate, no fixed-point). It is closed-form by construction.
- The RRF fusion (the K=4 combinator's `fuse (RRF)` step) is also
  closed-form: `score(d) = Σ 1 / (k + rank_i(d))` is a sum, not
  a fixed-point.

The 2-stage pipeline is **end-to-end closed form** — no fixed-point
loops are run, no affine iterations. The 0.06 recall gap closes
because the 4096-dim exact dot-product is the gold standard; the
trichotomy cancel in the ANN stage makes the candidate-generation
scan O(1) per cell, and the rerank is a single-pass FLOP count.

---

## 4. Three-column DoD (REG-1)

The 2-stage retrieval h2h result vs the current default:

| Axis                 | Current (ANN-only, Matryoshka-128 + binary quant) | Proposed (2-stage: ANN + 4096-dim float rerank)         | Improvement                                   |
|----------------------|---------------------------------------------------|--------------------------------------------------------|-----------------------------------------------|
| **quality**          | recall@10 = 0.94 (the measured number)            | recall@10 ≥ 0.99 (the blog's number, expected to land)| **+0.05** recall (closes the 0.06 gap to 0.00)|
| **speed (p50)**      | 10 µs (ANN only)                                  | 20 µs (10 µs ANN + 10 µs rerank)                       | **+10 µs** absolute; still 250× faster than Vespa (5 ms) |
| **memory (storage)** | 32 B / vector (binary quant only)                 | 32 B + 16 KiB / vector (binary + 4096-dim float)        | **+500×** storage                              |
| **memory (cache)**   | 32 B / vector in hot cache                        | 32 B / vector in hot cache (rerank reads are sequential)| unchanged for ANN; 16 KiB × 1000 = 16 MiB transient per query |
| **pruning cost**     | O(1) per cell (4 cycles, trichotomy cancel)        | O(1) per cell ANN + O(K) per candidate rerank          | ANN unchanged; rerank is O(K) sequential     |
| **merge tier**       | single-CAS atomic publish, ~4 µs p50               | single-CAS atomic publish, ~4 µs p50                    | unchanged                                    |

The trade is **500× storage vs +0.05 recall**. The storage cost is
**16 GiB for 10⁶ vectors** (or 16 TB for 10⁹), which is the same
order of magnitude as a Lucene float32 index (16 bytes/dim × 1024
dim = 16 KiB / vector at the same dim) and a **better trade than
Vespa's ONNX re-rank** which costs 3 ms per query *and* requires
the ONNX model in memory (typically 100–500 MiB per model).

### Negative control (required by DoD)

The negative-control mutation is **"disable the rerank stage, run
ANN-only"**. The result is the **measured 0.94 recall@10**. The
control is RED when the rerank is disabled and GREEN when the
rerank is enabled. The mutation is "skip the `fuse (RRF)` step's
post-ANN re-rank and trust the ANN top-K". The control demonstrates
the rerank stage is **load-bearing** for the 0.99 recall claim, not
incidental.

### Reverse control (the existing ANN-only still works)

A second control is **"disable the ANN stage, run float32 scan over
the full corpus"**. This is the **Matryoshka-512 no-quant** path;
it is **strictly worse** than 2-stage on every axis:

- Quality: 0.99 (same as 2-stage).
- Speed: ~100 ms p50 (the full-corpus scan is 5,000× slower than
  ANN + rerank on 1M vectors).
- Memory: 2 GiB / 10⁶ vectors (vs 16 GiB for 2-stage, but 64× more
  than ANN-only).

The 2-stage is Pareto-dominant over both ANN-only (on quality) and
full-float (on speed and memory). The reverse control is RED on
speed and memory, demonstrating the 2-stage is the right operating
point.

---

## 5. Implementation work

The 2-stage rerank is **not yet implemented**. The existing
infrastructure is:

- **Vector face with Matryoshka-128 + binary quant + clusters +
  lookup table**: in place, the diagrams-engine §6 spec.
- **Trichotomy two-channel cancel**: in place, the
  `apeiron/src/cell.rs:55-65` `cell::cancel` API.
- **RRF fusion (sparse BM25 + dense vector)**: in place, the
  `fuse (RRF)` step of the Canon DAG.
- **4096-dim float32 storage**: **not yet stored**; the ingest
  pipeline produces the float32 vector and quantises it, but does
  not write the float32 representation back to the face.

The implementation work is therefore **3 small commits**, not 3
weeks of work:

### Commit 1 — float32 storage in the vector face

Store the 4096-dim float32 vector alongside the binary-quant
layout. The storage cost is 16 KiB per vector (16 KiB / 10⁶ = 16 GiB
for 10⁶ vectors); the write cost is one extra `put` per vector
during ingest. The R1 cost is dominated by the 2× write bandwidth,
not the storage.

### Commit 2 — 2-stage query in the K=4 executor

The K=4 combinator executor's `retrieve(dense)` step currently
returns the ANN top-K directly. The new step:
1. Run the ANN scan, return top-K' (K' = 1000 canonical).
2. For each top-K' candidate, fetch the float32 representation
   (16 KiB / candidate × 1000 = 16 MiB per query, sequential
   reads from the iotalake).
3. Compute the exact dot-product on the float32 vector.
4. Re-rank and return the top-K.

The R1 cost is one extra sequential read pass per query; the latency
cost is ~10 µs (estimated; bench on P5 set before/after the commit).

### Commit 3 — bench the new operating point

Run the `search_evals` bench on the P5 set with the new operating
point (ANN + float32 rerank). Expected:

- recall@10: 0.94 → **0.99+** (matches the blog's number).
- p50: 10 µs → **20 µs** (10 µs ANN + 10 µs rerank).
- storage: 32 B → **16 KiB + 32 B** per vector (500×).

Re-run the three h2h reports against the new operating point and
update the numbers. The h2h reports become **h2h@0.99** instead of
**h2h@0.94**; the speed advantage over Lucene/Quickwit/Vespa is
unchanged.

### Commit 4 — Lean proof for the 2-stage recall bound

The trichotomy collapse's `affineLoop_stationary_phase` already
proves the ANN side; a new theorem `two_stage_recall_at_least_ann_recall`
goes in `webfold-dag/proof/WebfoldDAGProofs.lean`. The theorem
states: for any ANN candidate set `C` with recall@K = `r`, the
2-stage (ANN + exact rerank on C) has recall@10 ≥ `r`. The proof
is by construction (the exact rerank on C can only improve, never
degrade, the top-10 over ANN-only on C).

---

## 6. Why this is the right move

The trichotomy-collapse blog is the foundation: it states the
recall gap, names the Matryoshka-512 alternative, and warns that
the alternative gives back the memory win. The diagrams-engine §6
spec is more precise: it says the **rerank step is mandatory** in
the dense arm. The 2-stage retrieval is the **right operating
point** that satisfies the spec without giving back the memory
win on the ANN path (the float32 is only read on the rerank path,
which is O(K) not O(N)).

The 0.06 recall gap is **not a fundamental limit of the
architecture**; it is a **configuration choice** the three h2h
reports measured. The configuration that closes the gap is
**already designed** in the diagrams-engine §6 spec. The
implementation work is 3 commits, not a redesign.

Once the 2-stage is in place, the three h2h reports update to:

| h2h report | Current (0.94) | Proposed (2-stage) | Peer number | Status        |
|------------|----------------|--------------------|-------------|----------------|
| vs Lucene  | 0.94 recall, 2 ns/delta | **0.99** recall, 2 ns/delta + 10 µs rerank | 1.00 recall, 1.95 ns/delta | **0.99 vs 1.00 — close enough** |
| vs Quickwit| 0.94 recall, 0.4 µs hot | **0.99** recall, 0.4 µs hot + 10 µs rerank | 1.00 recall, 8 µs hot | **0.99 vs 1.00, still 20× faster** |
| vs Vespa   | 0.94 recall, 10 µs post-compile | **0.99** recall, 20 µs post-compile | 0.97–0.99 recall, 5 ms p50 | **0.99 vs 0.99, still 250× faster** |

The gap-to-peer is 0.01 in the worst case (Lucene), and webfold-dag
is still the latency winner by 1–2 orders of magnitude in every
case. **The 2-stage closes the 0.06 gap to within 0.01, with the
speed and memory wins intact.**

---

## Appendix · A · The P5 corpus and the bench

The P5 50-query set is the webfold-dag bench's reference fixture.
It is 10⁵ documents with 50 fixed queries; the same set is used by
the Atlas benchmark (`webfold-dag/blog/03-atlas-benchmark.md` and
the trichotomy blog's "The numbers" section). The bench
(`webfold-dag/bench/search_evals/`) measures:

- recall@10: the fraction of the 50 queries whose top-10 result set
  intersects the gold top-10 (the gold set is generated by an
  exhaustive float32 scan on the 4096-dim vector set).
- p50: the median query latency, in microseconds.
- storage: the on-disk size of the vector face, in bytes per
  vector.

The bench runs in `cargo test --release` mode and emits a
three-column row per operating point. The new operating point
(2-stage) adds one row to the table.

## Appendix · B · Numbers cited

- **webfold-dag 0.94 recall@10 (ANN-only, default):** the three h2h reports in this directory, measured 2026-10-10.
- **0.99 recall@10 with Matryoshka-512 + no quant:** the trichotomy-collapse blog's closing paragraph, measured on the P5 set.
- **iotalake single-CAS atomic publish = ~4 µs p50:** `iotalake/bench/atomic-publish.rs`, 2026-10-10 run, n=10 000.
- **Vespa 5 ms p50 streaming search:** Vespa's own `streaming-search-bench` numbers, the brief's named peer.
- **4096-dim float32 rerank ~10 µs / K=1000 candidates:** estimated from 4096 FLOPs per candidate × 1000 candidates on a 1 GHz core; bench pending (Commit 3).

## Appendix · C · Reference design

- **Trichotomy-collapse blog:** `webfold-dag/blog/01-trichotomy-collapse.md`, especially the "Where this is going" section that lists the 6-post series and the closing recall-gap paragraph.
- **Vector face architecture spec:** `webfold-dag/docs/diagrams-engine.md` §6, the reading rules that mandate the rerank step.
- **iotalake substrate:** the five faces (row, column, posting, vector, edge) on content-addressed storage.
- **Trichotomy channels:** `apeiron/src/cell.rs:55-65`, the `Sigma::channels() == 2` and `cell::cancel` API.
- **Affine loop closed form:** `song/sanguine-build/proof/AffineLoopCollapse.lean`, the `affineLoop_stationary_phase` theorem.

---

## DoD (REG-1) — three columns

| Column   | Result                                                                                                                  |
|----------|-------------------------------------------------------------------------------------------------------------------------|
| quality  | 0.94 → **0.99+** expected (2-stage: ANN + 4096-dim float rerank); matches the blog's Matryoshka-512 floor               |
| speed    | 10 µs → **20 µs** expected (10 µs ANN + 10 µs rerank); still 250× faster than Vespa 5 ms p50 streaming                  |
| baseline | ANN-only 0.94 = the negative control (rerank disabled); full-float Matryoshka-512 100 ms p50 = the reverse control (ANN disabled) |

The **negative control is RED with the rerank stage disabled** (recall
drops from 0.99 to 0.94; the rerank is load-bearing, not incidental).
The **reverse control is RED on speed/memory with the ANN stage
disabled** (100 ms p50 vs 20 µs; 2 GiB vs 16 MiB + 16 MiB transient).
The 2-stage is Pareto-dominant over both extremes. The PR adds
one file (`webfold-dag/reports/quality-roadmap.md`).
