# The search roadmap: from acquisition to a credible incumbent alternative

Status: **gap analysis and plan, 2026-11-17.** Operately task
`search-roadmap-the-gap-is-EYhMyDSafe27CGo7PlTmGg` (Webfold space). Companions:
`docs/SAAS-BOUNDARY.md` (the self-host/SaaS split) and
`docs/EVENT-PLANE-UPSTREAM-REVIEW.md` (the upstream list).

Enforced by `tests/search_platform.rs`.

---

## 0. The answer, in one paragraph

**Most of the experimentation platform already exists — in pieces, in three repos, wired
to nothing.** The MLflow-analogue is `iotadb::experiment` (runs, params, metrics,
artifacts, lineage, compare). The manifest-driven DAG runner is `iotadb::workflow`. The
stage traces are `iotadb::trace_sink`. The significance testing — the thing `ranx` would
be bought for — is **`statfold`** (Welch/paired *t*, exact McNemar, bootstrap CI, and a
`Gram` with exact merge/unmerge so k-fold and leave-block-out need no rows). The
retrieval metrics are `webfold::search::eval`. The fusion is `webfold::search::consensus`
(RRF, index-family aware). The artifact store is `lorelake`. **What is missing is one
thin layer: a retrieval stage graph that writes runs into iotaDB, freezes captures, and
replays them.** Not six subsystems. One.

Against that, three things are true and uncomfortable:

1. **The retrieval baseline is 0.277 nDCG@10**, and **two of the four engines answer
   0 of 41 queries** from datacentre egress. The scraped free HTML engines are not a
   production source.
2. **The corpus has no document/version model.** The exad scaffold — the crate left
   deliberately empty for "the declarative derived-state engine" — still has no engine in
   it, and `docs/dag/` is docs, eval and proof with no `src/`.
3. **The vector face is RAM-only** in iotaDB, so a dense index cannot yet be a durable
   stage output.

---

## 1. What we already have

Read, not assumed. Paths are in the repo named.

### 1.1 The experimentation platform — the "MLflow stuff lying around"

| The platform needs | We have | Where |
|---|---|---|
| Run tracking: params, metrics, tags, per-step curves, run comparison, lineage | **`iotadb::experiment`** — "the fold-shaped answer to MLflow / ClearML / W&B / Aim / ZenML / ModelDB / ORMB". A run is a keyed append-only fold; `log_metric`, `log_param`, `get_metric_series`, `compare_runs`, `lineage`; `ArtifactRef` with content-hash lineage; a model registry; **"each step IS a run, chained by parent"** (the pipeline/DAG step model). | `iotadb/src/experiment.rs` |
| The dashboards it feeds | `bedrock::ui::dashboard` — a 30-panel renderer fed by `to_query_result`, with SSE `livewatch`; `opsfold` as the pipeline orchestrator | referenced from `experiment.rs` |
| Artifact store / data versioning | `iotadb::Lorelake` — DVC/Oxen-style dataset and model versioning; content-hash refs; `commit_indexed`, `seal_to_dir`/`load_from_dir` | `iotadb` |
| Manifest-driven batch runner, resumable, with replay | **`iotadb::workflow`** — `ack`, `api`, `engine`, `o1`, `replay`, `store`, `timer` | `iotadb/src/workflow/` |
| Stage traces | **`iotadb::trace_sink`** — a `TraceNode` is one content-addressed ref with a **Lex** segment (which field holds this token) and a **Time** segment (temporal range as a zone map, so a window query prunes on the TOC before reading a byte). Per-node refs make a re-commit idempotent. | `iotadb/src/trace_sink.rs` |
| The durable event log | `iotadb::event_log` / `events_http` — a global `rev` per table, `read(since)`, idempotent by `(stream, id)`, `append_retrying` | `iotadb` |
| OpenTelemetry | `iotadb::otlp` | `iotadb` |
| SQL | `iotadb::sqlexec` / `sqlite`; Postgres wire in `iotadb-server` | `iotadb` |
| A Meilisearch-compatible search surface | `iotadb::meili` | `iotadb` |
| **Statistical comparison** — the `ranx` substitute | **`statfold`** — zero dependencies, `#![forbid(unsafe_code)]`, Apache-2.0. `infer`: Welch *t*, one-sample/paired *t*, Wilson, **exact McNemar**, χ² independence, **seeded bootstrap CI**, every result carrying n, method and an interval. `gram`: OLS/ridge with **exact merge/unmerge ⇒ k-fold and leave-block-out without rows**. `sketch`: DdSketch quantiles, exact merge/unmerge (p50/p95). `moments`: Welford + Chan, chunk-parallel. `par`: deterministic parallel fold. `rng`: SplitMix64. | `Ptyktos/research/statfold` (publish = false) |
| Object storage | the lorelake / iotalake S3 gateway | iotadb / hosting-runtime |
| Parquet result tables | `webfold::sink::parquet` and `::iceberg` | webfold |

### 1.2 The retrieval stack — already in webfold

| Piece | Where | Note |
|---|---|---|
| The search surface | `src/search/mod.rs` — "engines, independent-index consensus, passage ranking and answers, retrieval metrics" | 9 modules, ~190 KB of source |
| Engine adapters | `src/serp.rs` (Baidu, Bing, DDG, Ecosia, Google, Yandex) + `src/search/api.rs` (wikipedia, openalex, arxiv, hn, crossref) | JSON/Atom engines need no CSS selectors and no bot evasion |
| **Index families** | `src/search/consensus.rs` — DDG/Yahoo/Bing are one vote, Ecosia/Google/Startpage are one vote; RRF with k = 60 | "Several engines are not several opinions" |
| Passage ranking and cited answers | `src/search/answer.rs` — BM25 over passages (via **`iotadb_bm25`**, the one formula), weighted by how many independent families returned the source, then re-selected with MMR; `quick_answer` quotes verbatim; `check_citations` tests each `[n]` | |
| Retrieval metrics | `src/search/eval.rs` — nDCG@10, MRR, recall@20, hit@10 over URL-substring slots | |
| The eval loop | `src/cli/search.rs` — `webfold search-eval --queries <labelled.json>` with `--profile web\|tech\|academic\|all`, reporting consensus and per-engine, and how often each engine actually answered | |
| The labelled set | `tests/data/search-eval-queries.json` — **41 queries, 7 kinds** (tech 10, au 10, fact 6, academic 6, health 3, science 3, general 3), 2.83 relevant slots per query | |
| Source resolution | `src/search/resolve.rs` — DOI → open-access copy (Crossref, Unpaywall, PMC id converter) | |
| URL canonicalisation and dedupe | `src/search/urlset.rs` — tracking-parameter stripping, a Bloom filter for "definitely new", exact-table confirmation on a maybe | |
| Execution and egress policy | `src/search/exec.rs`, `src/search/fetch_policy.rs`, `src/search/route/` | NativeFetcher (SSRF hop guard, robots, stealth) and a FlareSolverr worker behind one interface |
| The corpus | `src/crawl_index.rs` (web graph + inverted index), `src/postings.rs` (the public postings surface), `src/rrf.rs`, `src/dataset/` | |
| Capture | `src/warc/` (writer + reader + index + random access), `src/sink/{jsonl,parquet,iceberg}.rs` | the place "collect it all" goes |
| Embeddings | `src/embed.rs` — an `Embedder` trait and `HttpEmbedder` against an **operator-configured** OpenAI-compatible endpoint (`WEBFOLD_EMBED_BASE_URL`), never from a request argument | |

### 1.3 The decider

| Piece | Where | State |
|---|---|---|
| The typed decision layer | `iotadb::jev` — five typed questions (**Relevance**, **Forbidden**, **Preload**, **Abstain**, **Route**), each a calibrated probability with a threshold, plus a held-out ECE report and a per-decision `cost_ms` | **a logistic-regression-on-features stand-in**; substituting a stronger classifier is a one-line change |
| The real decider | `pplx-decider-flash-v1.3` (Perplexity's reference package, Apache-2.0) behind a **Python** black-box HTTP wrapper, loopback only | the Rust path is `peregrine-ng`: the deltanet/hybrid modules exist, the **non-causal attention and readout head do not** |
| The gateway and the guard | `ai-gateway` + `guardfold` (the guardfold verdict contract is what the wrapper serves) | being wired by the running agent |

### 1.4 The pieces that are scaffolds, not engines

| Thing | State |
|---|---|
| (removed 2026-11-23) | **The `webfold-exad` scaffold is gone** — the crate skeleton, one marker item, the policy string and a banned-deps guard test, with no engine logic. The declarative derived-state engine lands in the search's own modules or iotadb's row face. |
| `docs/dag/` | `blog`, `docs`, `eval`, `planning`, `proof`, `reports`, `sre`, `tools` — **no `src/`**. The M1–M6 engine task is `pending`. |
| `docs/dag/eval/iotadb-code-search-corpus/manifest.v0-dryrun.json` | `status: PENDING_RIGHTS_REVIEW_AND_FREEZE` — a corpus proposal, not a corpus. |
| `webfold`'s vector path | `src/embed.rs` exists and is used by the MCP server and `folder.rs`; **it is not wired into the search or crawl-index path.** |

---

## 2. The measured baseline

`webfold search-eval`, live engines, from the build box (10.0.63.10, cargo 1.97.0,
2026-11-17), over the full 41-query labelled set. Reproduce with:

```bash
cargo build --locked --bin webfold
./target/debug/webfold search-eval --queries tests/data/search-eval-queries.json --delay-ms 800
```

| System | answered | nDCG@10 | MRR | recall@20 | hit@10 |
|---|---|---|---|---|---|
| **consensus** | **41/41** | **0.277** | 0.494 | 0.264 | 0.634 |
| wikipedia | 41/41 | 0.210 | 0.433 | 0.178 | 0.537 |
| bing | **8/41** | 0.095 | 0.110 | 0.098 | 0.122 |
| duckduckgo | **0/41** | 0 | 0 | 0 | 0 |
| ecosia | **0/41** | 0 | 0 | 0 | 0 |

By kind (consensus): academic **0.456**, fact 0.408, tech 0.322, science 0.294, health
0.226, general 0.159, **au 0.092**.

Three readings, and they are the whole roadmap:

1. **Two of four engines answer nothing from datacentre egress.** DuckDuckGo and
   Ecosia are blocked; Bing answers 8 of 41. A 5-query tech subset earlier in the same
   run gave consensus nDCG@10 0.515 with hit@10 0.8 — the number moves with the
   weather, because the engines do. **A baseline that is not reproducible is not a
   baseline.**
2. **The `au` slice — our launch thesis — is the worst at 0.092.** Wikipedia alone
   scores 0 on every AU query; nothing in the current engine set knows Australian
   government pages.
3. **Google is not in the eval harness at all.** `HTML_ENGINES` is
   `["duckduckgo", "ddg", "bing", "ecosia"]` — `src/serp.rs` can parse Google results,
   but the CLI refuses `--engines google`. The one engine that would move the AU
   numbers is deliberately unreachable from the measurement loop.

---

## 3. The gaps

| # | Gap | Evidence | Why it blocks |
|---|---|---|---|
| **G1** | **No capture→replay.** `search-eval` re-queries the live web every time; no provider response, candidate list or corpus snapshot is persisted. | the CLI takes only `--queries` | changing a fusion weight re-queries every engine. Nothing can be compared A/B/n, because the inputs move between runs. |
| **G2** | **No document/version/provenance model.** Nothing joins "the same page" across a live crawl, a WARC capture and a provider result; there is no `document_id → versions` with `observed_url / final_url / declared_canonical / fetch_time / source / status / content_hash / near-dup cluster / title / language / doc_type / body / sections / passages / outgoing_links / published_at / modified_at / confidence / extraction_version / access_policy / deletion_state`. | nothing implements it: the exad scaffold is removed and `docs/dag/` has no `src/` | dedupe, freshness, reprocessing and deletion all need it. It is the layer the pasted analysis is right about. |
| **G3** | **No stage graph for retrieval.** iotadb's `workflow` + `experiment` exist, but nothing writes a *retrieval* run, no artifact holds a candidate list, and no lineage joins a query to a corpus snapshot. | `iotadb/src/experiment.rs` is unused by the search path | A/B/n needs per-stage runs and per-stage artefacts; without them, a sweep is a loop of shell commands. |
| **G4** | **No dense index in the path.** `src/embed.rs` is not wired into search or the crawl index; iotaDB's **vector face is RAM-only** ("Still RAM-only: the column/fold, vector, stream, S3, Meilisearch, rel-graph and SQL faces"). | `iotadb/README.md`; `iotadb/EMBED_PLANE_NOTES.md` | the MRL and graph-vector numbers are measured (recall@10 **0.732 / 0.975 / 0.999** at 16 / 64 / 256 d, 2.14–3.19 ms/query) but on a synthetic in-memory corpus. A durable dense stage output is the prerequisite for hybrid retrieval. |
| **G5** | **No held-out evaluation.** One set, 41 queries, binary URL-substring labels, no graded relevance, no pooling, no "unjudged" state, no train/test split. | `tests/data/search-eval-queries.json`; `src/search/eval.rs` | sweeping dozens of variants against one set selects noise. `statfold`'s `Gram` (exact merge/unmerge ⇒ leave-block-out) and `infer` (McNemar, bootstrap CI) are ready for the split; nothing uses them. |
| **G6** | **Provider coverage is scraping plus five API engines.** No Brave (the one genuinely independent index), no licensed Google, and the scraped engines are blocked from production egress. | §2 | borrowed discovery is currently ~20 % live. |
| **G7** | **Fusion is inconsistent between repos.** webfold's `consensus.rs` does index-family-aware RRF; **saas-api's `fusion.rs` sums raw provider scores** — exactly the comparison the analysis warns against. | `webfold-saas-api/src/fusion.rs` | the SaaS and the engine rank differently from the same inputs. |
| **G8** | **The SaaS search index is in-memory.** `saas-api/src/index.rs` is a `SearchIndex` of two `wirefold::Table`s in RAM — lost on restart. | `saas-api/src/index.rs` | "an index you control" that dies with the process is not an index you control. |
| **G9** | **No query workbench.** Nothing shows two variants side by side, aligned by document, with rank movement, or lets a human label without seeing which variant supplied the result. | — | the fast A/B/n loop the owner asked for is a human activity first. |
| **G10** | **The decider is not in the retrieval path.** `jev` is a logistic-regression stand-in; the real decider is Python. | `iotadb/src/jev.rs`; `model-plane/decider_verdict_server.py` | the rerank/abstain gate that would make the answer layer trustworthy is not there. |

---

## 4. The provider decision

The question was "which engines". The measured answer is that **scraping is not a
source**; it is a development convenience. Two of four engines answered 0/41 from
production-shaped egress.

| Provider | Role | The retention constraint (the thing to get right) |
|---|---|---|
| **Our own index** | the primary retrieval wherever our coverage is good; the only source whose results we may keep without a contract | ours |
| **Brave Search API** | the one genuinely **independent** index — it operates its own, rather than proxying Google or Bing | Brave's standard terms **prohibit storing or building a database of search results beyond transient operational storage**; storage rights need a custom plan. Keeping a returned URL as a permanent *crawl seed* is a **different question from fetching the page** — resolve it explicitly, per provider, in writing. |
| **One licensed Google provider** (Serper or SerpAPI) | the relevance baseline and the AU coverage | Serper and SerpAPI are two ways to buy Google's results, **not two independent indexes** — the consensus must count them as one family. Google's own ToS also restricts storing and serving its results; a licensed provider's terms govern. |
| **Common Crawl** | bulk material and URL/link discovery; WARC/WAT/WET; the host and domain web graphs for seed prioritisation | open, but the corpus is large: one published crawl is ~**84.69 TiB** compressed WARC vs 5.89 TiB WET. Ingest WARC through **our** extractor, not WET as the document representation. |
| **Scholarly APIs** (already ours) | arxiv, openalex, crossref, hn, wikipedia | free, polite-pool, already implemented |
| **Exa / Tavily / Parallel / Firecrawl** | benchmarking or temporary gap-filling only — **not mandatory dependencies**, since we own the acquisition layer | measure incremental contribution, not feature parity |

The decision rule to keep: **how many additional relevant, non-duplicate documents
does this provider contribute, for its added cost and latency?** And three retention
questions kept apart, per provider: may we store the *result*? may we keep the *URL* as
a crawl seed? may we redistribute the *fetched page*?

---

## 5. The plan

Ordered by what unblocks the rest. Each step names its negative control.

| # | What | Where | Unblocks | Negative control |
|---|---|---|---|---|
| **P0** | **Freeze the baseline.** Put the measured numbers in the repo (`docs/`), make `search-eval` runnable from the gate against a **recorded provider snapshot**, and record the environment (cargo version, commit, egress IP) with every run. | webfold | every later comparison | a changed engine answer changes the recorded number → the gate reports the delta rather than silently passing |
| **P1** | **The document/version/provenance model.** One `document_id → versions` with the fields in G2, owned by the search's own modules or iotadb's row face (the exad scaffold that was left for this is removed). Live crawl, WARC capture and provider result all write the same shape. | the search's modules + iotadb | G2, G3, G4 | reprocessing the same capture under a different extractor produces a **new version**, not a new document; the same document from two sources produces one document and two observations |
| **P2** | **Provider adapters + a retention policy per provider.** Brave and one licensed Google provider behind the same adapter shape as `src/search/api.rs`; the policy (may we store the result? the URL as a seed? the page?) is data, not prose. | webfold `src/search/` | G6 | an adapter that tries to persist a provider result under a `store: forbidden` policy is refused at the boundary |
| **P3** | **Capture and replay.** Persist provider responses, candidate lists and corpus snapshots as content-addressed artefacts (lorelake), so a fusion or rerank experiment costs no network. Three run modes: **frozen replay**, **snapshot retrieval**, **live collection**. | webfold + iotadb `experiment` | G1, G3 | a frozen replay of a captured run produces the identical ranking, and the run makes **zero** network calls (assert the call count) |
| **P4** | **Wire the stages into iotadb.** One run per stage, one artefact per candidate list, lineage from a query to its corpus snapshot; `iotadb::workflow` drives the batch, `iotadb::experiment` records it, `iotadb::trace_sink` keeps the stage traces. | iotadb + webfold | G3, G9 | a run whose stage inputs are unchanged does not re-execute the stage (the cached artefact is reused) |
| **P5** | **The sweep + the statistics.** A manifest-driven runner over query sets × configurations × fusion/rerank settings; **statfold** does the significance (paired *t*, exact McNemar, bootstrap CI), `Gram` does the leave-block-out split, `DdSketch` the latency percentiles. Graded relevance, pooling, and an explicit **unjudged** state. | webfold + statfold | G5 | a variant that wins by noise is rejected: the report refuses to name a winner when the CI crosses zero |
| **P6** | **The query workbench.** Side-by-side variants, aligned by document, rank movement, provider rank vs fused score vs reranker score, one-click "open the exact captured passage", blind labelling, "save this query into the regression suite". In the GUI. | webfold-gui | G9 | labelling a result does not reveal which variant produced it |
| **P7** | **The decider in the path.** `iotadb::jev` (Rust) as the rerank/abstain gate with its ECE reported per run; `peregrine-ng` when its Rust path lands; the Python `pplx-decider` behind it meanwhile. | iotadb + model-plane | G10 | an uncalibrated gate is refused: the ECE check fails the run |
| **P8** | **Make the SaaS use the engine's fusion and a durable index.** Replace `saas-api/src/fusion.rs`'s raw-score sum with webfold's index-family-aware RRF; move `SearchIndex` out of RAM onto the iotadb row/posting faces. | saas-api + iotadb | G7, G8 | the SaaS and the CLI produce the same ranking for the same inputs |

### 5.1 What we do NOT build

The anti-loop list, with the reason each is already covered:

| Do not build | Because |
|---|---|
| MLflow / ClearML / W&B / Aim / ZenML | `iotadb::experiment` **is** the fold-shaped answer to all seven, with lineage and compare |
| `ranx` | `statfold` is the Rust equivalent with merge/unmerge semantics (k-fold, leave-block-out, federated summaries) and zero dependencies |
| DuckDB / a separate analytics engine | we have Parquet + Iceberg sinks and iotadb's SQL face; the experiment tables are just tables |
| Elasticsearch / a Meilisearch service | `iotadb::meili` is the search surface, in the same store |
| A new job queue / a Kubernetes of jobs | `iotadb::workflow` (ack, replay, timer) + `webfold-fleet` + `hosting-runtime` |
| A vector database | iotaDB **is** the vector store (`vector`, `lsh`, `graph_vec`, `mrl`); the work is making the face durable, not adding a product |
| Another BM25 | one formula, iotaDB's (`iotadb-bm25`), per the owner rule of 2026-11-16 |
| Scraping more free engines | measured: 0/41 from production-shaped egress. That is a blocker, not a gap to fill with more scrapers |

---

## 6. Evidence

* **Read:** webfold `origin/main` @ `a65edbb3` — `src/search/{mod,api,answer,consensus,eval,exec,fetch_policy,resolve,urlset}.rs`, `src/search/route/`, `src/serp.rs`, `src/cli/search.rs`, `src/{crawl_index,postings,rrf,embed}.rs`, `src/warc/`, `src/sink/`, `src/dataset/`, `tests/data/search-eval-queries.json`, (the exad scaffold, since removed), `docs/dag/`, `Cargo.toml`.
* **Read:** `Ptyktos/iotadb` — `src/{experiment,trace_sink,event_log,events_http,lex_bm25,posting_durable,vector,lsh,graph_vec,mrl,matryoshka,jev,otlp,meili,sqlexec,sqlite}.rs`, `src/workflow/`, `src/ontology/`, `README.md` (durable vs RAM-only faces), `EMBED_PLANE_NOTES.md` (MRL bench + its negative control).
* **Read:** `Ptyktos/research` @ `main` — `statfold/{README.md,Cargo.toml,src/{moments,sketch,gram,infer,special,par,rng}.rs}`, `difffold/README.md`, `BENCHMARKS.md`.
* **Read:** `webfold-ai/webfold-saas-api` — `src/{index,answer,fusion,web_search,events_client}.rs`, `src/engines/`, `src/automations/`, `Cargo.toml`.
* **Read:** `model-plane/` — `decider_verdict_server.py`, `ai-gateway/`, `guardfold/`, `autofold/`, `webtrainer/`.
* **Measured:** §2 — `webfold search-eval` on the build box, 41 queries, live engines, 2026-11-17.
