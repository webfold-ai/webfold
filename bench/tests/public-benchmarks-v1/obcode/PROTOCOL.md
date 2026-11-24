# OB-Code page-reading proxy: protocol (written and committed BEFORE any result)

Governing documents: `bench/external-eval/README.md` (round 5; conventions: identical decoded bytes to every tool, official code imported not
re-implemented where possible, no per-benchmark tuning, deviations numbered), `bench/docs/REPRODUCIBILITY.md` (what builds from a clean checkout),
`bench/tests/formats-fidelity-v1/README.md` (metrics defined before results, failures shown). Revision: this file, first commit.

## 0. What this is, and what it is not

The study being referenced is the Openbenchmarks "Web Search API Benchmark for Coding Agents"
(https://openbenchmarks.com/web-search-for-coding-agents; code https://github.com/openbenchmarks-labs/web-search-for-coding-agents, MIT).
Its boards run a fixed LLM agent (`gpt-5.6-sol`) on 100 held-out documentation tickets, once per vendor, with that vendor's own search
and (on the search + fetch board) its own fetch/extract endpoint. Metrics: task completion (a ticket passes only if the patched file
compiles, contains every gold token, and each gold token carries a `# source:` URL that appeared in that run's search/fetch results, or the
token itself appeared in retrieved text), median task tokens, time, cost.

**This directory does NOT reproduce that study, does not compute task completion, median task tokens, time or cost, and never claims a
position on its boards.** Reasons, all verified from the public repo at the pinned commit (SOURCES.md):

1. The scored 100 tickets are private ("not distributed"). The public set is 30 format-only tickets; scores on it are, per the dataset
   card, "not comparable to the boards".
2. The runner needs `OPENAI_API_KEY` (model `gpt-5.6-sol`) plus a search-vendor key. Neither is available here. No agent loop was run.
3. A board row is a vendor's *search and fetch together*. A fetch-only component cannot form a row. A webfold fetch plugged behind another
   vendor's search would be a new, unlisted configuration.
4. The judge's gold tokens come from the private catalog (`required`, `query_forbidden` per ticket). The public rows carry only
   `gold_code`; the tokens are not published. Section 3 defines our derivation. It is a deviation, declared here.

What the proxy measures instead (the part of the study a page-reading tool can touch, with no LLM): **given the ticket's own gold source
page, how much of the answer text survives each extractor, and how many tokens does the page cost the model.** It is the LLM-free
counterpart of the study's "search + fetch" board: the fetch half only, on the pages the gold answers cite.

## 1. Data

`openbenchmarks/OB-Code-Websearch` (Hugging Face; revision in SOURCES.md; file `data/eval.jsonl`): 30 rows, 10 SAP, 10 ServiceNow,
10 Workday. Columns `task_id, vendor, ticket, starter_code, gold_code`. No licence is declared on the dataset card (HF metadata
`license: null`): the rows and the fetched pages are NOT committed; `fetch_dataset.sh` downloads them to the gitignored `data/` and checks
sha256. The runner repo is MIT (copied notice in `LICENCE-NOTE.md`).

Gold source pages: every distinct URL on a `# source: <url>` comment line of `gold_code` (the judge's own `COMMENT_URL` rule). The dataset
card says one per row; the number actually found is a reported count, not assumed.

## 2. Page acquisition (same bytes for every extractor)

- One HTTP GET per URL by `fetch_pages.py`, identifying UA `webfold-bench-eval/1.0 (research; no contact)`, no cookies, redirects followed
  (max 5), 30 s timeout, body capped at 8 MiB. Concurrency 2, at most one request per host per 2 s. `robots.txt` of each host is read
  first (`urllib.robotparser`); a disallowed URL is NOT fetched and is recorded `robots_disallow`. The raw bytes, HTTP status, final URL
  and fetch time go to `data/pages/` (gitignored); a manifest without page text goes to `results/<date>/pages.json`.
- A page is `ok` only on HTTP 200 with a non-empty body. Everything else is reported as such (never dropped from a denominator).
- Decoding: `trafilatura.utils.decode_file`, as in external-eval. The one decoded string is given to every extractor.

## 3. Gold tokens ("needles"): DERIVATION (deviation D1)

The runner's judge (`bench/scripts/coding_search/judge.py`, imported unmodified from the pinned clone) checks `needle in text`
(exact, case-sensitive substring) for each token in `required + query_forbidden`, length >= 4. Those lists are private. We derive:

1. Identifier tokens `[A-Za-z_][A-Za-z0-9_]*` (length >= 4) of every non-comment line of `gold_code`.
2. Drop tokens that occur anywhere in `starter_code` (case-sensitive) and Python keywords/builtins/stdlib names used in the harness
   boilerplate (`import`, `httpx`, `os`, `environ`, `response`, `headers`, `Authorization`, `Bearer`, `Accept`, ...: automatically, because
   the boilerplate is identical in every row, so a token present in >= 20 of the 30 gold files is dropped).
3. Also drop (a) tokens ending `_hard`: the mock server's path placeholders (`acct_hard`, `sys_id_hard`, `user_hard`), which no documentation
   page contains, and (b) tokens that occur (case-insensitively) in the ticket text itself: the ticket already states them, the page does not
   have to teach them. [Rule 3 was added after reading the 30 gold-vs-starter diffs and before any page was fetched or any extractor run.]
   The remainder are the ticket's **candidate needles**. The **primary needles** are the candidates that are *distinctive*: contain `_`, an
   interior capital letter, or a digit, or have length >= 10. Sensitivity set: all candidates.
4. A ticket with no primary needle is excluded from page-level scoring (counted and listed).
5. Validation with the official judge code: build a `CodingTask` per row with `required = primary needles`, then `score_needles(gold_code)`
   must pass and `score_needles(starter_code)` must fail, for every scored ticket (this is the runner's own `selftest` check, which the
   public data alone cannot run because it needs the private catalog). Failures are listed.

This choice was fixed before any page was fetched or any extractor run.

## 4. Extractors

Same decoded string to all (external-eval convention). Configuration is fixed here and not tuned:

| id | what | notes |
|---|---|---|
| `raw_html` | the decoded HTML itself | ceiling for "could any extractor have found it"; also the cost of handing a model unextracted markup |
| `webfold` | `webfold scrape <file> <page-url> --json`, field `markdown` | prebuilt release binary, sha256 in SOURCES.md; no flags |
| `webfold_live` | `webfold scrape <page-url> --json` (webfold does its own fetch) | separate table: includes webfold's fetcher |
| `trafilatura` | `extract(html, url=url, output_format="markdown", include_links=True, include_tables=True, favor_recall=True)` | version in SOURCES.md |
| `readability` | `readability-lxml` `Document(html).summary()` then `html2text` (ignore_images) | |
| `html2text` | `html2text` on the whole page (links kept, images ignored) | the naive fetcher baseline |

An extractor that raises or returns an empty string is recorded as such (`error` / `empty`); it scores 0 recall and 0 tokens.
Tools not installed or not runnable are listed as such, never silently omitted.

## 5. Metrics (all per page, then aggregated; every table shows `pages`, `ok`, and the denominator)

- `ceiling`: does `raw_html` contain every primary needle? Pages where it does not (rot, JS rendering, bot wall, a different page) are
  reported separately as **not an extractor gap** and excluded from "gap" counts, but kept in the all-pages table.
- `needle_recall` = fraction of the ticket's primary needles found (exact substring, as the judge does) in the extractor output;
  `all_present` = 1 if every primary needle is found. Computed on the full output and on **the first 16,000 characters** (the runner's
  `DEFAULT_MAX_FETCH_CHARS`, applied to every vendor's fetch body before it reaches the model). The capped figure is the one that matters
  for the study's setting.
- `tokens` of the delivered text: **tiktoken `o200k_base`** (tiktoken version in SOURCES.md; a public tokenizer, NOT the study's
  accounting, which does not name its tokenizer), on the full output and the 16,000-character cap, plus the runner's own estimate
  `len(chars)//4` (`search.hit_text_stats`). Median and mean per page over `ok` pages only.
- `tokens_per_recalled_needle` is NOT reported (it would reward empty output).
- `gap_pages`: pages where `ceiling` is true and the extractor's capped `all_present` is false. Each gap page is listed with the missing
  needles, so they can be isolated.
- **False-positive control**: for each extractor output, the primary needles of every *other* ticket are tested; the rate at which all of
  an other-ticket's needles appear is reported (expected about 0; if not, the needle set is not discriminating and the recall numbers
  carry that caveat).
- Webfold wall-clock per page is reported for `webfold` (file input, timed alone). It is not compared to anything in the study.

## 6. Reporting rules

- Every figure comes from `results/<date>/*.json` written by `run_proxy.py` in the same run. `report.md` is generated from them.
- Labelled **PROXY, not the study's metric**. No rank, no comparison with any board row, no "would score".
- Pages may have changed since the dataset was made (HF last modified 2026-08-25); the manifest records fetch date and status.
- Scores of webfold on pages where webfold's own fetcher (webfold_live) differs from the shared-bytes run are shown side by side.

## 7. What this does not show

- Not task completion: no agent, no model, no judge on a patched file. A page containing the needle does not mean an agent finds, reads or
  uses it.
- Not search quality: the gold page is handed to the extractor. In the study the agent first has to find the URL.
- Not the study's token count: the study counts LLM tokens over a whole multi-turn loop (prompt, tool results, output); this counts one
  page's delivered text with a public tokenizer.
- Not a vendor comparison: Firecrawl, TinyFish, Exa and others are not run (no keys); the comparison set is open-source extractors only.
- 30 public tickets, three vendors' docs (SAP, ServiceNow, Workday) only; the scored set is different and private.
- Derived needles (D1) are an approximation of the private gold tokens.
- Live pages differ from the pages the tickets were written against.

## 8. Amendments (the first run aborted on ENOSPC on one page and was discarded; its all-zero ceiling had been seen when A2 was made, so A2 is not blind to the outcome)

- A1: rule 3 of section 3 (`_hard` placeholders and ticket-stated tokens) was added after reading the 30 gold-vs-starter diffs, before any page fetch.
- A2: a sixth row `webfold_live_render` (`webfold scrape <url> --render --json`) was added to the live table after the first fetch showed ServiceNow
  pages are JavaScript shells. A real-browser ceiling (headless Chrome dump of the rendered DOM) was attempted through the agent proxy and did not
  complete; it was not pursued further, so no rendered ceiling exists in this run.
- A3: `render_control.py` was added after the ServiceNow rows were seen: it checks whether `--render` executes page scripts at all.
- Outcome (see `results/<date>/report.md`): the ceiling is empty (0 pages), so the extractor comparison could not be scored. This protocol's
  section 5 gap/recall tables are therefore empty by design of the data, not by omission.
