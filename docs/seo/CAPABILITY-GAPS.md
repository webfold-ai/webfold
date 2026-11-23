# SEO capabilities beyond rules: webfold against RustySEO and seosmith

Rule-by-rule coverage is in `docs/SEO-COVERAGE.md`. This file covers what the two tools do that
is not a pass or fail rule, whether webfold has it, and what is planned.

Sources: `docs/seo/incumbents/rustyseo-features.md` (RustySEO, read from a copy at
`dinoea/RustySEO` 2b56d45 and `mascanho/RustySEO-Headless` a28cf6a) and
`docs/seo/incumbents/seosmith-features.md` (`hatchertechnology/seosmith` a5e4918).
"In webfold" was checked by searching `src/` on 2026-11-23, not by running the feature.

## Gaps webfold does not have

| Capability | Who has it | In webfold | Plan |
|---|---|---|---|
| Server access-log analyser (Apache and Nginx combined format): bot detection by user agent, bot verification by published IP ranges, per-bot and per-status reports, path segmentation | RustySEO | No | Build: `seo_logs` module and a `webfold seo-logs` command; join log paths with the crawl (bot-hit pages missing from the crawl or sitemap, crawled pages no bot visits) |
| Search Console data joined to pages and logs (clicks, impressions, CTR, position per query and page) | RustySEO (OAuth and API) | No | Build the join from an exported Search Console file first. The OAuth flow needs a Google client the user supplies: not built in this pass |
| Internal link score (PageRank-style, damping 0.85) | RustySEO Headless | No | Build in the link scan from the crawl's link graph |
| Crawl history and URL diff between crawls | RustySEO | No for audits | Build: store audit reports, diff two (findings new and resolved, URLs added and removed, score change per category) |
| Per-page data table (RustySEO records 45 fields per page: sizes, timings, counts, readability, keywords, indexability and more) | RustySEO | Partly: the audit keeps the facts but the report only lists findings | Build: a `pages` table in the report with the same fields |
| Exports: CSV per table, XLSX | RustySEO | CSV exists elsewhere in webfold, not for audits; no XLSX writer | Build CSV and Markdown exports of the pages and findings tables. XLSX is not planned without a writer dependency |
| URL list checker (status, response time and headers for a list of URLs) | RustySEO | No | Build as `webfold seo-urls` |
| Versioned rule catalogue (`rules.json`: every rule with id, version, description, evidence contract) | seosmith | No: codes exist only in source | Build: `webfold seo-rules` prints every finding code with category, severity, whether it is scored, and the incumbent rules it covers |
| Configurable rule policy (turn rules off, change severity, advisory-only rules) | seosmith, SEOmator | No | Build: a policy file read by the audit |
| Durable audit job queue with restart recovery, job API (seosmith has 7 HTTP endpoints) and a delivery worker for finished reports | seosmith | No for audits. webfold has `jobs.rs`, a streaming crawler and `webfold-api`, none wired to the audit | Not started. This is product surface (`webfold-api` or `webfold-saas-api`); it needs an owner decision on where it lives |
| Subresources crawled on their own budget, separate from pages | seosmith | Partly: the link scan probes subresources under one budget | Covered by the link scan's asset cap; a separate budget is a small change |
| Custom extractor (one CSS selector and one search string per crawl) | RustySEO | webfold has extraction tools, not inside the audit | Build as an audit option |
| PageSpeed Insights, Google Analytics 4 and Microsoft Clarity integrations | RustySEO | No | Not planned as integrations. webfold models Core Web Vitals itself (`seo_probe::vitals`); GA4 and Clarity need the user's accounts |
| Language-model features: topic generator, heading outlines, JSON-LD generation, chat about a crawl | RustySEO (Gemini, Ollama, OpenAI) | webfold has `llm.rs`, not used by the audit | Not planned in this pass: each needs a model provider the user configures |
| Image converter (JPEG, PNG and WebP at three sizes) | RustySEO | webfold decodes images and encodes WebP for screenshots; no converter command | Not planned in this pass |
| Full-page screenshot | RustySEO Headless (through Chrome) | Yes: webfold's own renderer (`capture_screenshot`) | None needed |
| JavaScript rendering | RustySEO (through headless Chrome, off by default); seosmith has none | Yes: webfold's own engine (`seo_probe::render`) | None needed |

## Engine follow-ups found while building the collectors

| Problem | Where | Effect on the audit |
|---|---|---|
| Thrown errors, ReferenceError and TypeError are not reported by the engine | `src/engine.rs` | `js_errors` stays empty for real script errors |
| `console.log`, `warn` and `error` write to stderr, not to the page console | `src/syscall.rs` | The console fact is usually empty |
| `console.error(x)` is reported as an uncaught error | `src/engine.rs` | False script-error findings |
| The WCAG engine computes geometry with the legacy layout, ignoring linked stylesheets and per-viewport media queries | `src/a11y/finding.rs` | Target-size and reflow findings can disagree with the layout facts |
| Images have no intrinsic size during layout | `seo_probe::layoutfacts` (uses no image source) | An image without width and height lays out as 0×0, so it cannot be the largest element by area |
| `grid-template-areas` and `auto-fit` are unsupported | `src/layout/grid/mod.rs` | Layout facts are wrong on pages that depend on them |
