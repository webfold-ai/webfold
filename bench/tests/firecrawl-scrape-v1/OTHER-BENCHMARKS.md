# Other benchmarks on Firecrawl's benchmarks page: what they measure and what Webfold would need

Source for everything below: https://www.firecrawl.dev/benchmarks (read 2026-11-12), its sub-pages
(`/benchmarks/legal-retrieval`, `/fantasy`, `/company-enrichment`, `/devdex`) and the READMEs of the public repositories they link
(fetched as raw files from `raw.githubusercontent.com`; the GitHub API and repo pages are not reachable from the sandbox).
**None of these was run. This file contains no Webfold numbers and no estimates.** Every figure quoted is Firecrawl's (or the
third party's), copied from their page or README, and is quoted only to describe the benchmark, not to compare with Webfold.

Common pattern: all four Firecrawl benchmarks measure a *hosted search index or an LLM agent driving tools*, not page extraction. The
scrape benchmark in this directory is the only one on the page that measures what `webfold scrape` does. In all four, the dominant
cost to reproduce is the driving LLM (an Anthropic key and money), not Webfold.

## 1. Legal Information Retrieval Benchmark (581 requests; page dated Nov 3, 2026)

- **Measures:** whether a search API returns the *official* page (a statute, regulation, court rule...) first (`gold@1`), anywhere in the
  top 10 (`gold@10`, "gold text in top 10"), and whether a contradicting page enters the top 10 (`bad@10`). Each query is a
  model-written legal search call (e.g. `40 CFR 262.17 large quantity generator accumulation container labeling`) about one official
  document; scoring is exact match on the canonical URL or an official alias. Firecrawl's reported systems: Firecrawl Government &
  Legal Index (gold@1 76.2%), Claude Code + built-in search (71.4%), Exa (59.6%), Parallel (54.2%), Claude Code with no tools (47.8%).
- **What is public:** https://github.com/firecrawl/benchmark-legal-retrieval. A 290-item public sample of the 581 (the other 291
  are held out); `dataset/` and `runs/` are shipped **encrypted** with a canary string the README prints; `core/` holds the frozen
  judge, `verify.py` re-scores stored runs, `results.json` has every metric, execution traces are in Git LFS. Code MIT, data CC-BY-4.0.
  "Run your own": add an arm to `pack/experiment.yaml` with your search system and run it over the public half; the same code scores it.
  Labels for "judged copies" and "contradicting pages" were produced by models; scoring itself is deterministic and calls no model.
  Firecrawl's own README discloses that its search team had seen the whole dataset and fixed index ingestion after the freeze, so
  its numbers are not an unseen-data result.
- **What Webfold would need:** (a) a **search backend with legal/government coverage**: `webfold search` is a metasearch over
  ddg/bing/ecosia (`--backend`), and `webfold index crawl/search/map` crawls a *given* seed site; there is no pre-built index of US
  government and court sites (Webfold has per-country modules such as `index resolve` for AU government hosts, not a US legal index).
  Without an index, the score would mostly measure DuckDuckGo/Bing. (b) An adapter that turns the `pack/experiment.yaml` arm into
  `webfold search <query> --count 10` and returns canonical URLs. (c) Decrypting the public half with the canary string (as the
  README describes; not tried). (d) For the Claude Code arms (not Webfold's concern) an Anthropic key. Scoring needs no LLM.
  Only the public 290 can be re-scored by us; full-set numbers are not reproducible by anyone outside Firecrawl.

## 2. Fantasy Data Benchmark ("FantasyBench", 272 questions; page dated Oct 15, 2026)

- **Measures:** an *agent* (a fresh Claude Code session per answer, model claude-opus-5-5, same prompt, only the tools differ) answers
  real fantasy-football questions on the 2026 NFL season: 150 past-game questions (Weeks 1-5; stats, snaps, injuries, scores) and 122
  live questions (Week 6 projections and rankings). Success rate = share answered fully right; accuracy = share of checked values
  correct. Reported: Firecrawl Alexandria 80.5%, native web search 71.7%, Flaim 71.3%.
- **What is public:** https://github.com/firecrawl/benchmark-fantasy. 137-question public sample, past-game key (nflverse, cross-checked
  with Sleeper/ESPN), live projection captures from 7 sites (saved Oct 14-15 2026), every public answer, extraction and grade, the
  frozen grader (`fantasybench/scorer/grade.py`), the setups (`fantasybench/harness/arms.json`). `uv run fantasybench-report` re-grades
  the shipped answers offline with no keys (about a minute).
- **What Webfold would need:** an **Anthropic key / Claude Code** to drive claude-opus-5-5 with Webfold's MCP as the only data tool (the
  `webfold-mcp` binary exists, stdio); a model to "copy values out of each answer" (the grading pipeline uses a model for that step;
  a key is needed unless the cached extractions are reused, which only works for the shipped answers). The **live questions are tied
  to Week 6 2026 pages saved in October**; a Webfold arm scraping today's pages is answering a different week, so only the past-game
  track (nflverse-backed) is meaningfully re-runnable now. Webfold supplies page text only; there is no fantasy data provider, so it
  would behave like the "native web search" control with a better fetcher.

## 3. Company Enrichment API Benchmark (200 companies; page dated Oct 2, 2026)

- **Measures:** provider APIs given only a company website domain return a profile, scored on seven fields (HQ, employee count,
  founding year, LinkedIn page = the four "common" scored by code; industry graded partly by AI judges; stock ticker; revenue)
  against an answer key built from SEC filings, federal labor filings and company websites. Reported (common fields): Apollo.io
  89.3%, People Data Labs 80.6%, Ocean.io 78.7%, FullEnrich 72.7%, ContactOut 72.7%, Data Legion 52.2%.
- **What is public:** https://github.com/firecrawl/benchmark-company-enrichment. A 102-company public sample of the answer key, the
  harness, scoring (free, offline), 42 public answer-key corrections with sources. Run your own provider via
  `benchmark/run_benchmark.py --name X --endpoint 'https://.../enrich?domain={domain}'`; the endpoint returns JSON with
  `company_name, website, hq_city/state/country, employee_count, employee_range, industry, founded_year, linkedin_url, linkedin_id,
  stock_ticker, annual_revenue_usd`. Industry labels not already graded need `--judge` (paid, about $0.02 per label).
- **What Webfold would need:** Webfold has no company database. It could only *scrape the company's own website* (and perhaps a
  public registry page) and something must **extract structured fields** from the text: that is an LLM (or hand-written rules), i.e. an
  LLM key plus a small HTTP shim exposing the endpoint contract above. Fields like employee count, revenue and ticker are mostly
  not on a company's homepage, so such an arm measures the extractor, not Webfold. Fair statement: Webfold is the fetch/clean layer
  of an arm, not an enrichment provider.

## 4. DevDex developer retrieval (1,179 tasks; page dated Aug 21, 2026; the page calls it open)

- **Measures:** an agent (Claude Opus 4.8) is given one search tool returning ten results per call and must cite the repository
  behind a described capability (393 tasks), the issue or PR that fixed a bug (400; issue *or* PR counts), or the docs page that
  answers a how-to (386). Recall@10 and MRR@10 over the first ten citations, deterministic scoring by canonical URL against fixed
  golds, no model judge, and a memorisation gate (items the model answers with no search are dropped). Reported overall recall:
  Firecrawl Developer Index 0.631, Parallel 0.577, Firecrawl Search 0.576, Mintlify 0.546, Exa 0.537, native web search (control)
  0.454, Context7 0.168, no tools 0.013.
- **What is public: yes, the dataset is published.** https://github.com/firecrawl/benchmark-devdex (README fetched; MIT). It ships a
  **594-item public sample** (198 repo, 195 issue/PR, 201 docs; "about half of each track"; the other 585 held out) under `devdex/gt/`,
  the scorer (`devdex/scorer/`, "produced every number"), the agent harness (`devdex/harness/`), `benchmark/run_benchmark.py` for
  your own engine, and 132 tests. I did not download the gt files (the GitHub listing API is blocked here), so I cannot state their
  exact schema. Cost per Firecrawl's README: about $0.28 per item, about $165 for one arm over all three tracks (the full set; the
  594-item sample would be roughly half of that by the same per-item figure; this is arithmetic on their number, not a measurement).
- **How Webfold's search path could be scored, and what is missing:**
  1. *Faithful route* ("Run your own engine"): `run_benchmark.py --name webfold --mcp-url <url> --search-tool <tool> [--fetch-tool <tool>]`.
     The harness mounts a **streamable-HTTP MCP server** exposing one search tool whose query parameter is one of `query, q,
     search_queries, objective, search, prompt` (optional `k/limit/...` and a domain filter), returning JSON/markdown with a URL and
     text per hit. Missing: `webfold-mcp` is **stdio only** (`src/bin/webfold_mcp.rs`, "stdio MCP boundary"), so a thin HTTP-to-stdio
     (or direct `webfold search`) shim is needed; an **Anthropic API key** for the Opus 4.8 driver (none in this environment; already
     recorded as BLOCKED in `bench/docs/catalog/competitive-peers.md` section 8 and `bench/competitive/devdex_voidaccess/README.md`); and a
     **search backend that can find GitHub repos, issues/PRs and docs pages** (Webfold's `search` is a ddg/bing/ecosia metasearch; the
     engines' own coverage decides the score; there is no developer index). Webfold's `scrape` would serve as the optional fetch tool.
  2. *Keyless partial route* (not comparable to the published table, must be labelled so): take each public item's query text, run
     `webfold search <query> --count 10`, canonicalise the URLs, and score recall@10 / MRR@10 against the shipped golds with the shipped
     scorer. No agent rewrites the query, no multi-call search, no fetch step, so it is a different (lower-effort) task than the published
     one and its numbers must not be set next to the leaderboard. It requires only the public gt files and a live search backend;
     the engines may rate-limit or captcha an automated client (the Webfold catalog already notes live-engine breakage is untested).
- **Existing Webfold material:** `bench/webfold/src/bin/dev_search_bench.rs` and `bench/dev-search-bench/` are an *offline fixture* runner
  (a synthetic "gearhaven" site), not DevDex.

## 5. Third-party studies Firecrawl "appears in but did not run"

Quoted by the page; the figures, method and scoring belong to their publishers.

- **Openbenchmarks, web search for coding agents** (github.com/openbenchmarks-labs/web-search-for-coding-agents; public dataset on
  Hugging Face `openbenchmarks/OB-Code-Websearch`, one file `data/eval.jsonl`, listed by the HF API; I did not download it).
  100 held-out enterprise-documentation tickets (SAP, ServiceNow, Workday tags), model fixed at `gpt-5.6-sol`, 3 trials, "task
  completion" requires a grounded source URL from that run; separate search-only and search+fetch boards plus a median-token board
  (the 7,456 and 17,379 median-token figures on Firecrawl's page). The repo is open harness, vendor runners and judge code only; it
  states that the *scored private task set, run dumps and leaderboard snapshots are not included*, so a full reproduction is not
  possible. Webfold would need: an OpenAI key for the fixed model, a search API adapter (a `webfold search` shim), and the judge's
  requirements; again no index.
- **Openbenchmarks, multi-hop company discovery** (github.com/openbenchmarks-labs/multi-turn-company-search; HF
  `openbenchmarks/OB-Company-Websearch` with `data/test.jsonl`, `metadata.json`). 45 multi-constraint questions, 3 trials, agent fixed at
  `gpt-5.6-sol`; precision, recall, F1 and exact-set accuracy; the repo includes the fixed agent, vendor adapters and a deterministic
  offline scorer. Needs an OpenAI key and a search adapter; a metasearch-backed Webfold would be measured on assembling sets over
  several searches, where index quality dominates.
- **AIMultiple agentic search** (https://aimultiple.com/agentic-search; Dec 2025 snapshot; 8 search APIs over 100 AI/LLM queries;
  "Agent Score", mean relevant results, quality scored by the publisher). I did not read the study's method beyond the summary on
  Firecrawl's page; no public harness was found. Not reproducible from what is public here.

## Not asked about but on the same page

"Web Search LLM Leaderboard" (10 models with/without Firecrawl Alexandria, 4,703 questions), "Search Lift" (3 question sets, 3,437 rows)
and a Claude Fable 5.2 page are the same class (LLM agent plus hosted index). Not examined.

## Summary of what blocks each run for Webfold

| Benchmark | Public data | LLM key | Index / backend Webfold lacks | Other |
|---|---|---|---|---|
| Legal retrieval | 290 of 581, encrypted (canary in README) | not for scoring; yes for agent arms | US government/legal index | arm adapter in `pack/experiment.yaml` |
| Fantasy | 137 of 272, answers and grader public | Anthropic (driver + value extraction) | fantasy/projection data provider | live questions tied to Week 6 2026 |
| Company enrichment | 102 of 200 | LLM for field extraction and industry judge | company database | HTTP endpoint shim |
| DevDex | 594 of 1,179 | Anthropic (Opus 4.8 driver) for the faithful route; none for the keyless partial route | GitHub/docs developer index | stdio-to-HTTP MCP shim |
| Openbenchmarks (x2) | HF datasets; scored private set withheld | OpenAI (`gpt-5.6-sol`) | search index | partial reproduction at best |
| AIMultiple | no harness found | n/a | n/a | not reproducible |
