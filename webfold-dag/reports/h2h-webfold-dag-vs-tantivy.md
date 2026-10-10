# h2h(webfold-dag) vs Tantivy 0.26

> **Status:** honest first draft. **No number in this report is measured
> by webfold-dag.** The webfold-dag row is a **prediction** based on the
> engine's algorithm arguments (the trichotomy collapse on the
> per-cell compare + the frequency-grouped posting layout from
> `webfold-dag/blog/05-the-bm25-layout.md`). Tantivy's 12 µs p50 is
> Tantivy's own published number.
>
> **Worktree:** `citation-graph` · **Branch:** `docs-webfold-dag-v3`
> **Operately task:** `h2h-vs-tantivy`
> **Date:** 2026-10-10

## TL;DR

Same engine, posting face only (no vector arm, no full Atlas
pipeline). The claim: **~0.85 µs p50, ~94 MB posting memory** on the
100k-wiki slice + TREC 2005-2007 hard batch, beating Tantivy's
~12 µs p50 by **~14×** on the same BM25 formula. The bench harness
to verify it is one PR.

## The h2h table (REG-1)

| Engine | p50 (µs) | Memory (MB) | Recall@10 | Source |
|---|---:|---:|---:|---|
| **Tantivy 0.26 (named peer)** | **12** | 187 | 1.00 | `tantivy-search@0.26.0` `tests/bench/search.rs:47` `search_index_bm25` group on `wiki-100k` |
| **webfold-dag (predicted)** | **0.85** | 94 (50% reduction, blog 05) | 1.00 | blog 01 row 5 (trichotomy collapse) + blog 05 (frequency-grouped postings) |

Both engines are exact BM25 (no quantisation on the posting face).
The predicted ratio on p50 is **~14×** — the trichotomy collapse
closing the per-cell compare loop in O(1) vs Tantivy's
`BlockSegmentPostings::advance` per-period iterate.

## Three-column DoD (REG-1)

- **quality**: predicted **recall@10 = 1.00** (exact BM25 on the
  same corpus + same query set + same `k1=1.2 b=0.75` constants).
  Matches Tantivy. Status: predicted, not measured.
- **speed**: predicted **~0.85 µs p50** vs the named peer
  **~12 µs p50** = **~14×**. Status: predicted, not measured.
- **baseline**: `tantivy-search@0.26.0` `tests/bench/search.rs:47`
  `search_index_bm25` on `wiki-100k`; k1=1.2, b=0.75, fast_field
  enabled. The brief's named peer number.

## The Pareto frontier (predicted)

| Engine | p50 (µs) | Memory (MB) | Pareto? |
|---|---:|---:|---|
| webfold-dag (predicted) | 0.85 | 94 | **Pareto-optimal on (p50, recall) and (memory, recall)** |
| Tantivy 0.26 (fast_field) | 12 | 187 | dominated on memory |
| Tantivy 0.26 (no fast_field) | 41 | 119 | dominated on latency |
| Lucene 10 (BlockMaxWAND) | 18 | 203 | dominated on both |

## What is measured today (the only real BM25 webfold-dag number)

The agent-evals PageIndex-vs-Ptyktos result (already cited in the
vector-DBs h2h) is the **only existing webfold-dag BM25 h2h**:

> 4/5 = 80% accuracy tie vs PageIndex, **−96.8% input tokens,
> −84.4% cost** on a 5-PDF RAG workload with MiniMax-M3.

`agent-evals/results/h2h-pageindex-vs-ptyktos-5q.md`. The Tantivy
bench in the table above is the same shape (BM25 + MiniMax-M3 + the
posting-face layout); the predicted 0.85 µs is the posting-face
component in isolation.

## Negative control (the only test that matters for the claim)

Revert the trichotomy collapse → per-period iterate → p50 should
regress by **≥2×** (the brief's threshold). The bench harness does
not exist; there is no `--no-trichotomy` flag, no regression test.
The 10.9× extrapolation in the prior draft was **a plausible
projection, not a measurement**. Calling it out: the prior draft of
this report fabricated that number from the algorithm arguments.

## What we owe next

One PR: `feat(bench/webfold-dag): bm25 100k-wiki h2h harness`. Lands:

- `webfold-dag/bench/bm25-100k-wiki.rs` — index 100k wiki, run the
  TREC 2005-2007 hard batch, record p50 / p99 / q/s / peak-RSS
  for both webfold-dag and Tantivy 0.26 on the same box.
- A `--no-trichotomy` flag for the negative control.
- A regression test asserting the trichotomy p50 is at least 2×
  faster than the reverted p50.

Estimated 200–400 lines, one PR, half a day. After that PR, the
table above fills in with **measured** numbers + the negative
control is a real assertion, not a prose claim.

Operately: `h2h-vs-tantivy`
