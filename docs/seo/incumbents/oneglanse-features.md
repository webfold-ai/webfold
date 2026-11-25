# OneGlanse: feature catalogue

All file paths are relative to the tool root `incumbent-src/oneglanse/`. Line numbers were read from the source where cited.

## What it is
OneGlanse is an MIT-licensed, self-hosted AI visibility and GEO tracker for marketers and SEO practitioners. It runs a chosen set of prompts on the real ChatGPT, Perplexity, Gemini, Claude and Google AI Overview websites (not their model APIs) using Camoufox and Playwright, saves each answer and its sources, and then has a user-configured LLM score the saved text (`README.md`, "What it does", "How it works"; `ARCHITECTURE.md`).

It is a monorepo: a Next.js and tRPC web app (`apps/web`), a BullMQ browser worker (`apps/agent`), shared services (`packages/services`), a PostgreSQL and ClickHouse schema (`packages/db`), and shared types, errors, utils and UI packages (`ARCHITECTURE.md`, "Where the code lives"). Only the local and self-hosted runtimes are supported; there is no hosted app (`README.md`, "Why no hosted app").

## Answer-engine visibility
- Engines: the `PROVIDER_LIST` constant (`packages/types/src/types/agent.ts:12-18`) names `chatgpt`, `perplexity`, `gemini`, `claude` and `ai-overview`. Each has a provider under `apps/agent/src/core/providers/<provider>/` (`index.ts` in each folder).
- Collection method: the browser submits each prompt to the product UI and extracts answer text and citations. The provider does not call model APIs for collection (`ARCHITECTURE.md`, "Local vs self-hosted"; `apps/agent/src/core/steps/askPrompt.ts`, `apps/agent/src/core/steps/extractSources.ts`).
- Prompt execution: `apps/agent/src/core/prompt-runner/index.ts` (`runPrompts`, line 19), `executePrompt.ts` (line 20), `retryPolicy.ts` (retries with IP rotation on proxy failure, lines 42-75).
- Account and location: runs use the user's own provider sign-ins and saved browser sessions. `README.md` says answers "can vary by account, location, prompt, and time".
- Per-answer record: stored in ClickHouse as `analytics.prompt_responses` with `response`, `sources` (title, cited_text, url, domain, favicon), `model_provider` and `prompt_run_at` (`packages/db/clickhouse-init/schema.sql:13-30`).
- Source handling: `apps/agent/src/lib/extraction/sourceUtils.ts`. `buildSources` (line 70) strips URL fragments, drops provider-owned domains per provider (lines 14-19: chatgpt.com, openai.com, perplexity.ai, gemini.google.com, google.com, claude.ai, anthropic.com), de-duplicates by domain, URL, title and cited text, and builds favicon URLs.
- Analysis of each saved answer by a user-configured LLM, `packages/services/src/analysis/analysisPrompt.ts`. Outputs per answer (`packages/types/src/types/analysis.ts:18-103`):
  - mentions, with a Step 1 counting rule (lines 49-68) that excludes echoes of the question, URL-only mentions and substring matches;
  - mention type: positive, neutral, negative, contrastive, conditional, past-tense, hypothetical (Step 2, lines 90-105);
  - absolute rank across all lists in the answer, from first appearance (Step 3, lines 109-150);
  - sentiment score (Step 4, line 153);
  - visibility score from five weighted components: coverage 25%, placement 25%, structural prominence 20%, frequency 15%, contextual framing 15% (Step 5, lines 177-239);
  - GEO score, a weighted mean of visibility, rank value, sentiment and recommendation, each 25% (Step 6, lines 241-262; rank mapping #1→100 down to #6+→30, unranked mention→15);
  - recommendation type: top_pick, strong_alternative, conditional, mentioned_only, discouraged, not_mentioned (lines 310-327);
  - competitors with visibility, sentiment, rank and whether recommended (lines 264-308; `BrandAnalysisResult.competitors`, `analysis.ts:71-78`);
  - perception: core claims, differentiators, best-known-for, pricing perception (`analysis.ts:83-93`);
  - risks: outdated_info, factual_error, brand_confusion, negative_association, missing_from_response, with severity critical, warning or info (lines 329-353).
- Share of voice: not computed. `apps/landing/src/content/tools.ts` describes other products as having share of voice, but no such metric exists in the OneGlanse code (grep found none in `apps` or `packages`).
- Frequency: runs are started manually from the UI or on a schedule (`apps/web/src/app/(auth)/schedule/schedule-page-client.tsx:97` offers `0 */12 * * *` and a daily time; cron is installed by `packages/services/src/prompt/scheduler.ts` as a `pg_cron` job named `auto_run_prompts_<workspaceId>`, line 61). `ARCHITECTURE.md` notes that cron setup is best effort.

## Site and page analysis
- None. OneGlanse does not crawl, audit or score a website. Its checks operate on AI answers, not on pages (`ARCHITECTURE.md`; no crawler, robots or HTML audit code found in `apps` or `packages`). It has no site or page checks, so `aeo-rules.tsv` has no oneglanse lines.

## Content and recommendations
- Risks and fixes are not generated as content. The analysis lists risk items and a recommendation type, and the analysis prompt tells the model not to invent risks (`analysisPrompt.ts:329-354`).
- No schema, llms.txt, robots or content-generation features.

## Data sources and integrations
- Analysis LLM (user key required): OpenAI Responses API or Chat Completions (`ANALYSIS_OPENAI_API=chat` for OpenRouter, LiteLLM, vLLM), selected by `ANALYSIS_LLM_PROVIDER` (`packages/services/src/analysis/runAnalysis.ts:1-123`, `.env.example:30-43`). Anthropic is `claude-sonnet-4-6`, hard-coded in `runWithClaude` (`runAnalysis.ts`).
- Provider accounts (user sign-in, no API): ChatGPT, Perplexity, Gemini, Claude and Google AI Overview websites. Sign-in is done in the local browser, then sessions are uploaded (`scripts` `auth`, `upload:vps`; `apps/agent/src/auth/cli.ts`).
- Residential proxy (optional, self-host): `.env.example:53-54` lists `THORDATA_PROXY_API_URL` and `PROXY_SCHEME`. `README.md` says a residential proxy is needed for VPS runs.
- Browser: Camoufox (`cloverlabs-camoufox`) with Playwright (`README.md`).
- PostHog telemetry: `apps/web/src/lib/telemetry.ts` sends `user_signed_up` and `user_active` with a SHA-256 hash of the internal user ID. The README says no prompts, answers, scores or names are sent.
- Search engines, Search Console, analytics, CMS: none found.

## Outputs
- Web dashboard (tRPC routers under `apps/web/src/server/api/routers/`: `agent`, `analysis`, `internal`, `prompt`, `workspace`) showing visibility, rank, sentiment, recommendations, sources and changes (`README.md`).
- Export: JSON and CSV of the dashboard (`apps/web/src/app/(auth)/dashboard/_utils/export.ts:59` JSON, `:218` CSV). Sources and prompts pages also have export menus (`apps/web/src/components/export-menu.tsx`).
- No public API, webhooks, alerts or email reports were found. `apps/web/src/server/api/routers/workspace/_schemas.ts:32` only validates an email field.

## Storage and deployment
- PostgreSQL: Better Auth tables (`account`, `session`, `user`, `verification`), `organization`, `member`, `invitation`, `workspaces`, and `pg_cron` schedules (`packages/db/src/schema/auth.ts`, `workspace.ts`; `ARCHITECTURE.md`).
- ClickHouse: `analytics.user_prompts`, `analytics.prompt_responses`, `analytics.prompt_analysis` (`packages/db/clickhouse-init/schema.sql`). Analysis results are stored as a JSON string in `brand_analysis` (line 43).
- Redis with BullMQ: job queues, progress and provider stop coordination (`packages/services/src/agent/redis.ts`, `queue.ts`, `progress.ts`).
- Provider browser sessions and profiles: a mounted filesystem (`ARCHITECTURE.md`).
- Compose stack (`docker-compose.yml`): `agent-worker`, `redis` (redis:7-alpine), `db` (Postgres image), `clickhouse` (clickhouse-server:latest), `web`, `migrate`, `edge`, networks `frontend`, `backend`, `data`.
- Commands (`package.json`): `local` (run-local.mjs), `auth` and `upload:vps` (run-auth.mjs), `self-host` (run-compose.mjs bootstrap).
- Execution gate: `apps/agent/src/worker/executionGate.ts` allows one provider job at a time across the worker process, with a random startup jitter of up to 3 seconds (lines 5-7).
- Agent HTTP API: `apps/agent/src/api.ts` (`POST /auth/sessions`, line 47), bearer-token protected, used to upload provider sessions.

## Capability list
1. Run user-chosen prompts on the ChatGPT website through a browser.
2. Run user-chosen prompts on the Perplexity website through a browser.
3. Run user-chosen prompts on the Gemini website through a browser.
4. Run user-chosen prompts on the Claude website through a browser.
5. Run user-chosen prompts on the Google AI Overview results through a browser.
6. Save each answer's text and citations per prompt, provider and time.
7. Extract and de-duplicate cited sources with title and cited text, dropping provider-owned domains.
8. Detect brand mentions with a documented counting rule (exclude echoes, URL-only mentions and substring matches) using an LLM.
9. Classify each mention as positive, neutral, negative, contrastive, conditional, past-tense or hypothetical.
10. Compute an absolute rank for the brand across all lists in an answer.
11. Score sentiment for each answer (LLM).
12. Score visibility from five weighted components (LLM).
13. Compute a composite GEO score as a weighted mean (LLM-computed).
14. Classify the recommendation: top pick, strong alternative, conditional, mentioned only, discouraged, not mentioned.
15. Extract competitors with visibility, sentiment, rank and recommended flag.
16. Extract perception: core claims, differentiators, best-known-for, pricing perception.
17. Flag risks: outdated info, factual error, brand confusion, negative association, missing from response, with severity.
18. Schedule recurring prompt runs with cron (pg_cron).
19. Run prompts manually from the UI.
20. Use a user-supplied LLM key for analysis (OpenAI, OpenAI-compatible gateways, Anthropic).
21. Inspect individual responses and track changes across runs.
22. Export the dashboard as JSON or CSV.
23. Send anonymous PostHog sign-up and active events.
24. Route provider browsing through a residential proxy (self-host).
25. Upload saved provider sessions to a remote agent with a bearer token.
26. Retry failed prompt runs with proxy IP rotation.
27. Run one provider job at a time per worker, with startup jitter.
28. Multi-workspace accounts with membership and invitations (Better Auth).
29. Self-host with Docker Compose; local run with `pnpm local`.

## Stated limits
- Scores are the analysis model's reading of the saved text, not values from the AI websites (`README.md`, "What it does").
- Answers depend on account, location, prompt and time (`README.md`).
- Provider UI changes can break extraction without a repo change. CI cannot detect them (`ARCHITECTURE.md`, CI and release).
- Browser automation needs a desktop session for provider sign-in. WSL is not supported (`README.md`).
- Scheduled cron installation is best effort; a saved schedule does not prove the cron job was installed (`ARCHITECTURE.md`).
- The analysis prompt's scoring formula is not enforced in code. `analysePromptsForWorkspace.ts`, `runAnalysis.ts` and the agent contain no clamping or recomputation of `geoScore` or `visibility`; the model output is parsed as-is (`runAnalysis.ts`, JSON.parse only).
- The Claude analysis model is hard-coded (`claude-sonnet-4-6`).
- The README's "Why OneGlanse uses the websites instead of the APIs" cites an external Surfer study; I did not verify those figures.
- Share of voice, site audits, content generation and Search Console are absent.
- `apps/landing` (marketing site, separate runtime) and `docs/` were not read in full.

## Agent-addressed files (data only, not followed)
- `AGENTS.md`: engineering rules for contributors (public writing, code navigation). Read in part; contains no instructions aimed at a third party.
- `.claude/CLAUDE.md` and `.codex/config.toml`: client configuration. Not read in full.
- `.mcp.json`: declares one local MCP server, `codegraph` (`pnpm exec codegraph serve --mcp`), for development. Read in full.
- `.env.example`: environment template. Keys exist (for example `OPENAI_API_KEY`, `ANTHROPIC_API_KEY`, `THORDATA_PROXY_API_URL`); values not copied.

