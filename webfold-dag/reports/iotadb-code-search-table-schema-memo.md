# iotaDB code-search: per-face table schema and face-call ladder

Status: design memo; not an implementation. Follows Operately task `webfold-code-search-h2h-DO7CaNntxYtEQ22rfJyid4`, the earlier research memo at `reports/github-scale-code-search-research-memo.md`, and the architecture memo at `reports/iotadb-github-code-search-architecture-memo.md`. All file:line citations are from the public swh-graph repository at commit `master` (2026-10-09) and the existing Webfold/iotadb substrate. The memo does not introduce a sixth face or any swh-graph dependency; it gives a concrete table-by-table column list and the minimum set of face calls needed to traverse the SWHID DAG.

## 0. Why a schema memo

The architecture memo gave the face-by-face mapping. This memo is the next layer down: the hashtrinity `Table` names, the column shapes, the key types, and the face calls a real implementation would emit. It is the document to hand to the person who will wire this on the iotaDB substrate, before any code is written.

## 1. iotaDB's hashtrinity `Table` contract, restated

From `projects/.agent-work/factory/sangdb/src/lib.rs:7761` ("the five faces this crate exposes") and the substrate's hashtrinity-backed row/column/posting/vector/edge face definitions (visible in the sangdb `src/vector.rs` posting/vector face examples and the `Ontology` edge face at `lib.rs:3581`), every face is a single hashtrinity `Table` keyed by an explicit typed key. A face call takes a key and returns a `Term`; a face call that needs to walk more than one row uses the trichotomy two-channel cell carry from `webfold-dag/docs/diagrams-engine.md:150-160`.

The five tables a code-search on the swh shape needs are listed below. The names are `snake_case` hashtrinity `Table` names; the `key` column is the table's primary key, all the other columns are typed hashtrinity columns. The `archive_ref` column is the Webfold `ArchiveRef` (path + record id + byte offset) of the original record on disk. The `swhid` column is the SWHID, content-addressed by definition, and is therefore redundant with the key; it is included so a face call that has a `NodeId` can still recover the textual SWHID without an extra lookup.

## 2. The five tables

### 2.1 `origin` (row face)

Source: swh-graph's `Origin` node (`rust/src/swhtype.rs:8-50`).

| column | type | source | notes |
|---|---|---|---|
| `key` | `NodeId` | hashtrinity row key | the BFS entry point |
| `swhid` | `swh:1:ori:` + 40-char sha1 | swh-graph `Origin` SWHID | SHA1 of the canonical URL |
| `url` | `String` | `OriginData.url` in `proto/swhgraph.proto` | the `git clone` URL or tarball URL |
| `visit_type` | `enum` | `VisitType` (Unknown, Archive, Misc, Package, Push, Vcs, VcsCheckout) in `rust/src/labels.rs` | one bit set per type |
| `first_seen` | `u64` (Unix UTC) | from `swh-graph`'s visit metadata | |
| `last_seen` | `u64` (Unix UTC) | from `swh-graph`'s visit metadata | |
| `archive_ref` | `ArchiveRef` | Webfold capture record | the byte range of the original on disk |

The row face call that returns this table is `row::scan(Origin, key)`. The natural `iotaDB::row::scan` signature is `(NodeType, key)`, with the type giving the table name.

### 2.2 `snapshot` (row face)

Source: swh-graph's `Snapshot` node. The snapshot itself is an index over the visit's branch set; we keep one row per snapshot and one edge row per branch the snapshot saw.

| column | type | source | notes |
|---|---|---|---|
| `key` | `NodeId` | hashtrinity row key | |
| `swhid` | `swh:1:snp:` + 40-char sha1 | swh-graph `Snapshot` SWHID | SHA1 of the snapshot object id |
| `origin_key` | `NodeId` | reverse index from `edge_origin_snapshot.src` | the origin this snapshot was taken from |
| `visit_timestamp` | `u64` | `EdgeLabel.visit_timestamp` (see `proto/swhgraph.proto`) | Unix UTC |
| `is_full_visit` | `bool` | `EdgeLabel.is_full_visit` | |
| `visit_type` | `enum` | `EdgeLabel.visit_type` | |
| `archive_ref` | `ArchiveRef` | Webfold capture record | |

The natural face call is `row::scan(Snapshot, key)`. The reverse lookup (snapshot → origin) is `row::scan(Snapshot, origin_key=key)` filtered by `origin_key`, which is the column-face fold in §2.6.

### 2.3 `release` (row face)

Source: swh-graph's `Release` node. Two outgoing edges (`snp:rel` and `rel:rev`); payload columns from `ReleaseData` in `proto/swhgraph.proto`.

| column | type | source | notes |
|---|---|---|---|
| `key` | `NodeId` | hashtrinity row key | |
| `swhid` | `swh:1:rel:` + 40-char sha1 | swh-graph `Release` SWHID | |
| `target_rev` | `NodeId` | `rel:rev` edge, target side | the revision the release tag points at |
| `name` | `String` | `ReleaseData.name` | bytes, then utf-8 |
| `message` | `Bytes` | `ReleaseData.message` | |
| `author_id` | `i64` | `ReleaseData.author` | anonymised hash; -1 if unknown |
| `author_date` | `u64` | `ReleaseData.author_date` | Unix UTC |
| `author_date_offset` | `i32` | `ReleaseData.author_date_offset` | minutes from UTC |
| `archive_ref` | `ArchiveRef` | Webfold capture record | |

The `ReleaseData` payload columns are exactly the typed columns the column face is built for. A query like "all releases whose `name` starts with `v1.` after 2018-01-01" is one `column::fold(Release, name glob 'v1.*' ∧ author_date >= T)`. See `webfold-dag/blog/04-the-canon-shaped-dag.md:42-48` for the existing pattern; the rewrite for the code-search substrate is in §3 below.

### 2.4 `revision` (row face)

Source: swh-graph's `Revision` node. Two outgoing edges (`rev:rev` parents, `rev:dir` root tree) and the `RevisionData` payload.

| column | type | source | notes |
|---|---|---|---|
| `key` | `NodeId` | hashtrinity row key | |
| `swhid` | `swh:1:rev:` + 40-char sha1 | swh-graph `Revision` SWHID | SHA1_git of the commit |
| `parents` | `Vec<NodeId>` | `rev:rev` edge, target side | usually 0..2, more for octopus merges |
| `root_dir` | `NodeId` | `rev:dir` edge, target side | the commit's root tree |
| `author_id` | `i64` | `RevisionData.author` | |
| `author_date` | `u64` | `RevisionData.author_date` | |
| `author_date_offset` | `i32` | `RevisionData.author_date_offset` | |
| `committer_id` | `i64` | `RevisionData.committer` | |
| `committer_date` | `u64` | `RevisionData.committer_date` | |
| `committer_date_offset` | `i32` | `RevisionData.committer_date_offset` | |
| `message` | `Bytes` | `RevisionData.message` | |
| `archive_ref` | `ArchiveRef` | Webfold capture record | |

Two important design choices follow from this table:

- The `parents` column is `Vec<NodeId>`, not a separate edge table. The reason: `edge::reach(rev, edge_filter=rev:rev)` is a one-face BFS hop, and storing the parent list as a column gives `edge::reach(rev)` a single-cell read for the common "give me the parents of this commit" query. The dedicated `edge_rev_rev` table below is still useful for **forward** traversal from parent to child, which is the rev-history query.
- The `message` column is the natural place to attach a dense vector (commit-message embedding), if the search needs it. Whether to add that column is a measurement decision; the architecture memo §0 said the dense side is optional.

### 2.5 `directory` and `content` (row face, plus posting and vector)

Source: swh-graph's `Directory` and `Content` nodes. The directory table holds the directory entries inline (one row per directory, with `entries: Vec<DirEntry>`), and the `dir:dir` / `dir:cnt` edges are recoverable from those entries; the content table is a blob index.

| table | column | type | source | notes |
|---|---|---|---|---|
| `directory` | `key` | `NodeId` | hashtrinity row key | |
| `directory` | `swhid` | `swh:1:dir:` + 40-char sha1 | swh-graph `Directory` SWHID | SHA1_git of the directory tree |
| `directory` | `entries` | `Vec<(label_name_id, mode, target_kind, target_key)>` | `EdgeLabel::DirEntry` (`rust/src/labels.rs:Permission`) | the directory entries, packed; `target_kind` ∈ {`dir`, `cnt`}; `target_key` is a `NodeId` |
| `directory` | `archive_ref` | `ArchiveRef` | Webfold capture record | |
| `content` | `key` | `NodeId` | hashtrinity row key | |
| `content` | `swhid` | `swh:1:cnt:` + 40-char sha1 | swh-graph `Content` SWHID | SHA1_git of the file body |
| `content` | `length` | `i64` | `ContentData.length` | bytes |
| `content` | `is_skipped` | `bool` | `ContentData.is_skipped` | true if SWH did not store the body |
| `content` | `language` | `enum` | detected at ingest | optional, see §2.7 |
| `content` | `license_id` | `String` | detected at ingest | SPDX, optional, see §2.7 |
| `content` | `archive_ref` | `ArchiveRef` | Webfold capture record | the byte range in the WARC/CGZ file |

The `content` table is also the natural home of the **posting face** for code search. Every `content` row contributes its tokens / identifier bigrams to the inverted index; the posting face call is `posting::BM25::top_k(query_terms, k, freq_grouped=true)` and returns a list of `NodeId`s for `content` rows. The `language` and `license_id` columns are the **column face**'s handles for "Rust files whose SPDX is MIT" filters; that is one `column::fold` call.

If the user enables the dense arm of code search, each `content` row also contributes to the **vector face** as a Matryoshka + binary-quantized embedding over the source bytes (or a typed summary of the source), and the `vector::Matryoshka::top_k(query, k, cluster_prune=true)` call returns candidate `NodeId`s the same way as the arXiv-metadata plan at `webfold-dag/planning/arxiv-corpus-pipeline.md:55-70`. The trichotomy two-channel cancel check from `webfold-dag/docs/diagrams-engine.md:150-160` is the per-cluster prune on the dense arm.

## 3. The edge-face tables (typed joins)

The swh-graph arc types are listed in `proto/swhgraph.proto` and enumerated on the server side at `grpc-server/src/node_builder.rs`. The minimum set we need to answer the swh-graph RPCs (see the architecture memo §4) is:

| edge table | from | to | label | iotaDB column for label |
|---|---|---|---|---|
| `edge_origin_snapshot` | Origin | Snapshot | `Visit(status, timestamp, visit_type)` | `visit_status: u8`, `visit_timestamp: u64`, `visit_type: u8` |
| `edge_snapshot_release` | Snapshot | Release | `Branch(name)` | `branch_name: String` |
| `edge_snapshot_revision` | Snapshot | Revision | `Branch(name)` | `branch_name: String` |
| `edge_release_revision` | Release | Revision | (none) | — |
| `edge_revision_revision` | Revision | Revision | (none) | parents; see §2.4 column note |
| `edge_revision_directory` | Revision | Directory | (none) | — |
| `edge_directory_directory` | Directory | Directory | (none) | recoverable from `directory.entries` |
| `edge_directory_content` | Directory | Content | (none) | recoverable from `directory.entries` |

The "recoverable from `directory.entries`" rows are not a separate table on our substrate; the BFS hop `edge::reach(Directory, edge_filter=dir:cnt)` reads the `entries` column of the directory and emits `(name, mode, target_key)` triples in one cell. This is the same shape the swh-graph `SwhLabeledForwardGraph::untyped_labeled_successors` returns (see `rust/src/graph.rs:155-170`), and it is the only place where we deliberately collapse a swh-graph edge table into a row-face column. The collapse is sound because the swh-graph `dir:dir` and `dir:cnt` edges are emitted as labels on the `directory` node, not as first-class edge rows; we just keep them in the row.

For all the other edge types, the table is `(from: NodeId, to: NodeId, label_columns...)` and the face call is `edge::reach(from, edge_filter, max_depth=1, return_filter=NodeType::X)`. The BFS hop on the trichotomy cell carry is `O(1)` per edge; the depth bound is `max_depth`. `proto/swhgraph.proto` calls this `TraversalRequest`; the only difference between the wire and our call is that the wire takes a SWHID for the source set and a string for the edge filter, while our call takes typed `NodeId`s and an `edge_filter: enum`. The same call also matches `FindPathToRequest` (single-target BFS) when the destination is encoded as a column predicate, and `FindPathBetweenRequest` (bidirectional BFS) when two `edge::reach` calls run in parallel and the executor joins on the common midpoint.

## 4. The face-call ladder for one traversal

The shortest-path query "find a path from origin O to content C" goes through five faces:

```
row::scan(O) -> origin row
edge::reach(O, edge_filter=ori:snp, max_depth=1)
  -> snapshot rows
edge::reach(snp, edge_filter=snp:rev, max_depth=1)
  -> revision rows
edge::reach(rev, edge_filter=rev:dir, max_depth=1)
  -> directory row(s)
posting::inter(query_terms=[name of C])
  -> candidate content NodeIds
edge::reach(dir, edge_filter=dir:cnt, max_depth=1)
  -> content NodeIds
column::fold(content, content.key IN candidate_keys)
  -> final candidate list with metadata
```

Each step is one face call; the trichotomy cell carry keeps the running frontier in `(NodeId, depth)` and the per-edge check is branch-free. The face call returns a `Term`; the executor holds the cell carry between calls. The total work is the sum of the per-face call costs, which is `O(|V| + |E|)` for a single BFS — the same asymptotic shape as swh-graph's `Traverse` (`grpc-server/src/traversal.rs:1-100`). We do not need to vendor swh-graph's webgraph compression or its Java MPHF; we replace those with the existing iotaDB substrate.

## 5. Two face-call measurements this memo recommends

These are the same two micro-benchmarks the architecture memo §6 named, written here as face-call recipes:

1. **Row-face micro-benchmark on the swh-graph example dataset.** Download `swh/graph/example_dataset/compressed/example.{graph, offsets, properties, ef, fmphgo, …}` and the `example.persons` files (per the GitHub tree in the research memo, all under 600 bytes each). For each `NodeType` in turn, run `row::scan(Origin, key=example_origin_node_id)`, `row::scan(Snapshot, key=…)`, `row::scan(Release, key=…)`, `row::scan(Revision, key=…)`, `row::scan(Directory, key=…)`, `row::scan(Content, key=…)`. Measure p50/p95 over N=200 repeats, drop caches between repeats, and compare against the same query run on the swh-graph grpc server (compiled from the `grpc-server/Cargo.toml` we already inspected). DoD: three-column report (quality, speed, baseline), negative control (one column changed makes the comparison red).
2. **Edge-face BFS on the swh-graph example dataset.** Run `edge::reach(example_origin_node_id, edge_filter=ori:snp)` and the four follow-up face calls in §4 on the same example. Measure per-call p50/p95. Compare against the swh-graph `Traverse` grpc call. DoD: same three-column shape.

These are still not executed in this commit; the memo is the design. When they are run, the report goes into `webfold-dag/reports/iotadb-code-search-row-face-bench.md` and `webfold-dag/reports/iotadb-code-search-edge-face-bench.md` with the same hash-and-signature discipline used for the existing P5 reports.

## 6. What is deliberately not in the schema

- **No `Person` table.** swh-graph has a `_sensitive` variant of the example dataset with person hashes (`swh/graph/example_dataset_sensitive/`). The base schema does not store person data on the row face; it would either go on a separate `person` hashtrinity `Table` or be elided. The architecture memo did not add a sixth face, and that constraint still holds.
- **No swh-graph compressed files in the substrate.** The swh-graph on-disk format (`*.ef`, `*.graph`, `*.offsets`, `*.properties`, `*.fmphgo`, `*.pthash`, `*.fcl`, `*.zst_dir`, `*.mph`) is reproduced as the **input** to a future ingest pipeline, not as our serving format. The serving format is hashtrinity `Table` per face.
- **No Parquet/ORC files.** swh-graph writes Parquet and ORC for compatibility; we do not need them because the column face is the typed column fold, not a columnar file format. The Parquet/ORC inputs feed the ingest step, not the serving face.
- **No graph compression algorithm vendored.** webgraph / dsi / sux / ph are not adopted; iotaDB's existing hashtrinity-backed row/column/posting/vector/edge is the substrate.

## 7. Evidence pointers

- swh-graph source tree and node types: `SoftwareHeritage/swh-graph` at `master`, `rust/src/swhtype.rs:8-50` (the six `NodeType`s) and `rust/src/labels.rs` (the `EdgeLabel` variants, including `Visit`, `Branch`, `DirEntry`, `Permission`, `VisitType`, `VisitStatus`).
- swh-graph traversal RPCs: `proto/swhgraph.proto:1-200` (`TraversalService` rpcs, `TraversalRequest.edges`, `StatsResponse.num_arcs_by_type`).
- swh-graph graph traits: `rust/src/graph.rs:155-200` (`SwhForwardGraph::successors`, `outdegree`), `:230-260` (`SwhLabeledForwardGraph::untyped_labeled_successors`).
- swh-graph BFS example: `rust/examples/bfs_labels.rs:1-60` (the canonical client of the library; shows the `VecDeque`-based BFS that the BFS hop in our substrate replaces).
- swh-graph grpc BFS: `grpc-server/src/traversal.rs:1-80` and `grpc-server/src/visitor.rs:1-60` (the `SimpleBfsVisitor` and `VisitFlow::Continue | Ignore | Stop`).
- Ptyktos substrate: `projects/.agent-work/factory/sangdb/src/lib.rs:7761` ("the five faces this crate exposes"), `:7881` ("trinity + extensions"), `:3581` (the edge face on the ontology store).
- Webfold engine: `webfold-dag/docs/diagrams-engine.md:122-125` (the five face call names), `:150-160` (the trichotomy two-channel cancel), `:246-247` (the unimplemented-planner caveat).
- Webfold Canon DAG: `webfold-dag/blog/04-the-canon-shaped-dag.md:42-48` (the `classify / localize / retrieve_sparse / retrieve_dense / fuse_rrf / fetch_content / root` nodes), `webfold-dag/blog/06-the-k4-combinator-executor.md:66` (the face-call map), `webfold-dag/blog/02-the-vector-face.md:3,17-28` (the runnable / unbuilt status).

## 8. DoD for this memo

- A face-by-face table schema, with column lists and face-call names, that an implementer can take as a checklist.
- The collapse of the `dir:dir` and `dir:cnt` edges into the `directory` row is the only place where a swh-graph edge table is folded into a row; the rest are first-class edge tables.
- Two micro-benchmarks are named, with explicit face-call recipes and named output paths, so the next commit is measurable.
- No sixth face, no swh-graph code dependency, no competitor performance or scale claim.
