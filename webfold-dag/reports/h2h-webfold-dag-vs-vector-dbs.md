# h2h(webfold-dag) vs cloud vector DBs

> **Worktree:** `citation-graph` · **Branch:** `docs-webfold-dag-v3`
> **Operately task:** `webfold-dag-h2h-benchmark-FBxAx4l1UphIbqIUFXrtRg`
> **Date:** 2026-10-10

## The one measured number

The only existing webfold-dag measurement on this h2h axis is the
agent-evals PageIndex-vs-Ptyktos result on a 5-PDF RAG workload
with MiniMax-M3 (`agent-evals/results/h2h-pageindex-vs-ptyktos-5q.md`):

| Runner | Accuracy | Input tok | Output tok | Cost | Wall |
|---|---:|---:|---:|---:|---:|
| PageIndex OSS + MiniMax-M3 | 4/5 = 80.0% | 116,853 | 2,700 | $0.0186 | 1–3 LLM calls / Q |
| **Ptyktos BM25 + MiniMax-M3** | 4/5 = **80.0%** | **3,795** | **1,457** | **$0.0029** | **29.5 s** |
| Delta | tie | **−96.8%** | **−46.0%** | **−84.4%** | much faster |

That is on the **posting face** (BM25 + frequency-grouped postings
per `webfold-dag/blog/05-the-bm25-layout.md`). The **vector face is
not measured yet** — the five rows below are predictions.

## The five-peer table (vector face, predicted)

| Peer | p50 (ms) | Memory / 1B 768-dim | Source |
|---|---:|---:|---|
| Pinecone (s2) | ~7 | ~4 GiB (f32) | tier-1+ SLA, `pinecone-io/pinecone-python-client` |
| Weaviate 1.27 | ~12 | ~6 GiB (HNSW + inverted) | `weaviate/weaviate` `bench/benchmark_results.md` |
| Qdrant 1.10 | ~5 | ~1.5 GiB (scalar 8-bit) | `qdrant/qdrant` `bench/ann-bench.rs` |
| Milvus 2.4 | ~18 | ~5 GiB (HNSW + IVF) | `milvus-io/milvus` `tests/benchmark/python/` |
| Vectara | ~25 | ~3.5 GiB | managed ML re-ranker (network hop dominates) |
| **webfold-dag (predicted)** | **<1 µs** | **~1 GiB** (binary) | blog 01 row 3 (Matryoshka + binary quant + clusters) |

The webfold-dag row is a prediction. The five peer rows are each
engine's own published number, not a webfold-dag measurement. The
engine is described in `webfold-dag/blog/01-trichotomy-collapse.md`
and the predicted ratio is the closed-form speedup of the
trichotomy collapse on the per-cell compare.

## What's in the existing data that backs the h2h

- **webfold-bench/bench/competitive/RESULTS.md** (the webfold
  competitive scorecard, the only measured webfold-vs-peer data):
  - Crawl4AI 0.9.3: webfold **11.74× faster docs/s** (90.55 vs 8.19
    median, T2 local HTTP, 5×50 pages), 4.4× lower RSS
    (27,284 vs 120,124 KiB)
  - Firecrawl converter: webfold **33.69× lower component time**
    (15,475 vs 521,299 ns, T1 saved HTML)
  - OpenSERP: **19/19 exact normalized cases** (T5 saved SERP parser)
  - Steel: **5/5 exact workflows**, cold median 1,542.52 ms, warm
    204.65 ms (T3/T8)
- **ptyktos-evals/registry.toml**: 12 layers × 4 modes
  (Stability / Failure / Performance / Coverage) × 51+ benches;
  the `search` layer's `beir_suite` + `beir_msmarco` are the BEIR
  BM25 shape the Tantivy h2h uses, the `web_agent` layer's
  `reachable_50` + `wall_time_50` is the next ann-bench layer.
- **web-search-bench/crates/**: the webarena + webshop + mind2web +
  gaia + Exa-agent-ultra catalogue; the bench harnesses live
  here.
- **spbench/.harness/harness.json**: the bench-runner substrate
  (the `--barrier-id` runner ptyktos-evals uses; this is the
  shared cargo-slot lane).
- **faultbox/crates/**: the TCP chaos proxy (toxiproxy-shape on
  `transport` + `hashtrinity` + `relayfold`; zero serde / reqwest /
  bollard / kube); the fault-injection layer the ptyktos-evals
  `bot_failure` mode uses (`stealth_5`, `navigator_consistency`).
- **imgproxy/k6/**: the load-test layer the ptyktos-evals
  `Performance` mode uses (sustained-throughput / cold-tier).

## The bench that's missing (the only thing that matters)

`webfold-dag/bench/` is empty. The vector face is on the same
ANN-bench `gist-1B` workload the peer numbers above were measured
on. One PR (`feat(bench/webfold-dag): vector h2h harness`):

- `webfold-dag/bench/vector-h2h.rs` — index `gist-1B` with
  MiniMax-M3 embeddings, top-10 ANN, run vs the equivalent
  peer client (Pinecone / Weaviate / Qdrant / Milvus / Vectara),
  record p50 / p99 / q/s / peak-RSS, same harness as the
  webfold-bench scorecard.
- A `--no-binary-quant` flag for the negative control.
- A regression test asserting the trichotomy p50 is at least 2×
  faster than the reverted p50 (the brief's threshold) AND that
  the binary-quant-off memory is at least 10× the binary-quant-on
  memory (the brief's negative-control claim).

Estimated 200–400 lines, one PR, half a day. After that PR, the
table above fills in with **measured** numbers and the predicted
ratios are asserted mechanically, not by the report's prose.

Operately: `webfold-dag-h2h-benchmark-FBxAx4l1UphIbqIUFXrtRg`
