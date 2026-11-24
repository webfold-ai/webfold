# Public benchmark registry: Firecrawl benchmarks page, Openbenchmarks, third-party studies

Read 2026-11-12. Generated from `registry/registry_data.py` by `registry/make_registry.py`; do not edit by hand. Every quoted figure is copied from the cited page and is **quoted, not re-run by us**; 45 of 45 figures were found in the live page text on the day of the run (`registry/results/2026-11-12/quote_verification.json`, with page sha256). Text on the vendor pages that addresses AI agents (onboarding or signup instructions) was ignored; nothing in this registry was derived from following it.

| id | publisher / run by | public part | status | page-reading task? |
|---|---|---|---|---|
| `firecrawl-scrape-content-v1` | Firecrawl / Firecrawl | Yes, whole dataset: HF revision aad2b002cd74147236ee6fb4fd7e2bcf28955c3c, last modified 2025-10-23; files 1-0- | registered only (harness elsewhere) | yes (whole dataset, 1,000 rows) |
| `openbenchmarks-coding-tickets` | OpenBenchmarks Labs / OpenBenchmarks | Runner code only | PROXY RUN (see harness; not the benchmark's metric) | fetch half only; proxy on public pages (could not be scored: see report) |
| `openbenchmarks-multi-hop-company` | OpenBenchmarks Labs / OpenBenchmarks | Runner, fixed agent, vendor adapters and a deterministic offline judge are public | NOT RUN | no |
| `openbenchmarks-company-news` | OpenBenchmarks Labs / OpenBenchmarks | Scored set: 300 private questions | NOT RUN | no |
| `firecrawl-legal-retrieval` | Firecrawl / Firecrawl | 290 of 581 requests public; the dataset/ and runs/ files ship encrypted (canary string in the README); 291 hel | NOT RUN | no |
| `firecrawl-fantasy` | Firecrawl / Firecrawl | 137 of 272 questions public with every answer and grade; grader, answer keys and live-projection page captures | NOT RUN | no |
| `firecrawl-company-enrichment` | Firecrawl / Firecrawl | 102 of 200 public (company_enrichment/gt/companies_public | NOT RUN | no |
| `firecrawl-devdex` | Firecrawl / Firecrawl | 594 of 1,179 public (198 repo, 195 issue/PR, 201 docs); devdex/gt/*_public | NOT RUN | no (agent + search); derived docs-survival metric separately |
| `firecrawl-devdex-docs-survival-derived` | webfold (ours); data: Firecrawl DevDex public sample / us, 2026-11-12 | 201 public docs-track records (query, expected_answer, canonical repo file + site + page stem; no page URL) | PROXY RUN (see harness; not the benchmark's metric) | yes (derived metric, ours; 38 records scored) |
| `firecrawl-search-lift` | Firecrawl / Firecrawl | BrowseComp (1,266), DeepSearchQA (900), HLE text-only (2,108) are other publishers' sets; Firecrawl Search Ben | NOT RUN | no |
| `firecrawl-fable-5-2` | Firecrawl / Firecrawl | DeepSearchQA (900, public via Kaggle and arXiv 2601 | NOT RUN | no |
| `alexandria-benchmarks` | Firecrawl / Firecrawl | No dataset | NOT RUN | no |
| `aimultiple-agentic-search` | AIMultiple / AIMultiple | No harness or dataset located | NOT RUN | no |

Dataset facts re-measured from the CSV (not quoted): scrape-content-dataset-v1 has 1000 rows, 133 with `error`, 150 with empty truth_text; truth_text mean 206.5 words over all 1,000 rows (242.9 over the 850 non-empty; median 156.5), lie_text mean 18.3 over all rows (21.9 over 837 non-empty); the card says ~100 and ~10 (`registry/results/2026-11-12/dataset_facts.json`).

## `firecrawl-scrape-content-v1`: Firecrawl scrape-content-dataset-v1 (1,000-URL scrape coverage / extraction benchmark)

- **Publisher / run by:** Firecrawl / Firecrawl (page: run Jan 13, 2026)
- **Sources:** https://huggingface.co/datasets/firecrawl/scrape-content-dataset-v1; https://www.firecrawl.dev/benchmarks
- **Licence:** dataset card: MIT (HF metadata license: mit). Page text behind the URLs is third-party and not licensed by the card.
- **What is public:** Yes, whole dataset: HF revision aad2b002cd74147236ee6fb4fd7e2bcf28955c3c, last modified 2025-10-23; files 1-0-0.csv (1,000 rows: id, url, truth_text, lie_text, error), README.md. Card: created 2025-10-21, 'may become outdated'.
- **Task and scoring:** A scrape is good if it contains truth_text (core snippet) and not lie_text (non-core snippet). The page counts a URL as covered at >= 10% of the expected core text.
- **Status:** registered only (harness elsewhere). The harness is owned by the bench/tests/firecrawl-scrape-v1 work item; this entry only registers and links it. Firecrawl's own evaluation code was not found by that work (see its METHOD.md section 2), so its scorer there is a reimplementation.
- **Harness:** bench/tests/firecrawl-scrape-v1/ (METHOD.md, OTHER-BENCHMARKS.md, run.py, score.py); dataset facts re-measured here by registry/dataset_facts.py
- **Quoted figures (quoted, not re-run by us):**
  - Coverage (success rate): **96%** (https://www.firecrawl.dev/benchmarks, read 2026-11-12; text found on page: yes)
  - Extraction accuracy (F1): **0.638** (https://www.firecrawl.dev/benchmarks, read 2026-11-12; text found on page: yes)
  - Content recall: **0.639** (https://www.firecrawl.dev/benchmarks, read 2026-11-12; text found on page: yes)
  - Latency (P95): **3,387 ms** (https://www.firecrawl.dev/benchmarks, read 2026-11-12; text found on page: yes)
- **Caveats from the sources:**
  - Denominator, tokenisation, F1 precision definition and which categories ('ten categories') are not stated; the dataset has no category column.
  - The card says ~100-word truth and ~10-word lie snippets; the measured values are in results/<date>/dataset_facts.json.
  - 133 rows carry an `error` recorded at annotation time; 150 rows have empty truth_text; URLs rot (created 2025-10-21).
- **What this does not show:** Nothing here is a webfold result. Respect each site's terms and rate-limit when re-fetching the 1,000 URLs.

## `openbenchmarks-coding-tickets`: Openbenchmarks: web search for coding agents (hard retrieval, incl. the token-efficiency boards)

- **Publisher / run by:** OpenBenchmarks Labs / OpenBenchmarks (third party to Firecrawl); page text: 'No vendor sponsors or controls this benchmark' (multi-turn README)
- **Sources:** https://openbenchmarks.com/web-search-for-coding-agents/most-token-efficient-search-api; https://openbenchmarks.com/web-search/best-web-search-api-for-developers; https://github.com/openbenchmarks-labs/web-search-for-coding-agents; https://huggingface.co/datasets/openbenchmarks/OB-Code-Websearch; https://huggingface.co/datasets/openbenchmarks/OB-Code-Websearch-Val
- **Licence:** runner repo: MIT (Copyright (c) 2026 OpenBenchmarks Labs), pinned a4fc6411013b504385d035fa74f57fab9fd83940. HF datasets: no licence declared (HF metadata license: null).
- **What is public:** Runner code only. Scored set: 100 held-out tickets, NOT distributed. Public: OB-Code-Websearch 30 tickets (10 SAP, 10 ServiceNow, 10 Workday; 'format only', scores 'not comparable to the boards'); a validation set OB-Code-Websearch-Val (55 tickets, 'for developing and tuning', listed, not downloaded here). No run dumps, no leaderboard snapshots in the repo.
- **Task and scoring:** Fixed LLM agent (gpt-5.6-sol; 32 turns, 5 searches, 5 fetches) patches a script from vendor docs; a ticket passes if it compiles, contains every gold token, each gold token has a `# source:` URL, and that URL or the token itself appeared in that run's search/fetch results. Two boards: search-only, and search + fetch (each vendor's own fetch/extract endpoint). Metrics: task completion (3 runs), median task tokens (LLM tokens per ticket), time, cost.
- **Status:** PROXY RUN (see harness; not the benchmark's metric). BOARDS NOT RUN, NOT REPRODUCIBLE: scored tickets are private; the runner needs OPENAI_API_KEY (gpt-5.6-sol) plus a search-vendor key, neither available; a board row is a vendor's own search and fetch together, so a fetch-only component cannot form a row; the judge's gold tokens come from the private catalog. What exists here is an LLM-free PAGE-READING PROXY on the 30 public tickets' gold source pages (answer-token survival and tokens per page for open-source extractors vs webfold). It is not the study's metric and is not placed on any board.
- **Harness:** bench/tests/public-benchmarks-v1/obcode/ (PROTOCOL.md, run.sh, results/<date>/); webfold fetch adapter for the public runner: obcode/adapter/webfold_backend.py (contract-tested offline, NOT run end to end)
- **Quoted figures (quoted, not re-run by us):**
  - Search-only, median task tokens, Firecrawl (rank 1): **7,456** (https://openbenchmarks.com/web-search-for-coding-agents/most-token-efficient-search-api, read 2026-11-12; text found on page: yes)
  - Search-only, median task tokens, TinyFish (rank 2): **7,469** (https://openbenchmarks.com/web-search-for-coding-agents/most-token-efficient-search-api, read 2026-11-12; text found on page: yes)
  - Search-only, task completion, Firecrawl: **70.3 +/- 1.5** (https://openbenchmarks.com/web-search-for-coding-agents/most-token-efficient-search-api, read 2026-11-12; text found on page: yes)
  - Search & fetch, median task tokens, TinyFish (rank 1): **12,844** (https://openbenchmarks.com/web-search-for-coding-agents/most-token-efficient-search-api, read 2026-11-12; text found on page: yes)
  - Search & fetch, median task tokens, Firecrawl (rank 3): **17,379** (https://openbenchmarks.com/web-search-for-coding-agents/most-token-efficient-search-api, read 2026-11-12; text found on page: yes)
  - Search & fetch, task completion, Firecrawl: **76.0 +/- 1.0** (https://openbenchmarks.com/web-search-for-coding-agents/most-token-efficient-search-api, read 2026-11-12; text found on page: yes)
  - Search & fetch, median task tokens, Linkup standard (rank 14): **57,791** (https://openbenchmarks.com/web-search-for-coding-agents/most-token-efficient-search-api, read 2026-11-12; text found on page: yes)
  - Developer search, task completion, Perplexity low (rank 1): **77.3 +/- 2.1** (https://openbenchmarks.com/web-search/best-web-search-api-for-developers, read 2026-11-12; text found on page: yes)
  - Developer search, task completion, Firecrawl /v2/search (rank 2): **70.3 +/- 1.5** (https://openbenchmarks.com/web-search/best-web-search-api-for-developers, read 2026-11-12; text found on page: yes)
  - Page date: **updated 21 Oct 2026** (https://openbenchmarks.com/web-search/best-web-search-api-for-developers, read 2026-11-12; text found on page: yes)
- **Caveats from the sources:**
  - Snapshots disagree: the repo README (snapshot 2026-09-15) lists Brave (LLM Context) 43.0% / 21,000 median tokens and Tavily fast 47.3%; the live developer page (updated 21 Oct 2026) lists Brave 38.0 +/- 2.6 / 14,103 and Tavily basic 51.0 +/- 5.3 / 16,299. Each is quoted with its own URL/date; they are not reconciled.
  - The token-efficiency page does not name the tokenizer or itemise what is counted ('median LLM tokens per ticket'); its headings say 'Top 8' while its tables list 14 rows.
  - Search-only has no fetch step: the agent never opens a page, so a page-reading tool does not enter that board at all.
- **What this does not show:** No webfold score on this study, no rank, no 'would place'. The proxy says nothing about search quality, agent behaviour, task completion or the study's token totals.

## `openbenchmarks-multi-hop-company`: Openbenchmarks: multi-turn company search (multi-hop discovery, F1)

- **Publisher / run by:** OpenBenchmarks Labs / OpenBenchmarks
- **Sources:** https://openbenchmarks.com/multi-turn-company-search; https://github.com/openbenchmarks-labs/multi-turn-company-search; https://huggingface.co/datasets/openbenchmarks/OB-Company-Websearch; https://huggingface.co/datasets/openbenchmarks/OB-Company-Websearch-Val
- **Licence:** runner repo: MIT (Copyright (c) 2026 OpenBenchmarks Labs), pinned d5398ca44d253d2a74a8f3ad859d75b9d2be782e. HF datasets: no licence declared.
- **What is public:** Runner, fixed agent, vendor adapters and a deterministic offline judge are public. Scored set: 45 private questions (375 gold memberships). Public: 10 questions with gold (103 memberships); validation set 25 questions.
- **Task and scoring:** Fixed agent gpt-5.6-sol (medium reasoning; <= 8 turns, 14 searches, 14 fetches) returns the full company set meeting 3-4 constraints; precision, recall, F1, exact-set accuracy over 3 trials; search-only and search + fetch boards.
- **Status:** NOT RUN. not run: needs OPENAI_API_KEY (gpt-5.6-sol) and a search-vendor key; the scored 45 questions are private. A page reader contributes only through the search + fetch board, where the agent decides what to fetch; no agent-free page-reading task exists in this benchmark, so no proxy was built.
- **Harness:** none
- **Quoted figures (quoted, not re-run by us):**
  - Multi-hop F1, Parallel basic (rank 1): **46.5 +/- 1.9** (https://openbenchmarks.com/web-search/best-web-search-api-for-developers, read 2026-11-12; text found on page: yes)
  - Multi-hop F1, Firecrawl (rank 15 of 20 on this page): **30.4 +/- 1.1** (https://openbenchmarks.com/web-search/best-web-search-api-for-developers, read 2026-11-12; text found on page: yes)
- **Caveats from the sources:**
  - Firecrawl's own page ranks Firecrawl '12th of 16 configurations' for this task; the live openbenchmarks developer page lists it 15th of 20; the repo README (2026-09-15) lists it 14th of 19 (search-only) and 13th of 19 (search + fetch, F1 33.2). Different snapshots; not reconciled.
  - Precision runs far ahead of recall on every row (README): the study's own finding is that completeness, not correctness, is the hard part.
- **What this does not show:** No webfold figure.

## `openbenchmarks-company-news`: Openbenchmarks: company-news factual lookup (grounding), 300 questions

- **Publisher / run by:** OpenBenchmarks Labs / OpenBenchmarks
- **Sources:** https://openbenchmarks.com/company-news; https://huggingface.co/datasets/openbenchmarks/OB-News-Websearch
- **Licence:** HF dataset: no licence declared. No runner repo found for this track in this pass.
- **What is public:** Scored set: 300 private questions. Public: OB-News-Websearch, 100 question/answer pairs (HF sha cc30689f..., last modified 2026-11-11), gold answers included, 'not contamination-free'.
- **Task and scoring:** A search API returns up to 10 results; a fixed extract model reads the snippets and a fixed judge (claude-opus-5 via Bedrock per the card) grades; metrics accuracy, AR@1, AR@5, $ per 1k correct.
- **Status:** NOT RUN. not run: needs a search-vendor key and two LLMs (extract model gpt-5.6-terra, judge); search-only snippet task, no page-reading step, so a page reader has nothing to do.
- **Harness:** none
- **Quoted figures (quoted, not re-run by us):**
  - Grounding accuracy, Exa fast (rank 1): **99.3%** (https://openbenchmarks.com/web-search/best-web-search-api-for-developers, read 2026-11-12; text found on page: yes)
  - Grounding accuracy, Firecrawl (rank 7): **95.3%** (https://openbenchmarks.com/web-search/best-web-search-api-for-developers, read 2026-11-12; text found on page: yes)
- **Caveats from the sources:**
  - Public subset (100) differs from the scored set (300).
- **What this does not show:** Nothing about page reading.

## `firecrawl-legal-retrieval`: Firecrawl Legal Information Retrieval Benchmark 2026 (581 requests)

- **Publisher / run by:** Firecrawl / Firecrawl (scored run 3 Nov 2026; latency run 31 Oct 2026)
- **Sources:** https://www.firecrawl.dev/benchmarks/legal-retrieval; https://github.com/firecrawl/benchmark-legal-retrieval
- **Licence:** repo MIT (pinned eda276a85d31a6c3a554dba20b539ea3d6a111d5); the README says data CC-BY-4.0 (read in bench/tests/firecrawl-scrape-v1/OTHER-BENCHMARKS.md). Do not commit decrypted data: the canary string exists to keep it out of repositories.
- **What is public:** 290 of 581 requests public; the dataset/ and runs/ files ship encrypted (canary string in the README); 291 held out.
- **Task and scoring:** Search APIs return top-10 URLs for a model-written legal query; score = exact canonical URL match (gold@1, gold@10, bad@10); no model judges the scores, models labelled the pooled results beforehand.
- **Status:** NOT RUN. not run: a search-ranking task (needs a search backend with US government/legal coverage); no page is read. Agent reference arms need an Anthropic key.
- **Harness:** none; see bench/tests/firecrawl-scrape-v1/OTHER-BENCHMARKS.md section 1
- **Quoted figures (quoted, not re-run by us):**
  - gold@1 Firecrawl Government & Legal Index: **76.2%** (https://www.firecrawl.dev/benchmarks/legal-retrieval, read 2026-11-12; text found on page: yes)
  - gold@1 Claude Code + built-in search: **71.4%** (https://www.firecrawl.dev/benchmarks/legal-retrieval, read 2026-11-12; text found on page: yes)
  - gold@1 Exa: **59.6%** (https://www.firecrawl.dev/benchmarks/legal-retrieval, read 2026-11-12; text found on page: yes)
  - gold@1 Parallel: **54.2%** (https://www.firecrawl.dev/benchmarks/legal-retrieval, read 2026-11-12; text found on page: yes)
  - gold@1 Claude Code, no tools: **47.8%** (https://www.firecrawl.dev/benchmarks/legal-retrieval, read 2026-11-12; text found on page: yes)
- **Caveats from the sources:**
  - Vendor-run; the page says it sells the top-ranked system. Page states '5 systems' and 'Three search APIs' while the headline table shows 4 rows on the benchmarks index.
  - Requests are model-written 'twins' of real requests, not real customer searches.
  - The repo README (pinned commit) discloses: 'On 1 Nov the workshop sent Firecrawl's search team the query, gold and accepted URLs of 49 public rows the index had missed, and the team fixed the index's ingestion; its crews ran all 581 rows, held-out half included', so 'neither half is unseen by the engine'.
- **What this does not show:** Nothing about page reading.

## `firecrawl-fantasy`: Firecrawl FantasyBench: Fantasy Data Benchmark 2026 (272 questions)

- **Publisher / run by:** Firecrawl / Firecrawl (page: first run Oct 16, 2026; updated Oct 15, 2026 as shown)
- **Sources:** https://www.firecrawl.dev/benchmarks/fantasy; https://github.com/firecrawl/benchmark-fantasy
- **Licence:** repo MIT (pinned 0d584eb3d53b1c62212662437ad0764977809733)
- **What is public:** 137 of 272 questions public with every answer and grade; grader, answer keys and live-projection page captures (7 sites) public. Offline re-grade of the shipped answers needs no keys (per the repo README).
- **Task and scoring:** One agent (claude-opus-5-5) answers NFL fantasy questions in a fresh session per answer; only the tools differ (Alexandria MCP, native web search, Flaim MCP); a frozen program grades copied values.
- **Status:** NOT RUN. not run: needs an Anthropic key to drive the agent; the live questions are tied to Week 6 2026 pages saved in October; no agent-free page-reading task.
- **Harness:** none; see bench/tests/firecrawl-scrape-v1/OTHER-BENCHMARKS.md section 2
- **Quoted figures (quoted, not re-run by us):**
  - Success rate, Firecrawl Alexandria: **80.5%** (https://www.firecrawl.dev/benchmarks/fantasy, read 2026-11-12; text found on page: yes)
  - Success rate, native web search: **71.7%** (https://www.firecrawl.dev/benchmarks/fantasy, read 2026-11-12; text found on page: yes)
  - Success rate, Flaim: **71.3%** (https://www.firecrawl.dev/benchmarks/fantasy, read 2026-11-12; text found on page: yes)
- **Caveats from the sources:**
  - Vendor-run; one model, one try per question; past-game differences small, intervals overlap; injury subset 42 questions.
- **What this does not show:** Nothing about page reading.

## `firecrawl-company-enrichment`: Firecrawl Company Enrichment API Benchmark 2026 (200 companies)

- **Publisher / run by:** Firecrawl / Firecrawl (first run Oct 2, 2026; page also lists an Oct 7 entry); discloses that it sells access to four of the six providers
- **Sources:** https://www.firecrawl.dev/benchmarks/company-enrichment; https://github.com/firecrawl/benchmark-company-enrichment
- **Licence:** repo MIT (pinned 3aef8877551eda62dc9f7fd3d2ea84a043a84a32)
- **What is public:** 102 of 200 public (company_enrichment/gt/companies_public.jsonl, with per-field provenance quotes); full set not public; 42 public-sample answer-key corrections listed, 25 held-out corrections counted only.
- **Task and scoring:** Providers get only a company website domain and return a profile; four 'common' fields (HQ, employees, founded, LinkedIn) are code-scored, three extra fields (industry, ticker, revenue) partly AI-judged; answer key from SEC filings, federal labour filings and company sites.
- **Status:** NOT RUN. not run: the task is structured field extraction for a company database provider (needs an LLM or hand-written extraction, and a company database for employees/revenue/ticker); a page reader is only the fetch layer of such an arm. No page-reading sub-metric is claimed.
- **Harness:** none; see bench/tests/firecrawl-scrape-v1/OTHER-BENCHMARKS.md section 3
- **Quoted figures (quoted, not re-run by us):**
  - Common fields, Apollo.io: **89.3%** (https://www.firecrawl.dev/benchmarks/company-enrichment, read 2026-11-12; text found on page: yes)
  - Common fields, People Data Labs: **80.6%** (https://www.firecrawl.dev/benchmarks/company-enrichment, read 2026-11-12; text found on page: yes)
  - Common fields, Ocean.io: **78.7%** (https://www.firecrawl.dev/benchmarks/company-enrichment, read 2026-11-12; text found on page: yes)
  - Common fields, FullEnrich: **72.7%** (https://www.firecrawl.dev/benchmarks/company-enrichment, read 2026-11-12; text found on page: yes)
  - Common fields, ContactOut: **72.7%** (https://www.firecrawl.dev/benchmarks/company-enrichment, read 2026-11-12; text found on page: yes)
  - Common fields, Data Legion: **52.2%** (https://www.firecrawl.dev/benchmarks/company-enrichment, read 2026-11-12; text found on page: yes)
- **Caveats from the sources:**
  - Answer-key corrections were made after the provider calls (public-sample 42, held-out 25 per the repo); missing fields and wrong-company records score 0, so the score mixes coverage and accuracy.
  - On the benchmarks index page the header says 6 providers while the table shows 5.
- **What this does not show:** Nothing about page reading.

## `firecrawl-devdex`: Firecrawl DevDex: Developer Retrieval Benchmark 2026 (1,179 tasks, 3 tracks)

- **Publisher / run by:** Firecrawl / Firecrawl (snapshot Aug 21, 2026, DevDex v1.0.0)
- **Sources:** https://www.firecrawl.dev/benchmarks/devdex; https://github.com/firecrawl/benchmark-devdex
- **Licence:** repo MIT (pinned 2118595750c971b6460f0674ecf6ca9390f1fc8c)
- **What is public:** 594 of 1,179 public (198 repo, 195 issue/PR, 201 docs); devdex/gt/*_public.jsonl; scorer, harness, 132 tests public. Docs track records carry query, expected_answer (one sentence) and canonical_sources (repo file + site + page stem), not a docs-page URL.
- **Task and scoring:** An agent (claude-opus-4-8) with one search tool (10 results per call) cites the repo, issue/PR or docs page; deterministic scoring by canonical URL; recall@10 and MRR@10.
- **Status:** NOT RUN. not run (the benchmark): the agent arms need an Anthropic key (about $0.28 per item, about $165 per arm per the README) and a developer search index. webfold could be plugged in only through the harness's --fetch-tool option (HTTP MCP, stdio not supported). The separate DERIVED page-reading metric over the docs-track public records is reported under its own id (firecrawl-devdex-docs-survival-derived) and is not DevDex's metric.
- **Harness:** none for the benchmark; derived metric: bench/tests/public-benchmarks-v1/devdex-docs/
- **Quoted figures (quoted, not re-run by us):**
  - Overall recall, Firecrawl Developer Index: **63.1%** (https://www.firecrawl.dev/benchmarks/devdex, read 2026-11-12; text found on page: yes)
  - Overall recall, Parallel: **57.7%** (https://www.firecrawl.dev/benchmarks/devdex, read 2026-11-12; text found on page: yes)
  - Overall recall, Mintlify: **54.6%** (https://www.firecrawl.dev/benchmarks/devdex, read 2026-11-12; text found on page: yes)
  - Overall recall, Exa: **53.7%** (https://www.firecrawl.dev/benchmarks/devdex, read 2026-11-12; text found on page: yes)
  - Overall recall, native web search (control): **45.4%** (https://www.firecrawl.dev/benchmarks/devdex, read 2026-11-12; text found on page: yes)
- **Caveats from the sources:**
  - The headline label is 'overall recall' on the benchmarks index while the method text says recall@10 and MRR@10: label and metric are not stated consistently.
  - On the benchmarks index the header says 8 systems and the table shows 5. Single-track leads are often statistically tied (page text).
- **What this does not show:** No webfold figure for DevDex.

## `firecrawl-devdex-docs-survival-derived`: DERIVED by us from the DevDex docs-track public records: gold-snippet survival through page extraction (NOT DevDex's metric)

- **Publisher / run by:** webfold (ours); data: Firecrawl DevDex public sample / us, 2026-11-12
- **Sources:** https://github.com/firecrawl/benchmark-devdex (devdex/gt/docs_public.jsonl, pinned 2118595750c971b6460f0674ecf6ca9390f1fc8c)
- **Licence:** records: MIT (repo). Fetched documentation pages are third-party and not redistributed.
- **What is public:** 201 public docs-track records (query, expected_answer, canonical repo file + site + page stem; no page URL). Our sitemap-based page resolution: 63 resolved, 38 ambiguous, 100 none (of 201); 90 records carry no checkable anchor; 38 records (resolved and with an anchor) were scored.
- **Task and scoring:** Fetch the resolved docs page, extract with each tool, test whether the checkable anchors of expected_answer (code spans, numbers, identifiers) survive, on pages whose own visible text contains them (ceiling).
- **Status:** PROXY RUN (see harness; not the benchmark's metric). OUR derived metric; no LLM, no search, no agent. It says nothing about DevDex recall@10 or MRR@10 and is never compared with a DevDex arm.
- **Harness:** bench/tests/public-benchmarks-v1/devdex-docs/ (PROTOCOL.md, run.sh, results/<date>/report.md)
- **Quoted figures (quoted, not re-run by us):**
- **Caveats from the sources:**
  - Anchors are weak discriminators (false-positive control in the report: other same-site records' anchors appear in 4 to 12 of 88 outputs), so survival is an upper bound.
  - Resolution covers 38 scored records on 14 sites; read the per-site table.
- **What this does not show:** Not DevDex's metric; not search or agent quality; not a vendor comparison.

## `firecrawl-search-lift`: Firecrawl Web Search LLM Leaderboard: Search Lift (4,703 questions)

- **Publisher / run by:** Firecrawl / Firecrawl (data as of Nov 10, 2026)
- **Sources:** https://www.firecrawl.dev/benchmarks/search-lift
- **Licence:** not stated; no repository linked
- **What is public:** BrowseComp (1,266), DeepSearchQA (900), HLE text-only (2,108) are other publishers' sets; Firecrawl Search Bench (429) is private, 'only scores are published'. No harness is linked from the page.
- **Task and scoring:** Each model answers every question with and without Firecrawl Alexandria; LLM grader; lift = with minus without.
- **Status:** NOT RUN. not run: no released harness; the Firecrawl Search Bench set is private; needs many LLM keys; scores an LLM-plus-index system, not a page reader.
- **Harness:** none
- **Quoted figures (quoted, not re-run by us):**
  - Claude Opus 5.5 with Alexandria, score: **79.0** (https://www.firecrawl.dev/benchmarks/search-lift, read 2026-11-12; text found on page: yes)
  - Average lift, all models: **+40.6** (https://www.firecrawl.dev/benchmarks/search-lift, read 2026-11-12; text found on page: yes)
- **Caveats from the sources:**
  - Published by the vendor that built the private set and sells the tool; the page names no independent party.
- **What this does not show:** Nothing about page reading.

## `firecrawl-fable-5-2`: Firecrawl: Claude Fable 5.2 on the Search Lift benchmarks (3,437 rows, 3 sets)

- **Publisher / run by:** Firecrawl / Firecrawl (data as of Nov 10, 2026)
- **Sources:** https://www.firecrawl.dev/benchmarks/fable-5-2
- **Licence:** not stated; no repository linked
- **What is public:** DeepSearchQA (900, public via Kaggle and arXiv 2601.20975) and HLE (2,108, lastexam.ai) are other publishers' sets; FSB (429) is private. No harness is linked.
- **Task and scoring:** Claude Fable 5.2 with built-in Claude Code web search, no tools, or Firecrawl MCP; gpt-5.5 judge.
- **Status:** NOT RUN. not run: no released harness; private FSB set; needs a Claude/OpenRouter key and a judge key; agent-level task.
- **Harness:** none
- **Quoted figures (quoted, not re-run by us):**
  - Firecrawl MCP overall score: **84.7** (https://www.firecrawl.dev/benchmarks/fable-5-2, read 2026-11-12; text found on page: yes)
  - Cost per row with Firecrawl MCP vs builtin tools: **$0.28 vs $0.53** (https://www.firecrawl.dev/benchmarks/fable-5-2, read 2026-11-12; text found on page: yes)
- **Caveats from the sources:**
  - The page says results are 'Not comparable to published full-HLE scores'; a model safety-filter block was rerun on another model and counted wrong for Fable.
- **What this does not show:** Nothing about page reading.

## `alexandria-benchmarks`: Firecrawl Alexandria 'Tool and provider benchmarks' (53 use cases, live telemetry)

- **Publisher / run by:** Firecrawl / Firecrawl (continuously updated)
- **Sources:** https://alexandria.firecrawl.dev/benchmarks
- **Licence:** not stated
- **What is public:** No dataset. The page reports a rolling 24-hour window over Alexandria calls ('providers need 20+ calls'); the snapshot taken by registry/snapshot_alexandria.py is retained in results/<date>/alexandria_snapshot.json.
- **Task and scoring:** Per use case: best provider on 'quality' and fastest provider, measured on every Alexandria call.
- **Status:** NOT RUN. not reproducible: live production telemetry over a 24 h window, no task set and no scoring code; the index page does not define 'quality', and the per-use-case page (alexandria.firecrawl.dev/benchmarks/company-enrichment, section 'How we measure', read 2026-11-12) defines it as 'Calls answered without a tool error, on this use case's tools', i.e. an availability measure, not answer correctness.
- **Harness:** snapshot only (registry/snapshot_alexandria.py)
- **Quoted figures (quoted, not re-run by us):**
  - Header: **53 use cases** (https://alexandria.firecrawl.dev/benchmarks, read 2026-11-12; text found on page: yes)
- **Caveats from the sources:**
  - The headline call count changes between reads (1.5M and 709.8K were observed on the same day by two readers, 24 h window).
- **What this does not show:** Nothing about page reading or about webfold.

## `aimultiple-agentic-search`: AIMultiple agentic search benchmark (third-party study Firecrawl cites, Dec 2025 snapshot)

- **Publisher / run by:** AIMultiple / AIMultiple
- **Sources:** https://aimultiple.com/agentic-search; https://www.firecrawl.dev/benchmarks
- **Licence:** not stated
- **What is public:** No harness or dataset located. The live page (read 2026-11-12) describes a different edition (24 configurations of six APIs, 120 English questions: 50 retrieval queries, 70 answer questions, fixed OpenCode agent, openai/gpt-5.6-luna) from the Dec 2025 edition Firecrawl quotes (8 search APIs, 100 AI/LLM queries).
- **Task and scoring:** Agent Score, mean relevant results, quality (Dec 2025 edition, as quoted by Firecrawl); answer accuracy, cost, latency, nDCG@10, freshness, source support (current edition).
- **Status:** NOT RUN. not reproducible: no public harness; the cited edition is not the one on the live page.
- **Harness:** none
- **Quoted figures (quoted, not re-run by us):**
  - Dec 2025 edition as quoted by Firecrawl: Agent Score: **14.58** (https://www.firecrawl.dev/benchmarks, read 2026-11-12; text found on page: yes)
  - Dec 2025 edition as quoted by Firecrawl: mean relevant results: **4.30** (https://www.firecrawl.dev/benchmarks, read 2026-11-12; text found on page: yes)
  - Current edition: 120 English questions, 24 configurations from six APIs: **24 configurations / 120 questions** (https://aimultiple.com/agentic-search, read 2026-11-12; text found on page: yes)
- **Caveats from the sources:**
  - Firecrawl's own page notes the top intervals overlap, so the ordering is a ranking, not a proven gap.
- **What this does not show:** Nothing about page reading.
