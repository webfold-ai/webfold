# Reconciling the three search tracks: the engine registry, the iotaDB local index, and the H2H benches

**Date:** 2026-11-24 · **Operately:** `reconcile-the-iotadb-h2h-2lCQZubiib2w0SiY6Usyl`
(Webfold space) · **Status:** inventory and reconciliation. **No number in this document was
measured here** — every figure carries the file or command it came from, and where the number does
not exist, this says so.

Companions already in this repository: `docs/ENGINE-RECONCILE.md` (xerj vs ours, 2026-10-24) and
`docs/ENGINE-DIRECTION.md` (the engine direction). This document is the missing third leg: **the
same reconciliation, applied to the search tracks** — the webfold engine registry, the iotaDB local
index, and the head-to-head benches that compare them.

---

## 0. Why this document exists

Three tracks use the words *planner*, *query*, *engine* and *benchmark* for different things, and
they have never been reconciled against each other:

| track | what it actually is | where it lives |
|---|---|---|
| **A — the webfold search core** | question → plan → compile → execute, plus an engine registry of web backends | branch `yokoszn/crw-search-query-plan` in this repo |
| **B — the engine registry plan** | a proposal to grow the registry from the migrated engines to ~160 first-tier web backends, with capabilities, deadlines, a breaker and family-diverse selection | the pasted plan; it states *"I changed no files"* |
| **C — the iotaDB local index** | `iotadb::query_plan` over the LXS3 BM25 segment, benchmarked head-to-head against tantivy, lucene, quickwit, helixdb, omnigraph (and, elsewhere, seekstorm) | `webfold-ai/iotadb`; lanes under `crw-h2h/wsb/lanes/` |

Track B was written as if track A did not exist. It does. That is the single most useful finding
here, and it is why B must be re-based before it is executed rather than merged as written.

---

## 1. What each track actually contains today

### 1.1 Track A — the webfold search core (branch `yokoszn/crw-search-query-plan`)

Read from the worktree `/home/ctown/orca/workspaces/webfold-fresh/crw-search-query-plan`:

* **The planner** — `src/search/plan/`, 12 modules, **6,698 lines**: `alias.rs` (319), `chunk.rs`
  (224), `classify.rs` (832), `compile.rs` (499), `deterministic.rs` (539), `lang.rs` (1,148),
  `llm_planner.rs` (418), `mod.rs` (238), `parse.rs` (192), `protect.rs` (933), `rake.rs` (413),
  `types.rs` (943). `mod.rs` states the frozen contract: a `Planner` turns a `PlanRequest` into a
  `QueryPlan`; a `BackendCompiler` compiles one rung for one backend; an `Executor` runs it.
  The stage table in the module header reads
  `question + flags → classify → Planner → QueryPlan → BackendCompiler → Executor → results`,
  with backends `arxiv | web`.
* **The registry** — `src/search/engine/`, **2,179 lines** across 8 files: `mod.rs` (852),
  `migrated.rs` (492), `general.rs` (223), `news.rs` (113), `code.rs` (132), `images.rs` (107),
  `tier2.rs` (170), `registry.rs` (90). `mod.rs` already carries `Capabilities`, `EngineSpec`,
  `EngineState` (with `is_cooling_down`, `record_refusal`, `record_success`), `EngineConfig`,
  `EngineRegistry` (with `effective`, `enabled_for_tab`, `select`), `UrlTemplate`.
* **The table is populated.** Engine declarations per module: general **62**, news **14**,
  code **49**, images **37**, tier2 **78** — **240 declared backends** in five tabs.
* **The migration layer** — `migrated.rs` holds the engines webfold already had, each with a saved
  answer, a golden and a test that also reads the same answer through the pre-migration path and
  requires the two to be identical.
* **Three commits are built but not pushed.** `git ls-remote origin yokoszn/crw-search-query-plan`
  returns `ebdc9f65`; the local branch carries three more: `3bfd1be1` *the registry behind the
  engines webfold already had, with goldens and a capture tool*, `e075a4d8` *the service path uses
  the query, the exact fusion, a deadline and a breaker*, `96f68507` *one job with flags — `webfold
  search` plans, compiles, runs and reranks*.

### 1.2 Track B — the engine registry plan (pasted)

Its own first line: *"I changed no files. Nothing here is measured."* Its plan is E0–E12 (foundation)
plus leaf tasks EG1–EG14, EN1–EN5, EC1–EC13, EP0–EP12, closing with EK1 (one-place lint, generated
table) and EK2 (the measurement run).

### 1.3 Track C — the iotaDB local index and the benches

* **`iotadb::query_plan` is on main** — `webfold-ai/iotadb` carries `src/query_plan/` with
  `mod.rs`, `exec.rs`, `list.rs`, `parse.rs`, `score.rs`, `topk.rs`, `tests.rs`, beside
  `src/lex_bm25.rs`. It is a *query* planner: parse a query into clauses, then execute them over an
  LXS3 BM25 segment.
* **The A/B already exists.** The engine written for the search-benchmark-game
  (`/home/ctown/projects/.agent-work/sbg-seekstorm/engines/iotadb-planner/src/bin/do_query.rs`)
  answers in two modes over **the same index**: `IOTADB_MODE=planner` → `query_plan::execute`,
  `IOTADB_MODE=exhaustive` → `Bm25Searcher::search`. Its header says the point: *"so the two can be
  measured in the same harness on the same index."* Phrase queries answer `UNSUPPORTED` because the
  LXS3 segment stores no positions — the right answer, since a superset presented as a number would
  be a wrong answer.
* **Provenance is pinned**: `engines/iotadb-planner/PROVENANCE` names `webfold-ai/iotadb` at
  `b47b48b`/`0bec3c8` (branch `yokoszn/ontology-pddl-plan`, PR #47) and the upstream protocol
  (`quickwit-oss/search-benchmark-game`, MIT).
* **A webfold-facing corpus exists** for the local index:
  `webfold-dag/eval/iotadb-code-search-corpus/manifest.v0-dryrun.json`
  (`iotadb-code-search-corpus-2026-10-10-v0-dryrun`, status
  `PENDING_RIGHTS_REVIEW_AND_FREEZE`, pinned tags, a rights record with its own sha and commit,
  task `webfold-code-search-h2h-DO7CaNntxYtEQ22rfJyid4`).

---

## 2. The reconciliation: plan task against built code

| plan task | what the branch already has | verdict |
|---|---|---|
| E2 `EngineSpec`, `Caps`, `Tab`, `Flow` | `src/search/engine/mod.rs`: `EngineTab`, `Capabilities`, `EngineSpec`, `UrlTemplate` | **built** |
| E3 config, registry, enablement | `EngineConfig`, `EngineRegistry::{effective, enabled_for_tab, set_config}`; `registry.rs` `all_engines` / `first_tier_engines` / `default_registry` | **built** (the plan's TOML subset reader is not) |
| E4 breaker with an injected clock | `EngineState::{is_cooling_down, record_refusal, record_success}` | **built in part** (state + cooldown; the plan's closed/open/half-open machine and `BreakerStore` are not) |
| E5 deadlines, in-deadline retry, abort stragglers | commit `e075a4d8`: *"the service path uses the query, the exact fusion, a deadline and a breaker"* | **built in the service path**; the plan's per-engine/global deadline split is not |
| E6 family-diverse top-K selection | `EngineRegistry::select`, `family_of`, `enabled_for_tab` | **built** |
| E7/E8/E9 move the existing engines behind the registry | `migrated.rs` + goldens; `src/search/{api,serp}.rs` as facades | **built** |
| E10 service uses the registry | `e075a4d8` | **built** |
| E11 config, `tab` in the request, iotaDB health events, breaker seeding | — | **not built** (this is where the iotaDB tie-in belongs) |
| E12 `--tab`, `webfold engines`, `engine-capture` | `3bfd1be1` mentions *"a capture tool"* | **partly built** |
| EG1–EP12 one leaf file per engine | the **table** names all 240; the leaf files and their fixtures do not exist | **not started** — and this is the bulk of the work |

**Conclusion:** the foundation wave of the plan (E0–E10) is, in substance, already built on a branch
that has not been pushed. The plan's remaining true content is the **leaf wave** (one file, one
fixture and one parser test per engine), the **config subset reader**, the **breaker machine** and
the **measurement run**. Executing B as written would rebuild what A already holds.

---

## 3. The two planners, and the two senses of "engine"

| | webfold planner (A) | iotaDB `query_plan` (C) |
|---|---|---|
| input | a natural-language question plus flags | a query string in the index's own syntax |
| output | a `QueryPlan` of rungs, each with a trace and a provenance record | a clause plan over one BM25 segment |
| backends | `arxiv \| web` (`BackendCompiler` → `CompiledQuery.backend`) | the LXS3 segment, executed in-process |
| purity | a planner never touches the network | pure function over the segment |
| failure surface | `QueryPlan::validate` refuses a plan over `HARD_MAX_SEARCHES` | phrase queries are `UNSUPPORTED` (no positions stored) |

They are **not competitors**: one plans a *web* query, the other plans an *index* query. The
reconciliation point is that **neither names the other as a backend**. If a local index is ever to
answer a webfold question, it needs a third `BackendCompiler` and its own `backend` string in
`CompiledQuery.backend` — the seam the plan calls out is real, and it has exactly two implementors
today (`arxiv`, `web`).

### The two senses of "engine" — and the naming rule

* **backend** (registry `EngineSpec`): a web service webfold asks, with a URL template, a parser and
  capabilities. 240 declared.
* **index engine** (sbg lane `engines/`): a program that answers BM25 commands over an index —
  tantivy, lucene, quickwit, helixdb, omnigraph, `iotadb-planner`, `iotadb-exhaustive`, seekstorm.

The two live in different tables in different repos and are never compared. The one place they meet
is `docs/ENGINE-RECONCILE.md`, which already records the duplication that matters:
`webfold::postings` and `iotadb::lex_bm25` are **two copies of the same BM25**, and
`iotadb::{vector, mrl, matryoshka, lsh, graph_vec}` exist but are **not exposed by webfold**.

**Rule to adopt:** in every table, doc and commit message from now on, say **backend** for a web
service and **index engine** for a local BM25 program. "Engine" alone is ambiguous across these
three tracks and is the cheapest way to make two unrelated numbers look comparable.

---

## 4. The measurements that exist — and what they may not be compared with

### 4.1 The H2H lane (our box, our corpus slice)

`crw-h2h/wsb/lanes/search-benchmark-game/RESULTS-H2H.md`, dated 2026-10-06/07, Operately
`webfold-competitive-and-DYIWjPYAr6HHVKixx6VbSg`. Single-run, best-of-10, **including the harness
round trip**:

| Engine | COUNT p50 | COUNT p90 | COUNT p99 | TOP_10 p50 | TOP_10 p99 | Index (MB) | Label |
|---|---:|---:|---:|---:|---:|---:|---|
| tantivy-0.26 | 26 µs | 45 µs | 228 µs | 35 µs | 245 µs | 45 | REAL |
| lucene-10.4.0 | 38 µs | 58 µs | 115 µs | 47 µs | 225 µs | 41 | REAL |
| iotadb LXS3 (G2b-1) | 183 µs | — | — | 236 µs | — | 40.5 | REAL (**consumed** from `webfold-ai/iotadb#4`, not re-measured in the lane) |

Unmeasured in that lane, with the reason recorded: quickwit (file and S3 cold start), helixdb,
omnigraph, the synthetic traversal lane.

### 4.2 The upstream search-benchmark-game results (vendor hardware, full English Wikipedia)

`/home/ctown/projects/.agent-work/sbg-seekstorm/results.json` — the upstream file, last updated by
the vendor's own commit *"Updated benchmark with SeekStorm 1.0.0, Lucene 10.3.0-bp, Tantivy 0.25"*,
on the vendor's machine (ThinkPad P1 Gen 6, i7-13700H), 4.1 M documents. Best of 10, in ms:

| command | tantivy-0.25 | lucene-10.3.0-bp | seekstorm-1.0.0 |
|---|---:|---:|---:|
| COUNT ("the") | 30 – 86 | 38 – 164 | 113 – 135 |
| TOP_10 ("the") | 1.17 – 1.41 | 0.88 – 1.08 | 0.12 – 0.16 |
| TOP_10_COUNT ("the") | 11.99 – 14.10 | 19.56 – 22.37 | **0.116 – 0.161** |

**Two cautions that must travel with this table.** First, the seekstorm column is **the vendor's
measurement on the vendor's hardware** — it is not our number and not a claim we may publish as
ours. Second, the same command ("COUNT") is 30–86 ms here and 26 µs in §4.1: **three orders of
magnitude apart**, because the corpus (4.1 M documents vs our slice) and the machine differ. No
number from §4.2 may be placed in a column beside a number from §4.1, and no seekstorm number from
§4.2 may be placed beside our iotadb number from §4.1.

### 4.3 Planner quality (the arXiv arm)

`crw-h2h/results/arxivqa-plan-quality.json` — 191 questions (alphaXiv `all_train.json`), the
measurement is *"plan quality (not recall): the gold paper's own title words against the terms each
arm asks for"*:

| arm | gold_term_recall_strict | gold_term_recall_anchor | terms_per_strict_query | answered |
|---|---:|---:|---:|---:|
| linguistic | 0.1123 | 0.0580 | 5.13 | **0** |
| rake | 0.1127 | 0.0580 | 5.19 | **0** |
| stopword | 0.1125 | 0.0577 | 8.15 | **0** |

The three term-extraction strategies are indistinguishable (0.1123 / 0.1127 / 0.1125) and the
absolute value is low, with **no question answered**. This is the shared quality baseline for both
tracks: the registry plan's "quality not worse than the baseline" gate is measured against this on
the arXiv side.

### 4.4 The web arm's quality harness

`src/search/eval.rs` (track A) scores `ndcg10`, `mrr`, `recall20` and `hit10` over labelled queries
whose `relevant` field is a list of **URL substrings**. Its own header is the honest reading:
*"The labels are authored, small and binary; they show whether a change moved quality, not an
absolute truth about the web."* The registry plan cites exactly this harness for its gate.

### 4.5 The comparability rule

> A number may only be compared with a number from the same corpus, the same hardware, the same
> suite and the same harness version. Across the tables above, that holds **only within** a table.

---

## 5. The conflicts, and how each resolves

| # | conflict | resolution |
|---|---|---|
| **C1** | "engine" names two different things in three tracks | rename in tables and docs: **backend** (web service) vs **index engine** (local BM25 program). No code change; a docs-and-commit-message rule |
| **C2** | two planners, neither naming the other; `BackendCompiler` has only `arxiv` and `web` | they plan different things and stay separate. If a local index is to answer a webfold question it becomes a **third compiler** with its own `backend` string — a decision, not a refactor (§6, D1) |
| **C3** | the plan's E0–E10 foundation is already built on an unpushed branch | **re-base the plan on the branch** before executing it; mark E0–E10 built with the file and line that proves each; keep the leaf wave, the config reader, the breaker machine and the measurement run |
| **C4** | seekstorm is measured only by its vendor, on its hardware, and has never met iotadb on ours | the "own BM25 vs tantivy vs seekstorm" decision has **no evidence on our hardware**. This is the largest open measurement in the portfolio (§6, D1) |
| **C5** | the plan's latency gate uses a 20 s p95 and a 388 ms figure from a scope doc, while the service path already has a deadline and a breaker | the gate must be re-measured **against the built service path**, not against the hypothesis; the hypothesis stays labelled as one |
| **C6** | the plan's "quality not worse than baseline" gate sits on a weak baseline | the web arm has `eval.rs`; the planner arm has arxivqa at 0.112 and 0 answered. Both must be reported **together**, or the reader will read a stable web number as evidence that the planner works |
| **C7** | the iotaDB local index has a webfold-facing corpus, but it is frozen pending rights review | the corpus is `PENDING_RIGHTS_REVIEW_AND_FREEZE`; no code-search H2H number may be published from it until the rights record clears |
| **C8** | `webfold::postings` and `iotadb::lex_bm25` are two copies of the same BM25, and iotaDB's vector faces are not exposed by webfold | already recorded in `docs/ENGINE-RECONCILE.md`; this reconciliation adds the *measurement* half — the two copies are not yet measured against each other on the same index |

---

## 6. The decisions the owner still owes, each with the evidence it needs

| # | decision | the evidence it needs |
|---|---|---|
| **D1** | the local index: build iotadb's LXS3 + `query_plan` into webfold as a third backend, adopt tantivy, or adopt seekstorm | one run on **our** box, one corpus slice, one harness: `tantivy-0.26`, `lucene-10.4.0`, `iotadb-planner`, `iotadb-exhaustive`, `seekstorm-1.0.0`; plus the quickwit S3 cold start, still UNMEASURED since 2026-10-07. The harness exists (`lanes/search-benchmark-game/box/run.sh`, `ITER=5`); the seekstorm engine must be added to the lane |
| **D2** | does the ~160-strong first tier ship at all | capture reachability per engine from our host, using the capture tool already on the branch; the plan's own rule — an engine with no healthy fixture is **not** registered |
| **D3** | the latency target | re-measure p50/p95 on the built service path with the deadline and breaker in place, against the current join-all behaviour, on the same 100-query set and host |
| **D4** | land or hold track A | three commits (`3bfd1be1`, `e075a4d8`, `96f68507`) are built, verified in three `crw-h2h/verify-p*` worktrees, and **unpushed** (remote head `ebdc9f65`) |
| **D5** | one quality story | publish the web arm (`eval.rs`: nDCG@10, MRR) and the planner arm (arxivqa: gold-term recall) with their corpora named; the second is 0.112 with 0 answered, and that is the number a buyer will ask about |
| **D6** | the local-index corpus | clear the rights review, or publish the code-search H2H on a corpus whose rights record is finished |

---

## 7. One reconciled order

| step | what | why this order |
|---|---|---|
| **R0** | land track A's three commits (D4) | everything else is re-based on them; they are verified in three worktrees and unpublished |
| **R1** | re-base the registry plan on the branch: mark E0–E10 built with file:line receipts, keep the leaf wave, the config reader, the breaker machine, the measurement run | do not rebuild what exists |
| **R2** | one H2H run on our box, no new code: add the seekstorm engine to the lane, run `tantivy-0.26`, `lucene-10.4.0`, `iotadb-planner`, `iotadb-exhaustive`, `seekstorm-1.0.0` on one corpus slice; also run the quickwit S3 cold start | D1 is the decision with no evidence; the harness exists |
| **R3** | capture reachability for the first tier with the capture tool on the branch | the plan's own ship rule: no healthy fixture, no registration |
| **R4** | re-measure the latency gate against the built service path (deadline + breaker) on the same query set and host | the 20 s p95 is a hypothesis; the built path may already beat it |
| **R5** | publish both quality numbers together — web (`eval.rs`) and planner (arxivqa) | a reader who sees one without the other will over-read it |
| **R6** | then decide D1 (the local-index backend) with R2's numbers in hand | the decision needs the measurement, not the plan |
| **R7** | then decide D2 (does the first tier ship) with R3's reachability in hand | same rule: the decision needs the evidence |

**What this document does not claim:** no seekstorm number of ours; no quickwit number; no
iotadb-planner-versus-exhaustive number (both modes exist, the run does not); no p95 for the built
service path; the plan's 20 s and 388 ms remain the scope doc's hypotheses.

---

## Appendix — where every number in this document came from

```
# track A, the branch
git ls-remote origin yokoszn/crw-search-query-plan        # ebdc9f65 — the remote head
git -C crw-search-query-plan log --oneline -5               # 96f68507, e075a4d8, 3bfd1be1, ebdc9f65
wc -l crw-search-query-plan/src/search/plan/*.rs            # 12 modules, 6,698 lines
wc -l crw-search-query-plan/src/search/engine/*.rs          # 8 files, 2,179 lines
grep -c "EngineSpec::" crw-search-query-plan/src/search/engine/{general,news,code,images,tier2}.rs
                                                          # 62 / 14 / 49 / 37 / 78 = 240 declared backends

# track C, the local index
gh api /repos/webfold-ai/iotadb/git/trees/HEAD?recursive=1 | grep query_plan
                                                          # src/query_plan/{mod,exec,list,parse,score,topk,tests}.rs
head -30 /home/ctown/projects/.agent-work/sbg-seekstorm/engines/iotadb-planner/src/bin/do_query.rs
cat  /home/ctown/projects/.agent-work/sbg-seekstorm/engines/iotadb-planner/PROVENANCE

# the measurements
crw-h2h/wsb/lanes/search-benchmark-game/RESULTS-H2H.md      # §4.1 table and the UNMEASURED list
/home/ctown/projects/.agent-work/sbg-seekstorm/results.json # §4.2 table (vendor machine, full Wikipedia)
crw-h2h/results/arxivqa-plan-quality.json                  # §4.3 table
crw-search-query-plan/src/search/eval.rs                    # §4.4 metric definitions
crw-h2h/verify-p3/webfold-dag/eval/iotadb-code-search-corpus/manifest.v0-dryrun.json
                                                          # §1.3 corpus and its rights status
```
