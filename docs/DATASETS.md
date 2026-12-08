# Dataset discovery

webfold finds datasets in two ways: it reads the schema.org/Dataset markup of pages it captures,
and it forwards searches to the corpusforge CLI when that is installed.

**Google Dataset Search has no public API, and its search page must not be scraped or driven by a
script.** webfold never fetches it. What Dataset Search indexes is the schema.org/Dataset JSON-LD
(and microdata) that publishers embed in their own pages, and that is what webfold reads, from the
publishers' pages, under their robots.txt. `webfold dataset-url QUERY` prints the Dataset Search URL
so a person can open it in a browser.

## Surfaces

| Surface | What it does | Network |
|---|---|---|
| `webfold dataset-url QUERY` | Prints `https://datasetsearch.research.google.com/search?query=...` | none |
| `webfold dataset-extract FILE.html [--url U]` | Dataset records of a saved page, as JSON lines (v1) | none |
| MCP `dataset_crawl` | Captures pages into the WARC archive and harvests their Dataset markup | publisher pages only |
| MCP `dataset_search` | Archive search plus `corpusforge search` when it is on `PATH` | via corpusforge |
| MCP `dataset_show` | One archived record; `verify` re-derives it from its WARC record | none |

All three MCP tools are in `webfold-mcp` (`src/bin/webfold_mcp/dataset.rs`) beside `webfold_capture`.
The extractor is `webfold::dataset` (`src/dataset/`).

## Record shape

Records are catalog schema v1, shared with corpusforge's providers:

```
{ schema:1, source, id, kind, title, description (<=2000 chars), url,
  licence:{raw,spdx,class}, access:{gated,auth_required,terms_acceptance}, revision,
  size_bytes, files:[{path,size,sha256}], formats, modalities, languages, tags,
  downloads, likes, updated_at, retrieved_at, discovered_via,
  provenance:{query,endpoint,http_status,response_sha256} }
```

Fields the page does not state are `null`; nothing is inferred. A list field is `null` when the page
says nothing and an array when it does. Records harvested by webfold have `source: "schema-org"` and
`kind: "dataset"`.

### schema.org to v1

| v1 field | read from |
|---|---|
| `title` | `name` / `title` / `headline` |
| `description` | `description` / `abstract`, cut to 2000 characters |
| `url` | `url`; else the `@id` if it is an http URL; else the page URL |
| `id` | `so:` + the first DOI in `identifier`/`sameAs` (lowercased, as `doi:10.x/y`), else the first http `identifier`/`sameAs`, else the dataset's `url` or http `@id`, else `<page url>#<slug of name>`. A bare identifier such as `12345` is not used: it is not unique across sites. |
| `licence` | `license` (a URL, a string, or an object read by `url` then `name`). `spdx` and `class` are set for CC0/CC-BY family, ODC-By, ODbL, PDDL, MIT and Apache-2.0; `-NC` is `noncommercial`, `-ND` is `restricted`; anything else is `unknown` with the raw text kept. |
| `files` | `distribution`: `contentUrl` / `downloadURL` / `accessURL` / `url` / `@id`, `contentSize` / `byteSize`, `sha256` |
| `size_bytes` | the sum of the file sizes, only when every file states a parseable size |
| `formats` | `encodingFormat` / `fileFormat` of the dataset and its distributions (also DCAT `format`, `mediaType`), as written |
| `languages` | `inLanguage` / `language` |
| `tags` | `keywords` (comma-separated text is split), plus `creator:<name>`, `temporal:<temporalCoverage>` and `variable:<variableMeasured name>` because v1 has no field for those |
| `updated_at` | `dateModified` / `modified` |
| `retrieved_at`, `provenance` | the capture: fetch time, HTTP status, SHA-256 of the response body, the page URL as `endpoint` |

Property names are matched on their local name, so DCAT-flavoured JSON-LD (`dct:title`,
`dcat:distribution`, `dcat:downloadURL`, `dcat:keyword`, `dct:license`, `dct:modified`) fills the same
fields. Read: JSON-LD blocks (arrays, `@graph`, `DataCatalog.dataset`, `@id` references within the
document) and microdata (`itemscope`/`itemtype`/`itemprop`, nested items). Not read: RDFa (webfold has
no RDFa parser), `revision`, `access`, `downloads`, `likes`, `modalities` (all `null`).

A malformed JSON-LD block is counted and reported, never fatal; the other blocks on the page are still
read. Limits: 4 MiB per JSON-LD block, 500 datasets per page, 1000 files per dataset.

### `discovered_via`

For a page written to the archive:

```
webfold-capture page=<url> record=<WARC-Record-ID> warc=<path under the archive root>
                offset=<n> length=<n> digest=<WARC-Payload-Digest>
```

(one line, space-separated `key=value`, a space inside a value written `%20`). `warc` + `offset` +
`length` address the gzip member holding the response, the same coordinates `webfold_capture` returns.
For a page that was not archived it is `webfold-page page=<url>`.

## Tools

### `dataset_crawl`

```json
{ "urls": ["https://zenodo.org/records/..."], "sitemap": null,
  "max_pages": 5, "depth": 0, "per_host_delay_ms": 2000, "collection": "datasets" }
```

Captures each page with the `webfold_capture` path (WARC `warcinfo`/`request`/`response`/`metadata`
records, under `$WEBFOLD_ARCHIVE_DIR`, default `<work dir>/archive`, in the `collection` segment) and
appends the page's records to `datasets.v1.jsonl` in the archive root. A record is stored once per
(id, response digest): re-crawling an unchanged page adds nothing, a changed page adds a version and
search returns the latest.

Politeness, all enforced in code:

* robots.txt is read before every page; a disallowed page, or one whose robots.txt cannot be read, is
  not fetched.
* At least `1000` ms between requests to one host; the default is `2000` ms. A smaller value is raised.
* `max_pages` defaults to 5 and is capped at 50. `depth` defaults to 0 (only the pages given) and is
  capped at 2; deeper pages are same-host HTML links only (no files, no other hosts).
* Destinations are checked like any webfold fetch: public addresses only.
* `sitemap` takes at most `max_pages` entries.

Returns the pages (status, the capture citation, dataset ids found, markup report, or why a page was
skipped), the counts, and the limits applied.

### `dataset_search`

```json
{ "query": "sea level", "sources": ["schema-org", "kaggle"], "limit": 10 }
```

`sources` is any of `huggingface`, `kaggle`, `nvidia-ngc`, `nvidia-hf`, `pirateface`, `schema-org`;
omitted means all. `schema-org` is webfold's archive; the others are corpusforge providers, queried with
`corpusforge search QUERY --source S --json` (set `WEBFOLD_CORPUSFORGE_BIN` for another path). Records
returned by corpusforge are checked against v1 and passed through unchanged; invalid ones are dropped and
counted in `notes`. Results from the groups are interleaved and cut to `limit` (default 10, at most 100).

Response: `{kind, query, count, archive_hits, corpusforge, notes, records}`. `corpusforge` is
`ok`, `failed`, `unavailable`, `skipped` or `not requested`. If corpusforge is not on `PATH` only the
archive is searched and `notes` says so. A query beginning with `-` is not forwarded to corpusforge. The
archive ranking is term matching weighted by field (title, tags, formats and id, description), not BM25.

The shapes of corpusforge's `--json` output accepted are an array of records, an object with a `records`
or `results` array, a single record, or JSON lines. This was written against the brief, not against a
corpusforge build; see "Not checked".

### `dataset_show`

```json
{ "id": "so:doi:10.5281/zenodo.1234567", "verify": true }
```

`id` is a record id or its landing-page `url`. Reads webfold's archive only. With `verify`, reads the
WARC record named by `discovered_via`, and reports whether the record id matches, the WARC payload
digest verifies, the body's SHA-256 equals `provenance.response_sha256`, and re-running the extractor on
the archived bytes yields the same id.

## Running over known dataset sites

Pass publisher pages (not search result pages, which most of these sites disallow in robots.txt):

```json
{ "urls": ["https://catalog.data.gov/dataset/<name>", "https://zenodo.org/records/<id>",
           "https://figshare.com/articles/dataset/<title>/<id>",
           "https://www.kaggle.com/datasets/<owner>/<name>",
           "https://huggingface.co/datasets/<owner>/<name>",
           "https://developer.nvidia.com/<dataset page>"],
  "max_pages": 6, "per_host_delay_ms": 3000 }
```

Dataverse installs publish `https://<host>/dataset.xhtml?persistentId=doi:...` pages and a sitemap at
`/sitemap.xml`; use `"sitemap"` with a small `max_pages` there. Whether a given page carries Dataset
markup, and whether robots.txt allows it today, is decided by the page and by the tool at run time;
this list names where such markup is normally published, not pages that were checked. A site's terms may
be stricter than its robots.txt; check them before a larger crawl.

## Checked and not checked

Verified (unit tests, `cargo test` for `webfold::dataset` and the MCP dataset module):

* The extractor against fixtures shaped like a Zenodo record, a Kaggle dataset, a data.gov catalog page
  (schema.org and DCAT-flavoured JSON-LD), an `@graph` with several types and `@id` references, a page
  with several datasets plus a microdata duplicate, and a page with malformed and truncated blocks
  (`tests/fixtures/dataset/`). The fixtures are written to resemble real markup; they are not copies of
  live pages.
* Record round trip through JSON, v1 validation, the licence mapping, size parsing, hostile input.
* The archive store (dedupe, versions, ranking), the corpusforge call shape and absent/failing binary
  handling against a fake executable, and the merge of both result sets.
* The crawl loop (robots refusals, page cap, depth, per-host pause, loopback refusal) and
  crawl, search, show and verify end to end on a fixture archive.

Not checked:

* **No live crawl was run through `dataset_crawl`.** The capture, robots.txt and rate-limit paths it
  uses are the existing `webfold_capture` ones; the new code was exercised only with injected fetchers.
* The real corpusforge CLI: only a fake executable was used. Its `--json` shape, flags and exit codes are
  assumptions taken from the brief.
* The Google Dataset Search URL format was written from knowledge of the public site and not opened.
* How much of the live web carries schema.org Dataset markup, and in which dialects, beyond the fixtures.
* RDFa, and microdata `itemref`, are not handled.

### How this was tested

The full webfold crate could not be built where this was written: `Cargo.toml` pins git dependencies
under `github.com/webfold-ai/` (`ruler`, among others) and `cargo check` failed fetching `ruler` at its
locked revision (`could not read Username`, revision not found: no access to the private repository).
So:

* `webfold::dataset` has no dependency beyond `serde_json`; its 29 unit tests were run in a reduced
  crate that compiles the real `src/dataset/` files unchanged.
* `src/bin/webfold_mcp/dataset.rs` (6 tests) was compiled and run in a reduced crate against a stub of
  the `webfold` lib items it calls (`fetch`, `warc`, `sitemap`, with the real signatures) and a stub
  `capture` that writes the body to a file instead of a WARC. That checks the crawl, search, show and
  verify logic, but not the real WARC writer, `robots_allows` or `rate_limit`. `src/main.rs`,
  `src/lib.rs` and the edit to `capture.rs` (visibility only) were not compiled.
* A live check, not a crawl: robots.txt of `zenodo.org` was read (it allows `/records/`, crawl-delay
  10 s) and five record pages were fetched with `curl`, 12 s apart. Two returned 404 and three returned
  pages typed `SoftwareSourceCode` or `ScholarlyArticle`, not `Dataset`, so the extractor correctly
  found zero datasets in them. No live page with Dataset markup was seen; the Dataset fixtures remain
  fixtures.
