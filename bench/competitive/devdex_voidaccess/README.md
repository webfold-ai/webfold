# DevDex / voidaccess / news-crawl — H2H contracts

Three benchmark fronts, registered 2026-09-30.

## 1. firecrawl/benchmark-devdex (H2H vs KatrielMoses/voidaccess)

DevDex is a developer-search benchmark (repo/docs/issue tracks, recall@10 +
MRR@10 behind a Claude Opus driver). Published leaderboard: Firecrawl Dev
Index 0.631 recall / 0.596 MRR; Parallel 0.577; Mintlify 0.546; Exa 0.537.

**webfold's arm**: the NEEDLE-style pipe — engine top-10 → `webfold scrape`
(clean markdown) → citations. webfold is the extraction layer under whichever
search engine feeds it; the H2H vs voidaccess is voidaccess-as-arm (its
collection pipeline as the search surface).

**Status: arm defined, run blocked on an Anthropic API key** (the Opus driver
needs one; none in this environment). `benchmark/run_benchmark.py --arm`
integrations are documented in upstream README. When a key exists: run
`run_benchmark.py` twice — once with the voidaccess arm, once with the
webfold scrape arm — same driver, same 594-item public sample.

## 2. voidaccess offline H2H (RUNNABLE — `run_h2h.py`)

voidaccess is self-hostable dark-web OSINT (Tor search, paste sites, IOC
extraction, STIX/MISP export) — the peer for webfold's dark-web CTI lane.

Equal-playing-field contract: 8 planted-IOC fixtures (`fixtures/`), gold
counts pinned. Arm A: voidaccess regex pipeline on raw tag-stripped HTML.
Arm B: `webfold scrape` → the SAME voidaccess regex extractor on webfold's
clean text. Metric: micro entity recall + over-extraction noise.

Current result (`results_h2h.json`): **both arms 0.688 recall / 0.0 noise** —
webfold's content extraction loses nothing the downstream intel extractor
needs, on planted fixtures. The 0.688 ceiling is the type-mapping in
`flatten()` (categories voidaccess's regex stage doesn't emit under these
names), not extraction loss.

voidaccess is run from the source clone (`VOIDACCESS_SRC`, default
`~/projects/upstream-benchmarks/voidaccess`) — the PyPI wheel is broken
(ships 5 of the repo's modules).

## 3. commoncrawl/news-crawl — now a webfold CAPABILITY

news-crawl is Common Crawl's StormCrawler-based news crawler. **webfold now
runs the same workload class natively** (`webfold@16bc391`,
`webfold news-crawl <seeds> --out news.warc`): RSS/Atom/sitemap/Google-News
discovery → frontier (dedupe + status + per-host politeness) → fetch →
WARC 1.0 + CDX — single process, no JVM/Storm/OpenSearch.

H2H vs the upstream pipeline: same output contract (WARC response records),
so the bench is throughput + discovery recall on shared seeds. MEASURED
(2026-10-02, live, `webfold@93993e1`): pooled-client rewrite — BBC News RSS
seed, 20 pages fetched in 3.91s at ENFORCED 100ms per-host politeness
(5.1 pages/s; burst ceiling 12.2 pages/s at 50ms; 0 failures), WARC + CDX +
superdocuments B/U Records (`.jsonl`: title + extracted text locked in at
ingest). First cut was curl-per-URL sequential: 5 pages/4.7s = 1.06
pages/s — 5-12× slower, and it leaked politeness under concurrency (fixed
in the shared NativeFetcher: per-domain gates + block_in_place robots).
Consumption-side throughput stays in `bench/benches/warc_bench`
(`cc-sample.warc.gz`). Upstream production runs (JVM 17 + OpenSearch) are
the peer's operating cost, not ours.
