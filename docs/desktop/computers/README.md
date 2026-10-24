# Sandbox Computers with live-desktop takeover

A **Computer** is an isolated Linux desktop session that an AI agent drives. A human can **watch** it
live, **take over** the mouse and keyboard, and **hand it back**. At every moment exactly one party
may inject input, every change of hands is fenced and audited, and nothing a viewer sends can reach
the desktop unless the arbiter says so.

This is the first working slice, in Rust, end to end: one Xvfb desktop per Computer, started by the
gateway as a hardened process, streamed to a browser as RFB over WebSocket (noVNC speaks it
unmodified). The agent side is `at-spi2-cua`'s `x11-action` face, gated by the same arbiter.

Status labels used below, for every control:

* **enforced+tested**: the code does it and a test fails if it stops.
* **enforced-untested**: the code does it; no test pins it.
* **documented-only**: not done; the document says what would do it.

## Architecture

```text
 browser (noVNC, unmodified)          the platform proxy (not in this repo)
        │  wss://…/v1/computers/{id}/stream?token=…      authenticates the user, sets the tenant header,
        ▼                                                 terminates TLS, decides who may mint which token
 ┌────────────────────────────────────────────────────────────────────────────────────────────┐
 │ computer-gateway   (axum on hyper, tokio)                                                  │
 │   peer ∈ trusted proxies → rate limit → tenant header → Origin → token (scope, expiry)     │
 │   REST: create · status · delete · tokens (mint/list/revoke) · takeover · handback · agent │
 │         resume/guard · revoke · suspend · audit                                            │
 │   WS:   binary frames ⇄ in-process pipe ⇄ computer-rfb::serve                              │
 │         every 1 s: re-check token + Computer; pings; idle cut-off; bounded everything     │
 └──────────────┬──────────────────────────────────────────────────────────────┬──────────────┘
                │ GatedSink (per-connection input rate limit)                  │ FrameSource
                ▼                                                              ▼
 ┌──────────────────────────────── computer-session ─────────────────────────────────────────┐
 │ ComputerManager: tenant-scoped registry, admission limits, tick (timeouts)                │
 │ Computer  ── ONE LOCK ──  Takeover (arbiter) + human InputSink + TokenStore + audit log    │
 │   AgentHandle::guarded(f)  ← x11-action InputGate (agent actions run under the same lock)  │
 │ LocalXvfbBackend: private session dir 0700 · cookie · hardened child processes · Landlock  │
 └──────────────┬──────────────────────────────────────────────────────────────┬──────────────┘
                │ computer-takeover (pure state machine, fencing epochs,       │ computer-x11
                │ SHA-256 hash-chained audit log)                              │ Xvfb launcher, GetImage+XDamage, XTEST
                ▼                                                              ▼
        (no I/O, no clock, no unsafe)                                   Xvfb :N  ←  workload (agent's apps)
```

### Crates

| crate | what it is | unsafe |
|---|---|---|
| `computer-takeover` | the arbitration state machine, fencing tokens, hash-chained audit, the `AuditHook` seam (no I/O) | none (`forbid`) |
| `computer-audit` | durable audit: `fsync`ed append-only log, signed external head anchors, verifier + `computer-audit` CLI, crash recovery, HTTP shipping ([audit.md](audit.md)) | none (`forbid`) |
| `computer-rfb` | server-side RFB 3.8 (Raw, ZRLE, DesktopSize), bounded parser, in-process test client; no display dependency | none (`forbid`) |
| `computer-x11` | Xvfb launcher, `FrameSource` (GetImage + XDamage), `InputSink` (XTEST, keysym→keycode) | none (`forbid`) |
| `computer-session` | `ComputerBackend`/`Instance`, `LocalXvfbBackend`, capability tokens, `Computer`, `ComputerManager`, OCI config generator/auditor | one `pre_exec` hook in `harden.rs` (`#[expect(unsafe_code)]`, justified in the module) |
| `computer-gateway` | the HTTP/WebSocket service, `computer-probe` test workload | none (`forbid`) |
| `x11-action` (existing) | gains an optional `InputGate` and `from_connection`; unchanged without a gate | n/a |

## Wire protocol

All REST bodies are JSON, at most 16 KiB. Every response carries `Cache-Control: no-store`,
`X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer`. Errors are
`{"error": "<code>"}` and never echo input.

**Headers the platform proxy supplies.** `X-Ptyktos-Tenant: <tenant>` (the header name is configurable) on every
request except `/healthz`. The gateway trusts it only from a configured trusted-proxy address; any
other peer gets `403 untrusted_peer`. `X-Forwarded-For` is read (rightmost entry) only from that peer, to
rate-limit by client address. The tenant is never taken from the path, query or body.

| method and path | auth | does |
|---|---|---|
| `POST /v1/computers` | tenant | create. Body (all optional): `width`, `height`, `workload` (a configured preset name), `max_lifetime_secs`, `idle_timeout_secs`. `201` with the status. The caller cannot supply a program or arguments. |
| `GET /v1/computers/{id}` | tenant | status: state, epoch, holder token id, size, remaining lifetime, workloads, **isolation tier**, hardening report (including whether Landlock is actually enforced), audit event count |
| `DELETE /v1/computers/{id}` | tenant | close: kills every process, removes socket and files |
| `POST /v1/computers/{id}/tokens` | tenant | mint a capability token `{scope: view|control|operator|agent, ttl_secs}`; shown once; TTL clamped to the configured maximum |
| `GET /v1/computers/{id}/tokens` | `operator` token | list this Computer's tokens: id, scope, `revoked`, `expires_in_ms`. Never a secret or a hash. Revoked tokens stay listed until they would have expired |
| `DELETE /v1/computers/{id}/tokens/{token_id}` | `operator` token | revoke one token. Idempotent: `200 {"outcome": "revoked"|"already_revoked"|"unknown"}`. Audited once (`token_revoked`). Takes effect on open streams at once (push), and hands control back if it was the holder's. `token_id` is 16 lower-case hex digits, otherwise `400 bad_token_id` |
| `POST /v1/computers/{id}/tokens/revoke-all` | `operator` token | revoke every live token except the caller's own, unless `{"include_self": true}`. `200 {revoked: [ids], count}` |
| `POST /v1/computers/{id}/agent/resume` | `agent` token | the agent asks to resume after a handback (or learns the current grant): `{epoch, state}`; `409 human_holds` while a human has control; audited with the credential's id |
| `GET /v1/computers/{id}/agent/guard[?epoch=N]` | `agent` token | may the agent inject right now with epoch `N` (default: the current one)? `{may_inject, reason, state, epoch, presented_epoch}`. A snapshot: it records nothing, and the decision under the Computer's lock at injection time stays authoritative |
| `POST /v1/computers/{id}/takeover` | `control` token (Bearer) | human takes control; `{reason}`; returns `{epoch, state, hard_deadline_ms}` |
| `POST /v1/computers/{id}/handback` | `control` token | holder hands control back; the agent must re-sync |
| `POST /v1/computers/{id}/revoke` | `operator` token | removes the human holder (→ handback) |
| `POST /v1/computers/{id}/suspend`, `/unsuspend` | `operator` token | freeze (nobody may inject) / lift (→ handback) |
| `GET /v1/computers/{id}/audit` | `operator` token | the hash-chained log (durable part plus not-yet-flushed), its head digest, the chain context, `durable`, and the newest anchor |
| `GET /v1/computers/{id}/stream?token=…` | `view` or `control` token (query) | WebSocket upgrade; sub-protocol `binary`; RFB in binary frames |
| `GET /healthz`, `GET /metrics` | none / trusted peer | liveness; Prometheus text |

Status codes: `401` for every token problem (missing, malformed, unknown, wrong secret, expired,
revoked, wrong scope, wrong Computer: one answer, no oracle); `404` for a Computer that does not exist
**for the tenant** (including another tenant's); `409` when the arbiter refuses (`reason` is a stable
code such as `already_held`, `not_holder`, `suspended`); `410` closed; `413`/`408` body too large or
too slow; `429` a rate or concurrency limit; `403` untrusted peer or disallowed Origin; `503 audit_unavailable` a
Computer was not started because its audit could not be made durable. Bodies must be JSON **objects**
(an array is `400`), and two `Authorization` headers are `401`.

**Stream.** `computer-rfb` speaks RFB 3.8 (3.7 and 3.3 handshakes are tolerated), security type **None only**, which is
acceptable because the gateway authenticates before it bridges: by the time bytes reach the RFB code
the peer, tenant, Origin, token and limits have been checked, and a revoked token ends the stream
within `reauth_interval_ms` (1 s). Pixel format: 32 bpp true colour, depth 24, 8 bits per channel,
any channel order and either endianness; every other format ends the connection. Encodings: Raw, ZRLE
(one connection-long zlib stream, 64×64 tiles: solid, packed palette, RLE, palette RLE, raw),
DesktopSize. Updates are incremental: changed 64×64 tiles against what the client already has,
coalesced into horizontal runs, at most `max_fps` per second, driven by XDamage hints when the display
has them. `ClientCutText` is read and dropped (at most 64 KiB, otherwise the stream ends); the server
never sends clipboard data. Unknown message types, more than 128 encodings, extended-clipboard
lengths and oversized fields end the stream.

## Scopes and who may do what

| scope | watch | inject input | take over / hand back | revoke / suspend / audit / manage tokens | resume / guard |
|---|---|---|---|---|---|
| `view` | yes | **never** (dropped server-side, audited as `view_only`) | no | no | no |
| `control` | yes | only while it holds the takeover, with its fencing epoch | yes | no | no |
| `operator` | no stream | no | no | yes | no |
| `agent` | no stream | no (the agent injects through its own gated actuator; this token only synchronises it) | no | no | yes |

A token has exactly one scope, is bound to one Computer and one tenant, and expires. `view` in noVNC's
client-side `viewOnly` setting is a convenience; the server enforces it regardless.

## Arbitration

```text
 AgentControl ──request_takeover──▶ HumanControl ──release / force_revoke / idle / max duration──▶ Handback
      ▲                                                                                              │
      └────────────────────────────────── agent_request_resume ◀────────────────────────────────────┘
 any live state ──suspend──▶ Suspended ──unsuspend──▶ Handback        any live state ──close──▶ Closed
```

* **Fencing token.** Every transition bumps a `u64` epoch. An injector presents the epoch it was granted;
  any other epoch is refused. A slow agent action issued before a takeover is refused after it. The
  epoch rises exactly when the state changes, never falls, and the log verifies this.
* **Handback is not control.** After the human releases, nobody may inject until the agent calls
  `resume` (it must re-observe first: the human changed the desktop).
* **Atomicity.** The decision and the injection happen under one lock, together with every
  transition. A takeover cannot land between an authorisation and its keystroke
  (`a_takeover_cannot_land_between_an_authorisation_and_its_injection`).
* **Stuck keys.** Whenever the human stops holding control (handback, revoke, timeout, suspend,
  close, token revoked or expired), everything they had pressed is released.
* **Timeouts.** A takeover ends after `takeover_idle_timeout` without input (default 5 min) or
  `max_takeover` (default 30 min), evaluated lazily on every authorisation, so an expired takeover is
  refused even if no timer ran.
* **Audit.** Every transition and every (rate-limited) refusal is appended to a SHA-256 chain bound to
  the Computer id. Verify with `computer_takeover::verify_chain`. The log detects edits, removals,
  reordering and splicing, and impossible histories even when hashes are recomputed. **Truncating the
  tail is only detectable against an externally anchored head digest.** With the gateway's `audit` section
  configured, the chain is made durable and **anchored**: signed head checkpoints are published to a store in
  another trust domain on every transition, every N events and on a timer, and a final sealed record + anchor is
  written when the Computer closes. `computer-audit verify` checks a log against its anchors with only the
  public key. See [audit.md](audit.md). Without the `audit` section the log is in memory only.

## Isolation, honestly

`LocalXvfbBackend` is the **process** tier. The status endpoint says so
(`"isolation": {"tier": "process", "shared_kernel": true, "network_isolated": false, "pid_isolated": false}`).
It follows the `hosting-core` trust-class ideas where a process can: no capabilities gained
(`no_new_privs`), a data area the workload cannot execute from (Landlock grants write but not execute on the
session's home and tmp), a private per-session directory, egress is **not** denied (that needs a network
namespace). It is suitable for a developer's machine or a single-tenant host. Untrusted tenant code needs the
micro-VM tier (see "Not done").

## Threat model

| # | abuse case | control | status |
|---|---|---|---|
| 1 | forge the tenant header from the network | header trusted only from `trusted_proxies`; others get 403 | enforced+tested (`a_peer_that_is_not_the_platform_proxy_is_refused_outright`) |
| 2 | reach another tenant's Computer by id | every lookup is `(tenant, id)`; foreign = 404, indistinguishable from absent | enforced+tested (`the_wrong_tenant_sees_nothing…`, `another_tenants_computer_does_not_exist`) |
| 3 | tenant taken from path/body | not read from there; unknown body fields rejected | enforced+tested |
| 4 | guess or brute-force a token | 256-bit CSPRNG secret + 64-bit id; per-address rate limits | enforced+tested (format, rate) |
| 5 | steal tokens from memory or a log | only `SHA-256(domain‖computer‖secret)` stored; `Debug` redacts; tokens never logged or in metrics | hash-only and metrics: enforced+tested; log hygiene: enforced-untested |
| 6 | timing side channel on token compare | constant-time compare (`subtle`), dummy work for unknown ids | enforced-untested (no timing measurement) |
| 7 | replay a token on another Computer or tenant | hash binds the Computer id; tenant checked | enforced+tested |
| 8 | token expires or is revoked while a stream is open | HTTP revocation wakes the Computer's streams at once (push); expiry and in-process revocation are caught by the re-check every `reauth_interval_ms`; close code 1008 | enforced+tested (HTTP revoke→close well under a second even with a 5 s re-check interval; timer path 0.94 s; expiry overshoot 55 ms) |
| 9 | view-only user sends input | scope enforced server-side per event; dropped and audited | enforced+tested, incl. real noVNC in Chromium |
| 10 | control token injects without a takeover | arbiter refuses (`agent_holds`) | enforced+tested |
| 11 | agent and human inject at once | one lock + one state machine; at most one authorised actor | enforced+tested (deterministic blocking test, 300 random sequences, oracle model check, concurrent stress) |
| 12 | slow/stale agent action after a takeover | fencing epoch | enforced+tested (also through the real `x11-action` face on Xvfb) |
| 13 | keys stuck after handback or disconnect | `release_all` on every transition away from the human | enforced+tested (mock and real X) |
| 14 | cross-site WebSocket from a malicious page | Origin allow-list, exact match, missing Origin refused unless configured; the token still decides | enforced+tested |
| 15 | oversized frames/messages/bodies | WebSocket frame 64 KiB, message 256 KiB, body 16 KiB; RFB parser bounded (≤ 516 B per message, cut text skipped unbuffered) | enforced+tested |
| 16 | malformed RFB | parser/decoder return errors; random-stream tests; no panic path (`unwrap`/`expect`/`panic` denied by lint) | enforced+tested |
| 17 | slowloris (headers, body) | hyper header-read timeout, body read timeout, buffer cap | enforced+tested |
| 18 | client that never reads | write timeouts on the stream and the RFB writer | RFB writer: enforced+tested; WebSocket write timeout: enforced-untested |
| 19 | connection, stream and request floods | per-address and total connection limits, per-computer/tenant/total stream limits, per-address token buckets, bounded tables | enforced+tested |
| 20 | input flood | per-connection token bucket (default 600/s); excess dropped, counted | enforced+tested |
| 21 | clipboard exfiltration/injection | server never sends clipboard; client text read and dropped | enforced+tested |
| 22 | workload reads host files or the gateway's secrets | Landlock: system dirs read/exec, session home/tmp read-write without exec, nothing else; environment scrubbed to an allow-list; descriptors above 2 close-on-exec | enforced+tested on this kernel (Landlock ABI 7). On a kernel without Landlock the report says `unavailable` and nothing pretends otherwise; `required` mode refuses to start (the refusal path itself: enforced-untested, no such kernel here) |
| 23 | workload gains privilege | `no_new_privs` | enforced+tested |
| 24 | workload exhausts CPU/memory/files | rlimits CPU, AS, NOFILE, NPROC, FSIZE, CORE | CPU kill and the values: enforced+tested. NPROC is per-uid in the kernel, so it is only a per-Computer bound under a dedicated uid. No disk quota, no cgroup: documented-only |
| 25 | workload network access / reaching other local services | none at the process tier | **documented-only**: needs a network namespace (OCI/micro-VM tier) |
| 26 | workload signals or stops other processes of the same uid (including Xvfb) | none at the process tier; the gateway can still close a wedged Computer (`terminator` kills without the lock) | wedge recovery: enforced+tested (mock); isolation: documented-only |
| 27 | workload escapes the process group with `setsid` and survives close | not prevented | documented-only (needs a cgroup or PID namespace) |
| 28 | gateway crashes and leaves processes | `reap_stale` at start, matching pid **and** start time so a recycled pid is never signalled | enforced+tested |
| 29 | other local users use the X display | Xvfb `-auth` with a fresh 128-bit cookie in a 0600 file inside a 0700 directory; `-nolisten tcp` | cookie and flags: enforced+tested. The unix socket itself sits in the shared `/tmp/.X11-unix` (Xvfb hard-codes it) and Xvfb also listens on an abstract socket; the cookie is the only protection there |
| 30 | display-number collision or squatting | random number, existing socket/lock skipped, retry; range capped below 59535 (client libraries overflow `6000+n` above that) | enforced+tested |
| 31 | audit tampering | SHA-256 chain, context-bound, semantic checks | enforced+tested |
| 36 | audit log truncated, rewritten, reordered, spliced or rolled back after the fact | signed external head anchors + `verify_with_anchor`; recovery refuses a record shorter than its anchors (`TamperSuspected`, quarantine) | enforced+tested for every case in the matrix in [audit.md](audit.md). **Not covered:** events after the newest anchor (bounded window); a consistent rollback of anchors and log together without a witness; an attacker holding log, anchors and key |
| 37 | audit lost on a crash | `fsync`ed append-only log, torn-record repair, flock, poisoned-on-doubt; first record durable before a Computer starts; Computer closes if the sink stays broken | enforced+tested with real `kill -9` mid-write and real kernel write failures; **power loss: not tested** |
| 38 | a leaked token keeps working | `DELETE …/tokens/{id}`, `revoke-all`: operator scope, idempotent, audited, immediate on open streams (push) | enforced+tested (scope confusion, cross-tenant, replay, double revoke, revoke during stream, 20 racing revokes) |
| 39 | token listing leaks credentials | the listing carries ids, scopes, expiry and state only | enforced+tested |
| 40 | a remote agent injects over a stale grant | `agent/guard` reports the fencing epoch and state; the injection itself is still decided under the Computer's lock | the endpoint: enforced+tested. A *remote injection path* is not built, so over HTTP the guard is advisory (documented-only) |
| 32 | audit flooding | per-epoch cap on refusal records, fail-closed when full (transitions refused, close and timeouts still work) | enforced+tested |
| 33 | resources leak after hostile bursts | RAII guards for connections and streams | enforced+tested (fd count, slot counters) |
| 34 | a wedged display (a same-uid workload `SIGSTOP`s Xvfb) blocks the gateway | `is_closed` is lock-free; `tick` uses `try_lock` and closes a Computer whose injection has been stuck for 2 s; `close` kills the processes before taking the lock; the RFB server asks the display for its size off the async workers | enforced+tested (mock, and a real stopped Xvfb recovers in about 2 s). Until the tick fires, up to a few async workers can be parked in that Computer's injector: bounded, not eliminated |
| 35 | viewer stops asking for updates and the X event queue grows | damage hints drained every 250 ms while idle | enforced+tested |

## Verified against real software

* **noVNC 1.7.0 in Chromium 141** (`/opt/pw-browsers`), driven by Playwright, through a tiny Node reverse proxy that
  added the tenant header: connect with a `view` token, decode ZRLE pixels (colour and a red
  square checked on the canvas), `view` input dropped, `control` token takeover, a real browser click
  and key arrive at the X11 workload with the right coordinates and keysym, the viewer sees the
  workload repaint, handback silences the browser, deleting the Computer ends the session. 13/13
  checks. The harness is JavaScript and lives outside this repository (this repository takes no
  browser code); it was run by hand, not in CI.
* Real Xvfb for every X11 test (random display, private directory, cookie, killed on drop).

## What is NOT done

* **Micro-VM backend** (the tenant-grade tier). Only `oci::hardened_config`/`weaknesses` exist for the
  container tier (generates and audits a hardened OCI `config.json`); there is no backend that starts it.
  The follow-on is a `ComputerBackend` over `hosting-runtime`'s `sandbox-oci` and then the micro-VM lane.
* **Network isolation and egress policy** (needs a namespace; see row 25).
* **WebRTC, audio, a custom tile protocol** (the design agent suggests one for later).
* **Clipboard**: no server→client clipboard; client→server is dropped. A policy (per-tenant, audited) is open.
* **Recording** of sessions or of human input.
* **Persistence of Computers and tokens**: they live in memory; a gateway restart reaps sessions. The **audit** is
  durable and anchored when configured (see [audit.md](audit.md)); production anchoring to the platform's audit-chain
  service, a `kleis`/remote-signer key provider, `https://` sinks and power-loss testing are not done.
* **The agent over HTTP**: `agent/resume` and `agent/guard` exist (agent scope). The guarded *injection* is still
  in-process (`AgentHandle`, `x11-action` gate); a remote agent daemon has no endpoint to inject through, the guard
  is advisory for it, and the agent is not pushed a notification when a takeover starts (it polls the guard).
* **TLS** (terminated by the platform proxy), **cursor shapes** (noVNC draws its own), **client-initiated
  resize**, **Tight/H.264**.
* **AT-SPI**: the agent's perception (`atspi-perception`) was not run against these Computers: there is no AT-SPI bus
  launcher in the build environment. Only the `x11-action` XTEST face is exercised.
* `cargo deny` was not run (not installed here); `deny.toml` gained `BSD-3-Clause` and `Zlib` for `subtle`, `matchit`, `zlib-rs`.
