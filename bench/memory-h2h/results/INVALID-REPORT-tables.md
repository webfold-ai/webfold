# memory-h2h stage-1 baseline tables (generated)

### HAND-LABELLED, all sites (47 queries; errors count as zero recall)

| system | n | recall@1 | recall@5 | recall@10 | MRR | nDCG@10 |
|---|---|---|---|---|---|---|
| control: random ranker [control-random] | 47 | 0.000 | 0.021 | 0.021 | 0.005 | 0.009 |
| control: reversed ref-bm25 (in-harness) [control-reversed] | 47 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 |
| memvid-core 2.0.140 lex (BM25/Tantivy), 1200-char frames, sanitized query, sketch pre-filter ON (default), default term matching [memvid-D] | 47 | 0.234 | 0.234 | 0.234 | 0.234 | 0.234 |
| memvid-core 2.0.140 lex (BM25/Tantivy), 1200-char frames, sanitized query, sketch pre-filter OFF, terms joined with OR [memvid-P] | 47 | 0.745 | 0.936 | 0.957 | 0.830 | 0.862 |
| memvid-core 2.0.140 lex (BM25/Tantivy), one frame per doc, raw query, sketch pre-filter ON (default), default term matching [memvid-readme] | 47 | 0.191 | 0.213 | 0.234 | 0.204 | 0.211 |
| ref-bm25 (in-harness) [ref-bm25] | 47 | 0.872 | 0.936 | 0.957 | 0.907 | 0.919 |

### HAND-LABELLED, held-out sites blog+rfcs

| system | n | recall@1 | recall@5 | recall@10 | MRR | nDCG@10 |
|---|---|---|---|---|---|---|
| control: random ranker [control-random] | 33 | 0.000 | 0.030 | 0.030 | 0.008 | 0.013 |
| control: reversed ref-bm25 (in-harness) [control-reversed] | 33 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 |
| memvid-core 2.0.140 lex (BM25/Tantivy), 1200-char frames, sanitized query, sketch pre-filter ON (default), default term matching [memvid-D] | 33 | 0.333 | 0.333 | 0.333 | 0.333 | 0.333 |
| memvid-core 2.0.140 lex (BM25/Tantivy), 1200-char frames, sanitized query, sketch pre-filter OFF, terms joined with OR [memvid-P] | 33 | 0.788 | 0.970 | 1.000 | 0.877 | 0.907 |
| memvid-core 2.0.140 lex (BM25/Tantivy), one frame per doc, raw query, sketch pre-filter ON (default), default term matching [memvid-readme] | 33 | 0.273 | 0.303 | 0.303 | 0.288 | 0.292 |
| ref-bm25 (in-harness) [ref-bm25] | 33 | 0.879 | 0.939 | 0.970 | 0.912 | 0.926 |

### HAND-LABELLED, held-out, ONLY queries that did not error

| system | n | recall@1 | recall@5 | recall@10 | MRR | nDCG@10 |
|---|---|---|---|---|---|---|
| control: random ranker [control-random] | 33 | 0.000 | 0.030 | 0.030 | 0.008 | 0.013 |
| control: reversed ref-bm25 (in-harness) [control-reversed] | 33 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 |
| memvid-core 2.0.140 lex (BM25/Tantivy), 1200-char frames, sanitized query, sketch pre-filter ON (default), default term matching [memvid-D] | 28 | 0.393 | 0.393 | 0.393 | 0.393 | 0.393 |
| memvid-core 2.0.140 lex (BM25/Tantivy), 1200-char frames, sanitized query, sketch pre-filter OFF, terms joined with OR [memvid-P] | 33 | 0.788 | 0.970 | 1.000 | 0.877 | 0.907 |
| memvid-core 2.0.140 lex (BM25/Tantivy), one frame per doc, raw query, sketch pre-filter ON (default), default term matching [memvid-readme] | 26 | 0.346 | 0.385 | 0.385 | 0.365 | 0.370 |
| ref-bm25 (in-harness) [ref-bm25] | 33 | 0.879 | 0.939 | 0.970 | 0.912 | 0.926 |

### SYNTHETIC, held-out sites blog+rfcs (near-ceiling for lexical rankers)

| system | n | recall@1 | recall@5 | recall@10 | MRR | nDCG@10 |
|---|---|---|---|---|---|---|
| control: random ranker [control-random] | 387 | 0.003 | 0.010 | 0.026 | 0.007 | 0.011 |
| control: reversed ref-bm25 (in-harness) [control-reversed] | 387 | 0.000 | 0.000 | 0.003 | 0.000 | 0.001 |
| memvid-core 2.0.140 lex (BM25/Tantivy), 1200-char frames, sanitized query, sketch pre-filter ON (default), default term matching [memvid-D] | 387 | 0.752 | 0.837 | 0.842 | 0.791 | 0.804 |
| memvid-core 2.0.140 lex (BM25/Tantivy), 1200-char frames, sanitized query, sketch pre-filter OFF, terms joined with OR [memvid-P] | 387 | 0.566 | 0.868 | 0.922 | 0.701 | 0.755 |
| memvid-core 2.0.140 lex (BM25/Tantivy), one frame per doc, raw query, sketch pre-filter ON (default), default term matching [memvid-readme] | 387 | 0.589 | 0.690 | 0.698 | 0.636 | 0.651 |
| ref-bm25 (in-harness) [ref-bm25] | 387 | 0.876 | 0.964 | 0.984 | 0.915 | 0.932 |

### SYNTHETIC, held-out, ONLY queries that did not error

| system | n | recall@1 | recall@5 | recall@10 | MRR | nDCG@10 |
|---|---|---|---|---|---|---|
| control: random ranker [control-random] | 387 | 0.003 | 0.010 | 0.026 | 0.007 | 0.011 |
| control: reversed ref-bm25 (in-harness) [control-reversed] | 387 | 0.000 | 0.000 | 0.003 | 0.000 | 0.001 |
| memvid-core 2.0.140 lex (BM25/Tantivy), 1200-char frames, sanitized query, sketch pre-filter ON (default), default term matching [memvid-D] | 386 | 0.754 | 0.839 | 0.845 | 0.793 | 0.806 |
| memvid-core 2.0.140 lex (BM25/Tantivy), 1200-char frames, sanitized query, sketch pre-filter OFF, terms joined with OR [memvid-P] | 387 | 0.566 | 0.868 | 0.922 | 0.701 | 0.755 |
| memvid-core 2.0.140 lex (BM25/Tantivy), one frame per doc, raw query, sketch pre-filter ON (default), default term matching [memvid-readme] | 359 | 0.635 | 0.744 | 0.752 | 0.685 | 0.702 |
| ref-bm25 (in-harness) [ref-bm25] | 387 | 0.876 | 0.964 | 0.984 | 0.915 | 0.932 |

### SYNTHETIC, dev site rbe

| system | n | recall@1 | recall@5 | recall@10 | MRR | nDCG@10 |
|---|---|---|---|---|---|---|
| control: random ranker [control-random] | 95 | 0.000 | 0.011 | 0.063 | 0.011 | 0.022 |
| control: reversed ref-bm25 (in-harness) [control-reversed] | 95 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 |
| memvid-core 2.0.140 lex (BM25/Tantivy), 1200-char frames, sanitized query, sketch pre-filter ON (default), default term matching [memvid-D] | 95 | 0.600 | 0.958 | 0.958 | 0.769 | 0.818 |
| memvid-core 2.0.140 lex (BM25/Tantivy), 1200-char frames, sanitized query, sketch pre-filter OFF, terms joined with OR [memvid-P] | 95 | 0.537 | 0.947 | 0.968 | 0.706 | 0.771 |
| memvid-core 2.0.140 lex (BM25/Tantivy), one frame per doc, raw query, sketch pre-filter ON (default), default term matching [memvid-readme] | 95 | 0.537 | 0.779 | 0.779 | 0.652 | 0.685 |
| ref-bm25 (in-harness) [ref-bm25] | 95 | 0.958 | 0.989 | 0.989 | 0.969 | 0.974 |

### HAND-LABELLED, dev site rbe

| system | n | recall@1 | recall@5 | recall@10 | MRR | nDCG@10 |
|---|---|---|---|---|---|---|
| control: random ranker [control-random] | 14 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 |
| control: reversed ref-bm25 (in-harness) [control-reversed] | 14 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 |
| memvid-core 2.0.140 lex (BM25/Tantivy), 1200-char frames, sanitized query, sketch pre-filter ON (default), default term matching [memvid-D] | 14 | 0.000 | 0.000 | 0.000 | 0.000 | 0.000 |
| memvid-core 2.0.140 lex (BM25/Tantivy), 1200-char frames, sanitized query, sketch pre-filter OFF, terms joined with OR [memvid-P] | 14 | 0.643 | 0.857 | 0.857 | 0.720 | 0.754 |
| memvid-core 2.0.140 lex (BM25/Tantivy), one frame per doc, raw query, sketch pre-filter ON (default), default term matching [memvid-readme] | 14 | 0.000 | 0.000 | 0.071 | 0.008 | 0.022 |
| ref-bm25 (in-harness) [ref-bm25] | 14 | 0.857 | 0.929 | 0.929 | 0.893 | 0.902 |

### FRAME-LEVEL (raw frame ranking, no per-document fold), HAND held-out

| system | n | recall@1 | recall@5 | recall@10 | MRR | nDCG@10 |
|---|---|---|---|---|---|---|
| memvid-core 2.0.140 lex (BM25/Tantivy), 1200-char frames, sanitized query, sketch pre-filter ON (default), default term matching [memvid-D] | 33 | 0.333 | 0.333 | 0.333 | 0.333 | 0.660 |
| memvid-core 2.0.140 lex (BM25/Tantivy), 1200-char frames, sanitized query, sketch pre-filter OFF, terms joined with OR [memvid-P] | 33 | 0.727 | 0.879 | 0.939 | 0.797 | 2.268 |

### FRAME-LEVEL, SYNTHETIC held-out

| system | n | recall@1 | recall@5 | recall@10 | MRR | nDCG@10 |
|---|---|---|---|---|---|---|
| memvid-core 2.0.140 lex (BM25/Tantivy), 1200-char frames, sanitized query, sketch pre-filter ON (default), default term matching [memvid-D] | 387 | 0.752 | 0.822 | 0.837 | 0.781 | 1.809 |
| memvid-core 2.0.140 lex (BM25/Tantivy), 1200-char frames, sanitized query, sketch pre-filter OFF, terms joined with OR [memvid-P] | 387 | 0.491 | 0.767 | 0.837 | 0.597 | 1.577 |

### Speed and size (per site)

| system | site | build ms (median of N) | N | boot ms | first query ms | query p50 ms | query p95 ms | disk MB | errors | load before -> after |
|---|---|---|---|---|---|---|---|---|---|---|
| control-random | blog | 0 | 1 | 0.0 | 0.02 | 0.001 | 0.002 | 0.0 | 0 | 5.31 5.99 7.01 -> 5.31 5.99 7.01 |
| control-random | rbe | 0 | 1 | 0.0 | 0.01 | 0.001 | 0.001 | 0.0 | 0 | 5.34 6.47 7.34 -> 5.34 6.47 7.34 |
| control-random | rfcs | 0 | 1 | 0.0 | 0.01 | 0.001 | 0.001 | 0.0 | 0 | 9.14 7.49 7.38 -> 9.14 7.49 7.38 |
| control-reversed | blog | 84 | 1 | 0.0 | 0.12 | 0.068 | 0.083 | 0.0 | 0 | 5.31 5.99 7.01 -> 5.31 5.99 7.01 |
| control-reversed | rbe | 28 | 1 | 0.0 | 0.09 | 0.066 | 0.082 | 0.0 | 0 | 5.34 6.47 7.34 -> 5.34 6.47 7.34 |
| control-reversed | rfcs | 125 | 1 | 0.0 | 0.11 | 0.074 | 0.092 | 0.0 | 0 | 9.14 7.49 7.38 -> 9.14 7.49 7.38 |
| memvid-D | blog | 0 | 1 | 26.9 | 1.44 | 1.101 | 2.306 | 10.3 | 3 | 11.44 7.68 7.44 -> 11.44 7.68 7.44 |
| memvid-D | rbe | 0 | 1 | 15.1 | 2.11 | 1.253 | 3.202 | 4.7 | 1 | 5.44 6.06 7.06 -> 5.44 6.06 7.06 |
| memvid-D | rfcs | 0 | 1 | 52.1 | 1.37 | 1.066 | 1.805 | 32.8 | 3 | 3.81 6.43 7.13 -> 3.58 6.34 7.10 |
| memvid-P | blog | 160059 | 1 | 22.1 | 14.64 | 13.159 | 36.336 | 10.3 | 0 | 5.31 5.99 7.01 -> 11.44 7.68 7.44 |
| memvid-P | rbe | 50749 | 3 | 18.7 | 15.53 | 18.740 | 69.448 | 4.7 | 0 | 5.34 6.47 7.34 -> 5.44 6.06 7.06 |
| memvid-P | rfcs | 408975 | 1 | 44.0 | 10.45 | 9.637 | 30.977 | 32.8 | 0 | 9.14 7.49 7.38 -> 3.81 6.43 7.13 |
| memvid-readme | blog | 29132 | 1 | 20.5 | 1.72 | 1.144 | 1.895 | 10.0 | 15 | 11.44 7.68 7.44 -> 9.14 7.49 7.38 |
| memvid-readme | rbe | 19711 | 1 | 11.3 | 0.02 | 4.024 | 17.457 | 4.5 | 21 | 5.44 6.06 7.06 -> 5.31 5.99 7.01 |
| memvid-readme | rfcs | 21236 | 1 | 43.8 | 1.65 | 1.526 | 6.935 | 31.7 | 20 | 3.58 6.34 7.10 -> 3.22 6.07 7.00 |
| ref-bm25 | blog | 77 | 1 | 0.0 | 0.13 | 0.083 | 0.108 | 0.0 | 0 | 5.31 5.99 7.01 -> 5.31 5.99 7.01 |
| ref-bm25 | rbe | 18 | 1 | 0.0 | 0.05 | 0.028 | 0.036 | 0.0 | 0 | 5.34 6.47 7.34 -> 5.34 6.47 7.34 |
| ref-bm25 | rfcs | 129 | 1 | 0.0 | 0.08 | 0.050 | 0.066 | 0.0 | 0 | 9.14 7.49 7.38 -> 9.14 7.49 7.38 |

