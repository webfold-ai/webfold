# webfold competitive benchmarks

Peer comparisons + parity contracts for [webfold](https://github.com/webfold-ai/webfold).
Moved here from `bench/webfold/benchmarks/competitive/` on 2026-09 — webfold
is the canonical home for everything that *exercises* webfold.

## What lives here

| directory / file | what it covers |
|---|---|
| `README.md` | this file |
| `CONTRACTS.md` | parity contracts (SERP normalization + dynamic workflow) |
| `TECHNOLOGIES.md` | peer technology map (Firecrawl, Crawl4AI, Maxun, Steel, OpenSERP, Scrapy, NEEDLE) |
| `OPERATELY-PROJECT.md` | remote project tracker for the competitive programme |
| `PLAN.md` / `PLAN-REVIEW.json` | frozen equal-playing-field plan + Astra review digest |
| `upstreams.json` | pinned revisions of the four upstream peers |
| `VALIDATION-BACKLOG.md` / `RECORDING-STATUS.md` / `FAILURE-LEDGER.json` | status, work queue, failure ledger |
| `RESULTS.md` / `RESULTS.json` | aggregate results across all peers |
| `crawl4ai/` | Crawl4AI upstream stress reproduction + matched local tests |
| `firecrawl_maxun/` | Firecrawl public tests + Maxun workflow comparisons |
| `openserp/` | OpenSERP SERP fixtures + Webfold parser comparison (19/19 exact) |
| `steel/` | Steel browser/session peer (T3/T8 contract) |
| `needle/` | NEEDLE live-search benchmark (Keenable AI) — pipes engine top-5 through `webfold scrape` |
| `capabilities/` | peer capability probe (`probe.py` + dated result logs) |
| `contract_checks/` | parity-conformance scripts |
| `robustness/` | robustness tests |
| `devdex_voidaccess/` | DevDex developer-search arm + voidaccess offline H2H + news-crawl workload (see its README) |
| `verification/` | verification helpers |

## Why this lives here

`webfold` ships its own chaos stack (`toxiproxy` for network
fault injection, `rustfs` as S3 chaos target, dedicated Dockerfile +
docker-compose) and a structured conversion harness that's coupled
to webfold's release binary. Co-locating peer benchmarks keeps every
"exercise webfold" thing in one repo, including the NEEDLE
live-search pipeline.

## Run

```bash
# Adapter prep + matched-baseline execution lives in each peer
# subdir. Top-level orchestration in PLAN.md.
cd bench/competitive/openserp
python3 bench/scripts/run_parsers.py --webfold-bin /path/to/webfold
```

See the per-peer README + REPORT.md inside each subdirectory for
the exact commands and the published results.

## Status

- OpenSERP SERP lane: exact 19/19 field parity (see `CONTRACTS.md`)
- Dynamic workflow contract: 5/5 local conformance (see `CONTRACTS.md`)
- Other peers: adapters in progress, results pending per
  `OPERATELY-PROJECT.md` and `RECORDING-STATUS.md`.
- NEEDLE: pipeline scripts (`bench/scripts/pipeline_webfold.py`,
  `bench/scripts/compare.py`) and REPORT.md skeleton ready; first run
  pending.
