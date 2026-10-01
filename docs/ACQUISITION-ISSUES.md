# Webfold acquisition issue catalogue

> Historical requirements ledger, 2026-09-08. The original session artifacts
> and two referenced specification paths are not included in this checkout.
> Statements below are that session's reports and proposals, not current
> verified capabilities. Current paths and acceptance gaps are in
> [EXTRACTION-PIPELINE.md](EXTRACTION-PIPELINE.md) and
> [ADVERSARIAL-REVIEW.md](ADVERSARIAL-REVIEW.md).


**Status:** open · **Raised:** 2026-09-08
**Evidence base:** WANDR / DRACO benchmark sessions 2026-09-06..08 (see
`docs/plans/07-session12-parity-faces.md`). The original author attributed these issues to those runs; the current
review cannot independently reconstruct every observation from retained artifacts.
**Conformance:** fixes SHALL conform to `docs/rust-implementation-spec.md`
(hashtrinity faces, LOOP-EXEMPT discipline, REG-1 three-column gates) and slot
into the component model in [`ARCHITECTURE.md`](../ARCHITECTURE.md).

Failure classes are labeled **S** (search/discovery), **P** (page acquisition),
**I** (infrastructure). Reference engines are listed per issue; the stealth
baseline webfold already vendors (headless/CDP lineage from LightPanda + others)
is the substrate each fix extends.

---

## WA-1 — CLI search subcommand + SERP adapter face (S7, S8)

**Evidence.** The MCP server exposes `webfold_search`; the CLI exposes nothing.
Every benchmark driver hand-rolled Bing/DDG scraping, redirect decoding and
result parsing — three divergent implementations in one session.

**Requirement.** `webfold search "<query>" [--backend bing|ddg-lite|mojeek|api:<name>]`
SHOULD be added. Each backend SHALL be one adapter in a `search` face with a
common `SerpResult { url, title, snippet, position, backend }` output and
SHALL resolve provider redirects (`bing.com/ck/a?...u=a1<base64>`,
`duckduckgo.com/l/?uddg=<enc>`) before returning.

**Gate.** One driver query across all backends without any hand-written parsing;
redirect resolution verified by unit test on canned SERP fixtures.

**References.** SearXNG (metasearch aggregation pattern — spread rate across
engines, one normalized result stream); Apify fingerprint-suite SERP parsers.

---

## WA-2 — Blocked-vs-empty signal (S3, S5, S7)

**Evidence.** Bing RSS returned an empty channel; Mojeek returned 607 bytes of
nothing; DDG html returned a bot-check page. Webfold reported success in every
case. Three full collection runs produced **0 records silently** before a human
noticed the difference between "no results" and "we are blocked".

**Requirement.** Every search and fetch SHALL classify its outcome:
`RESULTS(n)` / `EMPTY` / `BLOCKED(class: bot-wall|rate-limit|auth|geo)` /
`ERROR(class)`, carried in stderr and an exit code. Callers SHALL be able to
branch on it.

**Gate.** Fixture tests per class; a WANDR driver run aborts (instead of writing
an empty JSONL) when `BLOCKED` rate exceeds a threshold.

**References.** LightPanda's CDP status surfaces; har-luster's response
classification.

---

## WA-3 — Escalation policy: chrome-only / 403 / CF-challenge → headless → flaresolverr (P1, P2)

**Evidence.** topuniversities.com QS Subject Rankings 2025 and
johnniewalker.com product grids: scrape returned page chrome ("1-30 of 1000",
"24 Items") with zero data — content is client-side JS. NDTV article: HTTP 403.
The components exist (headless/CDP from the LightPanda lineage, a flaresolverr
binary) and were never engaged, because nothing detects the condition.

**Requirement.** `scrape`/`fetch` SHALL detect: thin/chrome-only content
(signal: body text under threshold with high chrome-markup ratio), HTTP 403/429,
and CF-challenge markers, and SHALL escalate: static → headless CDP (stealth
profile) → flaresolverr, unless `--no-escalate`. The escalation step used SHALL
be reported.

**Gate.** QS rankings page returns ≥1 populated ranking row; NDTV returns text.
Escalation path logged per URL.

**References.** LightPanda (vendored base); Patchright/rebrowser-patches
(CDP `Runtime.enable` leak elimination); nodriver/zendriver (driverless
control, no webdriver flags); Camoufox (Firefox fingerprint injection —
note: WANDR's own verifier ships camoufox, proving the benchmark's fetch tier
expects this class).

---

## WA-4 — Self-acquired discovery at volume: identity + egress rotation (S4, S6)

**Evidence.** WANDR `roof_estimator_deployments` requires 120+ records built
from hundreds of queries. DDG lite succeeded exactly once per IP, then
throttled to zero; Bing served one consistent junk profile per IP. The binding
constraint is not engine choice — it is that every request came from ONE
identity (one IP, one cookie jar, one fingerprint), which free backends
correctly throttle.

**Thesis (webfold's own).** No SERP API is needed. Free backends sustain
volume when each request comes from a distinct, internally-consistent
identity: rotating egress + persistent per-identity cookie jars + one
UA/TLS/header profile per identity + per-identity pacing, with JS-render
fallback pooled the same way. This is the LightPanda/camoufox class applied as
a pool, not a single session.

**Requirement.** webfold SHALL provide an `identity` face: a
`Table<identity_id, Identity{proxy, cookie_jar, ua_profile, pacing_state}>`
(hashtrinity per the spec). `search`/`fetch`/`scrape` SHALL borrow the
next-best identity (least-recently-used, lowest failure rate — reuse
`modelfold::switchyard::Health`, the measured-latency fold, per identity),
persist its cookie jar across runs, and retire identities that trip
bot-walls until they rewarm. API-key backends MAY plug into the same face as
just another identity class, but are not required for the gate.

**Gate.** 300 queries/hour sustained for one hour across the pool with
`BLOCKED` rate under 5%, zero API keys; then WANDR `roof_estimator_deployments`
completes with ≥120 records through the official verifier.

**References.** LightPanda (pooled rendering contexts); camoufox
(fingerprint-consistent Firefox instances — WANDR's own verifier ships it);
patchright/rebrowser-patches (CDP hygiene for pooled browsers);
curl-impersonate / rquest (per-identity TLS+HTTP2 profile, pairs with
WA-7); SearXNG limiter config (pacing model per engine).

## WA-5 — Rate governance + politeness (I1)

**Evidence.** Drivers hand-rolled `sleep(11–15s)` per query; DDG lite died
anyway; six parallel hand-threaded fetches ran with no per-domain cap.

**Requirement.** The fetch/search faces SHALL carry per-domain token-bucket
politeness (default ≥2s jittered delay, configurable), global concurrency caps,
and `Retry-After`/429 honouring. Defaults SHALL be safe enough that a naive
caller cannot burn an IP in one run.

**Gate.** A 200-fetch mixed run against one domain completes with zero 429/403
escalations attributable to webfold's own pacing.

**References.** LightPanda's per-context pacing; SearXNG engine limiter config.

---

## WA-6 — Content-addressed fetch cache (I3)

**Evidence.** A Wikipedia page (104 KB) was fetched three times
across runs; every agent rerun re-paid network + rate-limit cost for identical
URLs.

**Requirement.** `fetch`/`scrape` SHALL cache by (normalized URL + fetch date)
in a content-addressed store (hashtrinity `Table` over the sangdb/S3 face per
the spec), with `--fresh` override and TTL. Cache hits SHALL be reported.

**Gate.** Second identical run: 100% cache hits, zero network calls.

---

## WA-7 — UA strategy + TLS-fingerprint class (P3)

**Evidence.** Cloudflare 1010 rejected the python-urllib signature while
curl/8.5.0 passed on the same endpoints (zai, platform.claude.com); claude.ai
served a JS challenge. UA choice decided success in-session, and every driver
picked its own string by hand.

**Requirement.** The fetch face SHALL own a UA/header-order strategy: real
browser UA pools, consistent header sets, and (behind a feature) TLS/HTTP2
fingerprint impersonation. Ad-hoc per-caller UA strings SHOULD be discouraged.

**Gate.** A UA-blocked endpoint (Cloudflare 1010 class) fetches successfully
through the default path without caller-supplied headers.

**References.** curl-impersonate; **rquest** (Rust — Chrome/Firefox TLS+HTTP2
impersonation, the direct in-ecosystem answer); camoufox (header/fingerprint
consistency model).

---

## WA-8 — Geo/market controls (I4)

**Evidence.** Bing served an AU-geo profile (`msockid`-tagged, AU results for
US-roofing queries), poisoning niche queries into irrelevance.

**Requirement.** `search`/`fetch` SHALL accept `--mkt`, `--cc`, `--lang` (SERP
params and Accept-Language) and SHALL route through a region-configurable
egress when a proxy is configured (WA-9).

**Gate.** Same query returns US-profile results under `--mkt en-US --cc US`.

---

## WA-9 — Egress/proxy wiring (I5)

**Evidence.** `proxy_start` exists as an MCP service and `src/proxy.rs` exists;
no CLI fetch/scrape/search path can route through a proxy today. All traffic
was single-IP, which is what throttles (WA-5 evidence) converted into hard
blocks.

**Requirement.** `search`/`fetch`/`scrape` SHALL accept `--proxy <url|profile>`
and profile sets (residential rotation is out of scope for webfold core; the
surface is in scope).

**Gate.** All three subcommands demonstrably egress via the local intercepting
proxy.

---

## WA-10 — Scrape output controls (P4)

**Evidence.** The Wikipedia page returned 104 KB truncated by the tool layer;
drivers hand-capped at 8–9 KB and risked losing deep-page sections (the World
Cup tables sat far down the page).

**Requirement.** `scrape` SHALL support `--max-bytes`, `--section <re>` and
`--json` (structured blocks), and SHALL report total-size vs returned-size so
truncation is visible to the caller.

**Gate.** Deep-section extraction on a 100 KB+ page without manual chunking.

---

## Priority and sequencing

| # | Issue | Unblocks | Needs |
|---|---|---|---|
| 1 | WA-1 + WA-2 | every benchmark driver; honest failures | — |
| 2 | WA-3 | JS sites (QS-class), 403 pages | — |
| 3 | WA-5 + WA-6 | sustained scraping without IP burn | — |
| 4 | WA-10 | deep-page evidence extraction | — |
| 5 | WA-7 + WA-8 + WA-9 | bot-walls, geo integrity | rquest feature, proxy profiles |
| 6 | **WA-4** | **WANDR real-task scoring on free backends** | proxy/egress profiles (residential pool or self-hosted exits) |

The original plan prioritized WA-4 for the WANDR number; its
inputs are the other issues (WA-7 fingerprints, WA-9 egress, WA-5 pacing) plus
proxy profiles. Everything else is hardening that lowers its judge-visible
failure rate.
