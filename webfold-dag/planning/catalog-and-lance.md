# The catalog and the columnar format: merge, fork, or port the surface

**Date:** 2026-11-24. **Branch:** `yokoszn/not-done` (PR webfold-ai/webfold#205).
**Question:** how hard is a merge of `lakekeeper/lakekeeper` with iotadb, or a fork tightly
intertwined with iotadb? And can we do the Lance format too?

## What the two upstreams are (measured)

**`lakekeeper/lakekeeper`** — Apache-2.0, Rust, **1,516★**, pushed 2026-11-24, 35 MB.
*"Apache Iceberg REST Catalog in Rust — access control, credential vending and audit for every
engine and AI agent."* Its crates: `alloc`, `audit-macros`, **`authz-openfga`**, **`iceberg-ext`**,
`io`, `lakekeeper-bin`, `lakekeeper-events-kafka`, `lakekeeper-events-nats`,
`lakekeeper-integration-tests`, `lakekeeper-secrets-kv2`, `lakekeeper-storage-postgres`,
`lakekeeper`, `test-macros`. Its dependency shape: **axum 0.8**, **`iceberg` = a lakekeeper *fork*
of iceberg-rust**, pinned at `42cab5d673f796fd4888fd1fec1fc89dccfbb2db`**, **`object_store` 0.13**,
**`sqlx` = a lakekeeper *fork*, with the mysql and postgres drivers**, `reqwest`,
`axum-prometheus`.

**`lancedb/lance`** — Apache-2.0, Rust, **7,384★**, 135 MB. *"Open Lakehouse Format for
Multimodal AI."* The Rust crates we would care about: `lance`, `lance-core`, `lance-encoding`,
`lance-file`, `lance-io`, `lance-table`, `lance-index`, `lance-arrow`, `lance-namespace`,
`lance-jsonb`, `lance-geo`, `lance-linalg`, `lance-select`, `lance-tokenizer`.

## The merge question, answered

**A merge is the wrong shape, and the reason is countable.** Merging lakekeeper into iotadb
brings in four things iotadb **already has**:

| lakekeeper brings | iotadb already has | what a merge would produce |
|---|---|---|
| **axum** web surface | our own `http_stack::Router` (`src/http.rs`), over four of five faces plus the `/s3` and `/meili` nests | two HTTP stacks in one binary |
| **OpenFGA** (`authz-openfga`) | the **Zanzibar/SpiceDB-compatible edge face** — `check(namespace, object, relation, subject)` with transitive closure, idempotent `write` | two authorization systems, and the authz the owner wants to *replace* is the one we would be importing |
| **`sqlx` fork** + `lakekeeper-storage-postgres` | our Postgres path and `src/sqlite.rs` | two SQL stacks, one of them a git fork we must maintain |
| **`object_store`** | the S3 face over lorelake (`src/s3.rs`), the manifest-driven S3 loop (`src/s3_loop.rs`), `S3ChunkBackend` over transport's S3 client | two object-storage stacks, and ours is the one that speaks BLAKE3 content-addressing and the CAS-on-the-ref protocol |

Plus **two git forks to maintain** (`sqlx`, `iceberg-rust`) inside a repo whose discipline is
*"dependencies by git revision"* — so the forks are not a rule violation, but they are two more
things to re-pin on every upstream bump, in a repo that has enough.

**A fork tightly intertwined with iotadb is the right shape — but cut at the crate boundary, not
the file boundary.** A fork of the whole repo carries lakekeeper's churn (it is pushed *today*,
1.5k stars, actively developed). What we want from it is three things:

1. **the Iceberg REST catalog's wire contract** — warehouse → namespace → table, the OpenAPI, the
   error shapes. This is the *interface* other engines speak, and it must stay pinned to
   Lakekeeper's, not drift into ours.
2. **the credential-vending model** — a table is a logical name plus **vended, storage-profile
   scoped credentials**; the caller never holds a store credential.
3. **the audit shape** — and here we already have more than they do (Lorelake's hash-chained
   versions with `Note` annotations and the signed receipts).

And what we **delete** from the fork, because we have it: the axum surface → our `http_stack`;
`authz-openfga` → the edge face; `lakekeeper-storage-postgres` → our store; `object_store` → the
S3 loop.

**And the recommendation is better than a fork: do not fork lakekeeper at all — pin its crates and
write the glue.** Our dependency discipline is already "dependencies by git revision" (apeiron,
wirefold, iotadb-bm25 are all git-rev pins), so `iceberg` (lakekeeper's fork of iceberg-rust,
pinned at `42cab5d673f796fd4888fd1fec1fc89dccfbb2db`) and `iceberg-ext` enter as **pinned
dependencies**, and a new crate `iotadb-catalog` implements the catalog surface against them.

**The four substitutions, each of them small:**

| lakekeeper's plumbing | ours | how hard |
|---|---|---|
| **axum** | **servelet** — `servelet-router` **is** the "Axum face": path routing with params and wildcards, `nest`, `merge`, `layer` | **a drop-in.** No HTTP rewrite; the axum handlers stay axum handlers |
| **`sqlx` fork** + `lakekeeper-storage-postgres` | **iotadb** and our **psql compatibility** — iotadb *is* the store | one crate's worth of glue: our store behind the same trait |
| **`authz-openfga`** | our edge face — which already speaks the **OpenFGA, OPA, Cedar and SpiceDB** surfaces | point their authz trait at our client; the wire shape is already ours |
| **`object_store`** | the S3 face, the manifest-driven S3 loop, `S3ChunkBackend` | one trait method |

What we keep from lakekeeper: the **Iceberg REST contract** (warehouse → namespace → table, the
OpenAPI, the error shapes), the **credential-vending model**, the **`iceberg-ext`** helpers, and
the audit shape. What we write: the glue that binds them to servelet, to iotadb's store, and to
our edge face.

**So the honest answer to "how hard is the merge or the fork":** the merge is unnecessary, the
fork is unnecessary, and the *port* is four substitutions — one of them a drop-in — plus our
glue. The only thing that still needs a decision is question 2 below (served or spoken), because
"served" means shipping the REST surface and "spoken" means only matching the contract.

## The Lance question, answered

**Lance is the format that solves the gap we actually have.** Our lake's unit is the **version**
(a chunk list, content-addressed); Lance's unit is the **fragment-column** (fragments with
**partial schemas**, one column of one fragment written or deleted without rewriting the rest) —
which is exactly the "surgical updates and full rebuilds" property that exa-d's design depends on
and that our versioned store does not have. It is also what makes the ontology useful on the
storage side: `ObjectType` is the column, `PropertyType` on its `rdfs:domain` with `rdfs:range`
as the `FieldType` is the typed dependency, and the fragment's metadata records which columns are
present — no auxiliary validity table.

**Three options, and the trade is real:**

| option | what it costs | what it buys |
|---|---|---|
| **(a) adopt the crate** (`lance-table` / `lance-io` / `lance-file`) behind our `ChunkBackend`/`SegmentStore` trait, pinned by rev | 135 MB upstream, arrow/datafusion/object_store weight, and a fast-moving codebase to re-pin — into a repo whose rule is "no new external crate" | the real format, its indexes, its readers, and the fragment-with-partial-columns model for free |
| **(b) implement the format** | large: Arrow-based encodings, index files, versioning, and the compatibility surface | nothing we need that (a) does not already give |
| **(c) the narrow slice** — our own reader/writer for the fragment-with-partial-columns layout and the manifest, keeping the `.seed` format for the table | a real piece of work, but a bounded one | the *model* without the dependency, and the "Lance-compatible" claim scoped to what we actually read and write |

**Recommendation: (a) for the corpus store, behind a trait, and (c) if the dependency weight
blocks it.** (b) is not worth it. And note the house rule that has to bend, explicitly and in
writing: *"five faces, one `Table`, one `.seed`, no engine zoo"* — a second physical format (Lance)
is a deliberate exception, and the exception says which crate owns it and where it sits in the
store trait.

## The three questions that decide it, and who answers them

1. **Do we serve the REST surface or only speak it?** (This is the only one that changes the
   shape. The substitutions are settled: servelet for axum — a drop-in; iotadb and psql
   compatibility for sqlx; our edge face — which already speaks OpenFGA, OPA, Cedar and
   SpiceDB — for `authz-openfga`; our S3 loop for `object_store`.)
2. **Does the Iceberg REST contract need to be *served*, or only *spoken*?** If only spoken — the
   catalog is ours, the clients are Lakekeeper-compatible — the fork's HTTP surface is dead
   weight and can go entirely.
3. **Is the corpus's physical format Lance, or is the corpus a table of `.seed`s with Lance as a
   read-optimised sidecar?** The first makes Lance the store; the second keeps `.seed` the store
   and makes Lance an accelerator. The exa-d evidence favours the first for *derived columns*
   (they change independently), the second for *immutable base columns* (they do not).

## The rules that carry over

- **Read the code before writing about it** — every claim about an existing thing names its file;
  anything not located is a question, never an absence.
- **No new external crate in a core path**: a format or a contract that enters through a trait
  (the store trait, the catalog trait) is a *backend*; one that enters through the data model is
  a *rewrite*.
- **A test per behaviour, with a negative control**; no network in a test.
- **One agent at a time**; the build goes to the box.
