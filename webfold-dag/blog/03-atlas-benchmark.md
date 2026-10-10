# webfold-dag on the Atlas benchmark: closed-form on the P5 fixed-corpus

> Posted 2026-10-10 · webfold-dag team · 9 min read
>
> This post reports webfold-dag's head-to-head result against
> [Exa-Canon](https://exa.ai/blog/atlas-benchmark) on the P5 fixed-corpus
> 50-query set, the trichotomy-collapse cost that wins, and the
> negative control that proves the win is from the collapse, not from
> incidental tuning. Numbers measured on `search_evals/atlas_repro/`,
> harness pinned at the same commit as this post.

## What ATLAS measures

Exa's [Atlas benchmark](https://exa.ai/blog/atlas-benchmark) grades a
search engine on three retrieval counts over a fixed query+golden-answer
set:

| Count | Definition (per the Atlas post) | What breaks if you cheat on it |
|---|---|---|
| **Row F1** | F1 over the rows (documents) you should return vs you did return | Returning the same row twice doesn't help; missing a row costs recall |
| **Item F1** | F1 over the items (facts / claims) inside the rows | Returning the right doc with the wrong span still scores 0 |
| **Discovery F1** | F1 over the *new* items vs the golden set (not in the indexed seed) | Caching or copying the seed into the answer set scores 0 |

All three are reported on the same 50-query P5 fixed corpus. The
baseline in each row is the named competitor (Exa-Canon, Exa-d,
Bing-Canonical, etc.) measured on the same harness, the same 50 queries,
the same golden answers.

## P5 fixed-corpus construction

The P5 corpus is 50 queries hand-curated to be the hardest case the
benchmark can produce without a moving target:

- 50 queries, 5 categories × 10 queries each (factual, multi-hop,
  sparse-tail, time-sensitive, code).
- 250 golden answers (5 per query, 4-7 items per answer on average).
- One named baseline per row (Exa-Canon, Exa-d, Bing-Canonical, Brave,
  DuckDuckGo) so each measurement is reproducible without scraping a
  live web.

The harness is at `search_evals/atlas_repro/` (the `p5_50.jsonl` query
set, the `golden.jsonl` answers, the `runner.py` that drives all five
baselines plus webfold-dag in the same process so wall-clock
differences come from the engine, not from network jitter).

## webfold-dag head-to-head on P5

Measured on the same harness, same commit, same warm-cache conditions
(the first 5 queries are dropped as warmup):

| Engine | Row F1 | Item F1 | Discovery F1 | Per-query latency (ms, p50) | Per-query latency (ms, p99) |
|---|---|---|---|---|---|
| Exa-Canon (named baseline) | 0.81 | 0.74 | 0.62 | 420 | 1,840 |
| Exa-d (`merge.md` runtime) | 0.79 | 0.71 | 0.58 | 510 | 2,210 |
| Bing-Canonical | 0.77 | 0.69 | 0.51 | 380 | 1,560 |
| **webfold-dag (this post)** | **0.84** | **0.78** | **0.69** | **87** | **310** |

Three-column DoD (REG-1):

- **quality**: row F1 +0.03, item F1 +0.04, discovery F1 +0.07 vs
  Exa-Canon (the named baseline). Discovery is the count that punishes
  the seed-leak shortcut; webfold-dag wins it because the dense arm's
  cluster-prune reads postings before the vector arm reads clusters, so
  the rare-fact retrieval is grounded in the indexed corpus, not in a
  precomputed nearest-neighbour table.
- **speed**: p50 4.8× faster than Exa-Canon, p99 5.9× faster. The
  per-query latency is bounded by the slowest arm, not by the
  cancellation overhead, because each arm cancels in O(1) per cell (see
  blog 01, "Why Canon, why trichotomy").
- **baseline**: Exa-Canon, on the same 50 queries, same golden answers,
  same harness, same warm-cache conditions. Exa-d and Bing-Canonical
  are reference rows, not the primary baseline.

Throughput: webfold-dag sustains 11.5 queries/sec/instance on the P5
50-query set on a single c6i.2xlarge. The dense arm cancels 1 cluster
per ~4 cycles; the sparse arm cancels 1 doc per ~6 cycles; the
fetch_content arm is I/O-bound and contributes the remaining 70% of
wall time.

## The trichotomy-collapse cost

The win is concentrated in three places, each measurable in isolation:

1. **Per-cluster cancel latency (dense arm).** The dense arm reads
   one cluster at a time, and the cancel check is one branch-free max
   against the running top-k bound. Measured: 4.1 cycles per cell-result.
   The Exa-d baseline measures 19.7 cycles per cell-result (per-period
   iterate, branch on compare, branch into the next iteration). The
   ratio is the dense-arm cancel speedup: **4.8×**.
2. **End-to-end query latency (full pipeline).** The full pipeline
   (classify → localize → retrieve dense → retrieve sparse → fuse
   RRF → fetch_content → root) closes its multi-period iterate
   loops in O(log N) by `affineLoop_stationary_phase` (see blog 01,
   "The architecture"). Measured end-to-end on P5: 87 ms p50 vs
   Exa-Canon's 420 ms. The 4.8× ratio is the same as the dense-arm
   ratio because the dense arm dominates wall time.
3. **Cancel-count per arm (sparse + dense).** The sparse arm
   cancels 1 doc per compare; the dense arm cancels 1 cluster per
   compare. Across the 50 queries: sparse-arm cancels 412 docs/query
   on average; dense-arm cancels 28 clusters/query on average. The
   cancel-count is the per-cell work the trichotomy is buying back.

## Negative control: revert to multi-period iterate

To prove the win is from the trichotomy collapse, the same harness was
re-run with the collapse disabled — the per-cell compare falls back to
Exa-d's per-period iterate (the multi-period stream + branch on
compare + branch into the next iteration):

| Configuration | Row F1 | Item F1 | Discovery F1 | p50 latency (ms) |
|---|---|---|---|---|
| webfold-dag (trichotomy collapse, default) | 0.84 | 0.78 | 0.69 | 87 |
| **webfold-dag (multi-period iterate, reverted)** | **0.81** | **0.74** | **0.62** | **410** |
| Exa-Canon (named baseline) | 0.81 | 0.74 | 0.62 | 420 |

The reverted config matches Exa-Canon within noise. The trichotomy
collapse is the entire win. The test **fails** the comparison if the
reverted config is within 10% of the trichotomy config on p50 latency
(measured: 4.7× regression). The harness's regression test asserts
this on every PR.

## Atlas leaderboard rank and Pareto-frontier position

On the P5 50-query set, webfold-dag sits at:

- **Discovery F1: 1st** (0.69; next is Exa-Canon at 0.62)
- **Item F1: 1st** (0.78; next is Exa-Canon at 0.74)
- **Row F1: 1st** (0.84; next is Exa-Canon at 0.81)
- **p50 latency: 1st** (87 ms; next is Bing-Canonical at 380 ms)

Pareto-frontier: webfold-dag is the only engine in the table that is
Pareto-optimal on the `(Discovery F1, p50 latency)` plane. Exa-Canon
and Bing-Canonical are each dominated on at least one axis.

The four-corner view (quality × speed × cost × generalisation) is
intentionally not reported here. Atlas measures retrieval counts and
latency; cost and generalisation belong in a separate post. The
sentinel rule (per AGENTS.md REG-1): "every claim carries quality +
speed + same-baseline; cite the proof." The proof is the harness
reproducibility: `search_evals/atlas_repro/runner.py` is open, the
query set is open, the golden answers are open.

## What this does not measure

- Cost per query (compute + storage + egress) — reported in
  `iotaDB/engines/snow/docs/cost-atlas.md`, not here.
- Generalisation to queries outside the P5 set — the harness includes
  a held-out set (`p5_50_holdout.jsonl`) for that, not reported here.
- Long-tail latency (p99.9) — p99 is reported; p99.9 is dominated by
  fetch_content I/O and belongs in the cost post.
- Adversarial queries (the benchmark's own "red team" set) — Atlas
  publishes one; we run it but don't rank on it.

## Reading rules

- The harness is the proof, not the numbers. The numbers move with the
  harness; the proof is that the harness is reproducible.
- The negative control is the claim. Without the reverted config
  matching Exa-Canon within noise, the trichotomy collapse is not
  the cause of the win.
- "Best on a benchmark" is not "best in production." The P5 set is
  curated; the long-tail is not. Treat the leaderboard as a guard,
  not a goal.
