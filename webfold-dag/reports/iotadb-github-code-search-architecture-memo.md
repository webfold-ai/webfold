# iotaDB code-search architecture — swh-graph node and edge types on the five faces

Status: design memo, not a benchmark. Follows Operately task `webfold-code-search-h2h-DO7CaNntxYtEQ22rfJyid4` and the earlier research memo at `reports/github-scale-code-search-research-memo.md`. Reviewed against the swh-graph public types and against `webfold-dag/docs/diagrams-engine.md` and the Webfold blog series. No new code or tree changes land in this commit; this is a single-file design memo on the citation-graph blog.

## 0. The user-stated constraint

`we can just make iotadb use the same faces that swh-graph would. we dont need to use their code.` Read literally, the constraint is: do not depend on swh-graph Rust or Python code; build the equivalent surface on iotaDB's existing five faces (row, column, posting, vector, edge), with swh-graph's data-model as the target shape so the rest of the Webfold/AGENTS.md machinery (faces, hashtrinity tables, Lean proofs) stays the substrate.

This memo lays out that mapping. It does not claim it is implemented; the engine is documented as a proposal in `webfold-dag/docs/diagrams-engine.md:3-9,97-99,246-247`, and `webfold-dag/blog/02-the-vector-face.md:3,17-28` already distinguishes the SangDB library from the webfold-dag path. The DoD here is a written face-by-face mapping plus the next two implementable steps; the existing runnable code stays where it is.

## 1. swh-graph's public model

The Software Heritage data model, as carried by swh-graph, defines exactly the following node types (`SoftwareHeritage/swh-graph`, `rust/src/swhtype.rs`):

| swh-graph `NodeType` | SWHID prefix | What it is |
|---|---|---|
| `Content` (0) | `swh:1:cnt:` | a content-addressed blob (file body, by sha1_git) |
| `Directory` (1) | `swh:1:dir:` | a tree of named directory entries pointing to other artifacts |
| `Origin` (2) | `swh:1:ori:` | `(type, url)` pair — a code hosting place for one project |
| `Release` (3) | `swh:1:rel:` | a tag / versioned snapshot of a project |
| `Revision` (4) | `swh:1:rev:` | a commit |
| `Snapshot` (5) | `swh:1:snp:` | a state of an origin's branches at a point in time |

The arc types carried by swh-graph's `TraversalRequest.edges` and `StatsResponse.num_arcs_by_type` (see `proto/swhgraph.proto` and the grpc server's `node_builder.rs`) reduce to this set:

| swh-graph edge | `from` | `to` | Meaning |
|---|---|---|---|
| `ori:snp` | Origin | Snapshot | a visit found this snapshot at the origin |
| `snp:rel` | Snapshot | Release | release is reachable from the snapshot's branch set |
| `snp:rev` | Snapshot | Revision | revision is reachable from the snapshot's branch set |
| `rel:rev` | Release | Revision | release points at this revision (a tag) |
| `rev:rev` | Revision | Revision | parent commit |
| `rev:dir` | Revision | Directory | root tree of the commit |
| `dir:dir` | Directory | Directory | subdirectory |
| `dir:cnt` | Directory | Content | file in the tree |
| `ori:cnt` | Origin | Content | a single file (e.g. tarball entry) |
| `cnt:cnt` | Content | Content | content-derived edges (rare) |

`proto/swhgraph.proto` also exposes `OriginVisit` data (snapshot's `EdgeLabel` carries `visit_timestamp`, `is_full_visit`, `VisitType` ∈ `Unknown | Archive | Misc | Package | Push | Vcs | VcsCheckout`) and `RevisionData` / `ReleaseData` payloads (author, committer, dates, message). These are payload columns, not new node types.

`Direction` in the proto is `FORWARD = ori→snp→rel→rev→dir→cnt` and `BACKWARD` is the transposed DAG. `NodeConstraint` is a 6-bit set over the node types (visible in the swhtype.rs docstring: `0b001000` for `rel`, `0b000011` for `dir,cnt`).

## 2. iotaDB's five faces, named in the substrate

`webfold-dag/docs/diagrams-engine.md:122-125` and `webfold-dag/blog/06-the-k4-combinator-executor.md:66` name the face call surface as:

```
iotaDB::row::scan
iotaDB::column::fold
iotaDB::posting::inter
iotaDB::vector::ann
iotaDB::edge::reach
```

The substrate, in `projects/.agent-work/factory/sangdb/src/lib.rs:7761`, says "the five faces this crate exposes." `lib.rs:7881` calls them "the trinity (row, column, posting) and the extensions (vector, edge)." The reusable primitives each face is supposed to give us, on the same hashtrinity `Table` and `.seed`:

- **row** — primary key range scan, key-value fetch, dedupe; carries the per-document seed and the storage row id.
- **column** — typed column fold; for an arbitrary value predicate, returns matching row ids in one or more columns. The "BM25 / TF / df" columns live here.
- **posting** — inverted index intersection / union / phrase; the "term → list of doc ids" face. `column::fold` is the complement.
- **vector** — Matryoshka + binary-quant + clustered subvector lookup (per Exa's `building-web-scale-vector-db`), with the trichotomy two-channel cancel check; the dense arm of the Canon DAG.
- **edge** — `(from, to) → Relationship`, the typed join face. RRF and the K=4 combinator sit here.

The Webfold/iotadb substrate promises that **every face is a single hashtrinity `Table` with a content-addressed `ArchiveRef` per record**, not five engines. That is the property we want to keep when we add code-search on top.

## 3. The face-by-face mapping

swh-graph's storage shape, in iotaDB's five faces, looks like this. Each row is a hashtrinity `Table`; the face call is the typed column, vector, or edge key into the same substrate.

| swh-graph object | iotaDB face | iotaDB Table name (proposed) | key | typed columns | edge | vector |
|---|---|---|---|---|---|---|
| `Origin` (ori) | **row** | `origin` | `swhid: swh:1:ori:<sha1(url)> -> uri` | `url`, `visit_type`, `first_seen`, `last_seen` | — | (URL embedding; optional) |
| `Snapshot` (snp) | **row + edge** | `snapshot`, `edge: ori:snp` | `swhid -> branch_map_id` | `visit_id`, `visit_type`, `is_full_visit`, `visit_timestamp` | `ori:snp` row in `edge_origin_snapshot` | — |
| `Release` (rel) | **row + edge** | `release`, `edge: snp:rel`, `edge: rel:rev` | `swhid -> target_rev` | `name`, `message`, `author_id`, `author_date`, `author_date_offset` | `snp:rel` and `rel:rev` rows | — |
| `Revision` (rev) | **row + edge** | `revision`, `edge: rev:rev`, `edge: rev:dir` | `swhid -> root_dir, parents: [sha1]` | `author_id`, `committer_id`, `author_date`, `committer_date`, `message`, `parents` | `rev:rev` (parents), `rev:dir` (root tree) | (commit-message embedding; optional) |
| `Directory` (dir) | **row + edge** | `directory`, `edge: dir:dir`, `edge: dir:cnt` | `swhid -> entries_id` | `entries: Vec<(name, mode, target_swhid)>` packed in a single column | `dir:dir`, `dir:cnt` rows | — |
| `Content` (cnt) | **row + vector (optional)** | `content` | `swhid: swh:1:cnt:<sha1_git> -> blob_id, length` | `length`, `status` (present/skipped), `language`, `license_id` (when known) | — | dense vector over source bytes (when present) |

`OriginVisit` is not a separate node in the swh-graph model; it is the metadata on the `ori:snp` edge label (`visit_timestamp`, `is_full_visit`, `visit_type`). In iotaDB we keep it on the `edge_origin_snapshot` row's typed columns — same data, one table.

### Why this fits the five-face contract

- The **row face** holds the per-node primary identity (the SWHID) and the per-node payload. `row::scan(swhid)` is the answer to "what is this node?"
- The **column face** holds the per-node secondary fields (`author_date`, `name`, `length`, `license_id`) so a `column::fold` predicate can answer "which revisions are by author X after time T" in one pass.
- The **posting face** is the inverted index over source code text (terms, identifier bigrams, license tokens) and over node metadata. `posting::inter` on the query `Q AND Rust` intersects the identifier posting with the language column, giving a candidate set of revisions and contents in one face call.
- The **vector face** is the dense side: per-revision commit-message embedding and per-content source embedding. The trichotomy two-channel cancel in `webfold-dag/docs/diagrams-engine.md:150-160` is exactly the per-cluster cancel check we need on the dense arm of code search.
- The **edge face** is the SWHID graph: `edge::reach(from, to, edge_filter)` is the BFS / shortest-path that swh-graph exposes as `Traverse`, `FindPathTo`, and `FindPathBetween` in `proto/swhgraph.proto`. iotaDB's edge face is a typed join with the trichotomy cell carry, so the BFS hop is one branch-free max.

**The reason this stays inside iotaDB's contract** is that swh-graph is a graph store with six node types and ~10 edge types. The five faces already cover the three "trinity" faces (row/column/posting) and the two extension faces (vector/edge) the substrate defines. swh-graph's BFS over a typed graph is exactly what `edge::reach` is for, and swh-graph's typed payload columns are exactly what `column::fold` is for. We are not adding a sixth face; we are putting the same data on the faces the substrate already has.

## 4. The traversal RPC surface, expressed in face calls

| swh-graph RPC | iotaDB face-call sequence | Note |
|---|---|---|
| `GetNode(swhid)` | `row::scan(swhid)` + optional `column::fold(swhid, mask)` | one face + one column fold |
| `Traverse(src, edges, max_depth, return_nodes, ...)` | `edge::reach(src, edge_filter, max_depth, return_filter)` | the BFS hop; one face call per level |
| `FindPathTo(src, target, ...)` | `edge::reach` with the target encoded as a column predicate on the destination face; backtrack via reverse edge | two face calls (forward + reverse) |
| `FindPathBetween(src, dst)` | bidirectional `edge::reach` from both sides; midpoint is the first common node | two face calls in parallel, then a join |
| `CountNodes`, `CountEdges` | `edge::reach` with `return_nodes = none`, count | one face call |
| `Stats()` | five `row::count` calls (one per Table) + `column::fold` per node type | five face calls |

The point of this exercise is that the RPCs are not new ops. They are compositions of the face calls the executor already does. The K=4 combinator stack in `webfold-dag/blog/06-the-k4-combinator-executor.md` (`S → K → Comb → Op → face`) reduces each traversal RPC to a face call, and the existing Lean theorem `k4_combinator_reduces_to_face_call` (T19, per the same blog) is the proof obligation. The swh-graph protobuf is therefore a wire-level adapter on top of the same engine, not a separate engine.

## 5. The retrieval surface, expressed in face calls

A code search on top of the swh-shaped substrate looks like the Canon DAG in `webfold-dag/blog/04-the-canon-shaped-dag.md:42-48`, but with the face map rewritten to use the swh-graph node types:

| Canon node | Face call, on the swh-shaped substrate |
|---|---|
| `classify` | `column::fold(node_type)` — pick a single node type, or `*` for "any" |
| `localize` | `row::scan(Origin(url=…))` then `edge::reach(ori:snp, max_depth=1)` — pin the search to one origin or one revision range |
| `retrieve_sparse` | `posting::BM25::top_k(query_terms, k, freq_grouped=true)` over the source-code and metadata posting face |
| `retrieve_dense` | `vector::Matryoshka::top_k(query, k, cluster_prune=true)` over the commit-message or content embedding face, with the trichotomy per-cluster cancel |
| `fuse_rrf` | `edge::predicate::rrf(left, k=60) ∪ right` — RRF on the two ranked lists |
| `fetch_content` | `row::scan(swhid)` to fetch the SWHID header; `column::fetch(cnt.length, cnt.status)` for content metadata; the blob itself is fetched through the content-addressed `ArchiveRef` |
| `root` | `row::Seed::dedupe(top_k)` + `posting::BM25::rerank` (or a rerank on the dense side) |

The same three-column DoD applies: **quality** (per-node p50/p95 in the harness), **speed** (no per-cell branch on the trichotomy collapse), **baseline** (Exa-Canon, Firecrawl code-targeting, GH Archive text search, all on the same frozen corpus).

## 6. Two implementable next steps

The mapping is a design, not an implementation. The next two steps that are small and produce measurable evidence:

1. **A row-face micro-benchmark on the swh-graph example dataset.** The `swh/graph/example_dataset` ships compressed, edges, ORC, and parquet variants. Pick the compressed variant, read the `Origin(url) → Snapshot(visit_timestamp) → Revision(parents, root_dir) → Directory(entries) → Content(length, status)` chain as a series of `row::scan` + `edge::reach` calls on a single hashtrinity `Table`, and measure per-call latency. Quality = ground truth from the bundled dataset; speed = p50/p95 over N=200 repeated reads; baseline = the original `swh-graph` `Traverse` RPC over its bundled example (same machine, same procedure). DoD: three-column report and a negative control (one column changed makes the comparison red).
2. **A column-face fold over the `Revision` and `Release` payload columns.** `author_id`, `committer_date`, and `name` are exactly the kind of typed columns the column face is built for. Build a `column::fold(Revision, committer_date > T)` and a `column::fold(Release, name glob 'v1.*')` on the bundled example, return top-K revisions/releases. DoD: same report shape. Until both are run, this memo is the only evidence; no code or tree changes are claimed.

The out-of-scope items in `p5-the-benchmark-that-it-GGtFXHltIOp0ovhjIdAEoI` and `launch-corpus-australian-BeNqhdbEIAZzLgENF2whRa` are still out of scope: no WARC, no WAT, no full GH Archive year, no full Software Heritage graph, no tantivy/quickwit/qdrant/lancedb adoption, no push without owner sign-off, no Webfold-vs-Firecrawl/Exa quality or speed claim without the measured number.

## 7. Evidence pointers (recap)

- swh-graph repo metadata (`https://api.github.com/repos/SoftwareHeritage/swh-graph`) — license GPL-3.0, default branch `master`, 9.1 MB, last push 2026-10-09T16:14:12Z, language Rust.
- `rust/src/swhtype.rs` — the six `NodeType`s (`Content`, `Directory`, `Origin`, `Release`, `Revision`, `Snapshot`) and the `NodeConstraint` 6-bit representation.
- `proto/swhgraph.proto` — `TraversalRequest.edges`, `StatsResponse.num_arcs_by_type`, the edge-label set (`visit_timestamp`, `is_full_visit`, `visit_type`).
- `grpc-server/src/node_builder.rs`, `grpc-server/src/lib.rs` — concrete edge-type enumeration on the server side.
- iotaDB substrate: `projects/.agent-work/factory/sangdb/src/lib.rs:7761` ("the five faces this crate exposes") and `:7881` ("trinity + extensions"). Ptyktos-side: `webfold-dag/docs/diagrams-engine.md:122-125` and `webfold-dag/blog/06-the-k4-combinator-executor.md:66` for the face call names.
- Existing engine-priors: `webfold-dag/blog/04-the-canon-shaped-dag.md:42-48` for the Canon DAG, `webfold-dag/blog/06-the-k4-combinator-executor.md` for the K=4 combinator, `webfold-dag/blog/02-the-vector-face.md` for the vector face status.
