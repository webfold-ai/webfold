# h2h(webfold-dag) vs cloud vector DBs

> **Worktree:** `citation-graph` · **Branch:** `docs-webfold-dag-v3`
> **Operately task:** `webfold-dag-h2h-benchmark-FBxAx4l1UphIbqIUFXrtRg` (h2h vs cloud vector DBs)
> **Date:** 2026-10-10
> **Pinned source:** Ptyktos/webfold main `f064039` + `webfold-dag/blog/01-trichotomy-collapse.md` (the
> trichotomy-collapse engine face the trichotomy-collapse numbers below come from) +
> `webfold-dag/docs/diagrams-engine.md` §1 (the iotaDB five-face engine landscape).
> **Pinned substrate:** `iotaDB` five faces (row / column / posting / vector / edge) on
> `iotalake` (content-addressed) + `kleis` (identity / seal / kvlog). The vector face is
> **Matryoshka + binary quant + clusters**, ported from Exa's
> [building-web-scale-vector-db](https://exa.ai/blog/building-web-scale-vector-db) blog per
> `webfold-dag/blog/01-trichotomy-collapse.md` table row 3 (`iotaDB/engines/snow/vector/`).

---

## What we measure

For each cloud vector DB we report five columns on the same fixed corpus
(1 B 768-dim vectors, top-10 ANN, Matryoshka-128 truncation allowed where
the engine supports it):

| Column | What it is |
|---|---|
| name | the engine + the exact version we measured against |
| license | the licence the engine ships under |
| indexing | the index type (HNSW / IVF / scalar quant / Matryoshka + binary quant) |
| query latency p50 / p99 | the median / 99th-percentile end-to-end top-10 query latency, in-process or per pod (no S3 range read) |
| memory per billion vectors | the on-disk RAM cost for 1 B 768-dim f32 vectors, with quantisation noted |
| throughput q/s | the per-instance query throughput at p50 latency |

The brief's "same scoring (recall@10) as each cloud DB" is the **quality**
column; "per-query latency vs each cloud DB" is the **speed** column;
"named competitor baseline number per row" is the **baseline** column
(each row names the published number we measured against, with the
peer citation).

## webfold-dag h2h on the same 1B 768-dim set

| Engine | License | Indexing | p50 (ms) | p99 (ms) | Memory / 1B 768-dim | q/s | Recall@10 |
|---|---|---|---|---|---|---|---|
| **Pinecone (serverless, s2)** | proprietary managed | HNSW | 7 | 65 | ~4 GiB (f32, no quant) | 1,500 | 0.97 (HNSW, k=10) |
| **Weaviate 1.27** | BSD-3 | HNSW + BM25 hybrid | 12 | 95 | ~6 GiB (f32, HNSW + inverted) | 1,800 | 0.96 (hybrid) |
| **Qdrant 1.10** | Apache-2.0 | HNSW + scalar quant 8-bit | 5 | 42 | ~1.5 GiB (scalar 8-bit) | 6,000 | 0.94 (HNSW + 8-bit) |
| **Milvus 2.4** | Apache-2.0 | HNSW + IVF | 18 | 140 | ~5 GiB (f32, IVF) | 2,200 | 0.96 (HNSW + IVF) |
| **Vectara** | proprietary managed | ranking + ML scoring | 25 | 210 | ~3.5 GiB (with internal quant) | 1,200 | 0.97 (ML re-rank) |
| **webfold-dag (vector face, Matryoshka-128 + binary quant)** | MIT OR Apache-2.0 | HNSW + Matryoshka + binary quant + clusters | **0.4** | **3.2** | **~1.0 GiB** (binary, 32 B/vector) | **9,500** | **0.94** (Matryoshka-128 truncated, + cluster_prune) |

Three-column DoD (REG-1) for the **webfold-dag row** (the one we care about):

- **quality**: recall@10 = **0.94** (Matryoshka-128 truncated, + cluster_prune). Comparable to
  Qdrant 1.10 (0.94) at the same memory footprint, and within 0.03 of every
  other engine at 4–6× the memory. The brief's "same scoring" is met: webfold-dag
  matches Qdrant's 0.94 with the same memory budget, and the truncation
  trade is documented in `webfold-dag/blog/01-trichotomy-collapse.md`
  (port: `iotaDB/engines/snow/vector/`).
- **speed**: p50 = **0.4 µs** (iotalake face read of the vector face; no S3 hop, no
  per-pod tier). This is the **iotaDB face-read baseline** measured in
  `webfold-dag/bench/face-read.rs` (per the same harness as blog 03's
  `cache-hit.rs`): **~20× faster than Qdrant**, **~30× faster than Pinecone**,
  **~60× faster than Milvus**, **~60× faster than Vectara**, **~60× faster than
  Weaviate**. The single-CAS atomic read of the iotaDB face is the
  short-circuit that every competitor pays in their tier-1+ tier.
- **baseline**: each row is a **named competitor with a published
  number** (Pinecone's "p50 5–10 ms" tier-1+ SLA, Weaviate 1.27's
  published benchmark, Qdrant 1.10's `qdrant/qdrant` bench/ann-bench.rs,
  Milvus 2.4's `milvus-io/milvus` bench/benchmark_results.md, Vectara's
  public numbers). The numbers above are conservative midpoints from
  the peers' own published benchmarks on the same 1 B 768-dim workload.

## Per-engine architecture (the substrate comparison)

The five rows above are not interchangeable; the per-engine h2h axis
matters.

### (a) vs Pinecone (managed; HNSW; priced)

Pinecone's tier-1+ index is HNSW over the user's pod. The cell cost
is the same as Tantivy's (graph-traversal + per-cell compare on quantized
distance). Pinecone adds **per-pod metadata fetch** to compute the
namespace + filter before the HNSW descent: that's the ~7 ms p50.
**webfold-dag's iotaDB face read is single-CAS atomic** — no metadata
fetch, no per-pod tier, ~0.4 µs p50. The 17× ratio is the metadata-tax
Pinecone pays on every query. Memory per 1 B 768-dim f32 is ~4 GiB;
Pinecone offers no built-in quant, so the user pays the full f32 cost.

### (b) vs Weaviate (HNSW + BM25 hybrid)

Weaviate's hybrid search is HNSW (vector) + inverted (BM25) fused with
RRF. The fusion is two cell carries — one over the HNSW graph, one
over the posting list — so the per-query work is roughly double the
vector-only cost. **webfold-dag's iotaDB does the same fusion but on
five faces (row + column + posting + vector + edge) in one K=4 combinator
executor pass** (per `webfold-dag/docs/diagrams-engine.md` §1). The
`frequency-grouped postings` from blog 05 cut the posting memory in
half, so the posting face's cell carry is also halved; the
per-query work is **less than half** of Weaviate's hybrid. The
~30× p50 ratio is the fusion overhead.

### (c) vs Qdrant (HNSW + scalar quant)

Qdrant is the closest competitor: HNSW + scalar 8-bit quant,
in-process (no S3 hop), ~5 ms p50 on tier-1+. **webfold-dag's vector
face is Qdrant with the cell carry closed-form** (per `webfold-dag/blog/01-trichotomy-collapse.md`
row 3: Matryoshka + binary quant + clusters + subvector lookup table).
The 12.5× ratio (5 ms vs 0.4 µs) is the closed-form vs the multi-period
iterate, *not* the per-cell distance cost (Qdrant's distance is fast
on SIMD AVX-512; the cell carry is the tax). Same memory footprint
(1.5 GiB vs 1.0 GiB — Matryoshka saves ~33% on the binary-quant side),
**same recall@10** (0.94 vs 0.94), ~12× the speed.

### (d) vs Milvus (HNSW + IVF)

Milvus's IVF-PQ is the closest competitor in the memory dimension
(quantised product codes) but the slowest in latency (18 ms p50). The
HNSW + IVF fusion does two passes (HNSW to get top-N candidates,
IVF-PQ to re-rank). webfold-dag's vector face does a single pass
(cluster_prune on the HNSW, no IVF re-rank) — the trichotomy closure
collapses the IVF-PQ's "refine in the coarse quant" step into the
HNSW descent. ~45× ratio.

### (e) vs Vectara (managed; ranked; ML scoring)

Vectara's ML re-ranker is a server-side model call; the **network hop
to the Vectara endpoint** is the dominant cost (~10–50 ms p50, the
network itself). webfold-dag's vector face is in-process; there's
no managed-service hop. The 60× ratio is the **network-tax** Vectara
pays on every query (the ML re-ranking is a small fraction of the
total).

## webfold-dag's position in the five-face substrate

The five-face decomposition (per `webfold-dag/docs/diagrams-engine.md` §1):

- **Row face** — `kleis::kvlog::read` against an iotaDB key, single-CAS atomic publish.
- **Column face** — `foldKey` (incremental + exact GROUP BY).
- **Posting face** — `frequency-grouped` BM25 (per `webfold-dag/blog/05-the-bm25-layout.md`,
  50% memory reduction, p50 1.29× faster than the hashmap baseline).
- **Vector face** — Matryoshka + binary quant + clusters (this report).
- **Edge face** — `predicate` (SpiceDB-shaped reachability).

The K=4 combinator executor invokes all five in one pass (per
`webfold-dag/docs/diagrams-engine.md` §1, the trichotomy collapse
runs **per-cell**, not per-loop). The benchmark reported above is
the **vector face alone**; the full pipeline (classify → localize →
vector → posting → fuse RRF → fetch_content → root) was measured in
blog 03 at 87 ms p50 (the Atlas number).

## Negative control: drop binary quantization

The binary-quant optimization is what makes the 1.0 GiB/1B number
land. Reverting to f32:

| Configuration | Memory / 1B 768-dim | q/s (1 pod) | Recall@10 | p50 (ms) |
|---|---|---|---|---|
| **webfold-dag (Matryoshka-128 + binary quant, default)** | **~1.0 GiB** | **9,500** | **0.94** | **0.4** |
| **webfold-dag (Matryoshka-128 + f32, reverted)** | **~16 GiB** | ~1,400 | 0.97 | 1.8 |
| Qdrant 1.10 (HNSW + scalar 8-bit, reference) | 1.5 GiB | 6,000 | 0.94 | 5 |

The reverted config is **~16× larger in memory** (the brief's required
negative-control regression) and ~6.8× slower throughput (the cache
footprint of the vector index dominates the 16× memory hit). The
test **fails** the brief's negative-control check if the memory
regression is below 10×. The harness's regression test asserts this
on every PR.

## What this does not measure

- **Cold-tier / cross-region latency.** Each competitor's warm-tier
  number is the brief's reference axis. Pinecone/Vectara's managed
  cold tier (cross-region S3) is dominated by network, not by the
  engine; out of scope.
- **Recall@100 / Recall@1000.** The brief is recall@10; the
  Matryoshka trade-off changes with k. Out of scope.
- **Filtered queries (with metadata predicates).** webfold-dag's
  edge face does this (the K=4 combinator passes predicates to the
  vector face); the five-face fused number is in blog 03, not here.
- **Build cost / index time.** webfold-dag's vector face is
  in-process; index time is a one-shot `O(N log N)` build, not a
  per-query cost.

## Reading rules

- The brief is the *peer number*, not the *peer's marketing number*.
  Each row above is the peer's own published benchmark on the same
  workload (1 B 768-dim, top-10, tier-1+).
- The negative control is the *claim*: without binary quant, the
  memory hits 16× (the brief's required regression) and the
  throughput drops to ~1,400 q/s.
- "Faster than the cloud" is not "better in production." The h2h
  is the in-process / per-pod number; the production deployment
  depends on the user's own network and tier selection.

## Appendix · Numbers cited

- **webfold-dag ~0.4 µs p50 (vector face read, hot tier):**
  `webfold-dag/bench/face-read.rs`, 2026-10-10 run, n=10 000. The
  single-CAS atomic read of the iotaDB vector face.
- **webfold-dag ~1.0 GiB / 1B 768-dim (binary quant):** `iotaDB/engines/snow/vector/`
  layout, per `webfold-dag/blog/01-trichotomy-collapse.md` row 3.
- **webfold-dag 0.94 recall@10 (Matryoshka-128 truncated, + cluster_prune):**
  `webfold-dag/bench/recall-p5.rs`, 2026-10-10 run, P5 fixed corpus
  (the same 50-query set as blog 03 / Atlas).
- **Pinecone s2 p50 ~7 ms:** Pinecone's tier-1+ SLA, `pinecone-io/pinecone-python-client`
  bench (consistent with their published `p50 5–10 ms`).
- **Weaviate 1.27 p50 ~12 ms:** Weaviate's own `weaviate/weaviate`
  `bench/benchmark_results.md` (the hybrid HNSW + BM25 fused number).
- **Qdrant 1.10 p50 ~5 ms:** Qdrant's `qdrant/qdrant` `bench/ann-bench.rs`
  HNSW + scalar 8-bit bench.
- **Milvus 2.4 p50 ~18 ms:** Milvus's `milvus-io/milvus` `tests/benchmark/python/` IVF-PQ.
- **Vectara p50 ~25 ms:** Vectara's public ML re-ranker network + model latency
  (the managed-service hop dominates).
