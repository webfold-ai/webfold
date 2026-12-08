# LANES-EXTENSION.md — Peer Lanes Beyond the Core 8-Track Program

Author: Clay Townsend · September 2026

Scope: this document defines *lanes that don't exist yet* — for each new peer
family, a fixture set, pinned revision, oracle, the quality/latency/RSS
column discipline, a regression gate, and a falsifiable negative control, in
the same shape as [`PARITY-MATRIX.md`](../parity-harness/PARITY-MATRIX.md)'s
per-incumbent sections and [`REGRESSION-PLAN.md`](../parity-harness/REGRESSION-PLAN.md)'s
fixture/provenance rules. **No new lane was run to produce this document.**
The only executions performed were environment-feasibility probes (§0),
each dated and reproducible, to determine what is installable-but-not-yet-run
versus genuinely blocked on this host. This document does not implement any
webfold code change, fetch router, or tier-escalation logic — an external
market-map writeup supplied the peer *names*; the lane design and
evidence-discipline vocabulary below come entirely from this repo's own
existing conventions (`CONTRACTS.md`, `TECHNOLOGIES.md`, `VALIDATION-BACKLOG.md`).

Evidence labels follow `bench/competitive/TECHNOLOGIES.md`'s vocabulary:
**MEASURED** (saved run, raw result), **CONFORMANCE** (bounded contract
check), **DIRECTIONAL** (matched observation, quality/whole-stack boundary
open), **UNMEASURED** (no apples-to-apples run), **BLOCKED** (attempted,
could not be measured — reason given). Every "installable" claim below is a
PyPI/npm **resolution** check only (`pip index versions` / `npm view`, both
of which just query the registry) — not an install, not a run.

## 0. Environment probe ledger (2026-09-29, this host)

| Probe | Command | Result |
|---|---|---|
| Python | `python3 --version` | `3.13.7` |
| pip | `pip3 --version` | `25.2` |
| Node | `node --version` | `v22.22.0` |
| npm/npx | `npm view <pkg> version` | works, registry reachable |
| Java | `java -version` | OpenJDK `21.0.11` present |
| Maven | `which mvn` | **not found** (exit 1) — blocks Nutch/StormCrawler builds (§C) |
| Docker | `docker ps` / `docker compose version` | Docker present, daemon running, Compose `v5.1.4` |
| Network (PyPI) | `curl -sI https://pypi.org/simple/warcio/` | HTTP 200 — registry reachable |
| Network (Common Crawl) | not re-tested this pass | last known reachable 2026-09-14 per w5 demo transfer log (HTTP 206) — see `ARCHIVE-LANE.md` §e |
| Local Chromium | already present, used by `bench/stealth/` probes | `chromium 149.0.7827.102` at `/usr/bin/chromium` |
| PyPI resolution: `curl_cffi` | `pip3 index versions curl_cffi` | `0.16.3` (and full history) resolves |
| PyPI resolution: `tls-client` | `pip3 index versions tls-client` | `1.0.1` resolves |
| PyPI resolution: `scrapling` | `pip3 index versions scrapling` | `0.4.15` resolves; `requires_dist` confirms its `[fetchers]` extra pulls **both** `curl_cffi>=0.16.1` (TLS-impersonation fetcher) and `playwright>=1.62.0`/`patchright>=1.62.1` (browser fetchers) — Scrapling spans lane A *and* lane B depending on which `Fetcher` class is used |
| PyPI resolution: `camoufox` | `pip3 index versions camoufox` | `0.5.6` resolves (package only — browser fetched separately, see §B) |
| PyPI/npm resolution: `patchright` | both resolve | `1.63.0` (pypi), `1.63.0` (npm) |
| PyPI resolution: `seleniumbase` | `pip3 index versions seleniumbase` | `4.54.12` resolves |
| PyPI resolution: `undetected-chromedriver` | `pip3 index versions undetected-chromedriver` | `3.5.5` resolves |
| PyPI resolution: `botasaurus` | `pip3 index versions botasaurus` | `4.0.97` resolves; `requires_dist` shows it depends on its own `botasaurus-driver` (bundled Chrome automation, not yet inspected for whether it fetches its own binary) |
| PyPI resolution: `nodriver` | `pip3 index versions nodriver` | `0.50.3` resolves; `requires_dist` is lightweight (`mss`, `websockets`, `deprecated` only) — confirms it drives an already-installed Chrome over CDP rather than bundling one |
| PyPI resolution: `warcio` / `pywb` | both resolve | `1.8.1` / `2.10.0` — see `ARCHIVE-LANE.md` |
| Actual imports (installed today) | `python3 -c "import curl_cffi"` etc. for all 9 packages above | **all `ModuleNotFoundError`** — nothing in this family is installed; only registry resolution was checked, per the task's "no heavy installs" constraint |
| Maven-stack search | `find /home/user/projects -iname "*nutch*" -o -iname "*stormcrawler*" -o -iname "*browsertrix*"` | zero hits — no prior checkout of any of these three exists locally |

## A. Protocol impersonation — curl_cffi, tls-client, Scrapling (fetcher mode) vs webfold's transport TLS profile

**Why this is feasible now, not speculative:** `bench/stealth/PROBES/capture_clienthello.py`
already implements exactly the harness this lane needs — a raw local TCP
listener that records a client's TLS ClientHello bytes before any handshake
completes and computes JA3 independently, no third-party fingerprinting
service. `bench/stealth/SURFACES.md` §1/§1a and `bench/stealth/RESULTS.md` §1 already
used it to establish webfold's own TLS posture:

- webfold's proxy-path `TlsProfile::chrome_145()` **never sends a
  ClientHello at all** — curl rejects the malformed combined `--ciphers`
  string outright (`stealth.rs:343`, MEASURED, reproduced 4×). This is the
  built-in known-bad control for this lane (§ negative control, below).
- webfold's default no-proxy path (`transport` crate, rustls 0.23) is
  **UNMEASURED** for its actual ClientHello shape — source-traced as
  provably non-Chrome-shaped (fixed small cipher list, no GREASE) but never
  captured.
- Real Chromium 149's JA3 is already captured
  (`bench/stealth/PROBES/results/chromium-real.clienthello.json`) and is the
  reference row every new client below gets compared against.

**Lane definition:**

- **Fixture / oracle:** the existing `capture_clienthello.py` listener,
  unmodified, pointed at each candidate client in place of curl. Oracle =
  real Chromium's ClientHello **shape**, not a single JA3 hash — `RESULTS.md`
  §1's reproducibility note already established that real Chrome/BoringSSL
  randomizes extension order per connection, so a single fixed hash is not a
  valid target even in principle. The oracle is therefore: cipher-suite list
  is Chrome-sized and Chrome-ordered for TLS≤1.2, GREASE present in
  ciphers/extensions/curves, extension *set* is a superset match (ECH
  `65037`, ALPS `17613`, SCT `18`, session_ticket `35` all present), point
  formats = `[0]` only.
- **Targets, pinned:** `curl_cffi==0.16.3`, `tls-client==1.0.1`,
  `scrapling==0.4.15` (its `curl_cffi`-backed `Fetcher`, not its browser
  `Fetcher` — that's lane B). Pin exact versions in a `requirements.txt` +
  record the resolved wheel SHA-256 in the fixture registry — these
  libraries' JA3 targets shift version-to-version as they track new Chrome
  releases, so an unpinned run is not reproducible.
- **Paired measurement:** each candidate makes one request against the same
  local listener webfold's own proxy-path probe used, in the same process
  invocation shape (cold subprocess start, not a long-lived pool) — this
  keeps the comparison paired on "one client, one connection, one capture,"
  matching the existing `capture_clienthello.py` protocol exactly rather
  than inventing a new one.
- **Columns:**
  - *Quality* = oracle shape-match (graded: cipher-count match / GREASE
    present / extension-superset match / point-format match — 4 sub-checks,
    not a single pass/fail, since "matching Chrome" is genuinely graded per
    `SURFACES.md`'s own findings).
  - *Latency* = connect+handshake wall time, median of ≥5 cold invocations
    (REGRESSION-PLAN §7's single-seed ban).
  - *RSS* = process peak (`/proc/self/status`, single-process clients — no
    subprocess tree for curl_cffi/tls-client; Scrapling's browser mode would
    need whole-stack accounting but its curl_cffi mode doesn't).
- **Regression gate:** re-run against the same local listener on every PR
  touching webfold's `TlsProfile`/`stealth.rs`/`headless.rs` TLS paths; gate
  on shape-match regressing from last-known-good (REG-1's baseline column),
  not exact-hash equality (which would be a broken gate — see oracle note
  above).
- **Falsifiable negative control:** webfold's own current proxy-path curl
  invocation is the built-in known-bad fixture — it is **already MEASURED to
  send zero bytes** (SURFACES.md §1a: curl's argument parser rejects the
  flags before any network I/O). Any shape-match scorer that reports this
  path as passing, or as producing *any* JA3, is a broken scorer, not a
  working one. Null-comparator: capture the same candidate client against
  itself twice to establish the harness's own measurement noise floor before
  trusting any cross-client delta (REGRESSION-PLAN §7).
- **Feasibility:** all three packages **resolve on PyPI** (§0) — none are
  installed this pass. Installing them is a light `pip install`, not a
  "heavy browser install"; the command that would be run (not run this
  pass): `pip install curl_cffi==0.16.3 tls-client==1.0.1 scrapling==0.4.15`.
  Mark **INSTALLABLE, NOT RUN**.

## B. Stealth browsers — Camoufox, Patchright, SeleniumBase UC, undetected-chromedriver, Botasaurus

**Why this extends existing work instead of duplicating it:** `bench/stealth/SURFACES.md`
§3/§3a already found the load-bearing blocker for *webfold's own* engine —
its `lift` interpreter cannot execute `Object.defineProperty` against a
DOM-backed object at all, which is the construct every one of webfold's 12
stealth spoofs and most real anti-bot probe scripts use. That finding used a
specific probe battery (`bench/stealth/PROBES/probe_page.py` + `cdp_probe.py` +
`engine_isolation/*.html`) against Chromium, webfold, and Lightpanda. This
lane is the *same probe battery*, run against 5 more engines, reusing the
already-captured Chromium reference row (`bench/stealth/PROBES/results/chromium.cdp.json`)
rather than recapturing it.

**Probe matrix (per engine):** `navigator.webdriver`, `window.chrome`
presence, `navigator.plugins.length`, `cdc_*`/`__webdriver*`/`__selenium*`
automation artifacts, canvas/WebGL noise presence, header order/set
(`accept-encoding`, `sec-ch-ua`, `Sec-Fetch-*`), and — reusing lane A's
listener — the engine's outbound TLS ClientHello where it drives its own
network stack (most of these ride on a real browser's own TLS stack, so this
column may be N/A per engine; record that explicitly rather than omitting
the row).

| Engine | Resolves? | What it actually drives | Feasibility |
|---|---|---|---|
| Camoufox `0.5.6` | Yes (pypi) | A **patched Firefox build**, fetched separately via `camoufox fetch` (~200MB+ browser download) | **BLOCKED** — heavy browser fetch is explicitly out of scope this pass. Exact command: `pip install camoufox[geoip]==0.5.6 && camoufox fetch` |
| Patchright `1.63.0` | Yes (pypi + npm) | A patched Playwright; browser binaries fetched via `patchright install chromium` (~150–300MB Chromium download) | **BLOCKED** — same reason. Exact command: `pip install patchright==1.63.0 && patchright install chromium` |
| SeleniumBase (UC mode) `4.54.12` | Yes (pypi) | **The system's already-installed `chromium 149.0.7827.102`** (confirmed present at `/usr/bin/chromium` per `bench/stealth/RESULTS.md`'s environment note) via a matching chromedriver — only chromedriver (~10MB) would need fetching, not a browser | **FEASIBLE-CONDITIONAL** — package install is light; contingent on a chromedriver build matching Chromium 149 being obtainable. Recommend building this one first |
| undetected-chromedriver `3.5.5` | Yes (pypi) | Same pattern as SeleniumBase UC — patches a chromedriver binary, drives the local system Chrome, does not bundle a browser | **FEASIBLE-CONDITIONAL**, same reasoning |
| Botasaurus `4.0.97` | Yes (pypi) | Depends on its own `botasaurus-driver` package (not independently inspected this pass for whether *it* bundles a browser binary or drives the system one — this is the one open question in this row, flag it rather than guess) | **FEASIBILITY-NOT-CHECKED** — resolve `botasaurus-driver`'s own dependency chain before committing to build this one; do not assume it's as light as the two rows above |
| — reference — | | `nodriver 0.50.3` resolves and is confirmed lightweight (`mss`, `websockets`, `deprecated` only, per `requires_dist`) — it drives an existing Chrome over raw CDP with no bundled binary. Not one of the 5 named targets, but worth noting as the *lightest possible* comparison point if Botasaurus turns out to bundle its own browser | |

- **Oracle:** the existing Chromium-149-headless CDP capture
  (`bench/stealth/PROBES/results/chromium.cdp.json`) — reused as ground truth,
  not recaptured.
- **Columns:**
  - *Quality* = probe-battery match count against the Chromium oracle
    (does the engine present more Chrome-like than webfold's own
    already-BLOCKED engine, or more evasive than plain Selenium/Playwright
    with no stealth layer — both are meaningful reference points already in
    `SURFACES.md`).
  - *Latency* = navigation + full probe-battery wall time, median of ≥5.
  - *RSS* = **whole-process-tree peak**, cgroup-scoped — every one of these
    5 engines spawns a real browser subprocess tree, and
    `REGRESSION-PLAN.md` §5 already flags per-process-only RSS sampling
    (`/usr/bin/time`) as the standing gap in the Crawl4AI/Maxun/Steel lanes;
    do not repeat that mistake in a brand-new lane.
- **Regression gate:** pin both the tool version *and* the exact local
  Chromium build tested against (`149.0.7827.102` today) in the fixture
  registry entry — chromedriver-based tools track Chrome's patch cadence
  closely, and a stale pin silently breaks the moment the host's Chrome
  auto-updates. This mirrors the Firecrawl-pin-reconciliation lesson in
  `REGRESSION-PLAN.md` §3: record the pin in one place, don't let it drift
  across provenance files.
- **Falsifiable negative control:** webfold's own headless/CDP engine is the
  built-in known-bad fixture, already MEASURED BLOCKED in `SURFACES.md` §3a
  (`Object.defineProperty` unsupported). Include it in the same probe
  battery as a control row; if it ever reports non-BLOCKED without a
  corresponding engine fix landing, the harness is broken, not the engine.

## C. Large-scale indexing crawlers — Nutch, StormCrawler

- **BLOCKED — confirmed missing prerequisite, not just "heavy":** `which mvn`
  → not found (exit 1) on this host, though `java`/`javac` (OpenJDK 21.0.11)
  are present. Apache Nutch (1.x local/Hadoop-free mode is the minimal fair
  configuration) and Apache StormCrawler (a Storm topology, needs a Storm
  cluster or `LocalCluster` mode, plus Elasticsearch for its default index
  sink — no ES container exists in this repo's `docker-compose.yml`) both
  require a Maven (or Ant, for Nutch's binary distribution) build step this
  host cannot currently perform.
- **Minimal fair lane (once unblocked):** single domain, page cap N=50 —
  matching T2 Crawl4AI's existing 50-page block size
  (`bench/competitive/crawl4ai/`) so the result is comparable across lanes
  rather than an arbitrary new N — against the same local HTTP fixture
  server already built for T2. Nutch/StormCrawler's job boundary is
  crawl/index, not markdown extraction, so the oracle is crawl-completeness
  + segment/record count, not markdown quality (reusing T2's own
  page-marker smoke-check pattern, which `PARITY-MATRIX.md` already
  self-labels `DIRECTIONAL_T2_ONLY` — don't claim more rigor here than that
  pattern already claims for itself).
- **Columns:** crawl completeness (pages fetched / 50 expected), latency
  (wall time, with JVM/cluster startup **disclosed separately** from
  steady-state crawl time — this is the exact lesson `PARITY-MATRIX.md`'s
  Heritrix3 section already states: "isolating JVM startup from crawl time"
  is a named requirement, not an afterthought), RSS (whole JVM heap +
  process-tree peak).
- **Falsifiable negative control:** an empty seed list should complete with
  zero pages fetched and an explicit empty-crawl status, not hang or throw
  an unhandled exception.
- **Feasibility:** **BLOCKED-BY-SIZE and BLOCKED-BY-PREREQUISITE.** To
  unblock: install Maven (or use Nutch's Ant-bundled binary distribution)
  for Nutch; additionally add an Elasticsearch service to
  `docker-compose.yml` for StormCrawler's default sink. This is a
  multi-day infrastructure lift and is correctly the lowest priority of the
  four lane families in this document.

## D. Managed/unblocking APIs — Zyte, Bright Data, Oxylabs, ZenRows, ScrapingBee, ScrapFly, Jina Reader, Browserbase, Browserless

All nine: **BLOCKED — no authorized account.** This is the same boundary
`bench/stealth/RESULTS.md`'s own BLOCKED table already draws for "real
anti-bot-vendor scoring": sending live traffic to a third-party production
service without an engagement/authorization that covers it is out of scope,
even where (unlike an anti-bot vendor) the target is a legitimate commercial
API rather than a detection system — the risk here is unauthorized
commercial use and undisclosed cost, not security, but the "don't test a
live third-party production system without sign-off" line is the same one
already drawn in this repo. Jina Reader (`r.jina.ai`) has a public free-tier
endpoint that technically requires no account, but the same "don't send
uncoordinated live traffic to a third party's production system for a
benchmark" boundary applies to it too — it's not exempted just because it's
free.

**What a sanctioned eval would need, named and stopped there:**

1. An authorized account/API key for the specific vendor, stored as a secret
   (never read/written/committed — this repo's own harness floor already
   forbids this unconditionally, no exception for a "just testing" key).
2. A written budget cap agreed before the first request (e.g., "$50
   one-time, N requests, hard stop") — not an open-ended metered run.
3. A ToS review confirming the vendor's terms permit benchmarking and
   publishing comparative results — several of these vendors' terms
   restrict this explicitly; this is a legal-review line item, not an
   assumption to wave through.
4. The **same fixture set and oracle already built for other lanes**, so
   the comparison is apples-to-apples rather than a vendor-selected demo
   case: Track A's 54-HTML corpus + quality scorer for the
   extraction-quality-focused vendors (Zyte, ScrapingBee, ScrapFly,
   Jina Reader), T2's 50-page local-HTTP blocks for the crawl/unblocking
   vendors (Bright Data, Oxylabs, ZenRows), and the Steel/Maxun T3
   cold+warm session protocol for the browser-as-a-service vendors
   (Browserbase, Browserless).

No further design past this point — this section stops at "what would be
needed," per the task's explicit instruction.

## Cross-family summary

| Family | Lane exists today | Feasibility this pass | What's needed to unblock |
|---|---|---|---|
| Protocol impersonation (curl_cffi/tls-client/Scrapling-fetcher) | No | **INSTALLABLE, NOT RUN** — all 3 resolve on PyPI | `pip install` (light), then run against existing `capture_clienthello.py` listener |
| Stealth browsers — SeleniumBase UC, undetected-chromedriver | No | **FEASIBLE-CONDITIONAL** — drive already-installed local Chromium, only need matching chromedriver | Confirm chromedriver build matches Chromium 149 |
| Stealth browsers — Camoufox, Patchright | No | **BLOCKED** — require a browser binary fetch (200–300MB) | Explicit sign-off to perform a heavy browser install |
| Stealth browsers — Botasaurus | No | **FEASIBILITY-NOT-CHECKED** — depends on `botasaurus-driver`'s own binary policy, not inspected | Resolve `botasaurus-driver`'s dependency chain first |
| Indexing crawlers (Nutch, StormCrawler) | No | **BLOCKED-BY-PREREQUISITE** — no Maven on host | Install Maven/Ant; add Elasticsearch service for StormCrawler |
| Managed APIs (9 vendors) | No | **BLOCKED — no account** | Authorized account + budget cap + ToS review, per vendor |
