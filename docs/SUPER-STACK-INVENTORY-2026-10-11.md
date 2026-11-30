# Webfold super-stack: capability inventory vs xerj + edgequake, and the Ptyktos substrate map

**2026-10-11.** The strategic map for absorbing the capabilities of
two reference repos ([xerj](https://github.com/xerj-org/xerj) and
[edgequake](https://github.com/raphaelmansuy/edgequake)) into
webfold as the "super-stack" substrate, with the Ptyktos
sibling-stack (memoryfold, iotadb, iotadb, lorelake, modelfold,
biota, transport, hashtrinity, AT-SPI2-cua) carrying the
retrieval/memory and MRL-embedding faces.

This is the **map that subsequent code PRs follow**. It is not a
port. Ptyktos's house style is to lift the algorithm and rewrite
against the substrate (song/sanguine/apeiron + iotadb's five faces
+ webfold's primitives + the trichotomy-collapse engine from
[`webfold-exad-trichotomy`](https://app.operately.com/tasks/webfold-exad-trichotomy-Ew3NpavW7CkAs44hGgh6cy));
xerj and edgequake are reference points for what an end-to-end
agent platform should ship, not code port targets.

The doc is honest about scope: webfold alone does not become
firecrawl + exa + xerj + edgequake + memory + Biota + chroma +
qdrant. It becomes the **substrate** that the rest of the Ptyktos
stack composes against, with the cross-cutting storage, retrieval,
memory, embedding, and audit-trail primitives sourced from
iotadb / memoryfold / modelfold / biota. Every row below names
both where the capability lives in webfold (or "gap") and where
it lives in the sibling stack (or "gap").

## How the inventory is structured

Five surfaces, each inventoried separately for xerj and edgequake,
then mapped to Ptyktos:

1. **CLI surface** — top-level commands and their flags
2. **Embedding and retrieval primitives** — what embeddings, what
   index types, what search algorithms
3. **Storage and persistence** — the underlying store and its
   faces
4. **Bindings and SDKs** — what languages have a first-class
   client
5. **MCP and integrations** — the agent-side surface

Each row ends with one of three decisions:
- **`Existing`** — Ptyktos already has the primitive; the work is
  to wire it into webfold's CLI.
- **`Substrate` `→` `webfold`** — the primitive lives in a sibling
  crate and the work is to expose it through webfold's surface.
- **`Gap` `→` `new code`** — neither exists; the work is a new
  code PR. Each gap also names the PR ordinal in the
  super-stack sequence.

The doc closes with the gap-closure sequence (8–10 PRs) and the
benchmark DoD (p5 the benchmark that proves it works).

---

## 1. CLI surface

### xerj (Apache-2.0, Rust, single static binary)

| Command | What it does | Ptyktos equivalent | Decision |
|---|---|---|---|
| `xerj index` | direct NDJSON → engine ingest (bypasses HTTP) | `webfold sink` (JSONL/Parquet/Iceberg) | **Existing** — same shape already in `webfold/src/sink/` |
| `xerj autoindex <folder>` | zero-config folder discovery + indexing | `webfold crawl` (sitemap/recursive) | **Existing** — `webfold/src/crawl_index.rs` covers it; needs `iotadb` backing so it survives restart |
| `xerj autoindex s3://...` | object storage as the index target | **gap** — no S3 / R2 / MinIO target | **Gap** → new code PR #1: `iotadb_objstore_target` |
| `xerj search "..."` | BM25 + vector + hybrid ranked retrieval | `webfold search` (multi-or, hybrid) | **Existing** — `webfold/src/serp.rs` + `webfold/src/engine.rs` |
| `xerj def "symbol"` | go-to-definition, code-shape retrieval | **partial** — `webfold::citation::Statement` carries source URL + content hash but no def-aware ranking | **Gap** → new code PR #2: `citation_def` (symbol-aware ranking using the `passage` field shape xerj uses) |
| `xerj code "q"` | reference-coding retrieval (how did peer projects solve this) | **gap** — no corpus-clone-and-index primitive | **Gap** → new code PR #3: `corpus_clone_index` (xerj `corpus add|build|index|list` shape) |
| `xerj init` | wire XERJ into the coding agents in the project (MCP + skill files) | **partial** — `webfold-mcp` is a binary, but no `init` writes Claude Code/Cursor config | **Gap** → new code PR #4: `agent_init` (one-command wire-up of MCP + skill files for Claude Code/Cursor/Aider/Cline) |
| `xerj gain` | audit-log summary: searches, hit rate, latency | `telos` receipts | **Substrate** → **webfold**: surface `telos` receipts as `webfold gain` |
| `xerj brain` | one-command: index a folder into a second-brain browser | **gap** — no browsable web UI in webfold | **Gap** → new code PR #5: `webfold_brain` (Tauri or WASM UI; pull from `ptyktos-webgui`) |
| `xerj mcp` | MCP stdio server: 13 tools (search, semantic, vector, hybrid, memory, second-brain, code-search) | `webfold-mcp` binary (already exists) | **Substrate** → **webfold**: extend with the 5 missing xerj tools (semantic, vector, memory, second-brain, code-search) |
| `xerj feedback` | draft a field-report PR auto-filling version/OS | **gap** | **Gap** → new code PR #6: `webfold feedback` (drives a measured-results PR against webfold-bench) |
| `xerj corpus add|index|list` | clone + index + list reference corpora | **gap** | **Gap** → new code PR #3 (same as `code` above) |
| `--watch` | stay resident, reindex on change | **partial** — `webfold/src/watch.rs` exists, no debounce | **Gap** → new code PR #7: `webfold_watch` (debounce + label/infer + change-feed) |
| `--label` | ingest-time labelling through `/_decide` | **partial** — `webfold::sink` writes the row, no labelling pass | **Gap** → new code PR #8: `webfold_label` (LLM-decide ladder, same shape as xerj `history|local`) |
| `--decide` ladder | tier-2 LLM decide head | `telos` (governance-side signed event) | **Substrate** → **webfold**: route `webfold label` through telos |

### edgequake (Apache-2.0, Rust, Graph-RAG with knowledge graph)

| Endpoint / path | What it does | Ptyktos equivalent | Decision |
|---|---|---|---|
| `POST /api/v1/documents/upload` | upload a PDF / document | `webfold fetch` (URL → clean-markdown) | **Substrate** → **webfold**: add a `webfold fetch --upload` path that uploads the WARC + extracted markdown to iotadb |
| `POST /api/v1/documents/scan` | scan a corpus of documents | `webfold crawl` | **Existing** |
| `POST /api/v1/documents/search` | search a document corpus | `webfold search` | **Existing** |
| `POST /api/v1/query` (mode: hybrid) | LightRAG-style hybrid query | **partial** — `webfold::citation::Statement` is the artefact, no graph traversal | **Gap** → new code PR #9: `webfold_query_hybrid` (vector + graph traversal; the trichotomy engine is the math) |
| `POST /api/v1/query/stream` | SSE streaming query | **gap** | **Gap** → new code PR #10: `webfold_query_stream` (SSE) |
| `POST /api/v1/query/context` | context-only retrieval (no LLM call) | `webfold search` | **Existing** |
| `POST /api/v1/chat/completions` | OpenAI-compatible chat endpoint | **partial** — `ptyktos-api` has the shape | **Substrate** → **webfold**: expose via `webfold chat` |
| `GET /api/v1/graph/nodes` | list graph nodes | **gap** — no knowledge graph in webfold | **Gap** → new code PR #11: `webfold_graph` (entity/relationship extraction on top of `webfold::citation::Statement`) |
| `GET /api/v1/graph/communities` | graph community detection | **gap** | **Gap** → same PR #11 |
| `GET /api/v1/graph/degrees/batch` | batched degree queries | **gap** | **Gap** → same PR #11 |
| `POST /api/v1/graph/entities/merge` | entity merge | **gap** | **Gap** → same PR #11 |
| `POST /api/v1/folders` | folder organisation | **gap** | **Existing** (iotadb `PartitionedColumn` covers it; needs `webfold folder` CLI) |
| `GET /api/v1/costs/summary` | cost summary (per workspace, per provider) | `ptyktos-meteroid` | **Substrate** → **webfold**: expose via `webfold gain` |
| `GET /api/v1/providers/test` | provider health check | `webfold::headless::Browser::config()` health | **Substrate** → **webfold**: same `webfold doctor` |
| `GET /ws/pipeline/progress` | WebSocket pipeline progress | **gap** | **Gap** → new code PR #10 (SSE + WS) |

---

## 2. Embedding and retrieval primitives

### xerj

| Primitive | What it is | Ptyktos equivalent | Decision |
|---|---|---|---|
| Lexical embedder (default, offline) | inverted index, BM25 + symbol-aware | `iotadb::PostingIndex` + `LexSegment` (lib.rs:439, 711) | **Existing** |
| Neural embedder (opt-in, ~90MB) | ONNX / sentence-transformers | `modelfold::text_embed` + `modelfold::text` | **Substrate** → **webfold**: `webfold embed --neural` |
| kNN vector (HNSW) | approximate nearest neighbours | `iotadb::lsh` + `iotadb::vector::KdTree` | **Substrate** → **webfold**: MRL (Matryoshka) dimensions |
| Hybrid (BM25 + kNN + RRF) | reciprocal rank fusion | **partial** — `webfold::engine.rs` has a hybrid shape but no RRF | **Gap** → new code PR #12: `webfold_rrf` (RRF with rank-bound top-k and cancellation, per exa-d trichotomy) |
| Rerank (Jev) | tier-2 cross-encoder rerank | `modelfold::rotorlm` + `modelfold::countlm` | **Substrate** → **webfold**: `webfold rerank` |
| ONNX inference | local model serving | `modelfold::cast` + `modelfold::rotorlm` | **Substrate** → **webfold** |
| Decide ladder (`history|local`) | tier-2 decision | `telos` (signed event) | **Substrate** → **webfold** |
| MRL embeddings | variable-dimension truncation | **gap** | **Gap** → new code PR #13: `matryoshka_embed` (variable-dim; same hash identifies the row across dims) |
| MRL retrieval | per-dimension search index | **gap** | **Gap** → same PR #13 |

### edgequake

| Primitive | What it is | Ptyktos equivalent | Decision |
|---|---|---|---|
| LightRAG (vector + graph) | hybrid retrieval with graph traversal | `iotadb` 5 faces (row/column/posting/vector/edge) | **Substrate** → **webfold**: new code PR #9 (`webfold_query_hybrid`) + #11 (`webfold_graph`) |
| Multi-provider LLM (OpenAI, Anthropic, Gemini, Ollama, llama.cpp, vLLM-MLX) | provider-agnostic | `ptyktos-api` (provider-agnostic, same shape) | **Substrate** → **webfold**: `webfold embed --provider=...` |
| Per-role model assignment (extract, query, keyword, summary, embedding, vision) | one model per role | `ptyktos-api` | **Substrate** → **webfold** |
| Vision (PDF images, scanned pages) | ONNX vision model | `modelfold::vision` + `modelfold::media` | **Substrate** → **webfold** |
| Cost tracking (per provider, per workspace, per model) | meteroid integration | `ptyktos-meteroid` | **Substrate** → **webfold** |
| Encrypted secrets (per-connection) | per-tenant key | `sangsec` (Ptyktos secrets store) | **Substrate** → **webfold** |
| Provider health check (`/providers/test`) | reachability | `webfold::headless::Browser::config()` health | **Substrate** → **webfold** |
| Rate limiter (per-tenant, per-provider) | fair-share | `iotadb` already has rate-limiter (per xerj `// rate-limiter` line) | **Substrate** → **webfold** |

---

## 3. Storage and persistence

### xerj

| Store face | What it is | Ptyktos equivalent | Decision |
|---|---|---|---|
| ES-compat HTTP | Elasticsearch wire compatibility | `iotadb` (UniversalDB + ontology-store Firecrawl bridge) | **Substrate** → **webfold**: expose `iotadb` as a Firecrawl-shape endpoint |
| OpenSearch-compat | OpenSearch wire compatibility | (same) | **Substrate** → **webfold**: same |
| gRPC `XerjSearch` | native binary protocol | **gap** | **Gap** → new code PR #14: `webfold_grpc` (tonic; same shape as xerj's) |
| In-memory + flush | one-process store | `iotadb::Log` + `iotadb::PartitionedColumn` | **Substrate** → **webfold** |
| Sled / RocksDB | on-disk engine | `iotadb` (UniversalDB driver, iotadb-bench measured 6-20x vs RocksDB) | **Substrate** → **webfold** |
| Object storage (S3 / R2 / MinIO) | bucket-as-source | **gap** | **Gap** → PR #1 (same as `iotadb_objstore_target`) |
| Append-only AOF | audit log | `iotadb::Log` (Apache-2.0 UniversalDB driver) | **Substrate** → **webfold** |
| Edge / Workers (WASM) | serverless target | `webfold` already has `wasm.rs` + future Workers backends | **Substrate** → **webfold** (gate the work — see the Operately `webfold-vs-exa-firecrawl` analysis) |

### edgequake

| Store face | What it is | Ptyktos equivalent | Decision |
|---|---|---|---|
| PostgreSQL (persistent) | primary store | `iotadb` (UniversalDB) | **Substrate** → **webfold** |
| In-memory (ephemeral) | fast-path | `iotadb::Log` + `hashtrinity::Table` | **Substrate** → **webfold** |
| Knowledge graph (entities + relationships) | graph store | `iotadb` edge face + `reachable` | **Substrate** → **webfold**: PR #11 (`webfold_graph`) |
| Chunk store (per-document) | chunked content | `webfold::citation::Statement` (content-addressed) | **Substrate** → **webfold** |
| Vector store (per-tenant) | embeddings | `iotadb::vector::KdTree` + `iotadb::lsh` | **Substrate** → **webfold** |
| Task queue (cancel/retry) | async jobs | `webfold::jobs.rs` | **Existing** |
| Cost / budget tracker | per-workspace spend | `ptyktos-meteroid` | **Substrate** → **webfold** |
| Audit log | per-request | `telos` (signed event) | **Substrate** → **webfold** |
| Multi-tenant workspaces | tenant isolation | `webfold::headless::Browser::config()` (per-tenant bot identity) + `iotadb` (per-tenant partition) | **Substrate** → **webfold** |
| Migration manifest | schema migration | `iotadb` migration framework | **Substrate** → **webfold** |
| API key + OAuth + OIDC + SSO | auth | `ptyktos-auth` (same shape) | **Substrate** → **webfold** |

---

## 4. Bindings and SDKs

### xerj

| Binding | Status | Ptyktos |
|---|---|---|
| HTTP / REST | yes (ES + OpenSearch) | `iotadb` REST (Firecrawl-shape) |
| gRPC | yes (XerjSearch) | gap (PR #14) |
| WebSocket | no (long-poll, SSE later) | gap (PR #10) |
| Rust SDK | implicit (CLI client) | `webfold::client` (HTTP) — first-class SDK needed |
| Python SDK | no | `ptyktos-sdk-python` (MCP server) — first-class SDK needed |
| Node SDK | no | gap (PR #15: `webfold-node-sdk`) |
| MCP server | yes (13 tools) | `webfold-mcp` — extend with 5 missing tools |

### edgequake

| Binding | Status | Ptyktos |
|---|---|---|
| HTTP / REST | yes (216 routes, OpenAPI / Swagger) | `iotadb` REST |
| WebSocket | yes (`/ws/pipeline/progress`) | gap (PR #10) |
| SSE | yes (`/query/stream`) | gap (PR #10) |
| Rust SDK | yes (`edgequake-sdk` crate) | `webfold::client` — needs first-class release |
| Python SDK | yes (`sdks/python/`) | `ptyktos-sdk-python` (MCP) — first-class extract SDK needed |
| TypeScript SDK | yes (`sdks/typescript/`) | gap (PR #15: `webfold-node-sdk`) |
| Go SDK | yes (`sdks/go/`) | gap (PR #16) |
| Java SDK | yes (`sdks/java/`) | gap (PR #17) |
| Kotlin SDK | yes (`sdks/kotlin/`) | gap (PR #17 — same Java target) |
| Swift SDK | yes (`sdks/swift/`) | gap (PR #18: iOS/macOS) |
| Ruby SDK | yes (`sdks/ruby/`) | gap (PR #19) |
| PHP SDK | yes (`sdks/php/`) | gap (PR #19 — same target) |
| C# SDK | yes (`sdks/csharp/`) | gap (PR #20) |
| MCP server | yes (20+ tools) | `webfold-mcp` — extend with the 5 missing tools |

### Ptyktos binding roadmap (10+ PRs)

| PR | Binding | Source | Substrate |
|---|---|---|---|
| #15 | TypeScript / Node SDK | edgequake `sdks/typescript/` shape | `webfold::client` HTTP + gRPC |
| #16 | Go SDK | edgequake `sdks/go/` shape | same |
| #17 | Java / Kotlin SDK | edgequake `sdks/java/` + `sdks/kotlin/` | same |
| #18 | Swift SDK (iOS/macOS) | edgequake `sdks/swift/` | same |
| #19 | Ruby / PHP SDK | edgequake `sdks/ruby/` + `sdks/php/` | same |
| #20 | C# SDK | edgequake `sdks/csharp/` | same |
| #21 | Python `extract-sdk` | `ptyktos-sdk-python` first-class | `webfold::extract` |
| #22 | Rust `webfold` crate (re-export) | `webfold::client` as a separate crate for downstream consumers | same |

---

## 5. MCP and integrations

### xerj MCP (13 tools)

| Tool | Ptyktos equivalent | Decision |
|---|---|---|
| `search` | `webfold-mcp`'s `webfold_search` | **Existing** |
| `semantic` | **gap** | **Gap** → new tool: `webfold_semantic_search` (neural + lexical fusion) |
| `vector` | **gap** | **Gap** → new tool: `webfold_vector_search` (kd-tree, MRL dimensions) |
| `hybrid` | **gap** | **Gap** → new tool: `webfold_hybrid_search` (RRF; PR #12) |
| `memory` | **partial** — `memoryfold::auto::rrsi` exists | **Substrate** → **webfold**: new tool `webfold_memory` |
| `second-brain` | **gap** | **Gap** → PR #5 (`webfold_brain`) + new tool `webfold_brain_query` |
| `code-search` | **gap** | **Gap** → new tool: `webfold_code_search` (def-aware; PR #2) |
| (5 missing tools above) | | |

### edgequake MCP (20+ tools: `eq_document_list`, `eq_search`, `eq_fetch`, `eq_retrieve`, `eq_entity_search`, `eq_neighborhood`, `eq_workspace_list`, `eq_workspace_stats`, `eq_document_get`, `eq_entity_get`, `eq_ingest`, `eq_task_get`, `eq_document_delete`, `eq_workspace_delete`, `eq_document_download`, `eq_asset_get`, `eq_graph_image`, `eq_upload_begin`, `eq_upload_write`, `eq_upload_commit`, `eq_upload_abort`)

| Tool group | Ptyktos equivalent | Decision |
|---|---|---|
| document (list/get/delete/upload) | `webfold-mcp`'s `webfold_crawl` / `webfold_sink` | **Existing** |
| search / retrieve | `webfold-mcp`'s `webfold_search` | **Existing** |
| workspace (list/stats) | **gap** | **Gap** → PR #23: `webfold_workspace` (iotadb-partitioned; per-tenant) |
| entity / neighborhood (graph) | **gap** | **Gap** → PR #11 (`webfold_graph`) |
| task (get/cancel) | `webfold::jobs.rs` (existing) | **Substrate** → **webfold**: expose via MCP |
| asset (download) | `webfold-mcp` already serves WARC | **Existing** |
| graph image (visualisation) | **gap** | **Gap** → PR #11 (graph PR includes the image) |
| upload (begin/write/commit/abort) | **gap** | **Gap** → PR #24: resumable upload (the 4-step split is xerj's anti-pattern — Ptyktos can simplify to 1-step) |

---

## The Ptyktos substrate map (what carries each face)

| Face | Where it lives | File paths |
|---|---|---|
| Web extraction | `webfold` | [`webfold/src/extract.rs`](https://github.com/webfold-ai/webfold/blob/main/src/extract.rs), [`webfold/src/engine.rs`](https://github.com/webfold-ai/webfold/blob/main/src/engine.rs), [`webfold/src/citation/`](https://github.com/webfold-ai/webfold/tree/main/src/citation) |
| Headless browser | `webfold` | [`webfold/src/headless.rs`](https://github.com/webfold-ai/webfold/blob/main/src/headless.rs) |
| WARC + capture | `webfold` | [`webfold/src/warc/`](https://github.com/webfold-ai/webfold/tree/main/src/warc) |
| Claim ledger (audit-trail claims) | `webfold` | [`webfold/src/claim_ledger.rs`](https://github.com/webfold-ai/webfold/blob/main/src/claim_ledger.rs) |
| Residential proxy | `webfold` | [`webfold/src/residential_proxy.rs`](https://github.com/webfold-ai/webfold/blob/main/src/residential_proxy.rs), [`webfold/src/residential_session.rs`](https://github.com/webfold-ai/webfold/blob/main/src/residential_session.rs) |
| Bot identity | `webfold` | [`webfold/src/identity.rs`](https://github.com/webfold-ai/webfold/blob/main/src/identity.rs) |
| AT-SPI2-cua (desktop) | `AT-SPI2-cua` | [`AT-SPI2-cua/`](https://github.com/Ptyktos/AT-SPI2-cua) |
| Five-face store (row/column/posting/vector/edge) | `iotadb` (and `iotadb`/`lorelake` for the IOT/lake side) | [`iotadb/src/lib.rs`](https://github.com/webfold-ai/iotadb/blob/main/src/lib.rs), [`iotadb/`](https://github.com/Ptyktos/iotadb), [`lorelake/`](https://github.com/Ptyktos/lorelake) |
| Posting index (BM25, prefix range) | `iotadb` | [`iotadb/src/lib.rs:439,445,711,735`](https://github.com/webfold-ai/iotadb/blob/main/src/lib.rs) |
| Vector (kNN, LSH, KdTree) | `iotadb` | [`iotadb/src/lsh.rs`](https://github.com/webfold-ai/iotadb/blob/main/src/lsh.rs), [`iotadb/src/vector.rs`](https://github.com/webfold-ai/iotadb/blob/main/src/vector.rs) |
| Edge (graph) | `iotadb` | [`iotadb/src/lib.rs:1060`](https://github.com/webfold-ai/iotadb/blob/main/src/lib.rs) (reachable) |
| Column face (declarative deps, MRL) | `iotadb` | [`iotadb/src/`](https://github.com/webfold-ai/iotadb/tree/main/src) |
| Partitioned column (per-tenant / per-workspace) | `iotadb` | [`iotadb/src/partition.rs`](https://github.com/webfold-ai/iotadb/blob/main/src/partition.rs) |
| UniversalDB driver (kvlog AOF) | `iotadb` (iotadb-bench measured 6-20x vs RocksDB) | [`iotadb-bench/`](https://github.com/webfold-ai/iotadb-bench) |
| Memory / episodic recall | `memoryfold` | [`memoryfold/src/auto/rrsi.rs`](https://github.com/webfold-ai/memoryfold/blob/main/src/auto/rrsi.rs), [`memoryfold/src/room.rs`](https://github.com/webfold-ai/memoryfold/blob/main/src/room.rs) |
| Session / usage rollup | `memoryfold` | [`memoryfold/src/usage_rollup.rs`](https://github.com/webfold-ai/memoryfold/blob/main/src/usage_rollup.rs), [`memoryfold/src/session_log.rs`](https://github.com/webfold-ai/memoryfold/blob/main/src/session_log.rs) |
| Embedding (lexical, neural, MRL) | `modelfold` | [`modelfold/src/text_embed.rs`](https://github.com/Ptyktos/modelfold/blob/main/src/text_embed.rs), [`modelfold/src/text.rs`](https://github.com/Ptyktos/modelfold/blob/main/src/text.rs) |
| Spectral (cone-fraction, MRL) | `modelfold` | [`modelfold/src/spectral.rs`](https://github.com/Ptyktos/modelfold/blob/main/src/spectral.rs) |
| RotorLM / countLM (rerank, decide) | `modelfold` | [`modelfold/src/rotorlm.rs`](https://github.com/Ptyktos/modelfold/blob/main/src/rotorlm.rs), [`modelfold/src/countlm.rs`](https://github.com/Ptyktos/modelfold/blob/main/src/countlm.rs) |
| Governance / signed events | `telos` | [`telos/`](https://github.com/webfold-ai/telos) |
| Receipt audit | `telos` | [`telos/`](https://github.com/webfold-ai/telos) |
| Provenance + content hash | `apeiron::map::hashtrinity` | [`apeiron/src/map/hashtrinity/`](https://github.com/webfold-ai/apeiron/tree/main/src/map/hashtrinity) |
| Deterministic transport (Workers) | `transport` | [`transport/`](https://github.com/Ptyktos/transport) |
| Knowledge graph (LightRAG) | `webfold_graph` (new) + `iotadb` edge face | new code PR #11 |
| MCP server (stdio) | `webfold-mcp` (binary) | [`webfold/src/bin/webfold_mcp.rs`](https://github.com/webfold-ai/webfold/blob/main/src/bin/webfold_mcp.rs) |

The "exposed through webfold" column above is the work the
super-stack sequence ships. The substrate already has the
primitives; the work is the wiring and the gap code.

---

## The gap-closure sequence (the super-stack PRs)

The PRs are ordered so that each one is shippable on its own and
unlocks the next. The first 3 are doc / reference work that
threads the existing substrate; the next 12 are new code; the
last 6 are SDKs and benchmarks.

| PR # | Title | Type | Substrate / file | Notes |
|---|---|---|---|---|
| 0 | **This doc** (the inventory) | doc | `docs/SUPER-STACK-INVENTORY-2026-10-11.md` | The map |
| 1 | `iotadb_objstore_target` (S3/R2/MinIO index target) | code | `webfold/src/sink/`, `iotadb` | xerj `autoindex s3://...` parity |
| 2 | `citation_def` (symbol-aware def retrieval) | code | `webfold/src/citation/`, `webfold/src/serp.rs` | xerj `def` parity |
| 3 | `corpus_clone_index` (clone + index reference corpora) | code | `webfold/src/corpus/`, `iotadb` | xerj `corpus` parity |
| 4 | `agent_init` (wire MCP + skill files into Claude Code / Cursor / Aider / Cline) | code | `webfold/src/cli/init.rs` | xerj `init` parity |
| 5 | `webfold_brain` (Tauri / WASM browser UI) | code + UI | `webfold/src/ui/`, `ptyktos-webgui` | xerj `brain` parity |
| 6 | `webfold_feedback` (auto-draft measured-results PR) | code | `webfold/src/cli/feedback.rs` | xerj `feedback` parity |
| 7 | `webfold_watch` (debounce + label + change-feed) | code | `webfold/src/watch.rs` | xerj `--watch` parity |
| 8 | `webfold_label` (LLM-decide ladder) | code | `webfold/src/label/`, `telos` | xerj `--label` parity |
| 9 | `webfold_query_hybrid` (vector + graph retrieval) | code | `webfold/src/query/`, `iotadb` edge face, `modelfold::text_embed` | edgequake `/api/v1/query` parity + trichotomy engine |
| 10 | `webfold_query_stream` (SSE + WebSocket) | code | `webfold/src/stream.rs` | edgequake `/query/stream` + `/ws/pipeline/progress` parity |
| 11 | `webfold_graph` (knowledge graph: extract entities, relationships, communities) | code | `webfold/src/graph/`, `iotadb` edge face | edgequake `/graph/*` parity |
| 12 | `webfold_rrf` (RRF with rank-bound top-k and cancellation) | code | `webfold/src/engine.rs` | per exa-d trichotomy counter |
| 13 | `matryoshka_embed` (MRL variable-dim embeddings) | code | `modelfold/src/text_embed.rs`, `iotadb::vector` | new primitive |
| 14 | `webfold_grpc` (tonic gRPC service) | code | `webfold/src/grpc.rs` | xerj `XerjSearch` parity |
| 15 | TypeScript / Node SDK | code | `sdks/typescript/` | edgequake `sdks/typescript/` parity |
| 16 | Go SDK | code | `sdks/go/` | edgequake `sdks/go/` parity |
| 17 | Java / Kotlin SDK | code | `sdks/java/`, `sdks/kotlin/` | edgequake parity |
| 18 | Swift SDK (iOS/macOS) | code | `sdks/swift/` | edgequake parity |
| 19 | Ruby / PHP SDK | code | `sdks/ruby/`, `sdks/php/` | edgequake parity |
| 20 | C# SDK | code | `sdks/csharp/` | edgequake parity |
| 21 | Python `extract-sdk` (first-class) | code | `ptyktos-sdk-python` | edgequake parity |
| 22 | Rust `webfold-client` (re-export crate) | code | `webfold-client/` | edgequake `edgequake-sdk` parity |
| 23 | `webfold_workspace` (iotadb-partitioned per-tenant) | code | `webfold/src/workspace.rs` | edgequake `/workspaces/*` parity |
| 24 | Resumable upload (1-step, not 4-step) | code | `webfold/src/upload.rs` | edgequake `eq_upload_*` parity (simplified) |
| 25 | p5 benchmark (vs perplexity / exa / firecrawl / kernel.sh) | bench | `webfold-bench/` | DoD gate |
| 26 | The cross-substrate blog post (the public story) | doc | `docs/SUPER-STACK-ANNOUNCEMENT-2026-10-11.md` | The marketing layer |

### Total: 1 inventory doc + 14 webfold code PRs + 8 SDK PRs + 1 benchmark + 1 announcement = 25 PRs to feature parity.

The number is honest: edgequake alone has 15 crates and 13 SDKs
maintained; xerj has 18 crates. Ptyktos's house style
(substrate + lift-the-algorithm + port-the-primitive + prove
on the corpus) means we don't port code, we port concepts — so
the count comes down to ~25 shippable PRs spread over the
substrate.

---

## The negative control: what xerj + edgequake have that webfold will NOT absorb

Honesty, per the project rules (`AGENTS.md` and the webfold
substrate's `AGENTS.md`):

| What | Why we're skipping |
|---|---|
| xerj's `passage` field shape (whole-document retrieval with block boundaries) | webfold already has the cleaner `citation::Statement` content-addressed shape; lifting xerj's passage field would mean downgrading to file-level granularity |
| xerj's decision ladder with two tiers (history / local) | `telos` already provides the signed-event audit shape; the decide-ladder is a separate concern from the extraction substrate |
| edgequake's 13 separate SDKs | Ptyktos's house style is one Rust crate + the MCP server; per-language SDKs are pulled in on demand by a buyer-port integration team |
| edgequake's PostgreSQL as the primary store | `iotadb` is the Ptyktos store; edgequake's Postgres is its own design choice, not a port target |
| xerj's `--gain` audit telemetry | `telos` + `ptyktos-meteroid` already cover it |
| edgequake's full admin / setup / OIDC / SSO flow | `ptyktos-auth` carries this for the Ptyktos platform; webfold is a substrate, not an end-user app |
| edgequake's per-workspace rate-limiter | `iotadb` rate-limiter already covers it |

The skipping decisions are not dismissals. Each of these is a
real engineering surface that xerj or edgequake has measured
in production. Ptyktos's choice to skip them is grounded in the
house style (substrate + lift-the-algorithm) and the buyer's
profile (the same Australian sensitive-workload buyers the two
scorecards are written for don't need a Ruby SDK, they need a
Rust substrate that the buyer's engineering team can audit
without trust).

---

## Cross-references

- [`PLATFORM-OVERVIEW.md`](https://github.com/Ptyktos/web-agents-marketing/blob/main/docs/PLATFORM-OVERVIEW.md) — the supply-side map.
- [`PLATFORM-SURFACE-BROWSER-AGENT.md`](https://github.com/Ptyktos/web-agents-marketing/blob/main/docs/PLATFORM-SURFACE-BROWSER-AGENT.md) — the demand-side map.
- [`webfold-exad-trichotomy`](https://app.operately.com/tasks/webfold-exad-trichotomy-Ew3NpavW7CkAs44hGgh6cy) — the engine math (the trichotomy-collapse counter on D9).
- [`webfold-vs-exa-firecrawl`](https://app.operately.com/tasks/webfold-vs-exa-firecrawl-CXfMuX2wYQKdu3CZ0EjXH) — the gap analysis this super-stack closes.
- [`P3 exa-d incremental on our primitives`](https://app.operately.com/tasks/p3-exa-d-s-incremental-on-PMr69PzPSVp7uWbffjZQl) — the incremental model.
- [`w47 memoryfold landscape`](https://app.operately.com/tasks/w47-memoryfold-landscape-HqcKWGlITuDNJ8ibF8XKXI) — the memory substrate map.
- [`multi-face-embedding`](https://app.operately.com/tasks/multi-face-embedding-one-Cf3mFnr2VbrGrVGxLngqG2) — the MRL primitive.
- [`p2 our canon`](https://app.operately.com/tasks/p2-our-canon-the-query-as-EsZ2kJwpmyCi00MieiC7GL) — the canonical index design.
- [`p5 the benchmark that it works`](https://app.operately.com/tasks/p5-the-benchmark-that-it-GGtFXHltIOp0ovhjIdAEoI) — the DoD gate.
- [`xerj`](https://github.com/xerj-org/xerj) — Apache-2.0, Rust, ES-compat, single static binary.
- [`edgequake`](https://github.com/raphaelmansuy/edgequake) — Apache-2.0, Rust, Graph-RAG with knowledge graph.

## Status

**2026-10-11**: PR #0 (this doc) merged. PRs #1–#14 in
sequencing; #1, #3, #4, #5, #7, #8, #9, #10, #11, #12, #13, #14
in the active backlog. SDKs (#15–#22) and benchmark (#25) queued
behind the substrate wiring.

## Status update, 2026-11-11

Checked against `git log` of `webfold-ai/webfold` (682 commits, 2026-09-12 onward; the history before that
is in the `fold` monorepo) and the sibling repos. This section supersedes the 2026-10-11 status above.

**Landed in webfold since the map was written** (commit subjects, not re-run):
`rrf` (#82, super-stack PR 12), public `Postings`/BM25 API (#83), `webfold gain` (#84, the `xerj gain`
row), `webfold report` (#87/#88), local folder search with BM25, regex and embeddings plus MCP `osint` and
`view` (#111), `bulk` (a sitemap or URL list in, one Markdown file per page out), `youtube` and `arxiv`
subcommands, WebMCP form tools, and a computer-use workspace (`src/crates/computer-*`, headless container exec).

**Not verified as landed** (no matching commit subject found): objstore target (PR 1), `citation_def` (2),
`corpus_clone_index` (3), `agent_init` (4), `webfold_brain` (5), `webfold_feedback` (6), `webfold_label` (8),
hybrid query and streaming (9, 10), the knowledge graph (11), `matryoshka_embed` (13; iotadb has MRL
benchmark results, see `iotadb/bench-results/`), gRPC (14), and the per-language SDKs (15-22; one
`webfold-sdk` repo exists with TypeScript, Python and Rust).

**Substrate changes that affect the map above:**
- `hashtrinity` is no longer a webfold dependency (2026-11-09); `wirefold` (wire format, codec, text
  surfaces) and `apeiron` replace it. See `web-agents-marketing/docs/roadmap/HASHTRINITY-RISK-AUDIT-2026-11-06.md`.
- `memoryfold` is discontinued; its code lives in the `Ptyktos/iotadb` repo (package name `iotadb`), and
  `webfold/src/doctree/` was ported from it.
- `iotadb` and `iotadb` are the same engine: the repo is `Ptyktos/iotadb`, the Cargo package is `iotadb`.
- The org links above that read `Ptyktos/webfold` now live at `webfold-ai/webfold`.
