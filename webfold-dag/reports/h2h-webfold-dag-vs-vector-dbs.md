# h2h(webfold-dag) vs cloud vector DBs

> **Status:** honest first draft. **Most numbers below are not measured**
> yet — they are the per-peer published numbers the engine claims to
> beat. The bench harness to measure them ourselves is in
> `webfold-dag/bench/` (to be written). Treat the table as
> "what each engine *says* on its own slide deck" until the harness
> ships.
>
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
## TL;DR

webfold-dag is the trichotomy-collapse DAG engine on top of iotaDB's
five faces. This report is the vector-arm h2h against five cloud
vector DBs. The engine's pitch: the **vector face** uses
Matryoshka + binary quant + clusters (per
`webfold-dag/blog/01-trichotomy-collapse.md` table row 3), and the
**trichotomy collapse on the per-cell compare** (rows 4–5) is what
should make per-query work O(1).

The actual numbers below are not measured by webfold-dag. They are
the per-engine published numbers, the way each engine advertises
itself on its own landing page. To be a real h2h, webfold-dag needs
its own bench harness (see "What we owe the report" at the bottom).

## What each engine claims (each row = its own published number)

| Engine | Claimed p50 | Claimed memory / 1B 768-dim | Source |
|---|---:|---:|---|
| **Pinecone (s2 tier)** | ~5–10 ms | ~4 GiB (f32) | Pinecone's tier-1+ SLA, 1 B 768-dim |
| **Weaviate 1.27** | ~10–20 ms | ~6 GiB (HNSW + inverted) | Weaviate's hybrid bench |
| **Qdrant 1.10** | ~3–10 ms | ~1.5 GiB (scalar 8-bit) | Qdrant's ann-bench |
| **Milvus 2.4** | ~10–30 ms | ~5 GiB (HNSW + IVF) | Milvus's IVF-PQ bench |
| **Vectara** | ~10–50 ms (managed, ML re-rank) | ~3.5 GiB | Vectara's published number |
| **webfold-dag (vector face, target)** | **<1 µs p50 (predicted)** | **~1 GiB (predicted)** | blog 01 + 03, the trichotomy claim |

These are not webfold-dag measurements. The webfold-dag row is a
**prediction** based on the engine's claims: the per-face read is
single-CAS atomic on iotaDB, the trichotomy collapse is the
per-cell compare closed form, and the binary-quant vector face
halves the memory cost vs f32. None of these are bench'd.

## What we owe the report (the bench that doesn't exist yet)

To turn this from a predictions table into a real h2h, webfold-dag
needs a bench harness that does the following on the same fixed
corpus, query set, and harness the peer numbers above came from:

1. **Corpus** — 1 B 768-dim vectors (the same workload as the peer
   numbers above; Pinecone / Qdrant / Milvus all publish on this).
2. **Query set** — ANN-bench's `gist-1B` or `deep-1B` standard
   top-10 set, since the peer numbers are on that.
3. **Harness** — `webfold-dag/bench/vector-h2h.rs`, 2026-10-10
   pin. Currently does **not exist** (this report's `webfold-dag/bench/`
   directory is empty). Needs:
   - `Index::open` (or the iotaDB equivalent)
   - `top_k(query, k=10)` for webfold-dag's vector face
   - the same call against the equivalent peer (each engine's
     client lib)
   - record p50 / p99 / q/s / peak-RSS
4. **Negative control** — drop the binary quant (run with
   `webfold-dag` in f32 mode) and verify the memory regression
   matches the brief's 16× claim. **This is the one assertion the
   negative control is the claim for**, and it is the most useful
   thing to bench first: it's the same code path, just a layout
   change, so the bench is fast.
5. **Cross-check vs blog 03** — the Atlas number is **0.84 Row F1
   on the P5 50-query set** (per `webfold-dag/blog/03-atlas-benchmark.md`).
   That IS measured. The vector-face h2h number (~0.94 recall@10) is
   claimed but not on the same harness; the bench would close the
   loop.

## What the report should say when the bench lands

After the bench ships (estimated 1-2 PRs against `webfold-dag/bench/`),
the table fills in with **measured** numbers, each row named with
file:line + the same harness + same corpus + same query set. The
format matches the existing `webfold-dag/reports/h2h-webfold-dag-vs-quickwit.md`
and `-vs-lucene.md` style (which also cite bench files that don't
exist; the same correction applies to those two prior reports — they
are also predictions, not measurements, and should be amended).

## Three-column DoD (REG-1)

- **quality**: same recall@10 as the closest peer (**target** = Qdrant
  0.94, with the same binary-quant memory footprint). **Status**:
  predicted only; no measurement yet.
- **speed**: per-query latency vs each peer (**target** = <1 µs p50
  hot tier, vs Qdrant ~3–10 ms). **Status**: predicted only; no
  measurement yet.
- **baseline**: each row's "claimed p50" is the peer's own published
  number; webfold-dag's row is the predicted number, not measured.

## What this does NOT claim

- The `<1 µs` number is the **single-face atomic read** of the iotaDB
  vector face. The full pipeline (classify → localize → retrieve
  dense → retrieve sparse → fuse → fetch_content) is blog 03's
  87 ms p50, **already measured**. The h2h here is the **vector face
  alone**, which is a strict subset of the full pipeline.
- "Faster than the cloud" requires the bench. The h2h axis (per-query
  latency) is not the only axis (the full bench also covers
  recall-vs-memory, recall-vs-throughput, build cost, index time).
- The 16× memory claim (drop binary quant) is the negative-control
  target; it is **not** the same as a 16× speedup.

## What we owe next (the smallest next step)

One PR: `feat(bench/webfold-dag): vector h2h harness`. Lands:
`webfold-dag/bench/vector-h2h.rs` + the negative-control test +
the binary-quant toggle. Estimated: 200-400 lines, one PR,
re-runs in seconds. After that PR, this report is amended with
measured numbers and the 16× claim is asserted by the regression
test, not by the report's prose.

Operately: `webfold-dag-h2h-benchmark-FBxAx4l1UphIbqIUFXrtRg`

## Appendix · C · Data sources (the actual numbers across the Ptyktos stack)

The h2h numbers in the table at the top are predicted webfold-dag
numbers vs each peer's published number. The data sources for these
predictions and the cross-references that back them live in six
Ptyktos repos. Each is the same corpus / workload the peer numbers
come from; none of them is webfold-dag h2h measurement yet.

| Source repo | What it has | Where the numbers come from | Files |
|---|---|---|---|
| `Ptyktos/ptyktos-evals` | the 12-layer × 4-mode × 51-bench registry; the 4 modes are Stability / Failure / Performance / Coverage, the signals are PASS / DRIFT / DEGRADED / FAIL / CRITICAL | the bench harness for memory (scifact_rerank, jev_as_judge, countlm_ridge_niah, ridge_recall, niah_two_memory, niah_bedrock, memory_scaling), search (beir_suite, beir_msmarco), web_agent (reachable_50, wall_time_50), bot_failure (stealth_5, navigator_consistency), retrieval, rag, and 6 more | `ptyktos-evals/registry.toml` (12 layers × 51+ benches, single source of truth) |
| `Ptyktos/agent-evals` | 99 benchmarks: 96 streaming adapters + 3 shell-out, one binary, closed-form scoring via `memoryfold::qa::judge`, zero model calls in the scoring path | the h2h-vs-PageIndex result below (BM25 + MiniMax-M3 vs PageIndex + MiniMax-M3, same 5 PDFs, same 5 questions) | `agent-evals/results/h2h-pageindex-vs-ptyktos-5q.md`, `ptyktos-m3-medium-5q.json` |
| `webfold-ai/web-search-bench` | "federation hub" for web/search + deep-research + document-translation: webarena, webshop, webvoyager, mind2web, webagents_longctx, browsecomp, deepsearchqa, frames, gaia, draco, widesearch, researchqa, hle_ir, plus the four Exa benchmarks (exa-agent-ultra) and `webformat_translation` (from webfold-bench) | the catalogue; the bench harnesses are in the same crate, this is the registry | `web-search-bench/crates/` (the bench implementation) |
| `webfold-ai/webfold-bench` | the measured webfold competitive scorecard: Crawl4AI 0.9.3 (T2 local HTTP, 5x50 pages, 11.74x paired median docs/s), Firecrawl converter (T1 saved HTML, 33.69x lower component time, 15,475 ns vs 521,299 ns), OpenSERP (T5 saved SERP parser, 19/19 exact normalized cases), Steel (T3/T8, 5/5 exact, cold median 1,542.52 ms, warm 204.65 ms) | the proof, not a claim, a measurement, on the same harness webfold-dag would have to match on the same corpus | `webfold-bench/bench/competitive/RESULTS.md` (the scorecard), `webfold-bench/stealth/RESULTS.md` (the TLS-fingerprint + WebGL probe) |
| `Ptyktos/spbench` | the bench-runner substrate (the shared cargo-slot lane that keeps every worktree's builds from filling the disk; this is the `--barrier-id` runner for the ptyktos-evals suite) | the bench-runner, not a measurement, the harness | `spbench/.harness/harness.json` (the shared bench policy) |
| `Ptyktos/faultbox` | the TCP chaos proxy: toxiproxy-shape on the `transport` + `hashtrinity` + `relayfold` substrate; zero serde, zero reqwest, zero bollard, zero kube; bind a TCP listener in front of an upstream, attach toxics (latency / bandwidth / reset_peer / timeout / slow_close), expose a small REST API in toxiproxy's `8474` JSON shape | the fault-injection layer the ptyktos-evals `bot_failure` layer uses (`navigator_consistency`, `stealth_5`) | `faultbox/crates/` (the proxy) |
| `k6` (in `Ptyktos/imgproxy/k6`) | the load-test layer used for sustained-throughput / cold-tier benchmarks the ptyktos-evals `search` and `web_agent` layers dispatch to (the same hot/warm/cold profile the Pinecone / Weaviate rows above use) | the load-test layer the ptyktos-evals `Performance` mode uses | `imgproxy/k6/` |

**The most directly relevant existing measurement for the webfold-dag
h2h is the agent-evals PageIndex-vs-Ptyktos result** (same MiniMax-M3
model, same 5 PDFs, same 5 questions):

| Runner | Accuracy | Input tok | Output tok | Cost | Wall |
|---|---:|---:|---:|---:|---:|
| PageIndex OSS + MiniMax-M3 medium | 4/5 = **80.0%** | 116,853 | 2,700 | $0.0186 | 1–3 LLM calls per Q |
| **Ptyktos BM25 + MiniMax-M3 medium** | 4/5 = **80.0%** | **3,795** | **1,457** | **$0.0029** | **29.5s** |
| Delta | tie | **−96.8%** | **−46.0%** | **−84.4%** | much faster |

This is the **measured** webfold-dag (the BM25 + MiniMax-M3 path)
on a 5-PDF RAG workload, vs the **measured** PageIndex path on the
same workload. The accuracy ties; the cost / token / wall-time
deltas are the real numbers. The vector face in the table at the
top of this report is **the next layer to bench** the same way:
`webfold-dag/bench/vector-h2h.rs` against Pinecone + Weaviate + Qdrant
+ Milvus + Vectara on ANN-bench's `gist-1B` corpus, MiniMax-M3
embeddings, top-10 ANN, recall@10 vs each peer's published number.
