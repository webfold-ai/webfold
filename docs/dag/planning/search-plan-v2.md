# Search plan v2 — the direction taken from the `iotadb` lexical planner

**Status:** adopted, implemented, measured by tests. **Date:** 2026-11-23.

## Why this document exists

A second agent (Claude, in `iotadb`, PR #47) landed a **query planner with exact MaxScore**
over the BM25 lexical face: `iotadb/src/query_plan/`. It is a better direction than the
heuristic ladder this work had been building, and this document records what was taken from
it, what was left, and where each piece now lives.

The three things the `iotadb` planner does that the webfold planner was not doing:

1. **The plan is chosen from statistics, not from prose.** `iotadb` reads the document
   frequencies the postings already carry and picks the strategy (intersection, union with
   MaxScore pruning, boolean) from the query's *shape* against those frequencies.
2. **Relax only when short.** The ladder is not walked blindly: the strict query runs first,
   and the next rung is spent **only** if the answer came back short of `k`. The report says
   `relaxed` when it happened.
3. **Scores are cells and pruning is a discard.** A score carries two channels — the exact
   score so far and an upper bound on what is not scored yet — so a candidate whose bound
   cannot reach the k-th best score is discarded without being computed, and the pruning
   **never changes the answer**.

## What was taken, and where it landed

| `iotadb` primitive | webfold primitive | File |
|---|---|---|
| `Cell<i64>` on the hyperbolic face: lower = exact, upper = exact + bound | two-channel candidate: lower = score read, upper = score + bound on the unread tails | `src/rrf.rs` (`rrf_fuse_exact`) |
| `quantize` / fixed-point `i64` scores (a monoid, so shards merge) | fixed-point `i64` RRF scores (`SCALE_BITS = 20`); integer addition is order-free | `src/rrf.rs` |
| MaxScore pruning: a candidate whose upper channel cannot reach the k-th score is discarded | the same: the unread tail of every arm is bounded by `remaining × best contribution`, and a candidate below the threshold is discarded | `src/rrf.rs` |
| exactness proven against an independent integer oracle, over shuffled orders and random shard splits | exactness proven against the exhaustive integer fusion, over 64 pseudo-random arm shapes | `src/rrf.rs` (`the_pruning_never_changes_the_answer`) |
| `relax_if_short`: rerun as any-term only when the all-terms answer came back short | the ladder is walked **only** while the answers are short of the target; the common case spends one request | `src/search/pipeline.rs` |
| `Report`: what the executor did (`relaxed`, postings scored vs total, the terms) | `SearchReport` per rung, plus `FusionReport` (scored / total / discarded) and `PipelineOutput::relaxed` | `src/search/pipeline.rs`, `src/rrf.rs` |
| operator parse: `+term`, `-term`, `"phrase"` | the same parser; `-term` becomes a carried exclusion the compiler expresses in the backend's syntax (`ANDNOT` on arXiv, `-term` on the web) | `src/search/plan/parse.rs`, `src/search/plan/compile.rs` |

## What was **not** taken, and why

* **The lexical face itself.** `iotadb` plans over postings it owns; webfold plans over
  remote engines whose statistics it does not have before the request. The transferable part
  is the *discipline* — bounds, exactness, relax-if-short — not the BM25 statistics.
* **`apeiron::Cell`.** webfold core is dependency-free and does not depend on apeiron's cell
  algebra; the two channels are carried in a plain `(i64, i64)` pair with the same
  semantics. The algebra is the same; the type is not.
* **The strategy table.** `iotadb` picks between intersection / union / boolean from document
  frequencies. webfold has no such frequencies before the request, so the *first* rung is
  chosen by the question's shape (the classifier) and the later rungs by the relaxation
  ladder, which is the closest analogue that does not invent a statistic.

## What is exact, and what is not

* **Exact:** the fused ranking. The pruned integer fusion returns the same top-k, with the
  same scores and the same order, as the exhaustive fusion — checked over 64 pseudo-random
  arm shapes, and the negative control (`a_wrong_bound_changes_the_answer`) shows that a
  bound that is wrong changes the answer.
* **Exact:** the budget. The executor is never called more times than the budget allows; a
  plan longer than the budget is truncated, not run.
* **Not exact:** the concepts themselves. Which terms a question carries is a judgement
  (RAKE, the chunker, the alias dictionary, or a model), and it is reported in the trace so
  the judgement can be read.
* **Not exact:** the language of a non-English question. The extractors read English; a
  question in another language is searched as it was written, and the trace says so.

## What the evidence is

| Claim | Where |
|---|---|
| the pruned fusion never changes the answer | `src/rrf.rs` — `the_pruning_never_changes_the_answer`, `the_exact_fusion_matches_the_exhaustive_one` |
| a wrong bound changes the answer (negative control) | `src/rrf.rs` — `a_wrong_bound_changes_the_answer` |
| the fusion is order-free | `src/rrf.rs` — `the_fusion_is_order_free` |
| the executor never exceeds the budget | `src/search/pipeline.rs` — `a_plan_longer_than_the_budget_is_truncated_not_run` |
| one failed rung does not stop the others | `src/search/pipeline.rs` — `a_failed_search_does_not_stop_the_others` |
| the reranker is an arm, not the ranking | `src/search/pipeline.rs` — `the_reranker_is_one_arm_and_not_the_ranking` |
| the operators a person typed survive into the plan | `src/search/plan/parse.rs`, `src/search/plan/compile.rs` |

## What is still open

* The planner's **terms** are still heuristic. The `iotadb` direction says: plan from
  statistics. The statistics webfold has after the first arm returns (how many results, how
  many carry the anchor, how many are shared between arms) are not used yet to choose the
  later rungs. That is the next step, and it is where the remaining quality is.
* The engine registry's **live shapes** are not established: the fixtures are captured, and
  the engines that are captcha-blocked from the capture host are deferred.
* No **performance number** is claimed here. The p95 of the meta search (the 20 s that the
  blocked engines caused) has to be re-measured after the deadline and the breaker land.
