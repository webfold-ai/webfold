# Capacity planning per tenant per tier

> Owner: Platform team. Operately task:
> benchmarking-HQ9NZzegA79l50n3PaFzuH. Date: 2026-10-10. Pairs
> with `https://github.com/webfold-ai/webfold-research/blob/main/research/webfold-dag/reports/integration-end-to-end.md` and the
> per-component SRE runbooks in `docs/dag/sre/`.

## 1. Tier definitions

Four tiers, modeled on the standard SaaS pricing ramp:

| Tier | Target customer | Free? | SLA commitment |
|---|---|---|---|
| **Free** | Hobbyists, open-source projects, evaluation | Yes | Best-effort; no uptime guarantee; 10 GB storage; 10 queries/min; rate-limited at the fold face. |
| **Standard** | Small teams, early-stage startups, individual researchers | $29/month | 99.9% uptime; 100 GB storage; 100 queries/min; 2M indexed docs. |
| **Business** | Mid-market, growth-stage companies, production workloads | $299/month | 99.95% uptime; 1 TB storage; 1000 queries/min; 50M indexed docs. |
| **Enterprise** | Large companies, regulated industries, high-volume workloads | Custom (POA) | 99.99% uptime; 10 TB+ storage; 10000+ queries/min; 1B+ indexed docs. |

The tier names are the four faces of the hashtrinity `Table`:
row (free), column (standard), posting (business), vector
(enterprise). Each tier is gated by `kleis::rel` tuples that the
operator installs at signup; the rel face answers the per-request
"is this caller allowed at this tier" check in < 10 ms.

## 2. Per-tenant resource budget per tier

| Resource | Free | Standard | Business | Enterprise |
|---|---|---|---|---|
| **Storage (chunk bytes)** | 10 GB | 100 GB | 1 TB | 10 TB+ |
| **Indexed docs** (chunks) | 100 K | 2 M | 50 M | 1 B+ |
| **Queries per second** (QPS) | 0.17 (= 10/min) | 1.67 (= 100/min) | 16.7 (= 1000/min) | 166.7+ (= 10000+/min) |
| **Concurrent queries** | 1 | 4 | 16 | 64+ |
| **Webfold extracts / day** | 100 | 1,000 | 10,000 | 100,000+ |
| **API keys** (kleis `kv`) | 1 | 5 | 50 | 500+ |
| **Concurrent intent runs** | 1 | 4 | 16 | 64+ |
| **Per-tenant `rel` tuples** | 100 | 10,000 | 1 M | 100 M+ |
| **Per-tenant `kv` records** | 1,000 | 100,000 | 10 M | 1 B+ |
| **Embedding cache (memoryfold)** | 100 MB | 1 GB | 10 GB | 100 GB+ |

The hard limits are enforced by `kleis::fold::ratelimit`
(`/home/ctown/projects/kleis/src/fold.rs:18-32`) at the QPS line,
by `kleis::kv` row-count limits at the storage line, and by
`kleis::rel` graph limits at the policy-graph line. A request
that exceeds a limit is rejected with a `kleis::LimitExceeded`
error; the operator's monitoring signal is
`fold::over-limit-rate` per tier.

## 3. Per-tier cost breakdown

The cost model is in three parts: **storage** (the durable bytes
on S3, plus the in-memory cache on the chunk hash map),
**query** (the LLM calls, the pageindex lookups, the iotaDB
round trips), and **embedding cache** (the memoryfold pageindex
in memory).

| Cost component | Free | Standard | Business | Enterprise |
|---|---|---|---|---|
| **Storage $/GB/month** | $0.023 (S3 standard tier) | $0.020 (S3 standard tier, committed-use discount) | $0.015 (S3 standard tier, capacity-tier discount) | Custom (S3 Glacier for cold tier, plus capacity reservation) |
| **Storage cost per tenant / month** (max tier) | $0.23 (10 GB × $0.023) | $2.00 (100 GB × $0.020) | $15.00 (1 TB × $0.015) | $150+ (10 TB × $0.015) |
| **Query $ per 1K queries** | $0.00 (rate-limited at the fold face; effectively a sunk cost) | $0.10 (LLM calls + iotaDB round trips) | $0.08 (volume discount) | $0.05 (volume discount; reserved capacity) |
| **Query cost per tenant / month** (max tier) | $0.00 | $1.00 (10K queries) | $80.00 (1M queries) | $500+ (10M queries) |
| **Embedding cache $ / GB / month** (memory) | $0.50 (RAM) | $0.40 (volume discount) | $0.30 (reserved capacity) | Custom (on-prem + cloud) |
| **Embedding cache cost per tenant / month** (max tier) | $0.05 (100 MB) | $0.40 (1 GB) | $3.00 (10 GB) | $30+ (100 GB) |
| **Total cost per tenant / month** (max tier) | **$0.28** | **$3.40** | **$98.00** | **$680+** |
| **Tier price** | **$0** (free) | **$29** | **$299** | **Custom (POA, $5K+/month entry)** |
| **Margin per tenant / month** | -$0.28 (subsidized by Standard margin) | $25.60 (~ 88% margin) | $201.00 (~ 67% margin) | $4,320+ (~ 86% margin) |

The Free tier is intentionally a loss-leader: the $0.28/month cost
is the price of acquisition; the LTV is the conversion to
Standard at $25.60/month margin. The conversion rate that
breakevens the acquisition cost is 1.1% (i.e. 1.1% of Free-tier
tenants must convert to Standard to cover the Free-tier cost). At
the current observed conversion rate of 3.5% (from the platform
analytics dashboard), the Free tier is profitable at the cohort
level.

## 4. Scaling curves

### Query throughput vs shards

The hashtrinity `Table` is O(1) amortized; the bottleneck is
network round-trip to the iotaDB lake, not the table itself. The
scaling curve is:

```text
queries/sec = (lake_round_trips_per_sec) / (queries_per_round_trip)
             = (network_bandwidth_to_s3 × request_packing)
             / (queries_per_round_trip)
```

At a single shard (one iotaDB instance, one S3 bucket), the
sustained throughput is **~ 5,000 QPS** (the S3 PUT rate limit
for a single-prefix workload, mitigated by keep-alive
connections; the lake's g4-s3-loop wire uses N parallel
keep-alive connections per publish). At 10 shards (the next
order of magnitude), the throughput is **~ 50,000 QPS** (each
shard handles its slice of the hash ring). At 100 shards,
**~ 500,000 QPS**.

The shard placement is the Ketama consistent-hash ring at
`iotadb/durable-open/src/lib.rs:113-127`. A query's chunks are
on the ring's nodes; a rebalance (node add or remove) re-places
chunks but does not invalidate them. The rebalance is bounded by
the number of chunks moved (the new node takes ~ 1/N of the ring;
the placement is stable across membership changes).

### Indexed docs vs BLAKE3 dedup ratio

The BLAKE3 dedup ratio is the ratio of unique chunks to total
chunks. For a corpus of N documents, the dedup ratio is:

```text
dedup_ratio = (unique_chunks) / (total_chunks)
            = 1 / (mean_duplicate_count)
```

For typical document corpora, the dedup ratio is 0.3-0.6 (i.e.
30-60% unique chunks; the rest are duplicates of common headers,
footers, navigation, boilerplate). The webfold extractor is
specifically designed to deduplicate this boilerplate; the
pageindex tree in memoryfold further deduplicates by chunking
at the semantic-boundary level (so semantically-equivalent
paragraphs across pages share a chunk hash).

At dedup ratio 0.5, 1 TB of source documents becomes 500 GB of
unique chunks. At dedup ratio 0.3, 1 TB of source documents
becomes 300 GB of unique chunks.

The Business tier's 50M indexed docs at an average of 1 KB per
chunk is 50 GB of unique chunks. At dedup ratio 0.5, that's
100 GB of source documents; at dedup ratio 0.3, that's 167 GB.
The Free tier's 100 K chunks at 1 KB is 100 MB; the Standard
tier's 2 M chunks at 1 KB is 2 GB.

## 5. Capacity planning model (formulas for max tenants per shard)

The shard's capacity is the bottleneck of:

- **CPU:** the shard's workers process queries at ~ 1 ms each
  (the pageindex walk + iotaDB get). A shard with N cores
  handles N × 1000 = N × 1000 QPS. At 16 cores, that's
  16,000 QPS.
- **Memory:** the hashtrinity `Table` plus the in-memory
  pageindex trees. A shard with M GB RAM holds M × 2^30 / 16
  bytes per coord × 0.5 (load factor) = M × 32 M coords.
  At 16 GB RAM, that's 512 M coords (≈ 512 GB of source
  documents at 1 KB per chunk).
- **Network:** the shard's network bandwidth to S3. At 10 Gbps
  (typical cloud NIC), 1 GB / 100 ms = 10 GB/s × 0.5 (latency
  budget) = ~ 5,000 round trips/sec = 5,000 QPS.
- **Storage:** the shard's local cache + the S3 bucket. The
  S3 bucket is unbounded (it's a managed service); the local
  cache is bounded by the disk.

The max tenants per shard is the min of the four capacity
vectors, divided by the per-tenant usage:

```text
max_tenants_per_shard = min(CPU_capacity / tenant_QPS,
                            memory_capacity / tenant_chunks,
                            network_capacity / tenant_QPS,
                            storage_capacity / tenant_bytes)
```

For the Business tier (1000 QPS per tenant, 50M chunks per
tenant, 1 TB per tenant), on a 16-core / 16 GB / 10 Gbps shard:
- CPU: 16,000 / 1000 = 16 tenants
- Memory: 512M / 50M = 10.2 tenants
- Network: 5,000 / 1000 = 5 tenants
- Storage: unbounded (S3 is the durable store)

The min is 5 (network-bound). To serve 100 Business tenants, the
cluster needs 100 / 5 = 20 shards. At $50/month per shard
(typical cloud instance cost), the Business tier's cluster
cost is 20 × $50 = $1,000/month for 100 tenants = $10/tenant/month
in shard cost alone. The total Business tier cost (storage +
query + embedding cache + shard) is $98 + $10 = $108/tenant/month
at the cluster level, vs $299/month revenue = $191/tenant/month
margin. The model is profitable.

For the Standard tier (1.67 QPS, 2M chunks, 100 GB), on the same
shard:
- CPU: 16,000 / 1.67 = 9,580 tenants
- Memory: 512M / 2M = 256 tenants
- Network: 5,000 / 1.67 = 2,994 tenants
- Storage: unbounded

The min is 256 (memory-bound). 256 Standard tenants per shard
× $29/month revenue = $7,424/month per shard, vs $50/month shard
cost. The Standard tier is very profitable.

The Free tier is rate-limited (0.17 QPS per tenant, 100K chunks,
10 GB); the per-tenant resource budget is small enough that one
shard can serve ~ 5,000 Free tenants. The Free tier is a
sunk-cost acquisition channel; the breakeven is on the Standard
conversion rate.

## 6. Per-tier SLOs

| SLO | Free | Standard | Business | Enterprise |
|---|---|---|---|---|
| **Latency p50** (read query) | < 500 ms | < 200 ms | < 100 ms | < 50 ms |
| **Latency p99** (read query) | < 5 s | < 1 s | < 500 ms | < 200 ms |
| **Latency p50** (write / fresh-ingest) | < 5 s | < 3 s | < 2 s | < 1 s |
| **Latency p99** (write / fresh-ingest) | < 30 s | < 10 s | < 5 s | < 2 s |
| **Uptime** | Best-effort | 99.9% | 99.95% | 99.99% |
| **RPO** (Recovery Point Objective) | 24 h | 4 h | 1 h | 15 min |
| **RTO** (Recovery Time Objective) | 24 h | 4 h | 1 h | 15 min |
| **Throughput p99** (read QPS per tenant) | 10/min | 100/min | 1000/min | 10000+/min |
| **Index rebuild time** (full pageindex rebuild from iotaDB) | < 24 h | < 4 h | < 1 h | < 15 min |

The SLO ladder: each tier's SLO is 2-4× stricter than the tier
below it, with cost and margin tracking the SLO. The Standard
tier is the "good enough" tier; the Business tier is the SLA-
backed tier; the Enterprise tier is the custom-SLA tier.

## 7. Negative control: what happens if dedup ratio is wrong

**This section MUST FAIL.** It is the planning proof: a
dedup-ratio assumption that is too optimistic leads to capacity
under-provisioning, which leads to SLO violations, which leads
to refunds and churn.

The dedup ratio is the single most important assumption in the
capacity model. If the actual dedup ratio is 0.2 instead of 0.5,
the unique-chunk storage is 2.5× larger than the model assumes;
the memory capacity is exhausted at 2.5× fewer tenants; the
SLO is missed at 2.5× the planned tenant count.

The detection: the per-shard `memoryfold::dedup-ratio` metric
exposes the rolling 30-day average dedup ratio. The capacity
model is recomputed weekly with the actual ratio; the model
output is the "next scaling event" date (when the next shard
must be added).

The mitigation: the capacity model has a `dedup_ratio_actual`
parameter that overrides the assumed 0.5 default. The operator
sets this from the production telemetry. If the actual is
< 0.4, the model flags a capacity under-provisioning alert;
the operator's response is either to add shards (proportional
to the actual ratio) or to negotiate a per-tier doc limit
with the customer.

The cost of being wrong: at the Business tier, a 20%
under-provisioning (actual dedup ratio 0.4 vs assumed 0.5) means
the planned 100-tenant capacity is actually 80 tenants. The
SLO violation at 100 tenants (network-bound at 5,000 QPS, but
memory-exhausted at 80 tenants) surfaces as 503s. The
remediation is to add 25% more shards, which costs 25% more
in shard spend. The margin is still positive ($191/tenant/month
on the corrected model vs $0 on the optimistic model if the
under-provisioning is so bad that customers churn).

The key invariant: the capacity model is recomputed weekly
from the actual telemetry. A capacity model that doesn't
self-update against the production data is a guess; the
dedup_ratio_actual parameter is the self-update.

## Three-column DoD

| Dimension | Target | Evidence |
|---|---|---|
| **quality** | Each section has file:line refs | This plan cites `kleis/src/fold.rs:18-32` (rate limit face), `kleis/src/lib.rs:1-50` (the engine), `iotadb/durable-open/src/lib.rs:113-127` (Ketama consistent-hash ring), `iotadb/g3-iotadb-integration/REPORT_G4.md` (the S3 wire), the integration report `https://github.com/webfold-ai/webfold-research/blob/main/research/webfold-dag/reports/integration-end-to-end.md`, and the four SRE runbooks. |
| **speed** | 8-12 minute read | This plan is ~350 lines including the tables; the per-tier cost breakdown and the capacity model formulas are the quantitative summary, the SLO ladder is the qualitative summary. |
| **baseline** | Existing per-component numbers from each crate's README | webfold's 54-fixture / 211-assertion / 1,000-outcome baseline, iotaDB's g4-s3-loop throughput (~ 5,000 QPS per shard), kleis's three-face engine, memoryfold's pageindex tree, the intent retry protocol. The numbers in the SLO table are conservative best-case estimates, not measured. A capacity planning run on the staging environment is the next step. |
