# Distributed hosting requirements — webfold fleet

**Status:** revised 2026-09-20 to match the REAL platform, superseding the earlier draft
(which speculated GCP/AWS/Wasabi as targets — wrong, see below). Source of truth:
`/home/user/Downloads/how do i setup the most cost effective way for a r.md`, a 4-round
research conversation that landed on a concrete, sovereignty-constrained architecture for
this exact product (a Rust Chromium-replacement scraping API — webfold's own headless/CDP
engine fits this description).

## The real constraint: Australian ownership/legal sovereignty

This is not a preference, it's a stated product-philosophy boundary: **Cloudflare is
excluded from the production dependency graph entirely** — not "deprioritized," excluded —
because Cloudflare's legal/data-control plane doesn't meet an Australian-ownership
requirement. That excludes Kitesurf and Browser Run as real architecture options, full stop.
The earlier `PERFORMANCE-SWOT-CLOUDFLARE.md` comparison in this repo stands as an external
performance reference point (see that doc's revised preface) — it was never a live option.

The same sovereignty logic rules out **AWS, GCP, and Wasabi** as default targets — none are
Australian-owned. The previous version of this document listed all three as platforms to
build `Provisioner` implementations for. That was wrong given the actual product philosophy,
not just "not yet implemented" — removed below, and the corresponding stub types were removed
from `webfold-fleet/src/autoscale.rs` (`Gcp`, `Aws`, `Kubernetes` — see that file's history).

## The real topology

```text
Public internet
     |
     v
Pingora reverse proxy / API gateway  (NOT Cloudflare — self-operated, TLS/WAF/rate-limits/auth)
     |
     v
Rust API / control plane (webfold's own product surface)
     |
     +------------------------+---------------------------+
     |                        |                           |
     v                        v                           v
PostgreSQL                Valkey/Redis                MinIO / rustfs
jobs, tenants, usage       hot cache, rate limits      artifacts, HTML, screenshots
     |
     v
Rust scheduler / worker service  <-- Iroh private mesh: worker discovery, leases,
     |                                artifact transfer, health, NOT a public HTTP replacement
     +---------------------------+---------------------------+
     |                           |                           |
     v                           v                           v
Tasmania PVE               BinaryLane (AU-owned)       (Local dev/CI: Docker)
primary control+data,      near-user execution cells,
baseline structured-       burst/artifact-heavy render,
extraction capacity        public edge resilience
```

`webfold_fleet::Pool`/`Autoscaler`/`GeoRoute` (already built, this repo's companion) map
onto this directly: `Pool` is the local warm-instance layer running on each node (Tasmania or
BinaryLane); `Autoscaler`'s `Provisioner` trait is the seam for growing capacity on a specific
node type — now scoped to exactly two real targets, `BinaryLane` and `Pve`; `GeoRoute` is the
routing layer choosing which node serves a given job.

## Node roles (from the source research, adopted as-is — it's already concrete and correct)

| Node | Location | Role |
|---|---|---|
| `tas-ctrl-01` | Tasmania PVE | Pingora edge, Rust API, Iroh control endpoint, job scheduler, Postgres primary, Valkey, MinIO/rustfs primary, metrics |
| `tas-render-01..N` | Tasmania PVE | webfold binary, Iroh worker endpoint, local queue consumer, baseline structured-extraction capacity |
| `bl-au-01` (edge) | BinaryLane, AU region | Pingora public endpoint, Iroh relay, lightweight API read/submit proxy |
| `bl-au-02` (render) | BinaryLane, AU region | webfold render/scrape workers, local NVMe scratch, artifact-heavy jobs |

**Why BinaryLane specifically**: Australian-owned/operated (classic2 Unix, per its own
site), giving it the same ownership/legal-control property Tasmania PVE has — this is the
actual selection criterion, not "cheapest VPS." Any future third node must clear the same bar
before it's added to this document.

## Why NOT the platforms in the old draft

| Platform | Old draft said | Real status |
|---|---|---|
| GCP | Compute Engine/Cloud Run target | **Excluded** — not Australian-owned/controlled |
| AWS | EC2/Fargate target | **Excluded** — same reason |
| Wasabi | Default off-site object storage | **Excluded** — not Australian-owned; self-hosted `rustfs` on Tasmania/BinaryLane already covers this need without a US-domiciled dependency |
| Kubernetes | A deployment target alongside Docker | **Not now** — the source research is explicit: "Kubernetes is not the cost-effective first move here" and "Do not run a global Kubernetes cluster for two to five nodes." Two real execution sites (Tasmania, BinaryLane) don't need it. Revisit only if node count grows well past what manual/scripted `Provisioner` calls handle cleanly. |
| Docker | One of six targets | **Correct, keep** — it's how workloads run *within* each node (this repo's own `docker-compose.yml`), not a separate hosting platform |
| Cloudflare (Kitesurf/Browser Run) | The comparison benchmark | **Excluded from production**, kept only as an external performance reference (see `PERFORMANCE-SWOT-CLOUDFLARE.md`) |

## The three fleet gaps, re-scoped to this real topology

1. **Warm pool** — unchanged from the original scaffold; `Pool` runs identically on Tasmania
   and BinaryLane nodes, no topology-specific change needed.
2. **Elastic concurrency** — `Autoscaler`'s `Provisioner` trait now has exactly two real,
   in-scope implementations to build: `BinaryLane` (its REST API for server create/destroy —
   still unbuilt) and `Pve` (should call into `webfold-ai/pvefold`'s existing crates —
   vmfold/storagefold/netfold/backupfold/qemufold — rather than a new Proxmox client, per the
   original draft's own note, now the *only* two provisioners worth building).
3. **Geo-distributed placement** — the source research specifies a real scoring function,
   richer than `GeoRoute`'s current simple RTT-EMA:

   ```
   score = w_l · L(client,node) + w_q · Q(node) + w_t · L(node,target)
         + w_r · R(node) + w_e · E(egress) + w_p · P(policy)
   ```

   where `L(client,node)` is client-to-node latency, `Q(node)` predicted queue delay,
   `L(node,target)` measured node-to-target-site latency, `R(node)` current CPU/RAM/context
   pressure, `E(egress)` a penalty specifically for routing large-output jobs through
   Tasmania's 200 Mbps upload (protects the home line), and `P(policy)` hard constraints like
   AU-only tenant processing. **Not yet implemented** — `GeoRoute` today only has the
   `L(client,node)` term (RTT EMA). The `E(egress)` and `P(policy)` terms are the
   highest-value additions given the actual bandwidth constraint below.

## The bandwidth constraint that actually drives routing decisions

Tasmania's line is 500/200 Mbps. Theoretical max upload is 25 MB/s; the source research
recommends budgeting **120–140 Mbps (15–17.5 MB/s) sustained** for this product, leaving
30–40% headroom for replication, backups, and other hosted workloads on the same line. This
is the real reason artifact-heavy jobs (screenshots, PDFs) should prefer BinaryLane execution
over Tasmania, while small structured JSON/Markdown output (webfold's actual primary product)
stays cheap and fine on Tasmania:

| Output type | Typical size | Tasmania suitability |
|---|---|---|
| Structured scrape (JSON/Markdown) | 10–500 KB | Excellent — this is webfold's main product |
| Raw HTML | 100 KB–5 MB | Good, compress |
| Screenshot | 100 KB–2 MB | Moderate — prefer BinaryLane when concurrent |
| PDF | 0.5–25 MB+ | Prefer BinaryLane, async artifact delivery |
| Video/HAR/raw browser assets | 10 MB–GB | Never inline; async only, never through Tasmania hairpin |

This is also exactly why routing artifacts through `tas-media-proxy` (see
`bench/docs/MEDIA-PROXY-INTEGRATION.md`) instead of serving raw bytes off Tasmania matters — format
negotiation (WebP/AVIF over PNG) and edge caching cut real bytes off the constrained uplink.

## Cost claim — status, not a number

The user's framing: "our costs are much lower than this project's." No hard dollar comparison
exists in this repo or the source research doc — neither BinaryLane's actual current pricing
tier nor Cloudflare Browser Run's (undisclosed per earlier research in this project) were
pulled. What *is* true and citable: Tasmania PVE is sunk hardware/power cost already paid for
independent of this product ("cheapest baseline; hardware/power already sunk," per the source
research's own self-hosted-vs-managed comparison table), and BinaryLane's per-VPS pricing is
a known, bounded, linear cost — versus Cloudflare Workers/Browser Run's pricing being
undisclosed beta terms and AWS/GCP's per-request/egress models being harder to bound without
real usage data. **The qualitative case is real; the specific dollar multiple is not yet
measured** — flagged rather than invented, per this workspace's own rule against unlabeled
numbers.

## Non-requirements (unchanged, still correct)

- Multi-tenant billing/quota enforcement at the scale Cloudflare Browser Run solves — this
  fleet is two-node, single-operator.
- A global session broker for arbitrary third-party callers — `GeoRoute` routes *this*
  fleet's own traffic between Tasmania and BinaryLane, not the public internet's.
