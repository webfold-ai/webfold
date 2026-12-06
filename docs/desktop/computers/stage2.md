# Stage-2 Computer lifecycle

Opt-in (`"stage2"` in the gateway config; absent, nothing here applies). It puts a crash-safe journal and
a set of named refusals around `ComputerManager`. Definitions of *segment*, *image class* and *dial key* are
this repository's own; no prior webfold or drumsd definition existed.

```json
{ "stage2": { "journal_dir": "/var/lib/webfold/journal", "segments": ["eu"], "image_classes": ["desktop"],
              "require_dialkey": true, "dialkey_fingerprints": ["<sha256 hex of each accepted key>"],
              "admission": true, "crashwatch": true, "subid_user": "root" } }
```

A create carries `segment` and `image_class` in its body and the dial key in the `x-dial-key` header (never
stored: only its sha256 is). A refusal is `{"error":"refused","reason":"<name>"}`: `capacity` (429),
`missing_dialkey`, `dialkey_rejected` (403), `segment`, `image_class`, `no_pool_owns` (422), plus the Wave-1
host admission `overloaded` (429). All of them are decided before anything is journaled or started, and host
admission is decided before the journal is written. A session whose recorded placement stops matching the policy
is quarantined and answers `410 quarantined` with its reason; it is not recreated.

## Conditions the gateway enforces at startup

* **Dial keys.** `dialkey_fingerprints` without `"require_dialkey": true` is refused when the configuration is
  read (and by `ComputerManager::with_stage2` / `set_policy`). Otherwise a create presenting no key would be
  admitted at the door and then quarantined (`410`) by the validity re-check on the next get or tick.
* **`journal_dir` mode.** It is created `0700` if absent. An existing directory that group or others can reach, or
  that another user owns, is refused with an error naming the mode; it is never chmodded for you. It holds
  tenant ids, placements (with dial-key fingerprints) and the whole event history.

## Order of writes

`Starting` is fsynced before the backend is asked for anything; `Running` after the Computer is registered;
`Closing` before a close; `Closed` after. A Computer that closes *itself* (idle, lifetime, dead desktop) is
journaled `Closed` after the fact: a crash in that window leaves `Running`, which restart settles.

## Startup

| Record found | Result |
|---|---|
| `Running`, backend `adopt`s it, placement still passes, lease not out | re-registered under the same id and tenant (tokens are not persisted, none carry over) |
| `Running`, backend cannot adopt it | `Unverified`. Not `Down`: nothing proved it dead. The startup log line counts `unverified`. |
| `Running`, lease out | `Unverified` |
| `Running`, record incomplete / range contested / pool not configured | `Quarantined`, reason named |
| `Starting` or `Closing` | `Quarantined` (never retried) |
| record file that does not parse (torn) | moved to `<id>.json.torn`, event written, not adopted |

`Down` is reserved for a death that was proven; nothing in this crate sets it today (the reaper goes straight
to `Closed`).

## Reaper, bounds, and the release valve

A pass over records the registry does not hold acts on at most `reap_per_pass` (16). An
`Unverified`/`Down`/`Quarantined` record whose lease ran out is reaped only if `ComputerBackend::liveness`
returns `Dead`; `Alive`/`Unknown` are never killed or removed and get one `skipped_unproven` line per process.
One receipt line per action in `events.jsonl`. Bounds, in eviction order: event-log segments (`max_event_bytes`
8 MiB, 4 kept), `Closed` records (256), `*.json.torn` (32), retained artifacts (`retention::Caps`).

`Running`, `Starting`, `Closing`, `Down`, `Unverified` and `Quarantined` records are **never evicted**. Only the
OCI backend can answer `liveness` with `Dead`; on the process, micro-VM and Android tiers it is `Unknown`, so
nothing there is ever reaped. A gateway that crash-loops on such a tier therefore accumulates unsettled records
until `max_unsettled` (1024) and then refuses every create as `capacity`.

**Which way this is handled: a release command exists; enabling is not refused on those tiers.** With the
gateway stopped:

```
computer-gateway --config gw.json --list-unsettled
computer-gateway --config gw.json --release-record cmp_<id> --reason "checked: process gone" [--force]
```

`--release-record` accepts only an `unverified`, `down` or `quarantined` record, marks it `Closed`
(`released by operator <login> (uid <n>): <reason>`), writes a `released` event, and its id range is not held at
the next start. It needs no backend and **proves nothing**: the operator is asserting that nothing of the session
is alive and accepts whatever it left behind. `running`, `starting` and `closing` records are settled by the next
start, not released.

* **It refuses to run while a gateway holds the journal.** The gateway takes an exclusive lock on
  `<journal_dir>/.lock` for its whole life; `--release-record` takes the same lock and fails with "held by a
  running gateway" otherwise. (A gateway's cap count is in memory: a release written under it would leave disk and
  process disagreeing, and the process's next write could silently undo it.) A second gateway on the same
  directory is refused the same way. `--list-unsettled` only reads and is not blocked.
* **A reason is required.** A blank `--reason` is refused. The `released` event records the operator's uid and
  login, whether `--force` was used, and any recorded pids that were still running.
* **Recorded pids are checked.** Each session's host pids are journaled with their start times when it is
  registered; if any still runs the release is refused unless `--force`. This is a weak check (a pid can be reused,
  and a pid in another namespace is not seen), so it catches the plain mistake and nothing more.
* **A released record is leaked, not reaped.** `Closed` records are never looked at again, so releasing a session
  that is actually alive leaks it forever: nothing will ever find or stop it.
  After a release, measured by a row: a new gateway reports the record `Closed`, never calls `adopt` for it,
  the reaper never calls `liveness` or `reap_leftovers` for it (even long after its lease), restarts leave it
  `Closed`, and the process it was recorded for keeps running.
* **Called from inside adoption, it refuses; it does not wait.** The lock is taken in `Stage2::open` before the
  journal is read and before any adoption, and `release_record` makes a non-blocking attempt, so a backend whose
  `adopt()` calls it gets "held by a running gateway" and startup completes (a row with a watchdog measures
  this; a blocking lock turns that row into a named deadlock failure).
* The lock file `<journal_dir>/.lock` is mode `0600` (a row checks it).

## What exits are watched

`primary_pid` (the display server for the process tier, the container init for OCI) exiting closes the session,
observed through the kernel process-events connector and proven to deliver before it is claimed (a subscription
the kernel accepts and then silently drops is refused, and `open_netlink` hands out nothing it has not proven).
If it is not available the mode is `tick_poll`, with the reason in the log and the journal, and
`Computer::tick` polls `is_alive`. Backends that name no primary pid (micro-VM, Android) are covered by the tick
poll only.

**The netlink proof, and where it is verified.** The proof that a subscription delivers is exercised by calling
the real `open_netlink()` against a stubbed probe child, which is only possible where the kernel allows the
subscribe. The rows therefore classify the host, and no run leaves that to chance:

* The host class (`works`: the subscribe is accepted and a probe child's exit is seen; `refused`: the kernel
  refuses the subscribe) is **detected by what the real `open_netlink` does**, and the detection has its own rows.
* `EXPECT_NETLINK=works|refused` declares it. A declaration the detection contradicts fails the run; a bad value
  fails the run.
* **Unset, the detected class is used and reported as detected: the delivery-proof rows run on a host that allows
  the subscribe, and nothing depends on remembering a variable.** A host that accepts the subscribe but never
  delivers cannot be classified. **Every run on such a host fails, declared or not**: an undeclared run fails with
  a message saying to declare `EXPECT_NETLINK=works` or `refused`, and a run declared `works` or `refused` fails on
  "the host class could not be detected" (a declaration cannot paper over a host whose class cannot be established).
* Every case writes `NETLINK host class: <class> (detected|declared); <case>: EXERCISED` or `NOT EXERCISED` to the
  **real stdout**, so it shows in a plain `cargo test` run (a row checks that it does; `println!` and `eprintln!`
  are hidden by the harness for a passing test).

So: **the delivery proof is verified, on every run, on a host that allows the subscribe. On a host where the kernel
refuses the subscribe it cannot run at all**: replacing the prover with `|_| Ok(())` still passes every row there,
and each skipped row says `NOT EXERCISED ... the delivery proof is unverified on this host` on stdout. That is a
property of the host, stated, not a silent skip.

**The boundary, in one sentence: on a refusing host the delivery proof cannot run at all, the rows say
`NOT EXERCISED` on stdout, and the residual is unverified there. Read "closed" as closed on hosts that allow the
subscribe, not closed everywhere.**

## Subuid/subgid ranges: bookkeeping only

With `subid_user` set, each session is allocated a range from that user's `/etc/subuid` and `/etc/subgid`
delegation, recorded on its journal record, held while it is unsettled and reclaimed when it closes or is reaped.
**No backend applies the recorded range: the OCI backend maps its own slot range.** So exhausting the pool does
not refuse a create (a refusal for want of a range that would never have taken effect has nothing behind it): the
session starts with no range on its record and an `idrange_unapplied` event is written. The library has
`Stage2Config::idranges_required` for the day a backend applies the range; the gateway does not expose it.
