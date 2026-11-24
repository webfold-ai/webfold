# xerj-h2h

webfold `folder-search` against [xerj](https://github.com/xerj-org/xerj) (`autoindex` + `search`) on a local folder.

xerj is a search engine (Elasticsearch-compatible API, MCP server), not a scraper, so the only job it shares with webfold is searching files on disk. This lane compares exactly that and nothing else; it says nothing about fetching, rendering or extraction.

```
WEBFOLD_BIN=… [WEBFOLD_OLD_BIN=…] XERJ_BIN=… XERJ_API_KEY=… cargo run --release -- <corpus-dir> [options]
```

Options: `--n 60` queries per kind, `--k 10` hits asked for, `--seed 7`, `--sampler v1|v2`, `--arms wf-oneshot,wf-serve,wf-old,xerj-cli,xerj-http`, `--index` (time `xerj autoindex`), `--skip-index`, `--xerj-pid P` and `--xerj-data D` (memory and size of the node), `--xerj-url`, `--cold N`, `--scratch DIR`, `--json out.json`.

## Protocol (revision 0.2.0, 2026-11-13)

**Task.** Both tools index the corpus and answer plain-words queries with ranked passages. Queries are cut from the corpus, so the right file is known (any file containing the source line counts): per sampler, 60 prose lines (`.md`) and 60 code lines (`.rs`), each as a *phrase* and as *keywords*. Reported per kind and style: hit@1, hit@5, MRR over the ranked file list, and per-query wall time, CPU time and peak resident set.

**Arms.**

| arm | what is timed |
|---|---|
| `wf-old` | the pre-change `folder-search` binary (`WEBFOLD_OLD_BIN`), a new process per query, JSON index parsed each time |
| `wf-oneshot` | the current binary, a new process per query, saved index memory-mapped |
| `wf-serve` | `folder-search serve --socket`, one long-lived process, one request line per query over a Unix socket |
| `xerj-cli` | `xerj search`, a client process per query, against a running node. xerj has no standalone mode: this arm is the client only, its node is extra |
| `xerj-http` | the node queried directly: the `_search` body the CLI sends for each query is captured once (untimed, through a forwarding proxy) and replayed over one keep-alive connection |

*Per-process* numbers are `wf-old`, `wf-oneshot`, `xerj-cli` (spawn included, CPU and peak RSS from `wait4`). *Shared-process* numbers are `wf-serve` and `xerj-http` (resident set from `/proc/<pid>/status` and `smaps_rollup`: VmRSS, VmHWM, PSS). A captured body that is empty (the CLI failed or timed out) scores as a miss for xerj; the count is in `arms_extra.xerj-capture`.

**Samplers.** `v1` is the 2026-11-04 sampler (50-200 character lines, a six-word phrase, the three rarest words), seed 7. `v2` is held out: a different construction, not just a different seed (40-300 character lines, a four-word phrase from anywhere in the line, three random words that occur in at most 40 files), seed 11. Nothing was tuned on `v2`.

**Corpora.** `webfold-self`: 554 files indexed (webfold `bench/docs/`, `src/`, `bench/tests/` at a recent main; not the 483-file snapshot of the first run, which could not be reproduced, so the old and new numbers are not on the same files; the before arm was re-run on these files). `superdocuments-text`: 1,026 files (112 `.md`, 100 `.rs`, JSON, LaTeX, BibTeX) copied from the superdocuments repository; its prose is mostly READMEs and reports, so prose queries there are harder for every engine.

**Conditions.** 4-core VM with 16 GB and one disk, shared with other jobs: load average at the start of each run is printed with it. Nothing was pinned, so wall times carry noise; CPU time and peak RSS are less affected. One fresh xerj node per corpus (data directory wiped and `~/.xerj/autoindex` deleted first, `XERJ_DISABLE_FEEDBACK=true`). webfold keeps its saved index in a private `WEBFOLD_CACHE_DIR`. *Cold* evicts the corpus and index files with `posix_fadvise(DONTNEED)` before each query; for xerj it evicts the node's data files only, and pages the node holds in its own memory survive, so xerj's cold figure is a lower bound.

## Results, 2026-11-13

Commands (per corpus, one node at a time; `$S` is a scratch directory):

```
xerj --config xerj.toml --data-dir $S/xerj-data --port 9200 &            # xerj.toml: [limits] disk_flood_stage_percent = 0
XERJ_API_KEY=$(cat $S/xerj-data/admin.key) WEBFOLD_BIN=… WEBFOLD_OLD_BIN=… XERJ_BIN=… \
  webfold-xerj-h2h <corpus> --sampler v1 --seed 7 --index --cold 20 --scratch $S/wf \
  --arms wf-oneshot,wf-serve,xerj-cli,xerj-http,wf-old --xerj-pid <node pid> --xerj-data $S/xerj-data --json v1.json
webfold-xerj-h2h <corpus> --sampler v2 --seed 11 --skip-index --cold 20 --arms wf-oneshot,wf-serve,xerj-http,wf-old …
# then restart the node over the same data and repeat the xerj-http arm for memory while serving
```

Raw output: `results/xerj-h2h-2026-11-13.json`.

**webfold-self, protocol sampler (v1, seed 7)** (554 files, 240 queries, load average at start 12.11)

| | webfold before | webfold one-shot | webfold serve | xerj search (CLI) | xerj node |
|---|---:|---:|---:|---:|---:|
| hit@1, all | 0.792 | 0.946 | 0.946 | 0.804 | 0.808 |
| hit@5, all | 0.971 | 1.000 | 1.000 | 0.933 | 0.950 |
| MRR, all | 0.866 | 0.971 | 0.971 | 0.861 | 0.875 |
| hit@1, prose phrase | 0.733 | 1.000 | 1.000 | 0.983 | 0.983 |
| hit@1, prose keywords | 0.717 | 0.883 | 0.883 | 0.733 | 0.717 |
| hit@1, code phrase | 0.883 | 0.983 | 0.983 | 0.900 | 0.917 |
| hit@1, code keywords | 0.833 | 0.917 | 0.917 | 0.600 | 0.617 |
| wall per query, median ms | 959.4 | 4.0 | 0.7 | 2200.1 | 3.4 |
| wall per query, p95 ms | 1272.5 | 8.7 | 1.2 | 2643.1 | 4.9 |
| CPU per query, median ms | 567.5 | 3.6 | - | 899.2 | - |
| peak RSS of the query process, median MB | 220.8 | 19.9 | - | 99.2 | - |

**webfold-self, held-out sampler (v2, seed 11)** (554 files, 188 queries, load average at start 28.48)

| | webfold before | webfold one-shot | webfold serve | xerj node |
|---|---:|---:|---:|---:|
| hit@1, all | 0.633 | 0.931 | 0.931 | 0.739 |
| hit@5, all | 0.867 | 0.989 | 0.989 | 0.926 |
| MRR, all | 0.737 | 0.957 | 0.957 | 0.816 |
| hit@1, prose phrase | 0.500 | 0.917 | 0.917 | 0.817 |
| hit@1, prose keywords | 0.707 | 0.951 | 0.951 | 0.634 |
| hit@1, code phrase | 0.600 | 0.917 | 0.917 | 0.783 |
| hit@1, code keywords | 0.889 | 0.963 | 0.963 | 0.630 |
| wall per query, median ms | 1051.9 | 4.6 | 0.6 | 3.8 |
| wall per query, p95 ms | 1423.7 | 9.9 | 1.3 | 12.0 |
| CPU per query, median ms | 568.8 | 3.8 | - | - |
| peak RSS of the query process, median MB | 220.8 | 20.0 | - | - |

**superdocuments-text, protocol sampler (v1, seed 7)** (1026 files, 240 queries, load average at start 31.77)

| | webfold before | webfold one-shot | webfold serve | xerj search (CLI) | xerj node |
|---|---:|---:|---:|---:|---:|
| hit@1, all | 0.683 | 0.846 | 0.846 | 0.667 | 0.683 |
| hit@5, all | 0.879 | 0.925 | 0.925 | 0.846 | 0.850 |
| MRR, all | 0.767 | 0.885 | 0.885 | 0.749 | 0.765 |
| hit@1, prose phrase | 0.500 | 0.867 | 0.867 | 0.667 | 0.717 |
| hit@1, prose keywords | 0.450 | 0.583 | 0.583 | 0.383 | 0.400 |
| hit@1, code phrase | 0.917 | 0.967 | 0.967 | 0.933 | 0.933 |
| hit@1, code keywords | 0.867 | 0.967 | 0.967 | 0.683 | 0.683 |
| wall per query, median ms | 599.8 | 4.9 | 0.6 | 162.5 | 5.9 |
| wall per query, p95 ms | 768.0 | 13.6 | 1.0 | 242.5 | 16.9 |
| CPU per query, median ms | 264.8 | 4.5 | - | 26.0 | - |
| peak RSS of the query process, median MB | 110.0 | 13.5 | - | 23.5 | - |

**superdocuments-text, held-out sampler (v2, seed 11)** (1026 files, 203 queries, load average at start 19.73)

| | webfold before | webfold one-shot | webfold serve | xerj node |
|---|---:|---:|---:|---:|
| hit@1, all | 0.680 | 0.926 | 0.926 | 0.778 |
| hit@5, all | 0.833 | 1.000 | 1.000 | 0.970 |
| MRR, all | 0.746 | 0.961 | 0.961 | 0.863 |
| hit@1, prose phrase | 0.467 | 0.800 | 0.800 | 0.683 |
| hit@1, prose keywords | 0.625 | 0.975 | 0.975 | 0.775 |
| hit@1, code phrase | 0.750 | 0.983 | 0.983 | 0.950 |
| hit@1, code keywords | 0.930 | 0.977 | 0.977 | 0.674 |
| wall per query, median ms | 474.9 | 5.0 | 0.5 | 5.8 |
| wall per query, p95 ms | 637.9 | 13.1 | 0.8 | 8.1 |
| CPU per query, median ms | 258.3 | 4.6 | - | - |
| peak RSS of the query process, median MB | 110.0 | 13.6 | - | - |


**Index.**

| | webfold before | webfold now | xerj |
|---|---:|---:|---:|
| build, webfold-self | 0.82 s (`--no-cache`), 1.58 s (build and save) | 0.42 s, 0.43 s | `autoindex` 46.6 s wall, 8.7 s CPU |
| build, superdocuments-text | 0.53 s, 1.11 s | 0.40 s, 0.40 s | `autoindex` 41.1 s wall (load 31), 5.0 s CPU |
| on disk, webfold-self / superdocuments-text | 9.1 / 4.5 MB (JSON) | 4.8 / 2.4 MB | 28.4 / 15.9 MB |

xerj's wall time is the server doing the work while the box was shared; its CPU time is the steadier figure.

**Memory** (MB).

| | webfold-self | superdocuments-text |
|---|---:|---:|
| webfold one-shot, peak RSS of a query process (median) | 20.0 | 13.5 |
| webfold before, peak RSS of a query process | 220.8 | 110.0 |
| webfold serve, idle: RSS / PSS | 15.5 / 13.4 | 11.6 / 9.4 |
| webfold serve, after the queries: RSS / PSS (peak) | 16.1 / 14.0 (16.2) | 12.1 / 9.9 (12.1) |
| xerj `search` client process, peak RSS | 99.2 | 23.5 |
| xerj node, empty | 41.6 | 42.8 |
| xerj node that built the index and answered the queries: RSS (peak) | 515.9 (997.1) | 302.9 (362.4) |
| xerj node restarted over the saved data, after 240 queries: RSS (peak) | 467.6 (477.2) | 286.3 (286.9) |

The xerj one-shot arm needs the node as well; a fair per-process total for xerj is the client plus the node. webfold one-shot needs nothing else.

**Cold and start-up** (webfold-self / superdocuments-text, load 12 to 32, so read as an order of magnitude):

| | webfold-self | superdocuments-text |
|---|---:|---:|
| webfold one-shot, files evicted, median / max (ms) | 10.7 / 39.6 | 6.5 / 8.2 |
| webfold serve, start to ready, then first query (ms) | 9.8, 2.6 | 6.6, 1.4 |
| xerj node, data files evicted, per query on the running node, median / max (ms) | 4.5 / 16.6 | 10.7 / 16.4 |
| xerj node, restart to answering `/` (s) | 0.85 | 1.64 |

On webfold-self a webfold process per query with evicted files (10.7 ms median) is slower than a query to xerj's already-running node (4.5 ms); these are not the same thing (the node keeps its own caches and was not restarted), and a running `serve` answers in 2.6 ms on a cold first query, but the comparison is recorded here because it is the one cell of this table where the xerj figure is the lower one. A prefetch of the mapped index (`madvise(WILLNEED)`) was tried and is in the code; a direct A/B over 25 interleaved cold and warm runs showed no measurable difference (cold 9.7 ms without, 10.2 ms with; `results/xerj-h2h-2026-11-13.json`, `cold_prefetch_ab`), so it is not a claimed improvement.

**Read it as.** On both corpora and both samplers webfold ranks the right file first more often than xerj in every category, including phrases on prose (the one category xerj won in the first run): 1.000 against 0.983 on webfold-self with the protocol sampler, 0.867 against 0.717 on superdocuments-text, and on the held-out sampler 0.917 against 0.817 and 0.800 against 0.683. The before arm on the same files shows the change: prose phrases 0.733 and 0.500 before, and every other category is up too. Per query, a webfold process takes about 4 to 5 ms against 160 ms (superdocuments-text) to 2.2 s (webfold-self) for `xerj search`, and a running webfold `serve` answers in 0.5 to 0.8 ms against 3.4 to 5.9 ms for the xerj node. The `xerj search` figure on webfold-self (about 0.9 s of CPU in the client, 143 thread spawns, almost no system calls) is far above the 127 ms of the first run and of this run's other corpus; I did not find why, so use the superdocuments-text figure for xerj's client and the node figure for the node.

**Limits.**
- Two corpora, one machine, one run per cell; the held-out sampler is a different construction on the same files, not different files. Lexical ranking only; neither arm used embeddings.
- Queries are cut from the corpus, which favours engines that match text exactly, and webfold's phrase ranking is a positional exact-match boost. Held-out numbers are slightly lower than the protocol sampler's on webfold-self (0.931 against 0.946) and higher on superdocuments-text (0.926 against 0.846), so no overfitting to the 240-query sampler shows, but one held-out sample per corpus cannot rule it out.
- The webfold-self corpus is not the 483-file snapshot of the first run. The before arm is the baseline on these files.
- Wall times on a shared VM: the runs were at load average 12, 28, 32 and 20 (see the load in each table). In the webfold-self runs the harness did not yet count uncaptured xerj bodies; its xerj-http and xerj-cli hit@1 agree (0.808 and 0.804) and a restarted node gave 0.808 again. On superdocuments-text 3 of 240 (v1) and 1 of 203 (v2) xerj bodies could not be captured and score as misses (at most 0.013 and 0.005 of hit@1).
- xerj ran with auth on and the disk-flood watermark disabled in its node config; `xerj autoindex` keeps a resume journal under `~/.xerj/autoindex` which must be deleted after wiping a node's data directory or it skips every file. xerj's own benchmarks were not re-run.
- An earlier set of runs at load 40 to 75 is not reported: latency was inflated for every arm and the xerj capture timed out on some queries (the harness timeout is now 60 s).

## First run (2026-11-04), kept for the record

Run 2026-11-04, 4-core VM, xerj v1.0.0-rc.100, webfold before this change. Corpus: 483 files, 10.1 MB, 240 queries (`results/xerj-h2h-2026-11-04.json`), protocol of that date (the `v1` sampler, `wf-old` arm only).

| | webfold `folder-search` | xerj |
|---|---:|---:|
| hit@1 (all 240) | 0.846 | 0.783 |
| hit@5 | 0.979 | 0.954 |
| MRR | 0.905 | 0.849 |
| phrase queries, hit@1 (prose / code) | 0.783 / 0.900 | 0.917 / 0.867 |
| keyword queries, hit@1 (prose / code) | 0.833 / 0.867 | 0.717 / 0.633 |
| per-query wall, median / p95 (ms) | 487 / 531 | 127 / 245 |
| index build | 0.37 s (`--no-cache`) | 16.3 s (`autoindex`) |
| node resident memory | n/a (a process per query) | 549 MB |
| index on disk | see below | 26.2 MB |



That run found two defects of webfold that this change addresses: a JSON index parsed on every call (a query cost about 0.5 s, more than re-reading the files) and ranking that ignored word order (phrases on prose 0.783 against xerj's 0.917). Its limits (one corpus, lexical only, queries cut from the corpus, xerj auth on with the disk-flood watermark off, the resume-journal pitfall) apply to the 2026-11-13 run too, and are listed above.
