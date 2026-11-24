# The ontology estate, the corpus, the lake, and the Lean path — what is done, what is not

**Date:** 2026-11-24. **Branch:** `yokoszn/not-done` (PR webfold-ai/webfold#205).
**Companion:** `webfold-dag/planning/not-done-and-how.md` (the search-core and action-guard gaps,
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

operately holds **three copies** of "TraceNode open-ontology spec (T18)" in the Ptyktos space —
three copies of one document is itself a finding: the spec has no single home.

---

## 2. The roadmap, done and not done (from operately)

| record | space | state | what it is |
|---|---|---|---|
| **MemoryFold Context Plane: wire session, project, ontology, and Hermes** (goal: "Make agent context reliable through MemoryFold and ontology state") | Tasmanian Cloud | **outdated** | the project; milestone **M2 — Ontology and project-state projection** |
| **Project ontology neighbors into context** (`project-ontology-into-Gw3XoRd9SyNA16zDrDzZof`) | Tasmanian Cloud | **not started** | "Use the canonical bedrock OntologyStore to resolve project, task, artifact, blocker, and agent relationships… typed, provenance-bearing neighbors in ContextEnvelope; **no parallel vocabulary**" |
| **P4 — the ontology turn: entity-typed search with a citation on every edge** (`p4-the-ontology-turn-with-D5gPQ1ZzErQ5e1neOcOOrF`) | Ptyktos | **not started** | FollowTheMoney-shaped statements: an entity query becomes an edge-face reachability query with a citation on every edge; the 13 domain ontologies "stop being bookkeeping and become the query language"; a cycle in the citation edges is refused **at write**, not at read |
| **G0 durable ontology/Lorelake state** (`g0-durable-ontology-state-HjX2QNEwbeDS6aQgGbPoJx`) | Ptyktos | **not started** | why `.ptyktos/ontology` manifests are empty; commit versions; stop swallowing seal errors. **Blocked on 2026-10-25 because the disk was under 8 GB free — the disk is fine now (95 GB free), so this is unblocked and should be first** |
| **Absorb Tesseract/fabio-rovai ontology knowledge** (`absorb-tesseract-fabio-CfAIS9ICDDULX4SJv6ZJQf`) | Benchmarking | **not started** | 7 external sources: tesseractsemantics.com (research, use-cases, open-source, foundry-grade-machine-ontologies, biodiversity-register-ontology) and fabio-rovai/{industrial-ontology-crosswalks, open-ontologies}; scope narrowed to curator's notes plus small per-target additions |
| **Wire opsfold specs (SPEC-CORE-ONTOLOGY, SPEC-FLOW-ACCOUNTING) to fraud/eval outputs** | Tasmanian Cloud | **not started** | opsfold's SPEC-CORE-ONTOLOGY as first-class entities; FraudAssessment is in-memory only |
| **TraceNode open-ontology spec (T18)** | Ptyktos | document, **3 copies** | needs one home |
| **B.1 Merge design** (engine/wire/lake/auth/ontology module map) | Ptyktos | document | the merge into one iotadb |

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

- `.ptyktos/ontology/chunks` — **15.2 GB** of ontology chunks.
- `.ptyktos` — 15.25 GB in total.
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
3. **Store it in S3 (Cloudflare R2, Wasabi).** Not started. **How:** the lake's segment format is
   the unit of object storage: an immutable, content-addressed segment per object, a manifest
   object for the chain head, and the object store is **one more `SegmentStore` implementation**
   beside the filesystem one — not a second story. R2 and Wasabi differ in endpoint, auth and
   egress; everything else is the same code path, so the interface is chosen by the **capability**
   (list, conditional put, range read), not by the vendor.
4. **Flesh out Lorelake so it is usable** — §5.

---

## 5. Lorelake — what it is, and what "usable" means

`Lorelake` is the lake face of the merged iotadb. Its surface (from the repo's own rules) is
`commit_indexed` with `IndexInput::time` zone maps, `append_indexed`, `artifact`, and
`seal_to_dir`/`load_from_dir`.

**What is not usable today, concretely:**

| gap | why it blocks use |
|---|---|
| **G0: the manifests are empty and the seal errors are swallowed** | a sealed lake that silently seals nothing is worse than no lake: the reader cannot tell an empty lake from a broken seal. **This is the first thing to fix.** |
| **no object-store backend** | the lake is filesystem-only, so it cannot be a corpus store (R2/Wasabi) |
| **no resumable build** | a corpus build that dies at 80% leaves nothing usable (G0's root cause) |
| **no CLI** | there is no way to inspect, seal, verify or open a lake without writing Rust |
| **the segment format has no written spec** | the format is the interface; an unspecified format is not an interface |
| **no round-trip test across a store boundary** | "seal_to_dir then load_from_dir" is only tested where both sides are the same implementation |

**How, from the basis:** the lake's manifest is the **chain head** of a `link` (**L2**) — each
segment carries its predecessor's hash, and the head names the corpus version. Sealing must
**fail loudly**: a seal that cannot write every segment is an error, not a warning (**L4**'s
honesty rule, applied to storage). The CLI is thin: `lake seal`, `lake open`, `lake verify`,
`lake stats` — each one a call into the same library the server uses, so there is one
implementation. The store interface is the seam: `FilesystemLake` and `ObjectLake` (R2/Wasabi) are
two implementations of one trait, and the round-trip test runs against **both**.

---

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
**Lean**. They live at `/home/ctown/projects/aeneas` (with `charon/`, `charon-pin/`, `backends/`,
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
| "an immutable, content-addressed segment per object" | fragments carry partial schemas; one column of one fragment is written or deleted without rewriting the rest | the unit of content addressing is **(fragment, column)**, and a fragment's metadata records **which columns are present** — no auxiliary validity table |
| "the manifest is the chain head; each segment commits its predecessor's hash" | the manifest is the **source of truth**, updated atomically on S3, with **rebase-on-conflict** | the manifest commit is a **compare-and-swap**, and a losing writer **rebases** its fragment patches onto the new manifest. The chain still gives us the audit trail; the CAS gives us the concurrency |
| "the corpus is a link, so it is chained and a partial corpus is a prefix" | planning is a **diff** of ideal against actual, per fragment, checkpointed | the builder's plan is a **diff over (fragment × column)**, topologically ordered, **checkpointed per fragment** — so an interrupted run resumes at the first missing cell, not at the first missing segment |
| "the ontology is the vocabulary; the lake is the storage" | the **type contract is the graph** (`derive_from`, typed columns) | **the OWL vocabulary we already lift *is* the typed-column contract system**: `ObjectType` is the column, `PropertyType` on its `rdfs:domain` with `rdfs:range` as the `FieldType` is the typed dependency, and `rdfs:subClassOf` is the inheritance. The corpus builder should **read the ontology** to know what derives from what. That is the ontology turn (P4) arriving from the storage side |
| "the lake's segment format has no written spec" | the format is **Lance**, and Lance's dataset API already gives fragments, partial schemas, a manifest and atomic S3 commits | **a decision, not a port**: adopt Lance (Apache-2.0) for the corpus, or write our own fragment format and carry the same four properties. Re-inventing it is the one thing this article makes unnecessary |

**The transferable pieces, ranked.** (1) the diff-as-planner (ideal against actual) — it is the
same shape as the "plan from statistics" gap in the search core, and the same shape as apeiron's
fold; (2) the manifest CAS + rebase; (3) the (fragment, column) granularity; (4) the actors
(stateful workers) for the model-heavy stages.

**What is not transferable.** Their scale (petabytes, thousands of nodes) is not our scale today;
the Ray Data dependency is not ours; and their typed-column contract system is **not** a licence to
import their framework — it is a specification we can satisfy with what we already lift.

---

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
