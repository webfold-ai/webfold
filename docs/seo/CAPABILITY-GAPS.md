# SEO capabilities beyond rules: webfold against RustySEO and seosmith

Rule-by-rule coverage is in `docs/SEO-COVERAGE.md`. This file covers what the two tools do that
is not a pass or fail rule, whether webfold has it, and what is planned.

Sources: `webfold-marketing docs/competitors/seo-incumbents/rustyseo-features.md` (RustySEO, read from a copy at
`dinoea/RustySEO` 2b56d45 and `mascanho/RustySEO-Headless` a28cf6a) and
`webfold-marketing docs/competitors/seo-incumbents/seosmith-features.md` (`hatchertechnology/seosmith` a5e4918).
"In webfold" was first checked by searching `src/` on 2026-11-23. Rows marked "Built" were built after that and have unit tests; none has been run against a production site.

## Capabilities compared

| Capability | Who has it | In webfold | Plan |
|---|---|---|---|
| Server access-log analyser (Apache and Nginx combined format): bot detection by user agent, bot verification by published IP ranges, per-bot and per-status reports, path segmentation | RustySEO | Yes | Built: `webfold seo-logs` (`src/seo_logs`), with the audit join. Bot verification uses range files the user supplies (`--bot-ranges`); none are embedded |
| Search Console data joined to pages and logs (clicks, impressions, CTR, position per query and page) | RustySEO (OAuth and API) | Yes | Built from an exported file: `webfold seo-gsc` (`src/seo_gsc`). The OAuth flow is not built |
| Internal link score (PageRank-style, damping 0.85) | RustySEO Headless | Yes | Built: the links rules compute it (`LINK_EQUITY_LOW`) and the pages table reports it per page |
| Crawl history and URL diff between crawls | RustySEO | Yes | Built: `seo-audit --history DIR` and `webfold seo-diff` (`src/seo_report`) |
| Per-page data table (RustySEO records 45 fields per page: sizes, timings, counts, readability, keywords, indexability and more) | RustySEO | Yes | Built: `pages_table` in the report, 64 columns (`src/seo_report/pages.rs`). Not covered from RustySEO's list: PageSpeed Insights fields, n-grams, charset, cross-origin counts |
| Exports: CSV per table, XLSX | RustySEO | Yes | Built: `seo-audit --export-dir` writes `pages.csv`, `findings.csv`, `report.md`, `report.json`. XLSX is not built |
| URL list checker (status, response time and headers for a list of URLs) | RustySEO | Yes | Built: `webfold seo-urls` (`src/seo_urls`) |
| Versioned rule catalogue (`rules.json`: every rule with id, version, description, evidence contract) | seosmith | Yes | Built: `webfold seo-rules` and `docs/seo/RULES.md` (719 codes, `catalogue_version`). Severity and scored flags of 63 rows could not be read from the source and are marked as such |
| Configurable rule policy (turn rules off, change severity, advisory-only rules) | seosmith, SEOmator | Yes | Built: `seo-audit --policy FILE` (disable, severity, unscored, category filters) |
| Durable audit job queue with restart recovery, job API (seosmith has 7 HTTP endpoints) and a delivery worker for finished reports | seosmith | No for audits. webfold has `jobs.rs`, a streaming crawler and `webfold-api`, none wired to the audit | Not started. This is product surface (`webfold-api` or `webfold-saas-api`); it needs an owner decision on where it lives |
| Subresources crawled on their own budget, separate from pages | seosmith | Partly: the link scan probes subresources under one budget | Covered by the link scan's asset cap; a separate budget is a small change |
| Custom extractor (one CSS selector and one search string per crawl) | RustySEO | Yes | Built: `seo-audit --extract 'name=selector'` and `--search 'text'` |
| PageSpeed Insights, Google Analytics 4 and Microsoft Clarity integrations | RustySEO | No | Not planned as integrations. webfold models Core Web Vitals itself (`seo_probe::vitals`); GA4 and Clarity need the user's accounts |
| Language-model features: topic generator, heading outlines, JSON-LD generation, chat about a crawl | RustySEO (Gemini, Ollama, OpenAI) | webfold has `llm.rs`, not used by the audit | Not planned in this pass: each needs a model provider the user configures |
| Image converter (JPEG, PNG and WebP at three sizes) | RustySEO | webfold decodes images and encodes WebP for screenshots; no converter command | Not planned in this pass |
| Full-page screenshot | RustySEO Headless (through Chrome) | Yes: webfold's own renderer (`capture_screenshot`) | None needed |
| JavaScript rendering | RustySEO (through headless Chrome, off by default); seosmith has none | Yes: webfold's own engine (`seo_probe::render`) | None needed |

## Agent-readiness criteria and remediation (2026-12-01 source checkpoint)

The existing SEO/AEO audit and Lighthouse surfaces are the implementation homes. There is no
external Ora service dependency or second audit controller. Catalogue1.4.0 has743 codes, including
four new advisory observations;17 existing/new finding codes have shared remediation. These are
source counts, not a measured accuracy or production-readiness score.

| Concern | Existing path and added behaviour | Evidence required before accepting a repair |
| --- | --- | --- |
| Resource discovery | `seo_probe::net` already requests ARD; `geo::discovery` now reports explicit404/410 on both conventional directories with no same-origin `rel=ard` link. Existing Lighthouse `ard-schema` retains structural validation. | Actual directory response and checked advertised resources on the intended deployment; no pass from an unfetched link. |
| API schema | Existing JSON API/descriptor rules, now with source-grounded fix prompts. | Full schema parse, operation/parameter/security contract and isolated request conformance; discovery alone is insufficient. |
| Authentication | Four added root probes (legacy resource catalogue, OAuth resource metadata, OAuth server metadata, auth.md); published metadata is checked conservatively. | Actual resource/issuer binding, least-privilege denial and revocation. Public or API-key-only sites need no invented OAuth services. |
| WebMCP | Existing engine registry, render facts and Lighthouse audits; SEO/AEO now warns when HTML claims have no observed imperative registration. | Registry plus successful bounded tool invocation in a supported runtime; a prose mention, form hint or source-string match is insufficient. |
| Markdown and errors | Existing negotiation/advertised-twin rules now include explicit repair/verification guidance. | HTML/Markdown body parity, final status, MIME, cache separation and useful404 body. A full404 probe is still a separate acceptance check. |
| Agent feedback and replay | Platform journey item127 reuses authorised sessions and retained events; it is separate from core audit rules. | Tenant isolation, real run/replay, partial-or-unavailable accounting and evidence references; no inferred ratings or source-support percentages. |

`seo_report::report_fields` adds `remediations` for observed finding indexes. `webfold seo-rules`
and generated `docs/seo/RULES.md` expose the same fix prompt, verification procedure and evidence
limit. `seo-audit --export-dir` includes those tasks in `report.md`, deduplicated by known code.
Prompts are suggestions; exporting a saved report never executes them or trusts an imported prompt.
Severity, policy choices, scores, request budget and guarded-fetch authority are unchanged.

Rust tests, mutation controls, the catalogue staleness check and the complete repository harness
remain unrun at this checkpoint. Existing operator0e owns managed native-closure preflight;
the API's Rust1.97 reduced-feature dependency cache is not a verified match for this repository's
Rust1.99 default-feature Crane pipeline. Do not convert source counts or a parsed descriptor into
a compiled, browser-tested or deployed claim. Website preview verification remains distinct from
production publishing and the optional SDK, payment, bot-signing and sandbox surfaces.

The metadata identity contract follows [RFC9728](https://www.rfc-editor.org/rfc/rfc9728.html) and
[RFC8414](https://www.rfc-editor.org/rfc/rfc8414.html). Neither a root probe nor this bounded check
claims complete protocol conformance or follows untrusted issuer URLs.

## Previously recorded engine follow-ups

| Problem | Where | State |
|---|---|---|
| Thrown errors were not reported; `console.*` went to stderr; `console.error` counted as an uncaught error | render collector | Fixed in the collector: page scripts now run in the page's own runtime (`crate::cdp`), which reports console calls and uncaught exceptions separately (`RenderFacts::console_entries`, `js_errors`) |
| Timers and promise callbacks scheduled during load did not run before the page was read | render collector | Fixed: the timer queue is pumped after load (bounded) |
| Images had no intrinsic size during layout | layout collector | Fixed: the link scan's decoded image sizes are passed to layout |
| A replaced `<img>` is sized from its `width` attribute and ignores `max-width: 100%` | `crate::layout` | Open. `MOBILE_HORIZONTAL_SCROLL` stays silent when only images overflow |
| The WCAG engine computes geometry with the legacy layout, ignoring linked stylesheets and per-viewport media queries | `src/a11y/finding.rs` | Open. Target-size and reflow findings can disagree with the layout facts |
| `grid-template-areas` and `auto-fit` are unsupported | `src/layout/grid/mod.rs` | Open. Layout facts are wrong on pages that depend on them |
| The transport reads the whole response before returning, so time to first byte per request is not observable | `transport` crate | Open. `ttfb_ms` is `None` on the native backend; the Lighthouse network analysis falls back to its estimates |
| The wire speaks HTTP/1.x only | `transport` crate | Open. Protocol audits report what webfold itself negotiated, not what a browser would |
| The runtime's profiler records function names only; no performance timeline | `src/cdp/pw` | In progress: function-level coverage and a User Timing timeline |
