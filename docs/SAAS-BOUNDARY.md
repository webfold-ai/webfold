# The self-host / SaaS boundary

## Current release boundary checkpoint

Operately `edition-split-provider-3CXBtJ5JsiP8iAL8Abc4I`, Orca item101.
The original decision below is retained as a **historical design**, not a current
build/runtime certificate. Current source facts and unrun gates are in
[PUBLIC-SOURCE-RELEASE.md](PUBLIC-SOURCE-RELEASE.md); the runnable configuration is
[SELF-HOSTING.md](SELF-HOSTING.md).

- `webfold-api` in **this repo**, not `webfold-saas-api`, is the standalone search/crawl
  HTTP surface (`src/bin/webfold_api.rs`). It uses operator-configured iotaDB endpoints,
  a local API bearer and optional local store key file. No hosted entitlement is required.
- Platform device login/sync/push is **default-off**, enabled by `platform-auth`.
  `secrets` retains local Kleis support without implicitly enabling platform login.
  Explicit opt-in preserves the existing auth crate API and its sealed token backend.
- Generic authentication, ACLs, scoped indexes, audit tenant identifiers and BYO providers
  are reusable mechanisms, not private SaaS merely because they name a tenant or key.
- A no-SaaS runtime is **not** credential-free source resolution. iotaDB is still
  private at inspection; Cargo resolves optional Git sources too. The candidate Nix pipeline
  uses public caretaker and derives Git inputs from Cargo.lock; that source change is
  not yet evaluated or built (see [NIX.md](NIX.md)).
- The boundary test now inspects resolved all-feature/all-target **package** names;
  a local binary named `webfold-api` is not a forbidden control-plane dependency.
  New real-CLI/root-graph tests live in `tests/platform_auth_boundary.rs`.
  Rust tests are written but **unrun** under the source-only lease.
- Event/audit wire primitives remain reusable in `computer-audit`, which moved with the other computer-use crates to
  `webfold-saas-api` (`crates/computer/computer-audit`) on 2026-12-07 (Orca item 267): the control plane now holds the
  one Standard Webhooks implementation itself, so the `webfold::events` re-export (§6.1, §9 step 1) is superseded. The proposed re-export,
  watch webhook sink and service inbox below are not certified as shipped by this work.
  Hosted API no-billing builds and routes need their own owners' acceptance.

---

Historical status: **decision, 2026-11-17.** Operately task
`webfold-saas-split-self-DQW2lqiXYrSj5zkFsja4hV` (Webfold space, project *webfold-gui and
webfold-api*).

Enforced by `tests/saas_boundary.rs` in this repository's own gate. The written rule and
the machine check are the same decision; if they drift, the test is what fails.

---

## 0. The decision in one paragraph

`webfold` is the product and it stays **self-hostable**: no mandatory platform tenancy,
no hosted billing, no portal, no required SaaS account, no runtime dependency on Tasmanian Cloud. The SaaS is a *deployment*
of the product — a console, a control plane that prices and meters, and a tenant
resolver — and the dependency runs **one way**: control plane → engine.

The event plane (webhooks out, an inbox in) is **not** a Tasmanian Cloud export, **not**
a new project, and **not** a Hookdeck import. This repository already contains its
hard half, under a name nobody connected: `computer-audit` (here until item 267, now `webfold-saas-api` `crates/computer/`) implements the
Standard Webhooks wire contract, a scheme-strict outbound HTTP transport, a
tenant-scoped tamper-evident anchor chain and a signed batch receiver. Tasmanian Cloud
contains a second, heavier implementation of the same ideas. **One of them is copied;
the other is not.** The upstream list — every repository in the `hookdeck` organisation,
what we take from it, and what we rewrite in Rust — is
`docs/EVENT-PLANE-UPSTREAM-REVIEW.md`.

---

## 1. The shape

| Repository | Role | Self-hoster gets it? |
|---|---|---|
| `webfold-ai/webfold` (this repo) | The engine: fetch, extract, crawl, index, workflow, headless/CDP, MCP, CLI. The destination policy (`src/net_policy.rs`). (The event wire contract and audit chain, `computer-audit`, moved to `webfold-saas-api` `crates/computer/` in item 267.) | Yes — the whole thing |
| `webfold-ai/webfold-saas-api` | The HTTP API **and** the billing plane. Tenancy (the API key's tenant), Stripe, OpenMeter, entitlements, usage events, the GUI's session. | Yes, in the no-billing build (§2) |
| `webfold-ai/webfold-gui` (currently `webfold-webgui`) | The SaaS console. Marketing pages, operator screens, account screens. | **No** — the console is the SaaS |

Two things follow that are worth stating plainly:

* **The GUI is not part of the self-host product.** It is the console of the SaaS. A
  self-hoster gets the API, the SDKs, the MCP server and the CLI — the same surfaces
  the console itself uses.
* **`saas-api` is the self-host API too**, in its no-billing build. That is why the
  repository name is a problem: `webfold-saas-api` tells a self-hoster "this is the
  SaaS part" when it is in fact *the* API. The rename is already on the board
  (*webfold-gui and webfold-api: rename, definition of done and launch readiness*,
  milestone GA-M2) — this document does not re-decide it, it only records that the
  rename is load-bearing for the self-host story.

### 1.1 The one-way edge

```
        control plane  ──depends on──▶  engine
        (saas-api)                        (webfold)
        tenancy, billing,                 fetch, extract, crawl,
        portal, meters                    policy, events wire
```

`saas-api` already depends on this repository (`webfold = { git = "webfold-ai/webfold" }`).
The reverse edge is forbidden and is asserted: `the_engine_does_not_depend_on_the_control_plane`.

---

## 2. What "fully self-hostable" means, precisely

Three surfaces, all in this repository, all buildable with `cargo build --release`:

| Surface | Binary | What it is |
|---|---|---|
| CLI | `webfold` | The whole engine as a command-line tool. No configuration, no account, no network beyond the fetches you ask for. |
| MCP | `webfold-mcp` | The same engine over MCP (stdio). The way an agent drives a self-hosted webfold. |
| HTTP | `saas-api` (no-billing build) | The same routes the console uses, with the tenant collapsed to one implicit tenant and the billing plane compiled out. |

The fourth surface — **the customer-facing webhook endpoint and its inbox** — is what
this task is about, and it is where the Tasmanian Cloud material comes in.

### 2.1 The no-billing build

The billing plane is already environment-gated in `saas-api`: `OPENMETER_URL`,
`OPENMETER_API_KEY`, `STRIPE_API_KEY`, `STRIPE_PRICE_IDS`. With none of them set, the
API runs and serves; `GET /health` reports `billing: false`. That is already a
single-tenant build.

What is **not** yet done, and is named here so it is not rediscovered:

* the *feature* boundary does not exist yet — the billing code is compiled in and
  disabled at runtime. A no-billing build should not carry the billing code at all;
* the API key is the tenant, and the "tenant" of a self-hosted install is still
  `default`. A self-host build should mint its own key and never ask for one;
* `docs/openapi.yaml` is the one description. It must describe both builds, or the
  two drift.

---

## 3. The event plane: what this repository already has

This is the finding that changes the plan. In `computer-audit` (this repo at the time; since item 267 `webfold-saas-api` `crates/computer/computer-audit`, where the paths below now live,
`publish = false`, dependencies: `sha2`, `hmac`, `ed25519-dalek`, `rustls` — no HTTP
framework, no database, no `reqwest`):

| Primitive | Where | What it is |
|---|---|---|
| Standard Webhooks signing | `crates/computer/computer-audit/src/http.rs` | `webhook-id`, `webhook-timestamp`, `webhook-signature: v1,<base64 HMAC-SHA256 of "{id}.{ts}.{body}">` — the same wire contract Tasmanian Cloud's `svix-wire` implements. |
| Scheme-strict outbound HTTP | `crates/computer/computer-audit/src/tls.rs`, `http.rs` | `PlainHttp` for `http://` (loopback/mesh only), `TlsHttp` for `https://` (rustls, private CA, optional SPKI pin). An `https://` URL is *refused* by the plain client rather than quietly downgraded, and `http://` is refused by the TLS client. |
| Tenant-scoped tamper-evident chain | `crates/computer/computer-audit/src/anchor.rs` | `(tenant, last_row_id, last_row_hash)`, series rules, sealing, verification. |
| Signed batch receiver | `crates/computer/computer-audit/src/receiver.rs` | The inbound side: authenticate first (bearer **and** signature), body not parsed before it passes, idempotent by sequence number, `409` on two histories, `425` when the sender is ahead, tenant fixed by the first batch. |
| Backoff with jitter | `crates/computer/computer-audit/src/replicator.rs` | `backoff_for(failures, interval, max)`, doubling up to a cap, jittered inside `[b/2, b]`. |

And in the engine root:

| Primitive | Where | What it is |
|---|---|---|
| The one destination policy | `src/net_policy.rs` | `DestinationClass` with an exhaustive refusal set: loopback, RFC 1918, CGNAT, link-local, benchmark, documentation, multicast, reserved, and — importantly — **IPv4-mapped IPv6**, which is canonicalised to what it carries before classification. |
| A producer that wants a webhook | `src/watch.rs` | `ChangeWatch`: re-fetch a URL, diff against the last `Record`, classify the change (`PriceChange`, `ContentChanged`, `Unavailable`, `FirstSeen`). Its notify sink is currently a structured log line, and the file says so: *"extensible to ntfy/Discord webhook later"*. |

So the engine already has (a) the wire contract, (b) the transport, (c) the policy, and
(d) a producer that wants to emit. It does not have the **multi-tenant service half**:
a destination registry, a retry ladder, an attempt log, a per-tenant policy, and a
place to read what came in.

---

## 4. What to copy from Tasmanian Cloud — and what not to

Tasmanian Cloud's `hosting-runtime` holds a second implementation of this plane. The
source of truth for the decision is its own documentation
(`docs/tas-events.md`, `docs/email-actions-design.md`,
`crates/notification-service/README.md`).

### 4.1 Copy — four things, and only four

| From | What | Why it is worth copying |
|---|---|---|
| `webhook-delivery` | **The retry ladder.** Svix cadence: immediate, 5 s, 5 min, 30 min, 2 h, 5 h, 10 h, 10 h. | A measured schedule, not code. Copying a table costs nothing and gets the behaviour right. The current `computer-audit` backoff doubles from an interval to a cap; the customer-facing ladder should be the Svix one. **Note:** MCP Events (SEP-3415) asks for 3–5 attempts over 10–15 minutes, so the two ladders are not the same ladder — see the upstream review. |
| **MCP Events (SEP-3415)** | **The AI-inbox protocol**: the subscription model, the envelope, the client-supplied secret, the cursor watermark, the TTL grant and the endpoint-verification handshake. | This is the one thing we do not have and should. It is re-derived in Rust on top of `computer-audit`'s signer (in `webfold-saas-api` since item 267) — not imported. See `docs/EVENT-PLANE-UPSTREAM-REVIEW.md` §2. |
| `tas-events-gateway` | **The tenant-resolution rule.** The tenant comes only from the credential — never from a path, a query string or a body field. Bodies are parsed with unknown fields denied. The request body is *rebuilt* from validated values; upstream error bodies are never forwarded. Every response carries `x-request-id`, `cache-control: no-store`, `x-content-type-options: nosniff`. | These are rules, they are cheap, and they are the difference between a multi-tenant surface and a hopeful one. `saas-api` already resolves the tenant from the API key (`src/auth.rs`), so the rule is already half-held. |
| `tas-events-gateway` (`destination.rs`) | **The destination grammar.** https only; a DNS name, never an IP literal; port 443 or 8443; no userinfo, no fragment, no secret-looking query; not `localhost`, `*.local`, `.internal`, `.lan`, `.home.arpa`, `.corp`, `.onion`, single-label, or a platform-internal suffix. A webhook's signing secret is returned **once**. | A closed grammar is what makes "the customer named this destination" checkable. |
| `notification-service` | **The preference matrix and the digest fold.** Per-category cadence (`instant`, `digest-daily`, `digest-weekly`, `off`), channel toggles, a digest contact address, and the rule that a failed digest submit *un-claims* its rows so the next tick retries the same batch. | The inbox is where a human or an agent reads what happened. The cadence matrix is the difference between an inbox and a firehose. |

### 4.2 Do not copy — five things, with the reason

| From | Why not |
|---|---|
| `safe-fetch` | **The engine already has a stronger policy.** Tasmanian Cloud's own document records the gap: *"`safe_fetch::validate_tenant_url` accepts `https://[::ffff:169.254.169.254]/` today"*. `src/net_policy.rs` canonicalises an IPv4-mapped address first and refuses it. Importing `safe-fetch` would be a **regression**, and it would be a second answer to "may this fetch reach that address". |
| `svix-wire` | The wire contract is already implemented in `computer-audit` (webfold-saas-api `crates/computer/computer-audit` since item 267). A second signer is a second contract; a customer's receiver verifies one and fails on the other. `tests/saas_boundary.rs` now asserts there is exactly one. |
| `Outpost` v1.6.0 (the patched Go fan-out) | Go, PostgreSQL, Valkey and NATS, with its own tenant model. The multi-tenant half we need is a destination table, a worker and an attempt log — a few hundred lines against a database we already have. Outpost is a different product. (It is Hookdeck's open-source engine, `hookdeck/outpost` — see `docs/EVENT-PLANE-UPSTREAM-REVIEW.md`.) |
| `tas-events-egress` (the CONNECT proxy) | Tasmanian Cloud's own document states the limit plainly: *"per-tenant egress policy cannot be enforced at the proxy"* because Outpost presents one credential for every tenant. The engine's per-request `net_policy::authorize` → `connect_to` (connect to the *validated* addresses, no second lookup, so rebinding has no window) is strictly better and already exists. |
| `email-actions` | It needs Stalwart (SMTP), age envelopes, RustFS and Valkey to be a *mail host*. That is the `tas-mail` hosting product. Webfold does not host mail. See §5. |

### 4.3 Copy — one thing that is not code

`audit-chain-verifier` is not copied: `computer-audit/src/anchor.rs` (webfold-saas-api since item 267) already
implements the chain, with the same `(tenant, last_row_id, last_row_hash)` shape
Tasmanian Cloud's verifier stores. The audit *stream* (ship it to the platform's audit
pipeline) is a hosting concern and does not apply to a self-hosted install.

---

## 5. Email and the inbox

### 5.1 What is being asked for

An inbound path where an HTTP request or an email lands in a per-tenant inbox that an
agent can read. The Tasmanian Cloud implementation of this is `email-actions` plus
`notification-service`.

### 5.2 What is not being copied, and why

`email-actions` is a **zero-knowledge SMTP inbox**: Stalwart receives, a Sieve script
verifies a server-minted signed local-part (`{prefix}-{base32url(payload)}-{base32url(sig8)}`),
the message is age-encrypted to a tenant key the operator never holds, and the
ciphertext goes to RustFS with metadata in the portal DB. It is a good design and it is
the wrong product here: it is hosted mail with an SMTP front, a TTL reaper, a
Valkey-backed rate limiter and a Stalwart deployment. Copying it into Webfold would
mean shipping an MTA with the SaaS, and a self-hosted webfold would have to run
Stalwart to receive a message.

### 5.3 What replaces it

**The inbound path is an HTTP POST, not an SMTP receiver.**

* The tenant is given a **minted, unguessable inbound URL** (the same shape as
  `email-actions`' signed local-part, minus the SMTP part).
* Their mail provider posts to it: Cloudflare Email Routing (an Email Worker), Forward
  Email, a Postfix `transport` map, anything that can POST a message.
* The request is authenticated **before the body is parsed** — the provider's signature
  or the tenant's shared secret — exactly the discipline `computer-audit/src/receiver.rs` (webfold-saas-api since item 267)
  already implements for audit batches.
* The message becomes an **inbox row** (and, if the tenant has destinations, an event
  like any other).
* At rest the body is sealed with the tenant's key if they armed zero-knowledge mode,
  otherwise it is ordinary row data in the platform's store.

What is preserved from `email-actions`: the zero-knowledge option, the minted-address
idea, the per-tenant rate limit, and the TTL reaper. What is dropped: SMTP, Stalwart,
Sieve, DKIM/SPF/DMARC enforcement (that is the mail provider's job once it is theirs),
RustFS (the platform's store is enough), and the "platform cannot read the body"
promise in the case where the tenant did not arm zero-knowledge mode.

### 5.4 The inbox

The inbox is the read surface: rows, newest first, read/unread, a category per row
(`deployments`, `backups`, `security`, `billing`, `incidents`, `system` — the
`notification-service` set, trimmed to what webfold actually has), and the preference
matrix that decides which of them are pushed and which are digested. It is an API
surface, so it lives in `saas-api` (and therefore in the self-host build too).

---

## 6. Where the code goes

| Piece | Home | Why |
|---|---|---|
| Wire contract, transport, anchor chain | `saas-api`, `crates/computer/computer-audit` | Moved there with the computer-use crates (item 267); the control plane uses it directly, no re-export. |
| Destination registry, retry worker, attempt log | `saas-api`, `src/events/` | Tenancy, storage and policy live there. |
| Inbox rows, preferences, digests | `saas-api`, `src/inbox/` | Same. |
| Inbound HTTP endpoint | `saas-api`, `src/inbox/inbound.rs` | It is an API route. |
| The first producer | **this repo**, `src/watch.rs` | `ChangeWatch` already exists and already wants a webhook sink. `watch → webhook` is the first vertical slice, and it is a *self-host* feature: a self-hoster watching a page and posting to their own endpoint needs no SaaS at all. |

### 6.1 The re-export

**Superseded by item 267:** `computer-audit` now lives in `webfold-saas-api`, so the control plane depends on it in-tree
and no re-export is needed. The original reasoning, kept for the record:

`src/crates/computer-audit` is `publish = false` and is a workspace member, so a git
dependency on `webfold` does not give the control plane access to it. The engine must
re-export the parts the control plane needs, so that there is exactly one
implementation in the tree and the control plane cannot fork it:

```rust
// src/lib.rs, in webfold
pub mod events;  // re-exports computer_audit's signer, transport and receiver
```

That one line is the whole "share it without duplicating it" mechanism.

---

## 7. What the boundary test asserts

`tests/saas_boundary.rs` — five tests, all of which pass on this tree today:

| Test | Asserts | Fails when |
|---|---|---|
| `the_engine_does_not_depend_on_the_control_plane` | No manifest in the tree names `saas-api`, `webfold-api`, `hosting-runtime`, `tasmanian-cloud`, `openmeter`, `stripe` or `meteroid`. | The engine takes a dependency on the control plane. |
| `the_engine_knows_nothing_about_billing` | No source under `src/` (including `src/crates/`) mentions `OPENMETER_*`, `STRIPE_*` or `meteroid`. | A billing concern leaks into the engine. |
| `the_shared_primitives_are_not_duplicated` | The `webhook-signature` wire contract is implemented nowhere in the engine (its one implementation, `computer-audit`, moved to `webfold-saas-api` in item 267); `enum DestinationClass` is defined exactly once, in `src/net_policy.rs`. | A second signer or a second destination policy appears. |
| `the_self_host_surface_is_still_declared` | The `webfold` CLI and the `webfold-mcp` binary are still in the build. | The self-host surfaces are renamed or dropped out of the build. |
| `the_decision_is_written_down_in_the_repository` | This document exists and says the rule. | The decision is deleted. |

---

## 8. Open decisions for the owner

1. **Rename `webfold-saas-api` → `webfold-api` (and the package `webfold-api` →
   `webfold-api`).** It is both the SaaS API and the self-host API; the current name
   says otherwise. Already on the board under GA-M2 — this document only records that
   the rename is on the critical path for the self-host story.
2. **Does the self-host build ship the event plane at all?** This document assumes yes
   (`watch → webhook` needs no SaaS). If the answer is no, §6 collapses and the
   emitter becomes a control-plane concern — which would mean a self-hoster cannot be
   notified, and `watch` stays a log file.
3. **Is the inbox part of the self-host product?** This document assumes yes (it is an
   API surface in the same binary). If the answer is no, the inbound path needs its
   own deployment story.
4. **One egress policy or two?** This document says one (`src/net_policy.rs`). The
   alternative — keeping `safe-fetch` in the control plane for its (weaker) allow-list
   semantics — means two answers to the same question. Recommend: no.

---

## 9. Ordered next steps

Each is a task with a definition of done, a negative control and a named baseline.

| # | What | Where | Negative control |
|---|---|---|---|
| 1 | ~~Re-export the signer, the transport and the receiver from `src/crates/computer-audit` as `webfold::events`.~~ Superseded by item 267 (the crate moved to `saas-api`). | this repo | Remove the re-export → the control plane cannot build against it; the module path is asserted. |
| 2 | `watch → webhook`: give `ChangeWatch` a real sink that signs with the Standard Webhooks contract and delivers through the engine's own policy. | this repo | Point the destination at `127.0.0.1` → the delivery is refused before any connection. |
| 3 | The destination registry + grammar + "secret shown once" in the control plane. | `saas-api` | Register `https://127.0.0.1/` → `422`, by the grammar. |
| 4 | The retry worker with the Svix ladder and an attempt log. | `saas-api` | The ladder is bounded; a dead destination stops at the cap. |
| 5 | The inbox: rows, read/unread, categories, the preference matrix, the digest fold. | `saas-api` | A failed digest submit un-claims its rows, so the next tick retries the same batch. |
| 6 | The inbound endpoint: minted URL, authenticate-then-parse, optional zero-knowledge seal. | `saas-api` | A request with a bad signature is refused **before** the body is parsed. |
| 7 | The no-billing build: a `saas` feature that compiles the billing plane out, and a self-host key that is minted rather than asked for. | `saas-api` | A build with `--no-default-features` has no `stripe` in the binary's dependency graph. |

Steps 1 and 2 are the ones that make the claim "webfold is self-hostable and still
talks to you" true. Steps 3–6 are the SaaS half and can land in any order after them.

---

## 10. Evidence

* **Read, not assumed:** `webfold-ai/webfold` `origin/main` @ `a65edbb3` — `Cargo.toml`
  (features `native`, `bundled-fonts`, `osint`, `view`, `secrets`; no control-plane
  dependency), `src/net_policy.rs`, `src/watch.rs`; the computer-use crates moved to
  `webfold-saas-api`, where `crates/computer/computer-audit/src/{http,receiver,signer,anchor,replicator}.rs`
  and `docs/desktop/computers/audit.md` now live.
* **Read:** `webfold-ai/webfold-saas-api` — `Cargo.toml` (depends on `webfold-ai/webfold`,
  `servelet`, `kleis`; **no** `hosting-runtime`, **no** `tasmanian-cloud`),
  `src/billing/{mod,openmeter,stripe}.rs` (billing is env-gated), `src/auth.rs` (the
  tenant is the credential), `README.md` (the integration map).
* **Read:** Tasmanian Cloud `hosting-runtime` — `docs/tas-events.md` (the Outpost
  architecture, the destination grammar, the egress limits, the metering table),
  `docs/email-actions-design.md`, `crates/notification-service/README.md`,
  `crates/webhook-delivery/src/{worker,notify}.rs`.
* **Measured:** the boundary test — see the commit message for the counts and the
  mutation run.
