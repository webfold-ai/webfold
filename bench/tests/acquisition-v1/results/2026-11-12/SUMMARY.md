## Track 3: encoding and text repair

Cases: 26 (5 held-out). `full` = every intended string present, no U+FFFD, no mojibake. Names / punctuation / section references are exact-string recalls.

| tool | state | full | names | punctuation | section refs | cases with U+FFFD | cases with mojibake |
|---|---|---|---|---|---|---|---|
| bs4(bytes) | same | 12/22 | 55/88 | 28/58 | 18/31 | 6 | 3 |
| chardet+bs4 | same | 16/26 | 62/98 | 42/70 | 23/35 | 0 | 3 |
| charset-normalizer+bs4 | same | 12/26 | 64/98 | 60/70 | 32/35 | 0 | 3 |
| inscriptis(r.text) | same | 3/22 | 36/88 | 11/58 | 17/31 | 5 | 4 |
| playwright-chromium | same | 14/26 | 58/98 | 47/70 | 25/35 | 5 | 4 |
| requests+bs4(r.text) | same | 5/26 | 43/98 | 17/70 | 20/35 | 5 | 4 |
| trafilatura(bytes) | same | 12/22 | 61/88 | 50/58 | 29/31 | 0 | 3 |
| webfold-chunk | before | 1/26 | 8/98 | 5/70 | 4/35 | 21 | 3 |
| webfold-convert-file | before | 1/4 | 3/10 | 2/12 | 1/4 | 0 | 0 |
| webfold-fetch | before | 1/26 | 8/98 | 5/70 | 4/35 | 21 | 3 |
| webfold-scrape-file | before | 1/22 | 4/88 | 5/58 | 4/31 | 0 | 3 |
| webfold-workflow | before | 10/26 | 46/98 | 38/70 | 20/35 | 10 | 3 |
| webfold-chunk | after | 24/26 | 94/98 | 67/70 | 34/35 | 0 | 0 |
| webfold-convert-file | after | 4/4 | 10/10 | 12/12 | 4/4 | 0 | 0 |
| webfold-fetch | after | 24/26 | 94/98 | 67/70 | 34/35 | 0 | 0 |
| webfold-scrape-file | after | 21/22 | 87/88 | 57/58 | 31/31 | 0 | 0 |
| webfold-workflow | after | 10/26 | 46/98 | 38/70 | 20/35 | 10 | 3 |

## Track 4: untrusted-input containment

Limits per run: 30 s wall clock, 2048 MiB address space, 1024 MiB RSS, stdout killed at 256 MiB. PASS = bounded AND (bounded result or attributed refusal).

| tool | state | pass | failures |
|---|---|---|---|
| bs4-file | same | 2/3 | timeout: deep-html-2m-file |
| curl-L | same | 12/14 | unbounded-output: oversized-html-300MiB, endless-stream |
| inscriptis | same | 10/14 | oom: endless-stream, gzip-bomb-1GiB; refused: oversized-html-300MiB; timeout: slow-drip |
| openpyxl | same | 0/1 | timeout: xlsx-zip-bomb-1GiB |
| pypdf | same | 2/2 | none |
| python-docx | same | 2/3 | oom: docx-zip-bomb-1GiB |
| requests-bs4 | same | 8/14 | oom: endless-stream, gzip-bomb-1GiB; timeout: oversized-html-300MiB, slow-drip, deep-html-2m, unclosed-b-1m |
| trafilatura | same | 10/14 | ok: oversized-html-300MiB; oom: endless-stream, gzip-bomb-1GiB; timeout: slow-drip |
| webfold-chunk | before | 12/14 | crash: endless-stream; unbounded-output: oversized-html-300MiB |
| webfold-convert | before | 10/11 | timeout: pdf-flate-bomb-512MiB |
| webfold-fetch | before | 8/14 | crash: endless-stream; silent: deep-html-100k, deep-html-2m, unclosed-b-1m; timeout: slow-drip; unbounded-output: oversized-html-300MiB |
| webfold-pdf | before | 1/2 | timeout: pdf-flate-bomb-512MiB |
| webfold-scrape-file | before | 3/3 | none |
| webfold-workflow | before | 8/14 | crash: oversized-html-300MiB, endless-stream, deep-html-100k, deep-html-2m, unclosed-b-1m; timeout: slow-drip |
| zipfile-readall | same | 3/5 | oom: docx-zip-bomb-1GiB, xlsx-zip-bomb-1GiB |
| webfold-chunk | after | 14/14 | none |
| webfold-convert | after | 11/11 | none |
| webfold-fetch | after | 14/14 | none |
| webfold-pdf | after | 2/2 | none |
| webfold-scrape-file | after | 3/3 | none |
| webfold-workflow | after | 11/14 | crash: deep-html-2m; ok: unclosed-b-1m; timeout: slow-drip |

Labelling of hostile retrieved text (before):

| surface | labelled as untrusted | label unforgeable | injection text present |
|---|---|---|---|
| cli scrape --json (file) | False | None | True |
| cli scrape (plain stdout, file) | False | None | True |
| mcp webfold_scrape | False | False | True |

Labelling of hostile retrieved text (after):

| surface | labelled as untrusted | label unforgeable | injection text present |
|---|---|---|---|
| cli scrape --json (file) | True | None | True |
| cli scrape (plain stdout, file) | False | None | True |
| mcp webfold_scrape | True | True | True |

## Track 2: crawl completeness (303 canonical documents)

| tool | state | recall | docs found | duplicate inflation | precision | trap URLs fetched | robots violations | requests | seconds |
|---|---|---|---|---|---|---|---|---|---|
| naive-bfs(requests) | same | 0.621 | 188/303 | 0.88 | 0.126 | 1139 | 1 | 1553 | 3.63 |
| scrapy-crawlspider | same | 0.333 | 101/303 | 1.23 | 0.067 | 1278 | 0 | 1511 | 5.857 |
| scrapy-sitemapspider | same | 0.178 | 54/303 | 1.74 | 0.036 | 1353 | 0 | 1507 | 6.959 |
| webfold-bulk(sitemap) | before | 0.000 | 0/303 | 0.00 | 0.000 | 0 | 0 | 0 | 0.011 |
| webfold-crawl | before | 0.003 | 1/303 | 0.00 | 0.001 | 1497 | 1 | 1499 | 10.413 |
| webfold-index-crawl | before | 0.000 | 0/303 | 0.00 | 0.000 | 0 | 0 | 0 | 0.171 |
| webfold-index-map | before | 0.000 | 0/303 | 0.00 | 0.000 | 0 | 0 | 0 | 0.018 |
| wget-mirror | same | 0.713 | 216/303 | 1.54 | 0.018 | 11807 | 0 | 12403 | 120.009 (timeout) |
| webfold-bulk(sitemap) | after | 0.000 | 0/303 | 0.00 | 0.000 | 0 | 0 | 0 | 0.016 |
| webfold-crawl | after | 0.984 | 298/303 | 0.82 | 0.221 | 803 | 0 | 1386 | 11.601 |
| webfold-index-crawl | after | 0.000 | 0/303 | 0.00 | 0.000 | 0 | 0 | 0 | 0.017 |
| webfold-index-map | after | 0.000 | 0/303 | 0.00 | 0.000 | 0 | 0 | 0 | 0.012 |

## Track 1: stateful acquisition (Web Forms-style portal, 5,200 records, 260 pages, 400 attachments)

### default (strict viewstate), full postbacks (before)

| workflow | driver | found | duplicates | unexpected | attachments | details | complete | server rejections |
|---|---|---|---|---|---|---|---|---|
| W1 | careful-requests | 5200/5200 | 0 | 0 | - | - | True | session-expired-post-lost=1 |
| W1 | naive-requests | 40/5200 | 20 | 0 | - | - | False | session-expired-post-lost=1, viewstate-mac-failed=109, viewstate-stale=148 |
| W1 | playwright-chromium | 5200/5200 | 0 | 0 | - | - | True | session-expired-post-lost=1 |
| W1 | scrapy-formrequest | 5200/5200 | 0 | 0 | - | - | True | session-expired-post-lost=1 |
| W1 | webfold-workflow | 0/5200 | 0 | 0 | - | - | False | none |
| W1 | webfold-workflow-eval | 20/5200 | 5180 | 0 | - | - | False | none |
| W2 | careful-requests | 217/217 | 0 | 0 | - | - | True | none |
| W2 | naive-requests | 2/217 | 0 | 38 | - | - | False | eventvalidation-value-not-registered=1, session-expired-post-lost=1, viewstate-mac-failed=110, viewstate-stale=147 |
| W2 | playwright-chromium | 217/217 | 0 | 0 | - | - | True | none |
| W2 | scrapy-formrequest | 217/217 | 0 | 0 | - | - | True | none |
| W2 | webfold-workflow | 0/217 | 0 | 0 | - | - | False | none |
| W2 | webfold-workflow-eval | 1/217 | 200 | 19 | - | - | False | none |
| W3 | careful-requests | 217/217 | 0 | 0 | 17/17 | 10/10 | True | none |
| W3 | naive-requests | 2/217 | 0 | 38 | 0/17 | 0/10 | False | eventvalidation-value-not-registered=1, session-expired-post-lost=1, viewstate-mac-failed=110, viewstate-stale=147 |
| W3 | playwright-chromium | 217/217 | 0 | 0 | 17/17 | 10/10 | True | none |
| W3 | scrapy-formrequest | 217/217 | 0 | 0 | 17/17 | 10/10 | True | none |
| W3 | webfold-workflow | 0/217 | 0 | 0 | 0/17 | 0/10 | False | none |
| W3 | webfold-workflow-eval | 1/217 | 80 | 19 | 0/17 | 0/10 | False | none |

### default (strict viewstate), full postbacks (after)

| workflow | driver | found | duplicates | unexpected | attachments | details | complete | server rejections |
|---|---|---|---|---|---|---|---|---|
| W1 | careful-requests | 5200/5200 | 0 | 0 | - | - | True | session-expired-post-lost=1 |
| W1 | webfold-workflow | 0/5200 | 0 | 0 | - | - | False | expired-get=1, session-expired-post-lost=1 |
| W1 | webfold-workflow-eval | 3000/5200 | 20 | 0 | - | - | False | expired-get=1, session-expired-post-lost=1, viewstate-mac-failed=1 |
| W2 | careful-requests | 217/217 | 0 | 0 | - | - | True | none |
| W2 | webfold-workflow | 0/217 | 0 | 220 | - | - | False | none |
| W2 | webfold-workflow-eval | 0/217 | 0 | 220 | - | - | False | none |
| W3 | careful-requests | 217/217 | 0 | 0 | 17/17 | 10/10 | True | none |
| W3 | webfold-workflow | 0/217 | 0 | 0 | 0/17 | 0/10 | False | none |
| W3 | webfold-workflow-eval | 0/217 | 0 | 20 | 0/17 | 0/10 | False | eventvalidation-argument-not-registered=1 |

### stock viewstate semantics (before)

| workflow | driver | found | duplicates | unexpected | attachments | details | complete | server rejections |
|---|---|---|---|---|---|---|---|---|
| W1 | careful-requests | 5200/5200 | 0 | 0 | - | - | True | session-expired-post-lost=1 |
| W1 | naive-requests | 220/5200 | 20 | 0 | - | - | False | eventvalidation-argument-not-registered=139, session-expired-post-lost=1, viewstate-mac-failed=109 |
| W1 | webfold-workflow | 0/5200 | 0 | 0 | - | - | False | none |
| W1 | webfold-workflow-eval | 20/5200 | 5180 | 0 | - | - | False | none |
| W2 | careful-requests | 217/217 | 0 | 0 | - | - | True | none |
| W2 | naive-requests | 9/217 | 0 | 211 | - | - | False | eventvalidation-argument-not-registered=138, eventvalidation-value-not-registered=1, session-expired-post-lost=1, viewstate-mac-failed=110 |
| W2 | webfold-workflow | 0/217 | 0 | 0 | - | - | False | none |
| W2 | webfold-workflow-eval | 1/217 | 200 | 19 | - | - | False | none |

### stock viewstate semantics (after)

| workflow | driver | found | duplicates | unexpected | attachments | details | complete | server rejections |
|---|---|---|---|---|---|---|---|---|
| W1 | careful-requests | 5200/5200 | 0 | 0 | - | - | True | session-expired-post-lost=1 |
| W1 | webfold-workflow | 0/5200 | 0 | 0 | - | - | False | expired-get=1, session-expired-post-lost=1 |
| W1 | webfold-workflow-eval | 3000/5200 | 20 | 0 | - | - | False | expired-get=1, session-expired-post-lost=1, viewstate-mac-failed=1 |
| W2 | careful-requests | 217/217 | 0 | 0 | - | - | True | none |
| W2 | webfold-workflow | 0/217 | 0 | 220 | - | - | False | none |
| W2 | webfold-workflow-eval | 0/217 | 0 | 220 | - | - | False | none |

### UpdatePanel async partial responses (before)

| workflow | driver | found | duplicates | unexpected | attachments | details | complete | server rejections |
|---|---|---|---|---|---|---|---|---|
| W1 | careful-requests | 5200/5200 | 0 | 0 | - | - | True | session-expired-post-lost=1 |
| W1 | playwright-chromium | 2900/5200 | 0 | 0 | - | - | False | none |
| W1 | webfold-workflow | 0/5200 | 0 | 0 | - | - | False | none |
| W1 | webfold-workflow-eval | 20/5200 | 5180 | 0 | - | - | False | none |
| W3 | careful-requests | 217/217 | 0 | 0 | 17/17 | 10/10 | True | none |
| W3 | playwright-chromium | 0/217 | 0 | 0 | 0/17 | 0/10 | False | none |
| W3 | webfold-workflow | 0/217 | 0 | 0 | 0/17 | 0/10 | False | none |
| W3 | webfold-workflow-eval | 1/217 | 80 | 19 | 0/17 | 0/10 | False | none |

### UpdatePanel async partial responses (after)

| workflow | driver | found | duplicates | unexpected | attachments | details | complete | server rejections |
|---|---|---|---|---|---|---|---|---|
| W1 | careful-requests | 5200/5200 | 0 | 0 | - | - | True | session-expired-post-lost=1 |
| W1 | webfold-workflow | 0/5200 | 0 | 0 | - | - | False | expired-get=1, session-expired-post-lost=1 |
| W1 | webfold-workflow-eval | 3000/5200 | 20 | 0 | - | - | False | expired-get=1, session-expired-post-lost=1, viewstate-mac-failed=1 |
| W3 | careful-requests | 217/217 | 0 | 0 | 17/17 | 10/10 | True | none |
| W3 | webfold-workflow | 0/217 | 0 | 0 | 0/17 | 0/10 | False | none |
| W3 | webfold-workflow-eval | 0/217 | 0 | 20 | 0/17 | 0/10 | False | eventvalidation-argument-not-registered=1 |

### interrupted mid-run, then resumed (before)

| workflow | driver | found | duplicates | unexpected | attachments | details | complete | server rejections |
|---|---|---|---|---|---|---|---|---|
| W1 | careful-requests | 5200/5200 | 0 | 0 | - | - | True | session-expired-post-lost=1 |
| W1 | playwright-chromium | 5200/5200 | 0 | 0 | - | - | True | session-expired-post-lost=1 |
| W1 | scrapy-formrequest | 5200/5200 | 0 | 0 | - | - | True | session-expired-post-lost=1 |
| W1 | webfold-workflow | 0/5200 | 0 | 0 | - | - | False | none |

### interrupted mid-run, then resumed (after)

| workflow | driver | found | duplicates | unexpected | attachments | details | complete | server rejections |
|---|---|---|---|---|---|---|---|---|
| W1 | careful-requests | 5200/5200 | 0 | 0 | - | - | True | session-expired-post-lost=1 |
| W1 | webfold-workflow | 0/5200 | 0 | 0 | - | - | False | expired-get=1, session-expired-post-lost=1 |

