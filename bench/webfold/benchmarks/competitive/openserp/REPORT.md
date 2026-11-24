# OpenSERP comparison: retained results

The saved regression oracle contains 19 cases across six engines. The retained
normalized outputs report 19/19 field/classification agreement. This is a
saved-fixture conformance result; public fixtures were available during development.

## Historical parser timing, corrected 2026-09-30

The table recomputes the 2026-09-25 in-process Webfold receipt and the retained
Go driver receipt. Both select each fixture's minimum of three timings. Input
byte counts agree on all 19 joined engine/fixture keys. Neither minimum-of-three
nor the aggregate below is a paired confidence-interval result.

| Fixture | Bytes | Webfold ms | OpenSERP ms | OpenSERP / Webfold |
|---|---:|---:|---:|---:|
| baidu/search_captcha.html | 2295 | 0.1006 | 0.1080 | 1.073 |
| baidu/search_no_results.html | 80412 | 1.2690 | 2.2523 | 1.775 |
| baidu/search_results.html | 177056 | 4.1589 | 20.9030 | 5.026 |
| bing/search_results.html | 143522 | 4.5112 | 21.0474 | 4.666 |
| duckduckgo/search_results.html | 91169 | 3.0574 | 8.5621 | 2.800 |
| ecosia/images_no_results.html | 65395 | 0.9036 | 2.3558 | 2.607 |
| ecosia/images_results.html | 246625 | 3.3874 | 10.6733 | 3.151 |
| ecosia/search_captcha.html | 766 | 0.0223 | 0.0537 | 2.409 |
| ecosia/search_no_results.html | 67080 | 0.7971 | 2.8447 | 3.569 |
| ecosia/search_results.html | 65917 | 0.9878 | 3.9841 | 4.033 |
| google/search_captcha.html | 2232 | 0.0585 | 0.0796 | 1.360 |
| google/search_captcha_new.html | 3229 | 0.0610 | 0.0920 | 1.508 |
| google/search_no_results.html | 28730 | 0.7165 | 2.0331 | 2.837 |
| google/search_results.html | 152906 | 3.5609 | 9.9601 | 2.797 |
| google/search_soft_block.html | 349 | 0.0076 | 0.0190 | 2.520 |
| google/search_sorry.html | 1846 | 0.0264 | 0.0408 | 1.542 |
| yandex/search_captcha.html | 3531 | 0.0781 | 0.0786 | 1.006 |
| yandex/search_no_results.html | 54957 | 0.3651 | 0.5136 | 1.407 |
| yandex/search_results.html | 137819 | 1.5796 | 7.4654 | 4.726 |

Median of the 19 per-fixture ratios: **2.607205×**.
Aggregate input bytes divided by summed minimum times: **49.296414 MiB/s**
for Webfold and **13.586114 MiB/s** for OpenSERP.
The previous 4.7×, 5.45 MiB/s and 1.19 MiB/s summary is withdrawn: those
numbers do not reproduce from these retained records. The old table's ratio
heading was also reversed.

Sources: [Webfold in-process receipt](raw/perf/webfold-in-process-20260925.json)
(SHA-256 `d23bf0dfb8685e1e9849a01b4c82fc4796545515b8e93672c41a63de5d7bb003`) and
[OpenSERP receipt](../../../../competitive/openserp/raw/perf/openserp-perf.jsonl).
The original Webfold file came from
[webfold](https://github.com/webfold-ai/webfold/blob/main/bench/bench/results/serp-vs-openserp-2026-09-25.json).
`raw/perf/webfold-serp-perf.jsonl` and `summary.json` time subprocess calls and
must not be substituted into this in-process table.

## Acceptance boundary

The OpenSERP source revision is
`29c7b0fbe09640160efcfc1f1e04e60e0fbe60e9`. These receipts are historical;
a fresh matched run with complete build provenance, quiet paired execution and
the preregistered interval is still needed for a current performance WIN under
[PLAN.md](../../../../competitive/PLAN.md). This correction performs arithmetic on existing records;
it does not remeasure either implementation or establish live search quality.

## Reporting harness repair

The old process-inclusive CLI script overstated its bytes-per-second field by
1,000 times and masked failed CLI/Go commands. Those paths are now repaired.
The reporting gate checks 2000 B/s and 1.953125 KiB/s for 1000 bytes in 0.5 seconds,
and propagates synthetic CLI 17 / Go 19 exits without a success summary:

```sh
python3 benchmarks/competitive/openserp/scripts/verify_perf_units.py
python3 benchmarks/competitive/openserp/scripts/verify_perf_units.py --controls
```

Four disposable wrong-unit/ignored-status mutants fail assertions. These are
reporting unit tests. They do not remeasure a parser or make the two timed work
boundaries equivalent. Historical raw records remain unchanged.
