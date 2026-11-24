# Firecrawl `scrape-content-dataset-v1` benchmark: method, scorer, validation, first run

Status: **the scorer is OUR REIMPLEMENTATION, not Firecrawl's.** Firecrawl's evaluation code was not obtainable (section 2).
Consequently none of our coverage / F1 / recall numbers is a like-for-like comparison with Firecrawl's published 96% / 0.638 / 0.639,
and our own cURL/Playwright baselines did **not** reproduce Firecrawl's 75% / 79% (section 5). Read section 5 before using any number.

Files: `run.py` (runner), `score.py` (scorer + metrics), `common.py` (tokeniser and per-URL scoring), `selftest.py` (scorer sanity),
`fetch_dataset.sh` + `CHECKSUMS` (dataset, not committed), `OTHER-BENCHMARKS.md`, `results/<date>/` (summary JSON/MD, per-URL metrics
without page text, gap lists). Full outputs with page text and the raw HTML live outside the repo (see section 7).

## 1. The claim being reproduced (quoted, not run by us)

From https://www.firecrawl.dev/benchmarks (read 2026-11-12), section "Scrape coverage and quality, run Jan 13, 2026": "1,000 URLs from ten
categories of public web pages, scored on whether each tool returned the core page text. Coverage (success rate) 96%. Extraction accuracy
(F1) 0.638. Content recall 0.639. Latency (P95) 3,387 ms. ... 1,000 URLs drawn from diverse public web domains (news, documentation,
e-commerce, finance, and more). A URL counts as covered when the tool retrieved at least 10% of the expected content, defined as core page
text excluding navigation, ads, and footers." The comparison "Firecrawl 96%, Puppeteer 79%, cURL 75%" and "93% fewer input tokens"
(an illustration of a 36,320-token page) are from Firecrawl's site as given in the task brief; I did not find a published method for
the token claim. **Firecrawl itself was not run by us** (no API key); its figures are quoted from its page.

Not stated anywhere I could read: the tokenisation, how F1's precision is defined, whether P95 is over successes or all requests, what
"ten categories" are, what the denominator is.

## 2. Dataset facts (`firecrawl/scrape-content-dataset-v1`, HF revision `aad2b002cd74147236ee6fb4fd7e2bcf28955c3c`, last modified 2025-10-23)

Files: `1-0-0.csv` (1,804,839 bytes, sha256 in `CHECKSUMS`), `README.md`, `.gitattributes`. MIT licence. Card: "created 2025-10-21 and may
become outdated"; "~100-word core snippet", "~10-word non-core snippet".

Columns: `id` (1..1000), `url`, `truth_text` (core snippet, multi-line, "~100 words"; measured median 134 whitespace words, 5th-95th pct 15-758,
two outliers of 4,500+ words), `lie_text` (non-core snippet: navigation/footer/ads; multi-line, usually one menu item per line; median 13 words),
`error` (optional free-text error recorded at annotation time: "This site can't be reached", "timeout", "404", "403 Forbidden", ...).
**There is no category column**, so Firecrawl's "ten categories" cannot be reproduced and per-category results below use a *derived* TLD bucket
(`com`, `cc-tld`, `org/net`, `tech/other-gtld`, `edu/gov`, `other`), clearly not Firecrawl's categories.

Counts: 1,000 rows, 1,000 unique URLs on 1,000 distinct hosts; 133 rows have `error`; 150 rows have empty `truth_text` (128 error rows with
neither snippet, 13+7 others); **850 rows have a non-empty `truth_text`; 822 have both snippets and no `error`**. Under any scorer that counts
empty-truth rows as misses, coverage over 1,000 could not exceed 85%, so Firecrawl's 96% must either exclude them or count them as covered:
the denominator is not stated. A third party (fastCRW, a competitor; not authoritative) says it uses "819 labeled URLs" from the same file.

**Official scorer: not available.** Searched: the dataset card (no links), `firecrawl/scrape-evals` (exists per search results, described as having
`run_eval.py` and `datasets/1-0-0.csv`; raw.githubusercontent.com returns 404 and `add_repo` reports no access), `mendableai/scrape-evals` and other
guessed names (404), the Firecrawl blog (the post URL redirects to the blog index), firecrawl.dev/benchmarks and `/benchmarks/*`
(which link only the HF dataset for this benchmark). Firecrawl's other benchmark repos (`benchmark-devdex`, `-legal-retrieval`, `-fantasy`,
`-company-enrichment`) are readable but are not this benchmark. The internal Rust bin `bench/webfold/src/bin/bench.rs` (written by the Webfold team, not
Firecrawl) uses a 5-gram set recall with the same 10% pass rule and skips empty-truth rows; I used it as one variant, not as an authority.

## 3. Scorer (reimplementation) and every choice made

Applied identically to every tool's output (`common.py`):

1. **Normalisation:** Unicode NFKC, casefold; markdown link targets `](...)`, bare URLs and markdown punctuation are removed (so Webfold's markdown is not
   penalised or favoured against plain-text tools).
2. **Tokens:** word tokens `[^\W_]+`; each CJK/kana/hangul character is its own token (the dataset contains Chinese, Japanese and French pages; whitespace
   splitting would make CJK pages a single token).
3. **Coverage (PRIMARY, "bigram"):** recall = fraction of the *distinct token bigrams* of `truth_text` that occur among the output's bigrams; a URL is
   covered when recall >= 0.10 (Firecrawl's stated "at least 10% of the expected content"). Truth with fewer than 2 tokens cannot be covered.
   - *Why not plain bag-of-tokens:* `selftest.py` shows a unigram recall >= 10% is passed by **53%** (curl) / **48%** (playwright) of *mismatched* pairs (truth of
     page A vs the output of an unrelated page B; stop-words), i.e. it barely discriminates. Bigram recall: **0%** false positives at 10% (1.5% at 5%).
     I chose bigram as the smallest n with ~0 false positives; this choice was made *after* seeing the first validation numbers, on validity grounds only
     (not to hit 75/79), and all three variants are reported side by side: **unigram (loose)**, **bigram (primary)**, **5-gram** (as in Webfold's internal bin).
   - Because the snippet is only ~100 words and a page can change in 13 months, recall of the *real, correctly fetched* page is itself < 100%: on the
     validation fetches, playwright pages that loaded OK had bigram recall >= 10% on **80%**, 5-gram **71%**, unigram 94%.
4. **Recall (reported):** mean of that bigram recall over rows with `truth_text` (unigram mean also in the JSON). Failed fetches count as recall 0.
5. **Precision**, two variants, both reported, neither claimed equal to Firecrawl's:
   - *literal token precision* = (unigram overlap) / (#output tokens). `truth_text` is a ~100-word snippet, not the full core text, so this measures
     output length (a whole-page dump scores ~0.03). **Not comparable to anything.** Reported only because the brief asked for token-level precision.
   - *lie-based precision* ("noise exclusion") = 1 - (fraction of `lie_text` lines found contiguously, word-bounded, in the output). It uses the dataset's
     non-core snippet as the noise reference. Only rows with a non-empty `lie_text` (822+) enter its mean. An empty output has precision 1.
6. **F1 (reported):** harmonic mean of bigram recall and lie-based precision, 0 when recall is 0, averaged over rows with both snippets. It is ours; Firecrawl's
   F1 = 0.638 ~ its recall 0.639 suggests a very different precision definition. **Do not compare our F1 with 0.638.**
7. **Denominators**, stated beside every number: `truth` = the 850 rows with `truth_text` (PRIMARY); `clean` = the 822 with both snippets and no `error`; `all` = all
   1,000, where a row without `truth_text` counts as covered iff the tool returned non-empty text from a successful fetch (our convention; the only content-free criterion).
8. **A tool "returned" text** only if the fetch outcome is `ok` (no HTTP >= 400, no network error, no robots block, not a timeout). Text of an HTTP error page is discarded.
9. **Failure causes** (one per URL): `timeout`, `http_error`, `blocked` (HTTP 401/403/407/429/451, or a short ok-page matching a bot-wall phrase list),
   `empty` (fetched, no text), `network_error` (DNS/TLS/connect), `robots`, `crash`, and `low_coverage` (fetched, non-empty, but < 10% of the truth).
10. **Latency percentiles:** linear interpolation. Reported for `ok` rows and for all attempts that recorded a latency (see per tool below what "latency" means).
11. **Token efficiency:** tokenizer = **`tiktoken` `cl100k_base`** (vocabulary downloaded fine in this sandbox). Input = tokens of the **raw HTML of the same URL as fetched by the
    curl baseline in the same run**; output = tokens of the tool's text. Saved % = 1 - output/input, reported as aggregate (sum over URLs), mean and median per URL, only for
    URLs where the tool returned text AND the curl baseline fetched the raw HTML (n shown). Neither Webfold mode hands back its own raw HTML in `scrape --json`, so a
    common reference was used rather than re-fetching. For the curl baseline itself and for playwright, "output" is visible text. Firecrawl's 93% is a single-page illustration.

## 4. Tools and how each is run (`run.py`)

All: 1 request per URL, concurrency 8 (configurable), hard per-URL timeout 30 s, no retries. All 1,000 URLs are on distinct hosts, so no host sees two requests.

| tool | what | latency measured as |
|---|---|---|
| `curl` | `curl -sS -L --max-redirs 10 --compressed` with a Chrome-like UA + suffix `bench/1.0 (research benchmark; 1 request per URL)`; raw HTML kept (gzip) ; visible text = BeautifulSoup (lxml, fallback html.parser) with script/style/noscript/template/svg/title/meta/link removed, `get_text("\n")`. PDFs/images get no text. | wall clock of the subprocess + parse |
| `playwright` | Python `playwright` 1.65 driving `/opt/pw-browsers/chromium-1243` (Chromium 153), one browser, a fresh context per URL, same UA, `goto(wait_until="load")`, then `document.body.innerText`. Not Puppeteer itself (brief allowed playwright). | context creation to text (browser launch excluded) |
| `webfold` | **one process per URL**: `webfold scrape <url> --json --timeout 30`. The runner adds a robots.txt gate (below). HTTP status is not exposed by this path; rc 0 with empty body is classed `http_error`. | wall clock of the process (includes process start; JSON `elapsed_ms` = extraction only, kept as `latency_inner_ms`) |
| `webfold-native` | one process per URL: `webfold scrape <url> --recovery-json` (the native acquisition path: has HTTP status and a failure taxonomy; the help text calls the native backend "the good path" vs the curl path used by plain `fetch`). Same robots gate. | wall clock of the process |
| `webfold-bulk` | **single process**: `webfold bulk <urls.txt> --out DIR --concurrency 8 --no-shuffle --timeout-ms 30000 --limit N` (shared process, shared connection pool, robots handled by bulk itself). Output = one `.md` per page + manifest.csv/failures.csv. | `fetch_ms` per page from `manifest.csv` (not documented whether it includes conversion; failures have no timing). Batch wall clock and pages/s are in `webfold-bulk.run.json` |
| `trafilatura`, `readability` | `trafilatura.extract` defaults / `readability-lxml` `Document.summary()`, run **offline on the curl baseline's raw HTML** (no extra traffic). A URL the curl baseline failed to fetch inherits that failure. | extraction CPU time only: NOT comparable with the fetching tools |

**Robots.** `webfold bulk` honours robots.txt itself. `webfold scrape` does **not** (verified: it fetched a `Disallow`ed Google `/search` URL; and a local test server with
`Disallow: /`). So for the two per-process modes the runner gates each URL with a robots check (Python `urllib.robotparser`, UA token `webfold`, per-origin cache,
RFC 9309 handling as in Webfold's feature matrix: 4xx -> allow, 5xx -> disallow, unreachable -> allow). `urllib.robotparser` does not implement `*`/`$` wildcards, so the gate
is approximate. Disable with `--no-robots`. The gate time is not in the latency. The baselines do not check robots (Playwright/curl baselines as specified).
**`webfold bulk` caveat (verified):** it reports `blocked by robots.txt` for a host it cannot resolve/connect to (a DNS failure), so its `robots` counts overstate real robots blocks;
`score.py` counts how many of them the curl baseline also could not reach (`robots_labelled_but_curl_network_error`).

**Webfold binary.** Development and the first run use `/home/user/bin/webfold-snapshot` (a debug build, `webfold v0.1.0`, git `75985e97a2`) copied from the scratchpad. **A debug build is not
representative for latency.** Re-run for final numbers with a release build: `python3 run.py --tool webfold --bin /path/to/release/webfold --out <dir>` (and `webfold-native`,
`webfold-bulk`). The library batch path (`webfold::batch`, used by the internal `bench` bin with 64-way tokio concurrency) is a third mode that is not driven by `run.py` and needs a cargo build.

**What is deliberately not done:** no retries, no alternative user agents or proxies after a block (a re-fetch with a different UA/proxy of a blocked URL is bot-check circumvention and was not done),
no JavaScript for Webfold (`scrape` without `--render`; the headless engine is out of scope of this snapshot run).

## 5. Validation of the scorer against Firecrawl's baselines (100-URL smoke check)

Scorer check on the full 1,000-URL run (`selftest.py`, 2026-11-13). Pairing each fetched page's `truth_text` with the output of an *unrelated* page: bigram recall >= 10% passes
**0.6%** of 544 curl pairs and **0.3%** of 623 playwright pairs (0% at 20%), so the primary metric does not reward unrelated text. On the pages that did load, truth coverage at 10% is
**83.3%** (curl) and **82.8%** (playwright): the metric accepts most correctly fetched pages without being the ceiling of 100% (the snippet is ~100 words, the pages are 13 months old).

Reproduction of Firecrawl's baseline numbers (cURL 75%, Puppeteer 79%) from this sandbox, same 850 `truth_text` rows, bigram primary: **cURL 53.3%, Playwright 60.7%** (unigram 59.5% / 68.1%).
**Not reproduced, and the gap is mostly not the scorer.** The same runs *given a fetched page* score 83.4% / 82.8%, and counting every blocked row as covered gives 72.7% / 70.9% (all unfetched rows
as covered: 89.4% / 87.5%). The difference is fetching: from this datacentre egress 187 of 1,000 URLs answer curl with a bot wall (HTTP 401/403/429/451 or a challenge page), 114 with another HTTP error,
30 with a network error, 13 are refused by the sandbox proxy. The official scorer is not available (section 2), so the 75/79 figures cannot be rechecked here; they are Firecrawl's. What is
established: the reimplementation separates related from unrelated text, treats all tools identically, and the three variants (unigram / bigram / 5-gram) rank the six tools in the identical order.

## 6. First full run (1,000 URLs)

Release build of the main branch plus the fixes in the companion Webfold PR, 1 request per URL, concurrency 4 (webfold) / 8 (baselines), 30 s timeout, no retries, robots gate for the per-process modes.
Date of the webfold runs: 2026-11-12/13. Scores: `results/after-2026-11-13/` (this run), `results/before-2026-11-12/` (the same harness against the snapshot before the fixes). Numbers are bigram truth
coverage on the 850 rows with `truth_text` (PRIMARY) and the `lie_text` leakage on the 822 rows with both snippets (lower leak is better; "strict pass" = covered and no `lie_text` line present).

| tool (final run) | truth coverage | recall | lie-line leak (mean) | rows with any leak | strict pass | p50 / p95 ms |
|---|---|---|---|---|---|---|
| curl (visible text) | 53.3% | 0.436 | 45.5% | 55.2% | 3.9% | 926 / 3,149 |
| playwright (`innerText`) | 60.7% | 0.485 | 52.1% | 64.6% | 4.3% | 9,902 / 24,351 |
| trafilatura (on curl HTML) | 48.7% | 0.348 | 7.3% | 26.0% | 27.4% | extraction only |
| readability (on curl HTML) | 37.1% | 0.266 | 4.8% | 19.5% | 23.0% | extraction only |
| **webfold-md** (`webfold md` on curl's HTML) | 50.6% | 0.393 | 8.8% | 30.8% | 24.7% | 7 / 20 (extraction only) |
| **webfold-native** (`scrape --recovery-json`, fetch + extract) | 56.6% | 0.447 | 19.3% | 41.8% | 19.0% | 903 / 3,462 |

Before -> after on the same URLs (webfold only): webfold-native 54.8% -> **56.6%** truth coverage (466 -> 481 of 850 rows; 23 rows gained, 8 lost, all 8 losses are site-side: 4 bot walls, 2 HTTP errors, 2 empty
fetches); webfold-md 50.4% -> 50.6% (lie leak 8.7% -> 8.8%; the md mode runs on identical HTML, so any change is extraction only). The remaining difference between native and curl is acquisition (charset decoding, PDFs, status handling, headers),
not the extractor. Coverage is a "returned >= 10% of the snippet" test, so a tool that dumps the whole page (curl, playwright) leads on coverage and loses on `lie_text` leakage: curl/playwright return the
`lie_text` lines on 55-65% of rows, webfold-md on 31%, trafilatura on 26%. Neither side alone is quality; read the two together.

**Where the uncovered truth rows go (webfold-native, 369 rows not covered; `analyze_gaps.py`):** 152 the site refused curl *and* playwright (nothing to extract), 71 fetched but curl and playwright
also fall under 10% (the snippet is not in the served page / drifted), 43 need script execution (playwright covers them, plain HTML does not; the headless mode is out of scope for this run), 40 other,
37 refused by the runner's robots.txt gate (the baselines do not check robots), 15 extractor losses (curl covers the page, `webfold md` on the same HTML does not: the truth text lives in `<script>` JSON, `<head>`
or a hidden node), 6 PDFs (5 refused by the site, 1 short extraction), 5 refused by the sandbox proxy.

**Failures found and fixed (webfold PR `ccr-11c60241-fc2`), each with a regression test:** (1) `scrape --json` fetched with bare `curl`: no HTTP status, no charset decoding (Shift_JIS pages came back as U+FFFD),
404 bodies counted as scrapes, PDFs read as HTML (15 PDF rows uncovered before, 6 after; 5 of those 6 are site refusals, one extracts 223 characters) -> native fetcher, `status` reported, PDF/Office responses converted (`bench/tests/cli_acquisition_review.rs`);
(2) `<body style="display:none">` (anti-flash) treated the whole page as hidden (www.uhc.com) (`bench/tests/firecrawl_scrape_v1_regressions.rs`); (3) 531 unclosed `<strong>` hit the 256-depth bound and the whole page
was refused (solutions.moen.com); inline formatting no longer counts toward depth and nested same-kind emphasis collapses; block nesting is still bounded (same file). Not fixed, by design or scope: JS-rendered pages, `<script>`-JSON-only
text, robots-gated rows, site blocks.

**Caveats:** a single run per mode, no repeats (no confidence interval; sites vary between runs: 8 webfold-native rows flipped to uncovered from site-side causes between the two runs, 23 flipped to covered);
`urllib.robotparser` is approximate; the sandbox egress is a datacentre IP.

## 7. Reproducing and where data lives

```
./fetch_dataset.sh                       # dataset/ (gitignored) + sha256 check
pip install -r requirements.txt
D=results-raw/2026-11-12
python3 run.py --tool curl --out $D ; python3 run.py --tool playwright --out $D
python3 run.py --tool webfold --bin /path/to/webfold --out $D      # per-process
python3 run.py --tool webfold-bulk --bin /path/to/webfold --out $D # single process
python3 run.py --tool trafilatura --html-from $D --out $D ; python3 run.py --tool readability --html-from $D --out $D
python3 score.py --results-dir $D --out-dir results/2026-11-12
python3 selftest.py --results-dir $D --tool playwright
```
Full outputs (page text, raw HTML, bulk work dirs) for the first run: scratchpad
`/tmp/claude-0/-home-user/7140ace6-8c79-5e0b-862a-dcd7d087d66c/scratchpad/firecrawl-v1/results/2026-11-12/` (and `validation-2026-11-12/`); not committed (size).
