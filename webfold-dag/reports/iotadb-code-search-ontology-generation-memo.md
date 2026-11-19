# iotaDB code-search: ontology generation, OWL/Turtle round-trip, and ingest of swh-graph data

Status: design memo; not an implementation. Follows Operately task `webfold-code-search-h2h-DO7CaNntxYtEQ22rfJyid4`, the research memo at `reports/github-scale-code-search-research-memo.md`, the architecture memo at `reports/iotadb-github-code-search-architecture-memo.md`, and the table-schema memo at `reports/iotadb-code-search-table-schema-memo.md`. The iotaDB substrate already has the `Ontology` / `OntologyStore` machinery the design uses; this memo reads it back and shows how the swh-shaped code-search substrate sits on top of it. No new code is written in this commit; the memo is the design.

## 0. Why this memo

The previous memos specified the hashtrinity `Table` shape and the face-call ladder for swh-graph's six `NodeType`s and ~10 edge types. Two more things are needed before a real implementation can start: (a) the **ontology catalogue** that names those types, the link types, and the cardinality of each edge in Ptyktos's `Ontology` / `ObjectType` / `LinkType` vocabulary; and (b) the **ingest path** that takes an swh-graph archive (the on-disk `compressed/` or `parquet/` form) and turns it into the hashtrinity `Table` rows. The OWL/Turtle round-trip on the substrate's ontology store is the cleanest way to publish the catalogue, because `OntologyStore` already has `lift_owl` / `import` (per the substrate's ontology module doc).

## 1. The Ptyktos-side ontology types the substrate already provides

From `projects/.agent-work/factory/iotadb/src/ontology/mod.rs:120-225` (the schema and instance half) and `projects/.agent-work/factory/iotadb/src/ontology/foundry.rs:1-100` (the Foundry vocabulary, which the substrate re-exports as `crate::ontology::*`):

| Foundry type | field set | substrate location |
|---|---|---|
| `Space` | `space_id`, `name`, `description`, `created_at` | `foundry.rs:32-39` |
| `ValueType` | `value_type_id`, `name`, `description`, `base_type: FieldType`, `constraints: Vec<FieldConstraint>` | `foundry.rs:41-50` |
| `PropertyType` | `property_type_id`, `name`, `description`, `value_type: ValueType`, `required`, `primary_key`, `shared` | `foundry.rs:52-60` |
| `LinkType` | `link_type_id`, `name`, `description`, `from_object_type_id`, `to_object_type_id`, `cardinality: Cardinality`, `specializes: Option<String>` | `foundry.rs:62-79` |
| `Cardinality` | `OneToOne | OneToMany | ManyToOne | ManyToMany` | `foundry.rs:80-87` |
| `ActionType` | `action_type_id`, `name`, `description`, `parameters: Vec<PropertyType>`, `effects: Vec<ActionEffect>`, `rules: Vec<String>` | `foundry.rs:89-99` |
| `ObjectType` | `object_type_id`, `name`, `description`, `space_id`, `extends: Option<String>`, `property_types: Vec<PropertyType>`, `link_type_ids: Vec<String>`, `action_type_ids: Vec<String>`, `dataset_ids: Vec<String>`, `model_ids: Vec<String>` | `foundry.rs:487-501` |
| `Ontology` | `ontology_id`, `name`, `description`, `spaces`, `object_types`, `value_types`, `link_types`, `action_types`, `functions`, `datasets`, `models` | `foundry.rs:506-518` |
| `Entity` | `entity_id`, `schema_id`, `source_id`, `properties: Vec<Property>`, `confidence`, `extracted_at` | `mod.rs:289-298` |
| `Relationship` | `relationship_id`, `from_entity_id`, `to_entity_id`, `relationship_type`, `properties: Vec<Property>` | `foundry.rs:902-911` |

The substrate also has the **store** that puts rows on the row face and edges on the edge face. From `projects/.agent-work/factory/iotadb/src/ontology/store/mod.rs:451-478` (`put_row`) and `:566-578` (`put_relationship`), `OntologyStore::put_row(kind, id, value)` writes a single row keyed by `(kind, id)`, and `put_relationship` writes an edge keyed by `(from_entity_id, to_entity_id)`. The `(kind, id)` key matches the swh-shape's `origin / snapshot / release / revision / directory / content` Tables, and the edge key matches the eight edge tables in the table-schema memo.

`OntologyStore::load_ontology(&Ontology)` (substrate `store/mod.rs:687-720`) is the one-shot write of an entire ontology: it walks `Ontology.object_types` and writes each as a `put_row("object_type", id, &ot)`, the same for `space`, `value_type`, `link_type`, `action_type`, `function`, and the `entity` rows. This is the call that publishes the swh-shape ontology as rows on the row face, ready for `column::fold(object_type, ...)` queries.

## 2. The swh-shape ontology, in Ptyktos's Foundry vocabulary

The swh-shape ontology is a single `Ontology` value, in the `code_search` space. Every entry below is a row to be written by `OntologyStore::load_ontology`. The shape is preserved as the swh-shape contract that the table-schema memo is the storage shape for.

### 2.1 Spaces and value types

| kind | id | name | description |
|---|---|---|---|
| `space` | `swh` | "Software Heritage code-search space" | the namespace for swh-shaped rows |
| `value_type` | `vt:visit_status` | "Visit status" | `Full | Partial` from `rust/src/labels.rs` |
| `value_type` | `vt:visit_type` | "Visit type" | `Unknown | Archive | Misc | Package | Push | Vcs | VcsCheckout` |
| `value_type` | `vt:permission` | "Permission" | unix-style mode bits used by `dir:cnt` labels |
| `value_type` | `vt:branch_name` | "Branch name" | `bytes` → utf-8; the swh-graph `EdgeLabel::Branch` payload |
| `value_type` | `vt:swhid` | "SWHID" | the 40-char sha1 of the typed node |
| `value_type` | `vt:node_id` | "NodeId" | the iotaDB-internal `NodeId` (u64) |
| `value_type` | `vt:archive_ref` | "ArchiveRef" | the Webfold `ArchiveRef` tuple (path, record id, byte offset) |

### 2.2 Object types (one per swh-graph `NodeType`)

| `object_type_id` | name | property types |
|---|---|---|
| `ot:origin` | "Origin" | `swhid: vt:swhid`, `url: <FieldType::String>`, `visit_type: vt:visit_type`, `first_seen: <FieldType::Date>`, `last_seen: <FieldType::Date>`, `archive_ref: vt:archive_ref` |
| `ot:snapshot` | "Snapshot" | `swhid: vt:swhid`, `origin_key: vt:node_id`, `visit_timestamp: <FieldType::Date>`, `is_full_visit: <FieldType::Boolean>`, `visit_type: vt:visit_type`, `archive_ref: vt:archive_ref` |
| `ot:release` | "Release" | `swhid: vt:swhid`, `target_rev: vt:node_id`, `name: <FieldType::String>`, `message: <FieldType::Text>`, `author_id: <FieldType::Number>`, `author_date: <FieldType::Date>`, `author_date_offset: <FieldType::Number>`, `archive_ref: vt:archive_ref` |
| `ot:revision` | "Revision" | `swhid: vt:swhid`, `parents: <FieldType::Array(Box<FieldType::Number>)>`, `root_dir: vt:node_id`, `author_id: <FieldType::Number>`, `committer_id: <FieldType::Number>`, `author_date: <FieldType::Date>`, `committer_date: <FieldType::Date>`, `message: <FieldType::Text>`, `archive_ref: vt:archive_ref` |
| `ot:directory` | "Directory" | `swhid: vt:swhid`, `entries: <FieldType::Array(Box<FieldType::Object>)>`, `archive_ref: vt:archive_ref` |
| `ot:content` | "Content" | `swhid: vt:swhid`, `length: <FieldType::Number>`, `is_skipped: <FieldType::Boolean>`, `language: <FieldType::String>`, `license_id: <FieldType::String>`, `archive_ref: vt:archive_ref` |

The `entries: Array(Object)` is the place where swh-graph's `EdgeLabel::DirEntry` is folded into a `directory` row (per the architecture memo §3 / table-schema memo §2.5). Each entry carries `(label_name_id, mode, target_kind ∈ {dir, cnt}, target_key)`. Storing them as a typed array keeps the face call for `edge::reach(Directory, dir:cnt)` to a single column read.

### 2.3 Link types (one per swh-graph edge)

The cardinality and direction follow the swh-graph edge table. `specializes` is `None` for all of them in the v1 catalogue; the `rev:rev` link type is the parent edge, and the `rev:rev→rev:rev` specialization is left for a future task if we want to model the octopus-merge edge.

| `link_type_id` | from | to | cardinality | swh-graph edge |
|---|---|---|---|---|
| `lt:ori_snp` | `ot:origin` | `ot:snapshot` | `OneToMany` | `ori:snp` |
| `lt:snp_rel` | `ot:snapshot` | `ot:release` | `OneToMany` | `snp:rel` |
| `lt:snp_rev` | `ot:snapshot` | `ot:revision` | `OneToMany` | `snp:rev` |
| `lt:rel_rev` | `ot:release` | `ot:revision` | `OneToOne` | `rel:rev` |
| `lt:rev_rev` | `ot:revision` | `ot:revision` | `ManyToMany` | `rev:rev` (parents) |
| `lt:rev_dir` | `ot:revision` | `ot:directory` | `OneToOne` | `rev:dir` |
| `lt:dir_dir` | `ot:directory` | `ot:directory` | `OneToMany` | `dir:dir` (folded into `directory.entries`) |
| `lt:dir_cnt` | `ot:directory` | `ot:content` | `OneToMany` | `dir:cnt` (folded into `directory.entries`) |

The fold of `lt:dir_dir` and `lt:dir_cnt` into the `directory` row's `entries` array means a face-call traversal of those two link types is a `column::fold(directory, target_kind = dir or cnt)` predicate on the entries array, not a hop on a separate edge table. The collapse is sound because swh-graph emits them as `EdgeLabel::DirEntry` labels on the `directory` node, not as first-class edge rows; the substrate already supports typed array columns on the row face, so no schema gymnastics are needed.

### 2.4 Action types (one per ingest or maintenance op)

Action types are operational: they declare what an "ingest commit" or "invalidate snapshot" does to the rows and edges. The list below is the minimum needed to keep the substrate's change-event log meaningful.

| `action_type_id` | name | parameters | effects |
|---|---|---|---|
| `at:ingest_origin` | "Ingest Origin" | `url: String` | create `ot:origin` row + link to the `source:webfold_capture` source |
| `at:ingest_snapshot` | "Ingest Snapshot" | `origin_key: vt:node_id`, `visit_timestamp: Date` | create `ot:snapshot` row + `lt:ori_snp` edge |
| `at:ingest_release` | "Ingest Release" | `snapshot_key: vt:node_id`, `name: String` | create `ot:release` row + `lt:snp_rel` edge + `lt:rel_rev` edge |
| `at:ingest_revision` | "Ingest Revision" | `parents: Array<Number>`, `root_dir: vt:node_id` | create `ot:revision` row + `lt:rev_rev` edges + `lt:rev_dir` edge |
| `at:ingest_directory` | "Ingest Directory" | `entries: Array<Object>` | create `ot:directory` row |
| `at:ingest_content` | "Ingest Content" | `length: Number`, `is_skipped: Boolean` | create `ot:content` row |
| `at:invalidate_snapshot` | "Invalidate Snapshot" | `snapshot_key: vt:node_id`, `at: Date` | mark `lt:ori_snp` edge's `invalid_at` (per the substrate's edge face contract — the edge row itself is updated) |
| `at:rebuild_posting` | "Rebuild Posting Index" | `entity_kind: String` | call `Db::rebuild_posting` for the given `Model` (per the substrate's `Db` API) |

The `effects: Vec<ActionEffect>` is the substrate's existing field; the catalogue only declares one rule per action: the `description` must say "the change is recorded in the `OntologyEvent` log as `RowChanged` / `RelationshipChanged`". A future rule engine can validate this; for v1 we record the event and let the typed schema check the row.

### 2.5 What is **not** in the v1 catalogue

- No `ot:person`. The swh-graph `_sensitive` example dataset has person hashes; the architecture memo §6.1 said they would either go on a separate `person` hashtrinity `Table` or be elided. The v1 catalogue elides them.
- No `ot:skipped_content` and no separate `visit` node. The swh-graph data model does not give `OriginVisit` a node type; the visit metadata lives on the `ori:snp` edge label. The catalogue encodes it on the `ot:snapshot` row instead of a new `ot:visit` row, which keeps the substrate's edge face contract.
- No specialisation on the `lt:rev_rev` link type. The octopus-merge edge is a future-proofing, not a v1 concern.
- No `at:rebuild_vector`. The vector face is optional; rebuilding it is a deploy-time decision, not an ontology action. Add it when a vector arm is wired.

## 3. Generating and publishing the catalogue

Three steps, in this order:

1. **Build the `Ontology` value in code.** Each row in §2 maps to one `ObjectType` / `LinkType` / `ActionType` / `ValueType` constructor call. The `space` is a single `Space` value. The catalogue is one `Ontology { ontology_id: "swh-shape-v1", spaces, object_types, value_types, link_types, action_types, ... }` value. A function `fn swh_shape_ontology() -> Ontology` is the one place to add or remove a type.
2. **Write it through `OntologyStore::load_ontology`.** That call walks the value and emits one `put_row` per type and one `put_relationship` per link. The substrate's `OntologyEvent` log records each write, so an auditor can replay the catalogue into a fresh store.
3. **Round-trip it through OWL/Turtle for review.** The substrate's ontology module exports `owl` (per the module doc at `mod.rs:78-86`); the call chain is `OntologyStore::owl_vocabulary(&ontology) -> String` (Turtle) and `OntologyStore::import_owl(text) -> Result<Ontology, _>`. The round-trip is the adversarial-review shape: render the catalogue, give it to a reviewer, ask them to lift it back, and assert `import_owl(owl(ontology)) == ontology` for the structural fields. A failure is a finding, not a string difference.

The round-trip is what makes the v1 catalogue a **publication** and not a private data file: every other Ptyktos service that wants to use the swh-shape code-search substrate reads the same `Ontology` from the same `OntologyStore`. The blog 04 / 06 K=4 combinator view is unchanged: the face-call ladder on top of the catalogue is a single typed plan, not a one-off script.

## 4. Ingest of an swh-graph archive

The ingest is the path that turns swh-graph's on-disk `compressed/`, `orc/`, or `parquet/` files into the hashtrinity `Table` rows and edge rows. The substrate's `Db` API already does the row/column side; this section is about the edge side and about the order of writes.

For each `NodeType` in turn, the ingest script does:

1. Open the swh-graph archive at the given `basepath`. The substrate does not need `SwhUnidirectionalGraph` (that is swh-graph code we explicitly do not vendor); the ingest script can read the `compressed/` or `parquet/` files directly. The script uses the swh-graph `proto/swhgraph.proto` `StatsResponse` to know the `num_nodes_by_type` per type, then iterates each type one at a time.
2. For each `Origin(url)` in the swh-graph archive, call `OntologyStore::put_row("origin", swhid, &Origin { url, ... })` and emit the `RowChanged { kind: "origin", id, ... }` event. The substrate's `put_row` already does this; the only new bit is that the row's payload is sourced from the swh-graph archive.
3. For each `Snapshot` reachable from an `Origin` (the `ori:snp` edges), call `OntologyStore::put_row("snapshot", swhid, &Snapshot { ... })` followed by `OntologyStore::put_relationship(Relationship { from_entity_id: ori, to_entity_id: snp, relationship_type: "ori_snp", properties: [...] })`. The properties are the visit metadata (`visit_timestamp`, `is_full_visit`, `visit_type`).
4. Repeat for `Release` / `Snapshot→Release` / `Snapshot→Revision` / `Release→Revision` / `Revision→Revision` / `Revision→Directory` / `Directory→Directory` / `Directory→Content` in the order given by swh-graph's `StatsResponse.num_arcs_by_type` (this is the order in which the archive's compressed graph file is laid out; ingest in order keeps the substrate's `merge_from` happy if the ingest is forked).
5. For each `Directory`, the `entries: Array(Object)` is the swh-graph `EdgeLabel::DirEntry` set, already structured per row. The script does not emit `lt:dir_dir` / `lt:dir_cnt` as separate edges; it folds them into the row.
6. For each `Content`, the script also appends the content's tokens to the `PostingIndex` via the substrate's `Db::search` / `Db::search_prefix` (per the `lib.rs:8198-8250` `posting_index` and `vector_index` methods) when the content is non-`is_skipped`. This is the `at:rebuild_posting` action; calling it on the way in is the cheaper path.

The ingest is **not** idempotent on its own: re-running it will write duplicate rows. The substrate's `OntologyStore::put_row` overwrites on `(kind, id)` (per `store/mod.rs:451-460`), so duplicates are safe on the row face, but edge writes are also last-write-wins. The correct idempotency primitive is the substrate's `merge_from` + a `fork` of the lake, as described in `Lorelake::merge_from` (`lib.rs:3623-3690`): fork the lake, ingest into the fork, run the integrity check (e.g. `swh-graph`'s `e2e-check.json`, which the substrate reads from the same archive directory), then `merge_from(fork)` if the check passes. This is the right place to use the substrate's sandbox pattern; the architecture memo §3 / table-schema memo §2.5 said the substrate supports the fork pattern, and the `OntologyStore` already rides the substrate's `Lorelake`.

The ingest is **also** the right place to populate the `archive_ref` column on every row. The Webfold capture record carries the byte range of the source on disk; the script reads it from the swh-graph archive's `meta/export.json` (per `meta/e2e-check.json` and the layout in the table-schema memo §1). Every `put_row` call gets the `archive_ref` from this file. The substrate's `OntologyEvent` log records the `archive_ref` for each row, so an auditor can recover the byte range from the event log alone.

## 5. The OWL/Turtle round-trip, as the adversarial-review shape

The substrate's `Ontology` derives `hashtrinity::Term` (per `foundry.rs:33-50` et al.), so the round-trip is a term-level operation, not a JSON parse:

```
let ontology: Ontology = swh_shape_ontology();
let turtle: String = store.owl_vocabulary(&ontology);
let parsed_back: Ontology = store.import_owl(&turtle).expect("import_owl");
assert_eq!(parsed_back.object_types.len(), ontology.object_types.len());
// ... per-type structural equality, not byte equality, on the fields the catalogue cares about
```

The structural-equality assertion is the test: it asks "did the round-trip preserve the type, the from/to object ids, and the cardinality?" A reviewer who finds a difference between `ontology.object_types[ot:content]` and `parsed_back.object_types[ot:content]` is finding a real bug in `owl` or in the catalogue, not a string-formatting difference. The substrate's `owl` module is the right place to do this round-trip; the architecture memo §3 / table-schema memo §6 said no swh-graph compressed files are vendored, and OWL/Turtle is a substrate export, not an import. The same round-trip is the publication format: the v1 catalogue is the Turtle text committed to the repo, with `swh_shape_ontology()` as the source of truth and the Turtle as a built artifact.

## 6. Three implementable next steps

1. **Catalogue generator.** A single Rust function `pub fn swh_shape_ontology() -> Ontology` that produces the v1 catalogue described in §2. The function is the source of truth; the Turtle text in `webfold-dag/reports/iotadb-code-search-ontology-turtle.ttl` is a build artifact. DoD: `swh_shape_ontology()` returns the v1 catalogue, and `import_owl(owl_vocabulary(ontology))` round-trips structurally.
2. **Ingest script for the swh-graph example dataset.** A small Rust binary that reads `swh/graph/example_dataset/compressed/example.{graph, properties, ef, fmphgo, …}` and writes the rows/edges to an `OntologyStore`. The script does not vendor swh-graph code; it reads the swh-graph on-disk format directly. DoD: 5,000+ nodes / 1,000+ edges ingested, `e2e-check.json` integrity check passes, `swh-shape-v1` ontology present in the store.
3. **Two face-call micro-benchmarks.** The row-face and edge-face micro-benchmarks named in the architecture memo §6 and the table-schema memo §5, run on the ingested example dataset. DoD: three-column report (quality, speed, baseline) with named file paths, hashes, and a negative control.

These are still not executed in this commit. When they are, the three files become `webfold-dag/reports/iotadb-code-search-ontology-catalog.{rs,toml}`, `webfold-dag/reports/iotadb-code-search-ingest-report.md`, and the two bench reports referenced above.

## 7. Evidence pointers

- Substrate ontology types: `projects/.agent-work/factory/iotadb/src/ontology/mod.rs:120-225` (the schema and instance half) and `projects/.agent-work/factory/iotadb/src/ontology/foundry.rs:32-99,487-518,902-911` (the Foundry vocabulary and the `Ontology` value).
- Substrate store: `projects/.agent-work/factory/iotadb/src/ontology/store/mod.rs:451-478` (`put_row`), `:566-578` (`put_relationship`), `:687-720` (`load_ontology`), `:906-947` (`build_features`, the typed feature builder that reads edges then row properties).
- Substrate `Relationships`: `projects/.agent-work/factory/iotadb/src/ontology/relationships.rs:32-280` (the Zanzibar-style `Tuple` + `Relationships` store, the `expand` / `objects_of` / `relations_of` walks, the `check` membership oracle, the `forget` erasure primitive).
- Substrate reasoning: `projects/.agent-work/factory/iotadb/src/ontology/reasoning.rs:1-160` (`reachable_object_types` and `reachable`, the schema-level and instance-level walks; both port `Iotadb.lean`'s `reach` fixpoint shape with the honesty caveat from the module doc).
- Substrate merge primitive: `projects/.agent-work/factory/iotadb/src/lib.rs:3623-3690` (`Lorelake::merge_from`, the sandbox-pattern fork primitive).
- swh-graph types and edges: `SoftwareHeritage/swh-graph` at `master`, `rust/src/swhtype.rs:8-50` (six `NodeType`s), `rust/src/labels.rs` (the `EdgeLabel` variants and `VisitType` / `VisitStatus` / `Permission` enums), `proto/swhgraph.proto:1-200` (the RPC surface and the `StatsResponse.num_arcs_by_type` field).
- swh-graph ingest sources: `swh/graph/example_dataset/compressed/` (the bundled example), `swh/graph/example_dataset/parquet/` (the alternative layout), `meta/e2e-check.json` (the integrity check).
- Ptyktos engine priors: `webfold-dag/docs/diagrams-engine.md:122-125` (the five face call names), `:150-160` (the trichotomy two-channel cancel), `:246-247` (the unimplemented-planner caveat).
- Earlier memos in this series: `webfold-dag/reports/github-scale-code-search-research-memo.md`, `webfold-dag/reports/iotadb-github-code-search-architecture-memo.md`, `webfold-dag/reports/iotadb-code-search-table-schema-memo.md`.

## 8. DoD for this memo

- A v1 catalogue in Ptyktos's `Ontology` vocabulary, with six `ObjectType`s, eight `LinkType`s, eight `ActionType`s, and eight `ValueType`s, all named after swh-graph's public types.
- The OWL/Turtle round-trip is the adversarial-review shape, with structural equality as the assertion.
- The ingest path is one Rust binary, no swh-graph code vendored, idempotent under `Lorelake::merge_from` sandbox.
- Three implementable next steps are named, with explicit output paths, so the next commits are measurable.
- No sixth face, no swh-graph code dependency, no competitor performance or scale claim.
