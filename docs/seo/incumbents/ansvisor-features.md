# Ansvisor: feature catalogue

All file paths are relative to the tool root `incumbent-src/ansvisor/`. Line numbers were read from the source.

## What it is
Ansvisor is an open-source (MIT) AI-visibility platform for marketing and SEO/AEO/GEO teams. It tracks how a brand appears in answers from ChatGPT, Google AI Overviews and AI Mode, Gemini, Claude and others, then turns those signals into prioritised actions, content drafts and CMS publishing (`README.md`, intro). The product is a Next.js web app (`web/`) on an Express server (`server/`) backed by Supabase (`README.md`, Tech Stack; `server/src/server.js`).

## Answer-engine visibility
- Engines tracked through the Cloro scraper: ChatGPT web and shopping, Google AI Overviews, Google AI Mode, Copilot (asked through Bing AI Mode), Grok, Gemini web. Task-type map in `server/src/lib/cloro-scraper.js:16-35`. Grok is dropped at run time via `UNAVAILABLE_PLATFORMS` (`cloro-scraper.js:58`), and Perplexity is no longer offered (comment at `cloro-scraper.js:37-57`).
- Engine catalogue, both scraped and API: `server/src/config/engine-names.json` (lists `chatgpt`, `gemini`, `claude`, `perplexity`, `grok`, `copilot`, `meta-ai` and the `-web` variants). `README.md` says Perplexity and others are "Soon".
- Direct API tracking: `server/src/lib/openai-tracker.js` (`runPrompt`, line 68), `server/src/lib/ai-tracker.js:22` (`runPrompt` routes Anthropic and other models), `server/src/lib/ai-provider.js` (`resolveModel`, line 104).
- Per-answer recording, `server/src/lib/response-parser.js`:
  - brand mention count, `countBrandMentions` (line 158), with the brand name and domains counted on URL-stripped text;
  - own-domain citation count, `countOwnDomainCitations` (line 144);
  - mention position, `computeMentionPosition` (line 249): 1-based rank of the first brand or competitor mention in the answer;
  - competitor mention counts, citation counts, visibility score and position, returned from `parseResponse` (line 291).
- Visibility score 0-100, `computeVisibilityScore` (`response-parser.js:370-389`): mentions at 10 points each, capped at 40; own citations at 15 each, capped at 30; citation-ratio bonus up to 15; sentiment bonus of 15 for positive or 7 for neutral with a mention.
- Sentiment: `server/src/lib/sentiment.js`, `analyzeSentimentAI` (line 163). Output is positive, neutral or negative with a confidence value. The model is `SENTIMENT_MODEL` (default `openai/gpt-5-mini`, line 32) or a decision provider when `DECIDER_PROVIDER` is set. The excerpt is built around the brand's mentions, capped at 3,000 characters for a chat model (`MAX_RESPONSE_CHARS`, line 35; excerpt builder `brandExcerpt`, line 86).
- Query fan-out (sub-queries the engine runs): `server/src/lib/chatgpt-fanout.js` with modes `off`, `sample` and `all` (line 25), scheduled per prompt by weekday (line 56). Fan-out is also in the README.
- Prompt topics: `server/src/lib/prompt-clusters.js`, with LLM-judged clustering (`judgeQueries`, line 214; `refreshPromptClusters`, line 411).
- Search-volume estimates: `server/src/lib/dataforseo.js:33` (`getSearchVolumes`), backed by DataForSEO tasks.
- Mention perception snapshots and daily rollups: `server/src/lib/mentions-rollups.js` (lines 33, 84, 106, 175).
- Competitor tracking and competitor gap detection are described in `README.md` and implemented through `server/src/routes/competitors.js` and `server/src/lib/competitor-aliases.js`.
- Frequency: the daily tracking run is the cron job `DAILY_CRON_SCHEDULE`, default `0 6 * * *` (`server/src/server.js:981`).
- Action Center signal detectors on visibility data: `server/src/lib/signals/library/kinds.js:47-58` (`topic_gap`, `topic_drop`, `competitor_leads` and others). These run on stored results, not on a site, so they are not in `aeo-rules.tsv`.
- Shopping: `server/src/lib/shopping-cards.js`, `server/src/lib/shopping-blocks.js`, `chatgpt-shopping` engine (`server/src/lib/cloro-scraper.js:18`).

## Site and page analysis
- Rubric: `server/src/lib/audit/rubric.json` defines 49 signals in five categories (structure 0.25, authority 0.2, content 0.25, trust 0.1, eeat 0.2) with evidence levels (strong, likely, hygiene, informational). The rubric's own `totalSignals` says 49. Its `description` says "49-signal".
- Deterministic signals: 35 implemented as evaluators in `server/src/lib/audit/signals/{structure,authority,content,trust,eeat}.js`, registered in `signals/index.js`. Each returns pass, warn, fail or na with a score. The thresholds are listed in `aeo-rules.tsv`.
- LLM-judged signals: 13 in `server/src/lib/audit/llm-signals.js:54-69` (`LLM_SIGNAL_VIEWS`: `direct-answer` and `bluf-answer` on the opening 2,000 characters; query, sub-query, entity, info-density, mega-page, definitions, technical-terms, case-study, author-credentials, byline-depth and press-mentions on the body up to 8,000 characters). Default model `google/gemini-3.8-flash` (line 33). Verdicts are cached by an input hash and `PROMPT_VERSION` (lines 36-43).
- External lookup: `brand-entity` checks Wikidata for a Q-number (`server/src/lib/audit/external-signals.js:8,14`).
- Coverage: 35 + 13 + 1 = 49 signals. All three paths run in the audit route at `server/src/routes/audits.js:271-275` (`runSignals`, `evaluateLlmSignals`, `evaluateBrandEntity`), and `runSignals` and `evaluateLlmSignals` also run in `server/src/routes/content-drafts.js:748-760`. `server/src/lib/audit/signals/index.js` header comment says "34 deterministic" and "48-signal", which is stale. The registry actually holds 35.
- Scoring: `server/src/lib/audit/scorer.js:22` (`scoreAudit`). A category score is the mean of its evaluated, scored signals. The total is the weighted mean over categories with at least one evaluated signal. Informational signals (llms.txt) are excluded from the score.
- Engine: `server/src/lib/audit/engine.js:13` (`runSignals`). A throwing signal is recorded as na.
- AI-bot access, live: `server/src/lib/audit/bot-access.js` fetches the page as GPTBot, OAI-SearchBot, ChatGPT-User, PerplexityBot and ClaudeBot (`LIVE_BOT_KEYS`, line 38), with a 5 s per-request limit and 15 s total (`BOT_ACCESS`, line 46). It also fetches a control request. A 4xx that is not 408 or 429 counts as a block.
- AI-bot access, robots.txt: `server/src/lib/audit/signals/trust.js:42-87` (`robotsGroups`, `robotsBlocks`) read groups the way crawlers do. Covered bots are listed in `AI_BOTS` (line 8) and `REPORTED_BOTS` (line 94).
- Canonical tag probe: `server/src/lib/audit/canonical.js` (`probeCanonical`, line 76). States: `self`, `other_host`, `redirect`, `noindex`, `not_found`, `error_status`, `invalid`, `ok`, `unreadable`. `CANONICAL_ISSUES` lists the problem states (line 30).
- No-JavaScript comparison: `server/src/lib/audit/no-js.js` (`NO_JS` at line 28; `compareNoJs`) compares the HTML a bot gets with the rendered text. The signal is `structure.js:362`.
- Readability: `server/src/lib/audit/signals/readability.js`. Flesch band 50-70 for English (`FLESCH_BAND`, line 21). Formulas and targets for Turkish (Ateşman), German, French and Spanish (lines 28-34). Unspaced languages (ja, zh, th) are not scored (line 43). `readingBand` is at line 337.
- Product description opening: `server/src/lib/product-description.js` (`checkDescriptionOpening`), read by `content.js:94`.
- Page discovery: `server/src/lib/site-pages.js`. Sitemap from robots.txt `Sitemap:` lines (`robotsSitemaps`, line 104) or `/sitemap.xml`; one level of sitemap index followed (line 212). `MAX_PAGES = 500` (line 26). Traffic and citation data also rank pages (`selectPages`, line 144).
- Link checking for drafts and pages: `server/src/lib/link-check.js`. Each link is fetched through `safe-fetch.js`, at most once a day (`CHECK_TTL_MS`, line 21), 8 s timeout (line 26), 20 links per draft (line 19). `linkStatus` (line 54) returns broken for 404, 410, 451, for ENOTFOUND or ECONNREFUSED, and for private or local addresses. Everything else is unknown.
- Opportunities from audits: `server/src/lib/audit/opportunities.js` (`buildOpportunities`, line 131) and `server/src/lib/audit/templates.js` (`buildTemplates`, line 55).
- Auto audits: `server/src/lib/audit/auto-audit.js:11-18`. Runs on days 1, 7, 14, 21 and 28; 5% of the monthly quota per run; a page audited within 30 days is skipped.
- Audit routes: `server/src/routes/audits.js`. POST `/` (line 645), POST `/bulk` (681), GET `/quota` (712), `/trend` (737), `/pages` (784), `/overview` (833), `/opportunities` (1120), `/templates` (1230), `/settings` (1307), `/auto-runs/latest` (1472), `/site-trust` (1547), GET `/:id` (1567), DELETE `/:id` (1659).
- Bot visits from server or CDN logs: `server/src/routes/bot-ingest.js:71` (`POST /bots/ingest`), with `/.well-known/fastly/logging/challenge` (line 38) answering Fastly's logging challenge. A worker script is in `server/src/lib/bot-worker-script.js` (`buildWorkerScript`, line 26). Sample log fixtures are in `server/src/lib/__fixtures__/bot-logs/`. I did not read the ingest handler's parsing logic.

## Content and recommendations
- Audit recommendations: `server/src/lib/audit/recommendations.js`. `RECOMMENDABLE_SIGNALS` (line 41) selects which failing signals get a written fix. An LLM writes them, and `placeholderInventedLinks` (line 135) and `brandFactsFor` (line 228) constrain the output.
- Recommendation guard: `server/src/lib/audit/recommendation-guard.js` replaces unknown figures and names with placeholders (`replaceUnknownValues`, line 257; `guardFacts`, line 462; limits at lines 20-23).
- Content Agent: `server/src/lib/content-agent.js` and `server/src/lib/content-brief.js` draft and fix pages from prompts, fan-out and cited pages. Brand facts from `server/src/lib/brand-facts.js` and `content-brand-facts.js` are checked against the draft.
- Fix hand-offs: `server/src/lib/content-handoff.js` (`HANDOFF_CHECKS`, lines 25-45). These are instructions to the LLM, such as "Sources from the last 24 months", not deterministic checks.
- JSON-LD in recommendations: the LLM is told to write a valid FAQPage JSON-LD block in the `code` part of a faq-schema fix (`server/src/lib/audit/recommendations.js:186`), and to put markup only in `code` (line 193). This is LLM-written, not a deterministic generator. The rubric's `howToFix` points to "/tools/schema-generator" (`server/src/lib/audit/rubric.json`, `json-ld-presence`); no such route or page exists in `server/src` or `web/src`.
- llms.txt: the signal is checked (`signals/trust.js:179`). No llms.txt generator found in `server/src`; `server/src/lib/action-center/page-features.js` and `server/src/lib/audit/fetcher.js` mention llms.txt, but I did not read them in full.
- Ads drafts: `server/src/config/ads.js`, `server/src/config/ads-editor.js` and `server/src/routes/ads.js`. README: "Nothing is sent to an ad platform."
- Prompt suggestions: `server/src/lib/auto-prompt-suggestions.js`, `prompt-content-suggestion.js`, `topic` routes.
- Opportunity rules: `server/src/lib/opportunity-generator.js`, `opportunity-quality.js`, `opportunity-dedup.js`.

## Data sources and integrations
- LLM providers via Vercel AI SDK, `server/src/lib/ai-provider.js`: OpenAI, Google Gemini, Anthropic, OpenRouter (`openRouterFetch`, line 34), Perplexity and Grok in the README. API keys are required.
- Cloro: scraping of AI engine answers (`server/src/lib/cloro-scraper.js`, base `https://api.cloro.dev`, line 14). Webhook callbacks in `server/src/routes/cloro-callback.js`. API key `CLORO_API_KEY`. Required per README.
- Web research: `server/src/lib/web-research.js:241-247`. Providers, selected by `WEB_RESEARCH_PROVIDERS` (default tavily): Tavily, Cloro, Context.dev, Scrape.do and Firecrawl. Each needs its own key.
- Page fetching: `server/src/lib/audit/fetcher.js`. Direct fetch, Scrape.do (`api.scrape.do`, line 11) or Firecrawl (`api.firecrawl.dev`, line 12), selected by `AUDIT_FETCHER`.
- DataForSEO: keyword volumes (`server/src/lib/dataforseo.js`). Optional.
- Google Search Console and Google Analytics 4 via Composio: `server/src/lib/composio.js`. Search Console `GOOGLE_SEARCH_CONSOLE_LIST_SITES` (line 200) and `GOOGLE_SEARCH_CONSOLE_SEARCH_ANALYTICS_QUERY` (line 222); GA4 `GOOGLE_ANALYTICS_RUN_REPORT` (line 350), list data streams (line 268). Needs a Composio account and auth-config IDs (`composio.js:26`). `README.md` does not mention Search Console, but the code does.
- Traffic tracking snippet: `server/src/routes/traffic.js:45` (`GET /t.js`) and `:79` (`POST /track/:trackingCode`). Traffic event and GA source handling is in `server/src/lib/traffic-events.js` and `server/src/lib/ga-sources.js` (not read in full).
- CMS publishing: WordPress (`server/src/lib/cms/wordpress*.js`), Webflow (`cms/webflow*.js`), Wix (`cms/wix*.js`), Framer (`cms/framer*.js`), HubSpot blog (`cms/hubspot-blog.js`). Routes in `server/src/routes/cms*.js`. Credentials stored per integration (`cms/credentials.js`).
- IndexNow: `server/src/lib/indexnow.js:20` posts to `api.indexnow.org`, with a key file hosted on the site (`keyFileUrl`, line 42). Skipped for Webflow and Wix (`NO_ROOT_FILE_CMS`, line 22).
- HubSpot: `server/src/lib/hubspot/` (client, pipeline-sync, properties) and `server/src/routes/hubspot.js`.
- Shopping feeds and catalogs: `server/src/connectors/merchant-center/` (`merchantapi.googleapis.com`, line 26), `connectors/feed-url/`, `connectors/woocommerce/`, `server/src/lib/feeds/` (Google feed XML, Facebook CSV).
- Slack: `server/src/routes/slack.js`, `server/src/routes/slack-interactivity.js`, `server/src/lib/slack/`.
- Email: `server/src/lib/email.js`, daily digest `server/src/lib/pulse/email.js`. README says "Daily Pulse" sends a per-brand digest email after each run.
- PostHog: referenced in 12 server files (README "What's next" lists it as done).
- Stripe billing: `server/src/routes/billing.js`, `server/src/middleware/subscription.js`. Cloud mode only.
- Composio: also used for other toolkits (`composio.js`, 36 files reference it).
- MCP server: a Next.js route under `web/src/app/api/mcp/` (`route.ts`, with tool sub-routes for `visibility-summary`, `mentions`, `citations`, `prompts`, `site-audits`, `action-tasks`, `content-drafts` and others). Claude and ChatGPT connect by sign-in, other clients by API key (`README.md`).
- Looker Studio and n8n templates: `integrations/looker-studio`, `integrations/n8n`.

## Outputs
- Web dashboard (Next.js, `web/`): visibility, prompts, citations, competitors, mentions, traffic, audits, Action Center, Content Editor.
- REST API under `/api`, mounted in `server/src/routes/index.js:35-66`. Examples: `/prompts`, `/tracking`, `/volumes`, `/content-drafts`, `/audits`, `/reports`, `/integrations`, `/mentions`, `/action-center`, `/bots`, `/cms`, `/hubspot`, `/slack`, `/ads`.
- Public report card: `server/src/routes/public-report-card.js:60` (POST `/`, CORS-restricted, rate-limited).
- Reports summary: `server/src/routes/reports.js:61` (POST `/summary`).
- Webhooks: `server/src/lib/webhook-dispatch.js`, `server/src/lib/webhook-secret.js`. Event `daily_pulse.created` (README). Content webhook callbacks in `routes/webhook-content-callback.js`.
- Alerts and digests: Daily Pulse email, Slack post (`server/src/lib/slack/blocks/pulse.js`), traffic digest (`server/src/lib/traffic-digest/`).
- Exports: CSV (`server/src/lib/csv.js`, `server/src/lib/feeds/csv.js`).
- Chat: in-product assistant (`server/src/routes/internal-chat-*.js`, `server/src/lib/chat-agents.js`) with scheduled agent runs (`server/src/scripts/chat-agents-tick.js`).
- Public tracking snippet and IndexNow pings as above.

## Storage and deployment
- Database: Supabase Postgres. Schema is in `supabase/` (`supabase/schema.sql` is generated; numbered migrations under `supabase/migrations/` are the source of truth), per `README.md` Setup step 2. Row-level security is in the migrations.
- Realtime: Socket.IO (`server/src/lib/socket-rooms.js`).
- Jobs: tracking worker (`server/src/workers/tracking-worker.js`) and content worker (`server/src/workers/content-worker.js`). Job state in `server/src/lib/job-manager.js`.
- Scheduling: Vercel Cron in cloud mode, calling `CRON_SECRET`-authenticated internal routes (`server.js:509`); `node-cron` in self-hosted mode (`server/src/lib/self-hosted-cron.js`, `server/src/server.js:9-13,945-981`).
- Rate limiting: `server/src/middleware/rate-limiter.js`.
- Deployment: Docker (`docker-compose.yml`, `server/Dockerfile`, `web/Dockerfile`); Vercel (`web/vercel.json`). Self-hosted is default (`IS_CLOUD=false`, `README.md`).
- Dev: `npm run dev` on port 80 (server) and `yarn dev` on port 3000 (web), per README.

## Capability list
1. Track brand presence in ChatGPT web answers via Cloro.
2. Track brand presence in ChatGPT shopping answers via Cloro.
3. Track Google AI Overviews answers via Cloro.
4. Track Google AI Mode answers via Cloro.
5. Track Copilot answers through Bing AI Mode via Cloro.
6. Track Gemini web answers via Cloro.
7. Track Grok answers via Cloro (run-time paused by `UNAVAILABLE_PLATFORMS`).
8. Track answers directly via provider APIs (OpenAI, Anthropic, Gemini, OpenRouter).
9. Count brand mentions in an answer (`countBrandMentions`).
10. Count own-domain citations in an answer (`countOwnDomainCitations`).
11. Compute the first-mention position of the brand among brand and competitors.
12. Count competitor mentions and citations per answer.
13. Compute a 0-100 visibility score per answer (`computeVisibilityScore`).
14. Classify sentiment (positive, neutral, negative) with an LLM and a confidence value.
15. Cluster prompts into topics with an LLM.
16. Run query fan-out sampling for ChatGPT prompts (off, sample, all).
17. Estimate keyword search volume via DataForSEO.
18. Run a daily tracking job (default 06:00 UTC).
19. Collect mention perception snapshots and daily rollups.
20. Detect Action Center signals on visibility data (topic gap, topic drop, competitor leads).
21. Score a page on a 49-signal AEO/GEO rubric (35 deterministic, 13 LLM, 1 external).
22. Compute category scores and a weighted total with coverage counts.
23. Check robots.txt for AI-bot blocks, per bot.
24. Fetch a page as five AI bots to detect CDN or firewall blocks (live test).
25. Check whether /llms.txt exists (informational, unscored).
26. Check that a canonical tag is present.
27. Probe the canonical target (other host, redirect, noindex, not found, error status, invalid).
28. Compare the HTML a bot receives with the rendered text (no-JS content share).
29. Measure heading depth and skipped heading levels.
30. Count internal links.
31. Measure HTML page weight (warn over 500 KB, fail over 1 MB).
32. Detect JSON-LD presence, parseability and schema.org context.
33. Judge JSON-LD @type relevance to the page (high-value types).
34. Detect FAQPage JSON-LD with at least two questions.
35. Check the H1 count and length.
36. Count H2 subsections.
37. Detect lists with at least three items.
38. Detect tables with thead and tbody.
39. Measure alt text coverage on meaningful images.
40. Check Open Graph tags (og:title, og:description, og:image, og:type).
41. Count distinct authoritative outbound hosts.
42. Measure external links per 1,000 words.
43. Measure numeric claims per 1,000 words.
44. Detect blockquote or q quotations.
45. Detect a byline (JSON-LD author, meta author, byline class or "by Name" text).
46. Detect date markup (JSON-LD dates, time elements, article meta).
47. Measure content freshness (pass within 365 days, warn within 730).
48. Score reading ease (Flesch for English; Ateşman, Amstad, Kandel-Moles and Fernández-Huerta for other languages).
49. Check word count (800-3000 pass).
50. Detect embedded YouTube video.
51. Check that a product description opens with the product type and two attributes.
52. Count first-person sentences (English and Turkish).
53. Check for linked privacy policy and terms.
54. Check for contact info (mailto, tel, contact link, email in text).
55. Check Twitter card and image meta tags.
56. Check meta description length (80-160 pass).
57. Check HTTPS and mixed content.
58. Check viewport meta tag.
59. Discover pages from sitemaps and robots.txt, up to 500 pages.
60. Run LLM judgments on direct answer and BLUF in the opening.
61. Run LLM judgments on query, sub-query, entity, density, definitions and E-E-A-T coverage in the body.
62. Look up brand Wikidata entity.
63. Check a draft's external links for broken or unreachable targets (once a day, 20 links max).
64. Schedule auto audits on fixed days with a quota share.
65. Build audit opportunities and page templates.
66. Generate written fix recommendations for failing signals, with a fact guard.
67. Draft content with a Content Agent, checked against brand facts.
68. Publish drafts to WordPress, Webflow, Wix, Framer and HubSpot.
69. Ping IndexNow after publishing.
70. Read Google Search Console data via Composio.
71. Read Google Analytics 4 data via Composio.
72. Record site visits from a tracking snippet (`t.js`) for traffic analytics.
73. Ingest CDN or server logs to record AI bot visits.
74. Sync product catalogs and feeds (Google Merchant Center, feed URLs, WooCommerce).
75. Web research for content with Tavily, Cloro, Context, Scrape.do, Firecrawl (opt-in).
76. Send Daily Pulse digest email per brand.
77. Post Pulse and alerts to Slack.
78. Emit webhooks (for example `daily_pulse.created`).
79. Public report card endpoint.
80. Ads draft generation (no ad platform send).
81. In-product chat assistant with scheduled agent runs.
82. Sync to HubSpot pipelines and properties.
83. Billing and subscription gating (Stripe, cloud mode).
84. Export CSV.
85. Schedule daily job in self-hosted mode (node-cron) or cloud mode (Vercel Cron).
86. Provide 43 prompt-only analyst skills under `skills/*/SKILL.md` (for example `ansvisor-aeo-coach`, which calls MCP tools such as `list_brands` and `get_visibility_summary`; a sibling `ansvisor-aeo-coach-standalone` skill is for clients without MCP, per the skill's description).
87. Expose the MCP server from `web/src/app/api/mcp/` (see Data sources and integrations).

## Stated limits
- Rubric count is inconsistent. `rubric.json` says 49 signals. `signals/index.js` says 48, and "34 deterministic" where the registry holds 35.
- `rubric.json` `citation-density` says "Inline citations per 1000 words". The code (`signals/authority.js:74-98`) counts all external links, not inline citations.
- `rubric.json` `json-ld-presence` says `/tools/schema-generator` exists. No such route is in `server/src` or `web/src`.
- README lists Perplexity, Microsoft Copilot direct, Meta AI and other engines as "Soon". Perplexity is explicitly not offered (`cloro-scraper.js:37-57`).
- README "BYO LLM keys" is marked as not done (`- [ ]`). I did not verify whether the provider code supports per-user keys.
- README "Webhook recipe library" is not done (`- [ ]`).
- The MCP route lives in the web app (`web/src/app/api/mcp/`), not in the Express server; I read its file list, not each tool's handler.
- Content quality checks (`HANDOFF_CHECKS`) are fix instructions to an LLM, not deterministic tests.
- Per-check thresholds and the LLM judge's prompts were read; the LLM verdicts themselves are not deterministic.
- Some features are gated by plan (`requireFeature('content_optimization')`, `routes/audits.js:645`).
- `server/src/lib/audit/signals/index.js` header still describes the old scope.

## Agent-addressed files (data only, not followed)
- `CLAUDE.md` (root): contributor rules for the codebase (use `'use server'` files carefully, migrations, PR scope). I read its first 30 lines; they are contributor rules and contain no instructions aimed at a third party.
- `CONNECTORS.md`, `CONTRIBUTING.md`: developer docs; not read in full.
- `skills/*/SKILL.md` (43 files): prompt-only skills for an AI client. I read `skills/ansvisor-aeo-coach/SKILL.md` front matter. These are prompts, not checks, and are not in `aeo-rules.tsv`.
- `web/.env.example`, `server/.env.example`: environment templates named in `README.md`; values not copied.
- `README.md` contains a demo sign-in for the local seed. Not copied here.
