# Scores (1000 URLs; scorer = reimplementation; tokenizer = cl100k_base)

| tool | cov(truth) bigram=PRIMARY | cov unigram (loose) | cov 5-gram | cov(clean) bigram | cov(all 1000) | recall | F1 (lie) | P (lie) | P (literal) | p50 ms | p95 ms | tokens saved (agg / median) | n tok |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| curl | 53.3% (n=850) | 59.5% | 47.8% | 54.3% (n=822) | 49.3% | 0.436 | 0.135 | 0.545 | 0.229 | 926 | 3,149 | 96.4% / 95.8% | 584 |
| playwright | 60.7% (n=850) | 68.1% | 53.8% | 61.9% (n=822) | 56.0% | 0.485 | 0.151 | 0.479 | 0.294 | 9,902 | 24,351 | 97.2% / 96.8% | 663 |
| trafilatura | 48.7% (n=850) | 55.8% | 43.2% | 49.5% (n=822) | 45.5% | 0.348 | 0.366 | 0.927 | 0.422 | 1,154 | 9,637 | 98.1% / 98.8% | 590 |
| readability | 37.1% (n=850) | 44.8% | 32.5% | 37.7% (n=822) | 35.1% | 0.266 | 0.285 | 0.952 | 0.443 | 243 | 1,631 | 98.5% / 99.2% | 537 |
| webfold-md | 50.4% (n=850) | 57.2% | 45.9% | 51.1% (n=822) | 46.9% | 0.388 | 0.391 | 0.913 | 0.397 | 22 | 57 | 94.3% / 97.8% | 591 |
| webfold | 50.4% (n=850) | 58.2% | 45.9% | 51.1% (n=822) | 52.9% | 0.390 | 0.390 | 0.906 | 0.356 | 773 | 3,210 | 94.9% / 97.7% | 776 |
| webfold-native | 54.8% (n=850) | 62.6% | 49.4% | 55.8% (n=822) | 50.1% | 0.435 | 0.355 | 0.807 | 0.337 | 811 | 3,334 | 91.8% / 94.4% | 612 |
| webfold-bulk | 53.1% (n=850) | 60.8% | 47.9% | 54.0% (n=822) | 48.4% | 0.406 | 0.409 | 0.904 | 0.403 | 1,000 | 4,016 | 95.1% / 97.4% | 598 |
| webfold-headless | 54.9% (n=850) | 64.4% | 49.5% | 56.0% (n=822) | 57.5% | 0.435 | 0.357 | 0.802 | 0.301 | 660 | 3,139 | 92.8% / 95.3% | 781 |

## Failure causes (all rows; one cause per URL)

| tool | success | low_coverage | timeout | http_error | blocked | sandbox_egress | empty | network_error | robots | crash |
|---|---|---|---|---|---|---|---|---|---|---|
| curl | 492 | 90 | 1 | 114 | 187 | 13 | 73 | 30 | 0 | 0 |
| playwright | 557 | 107 | 27 | 125 | 100 | 12 | 42 | 23 | 0 | 7 |
| trafilatura | 454 | 135 | 15 | 110 | 185 | 13 | 46 | 42 | 0 | 0 |
| readability | 350 | 185 | 2 | 110 | 186 | 13 | 96 | 42 | 0 | 16 |
| webfold-md | 468 | 120 | 6 | 114 | 188 | 13 | 61 | 30 | 0 | 0 |
| webfold | 524 | 204 | 3 | 6 | 49 | 11 | 132 | 29 | 42 | 0 |
| webfold-native | 501 | 113 | 2 | 128 | 122 | 12 | 73 | 6 | 43 | 0 |
| webfold-bulk | 484 | 116 | 0 | 135 | 117 | 1 | 42 | 17 | 88 | 0 |
| webfold-headless | 572 | 213 | 2 | 0 | 16 | 11 | 135 | 7 | 44 | 0 |

## Coverage decomposition (truth rows): lower bound = failures count as misses; given-fetched = only rows whose page was fetched; bounds count blocked / all-unfetched rows as covered

| tool | n truth | covered (lower bound) | fetched n | covered given fetched | upper bound: blocked+egress as covered | upper bound: all unfetched as covered | retried (ok after retry / retried) | all-1000 denominator, empty-truth rows free: bigram / unigram |
|---|---|---|---|---|---|---|---|---|
| curl | 850 | 53.3% | 543 | 83.4% | 72.7% | 89.4% | 7/55 | 60.3% / 65.6% |
| playwright | 850 | 60.7% | 622 | 82.8% | 70.9% | 87.5% | 26/103 | 66.6% / 72.9% |
| trafilatura | 850 | 48.7% | 549 | 75.4% | 67.9% | 84.1% | 0/0 | 56.4% / 62.4% |
| readability | 850 | 37.1% | 500 | 63.0% | 56.4% | 78.2% | 0/0 | 46.5% / 53.1% |
| webfold-md | 850 | 50.4% | 548 | 78.1% | 69.9% | 85.9% | 0/0 | 57.8% / 63.6% |
| webfold | 850 | 50.4% | 632 | 67.7% | 56.0% | 76.0% | 3/46 | 57.8% / 64.5% |
| webfold-native | 850 | 54.8% | 579 | 80.5% | 67.1% | 86.7% | 0/19 | 61.6% / 68.2% |
| webfold-bulk | 850 | 53.1% | 567 | 79.5% | 64.2% | 86.4% | 0/0 | 60.1% / 66.7% |
| webfold-headless | 850 | 54.9% | 680 | 68.7% | 56.9% | 74.9% | 0/20 | 61.7% / 69.7% |

## lie_text leakage (rows with both snippets; dataset card: a good scrape contains truth_text and not lie_text)

| tool | mean fraction of lie lines leaked | rows with any leak | rows with any leak, among covered | strict pass (covered and no leak) |
|---|---|---|---|---|
| curl | 45.5% | 55.2% | 92.8% | 3.9% |
| playwright | 52.1% | 64.6% | 93.1% | 4.3% |
| trafilatura | 7.3% | 26.0% | 44.7% | 27.4% |
| readability | 4.8% | 19.5% | 39.0% | 23.0% |
| webfold-md | 8.7% | 30.8% | 52.1% | 24.5% |
| webfold | 9.4% | 33.2% | 53.1% | 24.0% |
| webfold-native | 19.3% | 41.7% | 66.0% | 19.0% |
| webfold-bulk | 9.6% | 33.8% | 53.2% | 25.3% |
| webfold-headless | 19.8% | 43.8% | 65.7% | 19.2% |

## Latency (ms; ok-only | all attempts that recorded a latency)

| tool | p50 | p90 | p95 | p99 | all p50 | all p95 |
|---|---|---|---|---|---|---|
| curl | 926 | 2,439 | 3,149 | 5,538 | 744 | 3,335 |
| playwright | 9,902 | 19,754 | 24,351 | 28,411 | 8,855 | 26,245 |
| trafilatura | 1,154 | 6,055 | 9,637 | 20,535 | 1,131 | 12,272 |
| readability | 243 | 1,076 | 1,631 | 4,805 | 221 | 1,639 |
| webfold-md | 22 | 46 | 57 | 161 | 22 | 62 |
| webfold | 773 | 2,228 | 3,210 | 6,400 | 705 | 3,229 |
| webfold-native | 811 | 2,405 | 3,334 | 6,532 | 736 | 3,643 |
| webfold-bulk | 1,000 | 2,869 | 4,016 | 7,474 | 1,000 | 4,016 |
| webfold-headless | 660 | 2,142 | 3,139 | 15,245 | 600 | 3,141 |

## Gap classes (URLs with truth_text that the tool did not cover)

- **curl**: bot_blocked+rendered_ref_also_misses: 99, low_coverage+rendered_ref_also_misses: 75, transport_http_error+rendered_ref_also_misses: 62, bot_blocked+rendered_ref_covers(JS/engine gap): 60, empty_output+rendered_ref_also_misses: 40, transport_network_error+rendered_ref_also_misses: 20, empty_output+rendered_ref_covers(JS/engine gap): 17, low_coverage+rendered_ref_covers(JS/engine gap): 15, transport_sandbox_egress+rendered_ref_also_misses: 5, transport_http_error+rendered_ref_covers(JS/engine gap): 2, transport_sandbox_egress+rendered_ref_covers(JS/engine gap): 1, transport_network_error+rendered_ref_covers(JS/engine gap): 1
- **playwright**: low_coverage: 223, bot_blocked: 81, empty_output: 30
- **trafilatura**: bot_blocked+rendered_ref_also_misses: 98, low_coverage+rendered_ref_also_misses: 82, bot_blocked+rendered_ref_covers(JS/engine gap): 59, transport_http_error+rendered_ref_also_misses: 59, low_coverage+rendered_ref_covers(JS/engine gap): 53, transport_network_error+rendered_ref_also_misses: 26, empty_output+rendered_ref_also_misses: 21, transport_timeout+rendered_ref_also_misses: 13, empty_output+rendered_ref_covers(JS/engine gap): 10, transport_network_error+rendered_ref_covers(JS/engine gap): 6, transport_sandbox_egress+rendered_ref_also_misses: 5, transport_http_error+rendered_ref_covers(JS/engine gap): 2, transport_sandbox_egress+rendered_ref_covers(JS/engine gap): 1, transport_timeout+rendered_ref_covers(JS/engine gap): 1
- **readability**: low_coverage+rendered_ref_covers(JS/engine gap): 110, bot_blocked+rendered_ref_also_misses: 98, low_coverage+rendered_ref_also_misses: 75, bot_blocked+rendered_ref_covers(JS/engine gap): 60, transport_http_error+rendered_ref_also_misses: 59, empty_output+rendered_ref_covers(JS/engine gap): 41, empty_output+rendered_ref_also_misses: 37, transport_network_error+rendered_ref_also_misses: 26, transport_crash+rendered_ref_also_misses: 14, transport_network_error+rendered_ref_covers(JS/engine gap): 6, transport_sandbox_egress+rendered_ref_also_misses: 5, transport_http_error+rendered_ref_covers(JS/engine gap): 2, transport_sandbox_egress+rendered_ref_covers(JS/engine gap): 1, transport_timeout+rendered_ref_also_misses: 1
- **webfold-md**: bot_blocked+rendered_ref_also_misses: 100, low_coverage+rendered_ref_also_misses: 83, transport_http_error+rendered_ref_also_misses: 62, bot_blocked+rendered_ref_covers(JS/engine gap): 60, low_coverage+rendered_ref_covers(JS/engine gap): 37, empty_output+rendered_ref_also_misses: 31, transport_network_error+rendered_ref_also_misses: 20, empty_output+rendered_ref_covers(JS/engine gap): 15, transport_timeout+rendered_ref_also_misses: 5, transport_sandbox_egress+rendered_ref_also_misses: 5, transport_http_error+rendered_ref_covers(JS/engine gap): 2, transport_sandbox_egress+rendered_ref_covers(JS/engine gap): 1, transport_network_error+rendered_ref_covers(JS/engine gap): 1
- **webfold**: low_coverage+rendered_ref_also_misses: 156, empty_output+rendered_ref_also_misses: 71, low_coverage+rendered_ref_covers(JS/engine gap): 48, empty_output+rendered_ref_covers(JS/engine gap): 36, bot_blocked+rendered_ref_covers(JS/engine gap): 23, transport_robots+rendered_ref_also_misses: 23, bot_blocked+rendered_ref_also_misses: 21, transport_network_error+rendered_ref_also_misses: 18, transport_robots+rendered_ref_covers(JS/engine gap): 13, transport_sandbox_egress+rendered_ref_also_misses: 4, transport_http_error+rendered_ref_also_misses: 3, transport_timeout+rendered_ref_also_misses: 2, transport_http_error+rendered_ref_covers(JS/engine gap): 2, transport_network_error+rendered_ref_covers(JS/engine gap): 2
- **webfold-native**: low_coverage+rendered_ref_also_misses: 85, transport_http_error+rendered_ref_also_misses: 69, bot_blocked+rendered_ref_also_misses: 69, empty_output+rendered_ref_also_misses: 45, bot_blocked+rendered_ref_covers(JS/engine gap): 30, low_coverage+rendered_ref_covers(JS/engine gap): 28, transport_robots+rendered_ref_also_misses: 23, transport_robots+rendered_ref_covers(JS/engine gap): 13, empty_output+rendered_ref_covers(JS/engine gap): 12, transport_sandbox_egress+rendered_ref_also_misses: 5, transport_network_error+rendered_ref_also_misses: 3, transport_http_error+rendered_ref_covers(JS/engine gap): 2
- **webfold-bulk**: low_coverage+rendered_ref_also_misses: 81, transport_http_error+rendered_ref_also_misses: 74, bot_blocked+rendered_ref_also_misses: 67, transport_robots+rendered_ref_also_misses: 50, low_coverage+rendered_ref_covers(JS/engine gap): 35, bot_blocked+rendered_ref_covers(JS/engine gap): 27, empty_output+rendered_ref_also_misses: 19, transport_robots+rendered_ref_covers(JS/engine gap): 14, transport_network_error+rendered_ref_also_misses: 12, empty_output+rendered_ref_covers(JS/engine gap): 11, transport_http_error+rendered_ref_covers(JS/engine gap): 8, transport_sandbox_egress+rendered_ref_also_misses: 1
- **webfold-headless**: low_coverage+rendered_ref_also_misses: 175, empty_output+rendered_ref_also_misses: 81, low_coverage+rendered_ref_covers(JS/engine gap): 38, empty_output+rendered_ref_covers(JS/engine gap): 30, transport_robots+rendered_ref_also_misses: 24, transport_robots+rendered_ref_covers(JS/engine gap): 13, bot_blocked+rendered_ref_also_misses: 8, bot_blocked+rendered_ref_covers(JS/engine gap): 5, transport_sandbox_egress+rendered_ref_also_misses: 4, transport_network_error+rendered_ref_also_misses: 4, transport_timeout+rendered_ref_covers(JS/engine gap): 1
