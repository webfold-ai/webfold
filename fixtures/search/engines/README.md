# The engine fixtures — one saved answer per migrated engine

This directory holds the saved answers the registry's parsers are tested
against. A parser test never reaches the network: it reads the answer that
was saved here and compares it with the golden next to it.

## What is in here

| File | What it is |
|---|---|
| `<engine>.<ext>` | the saved answer — the body the engine returned, unchanged |
| `<engine>.capture.json` | what happened: the query, the URL, the status, the outcome |
| `<engine>.golden.json` | the rows the saved answer is read into — the expected answer |
| `<engine>.refused.<ext>` | a body that is not an answer (a challenge, or a failed request), kept as evidence; it is never a fixture |
| `registry.json` | the registry table the capture tool reads, generated from the registry itself |
| `capture.log` | the run's own output |

An outcome of `captured` means the engine answered with a page and the page
was saved. An outcome of `refused` means the engine answered with a challenge
(a captcha, a soft block) — the reason is in the record, the body is kept
under a name that can never be mistaken for a fixture, and there is no
golden. An outcome of `error` means the request itself failed (a status code
or a transport failure). **A failure is never recorded as an empty answer.**

## The run

* host: the build box this repository is built on, 2026-11-23 (UTC)
* tool: `tools/webfold/engine_capture.py`
* query: `rust programming language` — one query, so the goldens are comparable
* one request per engine, the shared 3.2 s slot between requests
* user agent: `webfold/0.1 (+https://github.com/webfold-ai/webfold)`

Regenerate the table and the goldens with:

```sh
cargo test --lib --no-default-features --features native,osint,secrets \
    -- --ignored write_the_registry_table
python3 tools/webfold/engine_capture.py --all
cargo test --lib --no-default-features --features native,osint,secrets \
    -- --ignored regenerate_the_goldens
```

## What came back

39 engines were asked. 19 answered with a page, 10 answered with a challenge,
8 failed at the transport. The registry's 240-odd engines are scope, not
reachability; this run covers the engines webfold already reaches.

| Engine | Outcome | Status | Why | Golden |
|---|---|---|---|---|
| `arxiv` | error | 429 | HTTP 429 | deferred |
| `baidu` | captured | 200 | - | results, 20 rows |
| `baidu-images` | captured | 200 | - | empty, 0 rows |
| `bing` | refused | 200 | challenge: cf-turnstile | deferred |
| `bing-images` | captured | 200 | - | empty, 0 rows |
| `bing-news` | captured | 200 | - | empty, 0 rows |
| `bing-videos` | captured | 200 | - | empty, 0 rows |
| `brave` | error | 429 | HTTP 429 | deferred |
| `brave-images` | error | 429 | HTTP 429 | deferred |
| `brave-news` | error | 429 | HTTP 429 | deferred |
| `brave-videos` | error | 429 | HTTP 429 | deferred |
| `crossref` | captured | 200 | - | results, 20 rows |
| `duckduckgo` | refused | 202 | challenge: bots use duckduckgo too | deferred |
| `duckduckgo-images` | refused | 202 | challenge: bots use duckduckgo too | deferred |
| `duckduckgo-news` | refused | 202 | challenge: bots use duckduckgo too | deferred |
| `duckduckgo-videos` | refused | 202 | challenge: bots use duckduckgo too | deferred |
| `ecosia` | error | 403 | HTTP 403 | deferred |
| `ecosia-images` | error | 403 | HTTP 403 | deferred |
| `google` | refused | 200 | challenge: enablejs | deferred |
| `google-images` | refused | 200 | challenge: enablejs | deferred |
| `google-news` | refused | 200 | challenge: enablejs | deferred |
| `google-videos` | refused | 200 | challenge: enablejs | deferred |
| `hn` | captured | 200 | - | results, 20 rows |
| `marginalia` | captured | 200 | - | empty, 0 rows |
| `mojeek` | refused | 200 | challenge: captcha | deferred |
| `naver` | captured | 200 | - | results, 1 row |
| `openalex` | captured | 200 | - | results, 20 rows |
| `qwant` | captured | 200 | - | empty, 0 rows |
| `qwant-images` | captured | 200 | - | empty, 0 rows |
| `qwant-news` | captured | 200 | - | empty, 0 rows |
| `qwant-videos` | captured | 200 | - | empty, 0 rows |
| `seznam` | captured | 200 | - | captcha, 0 rows |
| `startpage` | captured | 200 | - | empty, 0 rows |
| `wikipedia` | captured | 200 | - | results, 20 rows |
| `yahoo` | error | 500 | HTTP 500 | deferred |
| `yandex` | refused | 200 | challenge: not a robot | deferred |
| `yandex-images` | captured | 200 | - | empty, 0 rows |
| `yandex-music` | captured | 200 | - | empty, 0 rows |
| `yandex-videos` | refused | 200 | challenge: enablejs | deferred |

A golden with no rows is still a golden: it pins that the parser reads *no*
results from that page. That is a property worth keeping — a parser that
started inventing rows from a challenge page would be a bug — but it is not a
proof that the parser reads results.

## What the run found

Nine of the answers carry no rows, and the saved pages say why:

* `bing-news`, `bing-images` and `bing-videos` do carry results — the page has
  `<h2 class=" ns_hd_h2">` cards and `<div class="snippet">` — but webfold's
  Bing parser looks for `li.b_algo`, and the live page no longer uses that
  class.
* `qwant`, `qwant-news`, `qwant-images`, `qwant-videos`, `startpage`,
  `yandex-images` and `yandex-music` return pages whose results are drawn in
  the browser, not in the HTML.
* `marginalia` returns a page with nineteen `<h2>` cards; its parser looks for
  the class `search-result`.
* `seznam` returns a page with results and the word "captcha" in it, and the
  SERP layer classifies it as a captcha because it reads no card.

A parser fix is a separate change, and it is not this one: the migration's
promise is that the same query gives the same rows before and after it, and a
parser fix would change the rows. The goldens make the gap visible; they do
not close it.

## Evidence

| Row | Value | How |
|---|---|---|
| engines asked | 39 | `python3 tools/webfold/engine_capture.py --all` |
| answered with a page | 19 | the capture records |
| answered with a challenge | 12 | the capture records |
| failed at the transport | 8 | the capture records |
| golden with rows | 6 (`baidu`, `crossref`, `hn`, `naver`, `openalex`, `wikipedia`) | the goldens |
| crate tests, before | 1987 passed, 90 failed | `cargo-slot test --lib --no-default-features --features native,osint,secrets` |
| crate tests, after | 2046 passed, 90 failed | the same command |
| the 90 failures | `layout::` 55, `render::` 21, `pdf_out::` 10, `cdp::` 4 | the base's own, untouched |
| clippy | 16 errors, the base's own, none in `src/search/` or `src/serp.rs` | `cargo-slot clippy -p webfold --lib --no-deps --no-default-features --features native,osint,secrets -- -D warnings` |
| registry size | 240 engines over 10 tabs (239 at the start of this work; `marginalia` added) | the registry table |

## Rights

A saved answer is a third party's content. Committing one needs the licence
and terms-of-service check the owner does; this directory was written with one
answer per engine, which is the limit the migration set, not a bulk capture.
