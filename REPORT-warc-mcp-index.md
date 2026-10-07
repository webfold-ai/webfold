# webfold W4 — WARC capture + index + MCP surface

Origin: developed in the `w4-webfold-warc-capture` worktree; carved onto current `main` as the commits in this PR.
The SHAs below are the original development commits, not the carved ones:

| commit | contents |
|---|---|
| `4668c59` | warcinfo/request/metadata records, standard digests, true CDX offsets, random access |
| `39174d7` | `CrawlIndex` postings map behind `search`; `webfold_capture` MCP tool |
| `698aea7` | move `webfold_capture` into its own module file (file-length ceiling) |

SCOPE: `src/warc/{mod,records,index,random,reader_tests,roundtrip_tests}.rs`,
`src/crawl_index.rs`, `src/bin/webfold_mcp.rs`, `src/bin/webfold_mcp_capture.rs` —
WARC record set + integrity headers + random access + CDP-less byte index +
MCP capture tool + real inverted index. Completion condition: round-trip,
random-access, corruption-detection, capture-handler and search-equivalence
tests green; existing readers/tests unchanged except two deliberate edits named below.

REGISTER: parser (WARC record layout + CDX sidecar + inverted index), cli
(`webfold_capture` tool surface), security (archive path authority). Exclusions:
no new dependencies, no changes to `mcp.rs`, no changes to `webfold capture` CLI
semantics beyond the record set it now writes.

---

## 1 · WARC records (gap a)

`WarcWriter::write_response` now writes FOUR records per capture, in this order:

1. `warcinfo` — `software: webfold/<version>`, `format: WARC File Format 1.0`,
   `robots`, `conformsTo`, and `isPartOf` when `WarcMeta::is_part_of` is set
   (omitted entirely when unset — never emitted empty).
2. `request` — a synthesised HTTP/1.1 request line + `Host` / `User-Agent` /
   `Accept`, `Content-Type: application/http; msgtype=request`, paired to the
   response through `WARC-Concurrent-To`.
3. `response` — the entity body, `WARC-Concurrent-To` naming BOTH the
   `warcinfo` id and the `request` id.
4. `metadata` — `application/warc-fields` body carrying `fetchedAt`, `finalURL`,
   `status`, `contentType`, `httpMethod`, `contentSHA256`, `payloadDigest`.

**Digests.** No `sha1` crate is in webfold's dependency graph and this change adds
none, so both standard headers carry an explicitly labelled algorithm:
`WARC-Block-Digest: sha256:<BASE32>` (over the header block + blank line + body
+ trailer, excluding the two digest lines themselves — a digest cannot cover
itself) and `WARC-Payload-Digest: sha256:<BASE32>` on `response` and `metadata`
records (the WARC `algorithm:value` form with a named algorithm; stock readers
key off the `:` and the name). The non-standard
`Webfold-Body-SHA256-B64` header is **kept unchanged** for existing consumers,
and `webfold::verify_block_digest` / `verify_payload_digest` recompute either
digest from a parsed record.

`WarcWriterV2` is now a type alias for `WarcWriter` (one writer, one byte
layout — see the alias's doc comment).

DELIBERATE TEST EDITS (2, both reported):
* `reader_tests::round_trips_v2_writer_output_through_v2_reader` — expected a
  lone `response` record; now asserts the four-record set and still asserts the
  same thing that made it worth keeping (the response body round-trips
  byte-for-byte).
* `mod tests_v2::itoa_renders_correctly` — DELETED: its subject (`itoa_buf`) was
  a v2-writer helper with no remaining caller. Replaced by
  `v2_is_an_alias_for_v1_not_a_second_layout`, which pins the alias.

No other existing test was changed.

## 2 · Byte index and random access (gap a, cdx)

* The CDX keeps its exact **8 columns** (no consumer breaks), but columns 7/8
  are now the TRUE byte offset and on-disk length of the record instead of a
  hardcoded `0`.
* A second sidecar `<file>.idx` lists EVERY record (`warc_type`, `record_id`,
  `offset`, `length`, `concurrent_to`, digests) — this is where the
  `urn:uuid` minted at write time becomes recoverable. API: `warc::index::{read_index,
  parse_index, read_cdx, parse_cdx, IndexEntry, CdxEntry, RecordPlacement}`.
* `WarcWriter::write_response` now returns `RecordPlacement` (record id,
  offset, length, digests, content sha) instead of `()`.
* To make compressed offsets real, each record is written as **one
  self-contained gzip member** (the Common Crawl convention). `[offset,
  offset+length)` is therefore exactly one decompressable member, and
  `warc::random::read_record_at` decodes it with no scan. NOTE for consumers:
  `flate2::read::GzDecoder` reads only the FIRST member — anything decoding a
  whole `.warc.gz` must use `MultiGzDecoder` (the repo's CLI path already
  shells out to `gunzip -c`, which is member-aware).

## 3 · Round trip and corruption detection (gap a)

`src/warc/roundtrip_tests.rs`:
`write_then_read_all_returns_the_four_record_set_with_matching_ids`,
`corrupted_digest_is_detected` (one flipped payload byte fails BOTH digests; a
swapped `Content-Type` fails the block digest; a substituted valid-looking
digest fails too), `cdx_and_index_agree_on_the_true_record_offset`,
`every_record_offset_is_distinct_and_non_overlapping`,
`is_part_of_is_omitted_when_unset`,
`plain_warc_files_carry_the_same_record_set_at_raw_offsets`.

## 4 · MCP capture (gap b)

`webfold_capture` in the SHIPPED binary: url in, citation JSON out —
`{url, final_url, status, fetched_at, warc_file, record_id, offset, length,
payload_digest, content_sha}` (plus `cdx_file`, `index_file`,
`records_written`). Field names are contractual.

Path authority: output always lands under `$WEBFOLD_ARCHIVE_DIR`, else
`<work_dir>/archive`. The caller supplies at most ONE segment (`collection`,
recorded as `isPartOf`); a segment that is absolute, `.`/`..`, contains a
separator or NUL is refused before any filesystem call. The filename is a
digest of the URL, never the URL, so a hostile URL cannot steer the write.

Tests are offline (fixture fetch injected into `capture_to_warc`):
`capture_writes_a_warc_and_returns_a_resolvable_citation` (seeks to the
returned offset, decodes one member, checks the returned `record_id` IS that
record, both digests verify, CDX agrees), `capture_records_policy_metadata_and_the_is_part_of_collection`,
`capture_refuses_path_traversal_in_the_collection_name` (8 hostile segments +
traversal-in-URL), `capture_refuses_non_http_urls_without_calling_the_fetch`,
`capture_reports_fetch_failures_without_writing_a_warc`,
`webfold_capture_is_advertised_and_dispatched`.

## 5 · Dead handlers in `src/mcp.rs` (gap c) — table for the owner

`mcp::serve` has zero callers, so all of these are unreachable today. **NOT
deleted** — here is the mapping and a recommendation only.

| `src/mcp.rs` handler | shipped `webfold_mcp` equivalent | recommendation |
|---|---|---|
| `scrape_page` | `webfold_scrape` (markdown from url/path), `webfold_fetch` (raw response) | **port** the acquisition-option surface (`action_budget`, `budget_seconds`) — that is the only behaviour the shipped tool lacks |
| `search_crawl` | `webfold_index_search` | **port nothing** — same `CrawlIndex::search` underneath; the shipped tool additionally returns rank/elapsed and re-crawls per call |
| `crawl_start` | `webfold_crawl` (shells to `webfold crawl`), `webfold_index_crawl` | **delete from mcp.rs** or port the session-id model; the shipped tool covers crawl-with-chunks |
| `crawl_status` | NONE (no shipped tool reports crawl progress/session metrics) | **delete from mcp.rs** unless a background-crawl surface is wanted; the shipped crawl is synchronous |
| `crawl_cancel` | NONE (no shipped long-running crawl exists to cancel) | **delete from mcp.rs** — dead by construction once `crawl_start` goes |
| `batch_scrape` | `webfold_batch` (dir of HTML) | **delete from mcp.rs**; if URL-list batching is wanted, port it as a shipped tool instead |
| `extract_structured` | `webfold_workflow` (schema-driven extraction), `webfold_chunk` | **keep the logic, delete the handler** — `scrape_options`/workflow already own schema extraction |
| `sitemap_map` | `webfold_index_map` | **delete from mcp.rs** (shipped equivalent exists) |
| `sitemap_urls` | `webfold_index_map` (entries carry `loc`) | **delete from mcp.rs** |
| `web_search` | `webfold_search`, `webfold_search_json`, `webfold_serp_normalize` | **delete from mcp.rs** |

Net: 2 worth porting (`scrape_page` options, and the crawl-session trio only if
background crawls are wanted), 7 have shipped equivalents or are dead by
construction. `src/mcp.rs` also contains ~25 other handlers with the same
zero-caller status; this table covers only the 9 named in the audit.

## 6 · Inverted index (gap d)

`CrawlIndex` now carries a real postings map (`term → [(slot, tf)]`) built at
insert time, plus `page_slots` / `page_lite` / `slot_of` / `slot_terms`.
Postings carry a slot index, not a URL, so scoring a hit is an array index — no
string hashing, no allocation per candidate. `search` walks only the query
terms' postings; the old corpus-wide sweep is preserved verbatim as
`search_linear` (reference implementation, not a fallback, no production
caller). Re-inserting a URL retracts its old postings, so `add` still REPLACES
rather than double-counts — the old sweep keyed off the page itself and simply
replaced it.

**Doc claim fixed.** The old "O(1) keyword index lookup" was false. The module
doc now says what is true: one hash lookup per query term plus work
proportional to those terms' postings — not to the corpus.

**Quality / speed / baseline, same held-out data** (SYNTHETIC, printed by
`inverted_search_beats_linear_sweep_on_synthetic_corpus`, `--nocapture`;
corpus = 4,000 generated pages / 1,756 distinct terms / 307,287 postings;
20 reps × 3–4 queries; debug profile; this machine):

| query class | inverted index | linear sweep (baseline) | ratio |
|---|---|---|---|
| selective (real terms covering 0.2%–16% of pages) | 573.9 µs | 1.813 ms | **3.16× faster** |
| corpus-wide (real terms in 96–100% of pages) | 6.51 ms | 4.15 ms | 0.64× (SLOWER — crossover, not asserted) |

Honest reading: the inverted index wins asymptotically and on realistic query
selectivity; when a term appears in nearly every page, both implementations must
materialise a result row per page and the postings walk's per-hit accumulation
is a ~1.6× constant-factor loss. The test asserts only the selective arm.

`inverted_search_matches_linear_sweep_on_synthetic_corpus` pins equality with
`search_linear` (untruncated multisets of `(url, score bits, matches)`, plus
top-1 agreement and truncation-invariance). The one documented behaviour
difference: pages with EQUAL scores now come out in insertion order instead of
hash-iteration order — scores are identical.

## Verification (exact commands, this worktree, cargo shim only)

```
/var/tmp/consolidation-bin/cargo test --lib warc          # 40 passed, 0 failed
/var/tmp/consolidation-bin/cargo test --lib crawl_index   # 12 passed, 0 failed
/var/tmp/consolidation-bin/cargo test --bin webfold-mcp   # 15 passed, 0 failed (5 new)
/var/tmp/consolidation-bin/cargo test --lib               # 429 passed, 0 failed
/var/tmp/consolidation-bin/cargo build --bin webfold-mcp  # ok
/var/tmp/consolidation-bin/cargo build --bin webfold      # ok
cargo clippy --lib --bin webfold-mcp -- -D warnings       # clean except one PRE-EXISTING lint (below)
rustfmt --edition 2021 --check <every file I touched>     # clean
```

**Pre-existing, not introduced here:** (a) `cargo clippy --all-targets` cannot
run at all in this worktree — `tests/inline_structure_review.rs`,
`tests/empty_cms_review.rs` etc. `include_str!` benchmark fixtures that
`tools/webfold/check.sh` materialises via `review_bundle.py` and that are absent
from a plain checkout; (b) `src/bin/webfold_mcp.rs:752` has a pre-existing
`clippy::map_unwrap_or` (present at HEAD, untouched); (c) `webfold_mcp.rs` is over
its `exempt.txt` 2850-line ceiling at HEAD (3319) — my code lives in the new
`src/bin/webfold_mcp_capture.rs` (495 lines) and the binary is now 3,340.

## Negative mutation controls (all executed; RED on mutant, GREEN on clean)

| mutant | gate that went red |
|---|---|
| request record not written | `warc` suite (5 tests) |
| `WARC-Payload-Digest` verification short-circuited to OK | `corrupted_digest_is_detected` |
| CDX offset hardcoded to `0` again | `cdx_and_index_agree_on_the_true_record_offset`, `plain_warc_files_...` |
| gzip framing reverted to one stream | `warc` suite (5 tests) |
| `retract_slot` skipped on re-insert | `reinserting_a_page_replaces_its_postings` |
| `search` delegating to `search_linear` | `inverted_search_beats_linear_sweep_on_synthetic_corpus` |
| MCP archive-segment guard removed | `capture_refuses_path_traversal_in_the_collection_name` |

One attempted mutant did NOT turn anything red and is reported as such: making
`archive_file_path` honour an absolute filename. It is unreachable because the
filename is always digest-derived, so that branch is dead by construction rather
than unguarded; the guard that matters (caller-supplied `collection`) is the one
covered by the red mutant above.

## Not done

* No workspace-wide gate (`tools/webfold/check.sh`) run — it is workspace-wide by
  construction and the task forbade it; the missing-fixture problem in (a) above
  would block it in a plain checkout anyway.
* `mcp::serve` is still uncalled (item 5 is a table, not a port, as instructed);
  nothing in `src/mcp.rs` was deleted or modified.
* No live-network MCP capture test (fixture fetch only, as instructed).
* Gzip framing change means a whole-file decoder must use `MultiGzDecoder`; the
  repo's own readers/tests were updated accordingly, but any EXTERNAL consumer
  that decoded `webfold`-written `.warc.gz` with a single-member decoder would
  need the same one-line change.
