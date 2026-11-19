# 02 — The vector face: retrieval is an index, not a theorem

> **Status: design and code survey, not an end-to-end benchmark.** Reviewed `webfold-dag` at `c82a2ea` and Iotadb at `6fd522d`. Iotadb has vector retrieval and an MRL prefix index. `webfold-dag` does not yet have a runnable vector-search engine, and this post makes no quality, latency, scale, cost, or competitor claim.
>
> **Operately:** `benchmarking-HQ9NZzegA79l50n3PaFzuH`

A vector face is where a store keeps vectors and answers nearest-neighbour reads. It is not an embedding model, and it is not a proof that semantic search is fast or useful. Those are separate questions:

1. What turns a record and a query into comparable vectors?
2. How does the index find candidate records?
3. How much quality does candidate generation lose, and what does it cost?

Keeping those questions separate is the first design constraint for Webfold's vector work.

## The current code, without the sales layer

The reusable storage home is Iotadb's existing vector face; this work should not create a parallel store inside `webfold-dag`.

`src/lsh.rs` implements `LshIndex`: it hashes input vectors into multiple SimHash tables, gathers colliding candidates, and ranks those candidates by squared L2 distance. Its default is 12 tables of 10 bits. Collections smaller than 256 points use a full scan; at larger sizes it falls back to a full scan if the candidate set is empty or too small for the requested `k`. That is a useful safety property, not a worst-case latency bound: an otherwise nonempty, large-enough candidate set can still omit a true neighbour. Exact reranking means exact *within the shortlist*, not exact over the whole corpus.

`src/mrl.rs` composes the existing vector collection with a quantized prefix index. Its two stages are explicit:

- **Coarse:** score a truncated, re-normalized prefix and return a shortlist.
- **Fine:** score the shortlist using the full-precision vector and the requested payload predicate.

The module says what it does *not* do: it consumes vectors from an embedding model; it does not train that model. The prefix is useful only when the representation supports prefix similarity. Truncation is not a universal compression trick.

These are concrete implementation facts in Iotadb (`src/lsh.rs`, `src/mrl.rs`, and `src/vector.rs`, inspected at commit `6fd522db48f5774c96ec9690aebcdfc5c736d7e9`). They are not evidence that the same configuration improves Webfold's search results.

## Where the closed form fits — and where it stops

A closed form for a fixed-point update can remove an iterative update from a ranking computation. It does not make candidate generation independent of corpus size. LSH still hashes coordinates and examines the candidates it finds; exact fallback can examine every vector. Any complexity statement must name the actual path, candidate count, and fallback behavior.

The distinction matters for hybrid search too. BM25 and vector similarity are different signals with different score scales. If they are fused, compare ranks or define and validate a score calibration; do not add raw BM25 and cosine values as if they shared units. The fusion itself needs an ablation against lexical-only and vector-only retrieval.

## The experiment order is part of the design

The first corpus is **Australian open-data metadata**, not arXiv full text. The source inventory is a catalogue of candidates, not proof that those sources have been acquired, rights-checked, or indexed. Start with a bounded AU slice whose metadata rights and fields are verified; freeze its documents, queries, and judgments; then establish a lexical-only baseline on that same snapshot before adding a vector path. Do not assume Webfold's current query path already indexes the chosen source.

The comparison must use the same corpus snapshot, query set, hardware, and scoring procedure:

| Run | Retrieval path | What it answers |
|---|---|---|
| Baseline | Lexical-only over the frozen snapshot | What does the baseline retrieval find? |
| Vector-only | Dense candidates and ranking | Does the vector path retrieve relevant records? |
| Hybrid | Lexical plus vector, with a declared fusion rule | Does combining signals help beyond either alone? |

Report judged Recall@k or nDCG@k, p50/p95 latency with repetitions, indexed coverage and freshness, and acquisition/indexing resource costs. Keep raw outputs and hashes. A tiny known-item smoke test can verify that plumbing works, but it is not a semantic-relevance evaluation and cannot support a general quality claim.

Only after that AU result should arXiv metadata be a separate phase. Titles, abstracts, authors, categories, dates, and identifiers are not full text. Full-text ingestion is conditional on a measured metadata gap that the added extraction and storage cost could plausibly close. The sequence and evaluation contract are recorded in [`planning/au-corpus-pipeline.md`](../planning/au-corpus-pipeline.md).

## What is not established yet

The `webfold-dag` tree is a design/proof scaffold, not a deployed engine. Its committed `proof/WebfoldDAGProofs.lean` is a status note with no theorem declarations; it explicitly says there is no machine-checked engine/refinement/merge/executor theorem. Iotadb's `examples/mrl_bench.rs` defaults to a synthetic corpus, and its `--corpus` option is explicitly not wired to a real input adapter. Neither source is an AU or arXiv retrieval benchmark.

So this post does not claim that Matryoshka truncation improves AU recall, that a vector lookup is O(1), or that Webfold beats Exa, Firecrawl, or a vector database. The next evidence is a frozen AU metadata slice and its judged baseline. If vector retrieval does not improve the measured quality/latency/cost trade-off, keep the lexical path and record that result.

## Reading list in the code

- Iotadb LSH candidate generation and exact rerank: `src/lsh.rs` (inspected at `6fd522d`).
- Iotadb MRL coarse-prefix/full-vector two-stage search: `src/mrl.rs`.
- Vector metrics and quantized index: `src/vector.rs`.
- AU-first corpus and paired-evaluation plan: `webfold-dag/planning/au-corpus-pipeline.md`.

Operately: `benchmarking-HQ9NZzegA79l50n3PaFzuH`.
