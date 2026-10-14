# ComputeSDK storage benchmark reading — for the Webfold h2h DoD

Status: comparator reading; not a benchmark result. The two URLs the user pointed to are a public, third-party storage benchmark (ComputeSDK) — not a code-search benchmark. The reading is what the Webfold code-search h2h task can borrow from ComputeSDK's methodology. Reviewed for Operately task `webfold-code-search-h2h-DO7CaNntxYtEQ22rfJyid4`. No new code, no new tree, no push. The webfold-dag/eval/ tree is the system of record for the h2h handoff, and this memo lives there.

## 0. URLs, pages, and what they actually are

- `https://www.computesdk.com/benchmarks/storage` — a leaderboard. The page renders a per-day top-N across object-storage providers, with two sections: "Storage Snapshot Fork" and "Storage Lifecycle". Each section has a Composite Score, where higher is better. The dataset is the small dataset (`10 × 1 MB`). The leaderboard is updated on a recurring schedule (per the page's text: "Independently verified storage lifecycle benchmarks run on a recurring schedule.").
- `https://www.computesdk.com/benchmarks/storage/snapshot-fork/archil` — a per-provider detail page. The page shows the four op timings (Snapshot Create, Fork (from snapshot), Fork (from live), First Read) with median / P95 / P99, a Composite score, and a per-day history.

The two pages are in the **storage** domain, not the code-search domain. Webfold's code-search h2h task is on a different axis (retrieval quality, retrieval latency, verifiability, recall). The relevance of the ComputeSDK reading is methodological, not numerical: how does an externally-published, frequently-updated benchmark hold its numbers, what does it publish, and what does it publish when a provider fails?

## 1. The dataset and operations

Per the per-provider page (`/benchmarks/storage/snapshot-fork/archil`): the dataset is **10 objects, 1 MB each, 10 MB total**. The operations are:

| operation | what it measures |
|---|---|
| `seedMs` | write the dataset to a fresh bucket (one-time per iteration) |
| `snapshotCreateMs` | create a snapshot of the bucket |
| `forkFromSnapshotMs` | create a new bucket from the snapshot |
| `forkFromLiveMs` | create a new bucket from the live (non-snapshot) bucket |
| `forkFirstReadMs` | read the first byte of the first object in the new bucket |
| `compositeScore` | a 0-100 derived score (formula not published) |
| `successRate` | the fraction of iterations where all four ops succeeded |

The four ops (snapshot / fork-from-snapshot / fork-from-live / first-read) are run for 100 iterations; the per-iteration data is the raw `seedMs / snapshotCreateMs / forkFromSnapshotMs / forkFromLiveMs / forkFirstReadMs` per iteration. The summary is `median / p95 / p99` over the 100 iterations. The composite is derived from the summary, but the formula is not published. The successRate is `1.0` for a clean run, `0.0` for a run that failed every iteration.

The dataset is small (10 MB). The shape — seed, snapshot, fork, first read — is the standard object-storage lifecycle. The page does not publish larger datasets in the same view; the "small dataset" is the named, frozen one for the leaderboard.

## 2. The leaderboard

From the `historyData` block on the tigris page (the data is shared across all per-provider pages; each page re-prints the same history). The most recent date, 2026-10-09, gives:

| provider | composite | snapshotCreate | forkFromSnapshot | forkFromLive | forkFirstRead |
|---|---:|---:|---:|---:|---:|
| archil | 0.00 | 0 ms | 0 ms | 0 ms | 0 ms |
| aws-s3 | 0.00 | 0 ms | 0 ms | 0 ms | 0 ms |
| azure-blob | 98.08 | 1089 ms | 1113 ms | 2175 ms | 35 ms |
| cloudflare-r2 | (none) | (none) | (none) | (none) | (none) |
| mosaic | 0.00 | 0 ms | 0 ms | 0 ms | 0 ms |
| neon | (none) | (none) | (none) | (none) | (none) |
| tensorlake | 99.78 | 31 ms | 208 ms | 249 ms | 91 ms |
| tigris | 99.77 | 119 ms | 82 ms | 298 ms | 193 ms |

`archil`, `aws-s3`, and `mosaic` all show 0% success on the 2026-10-09 run, with the underlying iteration block reading `error: "Unauthorized - Access Denied"` (from the archil page). `cloudflare-r2` and `neon` show no data on that date. The 0% runs are not a verdict on the provider's snapshot/fork capability; they are a record of a failed authorization for the ComputeSDK benchmark harness on that day. The page is honest about this — it shows the per-day data, the `successRate`, and the `error`, but it does not aggregate a single number that hides the failure.

## 3. The methodological lesson for the h2h task

The h2h task description specifies four columns: `nDCG@10`, `recall@50`, `p50/p95 latency`, `verifiable-answer rate`. The ComputeSDK reading suggests a small set of changes to the existing h2h DoD (per `webfold-dag/reports/iotadb-h2h-harness-skeleton-memo.md`) and the corpus-DoD memo (per `webfold-dag/reports/iotadb-code-search-corpus-dod-memo.md`). None of these is a new requirement; they tighten existing ones.

1. **Publish the per-query raw data, not just the aggregate.** The ComputeSDK page publishes the per-iteration `seedMs / snapshotCreateMs / forkFromSnapshotMs / forkFromLiveMs / forkFirstReadMs` AND the summary stats AND the composite. The h2h DoD says "one JSON per system per query, with the top-K, the score, the latency, the `verifiable` flag, the `extras`, and a SHA-256 of the JSON." That is the per-query raw data. Keep it. The per-query summary stats (median / P95 / P99 across N=20 repeats) are reported in the report's speed-columns section, not the per-query JSON. Both are in the h2h harness skeleton; this is a reminder, not a new requirement.

2. **Publish the failure as a first-class data point.** ComputeSDK's `successRate: 0` for archil on 2026-10-09 is a failure, not a hidden number. The h2h DoD says "the verifiable rate is 1.0 for Webfold, 0.0 for Firecrawl and Exa by construction" — same shape. The harness's per-query JSON should record the failure mode, not just the latency. The h2h harness skeleton says the JSON carries `top_k`, `latency_ms`, `verifiable`, and `extras`; the failure mode is a natural extension of `extras`. Recommend: add an explicit `error: Option<String>` field to `SystemResponse` in the harness skeleton's `system.rs`. (DoD-implementation note, not a design change.)

3. **Pin the corpus and publish the pin in the report.** ComputeSDK's leaderboard re-uses the same `10 × 1 MB` dataset every day. The h2h DoD says the freeze is a `pinned_at_utc` value plus a per-repo SHA-256; the report cites the manifest SHA-256 as the report-binding. Keep it. The reminder is: the per-iteration data and the per-day data are useful, but only if the dataset pin is in the report. The h2h report template (per the corpus-DoD memo §6) already says so; this is a reminder, not a change.

4. **Hold the harness protocol fixed across days.** ComputeSDK publishes the same dataset, the same iteration count, the same summary stats, and the same composite formula across days. The h2h harness skeleton says the runner drops the first 5 of N=20 warm calls per query; the report cites the harness revision; the corpus cite the pinned SHA-256. Keep it.

5. **Don't claim a number without the underlying raw data.** ComputeSDK's composite is a derived score; the formula is not published. The h2h DoD already says "no competitor performance, scale, or cost claim without the measured number on the frozen snapshot" and "the four columns are nDCG@10, recall@50, p50/p95 latency, verifiable-answer rate" with the per-query JSON as the binding. This is a stronger version of the same rule. The reminder is: cite the JSON SHA-256 in the report, not just the aggregate.

## 4. What is not transferable

ComputeSDK's `compositeScore` is a derived metric whose formula is not public. Webfold's h2h DoD already names four explicit columns (nDCG@10, recall@50, p50/p95 latency, verifiable-answer rate), each with a public definition. We do not need a single composite; the four columns are the report. The h2h harness skeleton's `metrics.rs` has the four functions in pure code; the report template has the four columns in nine sections. The composite is not an answer to the h2h question.

ComputeSDK's `successRate` is a single per-iteration binary (the iteration either succeeded or it didn't). Webfold's `verifiable` is similar: the answer is either computable from the freeze (1.0) or it requires a hosted call (0.0). The `verifiable` field is the h2h analog of `successRate`, with the same shape (a single per-query flag) but a different definition (the data path, not the success of the call).

ComputeSDK's `archil` page is in the storage domain. The `error: "Unauthorized - Access Denied"` does not mean Archil is a bad storage provider; it means the benchmark harness could not authorize. The h2h report should not make the analogous mistake: a `verifiable: false` for Firecrawl and Exa does not mean they are bad code search engines; it means the answer is computed on demand. The h2h harness's `extras` field already has room to record the failure mode, so the report can describe it.

## 5. The data captured this session

The page was fetched once per minute; the published `historyData` block on the tigris page is the source of the table in §2. The SHA-256 of the `tigris_snapshot-fork` HTML page is not recorded; the per-day data is the binding.

| date | archil | aws-s3 | azure-blob | cloudflare-r2 | mosaic | neon | tensorlake | tigris |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 2026-06-30 | (none) | 98.05 | 99.39 | 97.05 | (none) | (none) | (none) | 99.83 |
| 2026-07-01 | (none) | 98.06 | 99.31 | 97.27 | (none) | (none) | (none) | 99.88 |
| 2026-07-07 | (none) | 97.97 | 99.26 | 97.30 | (none) | (none) | (none) | 99.88 |
| 2026-07-08 | (none) | 98.00 | 99.29 | 97.05 | (none) | (none) | (none) | 99.88 |
| 2026-07-09 | (none) | 98.07 | 99.19 | 97.43 | (none) | (none) | (none) | 99.88 |
| 2026-09-04 | 0.00 | 0.00 | 98.21 | (none) | 0.00 | (none) | 99.80 | 99.83 |
| 2026-09-11 | 0.00 | 0.00 | 98.80 | (none) | 0.00 | (none) | 99.78 | 99.67 |
| 2026-09-18 | 0.00 | 0.00 | 98.94 | (none) | 0.00 | (none) | 99.77 | 99.72 |
| 2026-09-25 | 0.00 | 0.00 | 97.86 | (none) | 0.00 | (none) | 99.76 | 99.64 |
| 2026-10-02 | 0.00 | 0.00 | 98.02 | (none) | 0.00 | (none) | 99.80 | 99.68 |
| 2026-10-09 | 0.00 | 0.00 | 98.08 | (none) | 0.00 | (none) | 99.78 | 99.77 |

This table is a record of the ComputeSDK leaderboard on 2026-10-10 (the day the page was read). It is not a Webfold number and is not a Webfold claim. The h2h report cites the Webfold numbers, not these.

## 6. Evidence pointers

- ComputeSDK storage leaderboard: `https://www.computesdk.com/benchmarks/storage` (HTML, 825,052 bytes, HTTP 200).
- ComputeSDK per-provider detail: `https://www.computesdk.com/benchmarks/storage/snapshot-fork/archil` (HTML, 119,375 bytes, HTTP 200). The same shape is at `…/snapshot-fork/{tigris,aws-s3,azure-blob,mosaic,neon,cloudflare-r2,gcs,vercel-blob}`.
- Per-iteration raw data: 100 iterations per run, with `seedMs / snapshotCreateMs / forkFromSnapshotMs / forkFromLiveMs / forkFirstReadMs` and `error` per iteration.
- Per-run summary: `summary: { snapshotCreateMs: { median, p95, p99 }, ... }` and `compositeScore`, `successRate`.
- Per-day history: `historyData: [{ date, dateTs, <provider>_snapshotCreateMs, <provider>_forkFromSnapshotMs, <provider>_forkFromLiveMs, <provider>_forkFirstReadMs, <provider>_compositeScore }, ...]` keyed by ISO date.
- Prior h2h DoD: `webfold-dag/reports/iotadb-h2h-harness-skeleton-memo.md` (commit `129d4d5`); `webfold-dag/reports/iotadb-code-search-corpus-dod-memo.md` (commit `3a9f93d`); `webfold-dag/reports/au-and-code-search-shared-substrate-memo.md` (commit `9724715`).
- Operately task: `webfold-code-search-h2h-DO7CaNntxYtEQ22rfJyid4`.

## 7. DoD for this reading

- The two URLs were fetched, parsed, and the per-iteration / per-run / per-day data extracted. **pass** (§1, §2, §5).
- The methodological lesson is written as a small set of DoD-implementation notes against the existing h2h memos. **pass** (§3).
- What is not transferable is named. **pass** (§4).
- The data is recorded with date and source URL, not asserted as a Webfold number. **pass** (§5).
- No fifth column, no sixth column, no claim about ComputeSDK's composite formula, no claim about Webfold's code-search performance. **pass** (§0, §4, §5).
