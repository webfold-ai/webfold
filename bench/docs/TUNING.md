# Tuning — knobs and their measured effect

Short by design — the SRE runbook (`bench/docs/SRE-SCALING-RUNBOOK.md`) covers *when* to scale;
this covers *what to turn* in `webfold_fleet` (now its own repo, [webfold-ai/webfold-fleet](https://github.com/webfold-ai/webfold-fleet)) and what changing it actually costs, per the
measurements in `bench/measured-2026-09-20.md`.

## `ScalePolicy` (`webfold-fleet/src/autoscale.rs`)

| Field | Default | Effect of raising it | Effect of lowering it |
|---|---|---|---|
| `min_warm` | 2 | More idle RSS paid upfront (≈5.5 MB × N) in exchange for zero cold-starts on the first N sessions | Faster to start, more sessions pay the ~5s cold-spawn cost |
| `max_warm` | 16 | Higher ceiling before `Autoscaler` refuses to grow further — bounded by whatever thread/FD limit the host actually has (unmeasured, see SRE runbook's open item) | Caps fleet-wide RSS/thread count harder, at the cost of more cold-starts under burst load |
| `grow_threshold` | 0.2 (20% cold-start rate) | Fleet grows more reluctantly — tolerates more cold-starts before adding capacity | Fleet grows more eagerly — fewer cold-starts, more idle capacity paid for |
| `check_interval` | 10s | Slower to react to load changes in either direction | Faster reaction, more overhead from the check loop itself (cheap — one `Pool::stats()` read) |
| `idle_reap_after` | 120s | Idle instances linger longer before being killed — smooths out bursty-but-periodic load at the cost of holding RSS longer | Reaps idle capacity faster, more cold-starts if load is bursty rather than steadily declining |

## `Pool::new(min_warm, port_base)`

`port_base` just needs to avoid collisions with anything else on the host — `spawn_one`
picks `port_base + (id % 4096)`, so a 4096-port range from `port_base` should stay free.
Not yet checked against what else runs in this workspace's port ranges (`9222` is webfold's
own CDP default — this repo's `docker-compose.yml` fleet demo used `9400`+ to avoid it,
matching what was actually run this session).

## `GeoRoute`'s `ema_alpha` (`georoute.rs`, currently hardcoded at 0.3, not yet exposed as a
tunable)

Higher alpha weights recent RTT samples more heavily (reacts faster to a route degrading, but
noisier); lower alpha smooths more (slower to notice degradation, more stable routing
decisions). **Not yet exposed as a constructor parameter** — flagged as a small, low-risk
follow-up if routing needs tuning in practice; not done here since nothing has exercised
`GeoRoute` against real multi-region endpoints yet to know which direction matters.

## What's NOT tunable yet, and probably should be

- `wait_for_ready`'s timeout is hardcoded at 5s in `spawn_one` — no constructor path to
  change it. Fine at today's measured ~90ms one-shot startup, but worth exposing before this
  fleet runs on a slower/more loaded host where 5s might be too tight.
- `Command::new(exe).args(["headless", "serve", ...])` in `spawn_one` is hardcoded — this is
  also the reason the liveness-check fix in `bench/docs/BREAKING-IT.md` can't be unit-tested
  cleanly yet. Making the spawn command injectable would fix both problems at once and is
  the single highest-leverage refactor identified this session, not yet done.
