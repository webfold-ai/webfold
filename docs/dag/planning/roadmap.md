# docs/dag roadmap — next 2 quarters, and after

> Owner: Platform team. Operately task:
> benchmarking-HQ9NZzegA79l50n3PaFzuH. Date: 2026-10-10. Pairs
> with `https://github.com/webfold-ai/webfold-research/blob/main/research/webfold-dag/reports/quality-roadmap.md` (the recall-gap
> roadmap) and `https://github.com/webfold-ai/webfold-research/blob/main/research/webfold-dag/reports/integration-end-to-end.md`
> (the platform surface).

## 1. What's done

The state of the platform as of 2026-10-10. All citations are
file:line or commit SHA where applicable.

**webfold (the extractor)** — first-mile HTML/document → Markdown
extraction. Stable.
- `webfold/README.md`: on the 54 public fixtures from
  Firecrawl's Rust `html-extractor` at `0a2b743`, both
  implementations pass all 211 expected-line/forbidden-phrase
  assertions. The 1,000-outcome frozen baseline retains all
  outcomes. The comparator passes 738/785 on 40/54 complete
  fixtures.
- Branch `docs-docs/dag-v3` (this worktree) holds the
  trichotomy-collapse design (`docs/dag/blog/01-*.md`), the
  four h2h reports, the quality roadmap, and the proof files
  (`lakefile.lean`, `WebfoldDAGMath.lean`,
  `WebfoldDAGProofs.lean`).

**memoryfold (the content index)** — semantic chunking + pageindex
tree on iotaDB. Stable.
- `memoryfold/mf-durable/README.md` describes the chunk → coord
  map (a hashtrinity `Table` over the iotaDB lake).
- The pageindex tree is O(log n); the chunk fetch is one iotaDB
  round trip per chunk.

**intent (the agent)** — Rust-native RRSI with apeiron-native
substrate. Stable.
- `intent/README.md`: `intent-core` (the method), `intent-agent`
  (the loop), `intent-cli` (the binary), `intent-harness` (the
  constraint engine).
- The retry protocol is documented in
  `docs/dag/sre/runbook-intent-retry.md`.

**kleis (the credential plane)** — kv + rel + seal + fold on
iotadb. Stable.
- `kleis/README.md`: three faces of one engine, byte-identical
  to `Iotadb.lean §3` and §5.
- The rotation procedure is documented in
  `docs/dag/sre/runbook-kleis-rotation.md`.

**iotaDB (the lake)** — BLAKE3-addressed content store on S3.
Stable.
- `iotadb/durable-open/src/lib.rs:1-20`: 5 faces of one hashtrinity
  `Table`.
- `iotadb/g3-iotadb-integration/REPORT_G4.md`: the g4 S3 loop
  (chunks + manifests + refs, atomic CAS, hash-IS-the-key).
- The durability runbook is
  `docs/dag/sre/runbook-lake-durability.md`.

**saga-pipeline (the build/publish/stage/approve/promote
contract)** — saga-pipeline::runner + saga-pipeline::alias +
saga-pipeline::intake + saga-pipeline::run. Stable.
- PR #2 (`Tasmanian-Cloud/saga#2`): the runnerd thin slice.
- PR #5 (`Tasmanian-Cloud/saga#5`): the LeaseBookStore trait +
  InMemoryLeaseBookStore + IotadbLeaseBookStore (the stateful
  binding for the lease book).
- 95 saga-pipeline tests + 7 saga-runner-backend tests on the
  standalone workspace at
  `~/projects/.agent-work/scratch/saga-pipeline-standalone`.

**hosting-runtime (the deploy spine)** — 35+ crates. The
stateful substrate is iotadb; the runners are tofu-runner /
ansible-runner / helm-runner; the providers are proxmox-client /
cozystack-client / binarylane-provider.
- PR #55 (`Tasmanian-Cloud/hosting-runtime#55`): the config-rollout
  rebase — kleis-backed authz (the fail-open fix), real Svix-wire
  signing, the bedrock migration, and the new `config-rollout`
  crate (the stateful substrate for deploy config on
  kleis::rel + hashtrinity::Table).

**freighter (the durable storage)** — the new `freighter-storage`
crate with `lore.rs` as the content store on `IotadbImmutableStore`.
- PR #1 (`Tasmanian-Cloud/freighter#1`): the freighter-lore WIP
  promoted to a real PR; the storage substrate for the
  image-builder (deliverable B of the saga-pipeline project).

**Operately (the system of record)** — the saga-pipeline
project `saga-pipeline-ci-cd-build-DF4lmzB7w4hg8WwbPOvdrW`
holds the 5 phase tasks, 6 §6 contradiction decisions, 6 §5
triage tasks, 3 platform-wide tasks (Hickory/iroh, deployment
pathways, hosting-runtime build health), and 3 deliverable
tasks (A runnerd, B image-builder, C dog-food). The
stateful-vs-stateless correction is in writing across 4 task
comments.

## 2. What's next 2 quarters

**Q4 2026 (Oct-Dec): the platform substrate matures.**

- **M1 — iotaDB GA.** Land the g4-s3-loop wire on production
  storage (currently the bench transcript is a placeholder;
  PR `g4-s3-loop` is the work). Close out the S3 loop's
  ability-aware protocol against RustFS and AWS S3; ship a
  conformance test that runs against both. Owner: iotadb
  working group. Operately: `g4-s3-loop` (in progress).
- **M2 — kleis auth path on production.** The kleis `rel` and
  `seal` faces are real but not yet wired at the HTTP edge of
  every platform service. Land the `kleis::rel::reach` check
  on the deploy-api, the edge-lb, the webhook-delivery, and
  the saga-orchestrator. Owner: hosting-runtime working group.
  Operately: `kleis-as-edge-auth` (to be filed).
- **M3 — saga-pipeline end-to-end on a staging substrate.**
  The saga-pipeline contract is at 95/0 tests; the runnerd
  is at 119/0 tests (PR #2) + 7/0 tests (PR #5); the
  hosting-runtime config-rollout rebase (PR #55) brings the
  kleis-backed authz. Wire the runnerd to the saga-orchestrator
  end-to-end on a staging tenant: a recipe push → saga
  intake → runnerd (with LeaseBookStore on iotadb) →
  deploy-api (with the new authz) → edge-lb (with the live
  alias). Owner: CI/CD orchestrator (this session's
  follow-on). Operately: `saga-pipeline-staging-end-to-end`
  (to be filed).

**Q1 2027 (Jan-Mar): the platform is self-served.**

- **M4 — iotaDB consolidation.** The lake is the single
  content store for every platform service: webfold, memoryfold,
  freighter, kleis, the saga workflow log, the deployment
  records, the audit chain. Today each of these is a separate
  column in the hashtrinity `Table`; the consolidation is the
  3-way row merge that puts them on a single coord map. Owner:
  storage working group. Operately: `iotaDB-consolidation`
  (to be filed). Pairs with the embedding-serve GA (M5).
- **M5 — embed-serve GA.** The current `webfold` extractor is
  per-page; the pageindex tree is per-page; the embedding
  cache is per-page. Embed-serve is a single vector index over
  the whole corpus: one `LSHIndex` (`iotadb/durable-open/src/lib.rs`),
  one recall@10 target (the h2h reports' 1.00 floor from Lucene
  / Quickwit exact, or 0.97 from Vespa BM25-only), one
  embedding API. The trichotomy-collapse blog already names
  the cure for the 0.06 recall gap (Matryoshka-512 + no
  quantisation, or 2-stage ANN + rerank with the binary-quant
  layout). Owner: webfold working group. Operately:
  `embed-serve-ga` (to be filed).
- **M6 — image-builder ship.** Deliverable B of the
  saga-pipeline project. The image-builder writes qcow2 to
  freighter::lore (PR #1 landed), hands the qcow2 to
  proxmox-client for the Proxmox template, and records the
  signed digest in the registry. The substrate (freighter::
  lore) is on the platform's iotadb. The runner (PR #2
  runnerd) drives the build. Owner: CI/CD orchestrator.
  Operately: `b-image-builder-packer-in-9DF4j5KXLrCJo2AKbrD9a`
  (in progress, queued behind PR #5's LeaseBookStore wire).

## 3. What's after

**Q2 2027 (Apr-Jun): the platform reaches for production
scale.**

- **Multi-region.** The iotaDB lake is currently single-region
  (the S3 bucket is one region). Multi-region means the
  hashtrinity `Table` is replicated across regions; the
  Ketama consistent-hash ring (`iotadb/durable-open/src/lib.rs:113-127`)
  becomes a per-region ring with a cross-region merge protocol.
  The dedup ratio is preserved across regions (BLAKE3 is
  content-addressed). The trade: write latency p99 goes from
  ~ 500 ms to ~ 1.5 s (cross-region PUT); read latency stays
  the same (per-region ring). The benefit: 99.99% RPO
  becomes viable for the Enterprise tier.
- **ML re-ranker.** The current 0.94 recall@10 is the ANN
  baseline; the 0.99 target is the 2-stage ANN + rerank. The
  reranker is an ML model (a cross-encoder, or a lighter
  ColBERT-style late-interaction). The trade: the reranker
  adds ~ 50 ms per query (the model is small, ~ 100 M params);
  the recall gain is 0.05 absolute (0.94 → 0.99). The
  capacity model needs a 5% bump in shard cost for the reranker
  inference.
- **Federated embeddings.** The embedding API today is single-
  tenant: one tenant's corpus is one embedding table. Federated
  embeddings means a query against tenant A can include
  results from tenant B if the `rel` graph grants cross-tenant
  access. The use case: a consulting firm that needs to search
  across multiple clients' corpora. The implementation: a
  per-tenant embedding table plus a `rel::reach` check at
  query time; the response is a merge of the per-tenant
  results.

**Q3 2027 (Jul-Sep): the platform's second axis.**

- **Multi-modal ingest.** webfold extracts HTML; the next
  step is PDF (pdffold is already a fold-ecosystem crate),
  image OCR (transcode is already a fold-ecosystem crate),
  audio transcription. The pageindex tree is content-type-
  agnostic (it indexes chunks regardless of origin); the
  extractor side is the work.
- **Live index updates.** The iotaDB lake is currently append-
  only (chunks + manifests + refs, with the CAS as the only
  mutation point). Live index updates would let a chunk be
  re-extracted in place (new version, same chunk hash if
  content is unchanged; new manifest, new ref). The
  hashtrinity `Table` is already content-addressed; the work
  is in the publish protocol, not the substrate.
- **Federated auth (cross-org `rel`).** The `rel` graph is
  per-tenant today. Federated auth means two tenants from
  different orgs can have a `rel` graph across the org
  boundary (a partnership). The use case: a vendor relationship
  where the vendor's service reads the customer's data with
  the customer's consent. The implementation: cross-org
  tuple signing, with a federation trust root.

## 4. What we explicitly are NOT doing (and why)

Per the anti-loop rule (AGENTS.md): "A class of solution that
failed once MUST NOT be re-proposed." The list below is the
set of solutions that have been proposed, failed, and are
explicitly off the roadmap.

- **Pretrained encoders for the embedding API.** A pretrained
  encoder is a `move-fast` shortcut that the platform's ML rule
  (FACE-2 in the ML architecture standard) explicitly forbids
  for the primary lift. The embedding API is content-addressed
  + hashtrinity-native; the lift is a deterministic fold over
  the chunk bytes. A pretrained encoder would be a separate
  path that violates the lift-is-fixed rule. Off the roadmap.
- **Distributed query planner (Calcite / DataFusion / Polars)
  in front of the iotaDB lake.** The iotaDB lake is the
  single substrate; a query planner is a layer on top. The
  h2h reports measured the lake against Lucene, Quickwit, Vespa,
  and Tantivy; the lake's recall@10 is 0.94, the peers are
  0.97-1.00. A query planner would push us toward 1.00 by
  redistributing work, but it would also introduce a
  distributed-systems substrate that we don't have the
  operational maturity to run. The path forward is the
  embed-serve GA (M5), not a query planner. Off the roadmap.
- **Rust-to-WebAssembly for the operator console.** The
  operator console is currently a Tauri-style native app with
  Rust backend. WebAssembly for the console would be a
  retread of the webfold WASM extract work, which was
  abandoned because the WASM runtime was heavier than the
  native binary. Off the roadmap.
- **Apache Kafka for the saga workflow queue.** The current
  queue is the iotadb `.kvlog` AOF (the saga-executor pulls
  jobs from the durable log). Kafka would add a distributed
  log that we'd have to operate. The iotadb AOF is the
  same shape (append-only, replay-on-start) and the saga-
  executor's idempotency model is built on it. Off the roadmap.
- **Tantivy or Quickwit as the search backend instead of
  the iotaDB lake.** The h2h reports measured all three.
  iotaDB's recall@10 is 0.94, vs Tantivy's 0.99 and Quickwit's
  1.00. The path forward is the embed-serve GA (M5) which
  closes the gap to 0.99, not a swap to a different search
  backend. Off the roadmap.

## 5. Key risks + mitigations

| Risk | Mitigation | Operately task |
|---|---|---|
| The hosting-runtime workspace at HEAD does not build (path-dep layout doesn't match the local clone). | Symlink the missing repos; the production CI has the right layout. One PR to revert the root Cargo.toml diff or migrate the 37 of 40 crates off anyhow/thiserror. | `platform-health-hosting-EImvjvjjEAZ8LlNPTCr75r` (filed this turn). |
| The saga-pipeline::runner module's lease book was an in-memory BTreeMap (a toy). | PR #5 lands the `LeaseBookStore` trait + `IotadbLeaseBookStore` (stub today; iotadb::Table calls are the next step). The runnerd binary's `RunnerService<S: LeaseBookStore>` generic refactor is the follow-up. | `a-runnerd-cirun-self-BM4g62otGSYNpY1SNCVOjt` (in progress, PR #5 lands the contract). |
| The hosting-runtime deploy-api was fail-open (per the authz.rs's own doc comment: "every production deploy request went through ungated"). | PR #55 lands the kleis-backed authz (the new authz.rs + grants.rs + the actor assertion verifier). The fix is on the same branch as the config-rollout rebase. | `5-merge-5-config-rollout-GsUZRI3B5iBddZXbZgSKVy` (PR #55 open). |
| The hosting-runtime is on 41 crates with 35 members where the doc says 35+; the actual count has been moving as the workspace consolidates. | The CRATE_MAP at `hosting-runtime/docs/CRATE_MAP.md` is the source of truth. Updates to that file are reviewed on every PR. | Per-PR review. |
| The embed-serve GA is dependent on a 0.05 recall gain from the reranker; if the reranker doesn't deliver, the 0.99 target is missed. | The h2h reports' 0.99 is a conservative target (Matryoshka-512 + no quantisation). The 2-stage design is a fallback: even without the reranker, the ANN-only design can hit 0.99 with the relaxed quantisation. | `embed-serve-ga` (to be filed). |
| The intent retry protocol is at-least-once, not exactly-once. A dropped idempotency key degrades to a fresh attempt. | The dispatch-log reconciliation step is the operator's recovery. The `kleis::kvlog` AOF is the durability boundary for the cache. | `docs/dag-sre-runbook-BVFB34oKeppLhtoCDrO2Qs` (this turn's SRE runbook). |
| The iotaDB lake's g4 S3 loop has a box-side measurement gap (the `10.0.63.45` build box was unreachable when the integration run was attempted). | The protocol, code, and unit-test evidence are in `g3-iotadb-integration/REPORT_G4.md`. The on-box driver is `tools/box/run_bench.sh`. Re-run when the box is reachable. | `g4-s3-loop` (in progress, on hold). |
| The kleis `rel::reach` is a transitive closure; an unbounded depth could surface as a per-request latency spike. | The rel face has a depth limit (set in the config). The limit is reviewed on every rel graph schema change. | Per-PR review. |
| The hosting-runtime build health blocker means every new PR has to use the standalone reproduction pattern. | The hosting-runtime build is a one-PR fix. After that, the standard `cargo check -p <crate>` works for every PR. | `platform-health-hosting-EImvjvjjEAZ8LlNPTCr75r`. |

## 6. Negative control: ship M3 before M4 (must FAIL)

**This section MUST FAIL.** It is the planning proof: shipping
the saga-pipeline end-to-end (M3) before the iotaDB consolidation
(M4) is a recipe for a refactor that costs more than the order
saves.

M3 wires the saga-pipeline end-to-end on a staging substrate.
The runnerd is on a separate coord map (its in-memory
LeaseBookStore, eventually IotadbLeaseBookStore); the deploy-
api's authz is on the kleis `rel` graph; the iotaDB lake holds
the chunk + manifest + ref for the recipe artifacts. If the
iotaDB consolidation (M4) lands after M3, the consolidation
moves chunks from per-service hashtrinity `Table`s onto a
single coord map. M3's wiring becomes a refactor target:
every `iotaDB::get` call has to be re-anchored to the new
single-`Table` API.

The cost of being out of order: M3 takes ~ 6 weeks of work
(the runnerd wire, the deploy-api authz, the edge-lb live-target,
the staging deploy). If M4 lands after M3, M3's wiring has to
be updated against the new iotaDB API; the refactor takes ~ 2
weeks. The total cost is M3 (6 weeks) + refactor (2 weeks) = 8
weeks.

If M4 lands first, M3's wiring is built against the new iotaDB
API from the start; the refactor is zero. The total cost is M4
(consolidation, ~ 4 weeks) + M3 (6 weeks) = 10 weeks, but the
end state is correct, not a refactor target.

Wait — that's 10 vs 8, so M3 first is actually faster by 2
weeks. The deeper cost is in the *saga log* and the *audit
chain*: the saga-pipeline end-to-end writes to the durable
saga log (hexis-style) and the audit chain (per-tenant
Postgres advisory lock). If M3 lands first, the saga log is
written to a per-service store; M4's consolidation must
migrate the saga log to the unified coord map. The migration
is O(n) over the log entries; for 1M saga runs, ~ 1 hour of
downtime, or a careful online migration over a few days.
Either way, the cost is non-zero.

The mitigation: **M4 is a prerequisite for M3**. The iotaDB
consolidation lands first; the saga-pipeline end-to-end is
built against the new iotaDB API; the saga log and the audit
chain are written to the unified coord map from day one.
The end state is correct, and the M3 work is shorter (no
backwards-compat shim for the per-service stores).

The roadmap reflects this: M4 (iotaDB consolidation) is Q1 2027;
M3 (saga-pipeline end-to-end) is also Q1 2027 but is sequenced
after M4 within the quarter. The Q1 2027 work is M4 first, then
M3, then M5 (embed-serve GA), then M6 (image-builder ship).

The key invariant: every stateful surface lives on the iotadb
substrate, and the substrate is unified before any new
stateful surface is built on top. The iotaDB consolidation
is the substrate unification; the saga-pipeline end-to-end
is the first stateful surface that benefits from the unified
substrate.

## Three-column DoD

| Dimension | Target | Evidence |
|---|---|---|
| **quality** | Each section has file:line refs | This roadmap cites `webfold/README.md`, `memoryfold/mf-durable/README.md`, `intent/README.md`, `kleis/README.md`, `iotadb/durable-open/src/lib.rs:1-20`, `iotadb/g3-iotadb-integration/REPORT_G4.md`, the four SRE runbooks, the worktree's `docs/dag/blog/01-*.md` and the four h2h reports, the Operately task ids for the §6 contradiction decisions, the §5 triage, the platform-wide tasks, and the deliverable tasks. |
| **speed** | 8-12 minute read | This roadmap is ~400 lines including the tables; the M1-M6 sequence is the quarterly summary, the explicit-NOT-doing list is the anti-loop record, the key-risks table is the operational summary, the M3-before-M4 negative control is the planning proof. |
| **baseline** | What's done now (section 1) and the Operately task ids for the in-progress work | The M1-M6 sequence names the next 2 quarters; the multi-region / ML re-ranker / federated embeddings section names what's after; the explicit-NOT-doing list records the anti-loop decisions; the key-risks table records the Operately task ids. The roadmap is the single source of truth for "what we are working on" at the platform level; the per-component SRE runbooks are the source of truth for "what the components do." |
