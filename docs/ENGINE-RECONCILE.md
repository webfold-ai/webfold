# Engine reconcile: xerj surface vs ours

Status: inventory, 2026-10-24. Built from file and module listings, not from running either side. A row marked
"have" means the module exists, not that it matches xerj's behaviour or speed; nothing here is a benchmark.

Decision (owner, 2026-10-24): xerj is **not adopted**. It is Apache-2.0 and could be forked, but a fork would be a
near-total rewrite on a hashtrinity basis, so xerj is used as a **capability checklist only**. No xerj code is copied
into this repository. `xerj-org/xerj` was read at its default branch on 2026-10-24.

## Where our pieces are

| Piece | Home | Notes |
|---|---|---|
| tregex (regex over `Term`) | `hashtrinity/src/tregex.rs` | 1,586 lines |
| swalk (`select` over `walk`: find/fd/grep/rg) | `hashtrinity/src/bin/swalk.rs` | has absorbed `qwalk` (its `bench` subcommand) |
| qwalk | history only | cited in sangdb (`src/ontology/store/mod.rs`), sdirstat `MAINTAINERS.md`; no standalone repo or crate found |
| cwalk | **not found** | no file, commit or doc in hashtrinity, fold, sangdb, memoryfold, sdirstat or webfold mentions it |
| sangdb | `Ptyktos/sangdb` | store; has `lex_bm25.rs`, `vector.rs`, `mrl.rs`, `matryoshka.rs`, `lsh.rs`, `graph_vec.rs`, `ontology/` |
| memoryfold | `webfold-ai/memoryfold` | `doctree`, `pyramid`, `journal`, `session_log`, `codegraph_index`, `git_history`, `qa` |
| webfold | this repo | `postings` (BM25), `crawl_index`, `rrf`, `doctree`, `search/`, `corpus/`, MCP server, WARC |
| sdirstat | `Ptyktos/sdirstat` | standalone, zero dependencies, own walker; MIT OR Apache-2.0 |

## xerj engine crates against ours

| xerj crate | Role | Ours | Status |
|---|---|---|---|
| `xerj-fts` | BM25 full-text | `webfold::postings` (BM25 term and doc scoring), `sangdb::lex_bm25` | have (two copies) |
| `xerj-vector` | kNN / vector index | `sangdb::{vector, mrl, matryoshka, lsh, graph_vec}` | have in sangdb; **not exposed by webfold** |
| `xerj-query` | query DSL, hybrid | `webfold::rrf` (rank fusion), `webfold::search` | partial: fusion yes, no query DSL |
| `xerj-rerank` | reranking | none found | missing |
| `xerj-storage` | segments, WAL | `sangdb` (durable_fs, partition, raw_sync), hashtrinity `Table` | have |
| `xerj-compress` | compression | `zstd` in ee corpus; sangdb `codebook` | partial |
| `xerj-autoindex` | zero-config folder indexing | `webfold folder-search <dir> <query>` and MCP `webfold_folder_search` (BM25 passages; saved under the user cache dir; only files whose size or mtime changed are re-read), `--regex` / `regex:true` for exact line matches via hashtrinity's `tregex`; `swalk` for name search | partial: JSON cache that is rewritten whole on any change, text files only (no PDFs/logs/CSV), embedding arm via an external endpoint (below), no in-process vector index |
| `xerj-mcp` (`def`, `map`, token budget) | MCP code search, go-to-definition | `webfold-mcp` (now 40 tools); memoryfold `codegraph_index` | partial: no code search or `def` over a folder |
| `xerj-api` / `xerj-server` | Elasticsearch-compatible HTTP API | none | missing, and out of scope unless wanted |
| `xerj-cluster` | multi-node | `sangdb::gossip`, `partition` | partial, unverified |
| `xerj-logs` | log ingestion | sangdb `otlp`, `trace_sink` | partial |
| `xerj-ai` | embeddings, RAG | memoryfold `qa`, `judge_llm`; webfold `llm`, `corpus::ask` types | partial: corpus `ask` handlers do not exist yet |
| `xerj-hub` | corpus hub | `webfold-ai/corpusforge` (not inspected) | unknown |
| `xerj-console-api`, `xerj-wasm` | console, wasm | `webfold::wasm` | partial |

## Faces of webfold, after #109

Present on the CLI and MCP: fetch, scrape, crawl, search, SERP, WARC, sinks, headless/CDP, username, **osint**
(ip, phone, username, sites, calibrate), **view**, **folder search**. Present in the library only: `corpus` (types for sources and
cited answers, no handlers), `postings`, `rrf`, `doctree`.

## Proposed order

1. **Local folder index and search** — first cut landed (`src/folder.rs`: std walk, 25-line passages, `webfold::postings`
   BM25; CLI and MCP). Then landed: a saved index (reused while the folder is unchanged) and a tregex arm (`--regex`). Incremental refresh landed too (per-file reuse by size+mtime). Remaining:
   a compact on-disk format and non-text sources. This is xerj's headline use.
2. **Vector face** — first cut landed: `src/embed.rs` calls an operator-configured OpenAI-compatible `/embeddings`
   endpoint (`WEBFOLD_EMBED_BASE_URL`; `Tasmanian-Cloud/inference-deploy`'s `tei-embed` is the intended server, GPU or CPU),
   passages are embedded per file and saved with the index, and `--semantic` / `semantic: true` fuses cosine ranking with
   BM25 through `rrf`. The vectors are scanned linearly. Remaining: sangdb's quantized/MRL index for large corpora, and a
   decision on which embedding model (inference-deploy recommends `nomic-embed-text-v1.5` or `bge-m3`, both Apache-2.0).
3. **`def` / code map** over the folder index (memoryfold `codegraph_index` is the starting point).
4. **corpus `ask`** handlers over (1) and (2), with the citation guarantee already specified in `src/corpus/mod.rs`.
5. Decide separately: rerank, an Elasticsearch-compatible API, cluster.
6. sdirstat: keep standalone. It shares the idea of swalk's walker but not code; sharing would give up its
   zero-dependency property. Revisit only if a common walker crate is extracted.

## Open

- `cwalk`: not found; confirm what it is or drop the name.
- `postings` exists in webfold and in sangdb (`lex_bm25`): pick one owner before step 2.
- `osint::probe` and `osint::username` overlap (see #109).
