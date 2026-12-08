# From device identity to the agent mesh

Status: **design, 2026-11-29.** Nothing in this document is built by this change. It is an architecture and a staged
plan, written from reading the repositories and from three live checks (listed in section 0.3).

Terminal handle: Hubert worker `task_be45e0421a53`. Operately task: none yet.

Handling: this repository is private. The document deliberately names **no host addresses** (they are in
`webfold-documentation-saas` `docs/sre/webfold-lan-topology.md`) and gives no file and line for open security gaps;
it points at the Orca item instead. Re-read it for that before copying any part of it into a public repository.

The owner's intent, in their words: from the new device-auth feature (OAuth device grant, a device registry, opt-in
push) "we should be able to do the transport / meshd / VPN stuff for AI memory, distributed mesh agent systems,
session search and the agentvfs stuff too."

Naming: Webfold only. No secrets are named or quoted here; key and token material appears only as a kind of thing.

## 0. Answer first

**Yes, it composes, and most of the pieces exist. The missing piece is one join, not a new system.** A device that has
logged in already proves "this human approved this device". The mesh already proves "this Ed25519 key signed this
record" (`transport::dialkey`, `pkarr_relay`) and "this peer is the key it claims" (`transport::native`). Nothing yet
says "this key belongs to a device that this account enrolled, and may do X until time T". That statement is the
**enrolment join**, and every workload below is a client of it.

The decision this document recommends:

1. **A device owns a random Ed25519 key. It is generated on the device, never derived from a shared string, and the
   platform only ever sees the public half.** (Section 1.3 explains why the existing "dialkey is a shared secret"
   shape is wrong for a device.)
2. **The device registry in `webfold-saas-api` is the single source of truth for membership.** meshd, the edge and
   peers are caches of it, with a stated staleness bound.
3. **Authority is carried by short-lived, key-bound capability tokens** (AIM's `act`-chained ES256 JWTs with a
   SPIFFE subject, `webfold-ai/aim`), not by long-lived allowlists. Revocation is "stop minting", bounded by the token
   lifetime; signed revocation gossip is deferred to Stage 3 (6, item 2).
4. **The platform is a rendezvous and a relay of last resort, not a reader.** Device-to-device traffic is
   end-to-end authenticated and encrypted with the native handshake; the platform sees metadata, not content.
5. **Four workloads, one order:** session search first (read-only, smallest blast radius, already has a resident local
   engine), then agentvfs read mounts, then memory replication, then agent dispatch (the only one that executes
   anything remotely, so it comes last and needs per-agent identity first).

### 0.1 Evidence legend

| Tag | Meaning |
|---|---|
| **SHIPPED** | Merged to a default branch and read at that commit, or measured live today. |
| **MERGED, NOT DEPLOYED** | On a default branch; no evidence it is running anywhere. |
| **OPEN PR** | A pull request exists and is not merged. |
| **LOCAL ONLY** | Work exists in a developer workspace and is not on the remote. I could not read it. |
| **PROPOSAL** | Designed here. Nothing exists. |
| **NOT RE-CHECKED** | A claim from a document that I did not re-check. |

"Merged is not delivered": a merge into a side branch or an undeployed default is not a deployment, and I have
labelled each row accordingly.

### 0.2 What exists today, in one table

| Piece | State | Evidence |
|---|---|---|
| OAuth device grant on `auth.webfold.ai` | **SHIPPED (live) but its PR is OPEN.** The issuer advertises it today; the code is not on `main`. | Live: `GET https://auth.webfold.ai/.well-known/openid-configuration` returned `device_authorization_endpoint` = `https://auth.webfold.ai/oauth2/device/auth` and grant type `urn:ietf:params:oauth:grant-type:device_code`, checked 2026-11-29. Code: `webfold-ai/webfold-webgui#63`, state OPEN, base `main`. |
| `webfold auth login` client, 10-case mock suite | **LOCAL ONLY** (the PR body says it lives in `webfold-ai/webfold`; no open or merged PR there mentions it). | `gh pr list -R webfold-ai/webfold` on 2026-11-29. |
| Device registry in `webfold-saas-api` | **LOCAL ONLY / in progress.** No branch or PR on the remote. | `gh api repos/webfold-ai/webfold-saas-api/branches` has no `device` or `registry` branch; open PRs are #121, #122, #123. |
| Signed dialkeys, pkarr packets, signed DNS | **SHIPPED** | `transport` `src/dialkey.rs` (1029 lines), `src/pkarr.rs`, `src/signed_dns.rs`. |
| meshd: pkarr relay plus authoritative DNS zone | **SHIPPED as a binary**; a container reportedly runs on LXC 5466 `webfold-mesh`. | `src/bin/meshd.rs`; `webfold-saas-api/docs/deployment.md` (checked 2026-11-22, **not re-checked today**). |
| Authenticated encrypted peer channel | **SHIPPED** (framed streams only) | `src/native.rs:1-40`; the plaintext `raw_halves()` caveat is quoted in 3.3. |
| Default-deny per-peer grants and one-time enrolment tokens | **SHIPPED**, in-memory | `src/bastion.rs:60-160`. |
| Edge: hostname layer, SNI routing, connector pool | **SHIPPED as code**; live status **NOT RE-CHECKED**. | `src/edge.rs:1-20`, `src/edge_proxy.rs` (`sni_route` :118, `decide_passthrough` :131, `ConnectorPool` :221); README says `edge-lb` implements HTTP, tunnel and SNI forwarding. |
| NAT hole punching, QUIC state machine, bastion-as-VPN | **Not built**, stated by the crate itself. | `README.md` "What it does not do". |
| Fleet control plane with signed requests, closed enrolment, signed config push | **SHIPPED** | `relayfold` `relayfold-control/README.md`. |
| Per-agent identity broker (SPIFFE subject, RFC 8693 `act` chain, short TTL) | **SHIPPED as a repo**; not wired to agents. | `webfold-ai/aim` README. Orca item 30 says per-agent identity is "not started" and owned by the managed-agents API lane. |
| Session records, checkpoints, usage, redact-on-write, read-only MCP tools | **SHIPPED** (merged) | `conduit` PRs #40, #41, #42, #46; `docs/architecture/agent-source-control.md`. |
| Resident local search over a folder | **SHIPPED** | `webfold` `src/folder_ix/serve.rs:1-11`, `src/folder_cli.rs`. |
| `context_pack` memory retrieval | **MERGED, NOT DEPLOYED** | `iotadb#73`, merged 2026-11-28 into `main`. |
| agentvfs | **SHIPPED as a library and CLI**; snapshot, restore, FUSE and MCP export are stubs. | `webfold-ai/agentvfs` README crate table. |

### 0.3 What I checked live, and what I could not

Live today: the issuer's discovery document (above). Read from the remote default branch at today's head: the
`transport`, `relayfold`, `servelet`, `agentvfs`, `aim`, `conduit` and `iotadb` files cited. Read from the working
copy at `~/.cache/agentvfs-memory-reference`: the agentvfs README; that copy predates agentvfs#4 (the iotaDB
rename), so I used the org repo for names. Searched: `gh search code agentvfs --owner webfold-ai` (hits are
`peregrine-agent` docs and `webfold-saas-api/services/webfold-agent-runner`, which reference it) and the `agentvfs`
repository. **Operately was not searched** (no connector from this session); the one Operately task id below comes
from agentvfs's own `docs/local-session-wiring.md`.

**Could not read, and so not claimed:**

- The device registry and the `webfold auth login` client: not pushed. Everything about their wire shape below is a
  **proposal** shaped by the constraints, not a description.
- The state of LXC 5466 today. I did not log in to any host. The address and image come from
  `deployment.md` and `webfold-lan-topology.md`, both dated 2026-11-22.
- The `memoryfold` MCP server's source: there is no repository of that name (`gh repo view webfold-ai/memoryfold`:
  not found; `gh repo list webfold-ai --limit 300` returned 79 repositories, of which only `memorybench` and `telos`
  match "memory" or "telos"). The tools exist in my session (`memory_record`, `memory_recall`, `memory_forget`,
  `doc_search`); where they live I could not establish.
- A mesh fault-injection program. `webfold-qa` exists (`webfold/crates/qa`) but its description is "visual regression
  and QA on webfold's own renderer"; it is not a mesh harness. The nearest real thing is `bench/tests/harness/net-chaos`
  (faultbox toxics against WebSocket and EventSource, 28 checks). If a mesh QA program is being built in parallel, it
  has not reached a remote.
- **Did not read** (not "could not"): `webfold-documentation-saas/docs/sre/kener-status-page-plan.md`, so no SLO
  below claims to come from it; the `telos` repository's gate internals (I rely on `conduit`'s description of
  `telos-gate` and `telos-receipt`, and read only the head of `telos-agent/src/bin/telos-session.rs`); and
  `peregrine-agent` beyond a code-search listing.
- **Superseded for `webfold-cli` by decision 8 in section 6** (JWT, at most 15 min, offline JWKS verify). As read at PR #63's head: Hydra's `strategies.access_token` is `opaque` in
  `webfold-webgui` `deploy/auth/hydra/hydra.yml` (PR #63's head), and the device-grant access token lifespan is `1h`.
  **The owner's brief said JWT; the shipped configuration says opaque.** An opaque token cannot be verified locally,
  so the registry must introspect it (RFC 7662) or the device exchanges it once for a key-bound capability token
  (which is the design below). The lan-topology doc agrees ("Access tokens are opaque; the API verifies the
  `id_token`", as of 2026-11-07).
- Branch lists were paginated: no `device` or `registry` branch exists on `webfold-saas-api`; `webfold` has only the
  unrelated `registry/site-evidence`.

## 1. The identity chain

```
 human ──approves in browser──▶ Hydra/Kratos (auth.webfold.ai)
                                   │  device_code grant, scopes webfold:device*
                                   ▼
   device ── access token ──▶ webfold-saas-api  POST /v1/devices {pubkey, label}      [PROPOSAL]
     │                              │  registry row: account, device id, pubkey, created, revoked_at
     │                              │  mints: capability token (AIM, key-bound, ≤300 s)
     │ generates Ed25519 key        ▼
     │ locally (never leaves)   registry ──reconcile──▶ meshd publish allowlist + edge connector grants
     ▼
   pkarr record signed by the device key ──PUT──▶ meshd :6881 ──▶ DNS :5353 / GET /<key>
     ▲                                                              │
     └────────── second device: resolve(public key from registry) → verify sig → native handshake → capability token
```

### 1.1 Account to device (the device grant)

**OPEN PR `webfold-webgui#63`, live on the issuer.** The grant is RFC 8628. The Hydra client `webfold-cli` is public
(no secret), grants `device_code` and `refresh_token`, scopes `openid offline_access webfold:device
webfold:device.usage webfold:device.sessions`, refresh lifetime 90 days (PR body). The user code is 8 characters from a
32-symbol alphabet, 5 s polling interval, 10 minute lifetime. `/device` needs a Kratos session so a stranger cannot
probe codes. The PR records that Hydra v26.2.0 never answers `slow_down` and keeps `authorization_pending` after
expiry and denial, so the client enforces its own interval and deadline. Revocation of a refresh token was exercised
(approve, token, userinfo, refresh, revoke: 6/6 against a throwaway stack).

What this gives the mesh: **a human-approved, revocable, scoped credential per device.** What it does not give: any
statement about a key. The access token authenticates a *client*, not a *keypair*.

### 1.2 Device to registry (the join)  **PROPOSAL**

`POST /v1/devices` with `{public_key, label, platform}`, authorised by the device-grant access token and scope
`webfold:device`. The registry row stores the account, a server-minted device id, the public key, creation time, last
seen, and `revoked_at`. Properties required of it (each is a test in section 5.2):

- **Proof of possession.** The request carries a signature over `(account, requested label, nonce, timestamp)` made
  with the new key, so a client cannot register a key it does not hold. This mirrors `relayfold-control`'s signed
  request scheme (`x-relayfold-key/-timestamp/-nonce/-signature`, Ed25519 over method, path, body hash, timestamp,
  nonce; replay window keyed by `(key, nonce)`), which is already tested end to end. Reuse the scheme; do not write a
  second one.
- **One key, one device.** A second register of the same key under another account is refused (relayfold-control:
  "first register wins").
- **One key per device grant; re-keying needs a fresh browser approval.** Otherwise a stolen access or refresh token
  could register the attacker's own key and be a full member. The registry binds the first registered key to the
  grant that registered it; a second `POST /v1/devices` on the same grant is refused unless it carries a new device
  code approval. (Test 13 in 5.2.)
- **Revoke is a column, not a delete.** Revoking the device grant's refresh token and setting `revoked_at` must be
  one operation, so the two cannot disagree.
- **Storage is iotaDB.** The registry lives in iotaDB like the rest of the platform state (`deployment.md`: `main.rs`
  refuses to start without `IOTADB_RESP_ADDR`/`IOTADB_HTTP_ADDR`, "no in-memory fallback").

### 1.3 Device key, and why it is not a "dialkey" in the current sense

`transport/src/dialkey.rs:1-5` defines a dialkey as "a shared secret that deterministically derives an Ed25519
identity": the seed is `SHA-256(dialkey ‖ ":pkarr")` (`secret_seed_do_not_expose`, :48-56). That shape fits a
service whose operator configures one string on a fleet. For a device it is the wrong default: anyone who learns the
string *is* the device, and the string is what a user is tempted to paste. `peer_id()` returns the **public** key
since transport 0.2.0 (a bug before that returned the secret seed, `CHANGELOG.md`; relayfold-control's README records
the same break at commit 30fdaf7), which is exactly the failure this shape invites.

**Decision:** a device's "dialkey" is a 256-bit random value generated on the device, kept in the OS keystore or a 0600
file, never transmitted, never typed. It goes through the existing derivation unchanged, so published bytes stay
compatible, and only `native_keypair(dialkey).public_key()` is ever sent anywhere.

**One transport change is needed, and I checked why.** `dialkey::publish(client, dialkey, ip, services)` and
`dialkey::resolve(client, dialkey, service)` (`dialkey.rs:472-490`) both take the dialkey *string*. Publishing is
fine (only the device holds it). **Resolving is not:** device B holds only A's public key, and `resolve` would need A's
secret, which would let B impersonate A. The lower layer already resolves by public key,
`RelayClient::resolve_most_recent(&PublicKey)` (`pkarr.rs:421`, returns a verified `SignedPacket`), and meshd's DNS is
keyed by public key. What is missing is a small additive `dialkey::resolve_by_public_key(client, &PublicKey, service)`
that parses the verified packet into a `DialkeyService`. That is Stage 1 step 0, with its own test (a record signed by a
different key is discarded). **B learns A's public key from the registry's authenticated device list for the account**
(id, label, public key), never from a typed string.

### 1.4 Mesh membership: what each box is for

- **meshd** (`src/bin/meshd.rs`): a pkarr relay (`PUT`/`GET /<z32-key>`, `GET /health`, default `:6881`) and an
  authoritative DNS zone `mesh.internal` (`:5353`). It stores a record only if the signature verifies against the key
  in the URL, refuses non-increasing sequence numbers (409), bounds body size, key count (`MESHD_MAX_KEYS` default
  100000) and optionally record age (`MESHD_MAX_AGE_SECS`, **unset by default**), and can restrict publishers to an
  allowlist file (`MESHD_ALLOW_KEYS_FILE`, read at start, `meshd.rs:57`). Records persist and are re-verified on load.
  The crate says what it does not do: "`meshd` does discovery only — it does not forward traffic between peers."
- **relayfold:** the data plane of a reverse proxy: load balancing, health, a signed fleet control plane
  (`relayfold-control`), a crash-isolated agent protocol (`relayfold-agents`), config converters and a Helm chart.
  Its control plane is the pattern to copy for membership (closed allowlist, refusals logged durably, signed config
  per target, log compaction with snapshot verified against the tail).
- **servelet:** the HTTP server that relayfold-control and the saas surfaces sit on; `servelet-authed` makes an
  unauthenticated route impossible to register. The saas-api device routes must use it.
- **Edge (`tas-edge`, `edge-lb`, `ConnectorPool`):** a connector **dials out** to the edge over the authenticated
  native channel and the edge forwards inbound flows to it (`edge.rs:1-20`, `edge_proxy.rs:221-330`). That is the
  shipped answer to NAT: no hole punching, relay first.

### 1.5 Enrolling a device that ran `webfold auth login`  **PROPOSAL**

1. `webfold device enroll` (a subcommand next to `auth login`): generate the key, call `POST /v1/devices` (1.2).
2. The registry mints a **capability token**: an AIM-style ES256 JWT, `sub = spiffe://webfold.ai/device/<id>`, `act`
   naming the human account, `aud = webfold-mesh`, a `scope` list, `exp` ≤ 300 s (AIM's default, per its README),
   and a **confirmation claim binding it to the device public key** (RFC 7800 `cnf`). A stolen token is useless
   without the key; a stolen key is useless after the registry stops minting.
3. The device renews by calling the registry with a fresh signature. Renewal is the revocation check.
4. The reconciler (below) keeps meshd's publish allowlist and the edge's connector grants equal to the registry's
   non-revoked set.
5. The device publishes its own pkarr record (signed by its key) under service names the platform defines (for
   example `_wf-search._tcp`). **From Stage 2** it carries only a relay address (the edge label derived from the key,
   `label_for_dialkey`, `edge.rs`), not the device's own address, unless the user opts in to direct paths. **In
   Stage 1 there is no edge,** so the record carries the device's LAN or loopback address and the slice is LAN-only.

**Reconciler.** `mesh-acl-reconciler` (`crates/mesh-acl-reconciler` in transport) already exists to diff desired
against actual mesh membership. Its provider operations "still return explicit errors" (hosting-edge-lift.md:12), so
the thin slice writes `MESHD_ALLOW_KEYS_FILE`; the real one needs an admin endpoint. **Gap: the allowlist is read at
start**, so a revocation costs a meshd restart until meshd can reload it. That is a small change in `meshd.rs` and
the first thing Stage 1 must do, with a test.

### 1.6 What the platform learns, and what stays local

| Learned by the platform | Stays on the device |
|---|---|
| Account, device id, label, platform string, public key, enrolment and last-seen times | The private key and its seed string |
| That device A resolved device B (meshd's log, if it logs reads; reads are unauthenticated) | Memory content, session transcripts, file contents, search queries when run device to device |
| Edge flow metadata for relayed traffic: peer key, byte counts, times (an SNI passthrough edge does not terminate the inner session) | The session keys (fresh X25519 per connection, `native.rs`) |
| Redacted session metadata the user opts to push (title ≤120, models, token usage), which is what conduit already stores | Unredacted bodies, tool arguments, file paths beyond the redacted cwd |

Two honest leaks: (1) meshd reads are open, so anyone who can reach the relay can enumerate published keys and their
addresses (`README`: "No authentication on reads or on `PUT` beyond the signature and the allowlist"); the relay
must stay on a private interface or be fronted by an authenticated edge. (2) A relayed flow reveals who talks to
whom and how much, to the relay. Both are accepted for the platform-as-relay design and must be stated to users.

### 1.7 NAT traversal and relay fallback

Shipped: relay-first. A device behind NAT dials out to an edge and is reachable through it. **Not built:** hole
punching, a QUIC connection state machine, complete NAT and VPN forwarding ("`quic` is a packet and frame codec",
README; hosting-edge-lift.md:175-180). The design therefore starts relay-only and treats direct paths as an
optimisation to add later, never as a precondition. Direct connection on the same LAN comes for free when a device
chooses to publish its LAN address (opt-in).

### 1.8 NetBird is transitional

Owner direction 2026-11-13 (`webfold-lan-topology.md`): NetBird is not permanent. meshd, transport, relayfold and the
hosting runtime's VPN and load balancer "exist to remove it". Today the identity stack and the edge still reach each
other over NetBird, while LXCs 5465 and 5466 have no NetBird peer (checked 2026-11-22). **Rule for this
plan: no new service takes a NetBird dependency.** The retirement criteria are in Stage 5.

### 1.9 The edge VPN, load balancer and CDN plan

From `webfold-saas-api/docs/deployment.md` and `webfold-lan-topology.md` (labels as in those documents):

- Public today: only `auth.webfold.ai` (Traefik v3 on `webfold-edge`). `api.`, `app.`, `cdn.`,
  `status.`, `trust.` return NXDOMAIN publicly (checked 2026-11-22).
- Planned: `cdn.webfold.ai` is the meshd relay; the path allow-list is "the relay only its key paths; the discovery
  DNS listener is never routed". The documented missing piece for public ingress is **L4 SNI passthrough** in the
  transport/relayfold edge. transport has `sni_route` and `decide_passthrough`, and the README says `edge-lb`
  implements SNI forwarding; whether that closes the gap live is **NOT RE-CHECKED**.
- The edge is a hand-built Traefik host with hardening items still open (as of
  2026-11-08). The mesh must not add a second hand-built edge.
- The LAN-only reality constrains Stage 1: the relay on LXC 5466 is not reachable from a device away from
  the LAN, so **the first slice is LAN and loopback only**, and public reachability is its own stage.

## 2. Four workloads on the mesh

Common to all four: a stream opens only after (a) the dialkey record's signature verifies, (b) the native handshake
authenticates the peer key, (c) the first frame carries a capability token whose `cnf` matches that key, `aud` is the
workload, `scope` covers the operation and `exp` has not passed, and (d) the callee's default-deny grant table
(`bastion::is_allowed`, `bastion.rs:159`) allows it. Failure of any step closes the stream with no detail beyond a
stable code.

### 2.1 AI memory: sync and replication

| | |
|---|---|
| Today | Retrieval: `iotadb::memory::context_pack` (anchored, budgeted, lossless-first; `iotadb#73`, MERGED, NOT DEPLOYED). Merge primitive: `iotadb::ontology::conflicts::resolve_by_max` over a `LinearOrder`, already used for conduit's versioned agent registry (`a2a.rs` module doc). Durable shape: append-only CRC-framed `iotadb-log` with torn-tail recovery (`conduit` stage 0). At-rest secrets: `iotadb` `auth/kleis/src/seal.rs`. Set-difference sync: `transport::sync` and `syncfold` (authenticated dd protocol v2, merged in transport #11, #14). The `memoryfold` tool surface exists in sessions; its source I did not find. |
| Data flow  **PROPOSAL** | Each device keeps a local append-only memory log. Peers exchange **log suffixes by offset** over the mesh using the set-difference protocol that already exists, rather than a new replication protocol. The platform replica is just another peer, holding ciphertext. |
| Trust boundary | Device-to-device: same account only, scope `memory:sync`. Device-to-platform: only if the user turns on platform memory; then the platform stores ciphertext sealed under a key the platform does not hold, and **server-side recall is off** (it would require plaintext). The owner must choose between server recall and end-to-end privacy (section 6, decision 3). |
| Protocol | Native stream; request `(domain, from_offset)`; response entries framed as in the log. Writes are signed by the author device so any peer can verify provenance. |
| Conflict and merge | Records are events, not rows. Per key, last-writer by a hybrid logical clock with device id as tiebreak (a `LinearOrder`, so `resolve_by_max` applies). `forget` is a tombstone event. A tombstone must also **rotate the per-record key** (crypto-erase) so a lagging replica cannot resurrect content after it syncs. |
| Privacy | Encrypted at rest with a per-device key and per-record data keys; opt-in per device **and** per memory domain; retention is a per-domain setting, default 90 days for session-derived memory and none for explicitly saved facts (a PROPOSAL default for the owner to change). The `seal.rs` construction is a SHA-256 hash-CTR keystream with an HMAC tag, built "from standard constructions", not a standard AEAD; **for bulk memory prefer the ChaCha20-Poly1305 already used by `native.rs`** and put `seal.rs` under independent review before it protects user content. |
| Failure | Partition: both sides keep writing and converge on reconnect. Clock skew: HLC absorbs it. A device offline longer than retention: it receives tombstones first and must drop affected records. Log corruption: torn tail recovers, a bad record is refused, never served. A peer that sends an invalid signature is dropped and logged. |

### 2.2 Distributed mesh agent systems

| | |
|---|---|
| Today | `conduit::a2a`: A2A v1.0 over JSON-RPC and SSE (`message/send`, `message/stream`, `tasks/get`, `tasks/cancel`), AgentCard registry at `/.well-known/agent-card.json`, registration auth-gated, registry merged with `resolve_by_max` (`conduit/src/a2a.rs`). `conduit::hcom`: the coordination bus and task queue, with fenced leases (`hcom_lease_claim/heartbeat/done/fail`); **single host** (`$HCOM_LEDGER`, a lake directory). `telos` policy gate (Cedar and ZEN) with digest-chained decision receipts (conduit's description). `relayfold-agents`: a crash-isolated agent protocol over a socket. Per-agent identity: `aim` exists, nothing uses it for agents (Orca item 30). |
| Data flow  **PROPOSAL** | Discovery: an agent publishes an AgentCard; its endpoint is a mesh service record. Dispatch: A2A `message/send` carried over the mesh stream instead of plain HTTP; hcom stays the per-host queue and a thin bridge forwards a lease-bounded task to a remote device's hcom. Results return on the same stream. |
| Trust boundary | The caller device is authenticated by key. The **agent** is authenticated by an AIM token whose `act` chain is `human → device → agent`, so a pull request or tool call can be attributed to one agent, not to the shared `yokoszn` identity. Approvals: a remote action that policy marks "needs approval" produces a pending receipt; the approver device signs it; the callee verifies the signature and the receipt chain before executing. |
| Protocol | A2A JSON-RPC with SSE, framed over a native stream; capability scope `agent:dispatch:<agent id>`. |
| Failure | Lease expiry **fences** a partitioned worker: a holder whose lease expired cannot complete the task (`hcom.rs` module doc). A device that dies mid-task: lease lapses, task re-queues, the first writer after the fence wins. Policy gate unreachable: **deny** (fail closed). Receipt chain broken: refuse and alert. |
| Sandboxing | Remote execution is the highest-risk capability in this document. Rule: a remote task runs in the callee's own worktree-per-task sandbox with the callee's own policy; the caller can request, never grant. Keep `relayfold-agents`' principle that a bad agent process must not take the host down. |

### 2.3 Session search across devices

| | |
|---|---|
| Today | **Local:** `webfold folder-search serve <dir>`: a resident index (BM25 with phrase and proximity boost, optional semantic fusion), one JSON object per line in and out over stdio or a 0600 Unix socket, request line capped at 64 KiB (`folder_ix/serve.rs:1-27`), folder re-walked at most once per `--refresh-ms`. **Records:** conduit sessions service (`sessions_list`, usage, checkpoints, redact-on-write, HTTP routes, OTel-shaped events; #40, #42, #46), fed by `telos-session` importers for pi, Claude Code and opencode (Codex is not in that list: agentvfs's `local_sessions` reads Codex rollout files separately). **Not built:** any cross-device query. |
| Recommendation  **PROPOSAL** | **Federated pushdown for content, central index for redacted metadata only.** The query goes to each of the account's devices over the mesh; each device answers from its own resident index; the platform never holds bodies. The metadata the platform already stores (title ≤120, models, token usage, day, branch) answers "which sessions exist and when" without touching a device. |
| Why not a central content index | It would need every transcript pushed to the platform, so the privacy boundary becomes the platform's security, and the stage-0 design deliberately stores **no transcript bodies** (`agent-source-control.md` section 6). Pushdown costs availability (an offline device is invisible) but not confidentiality. |
| Protocol | The local line protocol, wrapped: request `{q, n, scope}`, response `{hits:[{path, first_line, last_line, score, snippet}], us}`, plus `{device, partial:true}` when a device did not answer within the deadline. The mesh endpoint is a **thin binding** (no policy in it) over the existing socket. |
| Ranking | Per-device BM25 scores are not comparable across indexes with different corpus statistics. Merge with reciprocal rank fusion over per-device top-k, never by raw score. A labelled held-out set (positives and negatives, split by session) and a baseline against a single-device result are required before any threshold or ranking claim (the same discipline as the repo's retrieval rule). |
| Privacy | Query text is visible to the devices queried, not to the platform if the path is device to device. Snippets are redacted **on the device before egress**, fail closed (section 3.5). The caller may only query devices of its own account. Scope `search:sessions:read` is read-only by construction; there is no write verb on this protocol. |
| Failure | Device offline: marked `partial`, never an error. Slow device: deadline then partial. Malformed or oversize request: rejected at the 64 KiB cap. A device returning more than `n` hits or a hit outside its configured root: the caller drops the response and flags the device. |

### 2.4 agentvfs

**What it is.** `webfold-ai/agentvfs` is a virtual filesystem for AI agents that mounts the platform substrate
directly as files (its README calls it unified): a `Workspace` (mount table, longest-prefix resolution, `execute(cmdline)`), a `Resource` trait and a
small shell, so an agent uses `cat`, `grep`, `ls`, pipes and redirects over iotaDB, LoreLake, conduit events, the
caretaker forge, telos policy decisions and receipts, RAM scratch, a sandboxed disk root, and local Claude and Codex
session trees. `agentvfs-cli` has `run`, `info` and `serve` (HTTP `POST /execute`); **`mount` (FUSE), `snapshot` and
`restore` are stubs**, and MCP export is TODO (README). PR #2 (merged) exposed the Claude and Codex session mounts
behind the opt-in `local_sessions` feature (Operately task `implement-agentvfs-mem-422GR7LwSub6bMKwsIf3B`,
`docs/local-session-wiring.md`: explicit roots, no HOME fallback for an empty root, tests use synthetic fixtures
only). PR #6 (public-readiness) is open. No agentvfs work uses `transport` yet except through iotaDB's S3 client.

| | |
|---|---|
| Where it plugs in  **PROPOSAL** | A `MeshResource` mounting `/mesh/<device>/<resource>` read-only. A path resolves the device by dialkey, opens a native stream, and forwards `execute` for an **allowlisted set of read verbs** (`cat`, `ls`, `grep`, `head`, `wc`) to the remote device's own `agentvfs serve`. The remote workspace is whatever that device chose to mount. This turns session search and memory reads into file operations an agent already knows. |
| Trust boundary | Never forward arbitrary command lines: remote `execute` of a shell is remote code execution. Reads only, per-mount scope `vfs:read:<mount>`, and the remote end applies its own redaction. Writes through `/mesh` are out of scope until a policy-gated design exists. |
| Snapshots and checkpoints | agentvfs's `snapshot`/`restore` are stubs. conduit already has a commit-linked **Checkpoint** (`checkpoint.rs`, keyed by the `Session-Id` trailer `telos-hook` stamps). **One home per capability:** do not build a second checkpoint concept. Define an agentvfs snapshot as `(mount table, per-mount log offset or tree digest)` stored as a Checkpoint kind in conduit. |
| worktrunk and grit | `worktrunk` (`wt`) gives a worktree per branch with hooks; conduit proposes wrapping it as a tool and running a telos gate in its hooks. `grit` (function-level claims) is a **proposal only**, "not in telos or peregrine", with no push since 2026-06-14, and its published results are the vendor's own (`agent-source-control.md` section 5). agentvfs sits *above* both: it is the agent's view of files; `wt` is where an agent's edits live; grit would arbitrate two agents on one tree. Do not couple agentvfs to grit before a two-agent evaluation. |
| Failure | A mount whose device is offline returns an I/O error (`ENOTCONN` shape) rather than stale data; a cache, if added, is labelled stale and bounded. |

## 3. Security model

### 3.1 Threat model

| Threat | What an attacker holds | What stops them | Residual |
|---|---|---|---|
| Stolen access token (device grant) | A bearer token | It authenticates a client, not a key: it cannot mint a capability token without a signature from the registered device key, and a grant binds one key, so it cannot enrol the attacker's own key without a fresh browser approval (1.2). Refresh tokens are revocable (live on the issuer). | Until revoked, it can read what its scopes allow on the platform (for example `webfold:device.usage`). Keep scopes minimal. |
| Stolen device private key | The key, no tokens | Capability tokens are minted only for a non-revoked device after a fresh signature; revoke the device and the key is dead within one token lifetime. | Anything the thief can do before revocation, up to ≤300 s of tokens already issued. |
| Stolen disk (key and tokens) | Both | Key in the OS keystore, not a plain file, where available; device revoke. | A plain 0600 file on an unlocked disk is full compromise of that device. |
| Malicious enrolled device | A valid identity | Scopes are least-privilege per workload; the callee's own policy applies; callee-side redaction; rate limits; audit. | An enrolled device may legitimately read what its scope covers. A device can lie about its own results; results are never trusted as instructions. |
| Relay compromise (meshd or edge) | Control of the relay | meshd cannot forge a record (signatures verify at the client against the key asked for, `pkarr_relay.rs` header: "trusted for nothing but availability"). Session content is end-to-end under the native handshake. | **Availability and metadata:** it can drop records, delay, replay an older valid record (the seq rule is enforced at the relay, so a *malicious* relay can serve a stale one), and see who talks to whom. Mitigate with at least two relays and a client-side sequence floor. |
| Replay | Captured traffic | Native frames carry a monotone nonce per direction (replay of an old frame is rejected, `native.rs`); relayfold-control's timestamp skew plus `(key, nonce)` window; tokens carry `exp`, `jti` and `cnf`. | A captured token is replayable only by whoever holds the key. |
| Registry or reconciler compromise | The ability to enrol a key | Audit log (3.4); two-person or owner confirmation for the first device of an account (PROPOSAL). | This is the root of trust. It is the platform's own database. |
| Confused deputy through SSRF | A URL the platform fetches | `net_policy` (IANA registry classification, IPv4-mapped IPv6 canonicalised first) and the 11-target SSRF set in the deployment gate, which also refuses the NetBird CGNAT range. | See 3.6. |

### 3.2 mTLS, Noise-style handshake, or dialkey?

| Hop | Choice | Reason |
|---|---|---|
| Device to platform API | **TLS (public certificate on the edge) plus bearer token**, with the capability token's `cnf` binding it to the device key | Browsers, proxies and standard clients speak it; the platform already terminates it; no private CA to run for this hop. |
| Device to device | **The native handshake** (`native.rs`: Ed25519 static identity, fresh X25519, ChaCha20-Poly1305 per direction, monotone nonce) **plus dialkey identity-before-connect** | Identity is the key, verified before dialling; no CA, no clock-dependent certificates, works on a LAN with no DNS. |
| Not chosen | **mTLS with a webfold CA** for the mesh | A CA adds issuance, expiry and revocation (CRL or OCSP) that the capability-token path already solves more cheaply; `transport` has ACME and CA modules, so this stays available if interop with non-webfold clients is ever required. |

The native handshake is **not IETF TLS and not Noise**; the module says so ("not IETF TLS 1.3 wire format"). It is
custom, built on `hashtrinity-crypto`, and **has not had an independent review**. Two honest caveats from the module:

> `raw_halves()` ... returns the **plaintext** TCP halves ... Only the `open_bi`/`accept_bi` framed-stream path is
> encrypted today.

So: **no workload in this document may use `raw_halves()`**, and a test must fail if one does. Before the mesh carries
user memory, the handshake needs either an external review or a move to a standard construction (a Noise XX
implementation, or rustls with raw public keys).

### 3.3 Revocation propagation time

The bound for a *new* stream is the **minimum of every cache that can still say yes**. That is a minimum only because the checks are conjunctive: each one must pass, so the first to expire ends access. It bounds new streams only; **an already-open stream would outlive it**, so every stream carries a maximum lifetime equal to the token lifetime and re-authorises with a fresh token (test 14):

| Cache | Today | Bound |
|---|---|---|
| Capability token | none (PROPOSAL: ≤300 s) | 300 s |
| `bastion` grant | in-memory, optional TTL (`bastion.rs:128`) | its TTL; **set one** |
| meshd publish allowlist | read at start | until restart (**gap**) |
| meshd record | `MESHD_MAX_AGE_SECS` unset by default, records "kept until replaced" | unbounded unless set; **set it to a multiple of the republish interval** |
| DNS answer | record TTL 300 (`dialkey.rs:38`) | 300 s |
| Edge connector | no expiry stated | **gap**: evict on revoke (`ConnectorPool::evict`, `edge_proxy.rs:260`) |

**Target:** at most 5 minutes for any online peer (decision 2); the ≤ 30 second gossip path is deferred to Stage 3. Platform API calls are immediate (registry `revoked` flag per request).
Stage 3 gossip design (deferred): `gossip.rs` provides epidemic broadcast with a seen-set; the revocation message is signed by the platform key and carries the revoked key and a timestamp; offline peers see it on reconnect, before other traffic. None of these bounds is measured.

### 3.4 Audit log

Orca item 34 records the gap: the platform audit log is "append-only only by API shape", `webfold-saas-api`
`src/audit.rs`, unsigned, in the same store as the data, no hash chain, no retention. The primitive
exists: iotaDB `auth/kleis/src/anchor.rs` is a hash-chained security history with an external head anchor that detects
a restore. **Requirement for this design:** device enrol, renew, revoke, scope change and every cross-device
operation emit an audit entry that is chained, signed, mirrored out of band to a sink the agent cannot reach, with
explicit retention. relayfold-control already records refusals durably (`EnrollmentRejected`, last 256 kept) and does
not log unauthenticated requests, so the trail cannot be filled by strangers; keep that property.

### 3.5 Rate limits and egress

- **Rate limits.** meshd already bounds connections (256), request time (10 s), header bytes (8 KiB), body size and key
  count (`pkarr_relay.rs`). Add per-device limits at the registry (token mints per hour), at the edge (flows per
  device) and at each workload (queries per minute, bytes per stream). Keys already carry a `rate_limit` field
  (item 34 text); use the same field.
- **Redaction fails closed on egress.** conduit #41 is titled "redaction fails closed; token families covered and
  tested" and merged (#46). Its predecessor finding, in `agent-source-control.md` section 2, was that
  `contains_sensitive` read an engine error as "nothing found". **I did not re-verify the egress path after #41**; the
  slice below includes a test that a seeded secret never appears in a search response and that an engine error
  withholds the snippet.
- **Per-workload scope**, not a global "on the mesh" permission.

### 3.6 SSRF and exfiltration controls

The mesh must **not** loosen the platform's fetch policy. `src/net_policy.rs` (webfold) classifies by the IANA
registries and canonicalises IPv4-mapped IPv6 first; the deployment gate refuses loopback, RFC 1918, link-local
metadata, hex and decimal forms, `127.0.0.1.nip.io` and the NetBird CGNAT range. Mesh addresses are therefore reached by a
**separate dialer keyed by dialkey, never by URL**, so no user-supplied URL can name a mesh peer and no mesh range is
exempted from `net_policy`. Exfiltration: callee-side redaction, per-scope read-only verbs, response size caps, and
no workload that fetches a URL on a peer's behalf.

## 4. Testing and QA hooks

The principle is the one the repository already follows: every claim is tested hermetically on the build box (`box-run`,
one package with `-p`), and a negative control proves the test can fail.

| Piece | Hermetic check that exists | Check to add |
|---|---|---|
| meshd store rules (signature, seq, bounds, allowlist, persistence) | `transport` `tests/mesh_relay.rs`, `tests/meshd_bin.rs` | allowlist hot reload; `MAX_AGE` expiry with an injected clock (the store is clock-injected, `unix_now`) |
| Crypto and wire | `tests/crypto_golden.rs`; dialkey and pkarr byte-compatibility with the real `pkarr` crate | handshake replay and truncation cases; "no `raw_halves()` use" lint |
| Fleet control plane | relayfold-control's end-to-end suite and `conformance.rs` | device-registry equivalents (1.2) |
| Edge | `verification/edge-lift-negative-controls.py` (five negative controls recorded) | relay-fallback path under loss |
| Search | `webfold` `tests/folder_search_serve.rs` | mesh-wrapped round trip (the slice) |
| Redaction | `conduit` `redact/tests/` | egress secret-never-present test |
| Faults | `webfold` `bench/tests/harness/net-chaos` (faultbox toxics: latency, `reset_peer`, timeout; 28 checks) | the same toxics against meshd and the relay; kill meshd mid-publish; partition two devices |

**Honest note on the "QA program being built in parallel".** I could not find a mesh QA crate on any remote. If
`webfold-qa` is meant to host it, its current scope is renderer visual regression; extending it to fault injection
needs a decision on whether that belongs there or in `bench/tests/harness`.

**SLOs.** None for the mesh is written down that I found. Proposed, to be measured before they are promised (all
**PROPOSAL**): record resolve p95 < 200 ms on LAN and < 1 s via relay; enrolment to first resolvable < 10 s;
revocation propagation as in 3.3; search fan-out p95 < 2 s with `partial` flagged after the deadline; meshd
availability 99.9 % measured by an authenticated health probe. A status monitor must probe something that works
without cookies (Hydra discovery is the documented example) so it does not report a false outage.

## 5. Staged plan

### 5.1 Principles

One home per capability. Thin bindings: policy lives in Rust (registry, token mint, `transport`), the wrappers hold
none. Every stage is deliverable on its own and leaves the system working with the previous stage off.

### 5.2 Stage 1: the thinnest verifiable slice (LAN and loopback only)

**Statement.** A device enrols its key at registration; the platform publishes it through meshd; a second device
resolves it and performs an authenticated session-search round trip.

Steps:

0. **`dialkey::resolve_by_public_key`** in `transport` (additive, see 1.3), merged and pinned by rev before anything else in this stage.

1. **Registry stub with the real contract.** Device rows and the signed-registration check in `webfold-saas-api` (this
   is the in-progress work; align its shape with 1.2 before it merges). Capability-token mint behind the same
   interface, using `aim` as a library or its HTTP surface (`/agents/{id}/tokens`, `/.well-known/jwks.json`).
2. **meshd reload.** Make the publish allowlist reloadable; add the reconciler step that writes it from the registry's
   non-revoked set.
3. **Search endpoint.** A thin binding that accepts a native stream, checks the capability token (`aud`
   `webfold-search`, scope `search:sessions:read`, `cnf` equals the peer key), forwards the request line to the local
   `folder-search serve` socket, redacts snippets, and returns the response.
4. **Client.** `webfold device enroll` and `webfold search --device <label> <query>`: resolve by dialkey, handshake, send
   token, query.

**Acceptance tests (all hermetic, in-process, loopback; meshd started as `tests/meshd_bin.rs` does):**

| # | Test | Expected |
|---|---|---|
| 1 | Device A registers with a valid proof of possession | row created; token minted |
| 2 | Register with a key the client does not hold | refused |
| 3 | A publishes its record (LAN or loopback address); B resolves by A's public key from the registry list | B gets A's address; signature verified; a record signed by another key is discarded |
| 4 | Unenrolled device C publishes | refused (allowlist), refusal audit-logged |
| 5 | Tampered record body or wrong key in URL | rejected by store and by client |
| 6 | Round trip: B queries A for a planted phrase | expected passage returned; `partial` false |
| 7 | Replay of A's first frame by another connection | refused |
| 8 | Token with wrong `aud`, wrong scope, wrong `cnf`, expired | each refused with the stable code |
| 9 | Revoke A (registry), advance the injected clock past one token lifetime | B's query refused; renewal refused |
| 10 | A's session file contains a seeded secret and an email | neither appears in the response; an injected redaction error withholds the snippet |
| 11 | Network fault between B and A (loss, reset, stall) | B reports `partial` or a clean error within the deadline; no hang |
| 12 | Negative control: disable the `cnf` check | test 8 goes red |
| 13 | Re-register a second key on the same device grant without a new approval | refused |
| 14 | A stream held open past the token lifetime | closed at expiry or re-authorised by a fresh token; a revoked device's open stream is closed within the bound in 3.3 |
| 15 | Platform API request from a device whose `revoked` flag was just set (token still unexpired) | refused on that request |
| 16 | First-device enrolment without the second factor, on an account that has one | refused |

**Done means** (per the repo's rule: wired live and verified, not compiled): tests 1-12 green on the build box at a
named commit, **and** one run of the same round trip across two real machines on the LAN against the live meshd on
LXC 5466 (this changes a production guest, so it needs the owner's go first), with the transcript recorded. Out of scope for Stage 1: public reachability, memory, agents, vfs.

### 5.3 Later stages

| Stage | Adds | Gate before it starts |
|---|---|---|
| 2 Reachability and MCP export | agentvfs MCP export; Public edge for the relay (`cdn.webfold.ai`, key paths only), L4 SNI passthrough proven live, relay fallback for devices behind NAT, second meshd | Owner approves the DNS records (documented but not created); the passthrough gap measured, not assumed. |
| 3 Revocation gossip and agentvfs read mounts | signed revocation gossip (<= 30 s online); `MeshResource` with the read-verb allowlist; snapshot defined as a conduit Checkpoint kind | Stage 1 green; the Stage 2 MCP export. |
| 4 Memory replication | Log-suffix sync over the mesh; per-record keys; tombstone with crypto-erase | Handshake review or standard construction (3.2); decision 3 (end-to-end default). |
| 5 Agent dispatch | A2A over the mesh; hcom bridge; per-agent AIM identity; remote approvals | Orca item 30 delivered on a real PR; telos receipt verification across devices. |
| 6 NetBird retirement | Identity stack and edge move off NetBird | Stage 2 live for two weeks with SLOs met; rollback tested. |

### 5.4 Risks

1. **The registry is the root of trust** and is not built. Mitigation: ship Stage 1 against a contract, not a stub that
   differs.
2. **Custom handshake, no independent review.** Gate Stage 4 on it.
3. **meshd reads are unauthenticated and the allowlist needs a restart.** Fix in Stage 1; keep the relay private until
   Stage 2.
4. **Relay-only NAT** costs bandwidth and adds a trusted-for-availability hop; direct paths are not built.
5. **Per-device BM25 scores do not merge.** Use rank fusion and measure.
6. **The one shared git identity** means two agents can build the same thing and PR authorship says nothing. Item 30
   and AIM are the fix; until then every PR body names the terminal handle and the task id, as this one does.
7. **`webfold-webgui#63`**: now merged (6, item 9); the remaining risk is the unmerged registry branch.

## 6. Decisions (made under the owner mandate; the owner may override any of them)

Each was decided by the coordinator under the standing "decide and proceed with best practice" mandate. The reason is
given so an override can address it. The original open questions are replaced by these.

1. **Key custody: OS keystore where present; a 0600 file only as an explicit, labelled fallback, and the registry
   records which.** `POST /v1/devices` carries `key_storage: keystore | file`. Reason: a keystore resists disk theft
   and a file does not; forcing keystore-only would exclude headless servers and CI runners that are legitimate
   devices. Recording it lets policy treat `file` devices as lower trust (shorter capability lifetime, narrower
   scopes) and lets an owner see them.
2. **Revocation: at most 5 minutes for mesh capabilities, immediate for platform API calls.** Mesh capability tokens
   live at most 300 s (3.3) and re-authorise per stream lifetime. Platform API requests check the registry's
   `revoked` flag on every request, so a revoked device is refused at once. The signed revocation gossip path is
   **deferred to Stage 3**. Reason: the short token already bounds mesh exposure with no new moving part, and the
   per-request flag closes the high-value surface (the platform) without waiting for gossip.
3. **Memory: end-to-end by default; the platform stores ciphertext.** Server-side recall exists only as an explicit,
   per-domain opt-in with its own consent screen and its own retention setting, off otherwise. Reason: the two are
   different products and the safe one must be the default; an opt-in per domain keeps the privacy claim true for
   everything the user did not choose.
4. **First device: browser approval on the device grant, plus the account's second factor or passkey when one is
   enrolled, and a prompt to enrol one if none is. No silent enrolment.** Kratos WebAuthn is enabled
   (`webfold-lan-topology.md`). Reason: the first device is the root of the account's mesh; a stolen password alone
   must not be enough to add a key.
5. **agentvfs: keep it a library plus `serve`; invest in the MCP export in Stage 2; FUSE stays a stub until a
   consumer needs it.** Reason: MCP export is the natural conduit integration and serves every MCP client, including
   the mesh read mounts; FUSE has no consumer today and is the costly, platform-specific piece.
6. **QA home: `webfold-qa` (the `webfold-saas-api` binary, PR #124) orchestrates; mesh fault injection reuses
   `webfold`'s `bench/tests/harness/net-chaos` (faultbox toxics) and does not copy it; `webfold` `src/crates/webfold-qa` stays
   renderer QA.** One home per capability. The hook (section 4): `webfold-qa` invokes the net-chaos lane with a
   scenario file naming the target (meshd, relay, edge) and the toxic, and records its exit status and check count as
   a run result. I did not read PR #124; the orchestrating role is as decided, not verified against its code.
7. **Session search default: pushdown only** (unchanged recommendation, now the decision). Reason: no central
   content index means the platform never holds transcript bodies.
8. **Token format: the device client `webfold-cli` gets per-client JWT access tokens of at most 15 minutes,
   verified offline against the JWKS by the existing `OryVerifier`, plus the registry's `revoked` flag checked on
   every request. Not introspection** (Hydra's public port has none). Every other client stays opaque. **This
   supersedes the "opaque" assumption in section 0.3 for `webfold-cli` only**; that section describes the
   configuration as I read it at PR #63's head, before this change. Reason: offline verification keeps the API off
   the identity host's critical path, and the per-request registry flag restores the immediate revocation that a JWT
   alone lacks.
9. **Delivery state.** `webfold-webgui#63` is **merged** (webgui `main` f669b35f), so the device grant is delivered
   on the default branch as well as live. The `webfold auth` login client (subcommands `login`, `logout`, `whoami`, `status`) lives in `webfold-ai/webfold` as the crate `webfold-auth`. The
   device registry and ingest live in `webfold-saas-api`, branch `yokoszn/device-registry` (Orca item 43). I did not
   re-read these three after the decision; sections 0.2 and 0.3 reflect what I could read when the document was
   written, and where they say "open" or "local only" this item governs.

### 6.1 Non-goal: `transport/src/control.rs` and `iroh`

`transport/src/control.rs` (the overlay control plane) is gated behind the `bind-overlay` feature and imports `iroh`,
which the crate's own `Cargo.toml` says is unreachable. It is **not part of the shipped mesh and this plan does not
revive it**. Membership control belongs to the device registry and the `relayfold-control` pattern instead.

### 6.2 What changed in the staged plan

- Stage 1 gains test 15: a revoked device is refused on the very next platform API request (the `revoked` flag),
  independent of token lifetime; and test 16: a first-device enrolment without the second factor is refused when the
  account has one.
- `key_storage` joins the registry row (1.2) and the audit entry.
- Revocation gossip moves from "target ≤ 30 s" to **Stage 3**; until then the mesh bound is 5 minutes (3.3).
- Stage 2 adds the agentvfs MCP export; Stage 3 is renamed "revocation gossip and agentvfs mounts".
- Mesh fault-injection scenarios (section 4) run through `webfold-qa` calling net-chaos, not a new harness.

## 7. Source index

`webfold-ai/transport` (`README.md`, `src/dialkey.rs`, `src/pkarr_relay.rs`, `src/native.rs`, `src/bastion.rs`,
`src/edge.rs`, `src/edge_proxy.rs`, `src/control.rs`, `src/bin/meshd.rs`, `docs/hosting-edge-lift.md`);
`webfold-ai/relayfold` (`README.md`, `relayfold-control/README.md`); `webfold-ai/servelet` (`README.md`);
`webfold-ai/aim` (`README.md`); `webfold-ai/conduit` (`src/a2a.rs`, `src/hcom.rs`, `src/sessions/`,
`docs/architecture/agent-source-control.md`, PRs #40, #41, #42, #46); `webfold-ai/iotadb` (PR #73,
`auth/kleis/src/anchor.rs`, `auth/kleis/src/seal.rs`, `src/ontology/conflicts.rs`); `webfold-ai/agentvfs`
(`README.md`, `docs/local-session-wiring.md`, PRs #2, #4, #6); `webfold-ai/webfold` (`src/folder_ix/serve.rs`,
`src/crates/webfold-qa`, `bench/tests/harness/net-chaos`, `docs/EVENT-PLANE-UPSTREAM-REVIEW.md`);
`webfold-ai/webfold-webgui` (PR #63); `webfold-ai/webfold-saas-api` (`docs/deployment.md`);
`webfold-ai/webfold-documentation-saas` (`docs/sre/webfold-lan-topology.md`); Orca items 30 and 34.

