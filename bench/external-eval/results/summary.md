# External evaluation: webfold main-content extraction vs open-source baselines (round 5)

Every number is read from `results/*.json`, which the driver `bench/scripts/run_all.sh` rebuilds from `data/src` (no downloads). Official metric per benchmark, identical decoded HTML for all tools. webfold = `webfold scrape <file> <base> --json` (base = the page URL on WebMainBench, `http://localhost/` elsewhere), main-content markdown; for text metrics converted to plain text by `md_to_text` (README). Runner configurations per benchmark: README 'Baseline configurations'.

## Calibration: published vs reproduced

Verdict is computed: 'reproduced' when |diff| <= tolerance (0.02 for 0-1 scores, 2.0 for DANIEL's 0-100 scale). Diff = reproduced - published. A 'NOT reproduced' row is an open calibration gap, reported as such.

| benchmark | tool (version) | published | reproduced | diff | tol | verdict | source / note |
|---|---|---|---|---|---|---|---|
| ScrapingHub F1 | trafilatura (pinned 2.0.0) | 0.9580 | 0.9575 | -0.0005 | 0.02 | reproduced | ScrapingHub runner pins (requirements.txt) |
| ScrapingHub F1 | readability (pinned 0.8.4.1) | 0.9220 | 0.9223 | +0.0003 | 0.02 | reproduced | ScrapingHub runner pins (requirements.txt) |
| ScrapingHub F1 | readability (unpinned 0.9) | 0.9220 | 0.9548 | +0.0328 | 0.02 | NOT reproduced | version drift, shown for the pin effect |
| trafilatura eval F | trafilatura | 0.9260 | 0.9261 | +0.0001 | 0.02 | reproduced | trafilatura evaluation.rst table (2026-10-02) |
| trafilatura eval F | readability | 0.8530 | 0.8529 | -0.0001 | 0.02 | reproduced | trafilatura evaluation.rst table (2026-10-02) |
| trafilatura eval F | goose3 | 0.8100 | 0.8095 | -0.0005 | 0.02 | reproduced | trafilatura evaluation.rst table (2026-10-02) |
| trafilatura eval F | resiliparse | 0.8110 | 0.8113 | +0.0003 | 0.02 | reproduced | trafilatura evaluation.rst table (2026-10-02) |
| trafilatura eval F | boilerpy3 | 0.8070 | 0.8067 | -0.0003 | 0.02 | reproduced | trafilatura evaluation.rst table (2026-10-02) |
| trafilatura eval F | html_text | 0.6910 | 0.6910 | +0.0000 | 0.02 | reproduced | trafilatura evaluation.rst table (2026-10-02) |
| trafilatura eval F | baseline | 0.8140 | 0.8144 | +0.0004 | 0.02 | reproduced | trafilatura evaluation.rst table (2026-10-02) |
| trafilatura eval F | justext | 0.8620 | 0.8617 | -0.0003 | 0.02 | reproduced | trafilatura evaluation.rst table (2026-10-02) |
| WCXB test F1 | trafilatura (unpinned 2.3.1) | 0.8410 | 0.8632 | +0.0222 | 0.02 | NOT reproduced | WCXB paper Table 8 (the WCXB README reports 0.833) |
| WCXB test F1 | trafilatura (pinned 2.0.0) | 0.8410 | 0.8258 | -0.0152 | 0.02 | reproduced | WCXB paper Table 8 (the WCXB README reports 0.833) |
| WCXB test F1 | readability (pinned 0.8.4.1) | 0.7360 | 0.6659 | -0.0701 | 0.02 | NOT reproduced | WCXB paper Table 8; the paper gives no readability protocol; text conversion ruled out in round 1 |
| WCXB test F1 | readability.js 0.6.0 (Mozilla) | 0.7360 | 0.8283 | +0.0923 | 0.02 | NOT reproduced | WCXB paper Table 8 readability row; the paper gives no protocol |
| WCEB cetd ROUGE-LSum | trafilatura (pinned 2.0.0) | 0.9068 | 0.9076 | +0.0008 | 0.02 | reproduced | Webis per-page outputs (Bevendorff et al. 2023), recomputed by calib_wceb_published.py |
| WCEB cetd ROUGE-LSum | readability (pinned 0.8.4.1) | 0.8972 | 0.8972 | +0.0000 | 0.02 | reproduced | Webis per-page outputs (Bevendorff et al. 2023), recomputed by calib_wceb_published.py |
| WCEB cleaneval ROUGE-LSum | trafilatura (pinned 2.0.0) | 0.8568 | 0.8558 | -0.0010 | 0.02 | reproduced | Webis per-page outputs (Bevendorff et al. 2023), recomputed by calib_wceb_published.py |
| WCEB cleaneval ROUGE-LSum | readability (pinned 0.8.4.1) | 0.8695 | 0.8685 | -0.0010 | 0.02 | reproduced | Webis per-page outputs (Bevendorff et al. 2023), recomputed by calib_wceb_published.py |
| WCEB readability ROUGE-LSum | trafilatura (pinned 2.0.0) | 0.9341 | 0.9394 | +0.0053 | 0.02 | reproduced | Webis per-page outputs (Bevendorff et al. 2023), recomputed by calib_wceb_published.py |
| WCEB readability ROUGE-LSum | readability (pinned 0.8.4.1) | 0.8635 | 0.8634 | -0.0001 | 0.02 | reproduced | Webis per-page outputs (Bevendorff et al. 2023), recomputed by calib_wceb_published.py |
| WCEB l3s-gn1 ROUGE-LSum | trafilatura (pinned 2.0.0) | 0.8796 | 0.8917 | +0.0121 | 0.02 | reproduced | Webis per-page outputs (Bevendorff et al. 2023), recomputed by calib_wceb_published.py |
| WCEB l3s-gn1 ROUGE-LSum | readability (pinned 0.8.4.1) | 0.9185 | 0.9186 | +0.0001 | 0.02 | reproduced | Webis per-page outputs (Bevendorff et al. 2023), recomputed by calib_wceb_published.py |
| WCEB cleanportaleval ROUGE-LSum | trafilatura (pinned 2.0.0) | 0.9199 | 0.9204 | +0.0005 | 0.02 | reproduced | Webis per-page outputs (Bevendorff et al. 2023), recomputed by calib_wceb_published.py |
| WCEB cleanportaleval ROUGE-LSum | readability (pinned 0.8.4.1) | 0.9314 | 0.9313 | -0.0001 | 0.02 | reproduced | Webis per-page outputs (Bevendorff et al. 2023), recomputed by calib_wceb_published.py |
| WCEB dragnet ROUGE-LSum | trafilatura (pinned 2.0.0) | 0.8396 | 0.8391 | -0.0005 | 0.02 | reproduced | Webis per-page outputs (Bevendorff et al. 2023), recomputed by calib_wceb_published.py |
| WCEB dragnet ROUGE-LSum | readability (pinned 0.8.4.1) | 0.8062 | 0.8062 | +0.0000 | 0.02 | reproduced | Webis per-page outputs (Bevendorff et al. 2023), recomputed by calib_wceb_published.py |
| WCEB google-trends-2017 ROUGE-LSum | trafilatura (pinned 2.0.0) | 0.7902 | 0.8084 | +0.0182 | 0.02 | reproduced | Webis per-page outputs (Bevendorff et al. 2023), recomputed by calib_wceb_published.py |
| WCEB google-trends-2017 ROUGE-LSum | readability (pinned 0.8.4.1) | 0.6846 | 0.6849 | +0.0003 | 0.02 | reproduced | Webis per-page outputs (Bevendorff et al. 2023), recomputed by calib_wceb_published.py |
| WCEB scrapinghub ROUGE-LSum | trafilatura (pinned 2.0.0) | 0.9406 | 0.9513 | +0.0107 | 0.02 | reproduced | Webis per-page outputs (Bevendorff et al. 2023), recomputed by calib_wceb_published.py |
| WCEB scrapinghub ROUGE-LSum | readability (pinned 0.8.4.1) | 0.9172 | 0.9172 | +0.0000 | 0.02 | reproduced | Webis per-page outputs (Bevendorff et al. 2023), recomputed by calib_wceb_published.py |
| WCEB macro (8 subsets) ROUGE-LSum | trafilatura (pinned 2.0.0) | 0.8835 | 0.8892 | +0.0057 | 0.02 | reproduced | paper macro row, recomputed from the Webis per-page outputs |
| WCEB macro (8 subsets) ROUGE-LSum | readability (pinned 0.8.4.1) | 0.8610 | 0.8609 | -0.0001 | 0.02 | reproduced | paper macro row, recomputed from the Webis per-page outputs |
| PL forums F | PL repo 2021 run_baseline_2 (ported scorer) | 0.3640 | 0.3486 | -0.0154 | 0.02 | reproduced | README 01.06.2021 'baseline (text markup)'; the repo's own code, not webfold |
| PL news F | PL repo 2021 run_baseline_2 (ported scorer) | 0.6600 | 0.6864 | +0.0264 | 0.02 | NOT reproduced | README 01.06.2021 'baseline (text markup)'; the repo's own code, not webfold |
| DANIEL multi (CLEANEVAL F, 0-100) | trafilatura (unpinned 2.3.1) | 75.6900 | 80.6900 | +5.0000 | 2.0 | NOT reproduced | Lejeune & Barbaresi 2020 Table 2 (trafilatura 0.4.1 with fallbacks) |
| DANIEL multi (CLEANEVAL F, 0-100) | readability-lxml 0.9 | 74.6200 | 73.5300 | -1.0900 | 2.0 | reproduced | Lejeune & Barbaresi 2020 Table 2 (readability-lxml 0.7.1); version change does not explain it |
| WebMainBench 545 text_edit | trafilatura (md, pinned 2.0.0) | 0.7826 | 0.7868 | +0.0042 | 0.02 | reproduced | WebMainBench README 545 leaderboard, trafilatura (md) 2.0.0; OFFICIAL toolkit 9d991bd MetricCalculator + Evaluator aggregation, use_llm=False, annotation-cleaned HTML; text_edit is scored on the full markdown, so the LLM setting does not touch it |
| WebMainBench 545 code_edit | trafilatura (md, pinned 2.0.0) | 0.1801 | 0.1801 | +0.0000 | 0.02 | reproduced | WebMainBench README 545 leaderboard, trafilatura (md) 2.0.0; OFFICIAL toolkit 9d991bd MetricCalculator + Evaluator aggregation, use_llm=False, annotation-cleaned HTML; the code splitter never calls the LLM |
| WebMainBench 545 formula_edit | trafilatura (md, pinned 2.0.0) | 0.6237 | 0.2910 | -0.3327 | 0.02 | NOT reproduced | WebMainBench README 545 leaderboard, trafilatura (md) 2.0.0; OFFICIAL toolkit 9d991bd MetricCalculator + Evaluator aggregation, use_llm=False, annotation-cleaned HTML; NOT COMPARABLE: the published run used LLM-enhanced formula splitting (the only splitter that calls the LLM), which this run does not do |
| WebMainBench 545 table_edit | trafilatura (md, pinned 2.0.0) | 0.1202 | 0.1694 | +0.0492 | 0.02 | NOT reproduced | WebMainBench README 545 leaderboard, trafilatura (md) 2.0.0; OFFICIAL toolkit 9d991bd MetricCalculator + Evaluator aggregation, use_llm=False, annotation-cleaned HTML; the table splitter never calls the LLM. Open, not explained: README Calibration lists what was checked |

## ScrapingHub article-extraction-benchmark (181 pages, official evaluate.py, shingle F1)

| tool | F1 | P | R | accuracy | median ms/page |
|---|---|---|---|---|---|
| webfold | 0.7957 | 0.6702 | 0.9790 | 0.0000 | 7.0 |
| trafilatura | 0.9598 | 0.9420 | 0.9783 | 0.2928 | 24.1 |
| readability | 0.9548 | 0.9355 | 0.9749 | 0.2928 | 23.5 |
| justext | 0.8038 | 0.8582 | 0.7559 | 0.0884 | 22.5 |
| boilerpy3 | 0.8595 | 0.8496 | 0.8697 | 0.0055 | 16.9 |
| newspaper4k | 0.9340 | 0.9680 | 0.9022 | 0.3094 | 1057.6 |
| goose3 | 0.8750 | 0.9311 | 0.8252 | 0.2155 | 98.8 |
| resiliparse | 0.8806 | 0.7997 | 0.9799 | 0.0166 | 1.9 |
| html_text | 0.6649 | 0.4995 | 0.9942 | 0.0000 | 5.5 |
| baseline | 0.8545 | 0.8016 | 0.9148 | 0.0718 | 7.3 |

## trafilatura internal evaluation (990 docs, snippet P/R/acc/F, pooled; eval_common.py)

NOTE: trafilatura is tuned on this set (its CI regression gate); it favours trafilatura.

| tool | F1 | P | R | accuracy | mean ms/page |
|---|---|---|---|---|---|
| webfold | 0.7503 | 0.6224 | 0.9444 | 0.6865 | 10.2 |
| trafilatura | 0.9261 | 0.9065 | 0.9465 | 0.9246 | 32.2 |
| readability | 0.8529 | 0.8917 | 0.8174 | 0.8594 | 30.1 |
| justext | 0.8617 | 0.8641 | 0.8594 | 0.8624 | 196.6 |
| boilerpy3 | 0.8067 | 0.8176 | 0.7960 | 0.8097 | 17.2 |
| newspaper4k | 0.8245 | 0.9317 | 0.7394 | 0.8430 | 5498.9 |
| goose3 | 0.8095 | 0.9364 | 0.7130 | 0.8327 | 112.8 |
| resiliparse | 0.8113 | 0.7048 | 0.9556 | 0.7783 | 2.1 |
| html_text | 0.6910 | 0.5311 | 0.9885 | 0.5591 | 8.0 |
| baseline | 0.8144 | 0.7667 | 0.8685 | 0.8026 | 8.9 |

## WCXB test split (511 pages), word-bag F1 (official evaluate.py functions)

| tool | F1 | P | R | with-rate | without-rate | F1 95% CI | mean ms/page |
|---|---|---|---|---|---|---|---|
| webfold | 0.8126 | 0.7409 | 0.9669 | 0.8770 | 0.3307 | [0.7945, 0.8312] | 14.5 |
| trafilatura | 0.8632 | 0.8918 | 0.8726 | 0.8009 | 0.0824 | [0.8431, 0.8829] | 50.9 |
| readability | 0.7684 | 0.8686 | 0.7579 | 0.6984 | 0.0647 | [0.7380, 0.7967] | 42.3 |
| readability_js | 0.8283 | 0.8736 | 0.8395 | 0.7471 | 0.0956 | [0.8041, 0.8523] | 191.7 |
| justext | 0.7497 | 0.7985 | 0.7600 | 0.6554 | 0.0621 | [0.7223, 0.7761] | 180.7 |
| boilerpy3 | 0.6758 | 0.8361 | 0.6417 | 0.5352 | 0.0952 | [0.6485, 0.7061] | 20.1 |
| newspaper4k | 0.7401 | 0.8806 | 0.6976 | 0.6280 | 0.0520 | [0.7103, 0.7677] | 1777.7 |
| goose3 | 0.6561 | 0.8887 | 0.5908 | 0.5187 | 0.0409 | [0.6254, 0.6858] | 136.7 |
| resiliparse | 0.7909 | 0.7658 | 0.8926 | 0.8052 | 0.1939 | [0.7681, 0.8137] | 3.0 |
| html_text | 0.7130 | 0.6023 | 0.9856 | 0.9444 | 0.9687 | [0.6922, 0.7320] | 6.7 |
| baseline | 0.7824 | 0.8206 | 0.8179 | 0.7473 | 0.1541 | [0.7598, 0.8076] | 10.0 |

## WCXB dev split (1,497 pages), word-bag F1 (official evaluate.py functions)

| tool | F1 | P | R | with-rate | without-rate | F1 95% CI | mean ms/page |
|---|---|---|---|---|---|---|---|
| webfold | 0.7794 | 0.7211 | 0.9268 | 0.7961 | 0.3475 | [0.7669, 0.7927] | 12.8 |
| trafilatura | 0.8228 | 0.8591 | 0.8429 | 0.7374 | 0.0698 | [0.8099, 0.8361] | 65.8 |
| readability | 0.7034 | 0.8281 | 0.6973 | 0.6116 | 0.0453 | [0.6848, 0.7221] | 52.6 |
| readability_js | 0.7689 | 0.8233 | 0.7865 | 0.6591 | 0.0728 | [0.7528, 0.7846] | 411.5 |
| justext | 0.7285 | 0.7694 | 0.7526 | 0.6249 | 0.0593 | [0.7116, 0.7456] | 228.3 |
| boilerpy3 | 0.6673 | 0.8046 | 0.6476 | 0.5156 | 0.0798 | [0.6512, 0.6843] | 28.0 |
| newspaper4k | 0.6972 | 0.8374 | 0.6644 | 0.5731 | 0.0303 | [0.6799, 0.7165] | 2350.8 |
| goose3 | 0.6212 | 0.8561 | 0.5630 | 0.4930 | 0.0235 | [0.6020, 0.6399] | 294.7 |
| resiliparse | 0.7711 | 0.7474 | 0.8757 | 0.7468 | 0.2306 | [0.7562, 0.7843] | 4.6 |
| html_text | 0.6919 | 0.5830 | 0.9775 | 0.8633 | 0.8945 | [0.6801, 0.7043] | 11.4 |
| baseline | 0.7318 | 0.8017 | 0.7609 | 0.6695 | 0.1311 | [0.7169, 0.7475] | 16.8 |

## Polish tsolewski set (PL repo scorer semantics, pooled snippet F; news 20 pages, forums 15)

| tool | news P | news R | news F | forums P | forums R | forums F |
|---|---|---|---|---|---|---|
| webfold | 0.5658 | 0.9663 | 0.7137 | 0.5046 | 0.7432 | 0.6011 |
| trafilatura | 0.8113 | 0.9663 | 0.8821 | 0.7544 | 0.5811 | 0.6565 |
| readability | 0.8019 | 0.9551 | 0.8718 | 0.6731 | 0.4730 | 0.5556 |
| justext | 0.7961 | 0.9213 | 0.8542 | 0.8529 | 0.3919 | 0.5370 |
| boilerpy3 | 0.6697 | 0.8202 | 0.7374 | 0.5405 | 0.2703 | 0.3604 |
| newspaper4k | 0.8495 | 0.8876 | 0.8681 | 0.8235 | 0.1892 | 0.3077 |
| goose3 | 0.8929 | 0.8427 | 0.8671 | 0.9091 | 0.2703 | 0.4167 |
| resiliparse | 0.5547 | 0.7978 | 0.6544 | 0.5446 | 0.8243 | 0.6559 |
| html_text | 0.5427 | 1.0000 | 0.7036 | 0.5035 | 0.9730 | 0.6636 |
| baseline | 0.6364 | 0.9438 | 0.7602 | 0.5921 | 0.6081 | 0.6000 |

## Webis WCEB, ROUGE-LSum (official RougeScorer, mean per-page F1)

Columns: sub-dataset (pages). macro = mean of the subsets present; micro = page-weighted.

| tool | cetd (700) | cleaneval (738) | readability (115) | l3s-gn1 (621) | cleanportaleval (71) | dragnet (1379) | google-trends-2017 (180) | scrapinghub (181) | macro | micro |
|---|---|---|---|---|---|---|---|---|---|---|
| webfold | 0.787 | 0.864 | 0.848 | 0.608 | 0.637 | 0.671 | 0.706 | 0.773 | 0.737 | 0.728 |
| trafilatura | 0.907 | 0.857 | 0.931 | 0.878 | 0.929 | 0.804 | 0.818 | 0.955 | 0.885 | 0.857 |
| readability | 0.901 | 0.877 | 0.960 | 0.922 | 0.932 | 0.816 | 0.764 | 0.960 | 0.892 | 0.869 |
| justext | 0.863 | 0.881 | 0.534 | 0.812 | 0.823 | 0.785 | 0.649 | 0.726 | 0.759 | 0.805 |
| boilerpy3 | 0.716 | 0.591 | 0.810 | 0.688 | 0.895 | 0.718 | 0.710 | 0.854 | 0.748 | 0.701 |
| goose3 | 0.822 | 0.783 | 0.761 | 0.857 | 0.929 | 0.723 | 0.697 | 0.856 | 0.804 | 0.782 |
| resiliparse | 0.873 | 0.882 | 0.906 | 0.810 | 0.806 | 0.747 | 0.785 | 0.909 | 0.840 | 0.819 |
| html_text | 0.770 | 0.876 | 0.761 | 0.647 | 0.567 | 0.604 | 0.607 | 0.634 | 0.683 | 0.696 |
| baseline | 0.848 | 0.784 | 0.890 | 0.774 | 0.805 | 0.789 | 0.747 | 0.832 | 0.809 | 0.799 |

WCEB with pinned versions (trafilatura 2.0.0, readability-lxml 0.8.4.1):

| tool | cetd | cleaneval | readability | l3s-gn1 | cleanportaleval | dragnet | google-trends-2017 | scrapinghub | macro |
|---|---|---|---|---|---|---|---|---|---|
| trafilatura (pinned) | 0.908 | 0.856 | 0.939 | 0.892 | 0.920 | 0.839 | 0.808 | 0.951 | 0.889 |
| readability (pinned) | 0.897 | 0.869 | 0.863 | 0.919 | 0.931 | 0.806 | 0.685 | 0.917 | 0.861 |

## DANIEL corpus (Lejeune & Barbaresi 2020 protocol, waddle cleaneval_tool, CLEANEVAL F, 0-100)

| tool | multi (macro over languages) | English | Greek | Polish | Russian | Chinese | all-doc mean |
|---|---|---|---|---|---|---|---|
| webfold | 46.29 | 51.81 | 53.69 | 46.53 | 35.41 | 44.00 | 46.82 |
| trafilatura | 80.69 | 89.56 | 82.20 | 79.91 | 71.75 | 80.01 | 81.73 |
| readability | 73.53 | 79.60 | 80.70 | 71.80 | 69.95 | 65.58 | 73.66 |
| justext | 65.82 | 81.94 | 88.64 | 80.81 | 75.00 | 2.71 | 62.94 |
| boilerpy3 | 74.59 | 82.97 | 64.52 | 80.38 | 67.73 | 77.33 | 75.83 |
| goose3 | 66.08 | 85.99 | 87.93 | 72.85 | 79.94 | 3.68 | 63.68 |
| resiliparse | 63.30 | 72.93 | 67.19 | 65.53 | 49.60 | 61.25 | 64.35 |
| html_text | 44.87 | 50.16 | 49.41 | 46.38 | 34.13 | 44.26 | 45.50 |
| baseline | 66.16 | 75.78 | 49.90 | 66.71 | 64.47 | 73.92 | 67.90 |

## WebMainBench 545-page toolkit subset (not the full 7,809-page set)

n = 545 pages. Gold: groundtruth_content. **Primary metric:** the official WebMainBench toolkit (opendatalab/WebMainBench `9d991bd`): `MetricCalculator({'use_llm': False})` per page and `Evaluator._aggregate_metrics` across pages. Every tool, webfold included, receives the page HTML after the toolkit's `clean_browser_annotation_artifacts` (applied once per page; it changed 545 of 545 pages). Official aggregation: a content-type metric is averaged over the pages where it reports success, i.e. where the gold OR the prediction has that content, so n differs between tools. **Not run:** table_TEDS (APTED not installed; the toolkit's fallback is not the published metric) and overall (needs table_TEDS). formula_edit is computed without the LLM-enhanced formula splitting the published leaderboard used, so it is not comparable with it.

| tool | text_edit | code_edit | formula_edit (no LLM) | table_edit |
|---|---|---|---|---|
| webfold | 0.6877 (n 545) | 0.7902 (n 89) | 0.3128 (n 280) | 0.3493 (n 163) |
| webfold_asis | 0.5032 (n 545) | 0.7947 (n 89) | 0.3113 (n 280) | 0.2762 (n 163) |
| trafilatura_md | 0.7868 (n 545) | 0.1801 (n 88) | 0.2910 (n 278) | 0.1694 (n 105) |
| trafilatura_html_md | 0.7758 (n 545) | 0.1618 (n 91) | 0.2311 (n 281) | 0.0000 (n 84) |
| trafilatura_md_nocomments | 0.7811 (n 545) | 0.1801 (n 88) | 0.2891 (n 276) | 0.1694 (n 105) |
| readability_html_md | 0.7132 (n 545) | 0.4112 (n 89) | 0.2306 (n 258) | 0.0835 (n 88) |
| html2text_fullpage | 0.5941 (n 545) | 0.4256 (n 94) | 0.2333 (n 292) | 0.1740 (n 145) |

By level (text_edit): 

| tool | simple (163) | mid (218) | hard (164) |
|---|---|---|---|
| webfold | 0.7882 | 0.6954 | 0.5777 |
| webfold_asis | 0.6286 | 0.5112 | 0.3679 |
| trafilatura_md | 0.8677 | 0.7914 | 0.7004 |
| trafilatura_html_md | 0.8668 | 0.7760 | 0.6852 |
| trafilatura_md_nocomments | 0.8691 | 0.7833 | 0.6908 |
| readability_html_md | 0.7926 | 0.7074 | 0.6421 |
| html2text_fullpage | 0.7253 | 0.5902 | 0.4689 |

Secondary: ROUGE-5 F1 on jieba tokens (the Dripper protocol, computed by this harness on the same cleaned-HTML extractions). Two golds: groundtruth_content on all 545 pages, and convert_main_content (the official ROUGE gold, MinerU-HTML eval_baselines) on the 345 pages where it is non-empty.

| tool | ROUGE-5 vs groundtruth (545) | ROUGE-5 vs convert_main_content | errors | median ms/page | pages/s, 1 thread (extraction only) |
|---|---|---|---|---|---|
| webfold | 0.6881 | 0.7074 (n 345) | 0 | 9.8 | 63.12 |
| webfold_asis | 0.5467 | 0.5840 (n 345) | 0 | 9.8 | 63.12 |
| trafilatura_md | 0.7478 | 0.7257 (n 345) | 0 | 36.5 | 13.81 |
| trafilatura_html_md | 0.7355 | 0.7440 (n 345) | 0 | 46.2 | 10.78 |
| trafilatura_md_nocomments | 0.7430 | 0.7224 (n 345) | 0 | 27.5 | 18.50 |
| readability_html_md | 0.6753 | 0.7743 (n 345) | 0 | 25.9 | 21.03 |
| html2text_fullpage | 0.5920 | 0.7178 (n 345) | 0 | 18.4 | 34.09 |

webfold and webfold_asis come from one webfold call per page, so their timings are the same. Calibration: the trafilatura (md) row is compared with the published 545 leaderboard in the Calibration table above.

SUPERSEDED (round 4, do not use): the earlier edit metrics re-implemented from the README formulas on uncleaned HTML gave text_edit webfold 0.7191, webfold_asis 0.7173, trafilatura (md) 0.7419. That port overstated webfold; the file is kept in `results/superseded/` for the record only.

## Runtime, single thread (ScrapingHub set, 181 pages)

4 vCPU Intel Xeon @ 2.80GHz, 15 GB RAM, shared with other agents; 1 worker. Python 3.13.16. Pages/s = pages / sum of per-page times.

| tool | median ms/page | pages/s | errors |
|---|---|---|---|
| baseline | 6.9 | 131.23 | 0 |
| boilerpy3 | 13.4 | 71.89 | 0 |
| goose3 | 76.4 | 9.92 | 0 |
| html_text | 5.1 | 168.07 | 0 |
| justext | 15.8 | 59.21 | 0 |
| newspaper4k | 1081.7 | 0.18 | 5 |
| readability | 20.0 | 38.50 | 0 |
| resiliparse | 1.6 | 445.89 | 0 |
| trafilatura | 21.2 | 37.43 | 0 |
| webfold | 6.5 | 137.48 | 0 |

## Pages per second by benchmark (2 workers, wall time of each tool run)

| tool | ScrapingHub | trafeval | WCXB test | WCXB dev | DANIEL | PL news | PL forums | WCEB (8 runs pooled) |
|---|---|---|---|---|---|---|---|---|
| webfold | 184.69 | 173.99 | 120.23 | 133.30 | 133.62 | 66.67 | 45.45 | 158.89 |
| trafilatura | 54.68 | 59.60 | 38.05 | 29.57 | 51.86 | 25.64 | 14.42 | 67.38 |
| readability | 52.16 | 63.87 | 45.30 | 36.82 | 74.24 | 36.36 | 26.79 | 75.16 |
| readability_js | - | - | 5.22 | 2.43 | - | - | - | - |
| justext | 65.82 | 10.09 | 10.91 | 8.68 | 10.72 | 9.76 | 10.13 | 99.01 |
| boilerpy3 | 78.36 | 110.12 | 92.74 | 67.10 | 123.19 | 54.05 | 34.09 | 128.26 |
| newspaper4k | 0.36 | 0.36 | 1.07 | 0.81 | - | 0.51 | 0.09 | - |
| goose3 | 15.05 | 17.54 | 14.35 | 6.72 | 18.22 | 10.81 | 11.19 | 19.85 |
| resiliparse | 270.15 | 673.47 | 452.21 | 309.30 | 875.13 | 83.33 | 57.69 | 660.86 |
| html_text | 194.62 | 218.54 | 243.33 | 150.15 | 313.36 | 80.00 | 62.50 | 291.09 |
| baseline | 158.77 | 202.04 | 172.63 | 106.47 | 255.91 | 76.92 | 55.56 | 234.83 |

WebMainBench 545 has no per-tool wall time (one pass scores all tools); its pages/s is the single-thread extraction rate in the WebMainBench table above. Machine load varied between runs (webfold's rates in the text benchmarks moved by up to a third between the round-3 and round-4 runs of the same binary), so these rates are indicative only.

## webfold on the CLI as delivered (raw page bytes, separate untimed pass)

Pages the webfold CLI rejects (exit != 0) when given the file exactly as delivered:

| benchmark | rejected / pages |
|---|---|
| trafeval | 27 / 990 |
| wcxb_test | 0 / 511 |
| wcxb_dev | 0 / 1497 |
| pl_news | 3 / 20 |
| pl_forums | 6 / 15 |
| daniel | 0 / 1689 |
| wceb_cetd | 0 / 700 |
| wceb_cleaneval | 0 / 738 |
| wceb_readability | 0 / 115 |
| wceb_l3s-gn1 | 0 / 621 |
| wceb_cleanportaleval | 0 / 71 |
| wceb_dragnet | 0 / 1379 |
| wceb_google-trends-2017 | 0 / 180 |
| wceb_scrapinghub | 0 / 181 |

