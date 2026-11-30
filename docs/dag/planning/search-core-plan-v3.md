# Search core, part three — the delegation plan

**Date:** 2026-11-23. **Branch:** `yokoszn/crw-search-query-plan` (PR webfold-ai/webfold#190).
**Operately:** `crw-h2h-pin-fastcrw-crw-a-HvHhyUL7Yyh4m9Id9KeoJd` and the four parts below.
**Who implements:** pi agents (the `minimax` provider, `MiniMax-M2.7` / `MiniMax-M3`). Claude
plans, dispatches and reviews; it does not write the code.

## Where the work stands

The search core is built and measured (PR #190, `9b180abb`):

- the planner (`src/search/plan/`) with three deterministic arms and one LLM arm,
- the engine registry (`src/search/engine/`) with 240 engines over 10 tabs,
- the pipeline (`src/search/pipeline.rs`): plan → compile → execute → rerank → fuse,
- the exact fusion (`src/rrf.rs`): fixed-point integers, two channels, a pruning that never
  changes the answer,
- the compiler that sends an expression as written.

What is **not** done is the part that makes it a product rather than a library: the CLI is still
five entry points, the service path still ignores the query when it fuses, the meta search still
lets a blocked engine set the p95, the existing engines are not yet behind the registry, and the
numbers the owner asked for (the full 191-question run, the fourth planner arm, the p95) are not
yet measured.

## The four parts, and who owns which files

The file sets are disjoint. No part edits a file another part owns. Where a part needs a change
in a file it does not own, it writes the request down and moves on — the orchestrator applies it.

| Part | Task | Files owned | Model |
|---|---|---|---|
| **P1** | the CLI: one job, flags not subcommands | `src/cli/search.rs`, `src/main.rs` (the `search` arm only) | MiniMax-M2.7 |
| **P2** | the service path: deadline, breaker, exact fusion | `src/search/service/*.rs`, `src/search/consensus.rs` | MiniMax-M3 |
| **P3** | the registry behind the existing engines, goldens, the capture tool | `src/search/engine/*.rs`, `src/serp.rs`, `tools/webfold/engine_capture.py` | MiniMax-M2.7 |
| **P4** | the experiment: 191 live questions, the LLM arm, the p95 | `examples/arxivqa_planner_arms.rs` (webfold), `lanes/crw-h2h/harness/*` (web-search-bench) | MiniMax-M2.7 |

Order: **P3 → P2 → P1 → P4**. P3 first because P2's selection policy reads the registry;
P2 before P1 because the CLI's flags expose the service path's behaviour; P4 last because it
measures what the other three changed.

The parts run **sequentially** on one branch. They are disjoint, so they could run in parallel,
but the crate is one crate and one `Cargo.lock`: parallel agents would spend their time fighting
the build slot, and a broken build in one part would poison the next.

## The rules every part works under

These are the repo's rules (`AGENTS.md`, `caretaker/docs/rust-implementation-spec.md`), and they
are not negotiable per agent:

1. **No new crate.** `Cargo.toml` and `Cargo.lock` do not change. If a part believes it needs a
   dependency, it does not add one: it says so in its report and implements it in-repo.
2. **Rust edition 2024**, `cargo fmt` style as the repo has it (the repo is formatted with a
   different rustfmt than the local one — do **not** reformat the tree; format only the files you
   touched, and if `cargo fmt --check` disagrees with a file you did not touch, leave it alone).
3. **Every new behaviour needs a test, and every test needs a negative control**: a test that
   fails when the behaviour is removed. State which mutation turns it red.
4. **No live call in a test.** An engine's parser test runs over a saved fixture. A test that
   reaches the network is a test that will be red tomorrow.
5. **The structural perimeter**: a file is at most 1,500 lines and a directory holds at most 12
   `.rs` files. `src/search/plan/` is already at 12 — a new file there needs a merge, not an
   addition. `src/search/` is at 12 as well. `src/cli/` is over the ceiling already (13) — do
   not make it worse.
6. **The commit identity**: `Claude Sonnet 5.5 <noreply@anthropic.com>`. Never another name.
7. **Every commit message carries the Operately task id** of the part.
8. **The working tree is the only place to write.** No `/tmp`, no `~/projects/planning`.
9. **Never push.** The orchestrator pushes and opens the PR.
10. **A number without an evidence row does not exist.** If a part claims a number, the row that
    produced it is committed with it.

## What each part must deliver

### P1 — the CLI

`webfold search <query>` becomes one job with flags:

| Flag | Meaning |
|---|---|
| `--planner none\|stopword\|rake\|linguistic\|llm` | which planner; `none` is verbatim |
| `--tab general\|news\|code\|images\|…` | which tab of engines |
| `--budget N` | the cap on backend requests (default 4, max 8) |
| `--plan-only` | print the plan and the compiled expressions, no network |
| `--trace` | the full trace, every decision the planner made |
| `--rerank` / `--no-rerank` | the reranker on or off (on by default) |
| `--rerank-query plan\|question` | what the rerank compares against |
| `--answer` (+ `--pages --passages --llm --model`) | read the pages and answer |
| `--lang xx` | the language hint |
| `--engines`, `--profile`, `--consensus`, `--count`, `--backend`, `--corpus` | the existing flags |

The four old entry points (`ask`, `arxiv search`, `serp`, `search-eval`) **keep working** — they
become thin wrappers over the flags. Back-compat is a promise to callers, not a preference.

*Acceptance:* the flag path and the legacy path produce the same JSON shape for the same query;
`webfold ask "q"`, `webfold arxiv search "ti:attention AND au:vaswani"`, `webfold arxiv get <id>`,
`webfold serp --file <html>`, `webfold search-eval` all still run; the CLI controls gate
(`tools/webfold/cli_controls.py`) is clean.
*Negative control:* a flag that changes the plan changes the output — e.g. `--planner stopword`
and `--planner rake` give different compiled expressions for the same question, and a mutation
that ignores the flag turns the test red.

### P2 — the service path

1. `fuse_and_rank` takes a query and **ignores it** (`_query`). It must use it: the reranker
   scores the candidates against it, and the score is what the answer is ordered by.
2. The fusion is the exact one (`src/rrf.rs::rrf_fuse_exact`): fixed-point integers, two channels,
   a pruning that never changes the answer. The report says how much was read and how much was
   skipped.
3. The meta search gets a **per-engine deadline** and the registry's **circuit breaker**, so a
   blocked engine cannot set the p95. This is the measured defect: the meta search's median was
   387.7 ms on one engine and 4,101.2 ms on the profile, with a p95 of 20,023.3 ms — the
   difference is the blocked engines, not the work.
4. The **selection policy** over the enabled engines: top-K, one per family, so enabling fifty
   general engines does not multiply the latency and the ban risk.

*Acceptance:* the synthetic deadline test — a fake fetcher that hangs forever; the total stays at
or below the global deadline plus a small margin — with the negative control (removing the
timeout turns it red); the meta-search latency re-measured on the same host with the same query
set as the baseline; quality not worse than the baseline on the same set.
*Boundary to record:* the engines that are captcha-blocked from this host (DuckDuckGo answers
with a captcha, Ecosia with an empty page, Bing with a decoy results page) cannot be measured
here. Say so; do not report a number for them.

### P3 — the registry behind the existing engines

One engine is one place: the spec, the capability metadata, the parser, the fixture. Migrate the
engines webfold already has behind `src/search/engine/` with **byte-identical output**, and prove
it with a golden per engine (the same query gives the same results before and after).

The **capture tool** (`tools/webfold/engine_capture.py`) records one real answer per engine, so
the parser test runs over a saved fixture and never against the live engine. It is the thing that
makes the rest of the registry testable at all.

*Acceptance:* a golden per migrated engine; a parser test per engine over its fixture; the
capture tool runs here and writes a fixture.
*Boundary to record:* the engines captcha-blocked from this host are deferred, so the shipped
count is lower than the registry's 240. The registry's size is a scope, never a reachability.

### P4 — the experiment

1. The **full 191-question live run** with the three adapters of one API — direct arXiv, the
   `arxiv-search` MCP, the webfold tool — same budget, same host, scored by fastCRW's own
   `bench/arxivqa/score.py`. The three clients of one API are the comparison worth making.
2. The **fourth planner arm** (`llm`) in the harness. If no LLM endpoint is reachable, say so and
   name the boundary. Do not fake it, and do not report a number for it.
3. The **p95 re-measurement** on the reconstructed 100-query set: current `main`, a single engine,
   and the new path — quality (nDCG@10 and MRR from `eval.rs`), speed (median, p95) and the
   baseline, all on the same set and the same host.

*Acceptance:* three columns for every claim; an evidence row for every number; the p95 bounded
by the global deadline plus overhead rather than by the slowest engine, with quality not worse
than the baseline on the same set.
*Known boundary:* arXiv rate-limits this host (HTTP 429 even for a trivial query), so the live
run is at the mercy of the API. The requests go through the shared 3.2 s slot, and a 429 is
recorded as a 429, never as an empty answer.

## How the orchestrator verifies

After each part:

1. `cargo-slot test --lib --no-default-features --features native,osint,secrets <the part's filter>`
   — the part's own tests, plus the whole crate: **1987 passed / 90 failed** is the baseline
   (the 90 are the base's own layout/render/pdf/cdp failures, in modules this work does not
   touch; the base run was measured in a worktree of `origin/main` and the sorted failure lists
   are identical).
2. `cargo-slot clippy -p webfold --lib --no-deps --no-default-features --features native,osint,secrets -- -D warnings`
   — nothing new; the base's own error in `src/arxiv/atom.rs` is there in `origin/main` too.
3. The structural perimeter: no new violation (`src/search/plan` at 12, `src/search/` at 12,
   `src/cli/` already over — do not make it worse).
4. `git diff <base> --stat -- Cargo.toml Cargo.lock` — empty.
5. The part's own acceptance, read against the diff, not against the agent's report.

The orchestrator reviews the diff and pushes. The agent's report is evidence, not the verdict.
