# OpenSERP versus Webfold: saved SERP parser report

Status: **MEASURED FIELD PARITY; MEASURED IN-PROCESS PERFORMANCE**.

The pinned OpenSERP parser units passed for all six listed Go packages:
baidu, bing, duckduckgo, ecosia, google and yandex. The fixture oracle replays
19 saved upstream HTML cases covering results, empty, captcha and blocked
classifications.

Webfold's `serp` entrypoint was run on every identical fixture byte. It matched
the oracle on **19/19 cases**, including normalized `rank`, `absolute_rank`,
`url`, `title`, `snippet`, `ad`, and the classification/error fields. The
adapter filters non-navigable relative controls and deduplicates canonical URLs
at the shared contract boundary. Raw JSONL output is in
`raw/webfold-serp-normalized.jsonl`; per-case stdout is under `raw/webfold/`.

This is saved-fixture conformance, not a live-engine relevance or freshness
claim. The fixtures are public upstream regression data rather than unseen
holdout pages.

## Performance

In-process parser latency was measured on the same 19 fixtures (commit
29c7b0f). OpenSERP has no `BenchmarkParse*HTML` functions in its unit
tests, so a small `bench-openserp` Go driver was authored that imports
each engine's `ParseHTML(io.Reader) ([]core.SearchResult, error)` and
times three repeats per fixture. Webfold's `webfold::serp::normalize` is
timed via `webfold-serp-vs-openserp` in the webfold-bench tree.

Per-fixture (min of 3 repeats, in milliseconds), in-process warm runtime:

| Engine | Fixture | Bytes | Webfold | OpenSERP | Webfold/OpenSERP |
|---|---|---:|---:|---:|---:|
| baidu | search_captcha | 2,295 | 0.10 | 0.11 | 1.1× |
| baidu | search_no_results | 80,412 | 1.27 | 2.25 | 1.8× |
| baidu | search_results | 177,056 | **4.16** | **20.90** | **5.0×** |
| bing | search_results | 143,522 | 4.51 | 21.05 | 4.7× |
| duckduckgo | search_results | 91,169 | 3.06 | 8.56 | 2.8× |
| ecosia | search_results | 65,917 | 0.99 | 3.98 | 4.0× |
| ecosia | images_results | 246,625 | 3.39 | 10.67 | 3.1× |
| google | search_results | 152,906 | 3.56 | 9.96 | 2.8× |
| yandex | search_results | 137,819 | 1.58 | 7.47 | 4.7× |

Median per-fixture ratio: **4.7× faster** (webfold in-process vs openserp
in-process). Aggregate throughput: 5.45 MiB/s (webfold) vs 1.19 MiB/s
(openserp) on the same 19 fixtures.

Raw data:
- `raw/perf/webfold-serp-perf.jsonl` -- webfold_cli subprocess (5–15 ms/call)
- `raw/perf/openserp-perf.jsonl` -- openserp Go driver in-process
- `raw/perf/upstream-parser-bench.txt` -- go test outputs (parser unit pass/fail)
- `raw/perf/summary.json` -- aggregated per-engine webfold timings
- `webfold-bench/bench/results/serp-vs-openserp-2026-09-25.json` -- webfold in-process

