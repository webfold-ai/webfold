# Durable, tamper-evident audit

Status labels are the ones used in [README.md](README.md): **enforced+tested**, **enforced-untested**,
**documented-only**.

The arbiter (`computer-takeover`) keeps a SHA-256 hash chain of every transition and refusal. On its own that
chain lives in memory and cannot show that its **tail was cut off**: whoever can write the log can recompute
every hash. This document describes what closes that gap: a durable append-only log, **signed external head
anchors**, a verifier that needs only the public key, and crash recovery that refuses to continue a record that
contradicts its anchors.

```text
 Computer (one lock)                         local trust domain                  other trust domain
 ┌───────────────────┐  flush(Transition|    ┌─────────────────────┐             ┌──────────────────────┐
 │ Takeover (pure)   │   Periodic|Seal)      │ audit/<id>/audit.log │             │ anchors/<id>/anchors │
 │  events in memory ├──────────────────────▶│ fsync'd, flock'd,    │             │ .log  (signed notes) │
 │  until acknowledged│  DurableAudit        │ torn-record safe     │             │ fsync'd, flock'd     │
 └───────────────────┘  (computer-audit)     └──────────┬──────────┘             └──────────▲───────────┘
                                │ sign (Ed25519, key outside the Computer)                  │
                                └───────────────────────────────────────────────────────────┘
        Replicator thread (never under the lock) tails both files ─▶ HTTP audit receiver + HTTP anchor receiver
                                                                      (production: the platform audit-chain service)
 computer-audit verify <log> <anchors> --pubkey …   ← needs nothing from the gateway but the two files and a public key
```

## What is built

| piece | where | status |
|---|---|---|
| `AuditSink` trait; `FileAuditSink` (`flock`, `write`+`sync_data` before `Ok`, partial write rolled back, poisoned on an unknowable failure, torn tail refused unless explicitly repaired, `0600`/`0700`, dir `fsync`) | `computer-audit` | enforced+tested |
| `HttpAuditSink` (canonical JSON, Standard Webhooks/Svix signature, bounded `std::net` client, no vendor SDK) | `computer-audit` | enforced+tested against a local receiver and the reference receiver; **not** against the production service; `http://` and `https://` (see TLS below) |
| Signed anchors: C2SP signed-note, tlog-checkpoint shaped, Ed25519, own previous-anchor chain | `computer-audit::anchor` | enforced+tested (including the published Go `note` test vector) |
| `AnchorSink`: `FileAnchorSink` (refuses a location inside the audit directory), `HttpAnchorClient` (`HttpAnchorSink`) | `computer-audit` | file: enforced+tested; HTTP: enforced+tested against a local receiver |
| `KeyProvider`: `FileKeyProvider` (development), `KleisKeyProvider` (seed unsealed from `kleis` into memory), `RemoteKeyProvider` (key in `computer-audit-signer`, another process or uid) | `computer-audit::{keys,kleis,signer}` | enforced+tested; kleis against a live `kleis serve` built from the checkout, the signer across a real uid boundary (root only) |
| `TrustSet`: pinned keys with validity windows, revocation times and signed rotation notes (`RotationNote`); `verify`, the receiver and gateway recovery use it; CLI `--trust`, `rotate`, `trust` | `computer-audit::trust` | enforced+tested |
| `TlsHttp` / `AutoHttp`: rustls (ring) client for `https://` sinks, private CA bundle and/or system roots, optional SPKI pin | `computer-audit::tls` | enforced+tested against a local TLS server with a throwaway PKI |
| `computer-audit-receiver`: reference receiver (auth, idempotent by seq+content, gap/conflict answers, anchors checked on arrival, full verification when sealed) | `computer-audit::receiver`, bin | enforced+tested end to end; it is a reference, not the production audit-chain service |
| `computer-audit-signer`: signs only canonical anchor notes that continue what it signed before, with its own clock as the time authority | `computer-audit::signer`, bin | enforced+tested |
| `DurableAudit`: the hook the Computer calls; anchors on the first event, every transition/token revocation, every N events, on an interval, and a final sealing anchor | `computer-audit::pipeline` | enforced+tested |
| `Replicator`: tails the local files to the HTTP sinks; local log is the outbox; persists its acknowledged position (resumes after a restart), bounds batches by events and bytes, jittered backoff, starts over when the receiver says it lost data | `computer-audit::replicator` | enforced+tested (receiver outage, restart, receiver amnesia, different history, bounded batches) |
| `verify_with_anchor` and `computer-audit verify` | `computer-audit::verify`, bin | enforced+tested (matrix below) |
| Crash recovery (`recover_and_seal`, `recover_directory`) with typed `TamperSuspected` and a persistent quarantine | `computer-audit::recover` | enforced+tested |
| Gateway wiring: `audit` config, recovery at start (`on_tamper`: `refuse` or `quarantine`), a Computer is not started if its audit cannot be made durable, Computers close if it stays broken | `computer-gateway`, `computer-session` | enforced+tested |

## Log format

One header line, then one JSON `Event` per line (`computer-takeover`'s type, unknown fields rejected):

```text
{"v":1,"kind":"computer-audit-log","context":"<computer id>"}
{"seq":0,"at_ms":0,"op":"create","outcome":"applied","from":"agent_control","to":"agent_control","epoch":1,"actor":"system","detail":"created","prev":"<genesis>","hash":"…"}
```

There is no per-line checksum: every field of an event is covered by its chain hash, so a flipped bit either
breaks the JSON (reported with its byte offset) or breaks the chain (reported by event index). The header's
`context` is covered because the Computer id is hashed into the chain's genesis digest. `at_ms` is the arbiter's
per-process monotonic clock; after a restart it is floored at the previous process's last reading so the chain's
"time never goes backwards" rule holds. Wall-clock time is in the anchors.

Durability contract (mirrors `kleis`'s `kvlog`): every append is `write` + `sync_data` before it returns; a record
that returned `Err` is not in the file (the partial write is truncated away) or the sink is **poisoned** and
refuses everything, because after a failed `fsync` the kernel's view is unknowable. A torn final record (a crash
mid-append) is refused by `open` with a typed error naming the byte offset; `open_repairing` removes **only** that
fragment, after writing `<log>.repair-report` (length and SHA-256 of what was dropped, never its content). Damage
anywhere else is never repaired.

## Anchor format and how it maps to the platform's audit-chain

An anchor is a [C2SP signed note](https://c2sp.org/signed-note) whose text has the shape of a
[tlog-checkpoint](https://c2sp.org/tlog-checkpoint):

```text
ptyktos.computer-audit.v1/<computer id>      origin
<size>                                       events covered (head seq + 1)
<base64 chain head digest>                   32 bytes
anchor <n>                                   position in this Computer's anchor series, from 0
epoch <fencing epoch at the head>
state <arbitration state at the head>
time <wall clock, ms>
trigger <periodic|every-n|transition|final>
prev <base64 SHA-256 of the previous anchor's text, or ->
max-unanchored <n>                           the writer's promise about the window behind this anchor

— computer-audit-anchor <base64(4-byte key id || Ed25519 signature)>
```

The key encoding is the C2SP one (`name+<8 hex>+base64(0x01 || public key)`), identical to `bedrock`'s
`bindings::signed_note`; the test suite signs the published Go `x/mod/sumdb/note` example with the published key and
reproduces its exact bytes.

**Relationship to the platform audit-chain** (`hosting-runtime/crates/audit-chain-verifier`): that crate chains
per-tenant `audit_rows` as `row_hash = sha256(prev_hash_bytes || canonical(payload))` and keeps a verifier *cursor*
(`audit_chain_checkpoints`: tenant, last row id, last row hash). It has no **signed** checkpoint, so there was no
format to reuse; the nearest existing one is `bedrock`'s signed-note/tlog-checkpoint, which is what the anchor is.
Differences, stated plainly:

* The head digest is the head of a *linear* chain, not an RFC 6962 Merkle root (hence the versioned origin). The
  Computer's chain is a different chain from the tenant's `audit_rows` chain; they are not merged.
* Audit batches are shipped as canonical JSON (keys sorted, no whitespace: the form `canonical_payload` hashes), so
  a receiver can store each event as an `audit_rows` payload and chain it itself. The CreatureGRC bridge wants
  `decision_id` and `tenant_id` at canonical paths: a batch carries `tenant` (optional) but **no `decision_id`**.
  Mapping events to findings is **documented-only**.
* Production target: the audit-chain service accepts `POST` of a signed note (verifying the signature against the
  Computer-audit key), stores it append-only, answers `409` for a different note with the same sequence number,
  and serves them back. That service endpoint is **not built**; the client side is.

## Policy

Defaults (`audit.*` in the gateway config): anchor after the first event, immediately after every control
transition and token revocation, after 64 unanchored events, and at least every 30 s while there are unanchored
events; the final anchor is written when the Computer closes. `max-unanchored` is `every_n_events` plus 32.

**The window.** Events after the newest anchor are not protected until the next one. The policy bounds the window
(transitions are anchored at once; refusals are bounded by the arbiter at 16 per epoch); the verifier fails when
more than `max-unanchored` events sit behind the newest anchor. For zero window set `anchor_every_events` to 1.
`events_after_the_newest_anchor_are_not_protected…` pins this limit in a test so nobody believes otherwise.

## Trust domains and keys

* **The signing key must not be where the log is.** `FileKeyProvider::load` refuses a key file readable by others
  and a key inside the audit or anchor directory. A development key still lives in the gateway's memory, so it
  protects against an attacker who can write the audit directory (a compromised workload, a restored backup, an
  operator with disk access), not against one who owns the gateway process.
* **`kleis` (`key_kleis`).** `kleis` has no signing operation: it stores secrets sealed at rest (`sec`/`seal`) and
  returns them over a Vault-KV-shaped wire to a holder of a tenant root token. `KleisKeyProvider` therefore
  *unseals the Ed25519 seed into the gateway's memory once at start* (transient copies zeroized). That removes the
  key from the gateway's disk and config and makes it revocable by rotating the token; it does **not** protect
  against whoever can read the gateway's memory (same uid with `ptrace`, a core dump, swap). The token file must
  not lie inside the audit or anchor directories.
* **A signer process (`key_signer`).** The real boundary: `computer-audit-signer` holds the key in another process
  and, in a deployment, another uid; the gateway holds a shared secret and the signer's public key. Requests and
  replies carry HMAC-SHA256 over a nonce and timestamp (replay, stale and swapped messages are refused; a squatter
  on the socket cannot forge a reply). The unix socket answers only listed peer uids (`SO_PEERCRED`). The signer
  is not a signing oracle: it signs only canonical anchor notes that continue the last anchor it signed for that
  Computer (next sequence number, matching previous-anchor digest, nothing after a seal), refuses a *different*
  anchor for a sequence number it already signed (`equivocation`: a rolled-back gateway cannot get a second
  history signed), and refuses anchors whose time is more than `max_skew` from **its own** clock, so a compromised
  gateway cannot obtain back-dated signatures. The price: if the signer signed anchor *n* and the gateway died
  before storing it, the replacement for *n* is refused until an operator runs `computer-audit-signer reset-state`
  (or `allow_reissue_latest` is set). A dead or hung signer costs one timeout, then a circuit breaker fails fast;
  the pipeline reports `Degraded` and after `fail_grace` the Computer closes: **no signer, no Computer**.
* **Rotation and revocation (`trust_list`, `computer-audit rotate|trust`).** A `RotationNote` is a signed note, signed
  by the old key, naming the new key, the instant it takes over and a grace period. A verifier that pins only the
  oldest key and is given the notes derives the rest, in any order; a note counts only if its signer is trusted and
  unrevoked at its effective time. Keys may carry `valid_from`/`valid_until`/`revoked_at`; an anchor signed outside
  its key's window fails with `anchor_key_revoked|expired|not_yet_valid` (exit 12). Limits: the time checked is
  the one the *signer* wrote into the anchor, so a thief of a key can write any time into what they sign; what
  stops them is the chain (anchors never go backwards, a forged parallel series is caught by the receiver's and the
  witness's copies) and, with the signer process, the signer's own clock. Choose a revocation time as the moment of
  the last anchor you still believe. Revoking a key does not revoke keys derived from it: revoke those as well. The
  gateway refuses to start if its signing key is not in the trust list.
* **The anchor store must be in a different trust domain**: another host, or a volume that a restore of the log's
  volume does not rewind, or the platform's audit-chain service. The gateway warns when both directories share a
  device. `FileAnchorSink::open_outside_of` refuses a location inside the audit directory. Same-volume anchors
  survive a *selective* attack on the log but not a volume restore.
* **Whoever holds the log, the anchors and the key** can forge a consistent history. That is out of scope for any
  signature scheme.

## Verification

`verify_with_anchor(log, anchors, options)` checks, in this order, and reports the first failure with the evidence:

1. the log's chain (`verify_chain`: hashes, links, contiguous sequence numbers, state continuity, monotone time,
   epoch discipline);
2. every anchor: signed by a trusted key, names this Computer, has the next sequence number, links to the previous
   anchor's digest, never moves size, epoch or time backwards, nothing after a final anchor;
3. the log against the anchors: at least as long as each says, and the event at each anchored size carries exactly
   the anchored head, epoch and state;
4. the seal: after a final anchor the log ends, at that size, in the `Close` event, with nothing after it;
5. staleness: at most `max-unanchored` events behind the newest anchor;
6. the witness (optional): the `(anchor seq, digest)` a previous verification saw is still in the series.

### Tamper matrix

"Proven" means a test fails if the check is removed (see "Mutation checks"). Test names are in
`src/crates/computer-audit/tests/{tamper,recovery,cli}.rs` unless noted.

| case | detected as | exit | status |
|---|---|---|---|
| tail of a sealed log cut off | `log_shorter_than_anchor` | 11 | proven (`cutting_the_tail_off_a_sealed_log…`) |
| log cut back to before the last anchor, at every length | `log_shorter_than_anchor` | 11 | proven (`…at_every_length`) |
| tail cut mid-record | torn tail, then `log_shorter_than_anchor` | 11 | proven |
| tail cut **after** the newest anchor (the window) | **not detected** | 0 | documented and pinned by a test |
| events reordered / one removed / one duplicated | `log_chain_broken` | 10 | proven |
| gap in event sequence numbers | `log_chain_broken` (sequence/link) | 10 | proven |
| events from another Computer spliced in, or a foreign suffix | `log_chain_broken` | 10 | proven |
| a whole valid alternative history (all hashes recomputed), or a fork at an anchor | `anchor_head_mismatch` / `anchor_state_mismatch` | 14 | proven |
| every single-bit flip of log and anchors (one bit per byte) | never verifies as a different record | ≠0 | proven (`a_flipped_bit_never_yields…`) |
| anchor signed by the wrong key; a whole series re-signed by the attacker | `anchor_signature` | 12 | proven |
| anchor edited in place | `anchor_signature` | 12 | proven |
| anchors of another Computer used, or spliced into the series | `anchor_wrong_computer` | 12 | proven |
| anchors reordered / repeated | `anchor_gap` / `anchor_out_of_order` | 13 / 12 | proven |
| a gap in anchor sequence numbers (middle anchor deleted) | `anchor_gap` | 13 | proven |
| all anchors deleted, or the file missing | `no_anchors` | 13 | proven |
| newest anchors deleted while the log keeps growing | `stale_anchors` once the window is exceeded | 13 | proven |
| newest anchors **and** the log tail rolled back together | `anchor_rollback` **only with the witness** | 13 | proven with `--witness`; without it this is a valid shorter history and is **not detected** (documented) |
| final anchor deleted | `not_sealed` with `--require-sealed`; otherwise a note | 15 | proven |
| records appended after the seal / anchor after the final anchor | `seal_violation` / `anchor_after_seal` | 11 / 12 | proven |
| anchor file's last line torn (looks like a deleted final anchor) | tolerated as a crash artifact; reported `sealed=false`, refused with `--require-sealed` | 0 / 15 | proven |

The witness (`--witness FILE`) is the ratchet that closes the consistent-rollback case: the first run stores the
newest anchor it saw; later runs require it to still be in the series. Keep it where neither the Computer nor the
log's operator can rewrite it. The off-box anchor receiver gives the same protection continuously.

### CLI

```text
computer-audit verify <log> <anchors> --pubkey <KEY|@FILE|FILE> [--pubkey …] [--witness FILE]
                      [--require-sealed] [--max-unanchored N] [--computer ID] [--json]
computer-audit keygen <private-key-file> [--name NAME]      # prints the public key; the file is 0600
computer-audit pubkey <private-key-file>
```

| exit | meaning |
|---|---|
| 0 | verified |
| 2 | usage error (including: no `--pubkey`: anchors mean nothing without a key you trust) |
| 3 | an input could not be read, or a key is malformed (a *missing anchor file* is not this: it is 13) |
| 10 | chain broken or a record unreadable |
| 11 | log shorter than an anchor or a seal says |
| 12 | anchor forged, foreign, reordered, regressed or broken |
| 13 | anchors missing, skipped, stale, or rolled back |
| 14 | a valid anchor contradicts the log |
| 15 | consistent but not sealed (`--require-sealed`) |

## Crash recovery

At start the gateway runs `recover_directory` over every record found under the audit **or** the anchor directory:

* a torn final record is removed (with a report); the log is verified against its anchors;
* **if the log is shorter than the newest anchor, or contradicts one, or the log is gone while anchors exist,
  recovery returns `AuditError::TamperSuspected` (typed, with the `VerifyError` evidence), appends nothing, publishes
  nothing, and writes `<log>.quarantined`.** The marker makes the refusal survive restarts: the next recovery
  returns `Quarantined` even if someone "fixes" the log. An operator investigates and removes the marker;
* otherwise the record is sealed: a `Close` event (`recovered_after_restart`) if the log lacked one, then the final
  anchor. A record that already ends in `Close` only gets its missing final anchor;
* `audit.on_tamper`: `refuse` (default) makes the gateway exit non-zero listing the suspects; `quarantine` starts
  anyway, with those records untouched.

A Computer does not survive a restart (its processes are reaped), so "resume" means "seal"; `DurableAudit::resume`
exists for a pipeline positioned at the end of a verified record. Records are never extended after the seal.

## Failure policy

* The first record is durable (and anchored) before a Computer is returned; if that fails the Computer is not
  started and its desktop is torn down (`503 audit_unavailable`).
* Transitions are flushed under the Computer's lock before the call returns (one local `fsync`, about a
  millisecond). Refusals, timeouts and anything recorded by an input path are flushed by the next 250 ms tick at
  the latest.
* A failing sink leaves events in memory and retries (`degraded`, visible in the status endpoint). After
  `fail_grace_secs` (60) the Computer closes (`audit_unavailable`). Independently, the arbiter refuses transitions
  once its bounded in-memory log is full (`audit_full`); closing still works.
* Network sinks never run under the lock: the replicator reads the local files from its own thread.

## HTTP receivers (contract)

```text
POST <audit_url>    {"computer":"<id>","events":[…],"first_seq":N,"tenant":"<t>"}   canonical JSON
                    webhook-id: <id>:<first_seq>   webhook-timestamp   webhook-signature: v1,<base64 HMAC-SHA256 of "{id}.{ts}.{body}">
                    2xx stored (a re-sent identical batch must also be 2xx) · 409 different events for these seqs (never retried)
                    408/425/429/5xx retry · other 4xx refused
POST <anchor_url>   the signed note, text/plain; Idempotency-Key: <id>/<seq>
                    2xx stored · 409 a different note has this seq · the receiver should verify the signature and store append-only
```

The signature matches an independent HMAC computation and the `svix-wire` wire contract. The reference receiver
(`computer-audit-receiver`, `receiver.rs`) adds: `409 {"error":"gap","expected":N}` when it holds fewer events than
the batch assumes (the sender starts over from the beginning; the receiver skips what it has), `409 conflict` plus an
`ALARM` file for a different event at a held sequence number, `425` for an anchor whose events have not arrived,
`409 contradicts_log` for a signed anchor that disagrees with the stored events, `422 key_revoked|key_expired|…`
for keys outside their window, and a full `verify_with_anchor` when the sealing anchor arrives
(`GET /v1/verify?computer=ID` runs it on demand).

**TLS.** `TlsHttp` (rustls, `ring` provider, TLS 1.2/1.3) always verifies chain and name. Trust anchors are the
configured CA bundle and/or the system roots; the public Mozilla list is deliberately not bundled. An optional SPKI
pin is checked in addition to the chain. The handshake completes before any request byte is sent; plain HTTP on a
TLS port is a handshake error; redirects are not followed; secrets in URLs are refused. No client certificates (the
receiver authenticates the gateway by bearer token and webhook signature). The platform's `safe-fetch` (async
`reqwest`, private-address filtering, DNS pinning) is **not** linked here: the sinks need only an `HttpTransport`,
and a `SafeFetchTransport` adapter in `hosting-runtime` would replace `AutoHttp` without touching a sink.

## Not built / honest limits

* **Power loss** is tested on a loop-mounted ext4 image (`tests/powerloss.rs`, root only, at most 48 MB): the writer
  is stopped, the loop device's backing file (the blocks the filesystem has actually written, not its page cache)
  is copied, the copy is mounted (journal replay) and checked: every acknowledged event and anchor is there, the
  chain and the anchors verify. A control writer that never syncs loses its data in the same experiment, so the
  method can see loss. What it is not: a device that reorders or drops writes it acknowledged (`dm-flakey` and
  `dm-log-writes` are not available in the sandbox), and it covers ext4 only.
* One log file per Computer, no rotation (a Computer lives at most 24 h).
* The audit endpoint reads the log under the Computer's lock; use the files and the CLI for large records.
* Shipping: the replicator persists its acknowledged position per Computer (default `ship.state` next to the log;
  advisory: a state that does not match the log is ignored and everything is re-sent, which receivers tolerate). A
  record sealed locally but not fully shipped before a crash is shipped again after the next start only if
  recovery sees it (sealed records are re-queued by `recover`); there is no separate `reship` command.
* Not built: the production audit-chain service endpoint (the reference receiver stands in), an `hosting-runtime`
  `safe-fetch` transport adapter, client TLS certificates, and multi-node receivers.
* Cargo note for contributors: worktrees that share one `CARGO_TARGET_DIR` and have the same crate layout collide
  on first-party artifacts; `cargo clean -p computer-takeover -p computer-session` clears a stale mix.

## Tests

See the tables above for the tamper matrix. Beyond it: `src/crates/computer-audit/tests/crash.rs` runs a writer
process and `kill -9`s it mid-append (the log reopens with every acknowledged record and a valid chain), `kill -9`s
a process in the middle of a single multi-megabyte `write` (real torn tails; in the recorded runs 6 of 6 kills left
one, and repair removed it), races threads and processes for the lock, and runs a writer under `RLIMIT_FSIZE` so the
kernel itself fails the write partway (the partial record is rolled back). ENOSPC during an append or an anchor
publish, a failed rollback and a failed `fsync` are injected in unit tests. `src/crates/computer-gateway/tests/audit_e2e.rs`
drives all of it through a live gateway, including the binary's start policy. `audit_backends.rs` does the same for the
key sources (signer, live kleis), a rotation with a trust list, and `https://` shipping to the reference receiver.
`tests/{rotation,tls,signer,kleis,receiver,powerloss}.rs` in `computer-audit` cover the pieces above.

### Mutation checks

Security-critical checks were disabled one at a time (a one-line edit each) and the relevant suites run; a check
counts as pinned only if some test then fails. 17 mutations:

| mutation | result |
|---|---|
| verify: tail-truncation check removed | killed |
| verify: anchor signature not checked | killed |
| verify: anchored head not compared | **survived the first time**; added `one_event_edited_with_every_later_hash_recomputed…`; killed |
| verify: previous-anchor link not checked | **survived the first time**; added `a_validly_signed_anchor_with_a_broken_previous_link…`; killed |
| verify: anchor sequence gap not checked | killed |
| verify: foreign-Computer anchor not checked | killed |
| verify: witness rollback ignored | killed |
| verify: stale anchors ignored | killed |
| verify: no-anchors accepted | killed |
| verify: seal need not end in `Close` | **survived the first time**; added `a_sealing_anchor_over_a_log_that_does_not_end_in_close…`; killed |
| anchor sink: conflicting same-sequence anchor accepted | killed |
| recovery: tamper does not stop the sealing | killed |
| revoke: operator-scope check (Computer layer) removed | killed |
| revoke: token-liveness check removed | killed |
| gateway: revoke handler accepts any scope | **survives, deliberately**: the Computer layer refuses a non-operator token independently (the row above is killed), so the handler's scope list is a second, redundant layer with no observable effect while the first holds |
| sink: link to the durable head not checked | **survives, equivalent mutant**: the following `verify_segment` over `[last, new…]` rejects the same input |
| gateway: HTTP revoke does not wake the streams | killed |
