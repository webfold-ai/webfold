# webfold CLI — copy-pasteable dev workflows

Every command below is real: it was run against the binary built from this branch, against the
fixtures checked into `fixtures/cli-examples/` (or, where noted, a live network target). Output is
captured verbatim, trimmed only where marked `...`. For the full subcommand list, run
`webfold --help` — that USAGE string (in `src/main.rs`) is the single source of truth this doc
doesn't duplicate; each entry below is one worked example, not a reference.

Run from the crate root. `$BIN` = `target/debug/webfold` (or `.../release/webfold`) after
`cargo build --bin webfold`.

## 1. Scrape a URL → clean markdown, JSON on stdout

Network required. Run against `https://example.com` (a stable, minimal, well-known fixture).

```
$ webfold scrape https://example.com --json | jq '{bytes_markdown, blocks_content}'
```
```json
{
  "bytes_markdown": 209,
  "blocks_content": 2
}
```
All progress output (`[scrape] N bytes HTML → ...`) goes to stderr — `--json` puts exactly one
JSON object on stdout, so this pipes straight into `jq` with nothing to filter out.

## 2. Scrape a local file (no network)

```
$ webfold scrape fixtures/cli-examples/article.html --json | jq -c '{bytes_markdown, blocks_content}'
```
```json
{"bytes_markdown":358,"blocks_content":3}
```
Covered by `tests/cli_ergonomics.rs::scrape_file_json_is_single_line_on_stdout`.

## 3. Convert raw HTML to markdown, no fetch (`md`)

```
$ webfold md fixtures/cli-examples/article.html
```
```
[scrape] 618 bytes HTML → 3 blocks (3 content) → 358 bytes md · 0.6ms
# The Streaming Law

Webfold reads a page's chrome — its navigation, header, and footer — exactly once per site, not
once per page. That single O(1) read is the streaming law: per-page extraction cost collapses to
the content delta.

Crawling a hundred pages of the same template pays the chrome cost a single time, then a hundred
marginal content reads.
```
Covered by `tests/cli_ergonomics.rs::md_reads_file_without_network`.

## 4. Crawl a directory of HTML files (chrome fold)

`fixtures/cli-examples/site/` is a 2-page fixture (`index.html`, `about.html`) sharing an identical
`<nav>`/`<footer>`.

```
$ WEBFOLD_EMIT=1 webfold crawl fixtures/cli-examples/site
```
```
── crawl: 2 pages ──
  parse (each page once): 0.7ms
  content GET (drop chrome): 0.2ms
  blocks: 4 total · 4 content kept · 0 chrome dropped
  CHROME FOLD: 0.0% of blocks are the shared template — read ONCE (certified over 2 pages), not 2 times
  → per-page marginal extraction = the content delta (2 content blocks/page avg), the chrome paid O(1)
  output: 338 bytes clean markdown (WEBFOLD_EMIT=1 to print)
```
Real, unedited output — worth being honest about what it shows: `to_blocks` already drops `<nav>`
and `<footer>` as boilerplate before the template-fold pass ever runs, so this particular 2-page
fixture has nothing left for the fold to catch (`blocks: 4 total` is exactly the 2 content
paragraphs × 2 pages — the nav/footer never became blocks at all). The chrome-fold percentage is a
real, measured number on a real corpus; it's 0% here because this fixture's repeated boilerplate
is exactly the kind webfold already filters at extraction time, not because the fold logic is
broken. See `webfold-bench`'s competitive lane for a corpus where the shared chrome is itself
block-shaped (sidebars, bylines, related-post rails) and the fold has something to measure.
Covered by `tests/cli_ergonomics.rs::crawl_directory_runs_against_local_fixture`.

## 5. Index search — seeded crawl, then rank (`index search`)

Network required (`CrawlIndex::crawl` fetches over the wire; there is no directory-corpus mode for
`index search` today — see `bench/dev-search-bench/` for an offline substitute built for exactly
this gap).

```
$ webfold index search https://example.com "domain" --max 3 --depth 1 --top 3
```
```json
{"seed":"https://example.com","query":"domain","pages":1,"results":[
{"url":"https://example.com","title":"Example Domain","score":0.3001016285004131,"matches":1}]}
```

## 6. Index map — sitemap-first, crawl-fallback URL discovery (`index map`)

Network required.

```
$ webfold index map https://example.com --max 3
```
```json
{"seed":"https://example.com","urls":[
"https://example.com"]}
```
`example.com` has no `/sitemap.xml`, so this exercises the crawl-fallback layer (see
`CrawlIndex::map`'s doc comment in `src/crawl_index.rs` for the sitemap-first/crawl-fallback
layering, and `bench/dev-search-bench/` for an offline run against a fixture site that does carry
a sitemap).

## 7. PDF → markdown

`fixtures/cli-examples/doc.pdf` is a real PDF (rendered from `article.html` via `weasyprint`, not
hand-crafted bytes).

```
$ webfold pdf fixtures/cli-examples/doc.pdf
```
```
<!-- page 1 -->
Home
 Â·
About

# The Streaming Law

Webfold reads a page's chrome â€” its navigation, header, and footer â€” exactly
once per site, not once per page. That single O(1) read is the streaming law: per-
page extraction cost collapses to the content delta.

Crawling a hundred pages of the same template pays the chrome cost a single
time, then a hundred marginal content reads.

Â© webfold docs
```
This is the real CLI output. Webfold expands the fixture's compressed object stream before calling
the pinned parser, so the title and body are available. Non-ASCII glyphs are still misdecoded: the
middle dot appears as `Â·`, the em dash as `â€”`, and the copyright sign as `Â©`. The adapter only
expands bounded direct `/ObjStm` objects; it does not implement general xref-stream resolution.
The CLI regression checks both `pdf` and `convert` for the title and body text in
`tests/cli_ergonomics.rs::pdf_extracts_text_from_real_pdf_fixture`.

## 7a. WebMCP declarative tools (`webmcp`)

A `<form toolname="…" tooldescription="…">` is a WebMCP declarative tool. `webmcp` lists the
page's tools with input schemas generated from the form controls; `--tool` and `--input` validate
a call and print the control updates and, for a `GET` form, the URL a browser would submit to,
untouched controls included at their defaults. Nothing is submitted.

```
$ webfold webmcp fixtures/cli-examples/webmcp.html
```
```json
{"tools":[{"description":"Search the catalogue","inputSchema":{"properties":{"q":{"description":"Search term","type":"string"},"sort":{"anyOf":[{"const":"price","title":"Price","type":"string"},{"const":"new","title":"Newest","type":"string"}],"enum":["price","new"],"type":"string"}},"required":["q"],"type":"object"},"name":"search_products"}]}
```
```
$ webfold webmcp fixtures/cli-examples/webmcp.html --tool search_products --input '{"q":"red kettle"}'
```
```json
{"action":"/search","fills":[{"control":"q","value":"red kettle"}],"method":"GET","submission_url":"/search?q=red+kettle&sort=price","tool":"search_products"}
```
An input that names an unknown parameter, picks a value the form does not offer, or leaves out a
required one exits 1 with the reason on stderr. The same two operations are the `webmcp_tools`
and `webmcp_plan` tools of `webfold-mcp`, which fetch the URL first. Covered by
`tests/cli_ergonomics.rs::webmcp_lists_and_plans_declarative_form_tools`.

## 8. Sink to JSONL / Parquet

```
$ echo '{"source":"s1","record":{"a":1},"extracted_at":"2026-01-01T00:00:00Z"}' \
    | webfold sink jsonl --out /tmp/out.jsonl
```
```
[sink jsonl] wrote 1 record(s)
```
```
$ cat /tmp/out.jsonl
{"source":"s1","record":{"a":1},"extracted_at":"2026-01-01T00:00:00Z"}
```
Same input piped at `sink parquet --out /tmp/out.parquet` instead:
```
[sink parquet] wrote 1 record(s)
$ file /tmp/out.parquet
/tmp/out.parquet: Apache Parquet
```
Covered by `tests/sink_cli.rs` (jsonl) and `tests/cli_ergonomics.rs::sink_parquet_writes_real_parquet_file`.

## 9. OSINT — IP, phone number, username

One face over four identifiers. Not a menu: flags and exit codes, so a script can
drive it. `INCONCLUSIVE` and a `null` are load-bearing — read the two "reading the
output" notes before quoting a result.

```bash
# Where does this host appear to be? (address, then geolocation)
$ webfold osint self
  this host's public address:

  IP target         103.205.29.47
  Country           Australia
  City              Hobart
  Coordinates       -42.8793623, 147.3294066
  ISP               ...
  note: IP geolocation is the location an address's network announces from, not the
        location of a device or a person; a VPN, a mobile network and any residential
        proxy move it

# A specific address. Private and reserved ranges are refused by name:
$ webfold osint ip 192.168.1.1; echo "exit=$?"
error [USAGE] 192.168.1.1 is not a public address (Ipv4PrivateRfc1918); it has no public geolocation
exit=2
```

```bash
# A phone number. `--region` is how a number with no +country code is read; the
# default is ID, matching upstream GhostTrack.
$ webfold osint phone "+62 812-3456-7890"
  Number            +6281234567890
  International     +62 81234567890
  National          081234567890
  RFC 3966          tel:+62-81234567890
  Region            Indonesia (ID)
  Possible          true
  Valid             true
  Type              This is a mobile number
  Carrier           (not implemented)
  Location          (not implemented)

$ webfold osint phone "+48123456789" --json | jq .valid
null
```

`valid` is three-state. `null` means the numbering plan on file cannot decide — a
Polish landline, whose fixed-line prefixes are not encoded — and is **not** "invalid".
Carrier and geocoder are `null` by design: they need HLR-grade prefix records that
libphonenumber carries and webfold does not. `webfold osint capabilities` states all
of this as data.

```bash
# Which platforms have this handle?
$ webfold osint username torvalds --sites github,gitlab,twitch,telegram
  username torvalds  ·  4 probed  ·  3 found  ·  0 not found  ·  1 inconclusive  ·  0 retired  ·  1437ms

  [        found] GitHub           200  https://www.github.com/torvalds
  [        found] GitLab           200  https://gitlab.com/torvalds
  [        found] Twitch           200  https://www.twitch.tv/torvalds
  [inconclusive] Telegram         200  https://www.telegram.me/torvalds
                   this platform answers 200 for any handle, so a plain request cannot say
                   whether the account exists; upstream's status test reports every
                   username as found here

  1 of 4 sites did not answer. That is not evidence the account is absent.
```

Four verdicts, not two. `INCONCLUSIVE` is the platform refusing to answer — blocked,
throttled, down, or an app shell — and is never evidence the account is absent.
`--sites all` adds the retired platforms (StumbleUpon, Periscope, and a parked
Ello), which answer `RETIRED` rather than a finding. `osint sites` prints the table
with, for each row, how much of a response counts as evidence.

A sweep that learns nothing exits 1, so a script cannot mistake "everything blocked"
for "no such account":

```bash
$ webfold osint username someuser --sites linkedin,weheartit >/dev/null; echo "exit=$?"
exit=1
```

(LinkedIn answers 999 and We Heart It answers a Cloudflare 403 to a non-browser
client, so that sweep learned nothing. GitLab, for contrast, genuinely resolves
`someuser` to a real account and is reported as a finding.)

### Auditing the table itself

The site table's evidence rules were set from a measurement, so they can go stale —
a platform changes whether it serves a 200 for a profile that is not there. That
measurement is the point, so it is re-runnable and reports drift:

```bash
$ webfold osint calibrate
handle=torvalds control=zq8w3notarealuser9x7 threshold=4

site         recorded            measured                handle      control
github       Status              STATUS                  200/133     404/12
instagram    StatusAndIdentity   STATUS-AND-IDENTITY     200/124     200/1
telegram     NonDiscriminating   NON-DISCRIMINATING      200/18      200/14
…
2 site(s) are now conservative rather than wrong — every finding this face reports
is still real, but it may be leaving evidence unused:
  - tiktok: recorded NonDiscriminating, measured StatusAndIdentity
  - snapchat: recorded StatusAndIdentity, measured Status
```

Only the *unsafe* direction exits 1: a row claiming more evidence than the platform
gives, which turns absences into findings. A row that has become conservative still
reports every finding correctly, so it is reported and exits 0 — failing on it would
just teach a scheduled run to be ignored.

The sweep reuses the probe, the agent and the occurrence counter from `osint
username`, rather than re-implementing them: an audit that measures a different
client than the tool under audit is how an audit starts disagreeing with the thing
it audits.

Covered by `tests/osint_faces.rs` (38 hermetic tests: parsing, the tri-state, the
numbering table's invariants, handle validation, the classifier, and the calibration
rule against the recorded sweep).

## 10. MCP server mode

MCP is a separate binary (`webfold-mcp`, `src/bin/webfold_mcp.rs`), not a subcommand of `webfold` —
it speaks JSON-RPC 2.0 over stdio.

```
$ echo '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}' | webfold-mcp
```
```json
{"id":1,"jsonrpc":"2.0","result":{"capabilities":{"tools":{}},"protocolVersion":"2025-03-26","serverInfo":{"name":"webfold-mcp","version":"0.1.0"}}}
```
Covered by `tests/cli_ergonomics.rs::mcp_server_answers_initialize_over_stdio`.

## Diagnostics: `webfold doctor`

Not a workflow, but the thing to run before filing a bug — no runtime I/O, build-time facts only.

```
$ webfold doctor
```
```
webfold v0.1.0 (debug)
  git HEAD:                af8295ee4246b157b5f08da168b864a984b4ccd4
  hashtrinity:             2c36b995c82c073c71df7c28b14c62665d62cbf0
  superdocuments:          38ff1bedb05e5abc512f3aa63048ddde90b26799
  transport:               7d18e36924acc18922b51b41f9739c04a63547b6 (unpinned in Cargo.toml — tracks default branch)
  calamine (apeiron fork): 0f6ca0e5f8bddc67b701fad5cf5aa15088c84f1e (unpinned in Cargo.toml — tracks default branch)
  SourceId check:          OK — 1 hashtrinity SourceId in the resolved dependency graph
```
Covered by `tests/cli_ergonomics.rs::doctor_reports_build_identity_and_exits_0` and `::doctor_json_is_valid_and_carries_the_same_facts`.
