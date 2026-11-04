# Sandbox Computers with live-desktop takeover

A **Computer** is an isolated Linux desktop session that an AI agent drives. A human can **watch** it
live, **take over** the mouse and keyboard, and **hand it back**. At every moment exactly one party
may inject input, every change of hands is fenced and audited, and nothing a viewer sends can reach
the desktop unless the arbiter says so.

This is the first working slice, in Rust, end to end: one Xvfb desktop per Computer, started by the
gateway as a hardened process, streamed to a browser as RFB over WebSocket (noVNC speaks it
unmodified). The agent side is `at-spi2-cua`'s `atspi-perception::x11` face, gated by the same arbiter.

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
 │   WS:   binary frames ⇄ in-process pipe ⇄ computer-display::serve                              │
 │         every 1 s: re-check token + Computer; pings; idle cut-off; bounded everything     │
 └──────────────┬──────────────────────────────────────────────────────────────┬──────────────┘
                │ GatedSink (per-connection input rate limit)                  │ FrameSource
                ▼                                                              ▼
 ┌──────────────────────────────── computer-session ─────────────────────────────────────────┐
 │ ComputerManager: tenant-scoped registry, admission limits, tick (timeouts)                │
 │ Computer  ── ONE LOCK ──  Takeover (arbiter) + human InputSink + TokenStore + audit log    │
 │   AgentHandle::guarded(f)  ← atspi-perception::x11 InputGate (agent actions run under the same lock)  │
 │ LocalXvfbBackend: private session dir 0700 · cookie · hardened child processes · Landlock  │
 └──────────────┬──────────────────────────────────────────────────────────────┬──────────────┘
                │ computer-takeover (pure state machine, fencing epochs,       │ computer-display::x11
                │ SHA-256 hash-chained audit log)                              │ Xvfb launcher, GetImage+XDamage, XTEST
                ▼                                                              ▼
        (no I/O, no clock, no unsafe)                                   Xvfb :N  ←  workload (agent's apps)
```

### Crates

| crate | what it is | unsafe |
|---|---|---|
| `computer-takeover` | the arbitration state machine, fencing tokens, hash-chained audit, the `AuditHook` seam (no I/O) | none (`forbid`) |
| `computer-audit` | durable audit: `fsync`ed append-only log, signed external head anchors, verifier + `computer-audit` CLI, crash recovery, HTTP shipping ([audit.md](audit.md)) | none (`forbid`) |
| `computer-display` | server-side RFB 3.8 (Raw, ZRLE, DesktopSize), bounded parser, in-process test client; no display dependency | none (`forbid`) |
| `computer-display::x11` | Xvfb launcher, `FrameSource` (GetImage + XDamage), `InputSink` (XTEST, keysym→keycode) | none (`forbid`) |
| `computer-oci` | the container tier: an OCI-runtime backend (runc; crun/youki take the same bundle), cgroup limits, seccomp, per-Computer netns with deny-by-default egress, stale reaping | none (`forbid`) |
| `computer-session` | `ComputerBackend`/`Instance`, `LocalXvfbBackend`, capability tokens, `Computer`, `ComputerManager`, OCI config generator/auditor; process-tier hardening: kernel probe, Landlock plan, seccomp-bpf, cgroups, enforcement report | two audited spots: the `pre_exec` hook in `harden.rs` and one pointer-free `landlock_create_ruleset(NULL, 0, VERSION)` call in `kernel_caps.rs` (both `#[expect(unsafe_code)]`, justified in place) |
| `computer-gateway` | the HTTP/WebSocket service, `computer-probe` test workload | none (`forbid`) |
| `computer-microvm` | the micro-VM tier: `MicroVmBackend` over Firecracker (jailer), cloud-hypervisor or Kata; the host-guest vsock protocol; the in-guest agent; a strict fake VMM. See [microvm.md](microvm.md) | one narrow `unsafe` module for `AF_VSOCK` |
| `atspi-perception::x11` (existing) | gains an optional `InputGate` and `from_connection`; unchanged without a gate | n/a |
| `computer-display`, `computer-display::x11` (settings and viewports) | RandR resize, per-viewer views (crop, scale, fit, turn), ExtendedDesktopSize/SetDesktopSize, touch via a private extension; see [settings.md](settings.md) | none (`forbid`) |
| `computer-display`, `computer-display::x11` (latency work) | event-driven frame pipeline, MIT-SHM capture, token-bucket frame cap, adaptive encoding; per-hop numbers in [latency-pixels.md](latency-pixels.md) | none (`forbid`) |
| `atspi-perception::private_bus` | a private AT-SPI2 bus per Computer (session bus, launcher, registry in a 0700 directory) with leak-free teardown; see [`a11y.md`](a11y.md) | none (`forbid`) |
| `atspi-perception`, `mcp-server` (existing) | gain `connect_address`, an optional `ActGate` and `Toolbox::for_bus`, so perception and the MCP tools can target one Computer and AT-SPI actions obey the takeover; unchanged without them | n/a |
| `computer-takeover::input` (was `input-gate`) | the `InputGate` seam (moved from `atspi-perception::x11`, re-exported), multi-touch `TouchFrame`/`TouchSink`, and `TouchFence`, which cancels a gesture when its grant ends; no dependencies | none (`forbid`) |
| `computer-mobile`, `computer-mobile::perception`, `computer-mobile::action`, `computer-mobile::tools` | mobile Computers: kinds and device profiles, typed device operations and key table, a bounded uiautomator parser, gestures, and the agent's tools. See [mobile.md](mobile.md) | none (`forbid`) |
| `computer-mobile::adb`, `computer-mobile::scrcpy` | a typed adb command vocabulary with a strict fake server, and scrcpy 3.3 control and video pieces with a fake server; no shell string from callers | none (`forbid`) |
| `computer-android` | `AndroidBackend` over a device driver: a simulated phone for tests, an adb driver for real devices (tested against fake servers only) | none (`forbid`) |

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

**Stream.** `computer-display` speaks RFB 3.8 (3.7 and 3.3 handshakes are tolerated), security type **None only**, which is
acceptable because the gateway authenticates before it bridges: by the time bytes reach the RFB code
the peer, tenant, Origin, token and limits have been checked, and a revoked token ends the stream
within `reauth_interval_ms` (1 s). Pixel format: 32 bpp true colour, depth 24, 8 bits per channel,
any channel order and either endianness; every other format ends the connection. Encodings: Raw, ZRLE
(one connection-long zlib stream, 64×64 tiles: solid, packed palette, RLE, palette RLE, raw),
DesktopSize. Updates are incremental: changed 64×64 tiles against what the client already has,
coalesced into horizontal runs, at most `max_fps` per second sustained (a token bucket: after a quiet
moment up to `burst` = 3 updates go out back to back), woken by XDamage when the display has it.
See [latency-pixels.md](latency-pixels.md). `ClientCutText` is read and dropped (at most 64 KiB, otherwise the stream ends); the server
never sends clipboard data. Unknown message types, more than 128 encodings, extended-clipboard
lengths and oversized fields end the stream.

## Settings and viewports

Every setting of a Computer (display, viewport, stream, input, limits) is named, ranged and scoped in
[settings.md](settings.md). It can be given at creation or changed at runtime with
`PATCH /v1/computers/{id}/settings`; a change never loosens a hardening setting unless the Computer was
created with that key `adjustable`, and every change and refusal is audited.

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
It follows the `hosting-core` trust-class ideas where a process can:

* `no_new_privs`, a scrubbed environment, descriptors above 2 close-on-exec, rlimits, its own process group;
* **Landlock**, built from the kernel's ABI (system directories read/execute, the session's home and tmp
  read-write but never executable, the X socket, nothing else, and signals only inside the domain from ABI 6);
* **seccomp-bpf**, the platform syscall deny list (ptrace, mount, module loading, bpf, perf_event_open,
  userfaultfd, io_uring, keyrings, unshare/setns, namespace `clone`, packet/vsock/alg sockets, ...), on Xvfb
  and every workload;
* **cgroup limits** (memory, pids, cpu) per Computer when the host delegates cgroups, which also lets
  `destroy` kill members that left the process group.

Each of the three is governed by a mode: `off`, `best_effort` (use what the host offers, **report what it
does not**) or `required` (refuse to create the Computer, with a typed error and before any process exists).
The status carries `enforcement` with one entry per thing that is not enforced and a stable code; see
`OPERATIONS.md`. Egress is **not** denied (that needs a network namespace). The tier is suitable for a
developer's machine or a single-tenant host. Untrusted tenant code needs the micro-VM tier (see "Not done").

Known limits of the tier, all pinned by tests or stated in the rows below: the seccomp filter is a
**denylist** (a workload may use every syscall not listed); the default `desktop` profile allows
`memfd_create` and write+execute mappings, so fileless execution is possible; Landlock does not cover
anonymous memfds either way; root workloads keep their capabilities (the filter, not a capability drop, is
what stops `mount`).

`OciBackend` (crate `computer-oci`, [oci.md](oci.md)) is the **container** tier: its own user, pid, mount,
ipc, uts, cgroup and network namespaces, a read-only root, a per-Computer X socket directory, seccomp,
cgroup limits and no network interface but loopback by default. It still shares the host kernel, and its
status says so (`"tier": "container", "shared_kernel": true`). The gateway does not know which backend it has.

The **micro-VM** tier (crate `computer-microvm`, [microvm.md](microvm.md)) is the tenant-grade one: a separate guest
kernel behind KVM. It is built and tested without a booted guest (this build host has no `/dev/kvm`).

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
| 12 | slow/stale agent action after a takeover | fencing epoch | enforced+tested (also through the real `atspi-perception::x11` face on Xvfb) |
| 13 | keys stuck after handback or disconnect | `release_all` on every transition away from the human | enforced+tested (mock and real X) |
| 14 | cross-site WebSocket from a malicious page | Origin allow-list, exact match, missing Origin refused unless configured; the token still decides | enforced+tested |
| 15 | oversized frames/messages/bodies | WebSocket frame 64 KiB, message 256 KiB, body 16 KiB; RFB parser bounded (≤ 516 B per message, cut text skipped unbuffered) | enforced+tested |
| 16 | malformed RFB | parser/decoder return errors; random-stream tests; no panic path (`unwrap`/`expect`/`panic` denied by lint) | enforced+tested |
| 17 | slowloris (headers, body) | hyper header-read timeout, body read timeout, buffer cap | enforced+tested |
| 18 | client that never reads | write timeouts on the stream and the RFB writer | RFB writer: enforced+tested; WebSocket write timeout: enforced-untested |
| 19 | connection, stream and request floods | per-address and total connection limits, per-computer/tenant/total stream limits, per-address token buckets, bounded tables | enforced+tested |
| 20 | input flood | per-connection token bucket (default 600/s); excess dropped, counted | enforced+tested |
| 21 | clipboard exfiltration/injection | server never sends clipboard; client text read and dropped | enforced+tested |
| 22 | workload reads host files or the gateway's secrets | Landlock built from the **kernel's ABI** (capped at the policy's ABI 6): system dirs read/exec, session home/tmp read-write without exec, nothing else; environment scrubbed to an allow-list; descriptors above 2 close-on-exec. What an older ABI cannot enforce is named in `enforcement.landlock.not_enforced` (`landlock.refer` below ABI 2, `landlock.truncate` below 3, `landlock.ioctl_dev` below 5, `landlock.scope_signal` below 6) | **enforced+tested on ABI 7** (this host). ABI ladder 1-7: the host kernel enforces rulesets limited to each ABI's rights and the workload's behaviour is observed per ABI (a foreign `truncate(2)` is possible below 3, `ioctl` on a device below 5, signalling Xvfb below 6). Kernels whose ABI is other than this host's, and a boot-time `lsm=` without landlock, are **scripted** (`FixedProbe`), not real kernels of that kind. Fileless execution through a memfd is not covered (see 24a) |
| 22a | the Landlock probe is wrong about this process: a seccomp filter hides Landlock, the process already has 16 stacked domains, `add_rule`/`restrict_self` are refused, the gateway is itself confined | the version syscall is not trusted alone: a trial restriction of a throwaway thread (create, add_rule, restrict_self) runs before every Computer; ENOSYS, EOPNOTSUPP, EPERM and E2BIG are told apart; the LSM list corroborates when securityfs is mounted | enforced+tested against **real** errnos (a seccomp filter in a re-executed child making `landlock_*` return ENOSYS, EPERM, EOPNOTSUPP; `restrict_self`/`add_rule` failing; 16 real stacked domains giving a real `E2BIG`; a really confined parent, whose domain the Computer's intersects). The real securityfs LSM list was read by mounting securityfs in a private mount namespace; a boot with `lsm=` omitting landlock could not be produced here |
| 22b | `best_effort` quietly runs unconfined, or a `required` Computer half-starts | `required` refuses **before** any process, directory or socket exists (typed `HardeningRefusal`, `BackendError::HardeningRefused`, `ManagerError::HardeningRefused`); `best_effort` lists every gap in `enforcement.not_enforced` with a stable code, logs one `warn` line (`enforcement=landlock=unavailable ...`) and counts it in `computer_hardening_*` metrics; nothing is claimed that was not applied | enforced+tested (no leaked process, session directory or cgroup after a refusal; an unconfined workload really sees the host while the report says so). **The HTTP status JSON, the `/metrics` text and the HTTP status code for a refusal are not wired in `computer-gateway` yet** (library surface done: `Status.enforcement.to_json()`, `render_hardening_metrics()`; see `OPERATIONS.md`) |
| 23 | workload gains privilege | `no_new_privs` | enforced+tested |
| 24 | workload exhausts CPU/memory/files/processes | rlimits CPU, AS, NOFILE, NPROC, FSIZE, CORE; **cgroup per Computer** (`memory.max`, `pids.max`, `cpu.max`; v1 memory/pids/cpu on hybrid hosts) when the host delegates cgroups, read back from the kernel and reported; no disk quota | CPU kill and the values: enforced+tested. cgroup v1 (this host): enforced+tested with real fork bomb (peak 46-47 of 48 against 400 children without the cgroup), memory hog (OOM-killed at 128 MiB, completes without), cpu 25% (measured 25%), placement of every process. NPROC is per uid and root ignores it, so under a root gateway **the pids cgroup is the only per-Computer process bound**. **cgroup v2: tested only against a scripted kernel** (this host binds memory/pids/cpu to v1; its v2 hierarchy offers only `hugetlb`). No disk quota: documented-only |
| 24a | workload uses kernel attack surface or pivots (ptrace, mount, bpf, perf_event_open, userfaultfd, io_uring, keyrings, open_by_handle_at, unshare/setns, namespace `clone`, packet/vsock/alg sockets, module loading, kexec, clock changes, personality, pidfd_getfd) | seccomp-bpf, default-allow with `EPERM`, from `seccomp_policy.rs` (this repository's own list, written from the syscall names and the threat model) plus `pidfd_getfd`, `process_madvise`, `personality` (non-default); `clone3` answers `ENOSYS` so libc falls back to filterable `clone`; x32 numbers refused, 32-bit entry killed; installed after Landlock on Xvfb and every workload; compared on 32 bits so register garbage cannot dodge a rule | enforced+tested against the **real kernel**: 64 denied syscalls answered by the filter (66 strict), threads, fork+exec and TCP/unix sockets still work, a root workload cannot `mount` or `unshare`, a real `int 0x80` ends with SIGSYS, Xvfb runs under both profiles. **Denylist, not allowlist** (recorded decision, see `seccomp.rs`): every syscall not listed is available. The `desktop` profile (default) allows write+execute mappings and `memfd_create`, so **fileless execution works** (pinned by a test); `strict` does not |
| 25 | workload network access / reaching other local services | none at the process tier | **documented-only**: needs a network namespace (OCI/micro-VM tier) |
| 26 | workload signals or stops other processes of the same uid (including Xvfb) | Landlock signal scope (ABI 6): signals only inside the workload's own domain; seccomp denies `ptrace`, `process_vm_*`, `pidfd_getfd`; the gateway can still close a wedged Computer (`terminator` kills without the lock) | **enforced+tested** with Landlock ABI 6+ (the host's ABI 7; a workload's `kill(xvfb, SIGURG)` is `EPERM`, and `ALLOWED` below ABI 6, which `landlock.scope_signal` reports). On kernels below ABI 6 the isolation is documented-only. Wedge recovery: enforced+tested (mock and a real stopped Xvfb) |
| 27 | workload escapes the process group with `setsid` and survives close | with a cgroup the Computer's `destroy`, `terminator` and `reap_stale` kill every member (`cgroup.kill` on v2, repeated `SIGKILL` of `cgroup.procs` on v1) | enforced+tested on cgroup v1 (a real `setsid` escapee dies with the Computer and with a crashed gateway's successor; survives without the cgroup). Without a delegated cgroup: not prevented (reported as `cgroup` not enforced). v2: scripted kernel only |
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
| OCI-1 | workload sees or signals other processes, the gateway, or another Computer's | pid, mount, ipc, uts, cgroup namespaces; own user namespace with a private 65536-wide host uid range per Computer, never mapping host root | enforced+tested (namespace identities compared from the host; two Computers' ranges disjoint; process lists inside) |
| OCI-2 | workload writes the image, drops and runs a binary, reaches `/sys`, kernel memory or host files | read-only shared root; `/tmp`, `/scratch`, `/dev/shm`, the xkb cache are `nosuid,noexec,nodev` tmpfs; masked and read-only `/proc` paths; no sysfs | enforced+tested (EROFS / EACCES from inside) |
| OCI-3 | the shared `/tmp/.X11-unix` (row 29) exposes other displays or lets a neighbour connect | the X socket lives in the container's own mount namespace; only a per-Computer bind-mounted directory is visible to the gateway; the abstract socket is off (`-nolisten local`) and is per-netns anyway | enforced+tested (decoy socket on the host invisible inside; host directory unchanged) |
| OCI-4 | escape or pivot through the syscall surface (`ptrace`, `mount`, `bpf`, `unshare`, `clone(CLONE_NEW*)`, `io_uring`, `keyctl`, `userfaultfd`, `perf_event_open`, netlink/packet/vsock/alg sockets, fileless exec, W+X) | seccomp allow-list with argument filters; `clone3` answered `ENOSYS`; denied set shared with the auditor (`DENIED_SYSCALLS`) | enforced+tested for ~40 syscalls on this kernel; the filter is x86-64 only (documented-only elsewhere) |
| OCI-5 | privilege inside the container | no capabilities in any set, `no_new_privs`, non-root uid | enforced+tested (`/proc/self/status`, `setuid(0)` refused) |
| OCI-6 | fork bomb / memory hog / CPU burner takes the host | cgroup `pids.max`, `memory.max` (swap zero), `cpu.max` | enforced+tested against the real kernel (cgroup v1 here): 60 of 64 forks, hog killed at 152 MiB of 160, 0.25 core held to 0.25 core. I/O weight: generated where the host has the file, **not enforceable on this host** (documented-only here) |
| OCI-7 | workload reaches the host, host loopback, metadata address, internet or DNS | own network namespace with only loopback by default | enforced+tested (ECONNREFUSED on the container's own loopback, ENETUNREACH for everything else, no resolver) |
| OCI-8 | egress allow-list is bypassed, or reaches internal space | veth routed (not bridged), default-drop nftables table scoped to it in the host namespace, anti-spoof and IPv6 drops, guest-to-host dropped, entries cannot overlap private/loopback/link-local/CGNAT space or be broader than a /16, DNS stub answers only exact allowed names | enforced+tested (second network namespace as the "internet"; masquerade, proxy mode and lateral movement between Computers included) |
| OCI-9 | leaks after crash, kill or failed start | state file first; `reap` removes containers, veth, nft tables, cgroups, directories at start; RAII teardown | enforced+tested (gateway SIGKILLed; failed starts; 8 create/destroy cycles) |
| OCI-10 | workload fills the host disk or RAM through scratch space | scratch is a size-capped tmpfs charged to the memory limit (default) | enforced+tested; the `HostDir` scratch mode used by tests is **unbounded** (documented-only quota) |
| OCI-11 | the kernel itself | shared with the host | **not mitigated**: a kernel bug is an escape. Use the micro-VM tier for hostile tenants |
| 36 | workload in a micro-VM reaches the network | the VMM is never given a network device; the driver reads the VMM's configuration back and refuses to start with a NIC; the guest agent reports and checks it has only loopback | read-back (real Firecracker format) and agent logic: enforced+tested; in a real guest: enforced-untested ([microvm.md](microvm.md)) |
| 37 | workload in a micro-VM attacks the host kernel | separate guest kernel behind KVM; the VMM runs jailed (chroot, uid drop, cgroups, PID namespace, seccomp) | jailer plan against the real jailer 1.17 (cgroup v1): enforced+tested; no guest booted, cgroup v2 and the vCPU-thread seccomp filters: enforced-untested |
| 38 | a guest impersonates the host's agent, or another process dials it | mutual HMAC-SHA-256 challenge on every connection, key on a private device, host context id checked | enforced+tested (hostile-client suites both ways); real vsock stream: enforced-untested |
| 39 | hostile guest floods or stalls the host (huge frames, wrong pixels, silence) | bounded frames, replies checked against the request, deadlines, clamped damage, heartbeat that closes a hung guest | enforced+tested |
| 40 | a micro-VM or its jail survives `close` | kill by pid file, cgroup and verified child pid; cgroup removal; state directory removal; `reap_stale` after a gateway crash | enforced+tested (fake VMM, real jailer path) |

Mobile Computers (see [mobile.md](mobile.md)); the same arbiter, fence and audit apply:

| # | abuse case | control | status |
|---|---|---|---|
| MOB-1 | a caller runs a shell command on the device | no shell string from callers: every device command is a variant of a closed enum, arguments are validated types, a URL and an APK travel as bytes | enforced+tested (`computer-mobile::adb/tests/injection.rs`: construction, a real `/bin/sh` with stub programs, mutation of every valid service, the strict fake server refuses the rest) |
| MOB-2 | a finger stays down after the holder loses control | `Cancel` for every pointer down and `release_all` on every transition away from the holder, under the same lock | enforced+tested (six ways of losing control; 300 random sequences over a whole Computer) |
| MOB-3 | a stale agent gesture continues after a takeover | the gesture is bound to the epoch it began under; a frame under another epoch cancels it and is dropped | enforced+tested (`input-gate/tests/fence_model.rs`, `computer-android/tests/model.rs`) |
| MOB-4 | a view token taps the device | refused before the device; audited as `view_only` | enforced+tested (view-token test; gateway `touch.v1` ack 2) |
| MOB-5 | a device operation (install, URL, clear, network) runs without the takeover, or its audit leaks a secret | gated by the arbiter; audit detail is typed (digest, scheme and host, package, offline flag); the URL query is never recorded | enforced+tested (`install_url_clear_and_network…`); the device-side effect of a network toggle is confirmed by read-back |
| MOB-6 | a hostile app's screen makes the tree lie or hang the reader | the parser bounds nodes, bytes and text, refuses rather than truncates, never returns an empty tree in place of an error, serialises dumps per device | enforced+tested (`hostile_dumps_are_bounded`, `source.rs` tests) |
| MOB-7 | a password field's text leaves the device layer | not read into the node | enforced+tested (`a_password_fields_text_is_never_returned`) |
| MOB-8 | a mobile Computer runs a program or exposes an X display | `exec` refused, `x11_addr` is `None`, no unfenced input sink exists | enforced+tested (`a_mobile_computer_reports_what_it_is`) |
| MOB-9 | a hostile or confused device answers a frame with an oversize or lying header | size and format checked before any allocation; the length must match the header | enforced+tested (`screencap_refuses_lies`, `hostile_packet_headers…`) |
| MOB-10 | the device runs Android in a privileged container (redroid) and breaks the OCI hardening | not built: refused in the tiers document; only a trusted single-tenant host could use it | documented-only (decision) |
| MOB-11 | a physical device keeps a tenant's data after release | the adb driver resets screen size, density and networks on destroy; a wipe of the whole device is not built | documented-only for the wipe (P2, host agent) |
| MOB-12 | the real device accepts our control messages differently from the fake | none yet | NOT RUN (`computer-android/tests/real_device.rs`, gated) |

## Verified against real software

* **noVNC 1.7.0 in Chromium 141** (`/opt/pw-browsers`), driven by Playwright, through a tiny Node reverse proxy that
  added the tenant header: connect with a `view` token, decode ZRLE pixels (colour and a red
  square checked on the canvas), `view` input dropped, `control` token takeover, a real browser click
  and key arrive at the X11 workload with the right coordinates and keysym, the viewer sees the
  workload repaint, handback silences the browser, deleting the Computer ends the session. 13/13
  checks. The harness is JavaScript and lives outside this repository (this repository takes no
  browser code); it was run by hand, not in CI.
* Real Xvfb for every X11 test (random display, private directory, cookie, killed on drop).
* **Process-tier hardening ladder** on the sandbox kernel (Linux 6.18, Landlock ABI 7, cgroup v1/hybrid, root): see
  `OPERATIONS.md`, "What was verified, and against what". Real kernel: ABI 1-7 behaviour, `landlock_*`
  returning ENOSYS/EPERM/EOPNOTSUPP, 16 stacked domains, a confined gateway, 64 denied syscalls, `int 0x80`,
  fork bomb, memory hog, cpu quota, `setsid` escape, stale cgroup reaping. Scripted: kernels of other Landlock
  ABIs, `lsm=` without landlock, cgroup v2 file layout.
* **A real GTK 3 application** on a real private AT-SPI2 bus inside a Computer, driven through the accessibility tree
  and XTEST, fenced by the takeover arbiter ([`a11y.md`](a11y.md)).

## What is NOT done

* **Mobile Computers on real hardware**: the Android path is tested against a simulated phone and strict fake adb and scrcpy servers only. A real device or emulator, the scrcpy H.264 path, the KVM emulator and Cuttlefish tiers, iOS, and the MCP server's mobile tools are not done: see [mobile.md](mobile.md) for what each needs.
* **Micro-VM backend**: built as `computer-microvm` ([microvm.md](microvm.md)) and tested without a booted
  guest (this build host has no `/dev/kvm`); booting one is a gated test that has not been run. The container tier
  now exists (`computer-oci`, [oci.md](oci.md)); pulling and verifying the digest-pinned image is `hosting-runtime`'s
  `sandbox-oci` (`computer-oci` takes the unpacked directory).
* **Gateway wiring of the hardening surface** is done: `Status.enforcement` in the status JSON, `render_hardening_metrics()` in
  `/metrics`, `hardening.*` config knobs, a refusal as `503 hardening_unavailable`, and the `backend` selector
  (`process`, `container`, `microvm`); see `OPERATIONS.md`.
* **A seccomp allowlist** for known workloads (a capture-and-replay exercise per application), a capability drop for root
  gateways, and a cgroup v2 run on a real v2 host.
* **WebRTC, audio, a custom tile protocol** (the design agent suggests one for later).
* **Clipboard**: no server→client clipboard; client→server is dropped. A policy (per-tenant, audited) is open.
* **Recording** of sessions or of human input.
* **Persistence of Computers and tokens**: they live in memory; a gateway restart reaps sessions. The **audit** is
  durable and anchored when configured (see [audit.md](audit.md)); production anchoring to the platform's audit-chain
  service, a `kleis`/remote-signer key provider, `https://` sinks and power-loss testing are not done.
* **The agent over HTTP**: `agent/resume` and `agent/guard` exist (agent scope). The guarded *injection* is still
  in-process (`AgentHandle`, `atspi-perception::x11` gate); a remote agent daemon has no endpoint to inject through, the guard
  is advisory for it, and the agent is not pushed a notification when a takeover starts (it polls the guard).
* **TLS** (terminated by the platform proxy), **cursor shapes** (noVNC draws its own), **client-initiated
  resize**, **Tight/H.264**.
* **AT-SPI**: now done for GTK 3 (private bus per Computer, perception, actions fenced by the takeover, MCP binding,
  latency measured); see [`a11y.md`](a11y.md). Not done there: Qt, Electron/Chromium, GTK 4, a gateway endpoint for the
  tree, and stopping a same-uid workload from connecting to another Computer's bus socket.
* `cargo deny` was not run (not installed here); `deny.toml` gained `BSD-3-Clause` and `Zlib` for `subtle`, `matchit`, `zlib-rs`.
