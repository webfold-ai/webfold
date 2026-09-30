# dev-search-bench

Generated: 2026-09-30T14:57:55.684276563+00:00 · CPU: 13th Gen Intel(R) Core(TM) i5-1340P (16 logical) · rustc 1.96.1 (31fca3adb 2026-06-26)

Offline, dev-runnable bench for webfold's `search` and `map` primitives (the Firecrawl-parity gap named in `webfold-bench`'s REGRESSION-PLAN.md — scrape is covered by the `firecrawl_maxun` lane there; crawl by `webfold index crawl`). Every row below is one real subprocess run of the actual `webfold` CLI binary against the fixture corpus in `bench/dev-search-bench/fixtures/`, scored against `fixtures/gold.json`. No mocks, no reimplemented search/map — see this file's own module doc comment for the exact functions wired.

| Scenario | Site | Queries | Precision | Recall | nDCG@5 | Median latency | Peak RSS | Baseline |
|---|---|---:|---:|---:|---:|---:|---:|---|
| search | devnotes | 3 | 0.56 | 1.00 | 1.00 | 2.96 ms | 6600 kB | self (no comparable dev-runnable offline Firecrawl search/map lane exists) |
| index_search | devnotes | 3 | 0.56 | 1.00 | 1.00 | 5.69 ms | 7568 kB | self (no comparable dev-runnable offline Firecrawl search/map lane exists) |
| index_map | devnotes | 1 | 1.00 | 1.00 | n/a (unranked) | 5.36 ms | 7636 kB | self (no comparable dev-runnable offline Firecrawl search/map lane exists) |
| search | gearhaven | 3 | 0.39 | 1.00 | 1.00 | 2.69 ms | 6628 kB | self (no comparable dev-runnable offline Firecrawl search/map lane exists) |
| index_search | gearhaven | 3 | 0.39 | 1.00 | 1.00 | 5.61 ms | 7512 kB | self (no comparable dev-runnable offline Firecrawl search/map lane exists) |
| index_map | gearhaven | 1 | 1.00 | 1.00 | n/a (unranked) | 4.88 ms | 7820 kB | self (no comparable dev-runnable offline Firecrawl search/map lane exists) |
| search | kitchentales | 3 | 0.33 | 1.00 | 0.71 | 3.22 ms | 6616 kB | self (no comparable dev-runnable offline Firecrawl search/map lane exists) |
| index_search | kitchentales | 3 | 0.33 | 1.00 | 0.71 | 4.09 ms | 7488 kB | self (no comparable dev-runnable offline Firecrawl search/map lane exists) |
| index_map | kitchentales | 1 | 1.00 | 1.00 | n/a (unranked) | 5.46 ms | 7748 kB | self (no comparable dev-runnable offline Firecrawl search/map lane exists) |

*Baseline*: no offline, dev-runnable, saved-fixture Firecrawl `search`/`map` lane exists to compare against (Firecrawl's search/map are hosted-API-only) — this is a REG-1-style explicit scope statement, not an omitted column. Latency is the median of 5 subprocess runs of one representative query per site; RSS is the peak `VmRSS` sampled every 200µs across those same 5 runs (see `dev_search_bench.rs`'s `run_measured` doc comment for the small-workload sampling caveat this implies).
