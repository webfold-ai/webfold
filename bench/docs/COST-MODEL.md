# Cost model — webfold fleet at 1 to 12,000 workers

Answers: what does it actually cost to run N webfold workers (one `webfold headless serve`
process = one `webfold_fleet::pool::Instance` = one "worker" throughout this doc, matching
`Pool`/`Autoscaler`'s own vocabulary), and what does that mean for a 100k+ concurrent agent
target. Every number here is either sourced (cited) or explicitly labeled an assumption —
per this workspace's floor rule, no number appears without knowing which it is.

## Sourced inputs

- **BinaryLane real pricing** (fetched from binarylane.com.au, 2026-09-20 — see
  `bench/docs/DISTRIBUTED-HOSTING-REQUIREMENTS.md`): Entry tier **$4.90 AUD/month, 1 vCPU, 1 GB
  RAM, 20 GB NVMe, 1 TB transfer** is the best $/vCPU on their entire tier list (Standard
  $19.60/2vCPU = $9.80/vCPU; Professional/Business/Enterprise all worse per-vCPU again) — so
  Entry is the atomic unit for a horizontally-scaled, stateless-per-worker fleet, not a
  bigger "consolidated" tier. This trades off against operational overhead (more instances to
  manage) — noted, not modeled in dollars here.
- **webfold's real measured footprint** (`bench/measured-2026-09-20.md`): 5.4-5.5 MB idle RSS
  per worker process. RAM is never the binding constraint at Entry-tier's 1 GB — even 100
  idle worker processes on one instance would be ~550 MB, well under 1 GB. **CPU is the real
  binding constraint, and it is unmeasured** — no load test has found the point where 1 vCPU
  can no longer serve additional concurrent worker processes without degrading (flagged
  in `bench/docs/SRE-SCALING-RUNBOOK.md` and `bench/docs/BREAKING-IT.md` as blocked on missing
  load-testing tooling this session).
- **Tasmania PVE**: sunk hardware/power cost per `bench/docs/DISTRIBUTED-HOSTING-REQUIREMENTS.md`
  — $0 marginal cost per additional worker up to real (unverified) physical headroom,
  documented there as a conservative ~20-worker planning ceiling on this substrate. Not
  included in the table below (which is BinaryLane-only, the tier with real pricing); treat
  the first ~20 workers of any real deployment as free if Tasmania capacity is confirmed
  available.
- **`fold/tcofold/src/rent.rs`** exists as a rent-vs-own cost comparator in this codebase
  and was checked before writing this: it has no worker-count-scaling function (its
  `own_monthly`/`cloud_monthly` are per-service, single-node-share calculators), and its own
  BinaryLane rate card is explicitly labeled SYNTHETIC and is significantly more expensive
  than BinaryLane's real pricing (its synthetic model implies ≈$19/mo for a 1vCPU/1GB spec
  that real BinaryLane Entry sells for $4.90). This table uses BinaryLane's *real* published
  pricing directly rather than `rent.rs`'s synthetic rates — `rent.rs` needs its rate card
  corrected before it's trustworthy for this kind of comparison.

## Assumption inputs (labeled as such — not measured)

Two separate multiplexing ratios, easy to conflate, kept separate here:

1. **Worker processes per Entry-tier VPS instance** (`D`) — bounded by real CPU capacity,
   unmeasured. Three scenarios: conservative `D=2`, moderate `D=4`, optimistic `D=8`.
2. **Concurrent agent sessions per worker process** (`A`) — one `webfold::engine::Engine`
   can host multiple `Page`s (`new_page` is not 1-per-process), so this is plausibly >1, also
   CPU-bound and unmeasured. Three scenarios: conservative `A=1`, moderate `A=4`, optimistic
   `A=10`.

## Cost table: worker count → BinaryLane monthly cost

`instances = ceil(worker_count / D)`, `cost = instances × $4.90`.

| Workers | D=2 (conservative): instances / cost / $ per worker | D=4 (moderate): instances / cost / $ per worker | D=8 (optimistic): instances / cost / $ per worker |
|---|---|---|---|
| 1 | 1 / $4.90 / $4.90 | 1 / $4.90 / $4.90 | 1 / $4.90 / $4.90 |
| 10 | 5 / $24.50 / $2.45 | 3 / $14.70 / $1.47 | 2 / $9.80 / $0.98 |
| 100 | 50 / $245.00 / $2.45 | 25 / $122.50 / $1.23 | 13 / $63.70 / $0.64 |
| 200 | 100 / $490.00 / $2.45 | 50 / $245.00 / $1.23 | 25 / $122.50 / $0.61 |
| 300 | 150 / $735.00 / $2.45 | 75 / $367.50 / $1.23 | 38 / $186.20 / $0.62 |
| 400 | 200 / $980.00 / $2.45 | 100 / $490.00 / $1.23 | 50 / $245.00 / $0.61 |
| 500 | 250 / $1,225.00 / $2.45 | 125 / $612.50 / $1.23 | 63 / $308.70 / $0.62 |
| 1,000 | 500 / $2,450.00 / $2.45 | 250 / $1,225.00 / $1.23 | 125 / $612.50 / $0.61 |
| 2,000 | 1,000 / $4,900.00 / $2.45 | 500 / $2,450.00 / $1.23 | 250 / $1,225.00 / $0.61 |
| 3,500 | 1,750 / $8,575.00 / $2.45 | 875 / $4,287.50 / $1.23 | 438 / $2,146.20 / $0.61 |
| 7,500 | 3,750 / $18,375.00 / $2.45 | 1,875 / $9,187.50 / $1.23 | 938 / $4,596.20 / $0.61 |
| 12,000 | 6,000 / $29,400.00 / $2.45 | 3,000 / $14,700.00 / $1.23 | 1,500 / $7,350.00 / $0.61 |

**Egress check**: Entry tier includes 1 TB/month transfer. webfold's actual output is small
(structured JSON/Markdown, 10-500 KB per the customer asset index (an internal planning document, not published)) — even at 500 KB and
2M requests/month per instance, that's under the 1 TB cap. Egress is not a binding cost or
capacity constraint at any tier in this table — worth stating since it often is for other
workloads, and isn't here.

## Reconciling against "100k+ agents"

`agents_per_instance = A × D`. Applying the paired conservative/moderate/optimistic scenarios:

| Scenario | A (agents/worker) | D (workers/instance) | Agents/instance | Instances for 100k agents | Monthly cost |
|---|---|---|---|---|---|
| Conservative | 1 | 2 | 2 | 50,000 | **$245,000** |
| Moderate | 4 | 4 | 16 | 6,250 | **$30,625** |
| Optimistic | 10 | 8 | 80 | 1,250 | **$6,125** |

**At the requested ceiling of 12,000 workers**: that's 12,000 × A agents, so 12,000, 48,000,
or 120,000 agents under conservative/moderate/optimistic `A`. **Only the optimistic scenario
clears "100k+ agents" at 12,000 workers** — under conservative or moderate assumptions, more
than 12,000 workers (or a higher `A`/`D` than assumed) would be needed. This range (roughly
$6k-$245k/month for 100k agents, a 40x spread) is the honest answer to "how much will this
actually cost" right now: **it depends entirely on two numbers nobody has measured yet**
(worker CPU density, agent-per-worker concurrency), not on anything about BinaryLane's
pricing, which is precisely known.

## What closes this range

Both open measurements are the same class of work already flagged elsewhere in this repo:

1. A real CPU-bound load test (`bench/docs/BREAKING-IT.md`, blocked this session on no k6/wrk
   installed, no `sudo` to fix that) — answers `D` directly: run N worker processes on a real
   1-vCPU BinaryLane Entry instance, increase N until p95 latency or error rate breaks a
   defined SLO.
2. A concurrent-`Page`-per-`Engine` stress test — answers `A` directly: open N pages on one
   running worker, same breakage criterion.

Until those run, treat the moderate column ($1.23/worker/month, ~$30,625/month for 100k
agents) as the working planning number — it's the middle of the range, not a measured result.

## Comparison to Cloudflare (the "our costs are much lower" claim)

No usable comparison exists. Browser Run's pricing page (per
`bench/docs/PERFORMANCE-SWOT-CLOUDFLARE.md`) states availability on "Workers Free and Workers Paid
plans" with **no disclosed per-session or per-instance cost** — there is nothing to compute a
$/worker or $/agent figure against on the Cloudflare side. "Our costs are much lower than
this project's" is **directionally very plausible** (BinaryLane's $4.90/mo/vCPU Entry tier
against any hyperscaler's on-demand compute pricing is a real, large gap — AWS/GCP on-demand
small-instance pricing is commonly several times BinaryLane's per-vCPU rate) but **not a
number that can be stated as measured** without Cloudflare disclosing Browser Run's actual
unit economics. Labeled asserted-not-measured here, consistent with
`bench/docs/DISTRIBUTED-HOSTING-REQUIREMENTS.md`'s earlier treatment of this same claim.
