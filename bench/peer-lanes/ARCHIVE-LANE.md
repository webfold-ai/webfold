# ARCHIVE-LANE.md — Archiving Workloads Track

Author: Clay Townsend · September 2026

Scope: webfold already has a real WARC surface (§a) and one piece of real,
if narrow, Common Crawl/Heritrix evidence (§a) — but neither lives inside
`webfold`'s own `bench/` tree, and no parity lane compares webfold's
WARC reading against an independent reader. This document inventories what
exists, then defines four new lanes (A-1 through A-3, plus a Common Crawl
ingest extension) grounded in that inventory and in
[`REGRESSION-PLAN.md`](../parity-harness/REGRESSION-PLAN.md)'s fixture/
provenance discipline. **No new lane was run.** Package-resolution probes
(PyPI lookups, local binary checks) were performed and are dated; nothing
was installed or executed beyond confirming what's already present on disk.

## a. Inventory — webfold's existing WARC surface

**CLI surface**, all in `/home/ctown/projects/webfold/src/main.rs`:

| Command | Dispatch | Function | Behavior |
|---|---|---|---|
| `webfold warc <path> [--threads N] [--max N]` | `main.rs:867-876` | `bench_warc_par()` (`main.rs:234`) if `path` ends `.warc` (raw); `bench_warc()` (`main.rs:20`) otherwise (`.gz` or `-` stdin) | `.warc` path: reads the whole file into memory, partitions across `--threads` (default 1), each thread aligns to the next record boundary and extracts `response` records in parallel — zero per-record syscalls, in-memory zero-copy slices (`main.rs:230-233`'s own doc comment calls this "the web partition"). `.gz`/stdin path: **O(1) memory** streaming — one record buffered at a time, piped through `gunzip -c`, 1MiB buffered reads (`main.rs:17-19`). Both extract every `response` record's HTML body through webfold's own `to_blocks()`/`render()` pipeline and report pages/s, MB/s, blocks/page, and peak RSS (`rss_mb()`). |
| `webfold dump <path> <outdir> [--max N]` | `main.rs:877-879` | `dump_warc()` (`main.rs:144`) | Dumps the first N HTML `response` bodies to `<outdir>/pNNNNNN.html` — purpose-built, per its own doc comment (`main.rs:142-143`), "so the field's tools (trafilatura/html2text) run on the IDENTICAL pages webfold does" — i.e. this is already the fair-comparison hook for any future extraction-parity lane. **It has never been consumed by any existing `bench/` lane** — grepped, zero callers outside `main.rs` itself. |

**What both readers actually parse today:** only two WARC header fields —
`Content-Length` and `WARC-Type` (`main.rs:68-72`, `174-178`). Grepped
`main.rs` for `WARC-Target-URI`, `WARC-Date`, `WARC-Record-ID`, and
`WARC-Truncated`: **zero references.** This is the concrete gap Track A-1
(§b) is built to surface.

**Existing bench/ lane: none dedicated.** No `bench/results/*warc*` or
`bench/competitive/*warc*` file exists anywhere in this repo (repo-wide grep
confirmed). The only retained WARC/Common Crawl/Heritrix evidence in this
program lives in a **sibling checkout**, not in `webfold`:
`/home/ctown/projects/.agent-work/marketing-checkouts/content-production/ptyktos-webfold-autofold-2026-09-14/`
(referenced by `bench/competitive/VALIDATION-BACKLOG.md`'s W5/W6 rows,
`RECORDING-STATUS.md`'s w5/w6 rows, and `FAILURE-LEDGER.json`'s
`heritrix-host-constraints` entry, but never copied into this repo).

**The w5 "Common Crawl" demo** (`results/20260914T140857.659699Z-w5/result.json`,
read in full this pass):

- Fetched a real 2 MiB HTTP byte-range prefix of one live Common Crawl
  segment: `crawl-data/CC-MAIN-2026-34/segments/1786091384908.68/warc/CC-MAIN-20260807101845-20260807131845-00000.warc.gz`
  — HTTP `206`, `1863.58ms`, `2,097,152` bytes, served via CloudFront
  (`x-cache: Hit from cloudfront`).
- Used **`warcio` pinned at `1.8.1`** (`bench/scripts/setup.sh:44`,
  `uv pip install 'warcio==1.8.1'`) to reframe the prefix and select the
  first 3 complete `response` records (`bench/scripts/demo.py:251-293`,
  `warcio.archiveiterator.ArchiveIterator` / `warcio.warcwriter.WARCWriter`).
  **warcio is already the incumbent this program reaches for** whenever it
  needs an independent WARC reader — it was simply never turned into a
  standing parity lane.
- Ran each of the 3 selected records' HTML through `webfold md` individually
  (not `webfold warc`): wall times 4.73–8.44ms, peak RSS 3,076–3,404 KiB per
  invocation. A separate `webfold warc --threads 1` invocation on the
  reassembled 3-record WARC: wall `7.50ms`, peak RSS `3,788` KiB.
- Self-labeled boundary, verbatim: *"first three complete HTML responses in
  a 2 MiB prefix; raw prefix retained, selected records reframed by warcio;
  nonempty output is a wiring check, not judged extraction accuracy; no
  whole-archive speed extrapolation."*

**The w6 "Heritrix" demo** (`FAILURE-LEDGER.json`'s `heritrix-host-constraints`,
status `BLOCKED_THEN_MEASURED_LOOPBACK`, plus `bench/scripts/heritrix_demo.py` in
the same sibling checkout, read in full this pass):

- Earlier attempts hit an inotify watch failure and a Berkeley DB
  `DiskLimitException` (needed 5 GiB, had ~199 MiB available) — this is a
  sizing problem, not a code problem, per the ledger's own framing.
  Deprioritized here for the same reason it was deprioritized in
  `REGRESSION-PLAN.md` §8 item 5.
- A later owned loopback run used a **real local Heritrix 3.17.1**
  (`bench/scripts/heritrix_demo.py:8-9`: `HERITRIX_HOME=.../heritrix-3.17.1`,
  driving `heritrix-engine-3.17.1.jar`) against a synthetic loopback fixture
  and captured the expected 4/4 pages into `.warc.gz` output, read back with
  warcio's `ArchiveIterator` (`heritrix_demo.py:4,38-42`).
- **This exact Heritrix 3.17.1 binary is still present and executable on
  this host today**: confirmed
  `/home/ctown/projects/.agent-work/webfold-demo-reference/heritrix/heritrix-3.17.1/bin/heritrix`
  exists and is executable (checked this pass). Track A-2 (§c) can reuse it
  directly rather than re-provisioning Heritrix from scratch.
- Explicitly, per the ledger's `consequence` field: *"No Heritrix throughput
  result or crawler-versus-Webfold speed claim"* — elapsed time included JVM
  startup (`elapsed_with_jvm_startup_ms`) with no isolation of steady-state
  crawl time, and no Webfold conversion stage was measured alongside it.

## b. Track A-1: WARC read/extract parity — webfold vs. warcio

- **Fixture set:** reuse Track A's existing 54-fixture HTML corpus
  (`bench/results/html-fixture-sha256-2026-09-24.txt`), repackaged as WARC
  `response` records — every fixture is already SHA-256-pinned and
  quality-scored, so this is a packaging step, not new content. Add the
  exact 3-record `selected.warc` already captured in the w5 demo
  (§a) as a small real-world supplement — sha256-pin it into this repo's
  registry rather than re-fetching (see §e for the live-fetch policy on
  anything actually re-pulled from Common Crawl).
- **Pinned revision:** `warcio==1.8.1` — **matches the version this program
  already pinned** in the sibling checkout's `bench/scripts/setup.sh`; don't drift
  from it. Resolves on PyPI as of 2026-09-29 (registry probe only, not
  installed this pass).
- **Oracle:** record-level field parity, not "nonempty output" (the w5
  demo's own explicit disclaimer). For every `response` record in the
  fixture set, both readers must agree on: `WARC-Target-URI`, `WARC-Date`,
  `WARC-Record-ID`, `Content-Length`, HTTP status code, and the raw HTTP
  body bytes (byte-identical). Truncation handling is an explicit oracle
  field: `WARC-Truncated: length|time|unspecified` must be read and
  surfaced by both readers — webfold's current implementation reads
  **neither** this header nor `WARC-Record-ID`/`WARC-Date` at all (§a). This
  lane will surface that gap on its first run, before any speed number is
  relevant.
- **Columns:**
  - *Quality* = record-level field-parity match rate (not page-level).
  - *Latency* = pages/s + MB/s — webfold already emits this
    (`bench_warc`/`bench_warc_par`'s own `eprintln!` output); add matching
    instrumentation to a thin Python warcio driver for the paired number.
  - *RSS* = peak — webfold via its own `rss_mb()` (already emitted); warcio
    side via `/proc/self/status` peak, following the OCR track's existing
    pattern (`REGRESSION-PLAN.md` §5's reference implementation).
- **Regression gate:** run both readers against the same sha256-pinned WARC
  fixture set on every PR touching `bench_warc`/`dump_warc`/`bench_warc_par`
  in `webfold`; fail on field-parity regression vs. last-known-good
  (REG-1's baseline column).
- **Falsifiable negative control:** a synthesized WARC record with
  `WARC-Truncated: length` where `Content-Length` overstates the actual body
  size (a 5-line fixture to write, not a discovery). Both readers are
  *expected* to either explicitly flag truncation or agree on exactly where
  the record ends. A reader that silently returns garbage or silently
  succeeds without disclosing truncation is exactly the "silent truncation"
  failure mode `VALIDATION-BACKLOG.md`'s R9 (`bench/competitive/FAILURE-LEDGER.json`'s
  `oom-behaviour` entry) already worries about for oversized WARC records —
  this control catches it directly instead of leaving it as an open backlog
  item.
- **Feasibility:** **INSTALLABLE, NOT RUN.** `warcio` is pure-Python, no
  browser/JVM dependency — this is the cheapest lane in this entire
  document to actually build, the same tier `PARITY-MATRIX.md` already
  assigns to trafilatura/selectolax ("pip-installable, no browser/Docker
  dependency... a same-day task given the existing fixture corpus").

## c. Track A-2: archiving crawler comparison — Heritrix 3 vs. browsertrix-crawler

- **Heritrix 3.17.1:** already present and executable on this host (§a).
  Reuse `bench/scripts/heritrix_demo.py`'s exact invocation pattern — ported into
  this repo's own `bench/` tree rather than left in the sibling checkout —
  extended from its current 4-page synthetic loopback fixture to N=20–50
  pages for a less trivial completeness/throughput signal, while staying
  bounded, local, and zero-delay-politeness (the existing script's own
  `politeness: 'zero delay on owned loopback fixtures only'` field, which
  this extension keeps unchanged).
- **browsertrix-crawler:** container-based
  (`webrecorder/browsertrix-crawler`, a Node+Playwright-Chromium image).
  **Feasibility note, required by the task:** pulling this image is itself
  a multi-hundred-MB download that bundles a full Chromium — the same class
  of "heavy browser install" explicitly out of scope this pass. Docker
  (present, daemon running) and Docker Compose `v5.1.4` are both already
  used in this repo's own `docker-compose.yml` (for `toxiproxy`/`rustfs`),
  so the *mechanism* to run it exists; only the image pull is deferred.
  Mark **FEASIBLE-BLOCKED-ON-PULL** (a lighter blocker than
  BLOCKED-BY-MISSING-TOOL): the exact command needed is
  `docker pull webrecorder/browsertrix-crawler:<pinned-tag>@sha256:<digest>`
  — pin an exact tag+digest before ever running it, following this repo's
  own `RUSTFS_IMAGE_TAG` pinning convention (`docker-compose.yml:33`,
  "PIN THIS in .env before relying on it"), not the floating `:latest`.
- **Minimal fair lane (once both sides are run):** single domain — the same
  local HTTP fixture server already built for T2 Crawl4AI
  (`bench/competitive/crawl4ai/`) — page cap N=50, matching T2's block size
  so results are comparable across lanes rather than an arbitrary new N,
  both crawlers pointed at the identical URL set.
- **Columns:**
  - *Capture completeness* = pages captured / 50 expected — the same
    "marker smoke" pattern T2 already uses; `PARITY-MATRIX.md` self-labels
    that pattern `DIRECTIONAL_T2_ONLY`, so this lane claims no more rigor
    than T2 already claims for itself.
  - *WARC validity* = every captured record parses cleanly under Track
    A-1's warcio-based field-parity check — a genuine build-order
    dependency: A-1 must exist before "WARC validity" here means anything
    more than "the file opens."
  - *Bytes/page.*
  - *CPU/RSS* = whole-process-tree, cgroup-scoped
    (`REGRESSION-PLAN.md` §5) — browsertrix-crawler spawns a full Chromium
    tree, Heritrix spawns a JVM; neither is a single-process measurement,
    and per-process `/usr/bin/time` sampling would silently undercount both
    the same way it already does for Crawl4AI/Maxun/Steel.
- **Regression gate:** not yet established — this section defines the lane;
  it does not claim a baseline exists. A gate can only be set after both
  engines have run at least once on the pinned fixture.
- **Falsifiable negative control:** a domain that returns all non-2xx
  responses (or a deliberately malformed `robots.txt`) — both crawlers
  should report zero/bounded captures with an explicit reason, not silently
  report "complete" with 0 pages logged as success.
- **Feasibility:** Heritrix side is **RUNNABLE TODAY** (binary present,
  script pattern exists, only needs porting into this repo's own `bench/`
  tree and extending page count). browsertrix-crawler side is
  **FEASIBLE-BLOCKED-ON-PULL** (mechanism present, image not pulled this
  pass, exact pinned-pull command given above).

## d. Track A-3: replay parity — pywb vs. original extraction

- **Engine choice:** `pywb==2.10.0` resolves on PyPI (2026-09-29 probe) —
  mostly-pure-Python (light C deps for indexing only), no browser/JVM
  dependency. **openwayback is Java/Maven-based** — same `mvn`-missing
  blocker documented in `LANES-EXTENSION.md` §C for Nutch/StormCrawler.
  Deprioritize openwayback entirely; pywb is the only replay engine worth
  pursuing on this host.
- **Lane:** take Track A-1's fixture WARC set (once built), index it with
  pywb's own indexer (`cdxj-indexer`, a pywb dependency), serve it locally
  with the `wayback` CLI on a local port — a **fully offline replay**,
  unlike a live Wayback Machine query, which this program already found
  rate-limited (`FAILURE-LEDGER.json`'s `wayback-http-429`: HTTP 429, no
  `Retry-After`, MEASURED). Fetch each replayed page over local HTTP and run
  it through webfold's own `scrape`/`md` extraction path exactly as if it
  were live — the identical downstream pipeline as the original fixture.
- **Oracle:** extraction of the replayed page must field-match extraction
  of the original fixture (same markdown output), **modulo pywb's
  replay-injected banner/rewrite script** — pywb by default injects a small
  JS banner into replayed pages; this is a real, documented confound named
  here up front (control via pywb's own framing/banner config) rather than
  discovered mid-run and mistaken for an extraction regression.
- **Columns:**
  - *Quality* = markdown-output diff, original vs. replayed, post-banner-strip.
  - *Latency* = replay-serve latency — local and should be near-zero; this
    is a regression-detection lane, not a performance claim.
  - *RSS* = pywb server process RSS — single Python process, no
    subprocess-tree ambiguity, cheap to measure correctly on the first try.
- **Regression gate:** same WARC fixture set as A-1. Any drift between
  original-fixture extraction and replayed-fixture extraction on an
  *unchanged* WARC is either a pywb rewrite-rule regression or a webfold
  extraction non-determinism bug — either way, worth catching, and this
  lane is built specifically to catch it.
- **Falsifiable negative control:** request a fixture URL from pywb that was
  never captured — pywb must return its own explicit "not in archive"
  response, not a silent empty `200`.
- **Feasibility:** **INSTALLABLE, NOT RUN** for pywb (pure-Python-ish, no
  browser/JVM). openwayback: **BLOCKED**, same missing-Maven prerequisite as
  §C's Nutch/StormCrawler blocker — not pursued.

## e. Common Crawl — current lane state + bounded ingest extension

- **Current state:** the only Common Crawl evidence anywhere in this
  program is the w5 demo (§a) — one 2 MiB byte-range prefix of one segment,
  3 complete responses selected, explicitly disclaimed as "no whole-archive
  speed extrapolation." It is **not** in `webfold`'s own `bench/`
  tree; `bench/competitive/TECHNOLOGIES.md`'s matrix row for Common Crawl
  ("Bounded three-response archive conversion measured") points at this
  same external, sibling-checkout evidence rather than a lane this repo
  owns.
- **Bounded ingest extension:** N=5 fixed WARC segment URLs (a modest step
  up from w5's 1-segment/3-record sample, still bounded and cheap), each
  **sha256-pinned after first fetch** — the registry records the sha256 of
  the exact byte range actually retrieved, not a promise to reproduce
  identical bytes from a live re-fetch. Common Crawl segments are
  immutable once published, so this is safe; `REGRESSION-PLAN.md` §4's
  live-fixture-drift policy still applies on top of it — a monthly/
  on-demand refresh job re-fetches and diffs against the pinned hash,
  opening a tracked item on mismatch rather than failing CI.
- **Byte-range bound:** reuse w5's own 2 MiB-prefix-per-segment pattern
  (cheap — avoids pulling full ~1GB segment files) unless that proves too
  sparse to guarantee a stable page count across all 5 segments, in which
  case switch to a fixed record-count cap (e.g., first 50 complete
  `response` records per segment) instead of a byte cap.
- Both Track A-1 (§b) and this extension consume the **same WARC-fixture-registry
  shape** from `REGRESSION-PLAN.md` §2 (path → sha256 → domain=`warc` → which
  tracks consume it → last-verified date) — this is additive, not a new
  fixture format.
- **Feasibility:** **MEASURED-INSTALLABLE with a caveat.** Reachability to
  `data.commoncrawl.org` was **not** re-tested this pass (only `pypi.org`
  was probed for package resolution, §0); the w5 demo's own transfer log
  (HTTP 206, `x-cache: Hit from cloudfront`, 2026-09-14) proves it was
  reachable as of that date. Re-verify reachability as the literal first
  step of building this lane — don't assume 12 days of uptime.

## f. Fixture/provenance policy

Consistent with `REGRESSION-PLAN.md` throughout, not a new policy:

- Every new WARC fixture (synthetic or Common-Crawl-derived) enters
  `bench/fixtures/registry.json` per `REGRESSION-PLAN.md` §2's
  schema: fixture path → SHA-256 → domain (`warc`) → which tracks consume
  it → last-verified date. Each fixture carries a `.provenance.json`
  recording source (synthetic/hand-authored vs. Common-Crawl-derived with
  the exact segment URL and byte range).
- Every track-level `.provenance.json` meets the bar `REGRESSION-PLAN.md`
  §3 already sets from `document-vs-incumbents-2026-09-25.provenance.json`:
  `tool_resolutions` with exact `warcio`/`pywb`/Heritrix versions and
  binary paths, `dirty_entries` count if built from a dirty checkout, git
  commit for every repo involved in producing the binary under test.
- **Three-column discipline (REG-1):** every archive-lane result reports
  quality/latency/RSS/baseline, or explicitly states in its provenance why
  one is legitimately out of scope — e.g. a pure replay-latency check
  genuinely has no quality-vs-speed tradeoff the way a conversion track
  does; say that explicitly rather than force a column that doesn't apply,
  the same way Track B and F.7 already correctly declare quality
  out-of-scope for a non-fidelity claim.
- **Whole-stack RSS**, not `/usr/bin/time`, for every subprocess-spawning
  tool named in this document (Heritrix's JVM, browsertrix-crawler's
  Chromium tree) — this is `REGRESSION-PLAN.md` §5's standing gap; a new
  archive lane should not reintroduce it.
- **Single-seed ban** (`REGRESSION-PLAN.md` §7): ≥5 independent samples per
  latency number, mean±sd reported. OpenSERP's 3-repeat perf lane is
  already flagged as the one place needing a fix, not a pattern to copy
  forward into these new lanes.
- **Chaos hook, explicitly out of scope for this first cut:**
  `bench/docs/BREAKING-IT.md`'s `toxiproxy` service (already wired in
  `docker-compose.yml`, userspace TCP proxy, no elevated privilege) is the
  natural fault-injection point for a *future* pass on this lane — e.g.
  latency/reset toxics on the Common Crawl fetch (§e) or the pywb
  replay-serve port (§d). Not requested by this task and not designed
  further here; noted only so the hook isn't rediscovered from scratch
  later.

## Cross-track summary

| Track | Lane exists today | Oracle | Feasibility this pass |
|---|---|---|---|
| A-1 WARC read/extract parity (webfold vs. warcio) | No | Record-level field parity (`WARC-Target-URI`/`Date`/`Record-ID`/`Content-Length`/body bytes/truncation flags) | **INSTALLABLE, NOT RUN** — cheapest lane in this document |
| A-2 archiving crawler comparison (Heritrix vs. browsertrix-crawler) | No (Heritrix side has prior loopback evidence in a sibling checkout, §a) | Capture completeness + WARC validity (depends on A-1) + bytes/page + CPU/RSS | Heritrix: **RUNNABLE TODAY** (binary present). browsertrix-crawler: **FEASIBLE-BLOCKED-ON-PULL** |
| A-3 replay parity (pywb) | No | Extraction-of-replay vs. extraction-of-original, post-banner-strip | **INSTALLABLE, NOT RUN** (pywb); openwayback **BLOCKED** (no Maven) |
| Common Crawl bounded ingest (N=5 segments) | Partial — 1 segment/3 records in a sibling checkout only, not in this repo | Same field-parity oracle as A-1, applied to real CC bytes | **MEASURED-INSTALLABLE**, contingent on re-verifying `data.commoncrawl.org` reachability first |
