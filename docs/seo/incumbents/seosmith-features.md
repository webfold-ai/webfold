# Seosmith (hatchertechnology/seosmith) feature catalogue

Source read: `/tmp/claude-0/-home-user/0512be1d-602f-547c-8bf3-6b63d2d16cbb/scratchpad/incumbent-src/seosmith`. All `src/`, `docs/`, `fixtures/`, `tests/`, `scripts/`, `integrations/` and `examples/` paths below are relative to that root. Nothing was built or executed. The companion rule list is `/tmp/claude-0/-home-user/0512be1d-602f-547c-8bf3-6b63d2d16cbb/scratchpad/incumbent-out/seosmith-rules.tsv`.

## Implemented rules by family

Counts match the TSV: 88 lines = 85 catalog rules + 3 experimental candidate-only observation ids.

- content: 26 (`src/audit.rs:22-210` catalog, emitters per TSV)
- crawl: 17 (`src/audit.rs:45-210`, `src/parse.rs`)
- links: 34 (31 catalog rules + 3 candidate-only ids; `src/audit.rs`, `src/parse.rs`, `src/policy_candidate.rs:735-736,950`); includes all image rules (`src/audit.rs:278,413,421,424`, `src/parse.rs:216`)
- perf: 2 (`src/audit.rs:318,409`)
- schema: 1 (`src/audit.rs:352`, `invalid_json_ld`)
- security: 8 (`src/audit.rs:305,326,451`, `src/parse.rs:231,239,270,273,280`)
- a11y: 0 (the two alt-text rules are filed under links, per the task's images definition)
- geo: 0 (no E-E-A-T, AI-readiness or local rule is implemented; `docs/research/AUDIT-EXPANSION-RESEARCH.md` A22 is planned only)

Family placement follows the task's family definitions, including its statement that images belong to links, so every image rule (alt, size, structure, page-weight `large_image`) is under links. The tool itself has no family field. Severities are the tool's own `Critical`, `Alert`, `Warning` (serialized in lowercase, `src/model.rs:184-188`). Policy-layer advisories are always `Warning` (`src/policy.rs:103`).

Catalog agreement: the 85 ids in `rule!` (`src/audit.rs:22-210`) are identical, in the same order, to `fixtures/contracts/rules.json`, and none is duplicated. Every catalog id has an emission site. The rule `flags` set in `src/parse.rs` (`encoding_errors`, `multiple_title_tags`, `multiple_description_tags`, `missing_viewport`, `meta_in_body`, `relative_canonical`, `relative_hreflang`, `multiple_canonicals`, `pagination_not_linked`, `picture_without_img`, `duplicate_ids`, `form_on_http`, `insecure_form`, `missing_hsts`, `missing_csp`, `missing_nosniff`) are copied into findings by the loop at `src/audit.rs:364-368`.

## Planned or researched rules not implemented

Source for all items: `docs/research/AUDIT-EXPANSION-RESEARCH.md` (planning document dated 2026-11-01; its own text says "no audit behavior was changed"). Each item is a proposal, and some are capabilities rather than rules.

- A01 Structured-data validation: validate recognized types, property shapes, required and recommended properties, and unresolved local @id references (`docs/research/AUDIT-EXPANSION-RESEARCH.md`, section A, row A01)
- A02 Social-card validation: conflicting singleton values, incomplete cards, invalid URLs, broken preview images (same file, row A02)
- A03 Directive provenance and conflicts: per-user-agent HTML and header directive sets, googlebot handled separately (same file, row A03)
- A04 Canonical syntax, location and cycles: empty or malformed canonicals, canonical placed outside head, canonical to robots-blocked target, canonical cycles (same file, row A04)
- A05 Sitemap health and provenance: sitemap errors, redirects and timeouts tied to the source sitemap, duplicate membership (same file, row A05)
- A06 Sitemap freshness observations: retain lastmod, flag invalid or future dates and unchanged-date patterns (same file, row A06)
- A07 Near-duplicate main content: template removal, shingles or fingerprints, similarity clusters with excerpts (same file, row A07)
- A08 Duplicate H1 and template patterns: grouped repeated H1s and title/H1 combinations by page type (same file, row A08)
- A09 Main-content measurements: main-text count and hash, boilerplate ratio, readability, heading and text structure (same file, row A09)
- A10 Soft-404 candidates: successful responses resembling error templates or empty results, with corroboration required (same file, row A10; also `docs/s06/README.md`, which holds labelled corpus cases but no classifier)
- A11 Anchor and fragment validation: empty or non-descriptive anchors, malformed hrefs, missing fragment targets (same file, row A11)
- A12 Internal-link importance: unique followed inlinks, navigational depth, link position, weakly connected clusters (same file, row A12)
- A13 URL-variant and crawl-trap candidates: query, sort, filter, session and case or slash variant clusters (same file, row A13)
- A14 Hreflang cluster consistency: complete alternate sets, duplicate language or region mappings, disconnected clusters (same file, row A14)
- A15 Compression and cache policy: content encoding, encoded and decoded sizes, cache directives, validators, cache age (same file, row A15)
- A16 Asset impact and duplication: inverted dependency graph, identical assets at different URLs, bytes by type and origin (same file, row A16)
- A17 Image metadata and delivery: decoded dimensions and format, declared versus actual size, responsive descriptors, lazy-load attributes (same file, row A17)
- A18 Security and TLS detail: certificate expiry and hostname, redirect downgrade, policy-header contents (same file, row A18)
- A19 Static accessibility checks: missing labels, unnamed controls and links, iframe titles, invalid ARIA references, positive tabindex, zoom restrictions (same file, row A19)
- A20 Bounded custom extraction and assertions: configured selectors for SKU, price, author, timestamps (same file, row A20)
- A21 Content diagnostics: language-aware spelling, readability, title and content similarity (same file, row A21)
- A22 Authorship and machine-readable content: author, date and contact references, semantic sections, answer blocks; AI-readiness as optional heuristics (same file, row A22)
- B01 Source-versus-rendered SEO comparison: two observations of title, description, robots, canonical, headings, text, schema and links (same file, section B, row B01)
- B02 Browser failure diagnostics: console exceptions, failed requests, CSP and CORS failures (same file, row B02)
- B03 Mobile and desktop parity: indexability, content, canonical, hreflang, schema and links per viewport (same file, row B03)
- B04 Lighthouse lab diagnostics: LCP, CLS, FCP, TBT, unused resources, render-blocking work (same file, row B04)
- B05 Rendered accessibility: contrast, focus visibility and accessible-name diagnostics through a browser engine (same file, row B05)
- B06 Screenshot evidence: viewport and full-page images with render profile (same file, row B06)
- B07 Staging and authenticated audits: host allowlists, Basic Auth or session profiles, URL-list and sitemap-only modes (same file, row B07)
- B08 Search-bot policy simulation: robots and directives evaluated for named agents, matched rule preserved (same file, row B08)
- C01 Real-user performance: CrUX p75 LCP, CLS and INP joined by URL or origin, with device and window (same file, section C, row C01)
- C02 Search Console URL inspection: indexed status, Google-selected canonical, last crawl, with observation timestamp (same file, row C02)
- C03 Search-performance prioritization: clicks, impressions, CTR and position joined by URL, query, device, country and date (same file, row C03)
- C04 Search trend and overlap candidates: equivalent-period comparisons and query or page overlap (same file, row C04)
- C05 Analytics and business impact: landing sessions, conversions and value by page, with attribution window (same file, row C05)
- C06 Verified bot-log analysis: bot visit frequency, status mix, latency, verification method (same file, row C06)
- C07 Cross-source discovery and orphans: union of crawl, sitemap, Search Console, analytics, CMS and log sources (same file, row C07)
- C08 Optional backlink and SERP data: backlinks to broken or redirected URLs, competing pages, keyword snapshots (same file, row C08)
- D01 Finding lifecycle: new, persisting, changed, resolved, reopened and not-observed states (same file, section D, row D01)
- D02 Comparable-run signature: normalized scope, follow policy, render and auth profiles, validator versions, configuration digest (same file, row D02)
- D03 Coverage-aware comparison: per-URL and per-rule pass, fail, unknown and not-applicable states; partial runs must not resolve findings (same file, row D03)
- D04 URL observation history: exact fetched URL with comparison key, tracking status, redirects, canonical, directives, content hash, links (same file, row D04)
- D05 Multiple finding identities: entity-level identity for schema items, multiple assets and multiple anchors (same file, row D05)
- D06 Content and graph change tracking: similarity delta, added or lost links, depth changes, isolated pages (same file, row D06)
- D07 Staging and migration comparison: source-to-target host and path mapping with expected redirects (same file, row D07)
- D08 Independent-tool comparison: import of authorized JSON or CSV exports from other crawlers, with rule mapping (same file, row D08)
- D09 Fixture benchmark: labelled precision and recall corpus across static, malformed, redirect, bot, sitemap, multilingual, schema and JavaScript cases (same file, row D09)
- D10 Performance distribution: repeated lab runs with sample count and spread, rolling field windows (same file, row D10)
- D11 Segmented trends: URL pattern, template, locale, device, content type and discovery source segments (same file, row D11)
- D12 Evidence and remediation metadata: source locator, actual and expected values, confidence, fix guidance, artifact hashes (same file, row D12)
- D13 Baseline-aware CI policy: fail on new critical findings, lost indexable pages, broken migration mappings, budget regressions (same file, row D13)
- D14 Business-impact ranking: severity, confidence, reach, traffic exposure and effort kept separate (same file, row D14)

Not counted above (named gates, not rule ids): S13 authorized staging profiles and S16 baseline CI are advertised as `false` (`docs/operations/README.md`, capability section); S14 schema-3 wire delivery and receiver validation are not implemented (`docs/contracts/s14-wire-proposal.md`, `docs/contracts/s14-wire-prototype.md`); S06 soft-404 and shared-template review candidates are deferred (`docs/s06/README.md`)

## Capabilities beyond rules

Crawl queue and durability
- SQLite in WAL mode with a `jobs` table and a `frontier` table keyed by (job_id, url); each frontier row carries depth, in_sitemap, resource flag and the serialized page checkpoint (`src/store.rs:28-63`, `src/store.rs:186-214`).
- Queue cap: at most 100 jobs in queued, running, local or unacknowledged-report states; overflow returns a conflict (`src/store.rs:135-136`).
- Idempotent submission: an identical request_id is accepted without a new job; a different request body under the same id is refused (`src/store.rs:101-134`).
- Recovery on startup: `running` standard jobs return to `queued`; `queued` or `running` jobs without an execution mode are marked `failed` with `ambiguous_pre_mode_job`; local jobs become `local_only` (`src/store.rs:80-93`).
- Frontier checkpoint after each page: discoveries are written before the page checkpoint (`src/crawler.rs:304-305`).
- Exclusive process lock file `<db>.lock`, taken by `serve`, `crawl` and operations start (`src/main.rs:139-146`, `src/operations.rs:216-233`).
- Only one crawl runs at a time; the delivery worker runs in its own task (`src/main.rs:234-262`).
- Ordering: queue claim by created time then id; resource frontier entries are scheduled after page entries (`src/store.rs:152-157`, `src/store.rs:215-231`).

Crawl scope and politeness
- Exact host scope: scheme http or https, same host string, no explicit port, no userinfo (`src/model.rs:76-82`). `www` and bare domain are not equated (`docs/COVERAGE.md`).
- Request validation: http(s) only, no credentials, no custom port, no query or fragment on the seed, max_pages 1..20,000, max_resources 0..20,000 (default 500), max_duration_seconds 10..7,200, delay_ms 1,000..60,000, unknown fields rejected (`src/model.rs:10-75`).
- Per-request delay before each page fetch and each sitemap fetch (`src/crawler.rs:130`, `src/crawler.rs:211`).
- Overall deadline: wall clock from start time, checked before each fetch; stop reason `time_limit` (`src/crawler.rs:161-194`).
- Fragments removed from all discovered URLs (`src/model.rs:235-243`).
- Link discovery is suppressed for pages with meta robots `nofollow` or `none`, and for links with rel nofollow, sponsored or ugc (`src/crawler.rs:238-248`).
- Discovery cap: frontier size bounded at (max_pages + max_resources) × 10 for page and resource discovery, and max_pages × 10 for sitemap URLs; overflow sets `discovery_truncated` (`src/crawler.rs:243`, `src/crawler.rs:140`, `src/store.rs:198-212`).
- Resources (images, scripts, stylesheets, media, preloads, CSS url()) are fetched on a separate budget and do not consume page budget (`src/store.rs:215-231`, `docs/EXTRACTION.md`).
- Redirects are never followed by the HTTP client; each `Location` target is queued explicitly (`src/fetch.rs:106`, `src/crawler.rs:266-275`).
- Response body cap 4 MiB per response (`src/fetch.rs:11`, `src/fetch.rs:128-141`); HTTP timeout 20 s and connect timeout 5 s (`src/fetch.rs:108-109`).
- Destination checks: DNS is resolved with a 5-second timeout and every address must be public; the checked addresses are pinned into the request (`src/fetch.rs:83-111`). Excluded ranges include loopback, RFC 1918, link-local, CGNAT, documentation, benchmark, multicast, and IPv6 ULA and link-local, with IPv4-mapped IPv6 unwrapped (`src/fetch.rs:33-78`).
- Proxy environment variables are ignored (`src/fetch.rs:105`, `src/delivery.rs:37`).
- User agent is `Seosmith/<version> (+https://github.com/hatchertechnology/seosmith)` (`src/fetch.rs:26-29`).
- Robots compliance is applied with user-agent token `Seosmith` (`src/crawler.rs:19-27`).

Robots and sitemap handling
- robots.txt is fetched per origin before its pages: 200 is parsed; 404 and 410 mean allow-all; 401 and 403 mean disallow-all; any other status fails the crawl with `robots_unavailable` (`src/crawler.rs:31-45`, `src/crawler.rs:164-166`, `src/crawler.rs:196-203`).
- Disallowed URLs are recorded as page observations with `blocked_by_robots`, not fetched (`src/crawler.rs:210-236`).
- Sitemap discovery: `Sitemap:` lines in robots.txt (in-scope only), otherwise `/sitemap.xml` (`src/crawler.rs:95-115`).
- Sitemap files: up to 20 sitemap fetches; 404 and 410 are ignored; other failures mark the map incomplete; a sitemap URL disallowed by robots marks it incomplete (`src/crawler.rs:118-150`).
- Sitemap indexes are followed; plain sitemaps add in-scope `<loc>` entries with in_sitemap set; gzip bodies are decompressed up to the 4 MiB cap (`src/crawler.rs:46-94`, `src/crawler.rs:132-143`).
- Sitemap discovery runs under a 60-second timeout; a timeout is treated as incomplete (`src/crawler.rs:167-175`).
- More than 100,000 `<loc>` entries in one file is an error (`src/crawler.rs:87`).

Redirect handling
- Each HTTP `Location` is stored in `Page.redirect` and queued as a target at depth + 1 (`src/parse.rs:38-42`, `src/crawler.rs:266-275`).
- Meta-refresh target is treated as a redirect target (`src/model.rs:173-175`).
- Redirect chains and loops are computed over observed pages by walking `redirect_target()` with a visited set (`src/audit.rs:572-589`).

Canonical and hreflang relationships
- HTML canonical: first link rel=canonical after base resolution; multiple canonicals are flagged; HTTP `Link` canonical is a fallback when no HTML canonical exists (`src/parse.rs:151-176`, `src/extract.rs:208-235`).
- Hreflang: from link elements and from HTTP Link headers with alternate rel; x-default is special-cased (`src/parse.rs:157-165`, `src/extract.rs:236-244`, `src/audit.rs:527-570`).
- Target state for canonical, hreflang and navigation relationships: `checked`, `blocked`, `fetch_failed`, `outside_scope` or `not_fetched` (`src/crawler.rs:376-392`, `src/model.rs:106-113`).
- Canonical target checks are done against observed pages only; no separate fetch is made for a target that was not queued (`src/audit.rs:512-526`).

Duplicate detection method
- Titles and descriptions: exact string equality over the stored value (`src/audit.rs:233-241`).
- Body content: SHA-256 of whitespace-normalized body text with script, style, noscript and template ancestors removed; exact equality (`src/parse.rs:242-267`, `src/audit.rs:236`).
- No shingling, fingerprinting or near-duplicate clustering is implemented (`docs/research/AUDIT-EXPANSION-RESEARCH.md` A07).

Structured data extraction
- JSON-LD: each `script[type]` with media type application/ld+json; up to 64 blocks; blocks over 65,536 bytes recorded as `block_limit` with no data; JSON parse errors recorded as `invalid_json at line:column`; scalar top-level values recorded as `expected_object_or_array` (`src/extract.rs:408-440`).
- Microdata: each top-level `[itemscope]` is converted to types, id and properties, with nested items, itemref targets, a 2,000-node budget and nesting depth 16 (`src/extract.rs:247-345`, `src/extract.rs:441-457`).
- Open Graph and Twitter: all meta with property or name starting og: or twitter:, lowercased, kept as arrays; at most 128 values per map (`src/extract.rs:356-380`).
- Retained structured and social data is capped at 262,144 serialized bytes; oversize entries are dropped and `extraction_truncated` is set (`src/extract.rs:461-469`).
- Remote contexts are not fetched and scripts are not run (`src/extract.rs:1`, `docs/EXTRACTION.md`).
- No schema.org validation, no rich-result eligibility and no social-card validation exist; extraction only (`docs/EXTRACTION.md`, `docs/COVERAGE.md`).

Other extraction
- Charset detection: BOM, then Content-Type charset, then meta charset or http-equiv content-type, UTF-8 fallback; replacement errors recorded (`src/extract.rs:142-175`).
- Meta refresh delay and target (`src/extract.rs:381-406`).
- Resource dependencies: img src and srcset, picture source srcset, script src, link stylesheet, preload and modulepreload, iframe, audio and video sources, video poster, CSS url() and @import, inline style and style elements (`src/extract.rs:470-517`, `src/extract.rs:78-141`).
- Links keep nofollow, sponsored and ugc booleans plus the tokenized rel list (`src/parse.rs:177-193`).
- Language: html lang first, Content-Language header fallback, with `language_source` recorded (`src/parse.rs:96-112`).
- Headings h1 to h6 with text capped at 1,024 characters (`src/parse.rs:218-221`, `src/parse.rs:293-295`).

Scoring and prioritisation
- There is no numeric score. Findings carry a three-level severity from the rule catalog (`src/audit.rs:22-210`, `src/model.rs:184-188`).
- Findings are sorted by URL then rule id (`src/audit.rs:600`).

Versioned rule contracts
- Engine version is the crate version `0.2.0`; ruleset version is `2026-11-01.1`; report schema version is 1 for legacy reports (`src/model.rs:6-8`, `Cargo.toml`).
- `seosmith rules` and `GET /v1/rules` emit the catalog (id, severity, description) (`src/main.rs:124-134`, `src/api.rs:25`).
- Experimental policy catalog (`s14-1`) has 11 entries (8 legacy rule ids plus `alternates_observed`, `external_target`, `external_link`), classified as advisory, observation or policy_violation, each with a fixed reviewed_at, source URL and fix guidance (`src/policy.rs:80-97`).
- Evidence contract v2 (S01 extension v1, schema 2): opt-in with `--evidence-contract-v2` or `SEOSMITH_EVIDENCE_CONTRACT_V2=true`; builds a canonical policy JSON (policy, engine, ruleset and validator versions, seed, crawl limits, check_external_links) with a SHA-256 signature, observations, evaluations and per-rule coverage for all 85 catalog rules (`src/contract.rs:180-417`, `docs/contracts/s01-v2.md`). Only three evaluation state tuples are allowed: eligible/completed/pass-or-fail, ineligible/not_attempted/not_applicable, and unknown/not_attempted/unknown (`docs/contracts/s01-v2.md`). Coverage denominators are all stored pages including resources (`src/contract.rs:262-285`). Bounds: 128 observations, 512 evaluations, 1 MiB extension, 16 MiB report, 40,000 pages and 400,000 findings (`src/contract.rs:8-11,186-187,406-414`). Only `missing_title` gets pass or fail evaluation; other rules get fail (finding present) or unknown `legacy_not_instrumented` (`src/contract.rs:286-372`).
- Experimental local schema 3 (S14) with `--advisory-policy` and `SEOSMITH_ADVISORY_POLICY`: thresholds and intent flags, a candidate and manifest with record ids, one-shot `crawl` only (`src/policy.rs:110-244`, `src/policy_candidate.rs:704-1111`, `src/main.rs:21-22,79-93,170-177`, `docs/contracts/s14-policies.md`).
- Feature-gated wire prototype `s14-wire-1` (`policy-wire-prototype` Cargo feature, off by default; used only by examples): `src/policy_wire_prototype.rs`, `Cargo.toml`, `examples/make_wire_*.rs`, `docs/contracts/s14-wire-prototype.md`.

Configurable policies
- AdvisoryPolicy fields: title_min 15, title_max 60, description_min 50, description_max 160, words_min 100, links_max 200, require_indexable false, forbid_redirects false; validation requires min <= max and values <= 1,000,000 (`src/policy.rs:8-54`).
- Policy file: at most 64 KiB, JSON, unknown keys rejected (`src/main.rs:79-93`, `src/policy.rs:8-9`).
- Policy-layer overrides: the affected rules are removed and re-added using the policy thresholds, always severity Warning, and noindex or http_redirect become violations only with require_indexable or forbid_redirects (`src/policy.rs:110-215`).
- Policy output is local only; `serve` rejects the option, and an operations start rejects it (`src/main.rs:99-104`).

HTTP API endpoints (see "Numbers" for the total)
- POST /v1/runs: submit a CrawlRequest; 202 with request_id (also for an identical retry); 400 for invalid request; 409 for conflict or queue full (`src/api.rs:21,54-73`).
- GET /v1/runs/{id}: job view with request_id, state, delivery_state, attempts and error; 404 if unknown (`src/api.rs:22,75-80`, `src/store.rs:319-333`).
- GET /v1/runs/{id}/report: the stored report JSON bytes, 404 if unavailable (`src/api.rs:23,82-87`).
- POST /v1/runs/{id}/cancel: cancels queued or running work; 202 accepted, 409 if the job was not cancellable (`src/api.rs:24,89-94`).
- GET /v1/rules: the rule catalog (`src/api.rs:25`).
- GET /health/live: 204, no credential (`src/api.rs:27`).
- GET /health/ready: 204 when SQLite answers, 503 otherwise, no credential (`src/api.rs:28,96-103`).

Storage
- SQLite via sqlx, pool of 4 connections, WAL journal, 10-second busy timeout (`src/store.rs:28-40`).
- Tables: `jobs` (id, request JSON, state, started_at, report JSON, report_hash SHA-256, error, delivery_state, attempts, next_attempt, discovery_truncated, created, execution_mode) and `frontier` (job_id, url, depth, in_sitemap, page JSON, resource) (`src/store.rs:41-63`).
- Storage columns are added in place when missing (`src/store.rs:49-79`).
- Reports larger than 16 MiB are refused (`src/store.rs:292-295`, `src/operations.rs:22`).
- Retention: delivered jobs older than 30 days (by `created`) have their frontier rows deleted and their report column nulled; pending or rejected deliveries are not expired (`src/store.rs:385-390`). Note: the README says acknowledged details expire 30 days after acknowledgement; the code uses job creation time.

Delivery worker (push to HTP)
- Background loop every 5 seconds, separate from the crawl worker (`src/main.rs:204-225`).
- Sends one pending report per tick, oldest first, with `Authorization: Bearer` from the HTP ingest credential and `Idempotency-Key` set to the request id (`src/delivery.rs:46-75`, `src/store.rs:344-355`).
- Envelope: `delivery_id`, `sha256` of the exact report JSON string, and `report_json` as a string (`src/model.rs:219-224`, `src/delivery.rs:45-58`).
- Receipt must be 2xx, at most 4,096 bytes, with `accepted: true`, matching delivery_id and matching sha256; otherwise retry (`src/delivery.rs:64-74`, `src/model.rs:225-230`).
- HTTP 413 for a report above 4,952,756 bytes marks it `rejected` with `htp_report_limit` (`src/delivery.rs:11,61-62,86-88`, `src/store.rs:368-377`).
- Other failures: `htp_delivery_failed`, attempts incremented, backoff 30 × 2^min(attempt,7) seconds, capped at 3,600 seconds (`src/store.rs:378-384`).
- Delivery client: no redirects, no proxy, 5-second connect timeout, 30-second total timeout (`src/delivery.rs:29-41`).
- HTP ingest endpoint must be HTTPS; the service check is in `service_url` (`src/fetch.rs:150-165`, `src/main.rs:187-190`).

Exports and report formats
- One report format: JSON (`src/model.rs:202-218`, `src/main.rs:180`). CSV, sitemap and XLSX output are not produced (`docs/COVERAGE.md`).
- `crawl` prints the pretty JSON report to stdout (`src/main.rs:180`).
- Operations `report` writes stored bytes to stdout; `export` writes them to a new 0600 file and returns sha256 and byte count (`src/operations.rs:331-390`).
- No WARC, WACZ or screenshot archive (`docs/COVERAGE.md`).

Scheduling
- No built-in recurring scheduler and no outbound job-claim protocol; jobs are submitted through the API, the CLI, or the operations adapter (`README.md`, "Thor deployment" section).

Diffing between audits
- No diff or comparison of two audits exists in the code. Planned as D01 to D08 (`docs/research/AUDIT-EXPANSION-RESEARCH.md`). The S15 offline comparison harness compares labelled fixtures only (`scripts/s15/compare.py`, `docs/s15/README.md`).

Operations adapter (local CLI for agent hosts)
- Exit codes: 0 for any completed invocation even when the crawl is partial or failed; 1 for invocation or storage errors, with compact JSON on stderr; 2 for clap syntax errors (`docs/operations/README.md`, "Status, cancellation and failure").
- `seosmith operations capabilities`, `start`, `status`, `cancel`, `report`, `export` (`src/operations.rs:25-52`, `src/main.rs:28-33`).
- Capabilities JSON: adapter_version 1, engine and schema and ruleset versions, transport `local_cli`, operations list, limits, `advanced` flags all false, delivery `disabled`, authentication `local_os_account` (`src/operations.rs:54-65`).
- Start requires an absolute database path and explicit bounds on the request file; request file at most 16 KiB; a retry of the same id only returns status (`src/operations.rs:67-93`, `src/operations.rs:216-276`, `src/operations.rs:331-340`).
- Start runs the crawl synchronously under the request max_duration_seconds timeout (`src/operations.rs:278-329`).
- Status reports execution_state (`terminal`, `active` or `unknown`) and worker_active from the lock file (`src/operations.rs:161-184`).
- Cancel reports cancel_accepted and cancellation_terminal (`src/operations.rs:331-389`).
- Database files are created with mode 0600 on Unix (`src/operations.rs:223,243,367-371`). Export uses create_new, so existing paths and symlinks are refused (`src/operations.rs:367`, `docs/operations/README.md`).
- Existing legacy crawl and serve databases are rejected by the adapter through the `operations_scope` table marker (`src/operations.rs:115-135`, `docs/operations/README.md`).

Authentication and authorization
- Service API: bearer token from `SEOSMITH_API_TOKEN` or `SEOSMITH_API_TOKEN_FILE`, minimum 32 characters; compared as SHA-256 digests with constant-time equality; 401 otherwise; all /v1 routes protected, health routes not (`src/main.rs:43-51`, `src/api.rs:32-52`).
- Responses on protected routes carry `Cache-Control: no-store` (`src/api.rs:51`).
- Request body limit 16 KiB on all routes (`src/api.rs:29`).
- HTP delivery: bearer token from `HTP_INGEST_TOKEN` or `HTP_INGEST_TOKEN_FILE`, minimum 32 characters (`src/main.rs:43-51`, `src/delivery.rs:29-33`).
- The API token and the HTP token are distinct and never shared (`README.md`, "Service configuration").

Deployment
- Dockerfile: rust:1.98.1-bookworm build, debian:bookworm-slim runtime, non-root UID 10001, `/data` volume, EXPOSE 8080, default CMD `serve` (`Dockerfile`).
- Default bind for `serve` is 127.0.0.1:8080; env overrides via SEOSMITH_BIND (`src/main.rs:34`).
- Kubernetes manifests: `deploy/kubernetes.yaml` (generic example), `deploy/thor/` and `deploy/thor-application.yaml` (Argo CD, manual sync) (`deploy/`).
- CI: fmt, clippy with warnings as errors, tests, S06 Python fixture corpus, S15 check script, docker build (`.github/workflows/ci.yml`).
- Graceful shutdown on SIGTERM or Ctrl-C (`src/main.rs:53-64`, `src/main.rs:182-240`).
- Logging through tracing with `RUST_LOG`-style env filter defaulting to `seosmith=info` (`src/main.rs:67-72`).

Test and benchmark tooling (not runtime capabilities)
- Rust tests: `tests/backend.rs`, `tests/contract.rs`, `tests/extraction.rs`, `tests/operations.rs`, `tests/s15_fixtures.rs`, unit tests in `src/`.
- Node and Python checks: `scripts/check-contract-vectors.mjs`, `scripts/check-s14.mjs`, `scripts/test-s14.mjs`, `scripts/s15/*`, `tests/s06/test_fixtures.py`, `tests/s15/*.py`.
- Examples: `examples/s15_controlled.rs` (in-memory transport benchmark), `examples/make_*.rs`.
- Integration verification against HTP: `integrations/htp/verify-contract.mjs`, `integrations/htp/seosmith.test.mjs`.

## Data the tool records per page and per site

Per page observation (`Page`, `src/model.rs:123-158`; stored as JSON per frontier row, `src/store.rs:252-270`)
- url (exact stored string after fragment removal); depth; in_sitemap; status (HTTP code, optional); error; blocked_by_robots
- content_type; bytes (body length); ttfb_ms (time until response headers)
- title (first head title, up to 2,048 characters); description (first meta description, up to 2,048); language; language_source (`html` or `http_header`); encoding (decoder name)
- robots (combined X-Robots-Tag and robots or seosmith meta text)
- canonical (effective canonical URL); header_canonical (from HTTP Link)
- redirect (HTTP Location, normalized)
- headings: list of (level 1 to 6, text up to 1,024 characters)
- links: list of url, nofollow, sponsored, ugc, rel tokens, text (up to 256 characters); up to 2,000 anchor or area elements
- images: list of url, alt (optional), width present, height present; up to 2,000 img elements
- alternates: list of language and url (from HTML and header)
- body_hash (SHA-256 of normalized body text); words; dom_nodes
- flags: list of rule-like flag strings used by the audit (see the rules file), and `extraction_limit`
- is_resource (true for resource observations)
- refresh_delay; refresh_target
- relationships: list of kind, url, descriptor, resource, state (kinds: navigation, canonical, canonical_header, hreflang, hreflang_header, meta_refresh, image, image_candidate, script, stylesheet, preload, modulepreload, iframe, audio, video, source, video_poster, css_url; up to 2,000 per page) (`src/extract.rs:22-53`, `docs/EXTRACTION.md`)
- structured_data: list of format (`json_ld` or `microdata`), data (optional JSON), error (optional)
- open_graph and twitter: maps from tag name to list of values
- extraction_truncated

Per finding (`Finding`, `src/model.rs:189-200`)
- key (SHA-256 of rule and url, or the policy namespace `seosmith-s14-finding-v1` for policy findings) (`src/audit.rs:213-223`, `src/policy.rs:99-109`)
- rule; severity (`critical`, `alert` or `warning`); url
- evidence (first observed value); evidence_items (every distinct observed value, up to 2,000 per rule and page)
- details: status, bytes, ttfb_ms, words, dom_nodes, observation_count, or a classification for policy findings (`src/audit.rs:593-597`, `src/policy.rs:107`)

Per site audit report (`Report`, `src/model.rs:202-218`)
- schema_version (1; 2 with evidence contract; 3 with policy guidance); engine_version; ruleset_version
- request (the CrawlRequest used)
- started_at; finished_at
- outcome (`completed`, `partial`, `cancelled` or `failed`); stop_reason (see below); coverage_complete
- pages (list of Page); findings (list of Finding)
- evidence_contract (optional, v2): policy canonical JSON and signature, comparison_key, observed_at interval, observations (entity_id, source_locator, state, unknown_reason), evaluations (rule, rule_version, entity_id, eligibility, attempt, outcome, unknown_reason, actual, expected, confidence, finding_key), coverage per rule (`src/contract.rs:23-100`)
- policy_guidance (optional, policy path): version, config, catalog, candidate, manifest (`src/policy.rs:69-78`)
- Stop reasons written to `stop_reason`: `frontier_exhausted`, `cancelled`, `time_limit`, `robots_unavailable`, `page_limit`, `resource_limit`, `sitemap_incomplete`, `fetch_failures`, `discovery_or_extraction_limit`, `legacy_checkpoint_metadata` (`src/crawler.rs:160-349`)

Per job record (store, `src/store.rs:19-26`, `src/store.rs:41-45`)
- request_id; state (`queued`, `running`, `completed`, `partial`, `cancelled`, `failed`, `local_queued`, `local_running`, `local_only`); delivery_state (`pending`, `delivered`, `rejected`); attempts; error (`htp_delivery_failed`, `htp_report_limit`, `crawl_internal_error`, `ambiguous_pre_mode_job`, `adapter_deadline_exceeded`); execution_mode; discovery_truncated

Per relationship target state, derived at report time (`src/crawler.rs:360-393`)
- checked, blocked, fetch_failed, outside_scope, not_fetched

## Stated limits

- JavaScript is not executed; HTML is parsed as source only, and client-rendered sites can be audited incorrectly (`docs/COVERAGE.md`, "HTML is parsed without JavaScript"; `README.md`, "Fetching is HTTP only; scripts and form actions are never run").
- Browser-rendered crawling and authenticated crawling are not implemented (`docs/COVERAGE.md`).
- `www` and bare domain are not treated as the same host (`docs/COVERAGE.md`).
- `completed` does not prove every page on the site was discovered, reachable by every visitor, or indexed by Google (`docs/COVERAGE.md`, "Coverage semantics").
- Severities and thresholds are Seosmith policies, not Google ranking factors (`docs/COVERAGE.md`).
- TTFB is time to response headers including connection and TLS, not Core Web Vitals (`docs/COVERAGE.md`).
- An external link without nofollow is not flagged as an SEO error (`docs/COVERAGE.md`).
- Structured data is extracted, not validated; no schema.org or rich-result compliance is claimed (`docs/EXTRACTION.md`).
- No remote JSON-LD contexts are fetched (`docs/EXTRACTION.md`).
- Open Graph and Twitter values are extracted, with no missing-social or social-card validation (`docs/EXTRACTION.md`).
- No WARC or WACZ archive, no visual replay, no broad keyword or backlink index (`docs/COVERAGE.md`).
- Only JSON machine reports are produced; CSV and sitemap generation are left to HTP (`docs/COVERAGE.md`).
- Automatic HTTP redirects are disabled; redirects are only queued (`README.md`, "Implemented"; `src/fetch.rs:106`).
- Exact-host scope only; no subdomain crawling (`README.md`; `src/model.rs:76-82`).
- Single service instance serves one HTP website credential (`README.md`, "Service configuration").
- Not highly available; single-node SQLite design (`README.md`, "Thor deployment").
- A retained volume is not a backup (`README.md`).
- Reports larger than 16 MiB are refused and must be produced with a smaller scope; no chunking (`docs/EXTRACTION.md`, `src/store.rs:292-295`).
- Legacy HTML checkpoints without encoding data cause resumed runs to be partial (`src/crawler.rs:327-329`, `docs/EXTRACTION.md`).
- Experimental S14 local output is one-shot only, is never queued for delivery, and is not accepted by the receiver (`docs/contracts/s14-policies.md`, `src/main.rs:94-98,170-177`).
- Schema 3 reports must not be sent to production HTP (`src/policy.rs:220-221`, `docs/contracts/s14-policies.md`).
- Advisory policy and evidence contract v2 cannot be combined (`src/main.rs:75-78`).
- Operations adapter: no HTP credentials or delivery; `advanced` capabilities (evidence v2, authorized staging, baseline CI) advertised false; a worker killed mid-run leaves unknown state; no automatic retry or resume (`docs/operations/README.md`, `docs/operations/DESIGN.md`, `src/operations.rs:54-65`).
- No scheduler, no webhook, no job-claim protocol to HTP; the HTP-side scheduler is a future addition (`README.md`, "HTP push protocol").
- Inferred from code: duplicate content is an exact SHA-256 match only, with no near-duplicate detection (`src/audit.rs:236,484`; A07 in `docs/research/AUDIT-EXPANSION-RESEARCH.md` is planned).
- Inferred from the rule catalog (`fixtures/contracts/rules.json`): there is no accessibility rule beyond the two alt-text checks, no security header rule beyond HSTS, CSP and nosniff, no cookie rule, and no legal or GEO rule (`src/parse.rs:269-281`, `src/audit.rs:413-421`).
- The S06 soft-404 and shared-template candidates are a labelled corpus only, with no classifier (`docs/s06/README.md`).
- S15 is a comparison harness over two metadata rules and controlled fixtures; it is not a validator (`docs/s15/README.md`).
- Agent-addressed text: `docs/operations/README.md` is titled for Codex, Claude and Pi and `README.md` has an "Agent operations" section; both were read as documentation data. No instructions addressed to an AI or agent were found in the repository (grep for injected-instruction phrases returned none).
- Performance numbers are not claimed; native database and API performance are unverified (`docs/contracts/s14-wire-prototype.md`).
- Lineage: rule selection and categories were informed by SEOnaut at commit a67387f; the implementation is Rust, not a fork, and rule ids, severities and thresholds are Seosmith-specific (`docs/ATTRIBUTION.md`, `docs/COVERAGE.md`). Findings do not claim identical upstream results (`README.md`).
- The operations adapter has no HTP credentials or delivery, and a killed worker leaves execution state unknown; no automatic resume or retry (`docs/operations/README.md`).

## Numbers

- Total implemented rules (TSV lines): 88 = 85 catalog rules (`fixtures/contracts/rules.json`, `src/audit.rs:22-210`) + 3 experimental candidate-only observation ids (`src/policy_candidate.rs:735,736,950`).
- Total planned rules and capabilities listed above: 52 (`docs/research/AUDIT-EXPANSION-RESEARCH.md`: A01-A22 = 22, B01-B08 = 8, C01-C08 = 8, D01-D14 = 14).
- Total HTTP endpoints: 7 method-and-path pairs in the router (`src/api.rs:21-28`): POST /v1/runs, GET /v1/runs/{id}, GET /v1/runs/{id}/report and POST /v1/runs/{id}/cancel (4 under /v1/runs), plus GET /v1/rules (5 /v1 routes in total), plus GET /health/live and GET /health/ready (2 unauthenticated probes). Counted by reading the `.route(...)` calls; no route is added elsewhere.
- Rule catalog size: 85 (`fixtures/contracts/rules.json`); ruleset version `2026-11-01.1` (`src/model.rs:8`).
- Source size: 7,241 lines across `src/*.rs`, of which `src/policy_candidate.rs` is 1,946 (`wc -l`, read at orientation).
- Discrepancies noted: none between `rules.json` and the rule table. Description-vs-code gaps are called out inside the TSV rows for `deadend` and `orphan_page`, and the `missing_hsts`, `missing_csp` and `missing_nosniff` checks apply only to HTML pages (`src/parse.rs:269-281`), not to every HTTPS response as the catalog text suggests.
