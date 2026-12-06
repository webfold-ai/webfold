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
stored: only its sha256 is). A refusal is `{"error":"refused","reason":"<name>"}`: `capacity`, `idrange_exhausted`
(429), `missing_dialkey`, `dialkey_rejected` (403), `segment`, `image_class`, `no_pool_owns` (422), plus the
Wave-1 host admission `overloaded` (429). All of them are decided before anything is journaled or started.
A session whose recorded placement stops matching the policy is quarantined and answers `410 quarantined`
with its reason; it is not recreated.

## Order of writes

`Starting` is fsynced before the backend is asked for anything; `Running` after the Computer is registered;
`Closing` before a close; `Closed` after. A Computer that closes *itself* (idle, lifetime, dead desktop) is
journaled `Closed` after the fact: a crash in that window leaves `Running`, which restart settles.

## Startup

| Record found | Result |
|---|---|
| `Running`, backend `adopt`s it, placement still passes, lease not out | re-registered under the same id and tenant (tokens are not persisted, none carry over) |
| `Running`, backend has nothing | `Down` |
| `Running`, lease out / record incomplete / range contested / pool not configured | `Down` or `Quarantined`, reason named |
| `Starting` or `Closing` | `Quarantined` (never retried) |
| record file that does not parse (torn) | moved to `<id>.json.torn`, event written, not adopted |

## Reaper, bounds

A pass over records the registry does not hold acts on at most `reap_per_pass` (16). A `Down`/`Quarantined`
record whose lease ran out is reaped only if `ComputerBackend::liveness` returns `Dead`; `Alive`/`Unknown` are
never killed or removed and get one `skipped_unproven` line per process. One receipt line per action in
`events.jsonl`. Bounds, in eviction order: event-log segments (`max_event_bytes` 8 MiB, 4 kept), `Closed`
records (256), `*.json.torn` (32), retained artifacts (`retention::Caps`). `Running`/`Starting`/`Closing`/`Down`/
`Quarantined` records are never evicted; at `max_unsettled` (1024) creates are refused as `capacity`.

## What exits are watched

`primary_pid` (the display server for the process tier, the container init for OCI) exiting closes the session,
observed through the kernel process-events connector and proven to deliver before it is claimed. If it is not
available the mode is `tick_poll`, with the reason in the log and the journal, and `Computer::tick` polls
`is_alive`. Backends that name no primary pid (micro-VM, Android) are covered by the tick poll only.
