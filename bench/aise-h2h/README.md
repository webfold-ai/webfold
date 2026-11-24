# Webfold vs aise; command comparison with Orca

Task: `benchmark-webfold-vs-ai-hXIWWLN9e8HUTAGSaHT4j`.
Measured 2026-11-15. This follows the xerj lane's **overlapping job only** rule:
rank local files/sessions for text queries. It does not pretend a session-history
index, a generic folder search, and a live workspace controller are one product.

## Versions and data

- aise **1.0.0**, stable PyPI wheel, installed into uv's cache, not global PATH.
  SHA256 `839d83d1cdcdc47cc491140a8fa5415d2205bab5260d97983458faa19c6cb266`.
- Webfold `v0.1.0`, existing release binary, SHA256
  `0ef609fb02486990613ff743c157a19992280b8770c7bab15d0892d659c3dd4e`.
  Exact build commit is not independently established; the version alone is not
  a reproducible build pin. No engine changes or tuning during this experiment.
- Orca app **1.4.190**, runtime available, public `orca-ide` CLI.
- Corpus: **200 synthetic Claude-format sessions, 2,000 messages, 808,645 bytes**.
  Each session contains ten randomly assigned public Rust/documentation lines,
  alternating user/assistant. They are NOT real conversations. Source:
  [ahundt/ai-session-search](https://github.com/ahundt/ai-session-search), commit
  `9dcf1fafa72a062bce0ba38569525c8ca0233fd0`, Apache-2.0. Attribution applies to
  short source fragments in the query manifest. Source main identifies itself as
  1.1.0-rc.1; it supplies **fixture text only**, not the tested aise implementation.
- No private transcript roots, integration installation, MCP registration, or
  instruction-file edits. All nine providers explicitly configured: Claude points
  only to generated fixtures; other eight disabled. Isolated HOME/config/data/cache.

## Protocol

Select 2,000 distinct 60–240-character lines with at least nine words, from sorted
`.md`/`.rs` public files; shuffle with seed 117. Forty sessions supply one selected
message each, producing a four-word original span and three random words: **80
queries**, three repetitions each. Gold is every session containing that phrase
or all three terms **within one original message**. No relevance model or manual
judgment is claimed. No optimization used these queries.

Both arms use the same raw transcript files. Webfold indexes JSONL text; aise
parses transcripts into its own index and derives session metadata. This is an
out-of-the-box workflow comparison, not a comparison of identical tokenizers.

- Webfold: `folder-search DIR QUERY -n 10`, deduplicate passages to session IDs.
- aise: `search QUERY --limit 10 --format json --index-refresh existing-only`.
  Normalize `provider_session_id` / `claude:ID` to the same session IDs.
- Randomize query and arm order. Measure subprocess wall time, including startup
  and capturing stdout, excluding result normalization/scoring; no index refresh during timed queries. Both indexes warmed.
- hit@1, hit@5, reciprocal rank over the returned top-ten session list. These are
  **80 independent queries**, not 240 independent quality judgments.
- Linux x86_64, kernel 6.12.113, 16 logical CPUs, shared laptop. End-of-run load
  average 4.82 / 3.16 / 2.13. Not pinned; no cold-cache or service/MCP latency claim.

## Results

| Same 80-query job | Webfold folder-search | aise session search (baseline) |
|---|---:|---:|
| hit@1 | **1.0000** | 0.8125 |
| hit@5 | **1.0000** | 0.9875 |
| MRR@10 | **1.0000** | 0.8833 |
| phrase hit@1 | 1.000 | 0.975 |
| keyword hit@1 | 1.000 | 0.650 |
| warm CLI query p50 | **4.63 ms** | 102.32 ms |
| warm CLI query p95 | **5.90 ms** | 141.28 ms |
| query-process peak RSS, median of 10 samples | 8,484 KiB | 32,798 KiB |
| saved index bytes | 372,552 | 3,137,536 SQLite + 0 WAL |
| initial build | 13.29 ms, includes first query | 1,530.83 ms, full reindex |

Webfold is about **22.1× faster at median CLI latency on this small fixture**.
aise does substantially more provider-aware normalization/indexing. Do not use
this build-time ratio as a like-for-like pure indexing comparison.

Why aise loses some keyword rows: session relevance can aggregate evidence from
multiple messages, titles and metadata; this test's gold requires all terms in a
single source message. Aise's phrase row is much closer. This experiment does not
show that it loses at natural-language session recovery, file reconstruction,
provider parsing, human-sender attribution, or millions-of-messages scaling.

Raw measurements: [results](results/2026-11-15.json), [resource/workflow supplement](results/2026-11-15-supplement.json),
[queries and gold IDs](results/queries-117.json).

## Commands: which tool for which job?

| Task | Webfold | aise | Orca public CLI |
|---|---|---|---|
| Ranked search over arbitrary local text | `folder-search DIR QUERY` | Session sources only; no generic arbitrary-folder index in this test | No ranked content-search command in inspected help |
| Search recorded coding sessions | Raw JSONL file search; no provider normalization here | `search QUERY`; `messages search QUERY` | `terminal read` reads live managed terminal output, not the same index |
| Filter user turns/provider/time | No typed session filters in folder-search | `messages search --role user --provider claude --since ...` | Not an equivalent recorded-message filter |
| List sessions / inspect one | Folder paths, not typed sessions | `list`; `show SESSION_ID`; `messages get SESSION_ID` | `worktree ps`; `terminal list/show/read` for live state |
| Recover edited-file history | Raw matching text only | `files history`; `files extract --restore` (documented; not exercised) | No equivalent in inspected command surface |
| Resume a recorded provider session | No session-resume command in folder-search | `resume SESSION_ID` (documented; not exercised) | Create/send to a live agent terminal; different state/ownership |
| Send input / control live terminals | No Orca terminal-control API | No live PTY-control API in tested command surface | `terminal create/send/read/wait/stop` |
| Manage worktrees and agents | Not folder-search's job | Not the session index's job | `worktree create/ps/set`; orchestration commands |
| Fetch/extract web pages | `fetch`, `scrape`, `crawl` | Not aise's job | Browser automation commands; not the same extraction pipeline |

**Measured workflow checks:** aise indexed/listed all 200 fixtures; selecting the
first session's user messages returned exactly five. Orca created an isolated
benchmark terminal, printed a known canary, read it, accepted a second input and
returned its acknowledgment. An absent canary remained absent. No other terminal
received input.

Seven reads of that already-running synthetic Orca terminal took **6,784.71 ms
median end-to-end** with this installed CLI/app. This includes CLI startup and
app/runtime RPC; it is **not** a ranked search latency and is not in the search
speedup. No diagnosis of that overhead was attempted. `terminal close` returned
`tab_not_found`; subsequent list confirmed no benchmark terminals remained, and
worktree-scoped stop found zero. This observed CLI lifecycle error is retained,
not hidden as a successful close.

**Practical conclusion:** Webfold wins this raw-text retrieval lane. aise adds the
session-aware recovery layer Webfold's folder search does not have. Orca provides
live control neither search command replaces. A useful combination is aise for
past context, Webfold for arbitrary corpus retrieval, and Orca for acting on the
currently running work.

## Controls and harness tests

- Nonexistent unique query returns **zero results in both engines**.
- Gold/source-session presence guaranteed by fixture construction; returned IDs
  checked against corpus IDs in the current harness.
- Five normalization/scoring unit tests pass. Mutation: remove `claude:` prefix
  normalization → intended helper test fails (one failure, exit 1); restore →
  five pass. An initial exploratory run had this normalization defect and is
  excluded; its incorrect zero aise scores are not published as results.
- Baseline repository `14baf8a` has no aise harness tests; this lane adds **5 passing
  tests**. No Rust source changed, so new-lane Clippy is **not applicable**, not a
  claim that the repository's Rust workspace was linted.

## Reproduce

```sh
git clone https://github.com/ahundt/ai-session-search.git /YOUR/CACHE/aise-source
git -C /YOUR/CACHE/aise-source checkout 9dcf1fafa72a062bce0ba38569525c8ca0233fd0
uv tool run --from ai-session-search==1.0.0 aise --version
# Locate that cached standalone aise executable; do not install integrations.
python3 -m unittest discover -s bench/aise-h2h -p test_helpers.py -v
python3 bench/aise-h2h/run.py \
  --source /YOUR/CACHE/aise-source --scratch /YOUR/CACHE/FRESH-aise-run \
  --aise /PATH/TO/aise --webfold /PATH/TO/webfold --queries 40 --repeats 3
# For resource checks, create an OWN Orca terminal that prints
# ORCA_AISE_SYNTHETIC_CANARY_117, then supply its handle:
python3 bench/aise-h2h/supplement.py --scratch /YOUR/CACHE/FRESH-aise-run \
  --aise /PATH/TO/aise --webfold /PATH/TO/webfold --orca-terminal term_YOURS
```

Do not reuse scratch for a cold build measurement. Do not point provider paths at
real history without explicit authorization. Scratch artifacts remain local and
are not required to be committed. A larger, multi-provider, human-labelled corpus
and persistent MCP/service comparisons are future work, not results of this run.
