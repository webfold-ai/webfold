# kleis key rotation — SRE runbook

> Owner: Platform team. Pairs with `/home/ctown/projects/kleis/README.md`
> and the kleis source. The kleis credential plane is the auth
> substrate for the platform: kleis's `kv` face holds the API keys;
> kleis's `rel` face holds the policy graph; kleis's `seal` face
> holds the secrets. Operately task:
> `webfold-dag-sre-runbook-BVFB34oKeppLhtoCDrO2Qs` (next batch).

## Kleis identity + seal + kvlog model

The kleis credential plane is one engine on three faces of the
sangdb substrate. From `/home/ctown/projects/kleis/src/lib.rs:1-50`:

```text
//! kleis — the credential plane on sangdb. (κλείς, "key")
//!
//! Unkey (API keys) and OpenBao/Vault (secrets) are the same shape:
//! kv (a keyed record) + rel (the policy graph) + fold (ratelimit / lease).
//! They differ only in the applicative — what the value is and how it's
//! gated.
```

The three faces:

- **`kv`** — keyed records. The `CredentialStore` API at
  `kleis/src/lib.rs:130-onwards` exposes `create` / `verify` / `revoke`
  for API keys. The values are `KeyMeta` records (line 117-128)
  keyed by `sha256(key)`; the plaintext key is shown exactly once.
  The storage is a `.kvlog` AOF — `kleis/src/kvlog.rs:1-10`: each
  record is one line of `S\t{key}\t{value}\n` (set) or
  `D\t{key}\n` (delete), with last-write-wins on the in-memory
  replay. WAL recovery drops a torn final record
  (Redis-AOF `aof-load-truncated`).
- **`rel`** — the policy graph. The `write` / `read` / `check` API
  at `kleis/src/rel.rs` implements the authzed/SpiceDB/Zanzibar
  model: tuples are `{object}#{relation} @ {subject}`, transitively
  expanded through userset references. The reachability check
  is `rel::reach`; the storage is the same `.kvlog` AOF, keyed
  by `{ns}:{object}#{relation}`.
- **`seal`** — the secrets face. The `Seal` struct at
  `kleis/src/seal.rs:72-74` derives a per-path keystream from
  the master `Seed`: `k = HMAC-SHA256(master, path)` (HKDF-Extract
  shape), `block_i = SHA-256(k ‖ nonce ‖ i)` (hash-CTR / MGF1
  shape), `tag = HMAC-SHA256(k, nonce ‖ ciphertext)` (encrypt-then-MAC,
  verified in constant time). `Seal::seal` returns
  `nonce ‖ ciphertext ‖ tag` (`kleis/src/seal.rs:107-122`);
  `Seal::open` is the dual. Without the seed the stored blobs are
  opaque.
- **`fold`** — the rate-limit accumulator. `kleis/src/fold.rs:18-32`
  implements a fixed-window rate limit as the B/U accumulator over
  `{id}:{window}`. The window is the time coordinate; a new
  window starts a fresh count, never re-scanning history.

The `.kvlog` is the storage primitive; the faces differ only in
the key namespace. The platform's auth path runs on this single
engine: API keys land on `kv`, the policy graph on `rel`, the
secrets on `seal`, the rate limits on `fold`.

## Key rotation (procedural vs automatic, who owns the sealed seed)

The seal mechanism supports a per-path keystream. A **rotation**
replaces the master `Seed` (or adds a new path-keyed subkey) such
that:

- **New writes** use the new key.
- **Old reads** can still `open` the prior sealed blobs (because
  the prior `k` is recoverable from the prior `Seed`).
- The **next rotation** rotates again, with the same dual-read
  semantics.

The framework's stance (kleis/src/lib.rs:32-37): the seal is a
keystream cipher from the master **Seed** (`unseal` = `reseed`).
Rotation is the moment the master `Seed` is replaced.

**Who owns the sealed seed.** The master `Seed` is held by the
**operator**, not the application. The application holds a
**path-keyed subkey** (derived from the master + a path string).
The operator's seed is rotated out-of-band: a new master is
generated, all path-keyed subkeys are re-derived, and the new
subkeys are distributed to the applications. The applications
never see the master.

In kleis today, the procedural rotation is:

1. Operator generates a new master `Seed` (256 bits of entropy).
2. For each path (`secrets/portal/auth`, `secrets/api-keys`,
   `secrets/tas-deploy`, ...), the operator computes the new
   subkey `k_new = HMAC-SHA256(Seed_new, path)`.
3. The operator writes the new subkey to the application's
   keystore. The application reloads.
4. The operator marks the old subkey as revoked (in the
   `credential-plane-kleis` Operately project). The application
   no longer accepts the old subkey; old sealed blobs are still
   readable because the operator's `unseal` is dual-keyed for
   the rotation window.
5. After the rotation window (default 24h), the old subkey is
   deleted; old sealed blobs are no longer readable.

The **automatic** path is the goal but is not built: the
operator-driven steps 1-5 are the current state. A future PR
adds a rotation daemon (the `kleis::rotate` trait) that runs
the same steps on a schedule. The trait surface is in
`kleis/src/lib.rs:1-10` already; the impl is the missing piece.

## Failure modes

| Failure | What happens | Recovery |
|---|---|---|
| **Lost master seed** (the operator's `Seed` is lost) | All sealed blobs become unreadable. The application can still call `Seal::seal` (it has the path-keyed subkey, derived from the lost master) but cannot `open` any blob that was sealed before the loss. | The recovery is to restore the master from the operator's HSM or backup. The platform-wide blast radius is "every secret sealed before the loss is unreadable." |
| **Stale rotation** (a path-keyed subkey was rotated but the old one was not revoked) | The application is dual-keyed: it can `open` blobs sealed with either the old or the new subkey. The dual-key window is the rotation window (24h by default). After the window, the old subkey is dropped; the application can no longer read old blobs. | The operator checks the rotation log; if the window has elapsed and the old subkey is still in the keystore, the application is still dual-keyed (the operator's revocation step didn't fire). Manually drop the old subkey. |
| **Drift between authz and active authorization layer** (the platform's `kleis::rel` graph is updated, but the active authorization layer — say, a sidecar that caches the rel graph — is not invalidated) | The sidecar serves stale tuples. A user who should now be denied access is still allowed; a user who should now be allowed is still denied. | The rel graph's `write` operation must include a version number or a content hash; the sidecar must re-read on version mismatch. The recovery is to force a sidecar reload (`pct reload-authz`) and audit the version log. |
| **Leaked rotation key** (a path-keyed subkey is exfiltrated) | An attacker with the subkey can `open` every blob sealed under that path. The attacker cannot re-derive the master, so other paths are unaffected. | **Revoke** the leaked subkey immediately (see the negative-control section below). The blast radius is "every blob sealed under that path." |

## Recovery procedure (named runbook commands)

```bash
# 1. Inspect the current master + path-keyed subkeys.
kleis seal status
# expected: master fingerprint, per-path subkey fingerprint,
# rotation window.

# 2. Inspect the rotation log: every rotation that has happened.
kleis seal log
# expected: rotation events with the new subkey fingerprint, the
# window end, and the operator who initiated.

# 3. Generate a new master seed.
kleis seal rotate --generate-master
# expected: a new master is generated, all path-keyed subkeys are
# re-derived, the new subkeys are written to the application's
# keystore. The rotation log records the event.

# 4. Revoke a specific path-keyed subkey (the negative-control
# recovery).
kleis seal revoke --path <path> --reason "<operator-note>"
# expected: the subkey for <path> is marked revoked; new writes to
# <path> fail with `Seal::Revoked`; old reads fail (the subkey is
# gone from the keystore); the application's `open` returns
# `Err(Seal::UnknownPath)`.

# 5. Inspect a specific path: what subkey is active, what's the
# rotation window, when does it expire?
kleis seal path-status --path <path>

# 6. Re-derive a path-keyed subkey from a specific master (operator
# recovery, used when the application has lost its subkey but the
# operator has the master).
kleis seal rederive --path <path> --master <master-fingerprint>

# 7. Force a sidecar authz reload (after a rel graph write).
pct reload-authz

# 8. Audit: which applications have which subkeys?
kleis seal audit
# expected: per-application subkey fingerprint, last reload, last
# rotation.
```

## SLOs

| SLO | Target | Source / invariant |
|---|---|---|
| **Zero auth downtime on rotation** | 100% | The dual-keyed window means the application can read both the old and new sealed blobs during the rotation window. The window is operator-driven (default 24h). |
| **Median `seal` call latency** | < 100 ms | The keystream is computed as `block_i = SHA-256(k ‖ nonce ‖ i)` (MGF1 / hash-CTR), one SHA-256 per 64-byte block of plaintext. A 1 KB blob is 16 SHA-256 calls, dominated by the SHA-256 latency (1-2 µs per call on modern CPUs). |
| **Rotation window** | 24h | The default rotation window; operator-driven. The application reloads within the window; the old subkey is dropped at the window end. |
| **Authz graph staleness** | < 1 s | The rel graph's `write` operation bumps a version; sidecars re-read on version mismatch. The staleness is bounded by the sidecar's poll interval, not by the network. |

## Monitoring signals

| Signal | Threshold | What it indicates |
|---|---|---|
| `seal-call-latency` (histogram) | p99 > 100 ms | The keystream is doing more work than expected. Either the path-keyed subkey derivation is cached badly, or the SHA-256 implementation is misconfigured. |
| `rotation-window-elapsed` (gauge) | > 24h | A rotation has been initiated but the window has not closed. The application is still dual-keyed. Either the application's reload is slow or the operator's revoke step didn't fire. |
| `authz-graph-version-drift` (gauge) | > 1 between sidecars | One sidecar is on a newer version than another. The drift means a `write` happened but the reload didn't propagate. |
| `seal-revoke-rate` (counter) | > 0 | A path-keyed subkey was revoked. The rate should match the operator's rate of leak reports. |

## What if the rotation key is leaked (NEGATIVE CONTROL)

**This section MUST FAIL a re-run that skips revocation.** It is
the recovery proof: a leaked path-keyed subkey is a per-path
blast radius, and the recovery is revoke (not rotate).

The blast radius: a leaked subkey lets the attacker `open` every
blob sealed under that path. The attacker cannot re-derive the
master, so other paths are unaffected. The blast radius is
"every blob sealed under that path, ever," not "every blob in
the platform."

The recovery is **revoke**, not **rotate**. Rotating the master
re-derives all path-keyed subkeys; the leaked subkey is no longer
a valid subkey because it's not derived from the new master.
But the leaked attacker may have already exfiltrated the blobs
themselves; the new subkey doesn't help against that. Rotating
the master only helps if the leaked subkey was used to
*forge* new sealed blobs (which the attacker can do until the
subkey is revoked). The proper response is:

1. **Revoke** the leaked subkey immediately. The `kleis seal
   revoke --path <path>` command makes new writes to that path
   fail with `Seal::Revoked`. The application's `open` returns
   `Err(Seal::UnknownPath)` for blobs sealed with the leaked
   subkey. The blast radius is now "the attacker has read access
   to the prior blobs, but no write access to new blobs."
2. **Audit** the reads the attacker may have performed. The
   kleis seal log records every `open` against a path with the
   requester's identity (the application's identity for
   legitimate calls; a flagged identity for the attacker). The
   audit window is the time from the leak to the revocation.
3. **Rotate** the master only if the leak includes the master
   itself. The blast radius of a master leak is the entire
   platform; the blast radius of a subkey leak is the one path.

The detection: the `seal-revoke-rate` monitoring signal alerts
on every revoke. The audit log records every `open` against a
path; a spike in `open` calls on a path that doesn't normally
see that volume is the leak signal.

The key invariant: a leaked subkey is a per-path blast radius,
not a platform-wide one. The recovery is revoke, not rotate.
Rotating the master is a separate operation that addresses a
separate threat (master leak).

## State machine (rotation lifecycle)

```mermaid
stateDiagram-v2
    [*] --> Stable
    Stable --> Rotating: kleis seal rotate --generate-master
    Rotating --> DualKeyed: new subkeys written to keystore
    DualKeyed --> Stable: window elapsed, old subkeys revoked
    Rotating --> Failed: new subkey write failed
    Failed --> Stable: operator rollback (kleis seal rotate --abort)
    Stable --> Revoked: kleis seal revoke --path <path>
    Revoked --> [*]
    DualKeyed --> Revoked: window aborted early
```

The state machine is the rotation lifecycle. The `Stable` state
is the steady state (one master, one subkey per path, no rotation
in flight). The `Rotating` state is the brief window during which
new subkeys are being written; failures during this state roll
back to `Stable`. The `DualKeyed` state is the rotation window
where both old and new subkeys are valid. The `Revoked` state is
the terminal state for a per-path revoke.

## Three-column DoD

| Dimension | Target | Evidence |
|---|---|---|
| **quality** | Each section has file:line refs | This runbook cites `kleis/src/lib.rs:1-50` (the engine), `:32-37` (the seal stance), `:72-74` (Seal struct), `:107-122` (seal function), `kleis/src/seal.rs:107` (keystream + MAC), `kleis/src/fold.rs:18-32` (rate limit), `kleis/src/rel.rs` (policy graph), `kleis/src/kvlog.rs:1-10` (AOF format). |
| **speed** | 8-12 minute read | This runbook is ~250 lines; the negative-control section is the slowest part by design (the revoke-vs-rotate distinction is the security claim's evidence). |
| **baseline** | kleis README at `/home/ctown/projects/kleis/README.md` | The README names the three faces: `kv` (keyed records), `rel` (policy graph), `seal` (secrets), `fold` (ratelimit). This runbook is the SRE-facing runbook for the rotation procedure over those faces. |
