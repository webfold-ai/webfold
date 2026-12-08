# SRE scaling runbook — webfold fleet

Scope: when and how to scale a webfold fleet vertically vs. horizontally, across CPU,
memory, storage, and network — grounded in the measured numbers in
`bench/measured-2026-09-20.md` and the `webfold_fleet` (now its own repo, [webfold-ai/webfold-fleet](https://github.com/webfold-ai/webfold-fleet)) code (`Pool`, `Autoscaler`,
`GeoRoute`). This is a **runbook**, not a monitoring stack — it defines the signals and
thresholds; wiring them to real alerting (Prometheus/Grafana/whatever the team already runs)
is a separate, unstarted piece of work, flagged as such below.

## The core scaling question, per resource

### CPU
- **Signal:** per-instance CPU time under load, and the fleet-wide cold-start rate
  (`Pool::stats()` already tracks `acquisitions`/`cold_starts` — the `Autoscaler` already
  consumes this).
- **Vertical trigger:** a *single* instance pinned near 100% CPU for sustained periods
  (sessions doing heavy JS term-rewriting or layout work) — vertical scaling (more cores per
  instance) helps only if webfold's async runtime is actually using multiple threads
  productively. It is: idle instances already run 17 threads (tokio's default multi-thread
  runtime). **Untested**: whether CPU-bound work on one page actually parallelizes across
  those threads, or whether one page = one blocking chain regardless of thread count. Needs
  a CPU-bound synthetic benchmark (heavy JS term-rewrite loop) before this trigger has a real
  threshold number.
- **Horizontal trigger:** cold-start rate exceeding `ScalePolicy::grow_threshold` (default
  20% of acquisitions, see `autoscale.rs`) — this is already the `Autoscaler`'s live logic.
  Horizontal is the *default* lever for CPU pressure from concurrent sessions, since each
  session gets its own process/thread pool already; vertical only matters for making a
  single heavy session finish faster.

### Memory
- **Signal:** `VmRSS` per instance (measured: 5.4–5.5 MB idle, 7–15 MB active) plus fleet
  size (`Pool::len()`).
- **Vertical trigger:** essentially never, at current measured footprint. A fleet of even
  100 warm instances is ~550 MB RSS — well inside a single modest host's budget. Vertical
  memory scaling only becomes relevant if a future page-rendering workload (rasterization,
  once `Page.captureScreenshot` is wired per the customer asset index (an internal planning document, not published)) pushes
  per-instance RSS materially higher than the current DOM+JS-only figure — re-measure after
  that lands.
- **Horizontal trigger:** host memory approaching capacity given (fleet size × per-instance
  RSS) — with today's ~5.5 MB/instance, this ceiling is far out; the real constraint before
  memory bites is almost certainly **thread count** (17 threads/instance × N instances hits
  OS thread limits long before RAM does) or **file descriptors** (one TCP listener + WS
  connections per instance). **Open measurement**: find the actual N where `ulimit -u`
  (max user processes/threads) or `ulimit -n` (max open files) is hit on the target host,
  and set `ScalePolicy::max_warm` below that N with headroom, not above it.

### Storage
- Webfold itself is near-stateless per session (no persistent profile directory in the
  current `Instance` model — unlike browserpane's persisted-profile pattern, noted as a
  possible future adoption in the earlier SWOT). Storage pressure in this fleet comes from
  two places, neither of which is the webfold process itself:
  1. **`rustfs`/S3 volume growth** — customer-facing assets (the customer asset index (an internal planning document, not published))
     accumulate over time. Trigger: volume utilization threshold (e.g. 80%) on the `rustfs`
     data volume — horizontal scaling here means adding rustfs storage nodes/capacity, not
     scaling webfold instances at all. **This is a rustfs/S3 concern, decoupled from the
     fleet pool's own scaling.**
  2. **Cargo build cache** (`/dev/shm/cargo-target-1000` on this dev machine) — tmpfs,
     RAM-backed, not disk — a build-time concern, not a runtime one, but worth noting it
     competes with runtime RAM on a shared host if dev and prod ever share a box (they
     shouldn't — flag if this workspace's convention ever puts them on the same host).

### Networking
- **Signal:** `GeoRoute`'s measured RTT EMA per endpoint (already implemented,
  `probe_rtt`/`route` in `georoute.rs`) — this is the primary network health signal today.
- **Vertical trigger:** N/A — bandwidth-per-instance isn't a webfold bottleneck at measured
  page sizes (extraction output is markdown/JSON, not raw video/image streams, except once
  recording/screenshot assets exist — re-evaluate then).
- **Horizontal trigger:** RTT EMA for a region's endpoint exceeding an acceptable ceiling
  (no default set yet — needs a real target-latency SLO, which is a product decision, not an
  engineering one; flagged as **open, needs input**) — when RTT degrades, `GeoRoute::route`
  already falls back to the global-best endpoint outside the preferred region, so the
  *routing* response is automatic; what's not automatic is provisioning a *closer* endpoint
  in response — that's `Provisioner`'s job per `bench/docs/DISTRIBUTED-HOSTING-REQUIREMENTS.md`,
  and no `Provisioner` beyond `Local` is implemented yet.

## SLOs (proposed, not yet agreed)

These are starting proposals for what to actually alert on — flagged as needing product/team
sign-off, not engineering-decided facts:

| SLO | Proposed target | Basis |
|---|---|---|
| Cold-start rate | < 20% of acquisitions | Matches `ScalePolicy::grow_threshold` default already in code |
| Session acquire latency (warm) | < 50ms | TCP-connect-only overhead; not yet measured under load |
| Session acquire latency (cold) | < 5s | `wait_for_ready`'s own timeout ceiling |
| Fleet idle-reap lag | < `idle_reap_after` + one `check_interval` (default 130s) | Matches `ScalePolicy` defaults |

## What this runbook does NOT cover (explicit gaps)

- **Real alerting wiring** — no Prometheus/Grafana/PagerDuty integration exists; `Pool::
  stats()` and `GeoRoute`'s RTT table are readable but not exported anywhere yet.
- **Load-tested breaking points** — every threshold above is derived from code defaults or
  small-N smoke tests (fleet of 3), not from an actual load test finding the real ceiling.
  Blocked this session on tooling (k6/wrk/hey not installed, no `sudo` available to install
  system packages per this workspace's floor rules) — see `bench/docs/BREAKING-IT.md` for what
  *is* available (Docker-capped container tests, toxiproxy) and what still needs sourcing.
- **Remote-vs-local latency** — blocked on SSH access to the intended remote test host
  (the build box); no measured number exists yet for "how much slower is a remote session than
  a local one."
