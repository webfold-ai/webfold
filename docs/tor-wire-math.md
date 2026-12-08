# Tor-without-Tor — wire-math binding for `webfold::fetch_tor`

This document is the **sister-spec** to the Lean theorems that govern
web-onion routing in `webfold-ai/sanguine`. It maps every wire-math theorem
that touches `TorFetcher` to the Rust code that honours it, so the Rust
implementation and the Lean verification posture can be audited
together.

## 1. Where the Leans live

| File | Theorem | Repository path |
|---|---|---|
| `TorWire.lean` | `Frictionless`, `frictionless_transports`, `frictionless_comp`, `friction_detected`, `relay_egress_is_the_relays`, `fusion_round_trips` | `../.agent-work/sanguine-network-adapters/lean-extract/TorWire.lean` (extracted) |
| `Wire.lean` | `Wire`, `Frictionless`, `friction`, `frictionless_transports`, `fusion_round_trips`, `foreign_contact_contained` (the upstream proofs) | `webfold-ai/sanguine/proof/Substrate/Algebra/Web/Wire.lean` |
| `Federation.lean` (sang-data branch) | `relay_egress_is_the_relays`, `relay_frictionless`, `zoning_trichotomy` (the upstream proofs) | `webfold-ai/sanguine/proof/Substrate/Algebra/Federation.lean` (in the `sang-data` branch, ported from `os/Substrate/Algebra/`) |
| `WebCipher.lean` | `routing_is_lossless` (the headline VPN/Tor-routing theorem) | `webfold-ai/sanguine/proof/Closures/Applied/WebCipher.lean` |
| `SangNet.lean` | The runtime implementation of the wire (BSD socket shim + HTTP-mimic + boundary gateway) | `webfold-ai/sanguine/proof/Runtime/SangNet.lean` |

The `TorWire.lean` extraction is the binding contract for
`webfold::fetch_tor`. The full proofs at the paths above are the
**post-conditions** every change to `fetch_tor.rs` must keep
holding, even when the Leans aren't being type-checked.

## 2. The mapping

| Lean (`TorWire.lean`) | Rust (`webfold::fetch_tor`) |
|---|---|
| `Universe { α : Type, app : α → α → α }` | `FetchOptions` (request shape) + `FetchResponse` (response shape) — the `app` is `composer_compose`/`webfold::chunk_markdown` downstream |
| `Wire.transport : U₁.α → U₂.α` | `FetchBackend::fetch(url, options) -> Future<FetchResponse>` |
| `Frictionless` | per-job circuit isolation invariant in `TorFetcher::fetch` — no shared sockets, no shared circuits, no shared state across targets |
| `frictionless_transports` | `TorFetcher::fetch` returns `Ok(FetchResponse)` whose bytes equal what a frictionless wire would transport — captured into WARC with `Webfold-Body-SHA256-B64` matching the wire |
| `fusion_round_trips` | `TorFetcher::fetch` followed by `WarcWriter::write_response` followed by `WarcReader::read_response` (round-trip): body bytes round-trip byte-identical, SHA-256 matches |
| `relay_egress_is_the_relays` | `WarcWriter` writes `Webfold-Circuit-Token: <circuit-token>` from `TorFetcher::fresh_circuit`, NOT from the operator's identifying metadata. The WARC's egress attribution is the relay (Tor guard / middle relay), not the origin operator. |
| `frictionless_comp` | A chain `TorFetcher::fetch` calls with different `CircuitToken`s is frictionless iff each is individually frictionless. `TorFetcher::sweep_expired` enforces this by TTL. |
| `friction_detected` | `is_onion_v3` URL validation in `fetch_tor.rs` — a non-v3 URL is friction at one cell, rejected before any circuit build. |

## 3. The runtime contract

For every `TorFetcher::fetch(url, options)` call:

1. **Per-job circuit isolation.** The `CircuitToken` minted by
   `fresh_circuit(target_id)` is **never** reused across targets.
   `release_circuit(&token)` invalidates it. `sweep_expired` reaps
   stale tokens by TTL. This is the runtime equivalent of
   `Frictionless` — without it, `frictionless_transports` cannot hold.

2. **Onion-only URL gate.** `is_onion_v3(url)` rejects clearnet URLs
   before any transport. This is `friction_detected` at one cell — if
   the URL is not a v3 `.onion`, the wire is friction-bearing and we
   fail closed.

3. **Per-target slot map.** `inner.circuits: Mutex<HashMap<CircuitToken, CircuitSlot>>`
   where `CircuitSlot.target_id` records the **target**, not the
   operator. This is the runtime shape of the per-job invariant:
   `CircuitSlot.target_id` is what the WARC's `Webfold-Circuit-Token`
   header carries downstream. The egress is the **target's**
   fingerprint, not the **operator's**.

4. **Body SHA-256 in WARC.** `WarcWriter::write_response` computes
   `Sha256::new().update(&rec.response.body).finalize()` and writes it
   as `Webfold-Body-SHA256-B64`. This is the runtime shape of
   `fusion_round_trips`: a round-trip reader can verify byte-identity
   by comparing SHA-256 hashes, which the WARC header carries.

   **Record shapes.** Since the sangsec#12 fix the default record is the
   full HTTP exchange, not just the body (module docs: `src/warc/http.rs`).

   | Record | `WARC-Type` / `Content-Type` | Block |
   |---|---|---|
   | response | `response` / `application/http; msgtype=response` | `HTTP/1.1 <status> <reason>`, headers, blank line, body |
   | request (optional) | `request` / `application/http; msgtype=request` | request line, headers, blank line, body; `WARC-Concurrent-To: <response id>` |
   | legacy (`WarcShape::BodyOnly`) | `response` / the body's own MIME type | the body only; status only in the `.cdx` |

   Records are `WARC/1.1`, carry `WARC-Payload-Digest` and
   `WARC-Block-Digest` (`sha256:<base32>`), plus the `Webfold-*` headers
   above. `.warc.gz` is one gzip member per record and the `.cdx` line of an
   HTTP-block record holds the real `(offset, length)` of the response member.
   The reader (`read_all`, `read_all_path`) accepts both shapes and exposes
   `ReadRecord::http` (`None` for legacy). Decisions: the status line is
   reconstructed (`HTTP/1.1`, canonical reason) because `FetchResponse` does
   not carry it; `Transfer-Encoding` is dropped and replaced by the stored
   `Content-Length` (transport already de-chunks), the original value kept in
   `X-Webfold-Original-Transfer-Encoding`; `Content-Encoding` bodies are stored
   as received. **Credentials:** request `Authorization`, `Proxy-Authorization`,
   `Cookie`, `Cookie2` and URL-userinfo passwords are replaced by `[REDACTED]`
   by default; response `Set-Cookie`/`Set-Cookie2` are written verbatim by
   default; both are switches in `WarcOptions::redact_sensitive_headers`, and
   redacted names are listed in `Webfold-Redacted-Headers`. A WARC written
   with redaction off contains live secrets and must be handled as one.

5. **HTTP-mimic for stealth.** The `SangNet.lean` §10 obfuscation
   triad (MIMIC + CHAFF + ROUTE) is implemented in webfold as
   `Webfold-TLP`, `Webfold-Retention-Days`, and `Webfold-Backend`
   headers on every WARC record. The WARC header is the wire-protocol
   surface; the headers are the disguise.

## 4. What the per-job isolation invariant buys

If two targets share a circuit, then:

- The same guard / middle / exit relay nodes are used for both. That's
  fingerprintable by an adversary monitoring the relay.
- Correlation across the two targets is trivial: same exit node, same
  time window.
- The `TorFetcher::fresh_circuit` semantic — *"one circuit lifetime =
  one target"* — fails.

The theorem `frictionless_transports` requires that the wire be
frictionless at every cell — the per-job invariant **is** the
frictionless predicate. Without it, the wire is not frictionless, and
the transport does not commute with the carrier's applicative, and the
state-composition invariant breaks downstream.

## 5. The boundary gateway (the SangNet.lean §9 implementation)

`SangNet.lean` §9 introduces the **boundary gateway**: a federated
node that services same-kind requests over the secure wire, does the
foreign old-world I/O itself, and relays the result back encrypted.

In `webfold` terms: the `TorFetcher::fetch` call is the
**sovereign-side** request to the gateway. The WARC headers
(`Webfold-TLP`, `Webfold-Retention-Days`) are the
**relay-side** response metadata. The body is the **encrypted-over-the-wire**
payload, and `Webfold-Body-SHA256-B64` is the integrity tag.

The webfetch calls into this gateway via `webfold::fetch_tor`; the
gateway returns through the same trait impl; the wire abstraction
holds at the trait boundary.

## 6. The throughput constraint

The lean-extracted theorems say nothing about throughput numerically —
the wire abstraction is *type-level*. The throughput constraint lives
elsewhere:

- **HP dispatch as a gate.** `proof/Substrate/Ski/HardwareProjectionDispatch.lean`
  proves `evalHPFuel_sound`. An operation runs iff HP can dispatch it
  in bounded fuel. The throughput is the HP's own schedule.
- **Per-job isolation is throughput.** Sharing a circuit across
  targets is a throughput *shortcut* — one circuit, multiple fetches.
  The invariant forbids it. So the per-job invariant is itself a
  throughput constraint: you cannot trade isolation for throughput.
- **The WARC header is the schedule.** `Webfold-Content-Length`
  is the only length the consumer has. `Webfold-Body-SHA256-B64` is
  the only integrity check. The cost of any other header is bounded
  by what fits in a single WARC record.

## 7. What "constrained to the throughput of a given system" means here

There is no numerical throughput claim in this document. The
constraint is **type-level**: the wire abstraction is what limits the
shape of the fetch, and the per-job invariant is what limits the
shape of the circuit. Both are proven. The numerical throughput is
whatever fits in HP's schedule, which is computed at the substrate
level, not here.

## 8. How to audit

1. **Read the Leans** (`TorWire.lean` extracted, `Wire.lean` upstream).
   Every theorem in §2 is the verification posture.
2. **Read `fetch_tor.rs`**. Every function in §3 is the runtime
   witness.
3. **Compare them.** A change to `fetch_tor.rs` that breaks a
   mapping in §2 (e.g. reusing a circuit across targets) violates the
   theorem, even if no Lean is being checked. The audit posture is
   "the Rust impl and the Leans agree on the post-conditions."
4. **Run `cargo test --features tor --test darkweb`** in `webfold`.
   The unit tests assert the per-job isolation invariant, the
   `is_onion_v3` gate, the slot map, and the round-trip metadata.

## 9. What this is NOT

- **Not a substitute for a live Tor integration test.** The trait
  impl currently returns `Err("not yet wired to arti-client")` — the
  next project. The unit tests verify the **shape** of the contract;
  a live `.onion` test would verify that the shape holds against a
  real Tor instance.
- **Not a Tor alternative.** It's Tor-shaped routing semantics
  expressed in Rust. The whole point is to be honest about that —
  the trait impl fails closed until real Tor is wired up.
- **Not a throughput benchmark.** The throughput is HP-dispatched;
  numerical comparison against llama, against Glow, against another
  model server is in `Song/Transformer.lean`'s `WALL: ms/token`
  benchmark, not here.

## 10. Related

- `proof/Closures/Applied/BitcoinClosure.lean` — Bitcoin PoW IS a
  residual collapse. Not a network adapter, but the same
  `BiasInjectedRecovery` pattern.
- `song/Song/Evolve.lean` — `F = bits(M) + bits(D|M)`. Not a wire
  abstraction, but the same shape: a cost function with a pigeonhole
  bound (`no_universal_compressor`) that prevents reward hacking.
- `song/Song/Federate.lean` — `relay_egress_is_the_relays` (the
  `Song.Federate` version). Same theorem as the `TorWire.lean` one
  in §6 above, written for `Song.Universe` (which is `Song.Term`
  + an applicative) instead of the polymorphic wire. Two repos,
  same shape.
- `proof/Runtime/SangNet.lean` — the BSD-socket + HTTP-mimic runtime
  that implements the wire contract from the other side (it's the
  gateway, not the client).