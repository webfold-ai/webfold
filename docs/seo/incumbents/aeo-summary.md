# AEO tool comparison: capabilities

Sources: `ansvisor-features.md`, `oneglanse-features.md`, `canonry-features.md` in this directory. Each row is one capability. Several close capability-list items are merged into one row.

Cell meanings:
- **yes**: implemented in the tool's own code that I read.
- **partial**: implemented for a subset, only by a probe or script, only as a README claim, or only through an external package not in this tree.
- **no**: not found in the code I read. For oneglanse and canonry, "no" can also mean the feature is outside the tool's scope.

## Capability table

| Capability | ansvisor | oneglanse | canonry |
|---|---|---|---|
| Collect answers from AI engines (any method) | yes | yes | yes |
| Collect answers by driving the product website in a browser | partial (third-party Cloro scraping, not own browser) | yes | partial (CDP browser for ChatGPT only) |
| Collect answers from provider model APIs | yes | no | yes |
| Brand mention detection per answer | yes (deterministic count) | yes (LLM-judged) | yes (deterministic, domain and name) |
| Own-domain citation detection per answer | yes | partial (sources recorded; no explicit own-domain flag) | yes |
| Source or cited-domain list per answer | yes | yes | yes |
| Mention position or rank within an answer | yes (first-mention rank among brand and competitors) | yes (absolute rank, LLM-judged) | no |
| Competitor mentions and citations per answer | yes | yes (competitors with visibility and rank) | yes |
| Per-answer visibility score | yes (0-100 formula) | yes (LLM-judged, five weighted components) | no (coverage percentage only) |
| Headline visibility percentage across queries | partial (not confirmed in code) | no | yes (citation coverage) |
| Composite GEO or AI score | yes (site audit total and per-answer score) | yes (LLM-computed GEO score) | no |
| Sentiment of brand in answers | yes (LLM, positive, neutral, negative) | yes (LLM, 0-100) | yes (opt-in, favorable, mixed, unfavorable) |
| Recommendation type (top pick, conditional, discouraged, etc.) | no | yes (LLM-judged) | no |
| Brand perception, claims and pricing perception | no | yes (LLM-judged) | no |
| Risk alerts (outdated, factual error, confusion) | no | yes (LLM-judged) | no |
| Share of voice or mention share | partial (rubric and signal names; no clear calculation read) | no | yes (mention share) |
| Gains, losses and first citations between runs | partial (Action Center signals; not fully read) | no | yes |
| Competitor landscape over time | yes | partial (competitors per answer; no history view read) | yes |
| Persistent gap detection (third parties citing competitors, not you) | partial (README only) | no | partial (persistent-gaps module) |
| Query fan-out (sub-queries an engine runs) | yes (ChatGPT, sampled or all) | no | no |
| Prompt or query discovery and suggestions | yes | no (user chooses prompts) | yes |
| Prompt clustering into topics | yes (LLM) | no | no |
| Search-volume estimates for prompts | yes (DataForSEO) | no | yes (DataForSEO) |
| Keyword difficulty and organic rankings | no | no | partial (README only) |
| Scheduled recurring runs | yes (daily cron, auto audits) | yes (pg_cron) | yes (node-cron) |
| Manual run from UI | yes | yes | yes |
| Site-wide AI-readiness audit (page discovery plus per-page scoring) | yes (sitemap discovery up to 500 pages, 49-signal scoring) | no | partial (external engine `@canonry/agent-readiness`) |
| AI-bot access check in robots.txt | yes | no | partial (external engine) |
| Live fetch as AI bots to detect CDN or firewall blocks | yes | no | no |
| llms.txt presence check | yes (informational) | no | partial (external engine, README) |
| Canonical tag presence and target check | yes (presence and target probe) | no | no (in tree) |
| JSON-LD presence and validity checks | yes | no | partial (external engine) |
| JSON-LD generation | partial (LLM writes JSON-LD in fix recommendations) | no | yes (WordPress, five types) |
| FAQ schema check | yes | no | partial (external engine) |
| Heading, list, table, image alt and Open Graph checks | yes | no | partial (external engine) |
| Readability, length and first-person checks on pages | yes | no | partial (external engine) |
| E-E-A-T checks (privacy, contact, author) | yes | no | partial (external engine) |
| No-JavaScript content comparison | yes | no | no |
| Page weight check | yes | no | no |
| Site reachability (up, down, refused address) | no (page fetch only) | no | yes |
| Broken-link check | partial (links in drafts only) | no | partial (external dead-links event) |
| Duplicate title and meta description detection | no | no | partial (engine issue codes, grouped in tree) |
| Sitemap discovery of pages | yes | no | yes |
| Sitemap or URL inspection in Search Console | no | no | yes |
| Search Console data (search analytics) | yes (via Composio) | no | yes (direct) |
| Google Analytics 4 data | yes (via Composio) | no | yes |
| Google Ads data | partial (probe scripts only) | no | yes |
| Google Business Profile data | no | no | yes |
| Google Tag Manager check | no | no | yes |
| Bing Webmaster Tools | no | no | yes |
| URL submission to search engines (IndexNow, Google Indexing, Bing) | yes (IndexNow) | no | yes (Google Indexing, Bing) |
| Backlink data (Common Crawl) | no | no | yes |
| AI crawler visits from server or CDN logs | yes | no | yes |
| AI referral traffic analytics | yes (tracking snippet, traffic events) | no | yes |
| Product-analytics events | yes (PostHog) | yes (PostHog, hashed user ID) | yes (telemetry) |
| AI content drafting | yes | no | partial (WordPress drafts; content via agent) |
| Content gap finding and page recommendations | yes | no | yes (content engine) |
| Fix recommendations for failing checks | yes (LLM-written, guarded) | no | partial (recommendation explainer; fixes via agent) |
| Brand facts or guardrails for generated content | yes | no | no |
| Publish to CMS | yes (WordPress, Webflow, Wix, Framer, HubSpot) | no | partial (WordPress) |
| Ad drafts or ad management | partial (drafts; no ad-platform send) | no | yes (ChatGPT Ads, Google Ads) |
| Alerts to Slack | yes | no | partial (Slack references in notifier; Discord confirmed) |
| Alerts to Discord | no | no | yes |
| Webhooks | yes | no | yes |
| Email digest | yes (Daily Pulse, traffic digest) | no | no (no delivery code found) |
| REST API | yes | partial (internal tRPC, no public API) | yes (OpenAPI) |
| CLI | no | no | yes |
| MCP server | yes (`web/src/app/api/mcp/`) | no | yes |
| Agent skills or plugins | yes (43 prompt-only skills) | no | yes (plugins, skills) |
| In-product chat or analyst | yes | no | yes (Aero, README) |
| Dashboard web UI | yes | yes | yes |
| Export as CSV or JSON | yes | yes | yes (evidence exports, README) |
| Self-hosted deployment | yes | yes | yes |
| Hosted or multi-tenant cloud | yes (cloud mode) | no | no (single tenant) |
| Billing and subscription gating | yes (Stripe) | no | no |
| Residential proxy for collection | no | yes | no |
| Upload of saved browser sessions | no | yes | no |
| Demo data | yes | no | yes |

## External services

Capabilities that need an external LLM or search API:
- **ansvisor**: answer collection (Cloro, provider APIs); mention sentiment; prompt clustering; query fan-out; LLM audit signals (13 of 49); recommendations; content drafting; web research (Tavily, Cloro, Context.dev, Scrape.do, Firecrawl); DataForSEO volumes; Search Console and GA4 through Composio; CMS publishing (API keys); IndexNow.
- **oneglanse**: every visibility metric (mention, rank, sentiment, visibility, GEO score, recommendation, competitors, perception, risks) comes from the user's analysis LLM (OpenAI, Anthropic or an OpenAI-compatible endpoint). Answer collection uses provider websites with user accounts, not APIs.
- **canonry**: answer collection (OpenAI, Claude, Gemini, Perplexity, Muse, OpenRouter, Exa, Parallel, Cloro, local models); sentiment (Typesafe or OpenRouter); DataForSEO; Search Console, Bing, GA4, Google Ads, GBP, GTM, Indexing; Common Crawl; Cloudflare; ChatGPT Ads; the external site-audit engine.

Capabilities that can be computed from the site alone, without an external LLM or search API:
- **ansvisor**: the deterministic audit signals (35 of 49), which are regex, DOM and HTTP checks; robots.txt and live AI-bot fetch; canonical probe; no-JS comparison; readability formulas; link checks for drafts; sitemap discovery; bot-log and tracking-snippet ingestion.
- **oneglanse**: none. Its checks all run on answer text through a model.
- **canonry**: site reachability; sitemap discovery; crawler classification from server logs; crawler IP verification; WordPress JSON-LD generation; citation and mention decisions from stored answers (computable once answers exist); site-audit scoring over engine output (the audit itself runs in an external package).
