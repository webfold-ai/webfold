# Canonry: feature catalogue

All file paths are relative to the tool root `incumbent-src/canonry/`. Line numbers were read from the source where cited. Claims that rest only on `README.md` are marked (README).

## What it is
Canonry (MIT) is a self-hosted, single-tenant "agent-first AEO operating platform" (`README.md`, header). It is used by an SEO or AEO operator, or a team, to track brand mentions and citations in AI answer engines for a set of tracked queries, join those results with search, analytics, ads and server-log data, run an AI-readiness crawl of the owned site, and act on the findings through a REST API, a CLI, an MCP server and agent plugins. It is a pnpm monorepo with a Fastify server, a SQLite database through Drizzle, and 35 internal packages (`package.json`, `packages/*/package.json`; `packages/db/package.json:21`; `packages/canonry/package.json:79-83`).

## Answer-engine visibility
- Engines and provider packages: `packages/provider-openai` (name `openai`), `provider-claude` (`claude`), `provider-gemini` (`gemini`), `provider-perplexity` (`perplexity`), `provider-muse` (`muse`, Meta), `provider-openrouter` (`openrouter`), `provider-local` (`local`, OpenAI-compatible local models). Names confirmed with `grep name:` in each `src` folder.
- Answer services: `packages/provider-answer-services/src/services/{cloro,exa,parallel}` (`README.md`, "Supported Engines").
- Browser collection of ChatGPT: `packages/provider-cdp`. The only target is `chatgpt` (`provider-cdp/src/targets/chatgpt.js` via `index.ts`). The adapter drives a Chrome session (`connection.ts`, `screenshot.ts`).
- Per-answer mention decision: `packages/contracts/src/answer-visibility.ts`, `extractAnswerMentions` (line 53). Steps: (1) domain match against the project domains, using `hostMatchesDomain` on domains extracted from the answer prose; (2) brand-name matching over the approved names and domain labels, using a brand-key segmentation with `MIN_DOMAIN_BRAND_KEY_LENGTH = 4` (line 12); (3) prose is cleaned of citation markup first (`packages/contracts/src/answer-prose.ts:130`). `determineAnswerMentioned` (line 129) returns the boolean stored as `answerMentioned`. Callers: `packages/canonry/src/job-runner.ts:1108, 2864`, `research-runner.ts:146`, `discovery-run.ts:387`.
- Per-answer citation decision: `packages/canonry/src/citation-utils.ts:33` (`determineCitationState`). Returns `cited` when a project domain matches a cited domain or a grounding-source URI or title, `not-cited` otherwise, and `not-measured` when the engine returned no sources (`isCitationMeasurable`). Competitor domains that were cited are listed by `computeCitedCompetitorDomains` (line 54).
- Citation coverage score (headline): `packages/intelligence/src/visibility-score.ts:41-107`. The share of tracked queries with at least one `cited` snapshot. Queries with only unmeasured answers are excluded from the denominator. Tone is set to caution on a partial-provider run. The label is "Citation Coverage".
- Mention coverage and mention share: `packages/intelligence/src/mention-coverage.ts:36` (`buildMentionCoverage`) and `mention-share.ts:231` (`buildMentionShare`). Competitor and share-of-voice style tallies. README calls this "mention share".
- Gains, losses and first citations: `intelligence/src/gains.ts`, `movement-summary.ts:53,62`, `first-citations.ts:10` (`detectFirstCitations`), `competitor-changes.ts:26,57` (`detectCompetitorGains`, `detectCompetitorLosses`).
- Competitor landscape and pressure: `intelligence/src/competitor-landscape-history.ts`, `competitor-pressure-score.ts`, `competitor-suggestions.ts`, `competitive-signals.ts`.
- Persistent gaps and gap-query scoring: `intelligence/src/persistent-gaps.ts`, `gap-query-score.ts:101` (`buildMentionGapScore`).
- Per-provider scores and trends: `intelligence/src/provider-scores.ts`, `provider-trends.ts`, `provider-pickups.ts`.
- Sentiment (off by default, per `docs/sentiment.md`): a classifier labels a stored English answer `favorable`, `mixed` or `unfavorable` for a frozen subject (`packages/integration-typesafe/src/classifier.ts:82,139`). It runs through the hosted Typesafe API (model `jev-1.13.0` in `docs/sentiment.md`) or through OpenRouter (`packages/canonry/src/sentiment-openrouter.ts:13`). Branded and non-brand queries have separate denominators (`docs/sentiment.md`). Alerts on newly unfavorable answers: `packages/canonry/src/sentiment-alerts.ts`, event `sentiment.unfavorable` (`packages/contracts/src/notification.ts:118`).
- Query discovery and research: `packages/canonry/src/discovery-run.ts`, `research-runner.ts`, `commands/discover.ts`, `commands/research.ts` (README, "Query discovery and research").
- Frequency: sweeps are scheduled with `node-cron` (`packages/canonry/src/scheduler.ts:2`) and can run on demand (`commands/run.ts`).
- Health and insights: `intelligence/src/health.ts`, `insights.ts`, `insight-severity.ts`, `movement-summary.ts`.

## Site and page analysis
- Agent Readiness audit (site crawl and per-page scoring): delegated to the external npm package `@canonry/agent-readiness@8.2.0` (`packages/canonry/package.json:69`). The crawl is started by `runSiteCrawl` (`packages/canonry/src/execute-site-audit.ts:16`). The package is not vendored in this tree and not installed (`node_modules` absent), so the individual check rules cannot be read here. README lists the audit's coverage: AI crawler access, `llms.txt`, structured data, extractable content, internal-link map (README, "Agent Readiness"). The audit engine's repository is `https://github.com/Canonry/agent-readiness` (README line 55).
- What canonry does with the audit result (all in-tree):
  - scores pages as pass (70 or more), partial (40-69) or fail (under 40) per factor, with a worst-page rule (`packages/contracts/src/technical-aeo.ts:71-85`; `packages/canonry/src/site-audit-factors.ts:42-100`);
  - rolls factor scores up into a site scorecard with page shares (`site-audit-factors.ts`);
  - groups site-level issues by code and by duplicate title or meta-description value (`packages/canonry/src/site-audit-issues.ts:1-45`). Codes seen in canonry: `site.duplicate-title`, `site.duplicate-meta-description`, `site.reachability`, `site.future-observation`;
  - classifies template links (`packages/canonry/src/site-crawl-template-links.ts`) and builds an entity registry (`site-audit-entity-registry.ts`);
  - stores snapshots, trends and issue pages (`packages/canonry/src/snapshot-service.ts`; API `technical-aeo` path, `packages/contracts/src/technical-aeo.ts:31-35`, with legacy path `technical-aeo` still accepted).
- Site reachability (a doctor check in-tree): `packages/api-routes/src/site-reachability.ts` and `doctor/checks/site-reachability.ts`. See `aeo-rules.tsv` for the thresholds.
- Demo factor set, not the engine's rules: `packages/canonry/src/demo/seed-site-crawl.ts:21-39` lists 19 factor ids with names and weights (`structured-data`, `content-depth`, `faq-content`, `schema-completeness`, `eeat-signals`, `citations`, `lighthouse`, `geographic-signals`, `content-freshness`, `entity-consistency`, `agent-skill-exposure`, `content-extractability`, `definition-blocks`, `named-entities`, `snippet-eligibility`, `ai-access-files`, `schema-validity`, `technical-seo`, `ai-crawler-access`). These feed a demo seed only; the live engine's ids and thresholds are in the external package.
- Sitemap inspection and Google Search Console coverage: `packages/canonry/src/gsc-inspect-sitemap.ts`, `gsc-inspect-paced.ts`, `gsc-coverage-snapshot.ts`; sitemap commands in `commands/sitemaps.ts`.
- Dead links: an `agent-readiness.dead-links` event name (`canonry/src/` references, from the external crawl).

## Content and recommendations
- Content engine: `packages/intelligence/src/content-classifier.ts`, `content-scorer.ts`, `content-targets.ts`, `content-confidence.ts`. Finds content gaps and the pages to write or improve next (README, "Content engine").
- Recommendation explainer: `packages/canonry/src/agent/recommendation-explainer.ts` (explains site recommendations to the agent).
- JSON-LD generation for WordPress: `packages/integration-wordpress/src/schema-templates.ts:30-38` supports five types: `LocalBusiness`, `Organization`, `FAQPage`, `Service`, `WebPage`. Templates build the JSON-LD (`:46`, `:57`). Injection and stripping are between `<!-- canonry:schema:start -->` markers (`packages/integration-wordpress/src/wordpress-client.ts:825-836`).
- WordPress drafts for review (README; `integration-wordpress/src/wordpress-client.ts`).
- Measurement and action drafts: `packages/canonry/src/measurement-draft-actions.ts`.
- Google Business Profile posts and attributes: `integration-google-business-profile/src/local-posts-client.ts`, `attributes-client.ts`.
- Ads: ChatGPT Ads campaigns created and edited through `integration-openai-ads/src/ads-client.ts` (base `https://api.ads.openai.com/v1`); changes are switched on only after approval (README, "Ads").
- No llms.txt generator, robots.txt generator or content auto-publish outside WordPress was found in-tree.

## Data sources and integrations
- Google Search Console: `packages/integration-google/src/gsc-client.ts`, `oauth.ts`. OAuth through `oauth2.googleapis.com/token`. Also used for sitemap and URL inspection (above).
- Google Indexing API: `indexing.googleapis.com/v3` (URL constant in `packages/integration-google/src/constants.ts`; called from `packages/integration-google/src/gsc-client.ts` and `packages/api-routes/src/google.ts`).
- Bing Webmaster Tools: `packages/integration-bing/src/bing-client.ts` with `submitUrl` (line 326), `submitUrlBatch` (336), `getUrlInfo` (317), `getCrawlStats` (356) and `getCrawlIssues` (364); site checks in `doctor/checks/bing-auth.ts`.
- Google Analytics 4: `packages/integration-google-analytics/src/ga4-client.ts` (`analyticsdata.googleapis.com/v1beta`, `analyticsadmin.googleapis.com/v1beta`).
- Google Ads: `packages/integration-google-ads/src/google-ads-client.ts` (`googleads.googleapis.com`).
- Google Tag Manager: `packages/integration-google-tag-manager/src/client.ts`; conversion-tag checks in `intelligence/src/conversion-tracking-integrity.ts`.
- Google Business Profile: `integration-google-business-profile` (`mybusiness.googleapis.com/v4`, `mybusinessbusinessinformation.googleapis.com/v1`, `businessprofileperformance.googleapis.com/v1`). Reviews and places via `integration-google-places` (`place-details-client.ts`, `review-signals.ts`).
- DataForSEO: `packages/integration-dataforseo/src/client.ts` (`api.dataforseo.com/v3/`, SERP organic live advanced, per `adapter.ts`). README: keyword volume, difficulty, organic rankings and search gaps (README, "SEO Research").
- Common Crawl: `packages/integration-commoncrawl` downloads the hyperlink graph (`data.commoncrawl.org/projects/hyperlinkgraph`) and queries it with DuckDB (`duckdb-query.ts`). README "Backlinks".
- Cloudflare: Worker script and verification (`integration-cloudflare-worker/src/script.ts`, `verify.ts`); queue (`integration-cloudflare-queue`); API `api.cloudflare.com/client/v4`.
- Vercel log drains: `integration-vercel/src/drain.ts` (module re-exported from `index.ts`). Google Cloud Run logs: `integration-cloud-run` (`logging.googleapis.com/v2/entries`). Both feed server-side AI traffic (the exact mapping of Vercel drain payloads was not read).
- WordPress: publish (`integration-wordpress`) and traffic logger plugin (`wordpress-traffic-logger-plugin`, with `integration-wordpress-traffic`).
- Traffic classification: `packages/integration-traffic/src/rules.ts` and `classifier.ts`. Crawlers include GPTBot (line 27), OAI-SearchBot (34), ChatGPT-User (50), ClaudeBot (81), Google-Extended (169), Applebot-Extended (204), Bytespider (199), CCBot (240), PerplexityBot (132), Grok (311). IP-range verification for published operator IP ranges (`ip-verify.ts:1-15`, with Googlebot, bingbot and GPTBot ranges bundled under `ip-ranges/`).
- Sentiment classifier: Typesafe API (`integration-typesafe`) or OpenRouter (see above). Requires an API key.
- Answer engines: keys for OpenAI, Anthropic (Claude), Google Gemini, Perplexity, Meta Muse, OpenRouter, Exa, Parallel, Cloro, and local OpenAI-compatible endpoints (`README.md`, "Supported Engines"; `docs/providers/`).
- MCP clients: Claude Code and Codex plugins; hosted MCP for ChatGPT and Claude Desktop (`README.md`, "Built for Agents"; `docs/mcp.md`, `docs/plugins.md`).
- Notifications: Discord (`packages/canonry/src/notifier.ts`, `server.ts` references), Slack and generic webhooks (`deliverWebhook`, `webhookUserAgent`, notifier imports), review webhooks (`review-webhook-delivery.ts`).

## Outputs
- REST API under `/api/v1` (default prefix, `packages/api-routes/src/openapi.ts:46`). OpenAPI at `GET /api/v1/openapi.json` (README). Built on Fastify (`packages/api-routes/package.json:48`).
- CLI `cnry` with `--format json` for scripts (README; `packages/canonry/src/cli.ts`, `cli-catalog.ts`).
- MCP server (`packages/canonry/src/mcp/`, `mcp-http.ts`) with tool registry (`mcp/tool-registry.ts`) and output schemas (`mcp/schema.ts`).
- Dashboard (`apps/web`).
- Notification events (`packages/contracts/src/notification.ts`): `citation.gained`, `citation.lost`, `mention.gained`, `mention.lost`, `run.completed`, `run.failed`, `health.degraded`, `health.recovered`, `health.urgent`, `health.urgent-resolved`, `sentiment.unfavorable`, `site-health.issue.new`.
- Evidence exports and reports (README, "Self-hosting and API": "evidence exports").
- Scheduled runs and alerts: `packages/canonry/src/scheduler.ts`, `notifier.ts`.
- Demo server (`packages/canonry/src/demo-server.ts`, seeded `summit-roofing` demo project).

## Storage and deployment
- Database: SQLite via `better-sqlite3` (`packages/db/package.json:21`) with Drizzle ORM (`drizzle-orm@0.45.4`). Migrations under `packages/db/`.
- Server: Fastify 5 (`packages/canonry/package.json:83`). Scheduler: `node-cron` 4 (`:87`). Runtime: Node 26 (Dockerfile base `node:26.12.1-bookworm-slim`).
- Single tenant (README, "Self-hosting and API").
- Deployment: Docker image (`Dockerfile`, multi-stage build; config dir `/data/canonry`, port 4100). `canonry-install.sh`. Daemon mode, systemd, reverse proxies and Tailscale (`docs/deployment.md`, per README).
- Config file: `canonry.yaml` for projects and providers; private install config (`config.yaml`) for sentiment (`docs/sentiment.md`).

## Capability list
1. Track mentions in answers from OpenAI, Claude, Gemini, Perplexity, Meta Muse, OpenRouter, Exa, Parallel, Cloro and local models.
2. Track ChatGPT answers through a browser session (CDP).
3. Decide per answer whether the brand or its domain is mentioned (domain and name matching).
4. Decide per answer whether a project domain is cited, using cited domains and grounding sources.
5. Record unmeasured answers when an engine returns no sources (not counted as misses).
6. Compute citation coverage (share of queries with a cited answer).
7. Compute mention coverage and mention share against competitors.
8. Detect citation and mention gains and losses between runs.
9. Detect first citations.
10. Track competitor landscape, pressure and gains or losses over time.
11. Find persistent gaps and score gap queries.
12. Compare per-provider scores and trends.
13. Classify answer sentiment as favorable, mixed or unfavorable (opt-in, English, branded and non-brand split).
14. Alert on newly unfavorable answers.
15. Discover new queries to track and run one-off research.
16. Run scheduled sweeps with node-cron.
17. Crawl the owned site for AI readiness (external engine).
18. Score pages per factor, with pass, partial and fail bands (70 and 40).
19. Roll factor scores up into a site scorecard with page shares.
20. Group duplicate titles and duplicate meta descriptions across pages.
21. Check site reachability with redirect, status and retry rules.
22. Classify template links on a crawl.
23. Inspect sitemap URLs in Google Search Console and record index coverage.
24. Submit URLs to Google Indexing and Bing Webmaster Tools (README).
25. Read Search Console search analytics (integration present; query code not read in full).
26. Read GA4 reports and property lists.
27. Read Google Ads spend and conversions.
28. Check Google Tag Manager conversion tags.
29. Read Google Business Profile accounts, posts, attributes and reviews.
30. Create and edit ChatGPT Ads campaigns after approval (README).
31. Look up keyword volume, difficulty, organic rankings and search gaps via DataForSEO (README).
32. Query Common Crawl backlink graph locally with DuckDB.
33. Classify server-side AI crawler, AI user-fetch and AI referral traffic.
34. Verify crawler identity against published IP ranges (Googlebot, bingbot, GPTBot).
35. Ingest traffic from Cloudflare Workers, Vercel and Cloud Run logs, and a WordPress logger plugin.
36. Generate JSON-LD for LocalBusiness, Organization, FAQPage, Service and WebPage in WordPress.
37. Publish WordPress drafts for review.
38. Find content gaps and recommend pages to write or improve.
39. Explain recommendations to the agent.
40. Expose the full API with OpenAPI, the CLI with JSON output, and an MCP server.
41. Ship agent plugins for Claude Code and Codex.
42. Send webhooks and notifications for twelve event types.
43. Run as a single-tenant Docker or daemon install.
44. Run a seeded demo project.
45. Track measurement portfolios per location, product or site section (README).

## Stated limits
- The CLI reference (`skills/canonry/references/canonry-cli.md:589`) says URL versions whose canonical names the same path are left out of the audit score. This is engine behaviour as documented, not code in this tree.
- The site audit's per-page check rules live in `@canonry/agent-readiness`, which is not in this tree. Its definitions, thresholds and weights cannot be verified here. The README's list of audit coverage is taken from README only.
- Sentiment is off by default and English-only per `docs/sentiment.md`.
- Citation and mention decisions depend on engine output. An engine that returns no sources cannot be measured for citations (`citation-utils.ts:33-43`).
- README claims that are not confirmed in the code I read: ChatGPT Ads management and difficulty figures are only described in README; code exists in `integration-openai-ads` and `integration-dataforseo`, but I did not read those files in full.
- `packages/provider-cdp` has only a ChatGPT target. README's "Meta Muse" and "any OpenAI-compatible local model" are backed by `provider-muse` and `provider-local`.
- The doctor checks (`packages/api-routes/src/doctor/checks/`) are mostly operational (auth, freshness, configuration). Only `site.reachability` probes the site.
- `AGENTS.md` (32 KB) and skill and plugin files are agent-addressed. I scanned them for embedded instructions and found none beyond development rules; I did not read them in full.

## Agent-addressed files (data only, not followed)
- `AGENTS.md` (32 KB): development rules for contributors and agents. Scanned for embedded instructions; none beyond development rules. Not read in full.
- `.agents/`, `.claude/`, `.claude-plugin/`, `plugins/`, `skills/canonry/` and `skills/aero/`: agent plugins and skill files (`SKILL.md` and reference docs). Skills are prompts that call the CLI or API; they are not checks. Not read in full.
- `.impeccable/`, `DESIGN.md`, `PRODUCT.md`: design and product notes. Not read.
