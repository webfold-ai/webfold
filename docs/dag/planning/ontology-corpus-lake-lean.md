# The ontology estate, the corpus, the lake, and the Lean path — what is done, what is not

**Date:** 2026-11-24. **Branch:** `yokoszn/not-done` (PR webfold-ai/webfold#205).
**Companion:** `docs/dag/planning/not-done-and-how.md` (the search-core and action-guard gaps,
and the five laws everything obeys).

This is the survey the owner asked for, over the **operately** record and the code, with the
formats named exactly, the roadmap's done/not-done split, and the items that could not be
established in this pass named as gaps rather than guessed.

---

## 1. The ontology estate — what we actually have

### 1.1 The domain ontologies (iotadb, `src/ontology/`)

Fifteen modules, each a domain vocabulary over the same store:

| module | domain |
|---|---|
| `agent_sessions.rs` | agent sessions, turns, tools called |
| `board.rs` | the board (work items, columns) |
| `civic.rs` | civic/public entities |
| `codebase_memory.rs` | code, symbols, files |
| `conflicts.rs` | conflicts and their resolution |
| `dbx.rs` | the dbx surface |
| `foundry.rs` | the foundry (builds, artefacts) |
| `geopolity.rs` | jurisdictions, sanctions, entities across jurisdictions |
| `infra.rs` | infrastructure (hosts, services, deployments) |
| `reasoning.rs` | reasoning records |
| `reflect.rs` | reflection/eval records |
| `relationships.rs` | relationships between entities |
| `trust_safety.rs` | trust and safety signals |
| `store/` | the store itself: `mod.rs`, `owl.rs`, `import.rs` |

`sangdb/src/ontology/` was the old home; the merge into **one iotaDB (one repo, one vocabulary)**
is the recorded decision (operately: "B.1 Merge design: host iotadb, one workspace,
engine/wire/lake/auth/ontology module map").

### 1.2 The store — the API that everything else uses

`src/ontology/store/mod.rs`, `OntologyStore`:

- **rows**: `put_row(kind, id, value)`, `get_row`, `get_row_term` — typed values over
  `AsTerm`, so a row's value is a `wirefold::codec::syntax::SyntaxTerm`.
- **indexes**: `index_name(name, kind, id)`, `search_by_token(kind, token)` — the token face.
- **spaces**: `object_types_by_space()` — the object-type census, as a `Table<String, i64>`.
- **relationships**: `put_relationship`, `relationships_from(entity_id)` — the edge face.
- **edits**: `apply_edit(&OntologyEdit)`, `load_ontology(&OntologyModel)`,
  `store_extraction(schema, entity)` — the write path.
- **scenarios**: `materialize(&Scenario)`, `merge_scenario(&mut Scenario)` — the fold and the
  merge, the two operations that decide what a scenario *is*.
- **events**: `OntologyEvent`, `emit_event`, `poll_events` — the stream.
- **counts**: `fold_count(dim, key, value)`, `read_count` → `CountStat { mean, variance }`,
  `merge_counts` — the counter face, with a mean and a variance (a **cell**, in apeiron's terms:
  the exact mean plus the spread).
- **thresholds**: `check_threshold(...)` — the gate.
- `project_as_interface(...)` — the projection the agents consume.

### 1.3 The formats — named exactly

The formats are **not** "OWL, SPARC, RDL". Here is what the code and the upstream ontologies
actually are:

| format | what it is | our support |
|---|---|---|
| **OWL 2** | the Web Ontology Language: classes, object/datatype/annotation properties, domain/range, subclass hierarchy, labels, comments | **supported** — `src/ontology/store/owl.rs` walks it |
| **Turtle** (`.ttl`) | the Turtle serialisation of RDF | **supported** — `wirefold::codec::syntax::Surface::Turtle` → `parse_surface` |
| **RDF/XML** (`.rdf`, `.owl`) | the XML serialisation of RDF | **supported** — `Surface::RdfXml` → `parse_surface` |
| **RDF** | the triple model underneath both | supported through the two surfaces above |
| **SEPA** | Smart Energy Grid Application Ontology (EPRI) | named as an ontology that **ingests directly** |
| **SAREF** | the Smart Applications and Reference for Energy-domain ontology (ETSI) | named as ingesting directly |
| **OEO** | the Open Energy Ontology (EUC) | named as ingesting directly |
| **Brick** | the building-ontology schema (US DOE) | named as ingesting directly |
| **SHACL** | shapes for validating RDF graphs | **not present** — no shapes, no validator |
| **SPARQL** | the RDF query language | **not present** — no query surface |
| **JSON-LD / OBO / RDF-star** | other serialisations/profiles | **not present** |

The lift, exactly as `owl.rs` documents it: the parsed surface is
`Bu { subject_iri → Bu { predicate_iri → Fourth([object_term, …]) } }`, and the walker turns it
into our `Ontology` — a subject whose `rdf:type` is `owl:Class`/`rdfs:Class` becomes an
**ObjectType**; `owl:ObjectProperty`/`owl:DatatypeProperty`/`owl:AnnotationProperty`/`rdf:Property`
become a **PropertyType** placed on its `rdfs:domain`'s ObjectType, with `rdfs:range` recorded as
the `FieldType` of the `ValueType`; `rdfs:subClassOf` carries the hierarchy into `link_type_ids`;
`rdfs:label` → `name`; `rdfs:comment` → `description`.

**What that means for the roadmap:** OWL is a *format*, and five concrete ontologies
(SEPA, SAREF, OEO, Brick, OWL) are *content* that ingests through it. "Support more formats" means
SPARQL (a query surface over what we ingest) and SHACL (a validation surface over what we ingest) —
not more serialisations of the same triples.

### 1.4 The Open-Ontology spec

operately holds **three copies** of "TraceNode open-ontology spec (T18)" in the Webfold space —
three copies of one document is itself a finding: the spec has no single home.

---

## 2. The roadmap, done and not done (from operately)

| record | space | state | what it is |
|---|---|---|---|
| **MemoryFold Context Plane: wire session, project, ontology, and Hermes** (goal: "Make agent context reliable through MemoryFold and ontology state") | Tasmanian Cloud | **outdated** | the project; milestone **M2 — Ontology and project-state projection** |
| **Project ontology neighbors into context** (`project-ontology-into-Gw3XoRd9SyNA16zDrDzZof`) | Tasmanian Cloud | **not started** | "Use the canonical bedrock OntologyStore to resolve project, task, artifact, blocker, and agent relationships… typed, provenance-bearing neighbors in ContextEnvelope; **no parallel vocabulary**" |
| **P4 — the ontology turn: entity-typed search with a citation on every edge** (`p4-the-ontology-turn-with-D5gPQ1ZzErQ5e1neOcOOrF`) | Webfold | **not started** | FollowTheMoney-shaped statements: an entity query becomes an edge-face reachability query with a citation on every edge; the 13 domain ontologies "stop being bookkeeping and become the query language"; a cycle in the citation edges is refused **at write**, not at read |
| **G0 durable ontology/Lorelake state** (`g0-durable-ontology-state-HjX2QNEwbeDS6aQgGbPoJx`) | Webfold | **not started** | why the ontology store's manifests are empty; commit versions; stop swallowing seal errors. **Blocked on 2026-10-25 because the disk was under 8 GB free — the disk is fine now (95 GB free), so this is unblocked and should be first** |
| **Absorb Tesseract/fabio-rovai ontology knowledge** (`absorb-tesseract-fabio-CfAIS9ICDDULX4SJv6ZJQf`) | Benchmarking | **not started** | 7 external sources: tesseractsemantics.com (research, use-cases, open-source, foundry-grade-machine-ontologies, biodiversity-register-ontology) and fabio-rovai/{industrial-ontology-crosswalks, open-ontologies}; scope narrowed to curator's notes plus small per-target additions |
| **Wire opsfold specs (SPEC-CORE-ONTOLOGY, SPEC-FLOW-ACCOUNTING) to fraud/eval outputs** | Tasmanian Cloud | **not started** | opsfold's SPEC-CORE-ONTOLOGY as first-class entities; FraudAssessment is in-memory only |
| **TraceNode open-ontology spec (T18)** | Webfold | document, **3 copies** | needs one home |
| **B.1 Merge design** (engine/wire/lake/auth/ontology module map) | Webfold | document | the merge into one iotadb |

**The done/not-done summary, honestly:** the *store* is built and rich (the API above). The
*content* is thin (fifteen domain modules, and the external ontologies unabsorbed). The *turn* —
ontologies as the query language — has not started (P4). The *durability* of what we already
write is broken (G0: the manifests are empty and the seal errors are swallowed). The *context
projection* has not started (the M2 milestone's task).

---

## 3. The SRE ontology — what we actually have

`webfold-dag/sre/` holds **four runbooks**, not an ontology:

- `runbook-hashtrinity-fold.md`
- `runbook-intent-retry.md`
- `runbook-kleis-rotation.md`
- `runbook-lake-durability.md`

What is missing: the **SRE ontology** as such — the incident/alert/runbook/service vocabulary that
would let "which runbook covers this symptom" be a *query* over the ontology instead of a grep.
The pieces are there (the domains, the relationships face, the token index); the **SRE vocabulary
itself** — incident, symptom, mitigation, escalation, service, dependency, blast radius — is not.

**How, from the basis:** an SRE ontology is a **domain module** like the other fourteen
(`src/ontology/sre.rs`), whose types are `ObjectType`s and whose edges are `Relationship`s; the
runbooks become rows carrying their path and their front-matter, so the edge from a symptom to a
runbook is data, not prose. The "which runbook covers this" query is then a `relationships_from`
walk — the edge face we already have.

---

## 4. The corpus, the cache, and object storage

### 4.1 What is on the machine now

- the ontology store's `chunks/` — **15.2 GB** of ontology chunks.
- `.webfold` — 15.25 GB in total.
- `~/.cache` — 15.7 GB (of which `cargo-target` 2.5 GB, `webfold-target-main` 1.1 GB).
- The durable store has `durable_fs.rs`, `posting_durable.rs`, `resp_durable.rs`, `event_log.rs`,
  `raw_sync.rs` — the durable layer exists.

### 4.2 What is missing — the owner's four asks

1. **Way more caching of results.** There is no result cache as a first-class object: no
   content-addressed key for "this query at this corpus version", no hit accounting, no
   invalidation rule. **How:** the cache key is the **content address** of (query plan, corpus
   manifest) — the same canonical-bytes discipline as the Writ and the receipt (**L3**) — so a
   cache entry is *provably* about that corpus version. The cache value is the fused ranking plus
   its **cell** (exact score and bound), so a cached answer can be pruned or re-bounded without
   re-querying (**L1**).
2. **Progressive building out of the corpus.** The corpus is built all-at-once or not at all:
   there is no resumable, incremental builder, and the manifest is empty when the build fails
   (G0). **How:** the corpus is a **link** (a sequence of segments) — directional, therefore
   **chained**, never parallel-merged (**L2**). The manifest is the chain head: each segment
   commits its predecessor's hash, so a partial corpus is a **prefix**, not a corrupt whole, and
   the build resumes at the first segment whose hash does not match.
3. **Store it in S3 (Cloudflare R2, Wasabi).** **The wire already exists — I had this wrong.**
   `iotadb/src/s3.rs` is the **S3-compatible object store face** over lorelake: `GET`/`PUT`/`HEAD`/
   `DELETE`/`ListBuckets`/`CreateBucket`/`ListObjects` routed under `/s3/`, with **snapshot
   isolation** rather than a `Mutex` (`Versioned<Lorelake>`: pin an `Arc` per read, clone-and-
   publish per write). `iotadb/src/s3_loop.rs` is the **manifest-driven S3 loop** (G4): **PUBLISH**
   puts every chunk as `chunks/<hash>` (the chunk hash *is* the object key), the manifest as
   `manifests/<hash>` (one TSV line `<hash>\t<parents>\t<total_bytes>\t<chunks>\t<toc>` — the
   same shape `seal_to_dir` writes on disk), and the ref as `refs/<name>`, updating the ref with an
   **atomic compare-and-swap** (`If-Match: <etag>`, `If-None-Match: *` on first creation) — the
   conditional verbs are signed at the SigV4 layer because hashtrinity's client does not expose
   them, and hashtrinity is not edited. **REPLICATE** lists the manifests and refs, fast-forwards
   the local ref with `Lorelake::is_ancestor_in` (divergence is reported, never overwritten),
   computes `missing_chunks`, fetches only those with keep-alive range GETs, and **re-hashes every
   fetched chunk (BLAKE3)** and refuses a mismatch loudly. **COLD START** fetches only the manifest
   and the ref, registers chunks lazily, and serves a read by fetching only the chunks the query
   needs (the manifest's TOC zone maps prune before a byte is read). The client is
   endpoint-parameterised (`with_endpoint`, `with_allow_http`, path-style buckets), so any
   S3-compatible provider is one configuration away; `StoreCapabilities` is **probed at startup**
   and the store's *actual* guarantee is named rather than assumed. lorelake's own docs name
   "garage / rustfs / wasabi — anything `transport::sync::s3::S3` speaks". **What is not located
   in the trees I read is the multi-provider *aggregation* itself** (spreading or failing over
   across several stores): I did not find it in `iotadb/src`, and it is probably in `transport` or
   the conduit overlay mesh. That is now recorded as a question, not as an absence.
4. **Flesh out Lorelake so it is usable** — §5.

---

## 5. Lorelake — what it already is (read the code, not the roadmap)

**The lake is far more complete than the roadmap suggests.** `iotadb/src/lib.rs`:

**The versioned store — three layers, the way DVC/Oxen/git split it.**

```rust
pub struct Lorelake {
    chunk_size: (usize, usize, usize),
    chunks: ChunkStore,               // the bulk
    manifests: Store<String, Version>, // version -> chunk list
    refs: Store<String, String>,       // name -> current version
}
```

**Versions are content-addressed, and the hash is BLAKE3.** `Version::content_hash()` folds the
chunk hashes (newline-separated), then the parents, then the TOC — *content plus parent*, so an
unchanged re-commit resolves to the same hash and **stores nothing new**. The primitive is
`wirefold::crypto::blake3` + `to_hex`, the same one the transport layer uses, so the naming is
one across the stack. The metadata (**`Note`**: timestamp, author, message) is deliberately
**beside** `Version` and keyed by the version hash: folding a timestamp into the hash would break
dedup and turn every idempotent save into a new object.

**Sync has a vocabulary already**: `Received::{FastForwarded, AlreadyHave, Diverged { ours, theirs },
Rejected}`, and `Lorelake::merge` resolves a divergence — the caller must produce the reconciled
content. `LogEntry` is (version, parent, total_bytes, note).

**`Clone` is load-bearing, not incidental.** `Versioned<Lorelake>` implements the
pointer-swap-as-transaction read pattern in terms of the struct's own methods: a writer clones the
snapshot, mutates the clone (`commit`/`commit_onto`/`delete_ref`), publishes it; a reader pins an
`Arc` of a snapshot and reads through `resolve_ref`/`checkout`/`log` **with no lock held at all**.

**The seal already reports, and it already writes atomically.** `seal_to_dir(lake, dir) ->
io::Result<SealReport>` with `SealReport { chunks_written, chunks_skipped, versions, refs,
bytes_written, refs_behind, refs_diverged: Vec<RefDivergence>, rows, edges, posting, counts }`.
It is **incremental in the chunks** (the bulk) and a **full rewrite of the three index files**
(small — and a rewrite is what makes them atomic): `write_atomic` stages to a temp file and
renames, so "the loser simply loses the race — last writer wins, nothing is torn". Chunks are made
durable (the file and every bucket directory) **before anything names them**; a chunk of the right
length is skipped, and one of the wrong length is a torn leftover and is replaced rather than
trusted forever. `seal_to_dir_with<F: durable_fs::FsOps>(fs, lake, dir, defect)` is the same over
an injectable filesystem, and `durable_fs::Defect` is **the property checker's mutation seam** —
the negative-control machinery is already there.

**`.seed` is the one on-disk format, and it is specified byte for byte.**

```
[0][varint file_count][per file: varint relpath_len, relpath_utf8, varint size]
then every file's bytes concatenated in that same order
```

Pure: no filesystem, only `(relpath, contents)` pairs in and one blob out; byte-identical to
`sang clone <dir> -o <seed>` **without** `--compress`/`--ctx`/`--encrypt`. `seal(dir, seed)` is the
native directory walk plus `seal_bytes`; `open_seed(seed, dir)` is the inverse; `open_seed_bytes`
is the pure reader, and it **rejects** a `.seed` produced with those flags rather than silently
misreading it. "five faces, one `Table`, one `.seed`, no engine zoo."

**So what is actually missing** — the gaps are narrower than the roadmap says:

| gap | why it blocks use | the recipe |
|---|---|---|
| **G0: the ontology manifests come out empty and the seal errors are swallowed** | a seal that silently seals nothing is worse than no seal: the reader cannot tell an empty lake from a broken one | the failing test first; then the error must **surface** — `seal_to_dir` already returns `io::Result<SealReport>` with `chunks_written`/`chunks_skipped`/`refs_diverged`, so the fix is that the *caller* stops swallowing it and the manifest stops being empty; the `Defect` seam is how the negative control is done |
| **the multi-provider aggregation is not located** | the S3 *face* and the manifest-driven *loop* exist; what spreads or fails over across several stores is not in `iotadb/src` | **a question for the owner, not a gap to invent**: it is most likely in `transport::sync::s3` or the conduit overlay mesh (the S3 face's own header says "the overlay mesh provides distributed transport"). The loop's `StoreCapabilities` probing and the endpoint-parameterised client are the two pieces the aggregation would sit on |
| **no CLI** | there is no way to seal, open, verify or inspect a lake without writing Rust | `lake seal`, `lake open`, `lake verify`, `lake stats` — thin wrappers over the same library the server uses |
| **the corpus builder is not resumable at fragment granularity** | an interrupted build leaves nothing usable (G0's root cause) | the builder's plan is a **diff** of ideal against actual — the exa-d shape (§6.3) — and the unit is the **version** (a chunk list) with `Version::content_hash` as the identity, so a partial build is a prefix of the chain |
| **the corpus has no column-level unit** | exa-d's "surgical updates" patch **one column of one fragment**; our unit is the version, so changing one derived column rewrites the version | the *ontology* gives us the typed-column contract to declare them: `ObjectType` is the column, `PropertyType` on its `rdfs:domain` with `rdfs:range` as the `FieldType` is the typed dependency. This is the ontology turn (P4) arriving from the storage side |
| **the segment format is specified, but the *lake*'s file-level layout is not** | `.seed` is specified; the lake's directory (bucket layout, index file names, the TOC's zone maps) is only in the code | write the lake's layout down the way `.seed` is written down — as a format spec with a reader that rejects what it does not understand |

## 6. The DAG documentation, and the exaDAG review

### 6.1 Our DAG

`webfold-dag/` holds: `blog/`, `docs/` (`diagrams.md`, `diagrams-engine.md`), `eval/`, `planning/`,
`proof/` (a Lean package: `lakefile.lean`, `WebfoldDAGAudit.lean`, `controls.sh`), `reports/`,
`sre/`, `tools/`.

**The review, on our side, has three parts:**
1. **The claims.** Every performance claim in `docs/` and `reports/` must name its machine, its
   corpus version, its measurement command and its scope — the evidence grades of **L5**.
2. **The proof.** `WebfoldDAGAudit.lean` is the audit; the claim "the DAG's edges are acyclic" is
   a **Lean** statement, so it should be discharged, not asserted.
3. **The correspondence.** The DAG the docs draw and the DAG the code walks must be the same
   object; a diagram that has drifted from the implementation is worse than no diagram.

### 6.2 exa.ai's exaDAG — **NOT LOCATED; the review is blocked**

I could not find the article, and I am recording that rather than reviewing something I have not
read:

- `https://exa.ai/blog/exadag` → **404**
- `https://exa.ai/blog/{introducing-exadag, exa-dag, dag-search, exadag-search, search-dag}` → **404**
- `https://exa.ai/research/exadag` → **404**
- `https://exa.ai/llms.txt` (273 lines, the site index) → no "dag" or "graph" entry
- `https://exa.ai/sitemap.xml` → no "dag" URL
- `https://exa.ai/research` → no "dag" string
- `https://docs.exa.ai/llms.txt` → no "dag"
- arXiv `all:"ExaDAG"` → no paper

**What the review will check, once the URL is in hand** (the owner's question was about *their
performance claims*): (a) what the DAG's edges mean and whether the schedule is parallel or
serial; (b) the measured fan-out and the cache hit rate that make it pay; (c) whether "progressive"
means the corpus grows without re-running the whole thing — which is exactly our §4.2(2) gap;
(d) whether their numbers are end-to-end (including retrieval) or retrieval-only, and on what
corpus and hardware; (e) what, if anything, is *transferable* to us: the cache-key discipline
(**L3**), the chain-head manifest (**L2**), or only the framing.

**Ask:** paste the article's URL (or the PDF). The review is one fetch away.

---

## 7. Aeneas and Charon — the Lean path for all our code

**What they are:** **Charon** compiles Rust to LLBC (an intermediate representation); **Aeneas**
translates Rust's MIR into a pure λ-calculus and has backends for **F\***, **Coq**, **HOL4** and
**Lean**. They live at `/home/user/projects/aeneas` (with `charon/`, `charon-pin/`, `backends/`,
`bin/`, `docs/`).

**The owner's claim — "should be trivial being built from apeiron" — is nearly right, and the
nearly-part matters:**

- **Right:** apeiron already *is* Lean-proved (`Apeiron.Trichotomy.Basic`,
  `Apeiron.Trichotomy.NullBasis`, `Gates.fold_perm`, `Idempotents.idemPlus`, `normForm_mul`), so
  the algebra our crates are built on has a proof corpus we do not have to invent. A crate that is
  a thin wrapper over apeiron's cells, merges and folds translates into an obligation set that
  mostly mirrors lemmas that already exist.
- **Not trivial:** the translation is mechanical only for the *types*. The **obligations** — the
  facts a caller must establish (the cell's bound is an upper bound; the merge is associative;
  the split-and-recombine property holds) — have to be **stated** for our code, and the ones that
  do not follow from an existing lemma are where the real work is. A translation that produces
  400 unproved obligations is not a proof; it is a to-do list with a Lean syntax.
- **The gate that makes it real:** every obligation the extraction produces must be **discharged**
  or **explicitly bounded** (an `axiom`/`sorry` with a named reason and an owner). The count of
  `sorry`s is the metric — the corpus already reports it that way ("826 Lean files, 27,543
  theorem/lemma lines, 84 sorrys").

**The order:** (1) extract our own crates with Charon and see the obligation *shape* — before
writing a line of Lean, know whether the obligations are the ones apeiron already proves; (2)
map each obligation to an existing lemma; (3) discharge the remainder by hand; (4) make the
extraction part of the gate, so a new obligation is a red build, not a note. **Step 1 is cheap and
decides the rest** — it is a measurement, and it should be measured before anyone promises the
rest.

### 6.3 exa-d — the recorded source, read

**Found and read.** "exa-d: Data Framework to Process the Web", Hubert Yuan and Nitya Sridhar,
13 January 2026 (`https://exa.ai/blog/exa-d`). It is a **recorded source**: the design of Exa's
in-house data framework, written down. It is not a benchmark post.

**Its three layers.**

1. **The logical layer — the dependency graph.** The index is **typed columns with declared
   dependencies**: base columns are ingested data, derived columns *declare intent* (`derive_from`).
   Two consequences they name: the execution order comes from the graph rather than from
   hand-maintained scripts, and **column definitions are contracts** — the builder pattern enforces
   the types (`Tokenizer: str → Tensor`, `EmbeddingModel: Tensor → Tensor`), so a wrong
   transformation is caught when it is written.
2. **The storage layer — Lance on S3.** Data lives in **fragments with partial schemas**: not every
   fragment has every column, and missing derived columns are *expected*. The core operation is
   **writing or deleting a single column for a specific fragment without rewriting the rest of the
   fragment**. Three properties they name: precise-granularity updates (a new derived field touches
   only the files that hold the impacted columns, so efficiency survives as the column count grows);
   a **global view of column validity** — no auxiliary tables, no NULL-filled results, no external
   backfill bookkeeping, because the fragment metadata records which columns are present; and
   **targeted debugging** — a column can be deleted or invalidated for a handful of fragments.
   **The manifest** defines the dataset's contents and **updating it is an atomic operation on S3**;
   a process that changes the dataset must **race to commit to the manifest**, and if the manifest
   has moved on, its changes are **rebased onto the latest version** (easy for fragment patching).
   The manifest as the single source of truth is what makes the distributed interaction simple to
   reason about.
3. **The execution layer — compute only what is necessary.** Planning is a **diff**: the ideal
   state (every column populated) against the actual state (what the fragments really have), and
   what is missing is the work. A topological sort fixes the order, per-fragment granularity gives
   the parallelism, and **checkpoints after each fragment** stop an interrupted run from redoing
   work. The single execution rule is **compute the missing or invalid columns** — a new document
   and a changed embedding model take the *same* code path, and a backfill and an incremental
   update take the same code path. Underneath, the sorted graph becomes **Ray Data** jobs, gated
   by fragment completeness, with **Ray Actors** (stateful workers) that load the model once and
   stay alive, and separate actor stages per column so the GPU embeds one fragment while the CPU
   tokenizes the next and the network fetches a third.

**Their claims, and what kind they are.** The article makes **no numeric performance claim** — no
latency, no throughput, no "N× faster". What it claims is **structural**: parallelism from tens to
thousands of nodes; pipelining across heterogeneous resources; scheduling gated by completeness so
no redundant inference runs; precise updates without write amplification; one rule for backfills
and incremental updates. So the review is not "are the numbers right" — it is "do we have the same
properties, and can we measure them".

**What it changes in our plan** — five amendments, all in §4 and §5 above:

| our plan said | exa-d says | the amendment |
|---|---|---|
| "an immutable, content-addressed segment per object" | fragments carry partial schemas; one column of one fragment is written or deleted without rewriting the rest | **ours is already content-addressed** (BLAKE3 `Version::content_hash` = content plus parent, with `Note` beside it so timestamps never break dedup) — what we lack is the **column** granularity: our unit is the version, theirs is the fragment-column. The amendment is narrower than it looked: declare the columns, and patch one column without rewriting the version |
| "the manifest is the chain head; each segment commits its predecessor's hash" | the manifest is the **source of truth**, updated atomically on S3, with **rebase-on-conflict** | **ours already has the chain** (`Version::content_hash` folds the chunk hashes, the parents and the TOC) and **already has the conflict vocabulary** (`Received::Diverged`, `refs_diverged` in the `SealReport`, `Lorelake::merge`). What is missing is the *object-store* form of the commit: our index files are rewritten wholesale for atomicity, and on R2/Wasabi that is a **conditional put** (If-Match on the etag), with the losing writer rebasing onto the new manifest |
| "the corpus is a link, so it is chained and a partial corpus is a prefix" | planning is a **diff** of ideal against actual, per fragment, checkpointed | the builder's plan is a **diff over (fragment × column)**, topologically ordered, **checkpointed per fragment** — so an interrupted run resumes at the first missing cell, not at the first missing segment |
| "the ontology is the vocabulary; the lake is the storage" | the **type contract is the graph** (`derive_from`, typed columns) | **the OWL vocabulary we already lift *is* the typed-column contract system**: `ObjectType` is the column, `PropertyType` on its `rdfs:domain` with `rdfs:range` as the `FieldType` is the typed dependency, and `rdfs:subClassOf` is the inheritance. The corpus builder should **read the ontology** to know what derives from what. That is the ontology turn (P4) arriving from the storage side |
| "the segment format has no written spec" | the format is **Lance**, whose dataset API gives fragments, partial schemas, a manifest and atomic S3 commits | **half false, and the correction matters**: `.seed` **is** specified byte for byte (`[0][varint file_count][per file: varint relpath_len, relpath_utf8, varint size]` + the bytes, pure, byte-identical to `sang clone`, and `open_seed_bytes` rejects the compressed/ctx/encrypted variants rather than misreading them). What is unwritten is the **lake's directory layout** (bucket layout, index file names, the TOC's zone maps) — that should be written down as a format spec, the way `.seed` is. And the Lance decision remains open: adopt it, or carry the same four properties on our own versioned store — but do **not** re-invent `.seed` |

**The transferable pieces, ranked.** (1) the diff-as-planner (ideal against actual) — it is the
same shape as the "plan from statistics" gap in the search core, and the same shape as apeiron's
fold; (2) the manifest CAS + rebase; (3) the (fragment, column) granularity; (4) the actors
(stateful workers) for the model-heavy stages.

**What is not transferable.** Their scale (petabytes, thousands of nodes) is not our scale today;
the Ray Data dependency is not ours; and their typed-column contract system is **not** a licence to
import their framework — it is a specification we can satisfy with what we already lift.

---

## 7.1 The rule this document broke twice, and now obeys

**Read the code before writing about it.** Two sections of this document were first written from
the *roadmap* and the *operately descriptions* — and both were wrong in specifics: the lake's
format (`.seed` is specified byte for byte; BLAKE3 `Version::content_hash` was already
content-plus-parent; the seal already reports; the S3 wire already exists with the conditional
PUT, the chunk-hash-as-key and the re-hash-on-fetch). The corrections were worth more than the
first draft, because reading the code is what produced them.

So: **every claim about an existing thing in this document names the file it came from**, and
anything I could not locate is recorded as a **question or a gap**, never as an absence. A claim
without a file reference is a hypothesis, and the evidence grades say so.

## 8. The order, and the discipline

1. **G0 first** (the disk is unblocked; it is the smallest fix and it unblocks the lake).
2. **The lake's interface**: the segment spec, the CLI, the store trait with two backends
   (filesystem and object), the chain-head manifest.
3. **The corpus**: the resumable builder over the chain, then the object store (R2/Wasabi).
4. **The result cache**: content-addressed by (plan, corpus manifest), with the cell's bound.
5. **The ontology turn** (P4) and the SRE ontology, once the store's content is real.
6. **The Lean path**: extraction first, then the obligation mapping, then the gate.
7. **The exaDAG review**, the moment the URL exists.

**The discipline** (from the companion document): one agent at a time; `space report` in front of
each; **build on the box** (`box-run`), not on the laptop; every number with its evidence row and
its grade; every commit with its Arc Block and its Operately task id.
