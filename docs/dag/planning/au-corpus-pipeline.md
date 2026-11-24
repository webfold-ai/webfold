# AU open data first; arXiv metadata before full text

> **Operately:** `extend-the-voip-dogfood-FH1vTRjf8IsCeC4h44Icl3`
> **Purpose:** sequence corpus work and require a reproducible with/without, before/after comparison.
> **Status:** plan only. No retrieval quality, latency, cost, or scale result is claimed here.

## Decision and order

1. **AU open data first.** Start with a bounded, explicitly recorded subset of the 537-source inventory, then expand only as acquisition and evaluation evidence support it.
2. **arXiv metadata search second.** Index metadata (at minimum titles and abstracts) and evaluate it before taking on full-text PDFs.
3. **arXiv full text only if metadata evaluation shows a material gap** that full text could address and the added ingest cost is justified.

The AU inventory is `docs/corpus-inventory/australian-sources.md` in the AU corpus-inventory worktree (537 listed sources, pulled 2026-10-10). It is an inventory, **not evidence that all sources have been acquired, indexed, or are searchable**. Its size, rights, formats, freshness, and ingest status include TBDs and need to be checked source by source.

## Evaluation contract: before/after and with/without

For each corpus phase, preserve the same corpus snapshot, query set, hardware, and evaluation procedure across comparisons. Record versions and hashes so the results can be reproduced.

- **Before:** run and save the currently available search path on the chosen corpus and queries before adding the proposed retrieval path. First verify what that path actually is. If no usable baseline exists for the corpus, label that gap; establish a simple lexical baseline rather than describing it as existing behavior.
- **Without:** the baseline retrieval configuration, with the proposed vector face disabled.
- **With:** the same configuration and corpus with the proposed vector retrieval enabled. Keep other changes fixed; if comparing hybrid retrieval, identify the lexical and vector components separately.
- **After:** rerun both configurations after the change on the frozen evaluation set. Report the paired difference; do not compare results from different corpus snapshots or query sets as an A/B test.

Build a small, representative query set with human-judged relevant results before implementation. Keep the judgments held out from implementation decisions where practical. Record corpus coverage and known gaps; do not claim that an inventory row is a searchable document.

For each run, report at least:

| Dimension | Record |
|---|---|
| Retrieval quality | Recall@k and/or nDCG@k; query set, relevance judgments, and scoring script |
| Latency | p50/p95/p99, repetitions, hardware, cold/warm state, and whether fetch/render is included |
| Coverage/freshness | sources and documents actually indexed; snapshot time and update lag |
| Cost/resources | acquisition and indexing wall time, CPU/GPU, disk, and memory; separate one-time from per-query cost |
| Evidence | commands, commit/model/config identifiers, corpus/query/judgment hashes, raw output location |

No threshold is pre-declared as achieved. Set acceptance thresholds with the owner before running the comparison; publish failures and inconclusive results as well as wins.

## Phase 1 — AU open data

1. Pick a bounded first slice from the inventory based on the intended research questions, source rights, accessibility, and format. State why those sources were selected.
2. Verify acquisition and document extraction for that slice; preserve source URL, retrieval time, license/rights notes, and content hash.
3. Freeze the corpus snapshot and evaluation queries/judgments. Run the baseline **before** changing retrieval.
4. Add or configure the vector retrieval path only after confirming the current indexing/search path and its owner. Keep a lexical-only run as the without control.
5. Run the paired comparison, report the results, and decide whether to expand AU coverage or revise/stop the approach.

The source inventory currently gives no validated total page count, aggregate storage, embedding duration, or query baseline. Measure those on the selected slice rather than extrapolating from the count of source rows.

## Phase 2 — arXiv metadata search

After Phase 1 has a recorded result, use arXiv metadata as a separate, reproducible corpus: title, abstract, authors, categories, dates, and identifiers as available from the chosen public metadata source. Record the source/version and the actual fields acquired. Do **not** treat metadata-only search as full-text search.

Compare metadata retrieval against a clearly identified lexical-only baseline on a fixed query set with relevance judgments. Report coverage and update cadence. Only proceed to full text if the metadata results demonstrate a specific, material retrieval gap that full text is expected to resolve.

## Phase 3 — arXiv full text (conditional)

This is explicitly out of the initial scope. Before starting, estimate actual corpus size, formats, rights, extraction coverage, and compute/storage requirements from the selected source. Compare metadata-only and full-text retrieval on the same queries and judgments. If the extra corpus does not produce a measured benefit, do not ingest it.

## Guardrails

- A closed-form/vector-search theorem is not evidence of retrieval recall, latency, scaling, or superiority on these corpora. Those require the paired benchmark above.
- Do not claim the vector path is constant-time with respect to corpus size unless the concrete candidate-generation and ranking implementation establishes that bound; top-k over a corpus may still require an index or scan.
- Do not publish speculative quality, speed, cost, model-rank, or full-corpus-size numbers as measurements. Mark estimates as estimates and replace them with recorded runs.
- Keep corpus ingestion and evaluation artifacts in their owning AU/Webfold repositories. Avoid duplicating an existing benchmark track; inspect the owning repository's current task and evaluation setup before implementation.

## Next concrete deliverable

A baseline record for a selected AU slice: source list and rights/status, frozen corpus snapshot, fixed query set with judgments, exact baseline command/configuration, and raw results. That record is the **before** artifact. Only then implement the with/without comparison and record the **after** artifact.
