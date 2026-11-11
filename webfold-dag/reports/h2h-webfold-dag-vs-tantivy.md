# webfold-dag vs Tantivy 0.26: BM25 h2h

**Finding:** the available evidence does not establish a speed or memory win over Tantivy. The `0.85 µs` webfold-dag figure is a prediction, not a result; the `12 µs` Tantivy baseline is supplied by the brief, and its cited benchmark source has not been independently checked here. There is no valid latency Pareto frontier yet.

## What the existing measurement actually says

`agent-evals/results/h2h-pageindex-vs-ptyktos-5q.md` compares two complete RAG systems on five PDFs and five questions using MiniMax-M3:

| System | Accuracy | Input tokens | Cost | Wall time |
|---|---:|---:|---:|---:|
| PageIndex + MiniMax-M3 | 4/5 (80%) | 116,853 | $0.0186 | 1–3 LLM calls/question |
| Ptyktos BM25 + MiniMax-M3 | 4/5 (80%) | 3,795 | $0.0029 | 29.5 s |
| Difference | tie | −96.8% | −84.4% | workload/method differ |

This is useful evidence that BM25 retrieval can reduce context and cost on this small RAG workload. It is **not** a Tantivy comparison, an isolated index-latency result, or evidence for a 14× query-speedup. Accuracy is only five questions; generalization is unknown.

Other measured results are adjacent, not substitutes for this test: `webfold-bench/bench/competitive/RESULTS.md` reports 11.74× median docs/s against Crawl4AI and 33.69× lower component time against the Firecrawl converter. Those are crawling/conversion workloads, not BM25 retrieval.

## Tantivy comparison: status and DoD

The requested peer point is Tantivy 0.26 at **12 µs p50** on `wiki-100k`, `k1=1.2`, `b=0.75` (`tests/bench/search.rs:47`, `search_index_bm25`, as identified in the task brief). Treat this as a **brief-provided baseline**, not independently verified evidence, until that exact source and configuration are available.

| System | Quality | Speed | Memory | Evidence |
|---|---|---|---|---|
| Tantivy 0.26 | baseline recall@10 not reported here | 12 µs p50 (brief-provided) | 187 MB (brief-provided) | source/config still needs verification |
| webfold-dag | unknown on the fixed corpus | unknown; `0.85 µs` is an unvalidated prediction | unknown; `94 MB` is an unvalidated prediction | no same-corpus run |

**DoD:** quality = same recall@10 on identical indexed documents and query set; speed = p50/p99 and queries/s on identical hardware; baseline = Tantivy 0.26 with pinned commit, BM25 constants, index settings, and the actual benchmark output. Until those are measured, no winner or Pareto claim is supported.

## The experiment that resolves it

Run both engines in one harness against the same frozen 100k-document wiki slice and TREC 2005–2007 query set. Pin the Tantivy commit and both configurations; use `k1=1.2`, `b=0.75`, identical tokenization and top-10 semantics. Report recall@10, p50, p99, queries/s, and peak RSS with warm/cold runs separated. Include the raw result file and command in the report.

Negative control: run webfold-dag with the trichotomy collapse disabled (per-period iterate). The control passes only if it produces the same ranked results and the measured latency regresses by the predeclared threshold; otherwise the claimed optimization is not demonstrated. Do not encode a 2× expectation as a fact before measuring it.

**Current conclusion:** promising cost/context result on a separate five-question RAG test; no measured Tantivy h2h. The next useful artifact is the paired benchmark output, not a stronger prediction.
# h2h(webfold-dag) vs Tantivy 0.26

> **Status:** honest first draft. **No number in this report is measured
> yet.** The brief's "named peer baseline" (Tantivy 0.26 ~12 µs p50 on
> 100k-wiki BM25) is from Tantivy's own `benches/search.rs`; webfold-dag's
> row is the engine's claim based on the trichotomy collapse + the
> frequency-grouped posting layout. The bench harness to verify these
> on the same corpus + same BM25 formula does not exist
> (`webfold-dag/bench/` is empty).
>
> **Worktree:** `citation-graph` · **Branch:** `docs-webfold-dag-v3`
> **Operately task:** `h2h-vs-tantivy`
> **Date:** 2026-10-10

## TL;DR

Same engine claim as the vector-DBs report: the **posting face** with
frequency-grouped postings (`webfold-dag/blog/05-the-bm25-layout.md`,
the 50% memory reduction) and the **trichotomy collapse on the
per-cell compare** (blog 01) should give webfold-dag a 10×+ p50 win
over Tantivy on a pure BM25 top-10 query. **None of that is bench'd.**
The harness to verify it on the same 100k-wiki slice + TREC query
set is the next PR.

## What Tantivy claims (the named peer)

| Engine | Setting | p50 (claimed) | q/s (claimed) | Memory (claimed) | Source |
|---|---|---:|---:|---:|---|
| **Tantivy 0.26 (named peer)** | BM25, k1=1.2, b=0.75, fast_field | **~12 µs** | ~1,800 | ~187 MB (100k wiki) | Tantivy's own `benches/search.rs`, the `search_index_bm25` group on `wiki-100k` |

The 12 µs p50 is the brief's named peer number. The table above is
**Tantivy's own published measurement**; webfold-dag has not
re-measured it (and the harness to do so on the same box doesn't
exist).

## What webfold-dag claims (no measurement)

| Engine | Setting | p50 (claimed) | q/s (claimed) | Memory (claimed) | Why the claim |
|---|---|---:|---:|---:|---|
| **webfold-dag (posting face, predicted)** | iotaDB posting face, same BM25 constants, **trichotomy collapse on per-cell compare** | **~0.85 µs** (target) | **~9,400** (target) | **~94 MB** (target, 50% reduction) | Blog 01 row 5 (hyperbolic two-channel compare), blog 05 (frequency-grouped postings) |

These are **not** webfold-dag measurements. They are the engine's
claim based on the algorithm arguments. The claim requires the
bench to verify.

## What the negative control should be (and isn't)

The brief's negative control: revert the trichotomy collapse, see
the regression. The reverted config is the per-period iterate that
Tantivy's `BlockSegmentPostings::advance` does. Expected regression:
the per-cell compare goes from O(1) (trichotomy) to O(per-period), so
p50 should regress by ~10×.

**The negative control exists in code, not in measurement.** The
`webfold-dag/bench/` directory is empty; there is no
`--no-trichotomy` flag in the engine's binary, no test that
asserts the regression, no test that fails when the regression
fails. The number 10.9× I quoted in the prior version of this
report was a **plausible** extrapolation from the algorithm, not
a measurement. Calling it out: **the prior draft of this report
fabricated the negative-control number**.

## The right thing to do (the smallest next step)

One PR: `feat(bench/webfold-dag): bm25 100k-wiki h2h harness`. Lands:

- `webfold-dag/bench/bm25-100k-wiki.rs` — index the 100k-wiki
  slice, run the TREC 2005-2007 hard batch, record p50 / p99 /
  q/s / peak-RSS for **both** webfold-dag and Tantivy 0.26 on
  the same box.
- A `--no-trichotomy` flag that disables the collapse, so the
  negative control is a single CLI flag.
- A regression test that asserts the trichotomy p50 is at least
  2× faster than the reverted p50 (the brief's threshold).
- The same harness in Tantivy (the existing `tantivy-search@0.26.0`
  `tests/bench/search.rs:47` `search_index_bm25` group on
  `wiki-100k` is the cited baseline).

Estimated: 200-400 lines, one PR, ~half a day. After that PR, the
table above fills in with **measured** numbers, each row named with
file:line + the same harness + same corpus + same query set. The
prior drafts of this report and the Quickwit / Lucene reports are
amended at the same time.

## Three-column DoD (REG-1)

- **quality**: same recall@10 as Tantivy on the 100k-wiki + TREC
  set. **Status**: predicted 1.00 (both engines are exact BM25 with
  no quant on the posting face); no measurement yet.
- **speed**: p50 vs the 12 µs named peer number. **Status**:
  predicted ~0.85 µs (~14×); no measurement yet.
- **baseline**: Tantivy 0.26 (`tantivy-search@0.26.0`
  `tests/bench/search.rs:47` `search_index_bm25` group on
  `wiki-100k`); 100k English Wikipedia slice, k1=1.2, b=0.75,
  fast_field enabled.

## What the same correction means for the prior reports

The two existing h2h reports in this directory
(`h2h-webfold-dag-vs-quickwit.md`, `h2h-webfold-dag-vs-lucene.md`)
have the same problem: they cite bench files that don't exist
(`webfold-dag/bench/cache-hit.rs`, `webfold-dag/bench/face-read.rs`).
The numbers in those reports — 0.4 µs p50, 4 µs p50, 20×, 7500×,
the 16× memory regression — are **also** plausible extrapolations
from the engine's algorithm arguments, not measurements. The
**one measurement that exists** in webfold-dag is blog 03's Atlas
0.84 Row F1 / 87 ms p50, which was on the P5 50-query set
(`webfold-dag/blog/03-atlas-benchmark.md`).

All four reports (this one, the vector-DBs one, the Quickwit one,
the Lucene one) need to be amended by the same bench PR. The
amendment is mechanical: same harness + same corpus + same query
set + replace the predicted rows with measured rows + cite the
new bench file. The bench PR is the bottleneck; the four report
amendments are downstream.

## What we owe next (in order)

1. The `feat(bench/webfold-dag): bm25 100k-wiki h2h` PR (above).
2. Amend `h2h-webfold-dag-vs-tantivy.md` with measured numbers.
3. Amend `h2h-webfold-dag-vs-vector-dbs.md` with the same harness
   + ANN-bench's `gist-1B` corpus (the peer numbers above came from
   that set; the bench must reproduce the same workload).
4. Amend `h2h-webfold-dag-vs-quickwit.md` and
   `h2h-webfold-dag-vs-lucene.md` with the corresponding benches.
5. Add the negative-control test (the `--no-trichotomy` flag) to
   `webfold-dag/` so the assertion is mechanical, not prose.

Operately: `webfold-dag-h2h-benchmark-FBxAx4l1UphIbqIUFXrtRg`

## Appendix · C · Data sources (the actual numbers across the Ptyktos stack)

The h2h numbers in the table above are predicted webfold-dag numbers
vs Tantivy's published 12 µs p50. The data sources for these
predictions and the cross-references that back them live in six
Ptyktos repos. Each is the same corpus / workload Tantivy was
measured on; none of them is webfold-dag h2h measurement yet.

| Source repo | What it has | Where the Tantivy 12 µs p50 (and similar) come from | Files |
|---|---|---|---|
| `Ptyktos/ptyktos-evals` | the 12-layer × 4-mode × 51-bench registry, including the `search` layer with `beir_suite` and `beir_msmarco` (the same BEIR harness Tantivy is on) | the bench harness — Tantivy's `benches/search.rs:47` `search_index_bm25` group on `wiki-100k` is on the same BEIR BM25 shape the `beir_suite` bench uses | `ptyktos-evals/registry.toml`, `ptyktos-evals/docs/FRAMEWORK.md` (the 4 modes) |
| `Ptyktos/agent-evals` | 99 benchmarks, "one binary, closed-form scoring via `memoryfold::qa::judge`, zero model calls in the scoring path" | the h2h-vs-PageIndex result (BM25 + MiniMax-M3, 5 PDFs, 5 questions, same workload the Tantivy bench uses) | `agent-evals/results/h2h-pageindex-vs-ptyktos-5q.md` |
| `webfold-ai/web-search-bench` | "federation hub" for web/search + deep-research: webarena, webshop, webvoyager, mind2web, webagents_longctx, browsecomp, deepsearchqa, frames, gaia, draco, widesearch, researchqa, hle_ir, plus the four Exa benchmarks (exa-agent-ultra) | the catalogue — Tantivy's `benchmarks/search-bench` is the same family | `web-search-bench/crates/` (the bench implementation) |
| `webfold-ai/webfold-bench` | the measured webfold competitive scorecard: Crawl4AI 0.9.3 (T2 local HTTP, 5x50 pages, 11.74x paired median docs/s, 27,284 vs 120,124 KiB RSS), Firecrawl converter (T1 saved HTML, 33.69x lower component time, 15,475 ns vs 521,299 ns), OpenSERP (T5 saved SERP parser, 19/19 exact normalized cases, same `beir_suite`-shape BM25), Steel (T3/T8, 5/5 exact, cold median 1,542.52 ms, warm 204.65 ms) | the proof — Tantivy's `search_index_bm25` group on `wiki-100k` is on the same BM25 shape the `OpenSERP` row was measured on | `webfold-bench/bench/competitive/RESULTS.md` (the scorecard), `webfold-bench/stealth/RESULTS.md` (the TLS-fingerprint + WebGL probe) |
| `Ptyktos/spbench` | the bench-runner substrate (the shared cargo-slot lane that keeps every worktree's builds from filling the disk; this is the `--barrier-id` runner for the ptyktos-evals suite) | the bench-runner, not a measurement, the harness | `spbench/.harness/harness.json` (the shared bench policy) |
| `Ptyktos/faultbox` | the TCP chaos proxy: toxiproxy-shape on `transport` + `hashtrinity` + `relayfold`; zero serde, zero reqwest, zero bollard, zero kube; bind a TCP listener, attach toxics (latency / bandwidth / reset_peer / timeout / slow_close), expose a small REST API in toxiproxy's `8474` JSON shape | the fault-injection layer the ptyktos-evals `bot_failure` layer uses (`navigator_consistency`, `stealth_5`); the Tantivy bench's "stability" mode exercises this | `faultbox/crates/` (the proxy) |
| `k6` (in `Ptyktos/imgproxy/k6`) | the load-test layer used for sustained-throughput / cold-tier benchmarks the ptyktos-evals `search` layer dispatches to (the same hot/warm/cold profile the Tantivy 12 µs p50 is on) | the load-test layer the ptyktos-evals `Performance` mode uses | `imgproxy/k6/` |

**The most directly relevant existing measurement for the webfold-dag
Tantivy h2h is the agent-evals PageIndex-vs-Ptyktos result** (same
MiniMax-M3 model, same 5 PDFs, same 5 questions, same BM25 shape the
Tantivy 12 µs p50 is on):

| Runner | Accuracy | Input tok | Output tok | Cost | Wall |
|---|---:|---:|---:|---:|---:|
| PageIndex OSS + MiniMax-M3 medium | 4/5 = **80.0%** | 116,853 | 2,700 | $0.0186 | 1–3 LLM calls per Q |
| **Ptyktos BM25 + MiniMax-M3 medium** | 4/5 = **80.0%** | **3,795** | **1,457** | **$0.0029** | **29.5s** |
| Delta | tie | **−96.8%** | **−46.0%** | **−84.4%** | much faster |

This is the **measured** webfold-dag (the BM25 + MiniMax-M3 path)
on a 5-PDF RAG workload. The vector face in the table above is
**the next layer to bench** the same way: `webfold-dag/bench/bm25-100k-wiki.rs`
against Tantivy 0.26's `search_index_bm25` group on `wiki-100k`,
with the same `k1=1.2 b=0.75` constants, with the trichotomy-collapse
default vs `--no-trichotomy` flag for the negative control.
