# Scores (1000 URLs; scorer = reimplementation; tokenizer = cl100k_base)

| tool | cov(truth) bigram=PRIMARY | cov unigram (loose) | cov 5-gram | cov(clean) bigram | cov(all 1000) | recall | F1 (lie) | P (lie) | P (literal) | p50 ms | p95 ms | tokens saved (agg / median) | n tok |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| curl | 53.3% (n=850) | 59.5% | 47.8% | 54.3% (n=822) | 49.3% | 0.436 | 0.135 | 0.545 | 0.229 | 926 | 3,149 | 96.4% / 95.8% | 584 |
| playwright | 60.7% (n=850) | 68.1% | 53.8% | 61.9% (n=822) | 56.0% | 0.485 | 0.151 | 0.479 | 0.294 | 9,902 | 24,351 | 97.2% / 96.8% | 663 |
| trafilatura | 48.7% (n=850) | 55.8% | 43.2% | 49.5% (n=822) | 45.5% | 0.348 | 0.366 | 0.927 | 0.422 | 1,154 | 9,637 | 98.1% / 98.8% | 590 |
| readability | 37.1% (n=850) | 44.8% | 32.5% | 37.7% (n=822) | 35.1% | 0.266 | 0.285 | 0.952 | 0.443 | 243 | 1,631 | 98.5% / 99.2% | 537 |
| webfold-md | 50.6% (n=850) | 57.4% | 46.2% | 51.3% (n=822) | 47.1% | 0.393 | 0.395 | 0.912 | 0.399 | 7 | 20 | 94.4% / 97.8% | 594 |
| webfold-native | 56.6% (n=850) | 63.8% | 50.7% | 56.3% (n=822) | 51.7% | 0.447 | 0.358 | 0.807 | 0.334 | 903 | 3,462 | 93.0% / 94.7% | 615 |

## Failure causes (all rows; one cause per URL)

| tool | success | low_coverage | timeout | http_error | blocked | sandbox_egress | empty | network_error | robots | crash |
|---|---|---|---|---|---|---|---|---|---|---|
| curl | 492 | 90 | 1 | 114 | 187 | 13 | 73 | 30 | 0 | 0 |
| playwright | 557 | 107 | 27 | 125 | 100 | 12 | 42 | 23 | 0 | 7 |
| trafilatura | 454 | 135 | 15 | 110 | 185 | 13 | 46 | 42 | 0 | 0 |
| readability | 350 | 185 | 2 | 110 | 186 | 13 | 96 | 42 | 0 | 16 |
| webfold-md | 470 | 121 | 2 | 114 | 188 | 13 | 62 | 30 | 0 | 0 |
| webfold-native | 517 | 99 | 1 | 128 | 126 | 12 | 65 | 7 | 45 | 0 |

## Coverage decomposition (truth rows): lower bound = failures count as misses; given-fetched = only rows whose page was fetched; bounds count blocked / all-unfetched rows as covered

| tool | n truth | covered (lower bound) | fetched n | covered given fetched | upper bound: blocked+egress as covered | upper bound: all unfetched as covered | retried (ok after retry / retried) | all-1000 denominator, empty-truth rows free: bigram / unigram |
|---|---|---|---|---|---|---|---|---|
| curl | 850 | 53.3% | 543 | 83.4% | 72.7% | 89.4% | 7/55 | 60.3% / 65.6% |
| playwright | 850 | 60.7% | 622 | 82.8% | 70.9% | 87.5% | 26/103 | 66.6% / 72.9% |
| trafilatura | 850 | 48.7% | 549 | 75.4% | 67.9% | 84.1% | 0/0 | 56.4% / 62.4% |
| readability | 850 | 37.1% | 500 | 63.0% | 56.4% | 78.2% | 0/0 | 46.5% / 53.1% |
| webfold-md | 850 | 50.6% | 551 | 78.0% | 70.1% | 85.8% | 0/0 | 58.0% / 63.8% |
| webfold-native | 850 | 56.6% | 580 | 82.9% | 69.4% | 88.4% | 0/19 | 63.1% / 69.2% |

## lie_text leakage (rows with both snippets; dataset card: a good scrape contains truth_text and not lie_text)

| tool | mean fraction of lie lines leaked | rows with any leak | rows with any leak, among covered | strict pass (covered and no leak) |
|---|---|---|---|---|
| curl | 45.5% | 55.2% | 92.8% | 3.9% |
| playwright | 52.1% | 64.6% | 93.1% | 4.3% |
| trafilatura | 7.3% | 26.0% | 44.7% | 27.4% |
| readability | 4.8% | 19.5% | 39.0% | 23.0% |
| webfold-md | 8.8% | 30.8% | 51.9% | 24.7% |
| webfold-native | 19.3% | 41.8% | 66.3% | 19.0% |

## Latency (ms; ok-only | all attempts that recorded a latency)

| tool | p50 | p90 | p95 | p99 | all p50 | all p95 |
|---|---|---|---|---|---|---|
| curl | 926 | 2,439 | 3,149 | 5,538 | 744 | 3,335 |
| playwright | 9,902 | 19,754 | 24,351 | 28,411 | 8,855 | 26,245 |
| trafilatura | 1,154 | 6,055 | 9,637 | 20,535 | 1,131 | 12,272 |
| readability | 243 | 1,076 | 1,631 | 4,805 | 221 | 1,639 |
| webfold-md | 7 | 16 | 20 | 57 | 7 | 22 |
| webfold-native | 903 | 2,759 | 3,462 | 5,520 | 810 | 3,685 |

## Gap classes (URLs with truth_text that the tool did not cover)

- **curl**: bot_blocked+rendered_ref_also_misses: 99, low_coverage+rendered_ref_also_misses: 75, transport_http_error+rendered_ref_also_misses: 62, bot_blocked+rendered_ref_covers(JS/engine gap): 60, empty_output+rendered_ref_also_misses: 40, transport_network_error+rendered_ref_also_misses: 20, empty_output+rendered_ref_covers(JS/engine gap): 17, low_coverage+rendered_ref_covers(JS/engine gap): 15, transport_sandbox_egress+rendered_ref_also_misses: 5, transport_http_error+rendered_ref_covers(JS/engine gap): 2, transport_sandbox_egress+rendered_ref_covers(JS/engine gap): 1, transport_network_error+rendered_ref_covers(JS/engine gap): 1
- **playwright**: low_coverage: 223, bot_blocked: 81, empty_output: 30
- **trafilatura**: bot_blocked+rendered_ref_also_misses: 98, low_coverage+rendered_ref_also_misses: 82, bot_blocked+rendered_ref_covers(JS/engine gap): 59, transport_http_error+rendered_ref_also_misses: 59, low_coverage+rendered_ref_covers(JS/engine gap): 53, transport_network_error+rendered_ref_also_misses: 26, empty_output+rendered_ref_also_misses: 21, transport_timeout+rendered_ref_also_misses: 13, empty_output+rendered_ref_covers(JS/engine gap): 10, transport_network_error+rendered_ref_covers(JS/engine gap): 6, transport_sandbox_egress+rendered_ref_also_misses: 5, transport_http_error+rendered_ref_covers(JS/engine gap): 2, transport_sandbox_egress+rendered_ref_covers(JS/engine gap): 1, transport_timeout+rendered_ref_covers(JS/engine gap): 1
- **readability**: low_coverage+rendered_ref_covers(JS/engine gap): 110, bot_blocked+rendered_ref_also_misses: 98, low_coverage+rendered_ref_also_misses: 75, bot_blocked+rendered_ref_covers(JS/engine gap): 60, transport_http_error+rendered_ref_also_misses: 59, empty_output+rendered_ref_covers(JS/engine gap): 41, empty_output+rendered_ref_also_misses: 37, transport_network_error+rendered_ref_also_misses: 26, transport_crash+rendered_ref_also_misses: 14, transport_network_error+rendered_ref_covers(JS/engine gap): 6, transport_sandbox_egress+rendered_ref_also_misses: 5, transport_http_error+rendered_ref_covers(JS/engine gap): 2, transport_sandbox_egress+rendered_ref_covers(JS/engine gap): 1, transport_timeout+rendered_ref_also_misses: 1
- **webfold-md**: bot_blocked+rendered_ref_also_misses: 100, low_coverage+rendered_ref_also_misses: 83, transport_http_error+rendered_ref_also_misses: 62, bot_blocked+rendered_ref_covers(JS/engine gap): 60, low_coverage+rendered_ref_covers(JS/engine gap): 38, empty_output+rendered_ref_also_misses: 35, transport_network_error+rendered_ref_also_misses: 20, empty_output+rendered_ref_covers(JS/engine gap): 12, transport_sandbox_egress+rendered_ref_also_misses: 5, transport_http_error+rendered_ref_covers(JS/engine gap): 2, transport_sandbox_egress+rendered_ref_covers(JS/engine gap): 1, transport_timeout+rendered_ref_also_misses: 1, transport_network_error+rendered_ref_covers(JS/engine gap): 1
- **webfold-native**: low_coverage+rendered_ref_also_misses: 77, transport_http_error+rendered_ref_also_misses: 70, bot_blocked+rendered_ref_also_misses: 70, empty_output+rendered_ref_also_misses: 36, bot_blocked+rendered_ref_covers(JS/engine gap): 34, transport_robots+rendered_ref_also_misses: 24, low_coverage+rendered_ref_covers(JS/engine gap): 22, transport_robots+rendered_ref_covers(JS/engine gap): 13, empty_output+rendered_ref_covers(JS/engine gap): 12, transport_sandbox_egress+rendered_ref_also_misses: 5, transport_network_error+rendered_ref_also_misses: 3, transport_http_error+rendered_ref_covers(JS/engine gap): 3
