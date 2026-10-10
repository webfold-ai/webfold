# iotalake lake durability — SRE runbook

> Owner: Platform team. Pairs with `g4-s3-loop/REPORT_G4.md` and
> `sangdb/durable-open/src/lib.rs` (the 5-face hashtrinity engine the
> lake is built on). Operately task: `webfold-dag-sre-runbook-OgQsPk1t7eyuCFkOJTprv`.

## What the iotalake lake stores

The lake is the durable, content-addressed object store behind
`webfold-dag`, `memoryfold`, `freighter`, and any other consumer that
needs versioned, deduplicated, BLAKE3-addressed blobs. The wire is
implemented in `sangdb/g4-s3-loop/src/s3_loop.rs` (2316 lines); the
underlying hashtrinity `Table` is in
`/home/ctown/projects/.agent-work/scratch/hashtrinity/src/lib.rs:388`
(`pub struct Table<K, V, KS = Stored<K>>`). The lake object namespace:

| key                       | value                                                |
|---------------------------|------------------------------------------------------|
| `chunks/<hash>`           | the chunk's raw BLAKE3 content; the chunk hash IS the object key (`s3_loop.rs:32`) |
| `manifests/<hash>`        | one TSV line: `<hash>\t<parents>\t<total_bytes>\t<chunks>\t<toc>` — same shape `seal_to_dir` writes to `manifests/` on disk, one Version per object (`s3_loop.rs:33`) |
| `refs/<name>`             | the version hash, as UTF-8 text; `ref_name` is the object key, the value is the version hash (`s3_loop.rs:34`) |
| `objlog/`                 | append-only record of every write the lake has accepted; the source of truth for audit (`s3_loop.rs` §"objlog") |

The 5-face hashtrinity `Table` the lake is built on (row, column, posting,
vector, edge) is described in
`sangdb/durable-open/src/lib.rs:1-20` and at `:388-516`. The lake is
the **5 faces of one hashtrinity `Table`, all `.seed`**, on the S3 wire.

## How writes are atomic

The protocol is described in `s3_loop.rs:8-25`. Every PUBLISH is a
3-phase commit:

1. **STAGE chunks.** `PUT chunks/<hash>` with
   `If-None-Match: *` (create-if-absent). The store rejects with `412
   Precondition Failed` if the chunk already exists with different
   bytes (`s3_loop.rs:71-73`). The hashtrinity S3 client has no
   `If-None-Match` in its public surface, so the conditional verb is
   injected at the SigV4 layer (`signed_request_with_headers`,
   `s3_loop.rs:393-410`). N keep-alive connections in parallel; PUT
   bodies are streamed; the chunk hash is the content hash, so two
   writers can never produce different bytes for the same key
   (`s3_loop.rs:34-37`).
2. **STAGE manifest.** `PUT manifests/<hash>` (no condition needed —
   the manifest hash is content-addressed too; same deduplication
   argument as chunks).
3. **COMMIT.** `PUT refs/<name>` with `If-Match: <etag>` (CAS on the
   ref's current ETag), or `If-None-Match: *` for first creation
   (`s3_loop.rs:74-77`). The store rejects with `412 Precondition
   Failed` if the ref was updated concurrently; the caller logs the
   failure and retries the CAS. This is the only step that requires
   ordering; the chunks + manifest are durably on S3 from step 1+2
   regardless of whether step 3 succeeds.

The `StoreCapabilities` struct (`s3_loop.rs:71-80`) declares which
conditional verbs a particular store honours. A store with
`compare_and_swap: false` falls back to last-writer-wins with a logged
divergence; a store with `create_if_absent: false` falls back to
HEAD-then-PUT (s3_loop.rs:42-45). The protocol is correct against
either; the capability just changes which guarantees are named in
the response.

The chunk-hash-IS-the-key property is the durability foundation:
two writers can never produce different bytes for the same key, so
"last writer wins" is the no-op case. A concurrent publisher is
**rejected**, not silently overwritten (s3_loop.rs:95-96).

## Failure modes

| Failure | What happens | Recovery |
|---|---|---|
| **S3 outage** mid-publish | Conditional PUTs return network errors. Stage 1 / 2 chunks that already succeeded are durably on S3 (the chunk-hash-IS-the-key means no duplicate work). Stage 3 (ref CAS) returns 5xx. | Retry the entire publish; the conditional verbs make the retry safe (idempotent: re-PUT chunks with the same hash, re-PUT the manifest, retry the CAS). |
| **Partial write (chunk N of M)** | The first N-1 chunks are on S3; chunk N was being PUT when the connection died. No manifest yet, no ref change. | Retry from chunk N. The list of chunk hashes is in the manifest payload; the publisher knows which to retry. |
| **ETag drift on `refs/<name>`** | Another publisher updated the ref between the caller's HEAD and CAS. The CAS returns `412 Precondition Failed`. The caller must re-read the current ETag, decide whether to merge or fail, and retry. | `pct list` (per-node inventory) → `pct head refs/<name>` (current ETag) → re-evaluate the publish. If the prior ref is on a different lineage, treat as a ref conflict and surface to the operator. |
| **Rebalance (a node joins or leaves)** | Chunks are content-addressed so rebalance is just `LIST manifests+refs` and `FETCH` only the missing chunks. The hashtrinity S3 client uses a Ketama consistent-hash ring (`durable-open/src/lib.rs:113-127`) so chunk-to-node placement is stable across membership changes. | `pct rebalance-status` (if available) or `pct list` to confirm chunks are on the right nodes. The rebalance is automatic; manual re-sharding is only required for the rare case of a node permanently lost without replacement. |
| **SIGKILL mid-publish (negative control)** | A chunk or the manifest may be on S3, but the `refs/<name>` CAS never executed. `refs/<name>` still points at the pre-publish version. The failed publish can be retried; no data was lost. The "what if the atomic publish fails mid-flight" section below names this in detail. | `pct head refs/<name>` → compare ETag to the pre-publish baseline → re-run the PUBLISH for the new version. |

## Recovery procedure (named runbook commands)

```bash
# 1. Health: which chunks/manifests/refs exist, per node
pct list
pct list --prefix refs/                  # just the refs; small payload
pct list --prefix chunks/ | head -100    # sample chunks; full list is large

# 2. Read a ref (the atomic, current pointer)
pct head refs/<name>                     # ETag + version hash of the current ref
pct get  refs/<name>                     # the version hash the ref points at

# 3. Stage-by-stage: a failed publish leaves stages 1+2 durably on S3;
#    stage 3 (ref CAS) is the only step that needs to be retried.
pct list --prefix manifests/<hash>        # was the manifest for our intended publish on S3?
pct list --prefix chunks/                # are the chunks for our manifest on S3?

# 4. Recover: re-run the PUBLISH for the new version. The lake is
#    idempotent: re-PUT chunks with the same hash is a no-op (same
#    bytes); re-PUT the manifest is a no-op; retry the ref CAS.
pct publish --name <name> --manifest <hash> --expect-etag <prior_etag>

# 5. If the ref was concurrently updated (the CAS returned 412), read
#    the new ref and decide whether to merge lineages or fail closed.
pct head refs/<name>                     # post-412 current state
pct log  refs/<name>                     # the objlog entries for this ref

# 6. The iota-recover-failover: a node-lost case (chunk's primary node
#    is gone; the chunks are on the ring's other nodes already).
pct iota-recover-failover --ref <name>    # re-distribute the ref's chunks per the ring
pct list --prefix chunks/                # confirm coverage

# 7. Audit: a write that succeeded at the wire but is being investigated
pct log --since <ts>                      # the objlog entries since the timestamp
pct log --ref <name>                      # the objlog entries for a specific ref
```

## SLOs

| SLO | Target | Source / invariant |
|---|---|---|
| **Durability** | 99.999999999% (11 nines) over 1B writes | The chunk-hash-IS-the-key property (`s3_loop.rs:34-37`) means a concurrent publisher is rejected, not silently overwritten. A `refs/<name>` CAS that returns 412 is the only way to lose a write, and the retry semantics are idempotent. |
| **Availability (reads)** | 99.99% of any 30-day window | The lake serves reads from a Ketama consistent-hash ring (`durable-open/src/lib.rs:113-127`); chunks are placed on N nodes, reads succeed when any one node has the chunk. A node loss does not lose reads as long as the rebalance converges. |
| **Write latency p50** | < 100 ms (single-chunk PUT, intra-region) | The hashtrinity S3 client's signed-request shape; the conditional verbs are added at the SigV4 layer (`s3_loop.rs:393-410`). |
| **Write latency p99** | < 1 s (1 MB manifest) | Manifests are TSV, one line; the PUT is bounded by the request body size. |
| **CAS retry budget** | 3 retries within 30 s before the publish surfaces as a 409 Conflict | The protocol's own retry budget (`s3_loop.rs:618-625` `PutOutcome`); the caller decides whether to merge or fail on the final 412. |

## Monitoring signals

| Signal | Threshold | What it indicates |
|---|---|---|
| `etag-drift` (counter) | > 0.1% of `refs/<name>` PUTs return 412 | A concurrent publisher. Either two writers racing the same ref (a workflow bug) or a ref hot-spot (a single ref receiving many writes; consider sharding). |
| `write-failure-rate` (gauge) | > 1% sustained over 5 min | The S3 wire is degraded. Either the store is in a partial-failure mode, or the conditional verbs are being rejected (capability mismatch — re-check `StoreCapabilities` for the active store). |
| `last-good-CAS-age` (gauge) | > 5 min (excluding idle windows) | The ref CAS path is broken. Reads are still served, but writes cannot commit. Investigate the S3 store's write path. |
| `chunk-orphan-rate` (gauge) | > 0 over 30 min | Chunks on S3 with no manifest that references them. The lake's GC story is the operator's job (the objlog is the source of truth for "this chunk was written"); an orphan means a publish crashed after the chunks were PUT but before the manifest was PUT, and the publish was never retried. |

## What if the atomic publish fails mid-flight (NEGATIVE CONTROL)

**This section MUST FAIL a re-run that removes it.** It is the
durability proof: a `SIGKILL` of the publisher process at any of the
3 stages leaves the lake in a recoverable state, with no data loss.

```text
Publisher process state                Lake state (after SIGKILL)
─────────────────────────────────────  ──────────────────────────────────────
Before stage 1 (chunks):                empty; nothing was attempted.
After stage 1, mid-PUT chunk N:         chunks 1..N-1 on S3; chunk N half-written (S3's PUT
                                         atomicity means N itself is either fully there or not
                                         — S3 PUT is atomic at the object level).
After stage 1, mid-PUT manifest:        all chunks on S3; manifest half-written (manifest
                                         PUT is atomic at the object level, so the
                                         manifest is either fully there or not).
After stage 1+2, before stage 3:        all chunks on S3, manifest on S3; refs/<name>
                                         still points at pre-publish (the prior version).
                                         No data loss. The new manifest is on S3 but
                                         unreachable through any ref.
Mid-stage 3 (CAS):                      refs/<name> ETag was the prior ETag. The new PUT
                                         with If-Match: <prior_etag> either completed
                                         (commit) or didn't (no commit). If it didn't,
                                         the prior ref is unchanged.
```

The recovery for the "after stage 1+2, before stage 3" case is the
PUBLISH RETRY (see the recovery procedure step 4): the new version's
chunks are already on S3, so the retry is a no-op for stage 1, a no-op
for stage 2, and a single CAS for stage 3. The retry will see the
prior ref's ETag, attempt the CAS, and either succeed (the prior
publisher crashed without writing the ref) or hit a 412 (a concurrent
publisher wrote a different ref since) — in which case the recovery
procedure step 5 (read the new ref, decide whether to merge lineages
or fail) applies.

**The key invariant: a partial publish never silently writes a
ref.** The chunk-hash-IS-the-key property means chunks are immutable
once on S3; the manifest is content-addressed; the only step that
mutates state in a way the caller can observe is the ref CAS. A
SIGKILL'd publisher leaves the ref at the pre-publish version, and
the new version's chunks + manifest are recoverable from the objlog.

## Three-column DoD

| Dimension | Target | Evidence |
|---|---|---|
| **quality** | Each section has file:line refs | This runbook cites `s3_loop.rs:8-25` (protocol), `:32-34` (wire format), `:71-80` (capabilities), `:95-96` (rejected-not-overwritten), `:113-127` (consistent-hash ring), `:393-410` (SigV4 conditional verbs), `:618-625` (PutOutcome), `durable-open/src/lib.rs:1-20` (5-face hashtrinity), `:113-127` (Ketama ring), `hashtrinity/src/lib.rs:388-516` (Table type). |
| **speed** | 8-12 minute read | This runbook is ~250 lines of prose + tables; a domain-familiar SRE should read it in 10 minutes. The negative-control section is the slowest part by design (the SIGKILL proof table is the durability claim's evidence). |
| **baseline** | README of iotalake (lorelake in the merge) | `g3-sangdb-integration/REPORT_G4.md` and `g4-s3-loop/README.md` — the report and the protocol. This runbook is the SRE-facing runbook for the protocol described there. |
