# The event plane: what we take from Hookdeck, what we rewrite in Rust, and what we already own

Status: **decision, 2026-11-17.** Operately task
`hookdeck-review-for-the-EHAac5joQYq3OnRLqhv08Z` (Webfold space, project *webfold-gui and
webfold-api*). Companion to `docs/SAAS-BOUNDARY.md` (PR #166), which decided the
self-host/SaaS split and the Tasmanian Cloud copy list. This document decides the
**upstream** list.

Enforced by `tests/saas_boundary.rs`.

Method: every repository in the `hookdeck` GitHub organisation was listed and read
(53 repos); the two that carry product code were read at source level; the normative
protocol was read at the SEP. **No code is copied.** The house rule is the one
`webfold-view` AGENTS.md §6 already states: lift the algorithm, re-derive it in our own
types. Hookdeck's Outpost is Apache-2.0, so copying would be *legal* — it is still the
wrong move, because a Go runtime and a Go tree are not what we ship.

---

## 0. The decision in one paragraph

Hookdeck contributes **one protocol we do not have and should** — **MCP Events
(SEP-3415)**, the "webhook to AI inbox" contract — plus four small, precise algorithms
(the endpoint-verification handshake, the destination grammar with a customer-chosen
compatibility signature, an IANA-registry-conformant destination policy, and the
subscription-argument filter). Everything else in the organisation is either a demo, a
fork, an archived SDK, or **something we already own and own better**: our
`transport`/`meshd`/`dialkey` beats their tunnels, our `net_policy` beats their
`netguard`, our `computer-audit` (in `webfold-saas-api` since item 267) beats their signing, our `email-actions` is an
email implementation they do not have at all, and our `iotadb` is their PostgreSQL +
Redis + message queue. **We take the protocol; we do not take the product.**

---

## 1. The whole organisation, repo by repo

53 repositories. Grouped by what they are; every repo is named.

### 1.1 Product code — read at source level

| Repo | What it is | Decision | Why |
|---|---|---|---|
| **`outpost`** (Go, 1.1k★) | The open-source outbound delivery engine: destination registry, delivery queue, attempt log, retries, tenant isolation, a customer portal, an OpenTelemetry surface, and an **MCP Events** implementation. | **REWRITE the parts we need; DROP the runtime.** | Its `internal/mcpevents` is the reference implementation of the protocol we want (§2). Its runtime is Go + Redis + PostgreSQL + a message queue; we have `iotadb` and our own queues. Its `internal/netguard`, `internal/backoff` and `internal/idempotence` are the same shapes as ours, and ours are stricter or better (§4). |
| **`hookdeck-cli`** (Go, 371★) | Forward webhooks to localhost (an ngrok replacement), manage gateway resources, and run an **Event Gateway MCP server** exposing sources/destinations/connections as MCP tools. | **DROP the tunnel; TAKE the "the event plane is an MCP server" idea.** | The tunnel exists because a customer's endpoint is behind NAT. Ours is `dialkey` + `meshd`: a shared secret derives an Ed25519 identity, the sidecar publishes its address under it over signed DNS, and the mesh resolves it — no account, no public URL, no tunnel process (§5). The MCP-server idea we already have as `webfold-mcp`; the event plane becomes a namespace in it. |
| **`terraform-provider-hookdeck`** (Go) | Terraform resources for their gateway. | **DROP.** | We deploy with our own recipe/saga pipeline (`hosting-runtime`), not Terraform. Revisit if the self-host story needs a Terraform path. |

### 1.2 Protocol, specification and conformance — **the valuable part**

| Repo | What it is | Decision | Why |
|---|---|---|---|
| **`mcp-events-outpost-demo`** (TS) | The reference MCP Events server: the event definition format (`mcp-events.json`), the subscribe/verification/filter/deliver flow, and a conformance check (`mcp-dev check`: **38 pass, 2 deliberate failures**). | **TAKE the conformance suite; port it to Rust.** | The conformance suite is the instrument: any implementation that does not pass it is wrong, and it is the cheapest possible negative control for a rewrite. The event-definition format (`name`, `description`, `delivery[]`, `inputSchema`, `payloadSchema`) is the shape our `events/list` must return. |
| **`mcp-events-bridge`** (TS, 9★) | Turns arbitrary webhooks (Resend inbound email, GitHub, Stripe, 163 Event Gateway source types) into MCP Events for agents; polls for clients without MCP Events support. | **TAKE the pattern, not the code.** | Its "an email arrives and the agent acts" path is the "webhook to AI inbox" story — and our own `email-actions` already has the `Webhook` action that POSTs to a tenant URL (§6). |
| **`event-destinations`** (Astro, 49★) | An initiative/spec for event destinations beyond webhooks (Pub/Sub, SQS, EventBridge, Kafka, RabbitMQ, webhooks). | **TAKE the taxonomy; DROP the site.** | Useful for the docs and the naming (a destination *type* is a closed set), not for code. |
| **`simple-json-match`** (JS, 7★) | A small, no-dependency DSL that matches a JSON document against a schema-shaped filter; built for Hookdeck's filtering engine. | **REWRITE in Rust.** | It is the filter language for MCP subscription *arguments* (`{"severity":"P1"}`). ~200 lines of Go/JS; we re-derive it in our own types with the same grammar. |
| **`hookdeck-api-schema`** (Go, archived) | The OpenAPI description their SDKs are generated from. | **TAKE the API shape.** | Tenants, topics, destinations, events, attempts, operator events — the same object model the Tasmanian Cloud `tas-events-gateway` already mirrors. One description, one generated client, one contract suite (§7). |
| **`webhook-skills`** (JS, 102★) and **`agent-skills`** (TS) | Agent Skills: how to build and verify a webhook receiver (signature verification, retries, dedupe). | **TAKE the idea.** | We have a `skills/` directory. A "receiving a webfold webhook" skill is a small, real deliverable for self-hosters. |
| **`hookdeck-vercel`** (JS, 32★) | A Vercel middleware that authenticates, delays, filters, queues, throttles and retries inbound webhooks. | **TAKE the pipeline order.** | The *order* is the lesson: authenticate → filter → throttle → queue → deliver, with the heavy work after the `2xx`. We have a Cloudflare Worker in `saas-api/worker/`; this is the shape it should have. |

### 1.3 Archived SDKs

`hookdeck-go-sdk`, `hookdeck-typescript-sdk` (both archived) — **DROP.** We generate our
SDKs (TypeScript, Python, Go, Rust) from one API description; ours are a different,
smaller surface.

### 1.4 Integrations and agent bridges

`n8n-nodes-hookdeck`, `hermes-hookdeck`, `hookdeck-openclaw`, `claude-channel-plugin`,
`proxy-functions`, `webhook-samples`, `nodejs-webhook-server-example`, `quickstarts`,
`supahooks`, `chargebee-demo`, `shopify-festive-notifications`, `deepwork`,
`ecommerce-serverless-eda`, `eventcatalog-generator`, `xata-per-user-db`,
`index-all-the-things`, `omnitext`, `supavlog`, `hookdeck-demos`, `evals`,
`data-export-templates`, `github-action-example`, `hookdeck-vercel-example`,
`hookdeck-tf-init-state`, `vercel-preview-method-repro`, `redirect-localhost`,
`hookdeck-openclaw`, `.github` — **DROP.** Demos, example apps and one-off content.
The *idea* worth stealing from `mcp-events-bridge` is in §1.2; the rest are noise.

### 1.5 Unrelated libraries and forks

`github-contextual-merge-strategy`, `transformation-jwt`, `transformation-cryptojs`,
`simple-q`, `pcap_processing`, `rsmq` (fork), `bigcommerce-docs` (fork),
`supapoll` (fork), `pg_repack` (fork), `node-lru-cache` (fork), `go-npm` (fork) —
**DROP.** Forks of other projects, or libraries for problems we do not have.
`rsmq` is worth one sentence: it is the Redis queue with millisecond visibility timeout
that Outpost uses for its delivery queue. **We do not need it** — our attempt log and
delivery queue live in `iotadb`, with a TTL sweep we already have the shape of
(`email-actions-reap`).

### 1.6 Packaging

`scoop-hookdeck` (Scoop), `homebrew-hookdeck` (Homebrew) — **DROP.** If we ship a
self-host bundle, the packaging question is answered by our own release path, not by
copying a tap.

---

## 2. TAKE — MCP Events (SEP-3415), the AI inbox protocol

This is the one thing we do not have and should. It is the protocol behind "a webhook
to an AI inbox": an MCP client *subscribes* to events an MCP server exposes, and the
server delivers them signed, filtered, retried and resumable.

**Extension:** `io.modelcontextprotocol/events`. **Methods:** `events/list`,
`events/poll`, `events/stream` (push), `events/subscribe`, `events/unsubscribe`.
**Reserved:** the `events/` method prefix, `notifications/events/`, `eventsListChanged`,
the header `X-MCP-Subscription-Id`, and the path `/.well-known/mcp-webhook-receiver.json`.

### 2.1 The normative facts we must honour

| Fact | Consequence for us |
|---|---|
| `delivery.secret` is **client-supplied**; the server never generates one. MUST be `whsec_` + base64 of 24–64 random bytes; servers MUST reject anything else with `InvalidParams`. | Our secret *minting* endpoint (Tasmanian Cloud mints today) is the wrong shape for MCP Events. The subscription path must accept the client's secret and validate it, never replace it. |
| Subscription `id` is **server-derived**, deterministic over `(principal, delivery.url, name, arguments)`, stable across refreshes **and server restarts**; it rides in `X-MCP-Subscription-Id`. | Our `DeriveSubscriptionID` equivalent must hash the same four fields with a domain separator, and must be reproducible after a restart. |
| Deliveries are signed with **Standard Webhooks** (`webhook-id`, `webhook-timestamp`, `webhook-signature`) — the contract `computer-audit` already implements (in `webfold-saas-api` since item 267). | **Do not write a second signer.** `tests/saas_boundary.rs` enforces this. |
| The receiver MUST verify before processing; SHOULD reject a `webhook-timestamp` older than 5 minutes; SHOULD dedupe on `webhook-id` (the *message*, not the event). Each retry keeps `webhook-id` and regenerates the timestamp and signature. | Our `computer-audit` receiver already does the first two; the message-vs-event distinction is new and must be explicit in our code. |
| `eventId` identifies the upstream event; dedupe by it MUST be scoped to the subscription — the same `eventId` on two subscriptions is two deliveries. | The subscription id must be part of the dedupe key. |
| The body is `{eventId, name, timestamp, data, cursor}`; a body with a top-level `type` is a **control envelope**: `gap`, `terminated`, or `verification`. Control-envelope `webhook-id` is `msg_<type>_<random>`. | One envelope type with a discriminator, not three payload types. |
| `cursor` is a **safe-to-persist watermark**: every event at or before it is acknowledged or abandoned. It advances during quiet periods, never past unacknowledged events. The client always sends back the last cursor it has; the server is idempotent under it. | This is the subtle one. The watermark is computed from the in-flight retry queue, so it is per-subscription, in-memory, TTL-scoped state. Our delivery worker needs it, and it must be *lost* on restart (the client resubscribes with its cursor). |
| `ttlMs` is requested; `refreshBefore` is the **authoritative grant**. `events/subscribe` is idempotent and refreshes the TTL. | Outpost's default is 24h with ms truncation; ours can grant shorter. The grant, not the request, is what the client must obey. |
| Retries: exponential backoff on non-`2xx`; `410 Gone` and `413 Payload Too Large` are **non-retryable**; attempts and elapsed window are capped (the SEP suggests 3–5 attempts over ≤10–15 min); time spent suspended pauses the window. | Our ladder is the Svix table from Tasmanian Cloud (8 steps ≈ 8.5h). **Conflict to resolve:** the SEP's own guidance is 3–5 attempts in 10–15 minutes. We should follow the SEP for MCP Events and keep the long ladder for ordinary customer webhooks, where the customer chose the endpoint. |
| `503` or `425 Too Early` is the "I am not ready yet" answer; it is retryable. | Our delivery worker must treat 425 as retryable (many receivers use it). |
| A `verification` control envelope (`{"type":"verification","challenge":"<nonce>"}`) is answered by echoing `challenge` in a `2xx` body; the server activates delivery only on a **constant-time** match. | This is the anti-flooding handshake (§3). |
| Error codes: `NotFound` −32023, `Forbidden` −32024, `ResourceExhausted` −32025, `Unsupported` −32026, `CallbackEndpointError` −32027, each with a typed `data` payload. | Five codes, provisional. We implement them as-is; a client can branch on code plus `data`. |

### 2.2 The two traps in a Rust rewrite

Both are places where a naive Rust port silently differs from the spec:

1. **Canonical JSON sorts keys by UTF-16 code units** (JavaScript's
   `Array.prototype.sort` order), *not* by UTF-8 byte order. Rust's `serde_json::Map`
   is a `BTreeMap` — byte order. For ASCII keys they agree; for keys above U+FFFF, or
   for keys that differ in surrogate range, they do not. The canonicaliser must be
   written by hand against the spec, not derived from `serde_json`.
2. **Numbers format as ECMAScript `Number::toString`** (`-0` becomes `0`; NaN and the
   infinities are errors). Rust's `{}` for `f64` differs for some values and prints
   `-0` as `-0`. This is a byte-level difference in a signed body — the receiver's
   signature check fails on it.

Outpost's `internal/mcpevents/canonical.go` is the reference for both, and the
conformance suite is the check.

### 2.3 Where it lands

| Piece | Home | Note |
|---|---|---|
| The protocol core: envelope, canonical JSON, secret format, subscription-id derivation, URL normalisation, the argument filter, signing and verification | **this repo**, a new module `src/events/` (sibling of `src/net_policy.rs`) | It is protocol, not policy: the server and the receiver both need it, and a self-hoster needs the receiver. It reuses `computer-audit` for the Standard Webhooks signing (that crate moved to `webfold-saas-api` in item 267, so this row needs revisiting) and `src/net_policy.rs` for the destination policy. |
| The conformance suite (ported from `mcp-dev check`, 38 pass / 2 deliberate failures) | **this repo**, `tests/mcp_events_conformance.rs` | The negative-control instrument for every step below. |
| The subscription store, `events/list|subscribe|unsubscribe`, the publish path, the delivery worker, the verification cache, the attempt log | **`webfold-saas-api`**, `src/events/` | Tenancy and storage live there. |

---

## 3. TAKE — the endpoint-verification handshake

HMAC stops deception but not flooding: an attacker can point a subscription at a
victim's URL and the victim receives every POST. The SEP's answer is a consent
handshake, and it is the same pattern WebSub, SNS and Event Grid use.

The SEP defines **four** verification paths:

1. **Challenge POST** — the server POSTs a signed `verification` control envelope; the
   endpoint echoes the challenge in a `2xx` body; the server activates delivery only on
   a constant-time match.
2. **Out-of-band allowlist** — for receivers registered in a dashboard.
3. **Receiver-published well-known document** — the callback URL's `https` origin serves
   `/.well-known/mcp-webhook-receiver.json` declaring the path prefixes that accept MCP
   deliveries (e.g. `{"receivers":["/hooks/"]}`). The origin's control stands in as
   proof of intent, and no challenge POST is needed. This is a standing, self-serve
   allowlist for a gateway that fronts many subscriptions.
4. (Outpost's addition) an allowlist exemption for hosts the operator has approved.

Rules that must hold: verification is cached **per `(principal, url)`**, so varying
the subscription's arguments cannot multiply challenge POSTs at a victim, and one
principal's verification never waives the challenge for another. The verification POST
uses the **same SSRF-hardened path as deliveries** (address check at dial time, no
redirects) and is rate-limited per destination host. Failures surface as
`lastError: "challenge_failed"` and never as raw endpoint responses.

Outpost's implementation adds the numbers worth copying: 10 uncached attempts per
tenant per minute, 120 failed challenges per `(tenant, host:port)` per minute "so a
tenant can't use Outpost to probe a host", 64 concurrent challenges per process, a
10-second timeout, a 64 KiB response cap, and a 24-hour TTL on a passed challenge.

**Landing zone:** the delivery worker in `webfold-saas-api`; the verification cache in
`iotadb` as TTL-scoped soft state.

---

## 4. TAKE — four small, precise algorithms

### 4.1 The destination grammar, plus a customer-chosen compatibility signature

Outpost's `internal/destregistry/providers/destwebhook` carries more than the grammar
that PR #166 already adopted. Three things are worth taking:

* **A configurable signature scheme**: header name, content template (over
  `{EventID, Topic, Timestamp, Body}`), header template, encoding (`hex`/`base64`),
  algorithm (`hmac-sha256`/`sha1`/`md5`), secret encoding and prefix, plus companion
  headers. Their defaults are `x-outpost-`, `v0=<hex>`, `hmac-sha256`,
  `whsec_{randomhex}`.
* **A compatibility signature sent alongside the primary one**, so a receiver that
  verifies a previous scheme (GitHub's `X-Hub-Signature-256: sha256=<hex>`, Stripe's,
  anything) keeps working while the customer migrates. This is the concrete form of
  their "100% backward compatible with your existing webhook implementation" claim, and
  it is the thing a webfold SaaS actually needs when a customer already has a receiver.
* **Reserved headers** (`content-type`, `content-length`, `host`, `connection`,
  `user-agent`) that a customer's custom header set cannot override, and RFC 7230 token
  validation for header names.

Plus the **timestamp formats**: `rfc3339`, `unix` (seconds, "as Standard Webhooks
requires"), and `iso8601_milli_no_offset` (UTC with milliseconds and no offset — the
shape Python's `datetime.isoformat(timespec="milliseconds")` produces).

**Landing zone:** the grammar and the scheme config in `webfold-saas-api`
(`src/events/destinations.rs`); the signing schemes in this repo (`src/events/signing.rs`),
because a self-hoster's own receiver verifies them.

### 4.2 An IANA-registry-conformant destination policy

Outpost's `internal/netguard/iana.go` transcribes the IANA IPv4 and IPv6
Special-Purpose Address Registries into tables, and keeps the CSVs in `testdata/` with
a test that checks the tables against them **row for row**. Refreshing is a
mechanical procedure: replace the CSV, update the table, run the test until it passes.
The lookup takes the **most specific matching block**, which is how the registry
expresses exceptions (`192.0.0.9/32` is globally reachable inside the non-global
`192.0.0.0/24`).

Our `src/net_policy.rs` hand-writes the same classification. Ours is at least as strict
— it canonicalises IPv4-mapped IPv6 before classifying, which their `netguard` does not
and which Tasmanian Cloud's `safe_fetch` gets wrong — but it is **transcribed from
memory, not from the registry**.

**Take:** the data-driven table and, more importantly, **the conformance test against
the registry CSVs**. The policy then provably tracks the registry instead of our
memory of it.

**Landing zone:** `src/net_policy.rs`, with `tests/net_policy_iana.rs` holding the CSVs
as fixtures.

### 4.3 URL normalisation for callback URLs

Outpost's `internal/mcpevents/url.go` normalises a callback URL so that every spelling
of one endpoint normalises the same way — the verification cache and the rate limits
are keyed on the normalised string. The rules: scheme lowercased, `http`/`https` only;
host with one trailing dot removed and IDNA ToASCII (UTS #46: lowercase, NFC, STD3
rules); a host ending in a numeric label must be a dotted-decimal IPv4 address; IP
literals in canonical form, IPv4-mapped IPv6 unmapped, IPv6 bracketed, zones rejected;
port 1..65535 with leading zeros dropped and the scheme's default removed; path dot
segments removed and WHATWG path percent-encoding applied; query kept with the WHATWG
special-query set encoded; **userinfo, fragments, backslashes, whitespace and control
characters rejected**; and a 2048-byte cap before and after normalisation.

**Landing zone:** this repo, `src/events/url.rs` — it is a protocol-level normalisation,
and the self-host receiver needs the same function.

### 4.4 The subscription-argument filter

`simple-json-match` is the filter language behind MCP subscription arguments
(`{"severity":"P1"}` matches `data.severity == "P1"`). It is small, dependency-free and
well-specified.

**Landing zone:** this repo, `src/events/filter.rs`, re-derived in our own types.

---

## 5. DROP — and what we already own instead

| Hookdeck | Ours | Why ours wins |
|---|---|---|
| `internal/netguard` (SSRF guard: check at accept time and again at dial time) | `src/net_policy.rs` | Same shape. Ours canonicalises IPv4-mapped IPv6 first, which theirs does not — and which is the exact hole in Tasmanian Cloud's `safe_fetch`. Two policies would mean two answers to "may this fetch reach that address". |
| `internal/backoff` (exponential / constant) | `computer-audit`'s capped, jittered backoff (in `webfold-saas-api` since item 267) + the Svix ladder table from Tasmanian Cloud | Theirs is a two-line helper. |
| `internal/idempotence` (claim → process → mark, 24h TTL) | the same shape already in the Tasmanian Cloud `tas-events-gateway` dedup and in our event-id derivation | Nothing new. |
| The Outpost runtime: Go, Redis, PostgreSQL, a message queue, a migrator, a portal | `iotadb`, our queues, our own portal work | A second datastore and a second runtime language for a plane we will implement once. |
| `hookdeck-cli`'s forward/tunnel (an ngrok replacement), the "unlimited free permanent event URL" model | **`transport` + `meshd` + `dialkey`** | A dialkey is a shared secret that deterministically derives an Ed25519 identity; the sidecar publishes its address under it over signed DNS (BEP44), and peers resolve each other by dialkey. `meshd` is the long-lived daemon; gossip is native epidemic broadcast; the edge/bastion/ACME/quic pieces are already there. No account, no public URL, no tunnel process — and the identity is a secret, not a URL. |
| Destination providers: SQS, Kinesis, S3, EventBridge, Pub/Sub, Azure Service Bus, Kafka, RabbitMQ, Cloudflare Queues, the Hookdeck gateway | `webhook` + `mcp` first | We need two destination types. The rest are a product decision per type and can come later against our own store. |
| 163 Event Gateway *source* types (Resend, GitHub, Stripe, Slack, …) | our own inbound paths | We are not a universal webhook router. |
| `terraform-provider-hookdeck` | our recipe/saga deploy pipeline | — |
| Archived Go/TypeScript SDKs | SDKs generated from our one API description | — |

**Note on transport:** the user's brief says "we have our own iroh". Current truth, read
from `transport` v0.4.0: **iroh is no longer a dependency.** It was replaced by native
gossip (an epidemic broadcast over any `Transport`), the native `pkarr` relay client
and our own signed-DNS stack. The `bind-overlay`/`bind-edge-dns` cfg sites still mention
`hickory-proto`, `hickory-resolver` and `iroh` in a comment, but those crates are not
declared and that code is unreachable. So the capability is ours, under a different
name — and that is the name the design should use.

---

## 6. Email: we have our own, and it is better than theirs

**Hookdeck has no email product.** Their organisation's email is one line in a demo —
Resend inbound email as a webhook source in `mcp-events-bridge`. Nothing to take.

**Our own email implementation** is `hosting-runtime`'s `email-actions`,
`email-actions-runtime` and `email-actions-reap`:

* server-minted, signed local-parts (`{prefix}-{base32url(payload)}-{base32url(sig8)}`),
  verified **at SMTP time without a database lookup**;
* age v1 envelopes (X25519 KEM + ChaCha20-Poly1305) so the operator never holds the
  tenant's message key;
* four actions — `Store` (encrypted), `Webhook` (POST the encrypted blob to a tenant
  URL), `Forward`, and the TTL reaper;
* the `Webhook` action is already SSRF-defended by `safe_fetch` at both config-write
  and dispatch time, and HMAC-signed;
* outbound mail through the platform's own Stalwart submit path.

**Honest state:** the hosting-runtime README records that
`email-actions-runtime/src/main.rs:64-72` still wires `ActionStore`/`TenantSaltLookup`
as `Noop` — *no inbound email triggers an action in the deployed binary today*. The
code is real and tested; the wiring is not finished.

### 6.1 The decision

Two paths, one engine — this refines PR #166 rather than reversing it:

| Path | For | Shape |
|---|---|---|
| **A — our own email-actions, in Tasmanian Cloud** | the **SaaS** | The SaaS registers a per-tenant inbox with the existing `email-actions` plane and points its `Webhook` action at the SaaS's event plane. One configuration line, no new email code, and it reuses the zero-knowledge envelope and the TTL reaper we already wrote. PR #166's "do not copy email-actions into webfold" stands — we are not copying it, we are *calling* it. |
| **B — an HTTP adapter, no SMTP** | the **self-hosted** webfold | The customer points their own mail provider (Cloudflare Email Routing, Forward Email, their MTA) at a minted, signed URL. No Stalwart, no age, no Valkey, no RustFS. The adapter is the same envelope, minus the mail host. |

What we do **not** do: ship an MTA with the SaaS, or copy `email-actions` into the
webfold repo. A self-hoster who wants hosted mail is a Tasmanian Cloud customer.

**The "AI inbox" path, end to end, with what we own:**

```
email arrives  ──►  our email-actions (Stalwart + signed address + age envelope)
                        │
                        └─ Webhook action (HMAC-signed, SSRF-checked)
                                │
                                ▼
                     webfold event plane (MCP Events envelope, Standard Webhooks)
                                │
                                ▼
                   an agent's callback URL  ──►  the agent acts
```

That is the "HTTP / webhook to AI inbox" path the owner asked about, and **every piece
of it already exists in our code except the MCP Events envelope in the middle.**

---

## 7. TAKE — one API description and one contract suite

Outpost's `spec-sdk-tests/` is the discipline worth copying: the OpenAPI description is
the single source of truth, a client is generated from it, and the test suite is written
against the generated client so any deviation in a status code or a payload shape fails
it. Their `docs/apis/openapi.yaml` is the description; `hookdeck-api-schema` is the
older copy of it.

We already have `webfold-saas-api/docs/openapi.yaml` and our SDKs. **Take the
discipline, not the file**: one description for the event plane, generated clients, and
a contract suite that runs against the real server.

---

## 8. The landing plan

Ordered. Each step has a negative control. Steps 1–3 are in this repo and make the
self-host story true; steps 4–7 are in the control plane.

| # | What | Where | Negative control |
|---|---|---|---|
| 1 | `src/events/`: the MCP Events protocol core — envelope, canonical JSON (hand-written, UTF-16 key order, ECMAScript numbers), secret format, subscription-id derivation, URL normalisation, argument filter — reusing `computer-audit` for signing (moved to `webfold-saas-api` in item 267; revisit) and `src/net_policy.rs` for destinations. | this repo | The ported conformance suite (`mcp-events-conformance`) must be **38 pass / 2 deliberate failures**. The two deliberate failures are the negative control: the canonical-JSON key-order case and the number-formatting case. |
| 2 | `net_policy` against the IANA registries: the data-driven table + the CSVs as fixtures + the row-for-row test. | this repo | Change one row in the table without changing the CSV → the conformance test goes RED. |
| 3 | `webfold-mcp` gains an `events` namespace: `events/list`, and the receiver side (verify a delivery, dedupe on `webhook-id`, expose the cursor). | this repo | A delivery with a body altered after signing → the receiver refuses it. A delivery older than 5 minutes → refused. |
| 4 | The destination registry + the grammar + the configurable/compat signature schemes. | `webfold-saas-api` | Register `https://127.0.0.1/` → refused by the grammar. Register a URL with a secret-looking query → refused. |
| 5 | The subscription store + `events/subscribe`/`unsubscribe` + the publish path + the delivery worker (Svix ladder for customer webhooks, the SEP's 3–5 attempts for MCP Events; `410`/`413` non-retryable; `425`/`503` retryable) + the attempt log + `deliveryStatus`. | `webfold-saas-api` | The cursor watermark never advances past an unacknowledged event. `410` is not retried. |
| 6 | The verification handshake: challenge POST + the well-known receiver document + the per-`(principal,url)` cache + the rate limits. | `webfold-saas-api` | Two subscriptions with different arguments to the same victim URL produce **one** challenge POST. A challenge answered with the wrong nonce is refused (constant-time compare). |
| 7 | The inbound email path: (A) point our `email-actions` Webhook action at the event plane, (B) the HTTP adapter for self-host. | `webfold-saas-api` / this repo | An inbound request with a bad signature is refused **before** the body is parsed. |

---

## 9. Evidence

Read, not assumed:

* `hookdeck/outpost` @ `b9062264746b643cc1262a6d3f12b89ce7df0307` (2026-11-17) —
  `README.md`, `internal/mcpevents/{envelope,canonical,sign,secret,identity,ttl,url,verify,filter,params}.go`,
  `internal/netguard/{guard,iana}.go`, `internal/backoff/backoff.go`,
  `internal/idempotence/idempotence.go`,
  `internal/destregistry/providers/destwebhook/{destwebhook,signature,compat,headerset}.go`,
  `internal/destregistry/providers/` (13 destination types),
  `docs/apis/openapi.yaml`, `spec-sdk-tests/README.md`.
* `hookdeck/mcp-events-outpost-demo` @ `550b05f26e6577cf0efbc4c23875ce6a56b3e2b8` —
  `README.md`, `mcp-events.json`, `test/signing.test.ts`.
* `modelcontextprotocol/modelcontextprotocol` PR #3415 (SEP-3415, head
  `4165cc2e580afa795842002f631edbbe17c63757`) — `seps/3415-events-extension.md`,
  1229 lines, read in full.
* The `hookdeck` organisation listing: 53 repositories, all classified in §1.
* Ours: `webfold` `origin/main` @ `a65edbb3` — `src/net_policy.rs`, `src/watch.rs`,
  `src/crates/computer-audit/src/{http,receiver,anchor,replicator}.rs`,
  `src/crates/computer-audit/src/signer.rs`, `Cargo.toml`.
* Ours: `transport` v0.4.0 — `src/{dialkey,gossip,pkarr,pkarr_relay,signed_dns,edge,bastion}.rs`,
  `Cargo.toml` (the iroh removal), `src/bin/meshd.rs`.
* Ours: `hosting-runtime` — `docs/email-actions-design.md`,
  `crates/email-actions/src/{address,inbox,dispatcher,stalwart_submit,ciphertext_store}.rs`,
  `crates/email-actions-runtime/src/main.rs`, `crates/notification-service/README.md`,
  `docs/tas-events.md`.
* Ours: `webfold-saas-api` — `Cargo.toml`, `src/billing/*`, `src/auth.rs`, `src/provision.rs`,
  `README.md` (the integration map), `docs/openapi.yaml`.
