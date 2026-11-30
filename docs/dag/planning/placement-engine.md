# The placement + retrieval engine — the layer beneath the control plane

**Date:** 2026-11-24. **Branch:** `yokoszn/not-done` (PR webfold-ai/webfold#205).
**Operately:** `lorelake-made-usable-the-FCm3GMwO2lKjQGuCapEhqW` (the lake's gaps) and the task
created for this one.

## The shape, as proposed

```
our existing API / authz / versioned metadata
                    │
            content hash
                    │
       placement + retrieval engine
          │                    │
    local hot cache        blob location index
                                 │
                     S3 backend adapters
                       ├── Wasabi   ├── R2   ├── RustFS   └── Garage
```

**This is a division of responsibilities, not an assumption about the code.** The logical objects
and versions stay ours; the new layer owns only the **physical whereabouts of their content**.

| responsibility | behaviour |
|---|---|
| **Placement** | choose where a new immutable blob goes, from the configured storage, the request and transfer costs, and the durability constraints |
| **Retrieval** | resolve the hash to its available copies; local cache first, then a remote chosen by observed performance and estimated read cost |
| **Protection** | maintain a configured minimum number of independent copies, verify uploaded content, repair missing copies in the background |
| **Lifecycle** | promote hot blobs into cache, evict cached copies, relocate durable copies when the expected saving justifies the move |

**Deletion stays separate from cache eviction**: the version/reachability layer decides when
content is eligible for garbage collection; the storage layer decides only which *physical copies*
may safely disappear.

**The interface, small on purpose**:

```
put(hash, stream, policy) → durable placement receipt
get(hash, range?)         → stream
stat(hash)                → size, locations, protection status
ensure(hash, policy)      → reconcile placement and protection
```

**The model**:

```
blob:     hash, size
location: hash, backend, key, state, last_verified
backend:  endpoint, credentials_ref, cost_model, health
policy:   required_copies, failure_domains, cache_rules
```

## What we already have (read the code, not the roadmap)

| the layer needs | ours | where |
|---|---|---|
| the API (control plane) | the HTTP face over four of five faces — column/fold, posting (BM25, search, prefix), events, vector — plus push/poll/status/clear and the `/s3` and `/meili` nests | `iotadb/src/http.rs` |
| authz | **Zanzibar/SpiceDB-compatible ReBAC** in the edge face: `check(namespace, object, relation, subject)` with transitive closure over userset chains; `write` idempotent (the NB Set face's add); the seen-set moved to `Table<String, ()>` (the NB occupancy face) with the trade measured both ways (1.51× at 4 visited … 5.09× at 513) | `iotadb/src/lib.rs` (`check`), `src/client.rs` |
| versioned metadata | `Lorelake` = chunks + manifests (version → chunk list) + refs (name → version) — the DVC/Oxen/git split; `Version::content_hash` = **BLAKE3** over the chunk hashes, the parents and the TOC (content plus parent, so an unchanged re-commit stores nothing new); `Note` beside the version, keyed by hash, so metadata never breaks dedup | `iotadb/src/lib.rs` |
| the object-store face | the S3-compatible face over lorelake (`GET`/`PUT`/`HEAD`/`DELETE`, buckets, listings) with **snapshot isolation** via `Versioned<Lorelake>` — pin an `Arc` per read, clone-and-publish per write | `iotadb/src/s3.rs` |
| the wire to a remote store | the **manifest-driven S3 loop**: PUBLISH puts `chunks/<hash>` (the chunk hash *is* the key), `manifests/<hash>` (the same TSV `seal_to_dir` writes), `refs/<name>`, with the ref updated by an **atomic compare-and-swap** (`If-Match`, `If-None-Match` on first creation) signed at the SigV4 layer; REPLICATE lists, fast-forwards with `is_ancestor_in` (divergence reported, never overwritten), fetches only the missing chunks and **re-hashes every fetched chunk**; COLD START fetches only the manifest and the ref and serves a read by fetching only the chunks the query needs | `iotadb/src/s3_loop.rs` |
| the chunk backend over S3 | `S3ChunkBackend` — one object per chunk under `chunks/`, over `transport::sync::s3::S3`; the doc names the providers: "garage / rustfs / wasabi — anything `transport::sync::s3::S3` speaks" | `iotadb/src/lib.rs` |
| what a store actually guarantees | `StoreCapabilities` — **probed at startup** (`create_if_absent`, `compare_and_swap`, `delete_if_match`, conservative `UNKNOWN`) and `ref_update_guarantee()` names what is *actually* guaranteed rather than glossed over | `iotadb/src/s3_loop.rs` |
| the one on-disk format | `.seed`: `[0][varint file_count][per file: varint relpath_len, relpath_utf8, varint size]` then the bytes; pure; byte-identical to `sang clone` without the compressed/ctx/encrypted flags, which `open_seed_bytes` rejects rather than misreads | `iotadb/src/lib.rs` |
| the policy language | **Cedar** (identity, `cedar-policy = "4"`) **+ GoRules ZEN JDM** (commercial rules, real `zen-engine` evaluation) — telos-policy is literally "Cedar (identity) + real GoRules ZEN JDM"; the gate evaluates both | `telos/telos-policy` |
| the corpus | the catalogue (1100+ rows), the au-opendata-ontology (12 entity types, 7 JSON Schemas, 8 codelists, 3 domain extensions), the three-axis intent (ingest strategy / coverage / clustering), the live probe over 1167 URLs | `memoryfold/docs/corpus-inventory/` |

## What is missing, against the four responsibilities

| responsibility | state | the gap |
|---|---|---|
| **Placement** | **missing** | no cost model, no failure-domain model, no per-blob decision: the blob goes to the backend the caller configured |
| **Retrieval** | **partial** | REPLICATE and COLD START fetch *missing chunks* from *one* store; there is no "resolve the hash to its copies, cache first, then choose a remote by observed performance and estimated read cost" |
| **Protection** | **partial** | `StoreCapabilities` names one store's *protocol* guarantees; there is no minimum number of independent copies, no cross-copy verification, no background repair |
| **Lifecycle** | **missing** | no cache tier, no promotion, no eviction, no relocation |

**The interface, mapped**: `put` ≈ the loop's PUBLISH (already); `get` ≈ the loop's cold-start read
(one store → **any copy**); `stat` ≈ **new**; `ensure` ≈ **new**.

## The policy layer: Cedar + ZEN, **not** OPA

telos-policy is "**Cedar (identity) + real GoRules ZEN JDM (commercial rules)**" — `cedar-policy
= "4"` and the gate evaluates real `zen-engine`. **There is no Rego evaluator in the stack.** So:

- the **placement policy** — required copies, failure domains, cache rules — is a *rules* problem:
  it belongs in **ZEN**, the engine we already run;
- the **authorization to place** — who may put a blob where — is an *identity* problem: it belongs
  in **Cedar**, and it can reuse the existing edge face's `check` semantics;
- therefore the `policy` object in the interface is a **policy bundle reference** (a ZEN bundle
  plus its inputs), not a bespoke struct — and Nomos's "OPA prefilter" is either expressed in ZEN
  or needs a Rego evaluator we do not have. **Say which, before porting Nomos's policy layer.**

## The three upstreams, ported as needed — not deployed

**`gaul/s3proxy`** (and its bucket-routing/multitenant write-up): the S3 API in front of **many
backends**, routed by bucket, with the routing decided by configuration. What we take: the idea
that one API surface fans out to several upstreams, and the **routing table as configuration**.
What we do **not** take: a gateway process — ours is in-process, under our own API and authz.

**`noobaa/noobaa-core`** (`docs/bucket-types.md`): the taxonomy worth porting is
- **data buckets** — the system processes the object (compress, dedupe, encrypt, split into
  chunks) and the chunks are unusable outside the system;
- **namespace buckets** — passthrough, **multiple read sources** (one namespace bucket shows the
  objects of several providers at once) and a **cache** that cuts latency, egress and access cost;
- and the layering **store → bucketclass → bucket**: a *store* is a connection to a provider
  (credentials, custom endpoint), a *bucketclass* carries the **placement and replication policy**,
  the bucket is the claim.

That layering **is** our proposed model: store → `backend`, bucketclass → `policy`, bucket → the
logical object. The NooBaa knobs to port: spread/no-spread across pools (**failure domains**),
mirroring (**required copies**), the write-back cache (**lifecycle**), and multiple read sources
(**retrieval**).

**`lakekeeper/lakekeeper`**: we do **not** deploy it — the lakehouse is gone, iotadb *is* the
lakehouse. What is worth taking is the **catalog surface shape**: warehouse → namespace → table,
and **vended, storage-profile-scoped credentials** — a table is a logical name plus credentials
scoped to where its data lives. That is the shape of a **sixth face** (namespace/table CRUD) if
we ever want the catalog native rather than delegated.

## The parts

| part | what | acceptance |
|---|---|---|
| **P1** | the **model and the location index**: `blob`/`location`/`backend`/`policy` as records, with `backend` carrying endpoint, credential reference, **cost model** and **health**, and `location` carrying per-backend key, state and `last_verified`. **Read-only first**: it must answer "where is this hash, and how sure are we" without changing the write path | `stat(hash)` returns the size, the locations and the protection status; a location whose `last_verified` is stale says so; a hash with no location says so; each with a negative control |
| **P2** | **retrieval**: `get(hash, range?)` resolves the hash to its copies, tries the local cache, then picks a remote by observed performance and estimated read cost, and verifies the copy's hash on the way out | a copy that is stale is not served; a corrupted copy is refused and the next copy is used; the choice is recorded; negative controls for each |
| **P3** | **protection**: `ensure(hash, policy)` maintains `required_copies` across `failure_domains`, verifies uploaded content against the hash, and repairs missing copies in the background | a policy of two copies in two domains produces two locations; a copy that fails verification is repaired; a repair that cannot reach a second domain is reported, not hidden |
| **P4** | **lifecycle**: cache promotion, eviction, relocation when the expected saving justifies the move — and **deletion kept separate**: the version layer decides eligibility, the storage layer only which copies may go | a hot blob is promoted and then evicted; a relocation moves bytes only when the estimate says it pays; a delete request does not remove a copy the version layer still references |
| **P5** | the **policy**: the placement policy in **ZEN**, the authorization in **Cedar** (reusing the edge face's `check`), and `policy` in the interface becomes a bundle reference | a ZEN bundle decides the copies; a Cedar check decides who may place; a policy that names an unknown backend is refused at compile time, not at run time |

## The rules

1. **Read the code before writing about it.** Every claim about an existing thing names its file.
   Anything not located is a question, never an absence. (This document's own rule, added after
   two sections of it were wrong.)
2. **No new external crate.** If a primitive is missing, find it in the repo (hashtrinity,
   apeiron, wirefold, telos-policy) or say so.
3. **A test per behaviour, with a negative control** — the mutation that turns it red.
4. **No network in a test**; a fake backend, not a real store.
5. **The commit identity** is `Claude Sonnet 5.5 <noreply@anthropic.com>`; the message carries the
   Operately task id and an Arc Block.
6. **Never push.** The orchestrator pushes.
7. **One agent at a time**; the build goes to the box (`box-run`), not to this laptop.
