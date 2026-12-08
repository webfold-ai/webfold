# External evaluation: webfold main-content extraction (round 5)

Harness for measuring webfold's main-content extraction against open-source baselines on published external
benchmarks. Each benchmark is scored with its own official metric (official functions where they can be imported,
ported verbatim otherwise), identical decoded HTML goes to every tool, and each benchmark is calibrated against a
published number where one exists.

- Results: `results/*.json` (one file per benchmark), `results/summary.md` (all tables, calibration, pages/s).
- Calibration references: `results/calibration_wceb_published.json`, `results/calibration_pl_repo_baseline.json`.
- Datasets are not committed (`data/` is gitignored). Per-page outputs `data/out/` were deleted after scoring; re-scoring
  needs the extraction to be rerun (about 2 hours on this machine).

## Status

Done in round 2 (all with the official metric or its verbatim functions):

| benchmark | pages | run | calibration |
|---|---|---|---|
| ScrapingHub article-extraction-benchmark | 181 | yes (official `evaluate.py`, unchanged) | reproduced (trafilatura 0.9575 vs 0.958) |
| trafilatura internal evaluation (`bench/tests/eval_common.py`) | 990 | yes | all 8 tools reproduced within 0.0004 |
| WCXB test split | 511 | yes (official `evaluate.py` functions) | trafilatura and readability.js do not match the paper (see below) |
| WCXB dev split | 1,497 | yes (round 1 did not run it) | none published on disk |
| PL tsolewski set, news / forums | 20 / 15 | yes (PL scorer semantics, ported) | forums reproduced, news open (+0.026) |
| DANIEL (Lejeune & Barbaresi 2020) | 1,689 | yes (waddle `cleaneval_tool`, unchanged) | readability reproduced; trafilatura open (+5.0) |
| Webis WCEB, all 8 sub-datasets | 3,985 | yes (ROUGE-LSum, official RougeScorer) | all 8 sub-datasets and the macro reproduced |
| WebMainBench, 545-page subset | 545 | yes: official toolkit (`9d991bd`) MetricCalculator, use_llm=False, on annotation-cleaned HTML: text_edit, code_edit, formula_edit (no LLM), table_edit; ROUGE-5 as secondary. Not run: table_TEDS, overall | trafilatura (md): text_edit reproduced (0.7868 vs 0.7826), code_edit reproduced (0.1801, exact); table_edit NOT reproduced (0.1694 vs 0.1202, open); formula_edit not comparable (published used LLM splitting). See Calibration |
| pages/second per tool | all of the above | yes, 2 workers and 1-worker runs | see "Runtime" |

Not run:
- **WebMainBench full set (7,809 pages): not run: data not downloaded (disk).** Source: `huggingface.co/datasets/opendatalab/WebMainBench`,
  file `webmainbench.jsonl` (1.35 GB). Round 1 streamed about 430 MB of it and stopped. Nothing from it is kept, and the
  round-1 floor numbers cannot be reproduced on the 545 subset.
- Anything else in the brief: every listed benchmark whose data is on disk was run. WebMainBench 545 is the only
  WebMainBench file on disk.

Round-2 history (for the record, all in `data/driver.log`):
- `run_all.sh` started 08:07 UTC. It was stopped by the tool's time limit at 10:07 UTC, during WCEB extraction (cetd
  was partly done; the other sub-datasets had not started).
- It was resumed with `RESUME=1 bench/scripts/run_all.sh` at 10:08 UTC. Resume keeps every existing per-tool output and
  results file, runs only what is missing, and never clears data. It finished at 11:43 UTC.
- The extraction code was the same in both halves. The resume edits only added the skip logic and the WCEB
  calibration step. The PL calibration was rerun by hand after the driver finished, with the ported loader (see
  "Calibration"). `run_all.sh` calls the same script, so a fresh run gives the same file.

Round 5 (final review fixes on top of round 4, commits after `7df08b8`). Each item is a round-4 review finding:
- **Official WebMainBench scorer (blocker).** The toolkit WAS on disk: a partial clone of `opendatalab/WebMainBench` at
  `9d991bd` (`9d991bdc00c57b57521499494d96be85c31317ba`, 2026-06-13) in the session scratchpad
  (`scout/tree_opendatalab_WebMainBench`). Round 4 said it was not; that was wrong. It is exported unmodified, with no
  download (`GIT_NO_LAZY_FETCH=1 git archive 9d991bd webmainbench examples LICENSE`), to the gitignored
  `data/src/wmb_toolkit_9d991bd` (1.1 MB, `PROVENANCE.txt`). `bench/scripts/webmainbench_eval.py` now imports from it:
  `MetricCalculator({'use_llm': False})` for the four edit metrics, `Evaluator._aggregate_metrics` for the means, and the
  toolkit's `TrafilaturaExtractor` for the trafilatura (md) row. The toolkit's optional imports that are not installed
  are satisfied by import-only stubs in `bench/scripts/wmb_stubs/` (dotenv, openai, apted, jsonlines, torch, magic_html,
  resiliparse; see its README.txt). None of them is called on the scored path. The run covers all 545 pages.
  **Not run:** table_TEDS (APTED not installed; the toolkit's fallback distance is not the published metric, so the metric
  is removed from the calculator) and overall (the mean of five metrics including table_TEDS). formula_edit runs, but the
  published leaderboard used LLM-enhanced formula splitting (`run_545_leaderboard.py` defaults to USE_LLM=true), so the
  formula row cannot be calibrated. In this toolkit the formula splitter is the only one that calls the LLM; the code and
  table splitters never do, and text_edit is scored on the full markdown.
- **Annotation cleaning (blocker).** The toolkit's `BaseExtractor.extract` applies
  `webmainbench.utils.html_cleaner.clean_browser_annotation_artifacts` before extraction. The harness now applies that
  function, imported from the export, once per page, and every tool (webfold included) gets the cleaned HTML, for the edit
  metrics and for ROUGE-5. It changes all 545 pages (each page carries `marked-*` tags or `data-anno-uid` attributes).
  Result: trafilatura (md) text_edit 0.7868 (published 0.7826), code_edit 0.1801 (published 0.1801); webfold 0.6877 with
  links stripped and 0.5032 as delivered. These match the reviewer's own run (0.787, 0.1801, about 0.69 and 0.50; the
  reviewer's as-delivered webfold was 0.5026, a 0.0006 difference that was not investigated).
- **Superseded numbers.** The round-4 re-implemented edit metrics overstated webfold (text_edit 0.7191 vs 0.6877 now;
  as delivered 0.7173 vs 0.5032) and understated trafilatura (0.7419 vs 0.7868). They are moved to
  `results/superseded/webmainbench_545_reimplemented_round4.json` together with the two text-normalisation diagnostics
  (`results/superseded/webmainbench_545_text_variants*.json`), and `bench/scripts/webmainbench_textvariants.py` is removed. Do
  not use them.
- **Invocation strings.** README, `summary.md` and `extractors.py` now say `webfold scrape <file> <base> --json`.
- **Commit trailers.** Commits `2bc0349` (round 3) and `7df08b8` (round 4) carry the wrong co-author trailer
  (`Claude Haiku 5.5`). History was not rewritten. Round-5 commits carry `Co-Authored-By: Claude Opus 5.5`.
- **Leftovers.** `data/scratch/` (an empty `work/`, `diag.txt`, `fetch_round2.log`, `np_probe.log`, `webis_check.py`) is
  deleted. The webfold temp input directory is now `data/tmp/`.

Round 4 (review fixes on top of round 3, commits after `2bc0349`). Each item is a round-3 review finding:
- **WebMainBench official metric (blocker).** The 545 protocol is the toolkit's edit-distance family (text_edit,
  code_edit, formula_edit, table_edit, table_TEDS, overall). Round 4 re-implemented the four edit metrics from the README
  formulas. Superseded in round 5, which uses the toolkit itself (see Round 5).
- **Official runner configuration (checked).** MinerU-HTML `eval_baselines` at `73cf266` scores ROUGE-5 against
  `convert_main_content`, and uses `Extractor(output_format='markdown')` for trafilatura md (default comments),
  `Document(html).summary()` for readability, and html2text with `ignore_links`, `ignore_images` and the page URL as
  `baseurl`. WebMainBench now follows that configuration. The trafilatura version is the pinned 2.0.0, the version of the
  published leaderboard. Round 3 used 2.3.1. Round-3 trafilatura md ROUGE-5 was 0.7557 on 2.3.1 with comments off, and
  the same configuration on 2.0.0 gives 0.7017 (Deviation 6).
- **webfold base argument (blocker).** `webfold scrape <file> <base>` resolves relative links against `base`. Without it,
  webfold used the temp file's path, so its output depended on the checkout location. `extractors.WEBFOLD_BASE` is now
  passed: the page URL on WebMainBench, as the official runner gives trafilatura, and `http://localhost/` on the text
  benchmarks, where no tool receives a URL. Checked: one page written under two different directories gives identical
  markdown with the fixed base. `webfold` was re-run on all 15 text-benchmark inputs (baselines were not re-run, since
  they do not use webfold's output) and re-scored. Deviation 13 has the details.
- **Nested links (major).** `extractors.strip_links_images` and `md_to_text` handle nested brackets and balanced
  parentheses in URLs. Before, `[[date ]](file:///...)` left local paths in the scored text.
- **Effect on webfold (text benchmarks).** Changes from the round-3 numbers (`results/*.json`, diffs in the round-4
  log):

  | benchmark | metric | round 3 | round 4 |
  |---|---|---|---|
  | ScrapingHub | F1 | 0.7910 | 0.7957 |
  | WCXB test | F1 | 0.8146 | 0.8126 |
  | WCXB dev | F1 | 0.7797 | 0.7794 |
  | WCEB cetd / cleaneval / cleanportaleval | ROUGE-LSum | 0.7867 / 0.8646 / 0.6381 | 0.7872 / 0.8641 / 0.6375 |
  | WCEB dragnet / google-trends-2017 / l3s-gn1 | ROUGE-LSum | 0.6720 / 0.7048 / 0.6119 | 0.6711 / 0.7055 / 0.6078 |
  | WCEB readability / scrapinghub | ROUGE-LSum | 0.8475 / 0.7709 | 0.8480 / 0.7727 |
  | DANIEL multi | CLEANEVAL F (0-100) | 46.24 | 46.29 |
  | trafeval, PL news, PL forums | F | unchanged | unchanged |

  The largest change is L3S-GN1 ROUGE-LSum, -0.004. The WebMainBench stripped form moves from 0.6858 to 0.6881 (ROUGE-5 vs
  groundtruth). The unstripped `webfold_asis` stays at 0.5464.
- **ScrapingHub scorer.** `score_sh.py` used to overwrite `results/scrapinghub.json` with only the tools it was given.
  It now merges, as `score_all.py` does.
- **Summary.** The title says round 4. Pages/s is now given for every benchmark with a 2-worker wall time (WCXB dev, PL
  news and forums, and WCEB pooled are added). WebMainBench has one pass for all tools, so its pages/s is the
  single-thread extraction rate in its own table.
- **Calibration.** WebMainBench's trafilatura (md) row was computed against the re-implemented metric. Superseded by
  round 5.
- **Commit trailer.** See Round 5: `2bc0349` and `7df08b8` carry the wrong trailer (`Claude Haiku 5.5`).

Round 3 (review fixes on top of round 2, commits after `77e1714`):
- **WebMainBench gold.** Every page is now scored against `groundtruth_content`. Round 2 used `convert_main_content`
  wherever it was non-empty, which is 345 of the 545 pages, and `groundtruth_content` for the other 200. That mix moved
  every WebMainBench number. The WebMainBench table, `summary.md` and Deviation 9 are regenerated from one run.
- **WCEB calibration inputs.** The 16 per-page CSVs that `calib_wceb_published.py` reads are copied to
  `data/webis_rouge/` (1.2 MB), and the script's default path points there. The committed JSON is the record.
- **Documentation.** `score_all.py` docstring (punkt, not a regex splitter), the DANIEL language grouping, the PL
  file count, the webfold git HEAD, and a single-page block-count limitation. Each open calibration row now says why
  the scorer is still trusted.

## Machine and versions

- 4 vCPU Intel Xeon @ 2.80 GHz, 15 GB RAM, Linux 6.18, Python 3.13.16. The machine was shared with other agents
  during the runs, and the root disk was full for part of the run, so runtimes are indicative (see "Runtime").
- Eval venv `/home/user/tools/evalvenv`: trafilatura 2.3.1, readability-lxml 0.9, justext 3.0.2, boilerpy3 1.0.7,
  newspaper4k 0.9.6, goose3 3.1.22, resiliparse 1.0.9, html-text 0.7.1, lxml 6.1.3, rouge-score 0.1.2,
  jieba 0.42.1, html2text 2020.1.16, rapidfuzz, chardet 5.2.0, langid.
- Pinned venv `/home/user/tools/calibvenv`: trafilatura 2.0.0, readability-lxml 0.8.4.1, html-text 0.7.0 (the
  ScrapingHub `requirements.txt` pins).
- WebMainBench 545 runs under the **pinned** venv (trafilatura 2.0.0) with `data/overlay_pkgs`: symlinks to html2text,
  jieba, rouge_score (and its deps), rapidfuzz and numpy from the eval venv, which the pinned venv lacks. Both venvs use
  Python 3.13.16, and nothing was downloaded for it. The scorer is the WebMainBench toolkit at `9d991bd`
  (`data/src/wmb_toolkit_9d991bd`, imported via `sys.path`, run with `python -I -B` from outside that tree), with the
  import-only stubs in `bench/scripts/wmb_stubs/`.
- readability.js baseline: Node v22.22.0, `@mozilla/readability` 0.6.0, `jsdom` 29.1.1 (`data/node/package-lock.json`).
- Source of `data/node` and `data/nltk_data` (punkt_tab): fetched 03:03 to 03:08 UTC on 2026-10-15, after the round-1
  commit. The fetch commands are not recorded in the logs, so their exact source URLs are not documented here.
  Their contents are as listed above. Nothing new was fetched in round 2.

### webfold provenance

- Source: webfold `origin/main` commit `2492ebeccbd7e86ac6bd48ae065bfba9fbc51bdf` ("Moli port: ... (#90)",
  2026-10-14 23:52 UTC). This commit exists in `/home/user/wfx/next` (`git cat-file -t` confirms it).
- Binary used for all results: `/home/user/wfx/eval-bin/webfold`, `webfold v0.1.0`, sha256
  `966fe7f72e9b5c9351876c56b800436a49750fe0d021b34756083e946ac9b652`, mtime 2026-10-15 00:44:53 UTC.
- Build log `data/wf-build.log`: a release build (`Compiling webfold v0.1.0 (/home/user/wfx/evalbin)`, `Finished release`)
  finished shortly before the binary's mtime.
- Embedded build identity: `strings` on the binary shows `release git HEAD: 2492ebeccbd7e86ac6bd48ae065bfba9fbc51bdf`,
  and `webfold doctor --json` reports the same `git_head`, the release build profile and the pinned dependency revisions.
  Neither the binary nor `doctor` says whether the source tree was dirty at build time, so that part was not checked.
- Not checked: a byte-level check of the binary against the source. The build worktree is gone, and a rebuild does not
  fit on the disk. The sha256 above lets a later build be compared.
- Invocation: `webfold scrape <file> <base> --json`, reading `markdown` (base = the page URL on WebMainBench,
  `http://localhost/` elsewhere). No flags and no per-benchmark tuning.

## Sources (commit hashes and licences)

| benchmark | source | commit / version | licence | used for |
|---|---|---|---|---|
| ScrapingHub article-extraction-benchmark | github.com/scrapinghub/article-extraction-benchmark | 4a3bc979f76c0df73cb95fe272e2fc1b96f9f010 (archived) | MIT | official `evaluate.py`, unchanged |
| trafilatura internal eval | github.com/adbar/trafilatura `bench/tests/` | e2f85c965662c7df26b73290ef175b2c2a5fdca6 | Apache-2.0 (HTML third-party) | `eval_common.count_item`, unchanged |
| tsolewski PL set | github.com/tsolewski/Text_extraction_comparison_PL | 3781779889831894beac20e3fcb07f79c6972a35 | GPL-3.0 | PL scorer semantics (ported), loader ported verbatim |
| WCXB test and dev | github.com/Murrough-Foley/web-content-extraction-benchmark | c039d5ee9f5a3a984a0e167e63aacd04e76e78a9 (also Zenodo 10.5281/zenodo.19316874) | CC-BY-4.0 | official `evaluate.py` functions, unchanged |
| Webis WCEB (8 sub-datasets) | github.com/chatnoir-eu/web-content-extraction-benchmark, `datasets/combined.tar.xz` | 36be6d9c4f96d3c613c21144c4d39e5d0cce93af; tarball sha256 ed4e57ec... (50,103,424 B) | Apache-2.0 repo; sub-datasets keep their original terms | ROUGE-LSum; per-page published values from `metrics-computed/rouge` |
| WebMainBench 545 (toolkit subset) | huggingface.co/datasets/opendatalab/WebMainBench, `WebMainBench_545.jsonl` | HF sha 5da0972e9b58d0c7891ae75053ced97c268f52e3 (card: apache-2.0) | apache-2.0 card; pages are third-party | official toolkit opendatalab/WebMainBench `9d991bdc00c57b57521499494d96be85c31317ba` (Apache-2.0): `clean_browser_annotation_artifacts`, `MetricCalculator` (use_llm=False), `Evaluator._aggregate_metrics`, `TrafilaturaExtractor`; ROUGE-5 secondary; runner configuration from MinerU-HTML `eval_baselines` at `73cf266` (scouted tree, read only) |
| DANIEL corpus (Lejeune & Barbaresi 2020) | github.com/rundimeco/waddle `corpora/Corpus_daniel_v2.1` + `cleaneval_tool.py` | be875ce12ad9e23ef68ef7f3b0605db6d06bcdb1 | GPL-3.0 (news pages third-party) | CLEANEVAL F, unchanged `cleaneval_tool` functions |

Published values used for calibration:
- ScrapingHub: 0.958 (trafilatura), 0.922 (readability), from the ScrapingHub benchmark README.
- trafilatura internal evaluation: `bench/docs/evaluation.rst` table (2026-10-02 version).
- WCXB test: Foley 2026 (arXiv 2605.21097), Table 8.
- WCEB per-subset and macro: Bevendorff et al. 2023 (SIGIR, DOI 10.1145/3539618.3591920). The values are recomputed from
  the authors' per-page outputs (see "Calibration"), not typed in.
- PL repo: README of 01.06.2021, 'baseline (text markup)' F, forums 0.364, news 0.660.
- DANIEL: Lejeune & Barbaresi 2020, Table 2 (HAL hal-02768510), CLEANEVAL F on a 0-100 scale.
- WebMainBench 545: the toolkit README's '545-sample subset' leaderboard at `9d991bd`, trafilatura (md) 2.0.0 row
  (overall 0.4013, text_edit 0.7826, code_edit 0.1801, formula_edit 0.6237, table_edit 0.1202, table_TEDS 0.2999).
  The row was last updated in toolkit commit `5250436` ('Fix HTML cleanup and Trafilatura leaderboard evaluation'),
  the commit that `9d991bd` merges, so the published row and the scorer used here are the same code.
- WebMainBench full set: Dripper paper (arXiv 2511.23119), Table 2 (7,809 pages; not run, not calibrated here).

## Pipeline

1. `bench/scripts/run_extract.py --bench <name> --tools <csv> --workers 2` runs each extractor on every page and writes
   `data/out/<bench>/<tool>.json.gz` (text, markdown, per-page ms, error). A page that raises is recorded as an empty
   extraction with its error.
   - `webfold` is timed alone. `webfold_raw` is a separate, untimed pass that gives the CLI the bytes exactly as
     delivered (`extractors.webfold_raw_exit`), so the raw-bytes check never affects webfold's wall time.
   - `newspaper4k` runs one child process per page with a 60 s process-level kill (SIGALRM does not stop newspaper4k).
     Its import and one warm-up parse happen in the parent first, so the forked children inherit the loaded package and
     the per-page timer does not include a cold import.
2. Scoring (each writes `results/<name>.json`, merging with earlier tools for the same benchmark):
   - `bench/scripts/score_sh.py`: runs the ScrapingHub `evaluate.py` unchanged on `data/runs/`. Writes a runtime block per tool.
   - `bench/scripts/score_all.py --bench <name>`: the metric for each benchmark. Writes runtime blocks, and for `webfold_raw`
     the raw-bytes counts (`webfold_raw` key).
   - `bench/scripts/webmainbench_eval.py`: WebMainBench 545, from the JSONL file on disk, scored with the official toolkit.
   - `bench/scripts/run_readability_js.py` + `readability_js_batch.mjs`: readability.js, one node batch process.
   - `bench/scripts/calib_pl_repo_baseline.py`: the PL repo's own `run_baseline_2`, with the repo's `load_document_string`
     ported verbatim, scored with the PL scorer port.
   - `bench/scripts/calib_wceb_published.py`: published WCEB per-subset and macro values, from the Webis per-page CSVs.
   - `bench/scripts/runtime_single.py`: single-thread pages/s on the ScrapingHub set (from `data/out/sh-single`).
3. `bench/scripts/make_summary.py` writes `results/summary.md` from `results/*.json` only.
4. `bench/scripts/run_all.sh` runs all of the above. `RESUME=1` continues an interrupted run without clearing anything.

### Text conversion for webfold (applied identically to every tool)

- Text metrics (ScrapingHub, trafilatura eval, WCXB, PL, DANIEL, WCEB): webfold's markdown is converted to plain text by
  `md_to_text()` in `bench/scripts/extractors.py`: code fences dropped (content kept), images removed, `[text](url)` becomes
  `text`, `<url>` autolinks and raw HTML tags removed, heading, quote and list markers removed, table pipes become spaces,
  separator rows dropped, emphasis, code and strike markers removed.
- WebMainBench (markdown ground truth): `webfold` strips link and image syntax, so it has the same form as the baselines
  (html2text with links and images ignored). `webfold_asis` is the markdown exactly as emitted. Both are reported.

### Decoding

Every page is read as bytes and decoded once with trafilatura's `decode_file`. That single string is given to every
tool, and webfold receives it written as UTF-8. The separate `webfold_raw` pass gives the CLI the original bytes.
Pages the CLI rejects as delivered are listed under "Known limitations".

## Benchmarks and how each metric was applied

- **ScrapingHub (181 pages)**: official `evaluate.py`, shingle P/R/F1 with bootstrap std. Runner configuration: English
  justext stoplist, html_text default layout.
- **trafilatura internal evaluation (990 docs)**: `eval_common.count_item` and pooled snippet counts, as in
  `bench/tests/evaluate.py`. Documents are read from `bench/tests/cache` first, then `bench/tests/eval`. trafilatura is tuned on this set
  (its CI regression gate), so its numbers favour trafilatura. Runner configuration: union justext stoplist, raw
  readability `summary()`, html_text without layout guessing.
- **WCXB test (511 pages) and dev (1,497 pages)**: official `evaluate.py` functions (`word_f1`, `snippet_check`,
  `load_ground_truth`), unchanged. Per-page mean word-bag F1; bootstrap 95% CI on the mean.
- **PL (20 news, 15 forums)**: the PL repo's `evaluate_result` semantics (plain substring test, no whitespace
  normalisation, pooled tp/fn/fp/tn). The PL repo's own scorer file imports 2021 extractors, so the scorer is ported
  rather than run. The page loader is the repo's own, ported verbatim.
- **WCEB, all 8 sub-datasets** (cetd 700, cleaneval 738, cleanportaleval 71, dragnet 1,379, google-trends-2017 180,
  l3s-gn1 621, readability 115, scrapinghub 181): ROUGE-LSum from `rouge_score` 0.1.2 `RougeScorer(split_summaries=True)`,
  with `_summary_level_lcs` unchanged except for the LCS speed substitution (below), a whitespace tokenizer, and punkt
  sentences (`data/nltk_data`). Mean per-page F1. The summary also gives macro (mean of the 8 subset means) and micro
  (page-weighted).
- **WebMainBench 545 (toolkit subset)**: the official WebMainBench toolkit at `9d991bd` (Deviation 11): every page's HTML
  goes through the toolkit's `clean_browser_annotation_artifacts` once, and every tool gets the cleaned HTML; then
  `MetricCalculator({'use_llm': False})` gives text_edit, code_edit, formula_edit and table_edit per page, and
  `Evaluator._aggregate_metrics` averages each over the pages where it reports success (the gold or the prediction has
  that content type; by the toolkit's splitters the gold has code on 88 pages, formulas on 119, tables on 81). Gold:
  `groundtruth_content`. table_TEDS and overall are not run. Also reported,
  as secondary: ROUGE-5 F1 on `jieba.lcut` tokens against `groundtruth_content` (545 pages) and against
  `convert_main_content` (345 pages where it is non-empty). Baseline configuration: the official MinerU-HTML
  `eval_baselines` (see Round 4). Strata: `meta.level` simple 163, mid 218, hard 164.
- **DANIEL (1,689 documents)**: waddle `cleaneval_tool` (`normalize`, `make_diff`, `evaluate`), unchanged. Chinese is split
  per character, as in `evaluate_file`. The language grouping (which document belongs to which language) comes from
  `doc_lg.json`. The Chinese per-character split is decided by `langid.classify` on the normalised gold, as in
  `evaluate_file`. Multi = macro mean over the five languages. Scale 0-100.

## Deviations (and why)

1. **newspaper4k is included in this round** with one child process per page and a 60 s process-level kill. It was
   excluded in round 1 because SIGALRM does not stop it. Timeouts count as empty extractions. Counts:
   - ScrapingHub: 4 timeouts and 2 `ImportError: tinysegmenter` (see 5).
   - trafilatura eval: 29 timeouts and 1 XML-compatibility error.
   - WCXB test: 0 errors. WCXB dev: 15 timeouts and 1 error.
   - The per-page times are the extractor call inside the child; the fork and the pool are not timed.
2. **justext** uses the runner's stoplist for each benchmark (English for ScrapingHub and WCEB, union for the trafilatura
   eval, WCXB and DANIEL). That is the setting each published runner used, not a tuned setting.
3. **Sentence splitting** for ROUGE-LSum is punkt (`data/nltk_data`, `punkt_tab`). The round-1 regex splitter is gone.
4. **LCS speed substitution**: rouge_score's pure-Python LCS backtrack costs about 2 s per page. The substitute is
   rapidfuzz `LCSseq.opcodes`, which can break ties differently. Round 1 measured a per-page difference of at most 0.00056
   on 23 WCEB pages (mean 0.00003). Not re-measured in round 2.
5. **WebMainBench: 545-page subset, not 7,809.** See "Not run".
6. **Library versions change the numbers.** The main results use the unpinned venv. The calibration uses the pinned one.
   Effects that matter:
   - WCXB test, trafilatura: 0.8632 (2.3.1) vs 0.8258 (2.0.0). Paper 0.841.
   - WCEB macro, readability: 0.892 (0.9) vs 0.861 (0.8.4.1). Published 0.861.
   - ScrapingHub, readability: 0.9548 (0.9) vs 0.9223 (0.8.4.1). Published 0.922.
   - WebMainBench 545, trafilatura md with comments off, ROUGE-5 on uncleaned HTML: 0.7557 (2.3.1, round 3) vs 0.7017
     (2.0.0, round 4). WebMainBench runs on the pinned version since round 4, so 2.0.0 values are the ones reported.
7. **Known tool failures recorded as empty extractions**: boilerpy3 raised `HTMLExtractionError` on 17 trafilatura-eval
   pages, 8 WCXB test, 21 WCXB dev and 4 WCEB cetd pages (HTMLParser errors on malformed markup). goose3 raised one
   error on trafilatura eval (XML compatibility) and one on WCXB dev (TypeError on None).
8. **readability.js** is a single node batch process. Its pages/s and ms per page are therefore not comparable with the
   2-worker pool runs. It is labelled as such in `summary.md`.
9. **WebMainBench round-1 to round-3 numbers are superseded.** Round 1 used `groundtruth_content` with `html2text` at its
   defaults (links kept). Round 2 mixed two golds. Round 3 used one gold with links-ignored html2text. Round-4 WebMainBench
   numbers are not comparable with any of them, because the metric (Deviation 11), the trafilatura version (2.0.0), the
   baseline configuration (Deviation 12) and the webfold base (Deviation 13) all changed. The round-3 values stay in git
   history at `2bc0349`. The round-4 WebMainBench numbers are superseded in turn by round 5 (official toolkit, cleaned
   HTML); they are kept only in `results/superseded/`.
10. **DANIEL** keeps the round-1 protocol. The trafilatura result (80.69 vs published 75.69, unpinned 2.3.1) is open.
    Readability is within tolerance.

11. **WebMainBench edit metrics: official toolkit, without the LLM (round 5).** The scorer is the toolkit at `9d991bd`
   (`data/src/wmb_toolkit_9d991bd`), unmodified, with import-only stubs for uninstalled optional packages
   (`bench/scripts/wmb_stubs/`). Two deviations from the published leaderboard run remain:
   - `use_llm=False`. The published run used LLM-enhanced splitting, which in this toolkit only changes the formula
     splitter (it filters the regex hits, e.g. currency `$...$`, through an LLM). formula_edit is therefore reported but
     not comparable with the published value; text_edit, code_edit and table_edit do not use the LLM.
   - table_TEDS is not computed (APTED is not installed), so neither is overall.
   The round-4 re-implementation is superseded (`results/superseded/`).
12. **Baselines on the text benchmarks keep the round-3 configuration (not rerun).** The official MinerU-HTML runners,
   which WebMainBench now follows, differ in two places. trafilatura is called with `include_comments=False` here
   (official: default, `True`). readability uses `summary(html_partial=True)` on the non-trafeval text benchmarks
   (official: `summary()`; the trafeval runner already uses plain `summary()`). Rerunning all baselines would take about
   two hours and was not done. The comments effect is measured on WebMainBench, where both configurations are run:
   trafilatura md text_edit (official) with comments 0.7868 and without 0.7811, and ROUGE-5 0.7478 and 0.7430. The readability effect
   on the text benchmarks is not measured. The WebMainBench ROUGE-5 secondary also still checks emptiness on the jieba token
   list, where the official check is on the stripped string. That differs only for whitespace-only text, which was not
   measured.
13. **webfold base argument (round 4).** Every `webfold` call now passes a base (`scrape <file> <base> --json`).
   WebMainBench: the page's `url`, the same URL the official runner gives trafilatura. Text benchmarks: the fixed
   `http://localhost/`, because none of their tools receives a URL. Checked: the same page under two different directories
   gives identical markdown. The round-3 `webfold` columns were computed without a base, and their small differences are
   in the round-4 effect table. Nested-link stripping is fixed in the same change (Round 4).

## Calibration

Computed in `bench/scripts/make_summary.py` from `results/*.json` (see the Calibration table in `summary.md`). A row is
'reproduced' when |reproduced - published| is within the tolerance (0.02 for 0-1 scores, 2.0 for DANIEL's 0-100 scale).
The verdict is the computed one, not a note.

- **ScrapingHub**: trafilatura pinned 0.9575 vs 0.958; readability pinned 0.9223 vs 0.922. Both reproduced.
- **trafilatura internal evaluation**: all 8 tools reproduced within 0.0004 (trafilatura 0.9261 vs 0.926; justext
  0.8617 vs 0.862; html_text 0.6910 vs 0.691).
- **WCXB test**: trafilatura pinned 0.8258 vs 0.841 (within tolerance, -0.015). Unpinned 0.8632 is +0.022, outside
  tolerance, so it is reported as not reproduced. readability (pinned) 0.6659 vs 0.736 and readability.js 0.8283 vs 0.736
  are not reproduced. The paper gives no readability protocol, and round 1 ruled out the text conversion.
- **WCEB, 8 sub-datasets x 2 tools and the macro row**: all reproduced. The reference is recomputed from the Webis per-page
  CSVs (`metrics-computed/rouge`, `bench/scripts/calib_wceb_published.py`), and the recomputed macro (0.8835 trafilatura,
  0.861 readability) matches the Webis macro table (0.883, 0.861). The largest per-subset difference is +0.018
  (google-trends-2017, trafilatura).
- **PL**: forums 0.3486 vs 0.364 (-0.015), reproduced. The loader is the repo's own, ported verbatim. News 0.6864 vs 0.660
  (+0.026), not reproduced, and 0.026 is outside the 0.02 tolerance. The forums row uses the same scorer and loader and
  reproduces, which supports the scorer. The news gap is not resolved. Leading suspects, not tested:
  - Three news pages are not valid UTF-8: `Unijne fundusze coraz bliżej...rp.pl`, `_Ziemniaki na szóstej...`, and
    `Sprzeciw wobec ataków na Fundację Lux Veritatis...RadioMaryja.pl`. Their decoding is where the page string
    can differ from the repo's loader. Round 1 used a different decoder and got 0.713 on news, which fits this.
  - The file count: round 1 reported 36 HTML files for 35 entries. This round the directory holds 35 HTML files, and all
    35 are referenced by the annotations (20 news, 15 forums). The 36 count is not reproduced.
- **DANIEL**: readability-lxml 0.9 gives 73.53 vs 74.62 (-1.09), reproduced. trafilatura 2.3.1 gives 80.69 vs 75.69
  (+5.00), not reproduced. The published run used trafilatura 0.4.1 with fallbacks, which is not installed here. The
  readability row reproduces with the same scorer and inputs, so the scorer is trusted. The trafilatura gap is the
  library version, which the published run used and this environment does not have.
- **WCXB readability**: readability-lxml 0.8.4.1 gives 0.6659 vs 0.736 (-0.070), and readability.js gives 0.8283 (+0.092).
  Both are outside tolerance. The scorer is the paper's own `evaluate.py` functions, unchanged, and the trafilatura row
  reproduces with it (pinned 0.8258 vs 0.841, -0.015). So the scorer is trusted, and the readability gap is in the
  readability protocol, which the paper does not give. This round did not test other readability configurations.
- **WebMainBench 545, official toolkit (`9d991bd`, use_llm=False, cleaned HTML)**: trafilatura (md, pinned 2.0.0, the
  toolkit's own `TrafilaturaExtractor`) against the published 545 leaderboard row:
  - text_edit 0.7868 vs 0.7826 (+0.004): reproduced.
  - code_edit 0.1801 vs 0.1801 (exact): reproduced.
  - formula_edit 0.2910 vs 0.6237: not comparable. The published run used LLM-enhanced formula splitting; without it the
    regex splitter counts currency and other `$` text as formulas (trafilatura's formula_edit has n 278 here, while the
    gold has formulas on 119 pages).
  - table_edit 0.1694 vs 0.1202 (+0.049): NOT reproduced, open. The table splitter does not call the LLM, so the LLM
    setting does not explain it. Checked and ruled out: the denominator (averaging over the 81 gold-table pages gives
    0.2196, not 0.1202) and the cleaning step (trafilatura on the uncleaned HTML gives 0.1484, n 102). Not checked: the
    published run's per-page output, which is not on disk.
  - table_TEDS and overall: not run (APTED).
  The text_edit and code_edit rows reproduce with the same scorer, inputs and aggregation, so the scorer is trusted for
  text_edit and code_edit; the webfold table_edit number carries the open table_edit gap.
- **WebMainBench ROUGE-5 (secondary, Dripper protocol)**: no calibration. The 0.6042 floor (Dripper Table 2) is for the full
  7,809-page set, not this subset.

## Known limitations

- **webfold CLI and non-UTF-8 input.** The CLI rejects a page whose bytes are not valid UTF-8 (`stream did not contain
  valid UTF-8`), and it has no decoding step of its own. Rejected when given the file as delivered: trafilatura eval
  27 of 990, PL news 3 of 20, PL forums 6 of 15. Every other benchmark: 0 rejected. The harness gives webfold the
  decoded string (as for every tool), so webfold's scores on these pages reflect decoded input, not the CLI as delivered.
- **webfold versus link-heavy markdown.** For text metrics, link and image syntax is removed, as for every tool. For
  WebMainBench (round 5, official toolkit), `webfold_asis` (links kept, as delivered) scores text_edit 0.5032 and the
  stripped form 0.6877; ROUGE-5 vs groundtruth 0.5467 and 0.6881. The stripped form is the one compared with the
  baselines, which also drop links (html2text `ignore_links`, trafilatura without links).
- **webfold single-page scrape keeps all blocks.** `webfold scrape <file> <base> --json` reports `blocks_content` equal to
  `blocks_total` on every page checked (16 pages: one PL news page and 15 WebMainBench pages). No chrome is removed on
  this path, so the output is close to full-page text. That is consistent with webfold's low precision on the text
  benchmarks (DANIEL multi F 46.29 for webfold (round 4) vs 44.87 for html_text, and the P column of the ScrapingHub table). The
  word-count comparison was not measured here. This is a limitation of the scrape path used, not a measured property
  of the CLI in general.
- **Environment**: `tinysegmenter` is not installed in the eval venv. newspaper4k imports it only for Japanese. Two
  ScrapingHub pages hit that import and are recorded as empty. Installing it would download, which this round does not do.

## Runtime

Pages/second per tool and benchmark (2 workers, `results/summary.md`):

- The "2-worker" rate is the number of pages divided by the wall time of each tool's run. That wall includes starting
  the pool and the children. It is indicative on a shared 4-vCPU machine.
- Single-thread rates (ScrapingHub, 181 pages, `results/runtime_single_thread.json`) are the cleaner comparison. Median
  ms per page: webfold 6.5, resiliparse 1.6, html_text 5.1, baseline 6.9, trafilatura 21.2, readability 20.0,
  boilerpy3 13.4, justext 15.8, goose3 76.4, newspaper4k 1081.7.
- webfold's 2-worker rate matches its single-thread rate, so the pool gives no speed-up for the CLI. Its per-page cost is
  one subprocess spawn plus the CLI. The CLI's own threading was not measured.
- newspaper4k is dominated by its own cost and by the 60 s timeouts (see Deviation 1).
- readability.js is one batch process (see Deviation 8).
- WebMainBench 545, single-thread pages/s (extraction only, from `results/webmainbench_545.json`, round 5): webfold 63
  (one call per page gives both webfold rows), trafilatura md 14, trafilatura html 11, readability 21, html2text full
  page 34. The table in `results/summary.md` has
  the median ms per page too.
- The single-thread ScrapingHub rates above were measured in round 2, before the base argument. They were not
  remeasured. Round-4 webfold 2-worker rates in `results/summary.md` came from a machine that was shared at the time, and
  they differ from round 3 by up to a third.

## Data on disk and provenance

- `data/` is about 1.0 GB after round 5, within the 1.6 GB limit. Round 5 adds `src/wmb_toolkit_9d991bd` (1.1 MB) and the
  per-page WebMainBench scores `out/webmainbench_545/pages_official.jsonl`, and removes `data/scratch/`. `data/overlay_pkgs/` is symlinks only (100 KB). Breakdown: `src/` 527 MB (cloned benchmark trees and
  archives), `wceb/` 367 MB (combined WCEB), `node/` 28 MB, `nltk_data/` 11 MB. `out/` (per-page outputs, 285 MB) and
  `runs/` (ScrapingHub evaluator run directories) were deleted after scoring. `data/driver.log` is kept for provenance.
- The per-page WCEB reference CSVs used by `calib_wceb_published.py` are `data/webis_rouge/<subset>/rouge_{trafilatura,readability}.csv`
  (16 files, 1.2 MB). They are copies of the Webis `metrics-computed/rouge` tree from an earlier scouting extraction. They
  were not fetched in round 2 or round 3. `data/` is gitignored, so this copy is local. The committed
  `results/calibration_wceb_published.json` is the durable record. Re-running the script reproduces it, except for the
  `dir` field, which records the local path. The script reads `$WEBIS_DIR` if set, and otherwise `data/webis_rouge`.
- `data/src/wceb/outputs/*.tar.xz` are Git LFS pointers (131 B each), so the published per-page outputs are not on the
  repository's disk. Only the scratch copy above was used.

## Commands

```
cd external-eval
bench/scripts/run_all.sh > data/driver.log 2>&1         # full run (fresh; clears data/out and results/*.json)
RESUME=1 bench/scripts/run_all.sh >> data/driver.log 2>&1   # continue an interrupted run
/home/user/tools/evalvenv/bin/python -I bench/scripts/make_summary.py   # summary only

# Round 5: export the WebMainBench toolkit from the scouted partial clone (no download), once
mkdir -p data/src/wmb_toolkit_9d991bd && GIT_NO_LAZY_FETCH=1 git -C <scout>/tree_opendatalab_WebMainBench archive 9d991bd webmainbench examples LICENSE | tar -x -C data/src/wmb_toolkit_9d991bd
# Round 5: WebMainBench 545, official toolkit, pinned venv plus the overlay (no downloads; about 6 minutes with 3 workers)
/home/user/tools/calibvenv/bin/python -I -B bench/scripts/webmainbench_eval.py --tag 545 --file data/src/webmainbench/WebMainBench_545.jsonl --overlay data/overlay_pkgs --fresh --workers 3
# Round 4: webfold only on the text benchmarks (re-scored with score_all.py / score_sh.py, which merge)
/home/user/tools/evalvenv/bin/python -I bench/scripts/run_extract.py --bench trafeval --tools webfold --workers 2
```

Single benchmark, example:

```
/home/user/tools/evalvenv/bin/python -I bench/scripts/run_extract.py --bench trafeval --tools webfold,webfold_raw,newspaper4k --workers 2
/home/user/tools/evalvenv/bin/python -I bench/scripts/score_all.py --bench trafeval --tools webfold,webfold_raw,newspaper4k
```
