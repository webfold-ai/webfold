# Harmonizing webfold + AT-SPI2-cua + telos + memoryfold: the runtime flow

**2026-10-11.** The architectural integration doc that answers
three questions:

1. **What does `--gain` telemetry actually entail?** (A correction
   to the super-stack inventory that dismissed it as "covered by
   telos + ptyktos-meteroid" — that dismissal was sloppy. The shape
   of the audit log + the counted-vs-estimated discipline + the
   user/machine separation is a real surface Ptyktos has to ship.)
2. **How do webfold's query, retrieval, and higher-level extraction
   features harmonize with `telos` and `memoryfold` at the
   runtime?** The data shapes that bridge each stage, the actual
   API contracts, and the path from a user query to a signed
   audit receipt to a memory row.
3. **How does the Computer-Use-Agent (CUA) side
   (`AT-SPI2-cua` + `webfold::headless` + `BotIdentity`) flow
   through the same audit + memory pipeline?** The desktop and
   the browser share the same substrate; the doc makes that
   visible.

This is the integration doc. It is not a port; it is the
contract.

---

## 1. What `--gain` actually entails (and why the inventory skip was sloppy)

[`xerj gain`](https://github.com/xerj-org/xerj) is a thin CLI over
the node's hash-chained audit log
(`engine/crates/xerj-autoindex/src/gain.rs`). It is not a metrics
dashboard. The discipline is:

- **Counted, not estimated.** Every number is a real wire-level
  event from the audit log. The CLI explicitly refuses to compute
  counterfactuals like "tokens saved" or "time saved" — those read
  well until someone A/B-tests the estimate.
- **User vs machine traffic.** The audit entries carry an `actor`
  field (set server-side from the request itself, not by the
  client) that distinguishes user searches from autoindex's own
  verification round-trips. Without this, a flawless onboarding
  reports a 3% hit rate because the catalog sweeps dominate.
- **Probes vs catalog sweeps.** Within "machine" traffic, the
  note's `size=0` flag identifies counting probes (probes that
  asked for no hits), and the resource field identifies catalog
  sweeps. The two are reported separately in the JSON output for
  the honesty line.
- **Hash-chained.** The audit log entries are hash-chained so the
  node can't rewrite history without detection. This is the
  non-negotiable substrate property.
- **Fallback port discovery.** The audit API lives on the node's
  native REST listener (port 8080) by default, not the ES-compat
  port (9200). The CLI tries the configured URL first, then walks
  a candidate list (port 8080 on the same host, port+1) so a node
  started with `--insecure` doesn't need hand-guessing.
- **Two output shapes.** A human dashboard (searches served, %
  with hits, p50 / p95 latency, recent-search strip of `█` / `·`
  glyphs, top-5 busiest indices) and a JSON line for machine
  consumers. The JSON output includes the `excluded_machine_
  searches` block so the consumer sees the honesty line.

### What Ptyktos needs to ship

The super-stack inventory (PR #77) listed `--gain` as a skip,
grounded in "telos + ptyktos-meteroid cover it." That was wrong.
`ptyktos-meteroid` is a billing surface; `telos` records signed
events. Neither is the **counted-telemetry-from-the-audit-log
surface** that `--gain` is.

The shape Ptyktos needs:

1. **The audit log substrate.** `telos`'s `DecisionReceipt` is
   already hash-chained over canonical JSON. It is the right
   substrate. The work is the wire shape that `webfold gain`
   reads from.
2. **The actor field.** Every `DecisionReceipt` already carries
   `tenant_id` and `action_id`; the `actor: user | machine`
   field is a one-line addition to the receipt schema (or a
   derived field in the gain CLI's reader).
3. **The gain CLI.** `webfold gain [--json]` — same shape as
   xerj's. Reads the audit log, classifies the events, emits
   the dashboard and the JSON. Already a candidate for the
   super-stack sequence as PR #27.
4. **The dashboard rendering.** The recent-search strip is a
   terminal-only rendering; the JSON output is the API for
   `ptyktos-webgui`. Both ship with the same CLI.
5. **The honesty line.** Even if the agent crashed, the
   dashboard reports the counted number, not the estimated
   one. The output deliberately has no "tokens saved" field.

This is a new PR in the super-stack sequence. The skip was
sloppy; this doc corrects it.

---

## 2. The runtime flow: from a user query to a signed receipt + a memory row

The webfold ecosystem has four sibling substrates, each owning a
distinct stage of the runtime flow:

| Substrate | Stage it owns | Primitive |
|---|---|---|
| `webfold` | Web capture, extraction, citation | `webfold::fetch`, `webfold::extract`, `webfold::citation::Statement`, `webfold::citation::ArchiveRef`, `webfold::claim_ledger::{Claim, Source, Ledger, Receipt, AuditSink}` |
| `AT-SPI2-cua` | Desktop capture, action surface | `AT-SPI2-cua::uinput-action::Pointer`, `AT-SPI2-cua::atspi-perception::ActionKind::{Click, Fill, SetValue, Perform, ...}` |
| `telos` | Governance, signed event | `telos::DecisionReceipt` (canonical-JSON keccak256, hash-chained), `telos::AuditSink` |
| `memoryfold` | Episodic memory, screen, usage rollup | `memoryfold::room::{Room, Drawer, Wing}`, `memoryfold::screen::probe`, `memoryfold::audit::{AgentUsageSink, LorelakeAuditSink}` |
| `iotadb` | 5-face store (row/column/posting/vector/edge) | `iotadb::PostingIndex`, `iotadb::vector::KdTree`, `iotadb::lsh`, edge `reachable` |
| `modelfold` | Embedding, retrieval, rerank, decide | `modelfold::text_embed`, `modelfold::rotorlm` (rerank), `modelfold::countlm` (decide), `modelfold::spectral` (MRL) |

The runtime flow threads through all of them in a fixed order,
with a data shape at every boundary. The shape at each boundary
is what makes the harmonization work.

### 2.1 The query path: from `webfold search` to a ranked result

```
User: "What was the deadline for the Q3 insurance filing in Australia?"
   |
   v
[MCP / CLI / SDK] webfold-mcp::webfold_search
   |  (q, top_k=10, mode=hybrid)
   v
webfold::engine::search  (RRF over BM25 + kNN, PR #12)
   |  uses iotadb::PostingIndex (lexical, lib.rs:439)
   |  uses iotadb::vector::KdTree (kNN, lib.rs:vector.rs)
   |  fuses with RRF (rank-bound top-k, O(1) cancel per arm)
   v
iotadb returns ranked hits:
   [{ doc_id, score, content_hash, warc_ref, snippet }, ...]
   |
   v
webfold::citation::hydrate  (per-hit: fetch the body from WARC, recompute SHA-256)
   |  per cite: webfold::citation::ArchiveRef {
   |      url, warc_offset, body_sha256, retrieved_at
   |  }
   v
[boundary 1] webfold returns the ranked citations to the caller
   (model, CLI, or another tool)
```

The data shape at boundary 1 is `Vec<RankedCitation>`. It is
immutable: it carries the WARC + body SHA-256 + retrieval
timestamp, so the caller cannot accidentally pass through an
artefact that wasn't actually fetched.

### 2.2 The claim path: from a model output to a per-claim audit

```
Model emits a research report (a list of claims):
   [{ "id": "c1", "text": "...", "source_url": "https://..." },
    { "id": "c2", "text": "...", "source_url": null }, ...]
   |
   v
webfold::claim_ledger::claim_ledger(claims, sources)
   |  sources = the hydrated ArchiveRefs from boundary 1
   |  per-claim substring grounding (Atlas-shaped primitive)
   v
[boundary 2] webfold::claim_ledger::Ledger {
   claims: [{ id, text, source_url, state: Grounded|Computed|Exhausted }],
   grounded_count, computed_count, exhausted_count,
   unsupported_sentences,
   fingerprints: { c1: BLAKE3(text|lowercase|ws-collapsed|src_url), ... }
}
   |
   v
[boundary 3] webfold::claim_ledger::Receipt::from_ledger(&ledger)
   |  canonical_json (sorted keys, no whitespace)
   v
[boundary 4] telos::DecisionReceipt {
   receipt_id, action_id, tenant_id, cycle_id, emitted_at,
   state_observed: { query, top_k, mode },
   alternatives_considered: [the per-mode results],
   forecast: { mean, lower_bound, upper_bound },
   rule_versions: { cedar_policy, jdm_ruleset, webfold_version, telos_version },
   cedar_decision: { decision: "ALLOW", request_digest, determining_policies },
   wallet_contract_checks: [],
   tools_invoked: [{ capability: "webfold.search", cost: "0", status: "ok", idempotency_key }],
   outputs: { ledger: Ledger, claim_count, grounded_count },
   external_verification: [{ kind: "warc", reference: "<body_sha256>", checked_at }],
   canonical_hash: keccak256(canonical_json(receipt) - canonical_hash field)
}
   |
   v
telos::persist_receipt(receipt)
   |  writes to the LorelakeAuditSink
   |  hash-chained (the canonical_hash of N includes the canonical_hash of N-1)
   v
[boundary 5] webfold returns the receipt (id + canonical_hash) to the caller
```

The data shape at boundary 5 is the signed event. The caller
can verify the receipt with `telos::ExternalVerification` —
no need to trust webfold.

### 2.3 The memory path: from a session to a folded room

```
The session:
   - user_query, the search, the claims, the receipts
   - the agent's actions (browser clicks, page navigations, form fills)
   - the WARC + DOM snapshot
   - the model's response to the user
   |
   v
memoryfold::screen::probe(record, DEFAULT_LAWS)
   |  fail-closed: secrets + injection markers are hard-rejected
   |  PII: redacted-then-stored (BND-6)
   v
memoryfold::room::commit_drawer(room_id, drawer_bytes)
   |  drawer_bytes = BLAKE3(content) of the immutable session body
   |  content-addressed: same body stored twice = one object
   v
memoryfold::room::DrawerStats rollup per room:
   { min_ts, max_ts, keyword_mask, drawer_count }
   |  prunes future searches to the room's subtree
   v
[boundary 6] memoryfold::audit::AgentUsageSink::record({
   ptyktos.agent_usage.v1: { trace_id, span_id, agent, tool, status,
                              policy_decision, client_family, ts,
                              duration_ms, tokens, cost_usdc }
})
   |  writes to LorelakeAuditSink (count face + note face)
   v
[boundary 7] future queries hit the room:
   - lexical via the room's PostingIndex (if any)
   - semantic via the room's vector (if any)
   - the room's DrawerStats prunes the search
```

The data shape at boundary 7 is a `MemoryRecord`. The
`MemoryStore::retrieve` call returns a ranked list of records
plus provenance, the same shape as `Vec<RankedCitation>` at
boundary 1 — the two boundaries share the data shape, so a
query that has both retrieval hits and memory hits can be
fused by the same RRF (PR #12).

### 2.4 The data shapes that bridge each boundary

| Boundary | From | To | Shape |
|---|---|---|---|
| 1 | webfold::engine | caller | `Vec<RankedCitation>` (doc_id, score, content_hash, warc_ref, snippet) |
| 2 | claim_ledger | claim_ledger | `Ledger` (per-claim state, fingerprints) |
| 3 | claim_ledger | telos | `Receipt` (canonical_json) |
| 4 | telos | telos | `DecisionReceipt` (canonical_hash, hash-chained) |
| 5 | telos | caller | `(receipt_id, canonical_hash)` |
| 6 | memoryfold | memoryfold | `MemoryRecord` (BLAKE3 content-addressed) |
| 7 | memoryfold | caller | `Vec<RankedMemory>` (same shape as boundary 1) |

The same shape at boundary 1 and boundary 7 is not an accident.
It is the harmonization: a query can fuse live retrieval with
memory hits via the same RRF, and the per-claim ledger can
ground against either source.

### 2.5 The PR sequence that ships this

The harmonization is the web of cross-crate PRs. Some are in
the super-stack sequence, some are substrate-level, and some
are new (not in the inventory). The list:

| PR | What | Crate | New / existing |
|---|---|---|---|
| #12 (inventory) | RRF with rank-bound top-k | webfold | new code |
| #13 (inventory) | MRL variable-dim embeddings | modelfold | new code |
| #27 (new — corrects the skip) | `webfold gain` (audit-log → counted dashboard) | webfold | new code |
| #28 (new) | `telos` actor field (`user | machine`) | telos-receipt | schema addition |
| #29 (new) | `webfold::citation::hydrate` (WARC → ArchiveRef with body SHA-256) | webfold | extract from `replay.rs` into a public API |
| #30 (new) | `webfold::claim_ledger` → `telos::DecisionReceipt` adapter | webfold + telos | new code, one function per crate |
| #31 (new) | `webfold::claim_ledger` → `memoryfold::screen::probe` adapter | webfold + memoryfold | new code, one function per crate |
| #32 (new) | `memoryfold::audit::AgentUsageSink` → `webfold::mcp` (one row per MCP tool call) | webfold-mcp | new code |
| #33 (new) | `memoryfold::room` ↔ `webfold::workspace` (the room is the workspace, the drawer is the research session) | webfold + memoryfold | new code, one type per crate |
| #34 (new) | `webfold gain --room` (audit-log scoped to a memory room) | webfold + memoryfold | new code |
| #35 (new) | The `ptyktos.agent_usage.v1` → `telos::DecisionReceipt` adapter (one row → one receipt) | telos + memoryfold | new code |

The new PRs (#27–#35) extend the super-stack sequence from 25
to 33. The substrate is real; the work is the wiring and the
schema additions.

---

## 3. The Computer-Use-Agent path: desktop + browser share the audit pipeline

The CUA side uses `AT-SPI2-cua` for the desktop (the
accessibility tree) and `webfold::headless` for the browser (the
CDP / accessibility interface). Both end up in the same audit
pipeline, and the data shape is the same.

```
User task: "Log in to NZ Post and check the parcel status of PP12345"
   |
   v
[agent loop] AT-SPI2-cua::atspi-perception::agent
   |  reads the desktop's accessibility tree (the running browser is just another app)
   |  identifies the "Track parcel" text field
   v
AT-SPI2-cua::actuate::perform(agent, Action::Fill { ref: "...", value: "PP12345" })
   |  type "PP12345" via the uinput-action layer
   |  captures the action (ref + value + before-text + after-text)
   v
[boundary A] AT-SPI2-cua::CapturedAction {
   target_ref, action_kind, value, before, after,
   screen_at, accessibility_tree_hash (BLAKE3 of the tree)
}
   |
   v
webfold::headless::Browser (if the desktop app is actually a browser)
   |  if the desktop app launches a browser, webfold::headless takes over
   |  BotIdentityConfig tags the session
   v
webfold::headless::navigate(url)  -> webfold::fetch::get(url)
   |  produces the WARC + body SHA-256
   v
[boundary B] webfold::citation::ArchiveRef (same shape as boundary 1)
   |
   v
webfold::claim_ledger (same path as 2.2)
   |
   v
telos::DecisionReceipt (same path as 2.2)
   |  tools_invoked now includes the CUA action
   |  { capability: "atspi.fill", target_ref, before, after, idempotency_key }
   v
memoryfold::room (same path as 2.3)
   |  the room holds the desktop session AND the browser session
   |  the drawer is the CUA's per-task commit
   v
[boundary C] the agent loop continues with the same per-claim + per-action audit
```

The key insight: **boundary A and boundary B are the same
shape**. The CUA's captured action and the browser's fetched
citation are both immutable, content-addressed artefacts (one
addresses the desktop tree, the other the wire response), and
they both flow into the same `claim_ledger → telos → memoryfold`
pipeline. The desktop and the browser share the substrate.

### 3.1 What the buyer sees

The buyer's audit log for a single CUA task shows:

| Tool | What it was | Audit row |
|---|---|---|
| `atspi.read_tree` | The desktop's accessibility tree | `LorelakeAuditSink` row + BLAKE3 of the tree |
| `atspi.fill` | The "PP12345" text field | `DecisionReceipt` with `capability: atspi.fill, before: "", after: "PP12345", idempotency_key` |
| `webfold.fetch` | The GET to `https://...` | WARC row + `ArchiveRef` |
| `webfold.claim_ledger` | The per-claim audit | `DecisionReceipt` with the ledger + canonical_hash |
| `telos.persist` | The signed event | hash-chained, keccak256-canonical |
| `memoryfold.room.commit` | The session commit | Drawer row, content-addressed |

The buyer can re-derive the entire task from the audit log. The
audit log is the source of truth; the live run is just a
replay of it.

### 3.2 The BotIdentity binding

`BotIdentityConfig` is the buyer's per-workflow identity for the
CUA + browser session. It carries:

- `tenant_id` (the buyer)
- `workspace_id` (the agent's room in memoryfold)
- `bot_name` (the buyer-declared identity)
- `allowlist` (the URLs and desktop apps the bot may access)
- `rate_limits` (per-minute, per-hour, per-day)

The same `BotIdentityConfig` is used at every boundary — A
(CUA), B (browser), 1 (search), 4 (telos), 6 (memoryfold). The
identity is not a single-crate concern; it is the substrate's
thread that ties the runtime together.

### 3.3 The PRs that ship the CUA harmonization

| PR | What | Crate | New / existing |
|---|---|---|---|
| #36 (new) | `AT-SPI2-cua::CapturedAction` (the boundary-A shape) | AT-SPI2-cua | new type |
| #37 (new) | `AT-SPI2-cua::CapturedAction` → `webfold::claim_ledger::Claim` adapter | AT-SPI2-cua + webfold | new code |
| #38 (new) | `BotIdentityConfig` is the substrate-wide identity (not a webfold-only type) | webfold + telos + memoryfold | cross-crate type |
| #39 (new) | The CUA → `telos::DecisionReceipt` adapter (every `atspi.fill` is a `tools_invoked` row) | AT-SPI2-cua + telos | new code |
| #40 (new) | The CUA → `memoryfold::room` adapter (the desktop tree is a drawer) | AT-SPI2-cua + memoryfold | new code |
| #41 (new) | The `ptyktos.agent_usage.v1` row for the CUA (separate from web rows; same `AgentUsageSink`) | memoryfold + webfold-mcp | new code |

These are not in the super-stack sequence. They are the
CUA-specific harmonization PRs. The super-stack sequence is the
web side; the CUA side is parallel.

---

## 4. The higher-level extraction features: facts, citations, and the research report

The "higher-level extraction" surface is the model-side
construction: the model reads the ranked citations (boundary 1),
emits the per-claim report, the claim_ledger classifies each
claim, the telos signs the audit, and the memoryfold captures
the session. The buyer sees a research report with per-claim
audit + signed receipts + memory committed.

The shape of the report the buyer receives:

```json
{
  "report_id": "uuid-v4",
  "tenant_id": "uuid-v4",
  "workspace_id": "uuid-v4 (the memory room)",
  "session_id": "uuid-v4 (the memory drawer's id)",
  "query": "What was the deadline for the Q3 insurance filing in Australia?",
  "claims": [
    {
      "id": "c1",
      "text": "Q3 insurance filings were due 31 October 2026.",
      "source_url": "https://...",
      "state": "Grounded",
      "fingerprint": "blake3:...",
      "warc_ref": { "offset": 12345, "body_sha256": "..." },
      "receipt_id": "uuid-v4",
      "canonical_hash": "keccak256:..."
    },
    ...
  ],
  "grounded_count": 7,
  "computed_count": 1,
  "exhausted_count": 2,
  "unsupported_sentences": ["..."],
  "memory": {
    "room_id": "uuid-v4",
    "drawer_id": "uuid-v4 (BLAKE3 of the session body)",
    "usage_rollup_row": "ptyktos.agent_usage.v1:..."
  },
  "audit": {
    "receipt_count": 9,
    "earliest": "2026-10-11T...",
    "latest": "2026-10-11T...",
    "hash_chain_head": "keccak256:...",
    "all_signed": true
  }
}
```

The report is **self-describing**. The buyer can verify:

- Every claim has a `fingerprint` (BLAKE3, determinable from the
  text + source URL alone — the buyer can re-derive it).
- Every claim has a `warc_ref` (the WARC is the wire evidence;
  the buyer can re-fetch the URL and re-compute the SHA-256).
- Every claim has a `receipt_id` (the telos receipt is the
  governance-side signed event; the buyer can verify the
  canonical_hash with `telos::ExternalVerification`).
- The session has a `drawer_id` (the memory drawer's BLAKE3
  hash; the buyer can re-derive it from the session body).
- The audit section reports the count of receipts, the
  hash-chain head, and the `all_signed: true` boolean.

The buyer does not have to trust Ptyktos. The buyer re-derives
the report from the artefacts the report cites. That is the
`VERF-6` invariant: a located boundary with a verifiable
re-derivation path.

### 4.1 The PRs that ship the higher-level surface

| PR | What | Crate | New / existing |
|---|---|---|---|
| #42 (new) | The `webfold report <query>` CLI (the shape above) | webfold | new code |
| #43 (new) | The `webfold-mcp` `webfold_report` tool (same shape, MCP entry point) | webfold-mcp | new code |
| #44 (new) | The `webfold report --verify` flag (re-derives the report from the artefacts) | webfold | new code |
| #45 (new) | The TypeScript / Python SDK binding for `webfold_report` (the buyer-side type) | sdks/typescript, ptyktos-sdk-python | new code |
| #46 (new) | The `telos::ExternalVerification` integration (the buyer can verify without trust) | telos | new code |
| #47 (new) | The `memoryfold::room::DrawerStats` rollup exposed via `webfold report --room` | webfold + memoryfold | new code |
| #48 (new) | The MRL-aware `webfold report --dim 64|128|256` (variable-dim retrieval for the buyer) | webfold + modelfold + iotadb | new code |

The number is honest: 8 new PRs for the higher-level surface.

---

## 5. The harmonization matrix (one-page summary)

The four substrates, the seven boundaries, and the PRs that ship
each:

| Substrate | Boundary 1 (search) | Boundary 2 (claim) | Boundary 3 (canonical receipt) | Boundary 4 (signed event) | Boundary 5 (signed return) | Boundary 6 (memory) | Boundary 7 (memory return) |
|---|---|---|---|---|---|---|---|
| **webfold** | `engine::search` (#12) | `claim_ledger::claim_ledger` (existing) | `claim_ledger::Receipt::from_ledger` (existing) | `telos::DecisionReceipt` adapter (#30) | `telos::persist_receipt` (existing) | `memoryfold::screen::probe` adapter (#31) | `MemoryStore::retrieve` (existing) |
| **AT-SPI2-cua** | (n/a — CUA enters at boundary 2) | `atspi::CapturedAction` → `Claim` adapter (#37) | (n/a) | `atspi::CapturedAction` → `DecisionReceipt` adapter (#39) | (n/a) | `atspi::CapturedAction` → `room::drawer` adapter (#40) | (n/a) |
| **telos** | (n/a) | (n/a) | (n/a) | `telos::DecisionReceipt` (existing) | `telos::persist_receipt` (existing) | (n/a) | (n/a) |
| **memoryfold** | (n/a) | (n/a) | (n/a) | `ptyktos.agent_usage.v1` → `DecisionReceipt` adapter (#35) | (n/a) | `memoryfold::room` (existing) | `memoryfold::room::retrieve` (existing) |
| **iotadb** | `PostingIndex` + `KdTree` + RRF (#12) | (n/a — claim_ledger is in-memory) | (n/a) | (n/a) | (n/a) | `LorelakeAuditSink` (existing) | (n/a — memory is folded at the room level) |
| **modelfold** | `text_embed` + `rotorlm` rerank (existing) | (n/a) | (n/a) | (n/a) | (n/a) | (n/a) | (n/a) |
| **Crate integration** | `webfold::engine` (existing) | `webfold::claim_ledger` (existing) | `webfold::claim_ledger` + `telos-receipt` (existing) | `telos-receipt` (existing) | `telos-receipt` (existing) | `webfold` + `memoryfold` (#31, #33) | `memoryfold` (existing) |
| **PR ordinal** | #12 (RRF) + #29 (hydrate) | (existing) | (existing) | #30 + #35 + #39 | (existing) | #31 + #33 + #40 | (existing) |

The matrix is the plan. Each cell is either an existing
primitive (the work is wiring), a new PR in the super-stack
sequence, or a new PR this doc adds.

---

## 6. The runtime invariant

The harmonization is built on one invariant:

> **Every artefact that crosses a boundary is immutable and
> content-addressed. The shape that crosses is the
> shape that gets audited.**

That invariant is what makes the system auditable. The WARC is
the wire evidence; the ArchiveRef is its address; the
`body_sha256` is its content hash. The claim is the model's
output; the Ledger is its classification; the Receipt is its
canonical form. The room is the workspace; the drawer is the
session; the BLAKE3 hash is the address. The receipt is the
governance event; the keccak256 hash is the audit anchor.

Every boundary is the same pattern: a typed, content-addressed
artefact with a canonical form. The buyer can re-derive the
artefact from the cited sources; the system never asks the
buyer to trust the runtime.

That is the harmonization. The rest is the wiring.

---

## 7. Cross-references

- [`SUPER-STACK-INVENTORY-2026-10-11.md`](https://github.com/webfold-ai/webfold-marketing/blob/main/docs/competitors/SUPER-STACK-INVENTORY-2026-10-11.md)
  — the strategic map; this doc is the integration map.
- [`webfold-exad-trichotomy`](https://app.operately.com/tasks/webfold-exad-trichotomy-Ew3NpavW7CkAs44hGgh6cy)
  — the engine math.
- [`webfold-vs-exa-firecrawl`](https://app.operately.com/tasks/webfold-vs-exa-firecrawl-CXfMuX2wYQKdu3CZ0EjXH)
  — the gap analysis.
- [`p3 exa-d incremental on our primitives`](https://app.operately.com/tasks/p3-exa-d-s-incremental-on-PMr69PzPSVp7uWbffjZQl)
  — the incremental model.
- [`w47 memoryfold landscape`](https://app.operately.com/tasks/w47-memoryfold-landscape-HqcKWGlITuDNJ8ibF8XKXI)
  — the memory substrate.
- [`multi-face-embedding`](https://app.operately.com/tasks/multi-face-embedding-one-Cf3mFnr2VbrGrVGxLngqG2)
  — the MRL primitive.
- [`p2 our canon`](https://app.operately.com/tasks/p2-our-canon-the-query-as-EsZ2kJwpmyCi00MieiC7GL)
  — the canonical index design.
- [`p5 the benchmark that it works`](https://app.operately.com/tasks/p5-the-benchmark-that-it-GGtFXHltIOp0ovhjIdAEoI)
  — the DoD gate.
- [`telos`](https://github.com/webfold-ai/telos) — governance + signed events.
- [`memoryfold`](https://github.com/webfold-ai/memoryfold) — episodic memory + screen + audit.
- [`iotadb`](https://github.com/webfold-ai/iotadb) — 5-face store.
- [`AT-SPI2-cua`](https://github.com/Ptyktos/AT-SPI2-cua) — desktop capture.

## Status

**2026-10-11**: This doc (the harmonization map) merges
alongside the inventory doc (PR #77). The two together name
the 33-PR super-stack sequence and the 7-PR CUA harmonization
sequence. The next move is the user picks the first PR from
either sequence and the work starts.
