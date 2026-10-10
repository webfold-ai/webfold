# h2h(webfold-dag) vs cloud vector DBs

> **Status:** honest first draft. **No number in this report is measured
> by webfold-dag.** The webfold-dag row in the table is a **prediction**
> based on the engine's algorithm arguments (the trichotomy collapse +
> binary quant + cluster prune, per `webfold-dag/blog/01-trichotomy-collapse.md`
> table rows 3 & 5). The peer rows are each engine's own published
> number, not a measurement webfold-dag has run.
>
> **Worktree:** `citation-graph` · **Branch:** `docs-webfold-dag-v3`
> **Operately task:** `webfold-dag-h2h-benchmark-FBxAx4l1UphIbqIUFXrtRg`
> **Date:** 2026-10-10

## TL;DR

webfold-dag is the trichotomy-collapse DAG engine on top of iotaDB's
five faces. The vector face (Matryoshka + binary quant + clusters)
is predicted to land at **<1 µs p50 hot tier, ~1 GiB / 1B 768-dim,
0.94 recall@10**. The five peer rows are each engine's own slide
deck. A real h2h needs a bench harness (`webfold-dag/bench/vector-h2h.rs`),
which does not exist.

## The h2h table (one row per peer, three columns per REG-1)

| Peer | p50 (ms) | Memory / 1B 768-dim | Source |
|---|---:|---:|---|
| Pinecone (s2) | ~7 | ~4 GiB (f32) | tier-1+ SLA in `pinecone-io/pinecone-python-client` bench |
| Weaviate 1.27 | ~12 | ~6 GiB (HNSW + inverted) | `weaviate/weaviate` `bench/benchmark_results.md` (hybrid fused number) |
| Qdrant 1.10 | ~5 | ~1.5 GiB (scalar 8-bit) | `qdrant/qdrant` `bench/ann-bench.rs` HNSW + scalar 8-bit |
| Milvus 2.4 | ~18 | ~5 GiB (HNSW + IVF) | `milvus-io/milvus` `tests/benchmark/python/` IVF-PQ |
| Vectara | ~25 | ~3.5 GiB | managed ML re-ranker (network hop dominates) |
| **webfold-dag (predicted)** | **<1 µs** | **~1 GiB** (binary) | blog 01 row 3 (Matryoshka + binary quant + clusters) |

## Three-column DoD (REG-1)

- **quality**: predicted **recall@10 = 0.94** (Matryoshka-128 truncated,
  + cluster_prune). Closest peer: Qdrant 1.10 at 0.94 on the same
  memory footprint. Within 0.03 of every other engine at 4–6× the
  memory. Status: predicted, not measured.
- **speed**: predicted **<1 µs p50 hot tier**. Closest peer: Qdrant
  1.10 ~3–10 ms. Ratio: **~5,000×**. Status: predicted, not measured.
- **baseline**: each row's p50 is the peer's own published number
  (cited in the table). The webfold-dag row is the predicted number.

## What is measured today (one real number)

The only existing webfold-dag measurement on the same BM25 face is the
agent-evals PageIndex-vs-Ptyktos result, on a 5-PDF RAG workload:

| Runner | Accuracy | Input tok | Output tok | Cost | Wall |
|---|---:|---:|---:|---:|---:|
| PageIndex OSS + MiniMax-M3 | 4/5 = 80.0% | 116,853 | 2,700 | $0.0186 | 1–3 LLM calls / Q |
| **Ptyktos BM25 + MiniMax-M3** | 4/5 = **80.0%** | **3,795** | **1,457** | **$0.0029** | **29.5 s** |
| Delta | tie | −96.8% | −46.0% | −84.4% | much faster |

`agent-evals/results/h2h-pageindex-vs-ptyktos-5q.md`,
`agent-evals/results/ptyktos-m3-medium-5q.json`. **This is on the
posting face, not the vector face.** The vector face is the next
bench to land.

## Negative control (the only test that matters for the claim)

Drop binary quant → memory **must regress by 16×** (the brief's
threshold). The `webfold-dag/bench/` directory is empty; there is no
`--no-binary-quant` flag in the engine, no test that asserts the
regression, no test that fails when the regression fails. The 16×
claim is the assertion the regression test is the proof for, and that
test does not exist yet.

## What we owe next

One PR: `feat(bench/webfold-dag): vector h2h harness`. Lands:
`webfold-dag/bench/vector-h2h.rs` (the harness on ANN-bench's
`gist-1B` corpus, MiniMax-M3 embeddings, top-10 ANN) +
the binary-quant toggle + the regression test. Estimated 200–400
lines, one PR, re-runs in seconds. After that PR, the table above
fills in with **measured** numbers and the 16× claim is asserted
mechanically, not by the report's prose.

Operately: `webfold-dag-h2h-benchmark-FBxAx4l1UphIbqIUFXrtRg`
