# Item 782, slice S2: webfold-seo core-audit parity with everyinfra/seo-skills

Operately task: `orchestrate-active-pi-11-FJNEflstpE6xKp7tB2o4OR`. Source pinned at
`everyinfra/seo-skills` main `c8395223017149886d3af1f6855005745abe1882` (Apache-2.0), skill version
0.48.5. The coverage record (537 rows accounted, slice S1) sits in the webfold-website repository at commit
`2b59b64`; its slice-S2 line names the rows this record accounts for. Each row below says what the source
script does, what `crates/webfold-seo` had before this slice, what landed, and where the golden fixtures
are. "Golden" means a unit test shaped after a test of the source suite, with the same expectation.

The port is behavioral: no source text is copied. The methods and the test expectations are followed,
and each module's doc comment names its source script. `ATTRIBUTION.md` carries the row.

## The rows

| # | Source script (record row) | Ours before | Landed in this slice | Fixtures | Status |
|---|---|---|---|---|---|
| 32 | `news_sitemap_check.py` (32, gap) | Nothing: no news-sitemap check anywhere in the crate | `seo_rules/crawl/news_sitemap.rs`: the 48-hour window, the required trio, `<news:news>` coverage, publication-name consistency, `news:title` format, the direct-200 rule, article noindex, the 1,000-URL window, robots.txt discoverability. The collector (`seo_probe/sitemap.rs`, `sitemap/xml.rs`) reads the `news:news` fields, re-requests a news document without following redirects, records whether robots.txt declared it directly or through a declared index, and looks at `/news-sitemap.xml` and `/sitemap-news.xml` when nothing declared a news sitemap. 11 codes | `crawl/news_sitemap.rs` (one test per source test of `test_news_sitemap_check.py`), `seo_probe/sitemap.rs` (the collector's news facts), `sitemap/xml.rs` (the extension reader) | Landed |
| 25 | `redirect_chain.py` (25, direct) | Chain length at two hops, loops, a redirect into an error, meta refresh | Per-hop hygiene in `seo_rules/crawl/redirects.rs` over the traced chains: a permanent kind of move (http→https, www, trailing slash only) answered with 302/303/307, query parameters a hop drops (form-decoded comparison), an https→http downgrade. 3 codes; `seomator:redirect-type` now also maps to `REDIRECT_CHAIN_TEMPORARY` | `crawl/redirects.rs` (`chain_checks` tests: each defect, each silence, the cap) | Landed |
| 95 | `orphan_fix.py` (95, direct) | `LINK_ORPHAN_PAGE` named the URL | `seo_rules/links/orphan_fix.rs`: up to three same-directory candidates that link out, most inlinks first; the hub-page advice when the directory has none; the suggested anchor (title before the brand separator, else the humanised last segment, else the host, 60 characters). Appended to every `LINK_ORPHAN_PAGE`, sitemap and crawled. The source's bug card B28: a URL that redirects is not an orphan and gets no plan | `links/orphan_fix.rs`, `links/sitemap_orphans.rs` | Landed |
| 2 | `health_score.py` (2, direct for the arithmetic) | `seo_score.rs` category scoring only | `seo_report/health.rs`: the main score (share of pages without a critical, one decimal, band on the rounded score), warn and info subscores, refused pages out of the denominator, the six-pillar tree (every catalogue code placed by code, prefix or category; unmapped codes listed, never hidden), the composite, the impact ranking. In the MCP JSON as `health` | `seo_report/health.rs` (the source's `test_health_score.py` shapes: formula, bands, refused, unmapped, pillar deduction, impact, coverage note) | Landed |
| 19 | `envelope.py` (19, partial) | `mcp/site_audit.rs` findings and pages | The action plan over the health view in `health::action_plan`: failures to this week, warnings with an impact of 1.0 or more to this month, the rest ongoing; up to three quick wins. In the MCP JSON as `action_plan`. The persistence half is `seo_report/envelope.rs`: one file per finding category under `--persist-dir DIR` (`findings/<category>.md`, a table and a list with one machine-readback line, written category by category so an interrupted run keeps its completed categories), then `envelope.json`; `--resume` reads each category back from its file, rebuilds a file that is missing or has no readable marker, and never mixes in the file of a category the current run does not have | `health.rs` (`phases_follow_severity_and_impact`, `quick_wins_*`); `envelope.rs` (the source's `test_partial_persist_writes_category_files_content`, `test_resume_reads_back_from_disk_and_skips_rebuild`, `test_resume_rebuilds_missing_and_ignores_stale`) | Landed |
| 9 | `fix_plan.py` (9, partial) | Per-code remediations in the catalogue | `health::fix_estimate` (the site score before and after fixing every scored bucket, capped at 100; none when nothing scored was found; the estimate reads the bucket a finding counts toward, with the audit's own bucket scores, `SiteReport::bucket_scores`). In the MCP JSON as `fix_estimate`. The generator is `seo_report/fix_plan.rs`: six categories as pure functions of the audit's facts (`fix_plan::View`) — robots (a full template when robots.txt is unreachable, an append block when a search or answer crawler is blocked; a blocked training crawler is a decision, not a fix), llms (a skeleton when llms.txt is missing or malformed, as `llms_structure_issues` judges it), schema (a WebSite and Organization snippet; FAQPage is not generated), meta (the home page's missing tags, existing values escaped), ai_discovery (optional, off by default) and content (a rewrite outline); dry-run previews in the MCP JSON as `fix_plan`, written under `--apply-fixes DIR` and nowhere else | `health.rs` (`estimate_is_none_without_a_scored_finding_and_capped_at_100`, `a_folded_category_is_estimated_on_its_bucket`); `fix_plan.rs` (the source's `test_fix_plan.py`: a good site generates nothing, a broken one the five default categories, the robots template and the append block, llms missing or malformed or valid, the schema snippet, the meta placeholders and escaping, thin against rich content, the bare file name rule, the preview, the isolated directory, the refused audit) | Landed |
| 6 | `trust_signals.py` (6, partial) | `EEAT_TRUST_SIGNALS_MISSING`: commerce markup without reviews | `seo_rules/geo/trust.rs`: the four-dimension score of a page that sells (testimonials 35, social proof 30, risk reversal 25, authority 10) from the visible text and `<blockquote>`s, in English and Chinese wording; below 50 is `EEAT_TRUST_SIGNALS_WEAK`, 50 to 74 `EEAT_TRUST_SIGNALS_PARTIAL`. The advice follows the source's rule B32: it never suggests writing "no credit card required", "cancel anytime" or a guarantee. A page the crawl reached through a redirect is judged by the address it landed on (`/offer` landing on `/about.html` is an about page); the bench's `redirect-drops-query` fixture exposed the first shape, which judged the requested path | `geo/trust.rs` (the source's `test_s2c_trust_signals.py`: the pay-for-success vocabulary in both languages, the advice wording) | Landed |
| 7 | `core_eeat.py` (7, partial) | Separate content checks (one H1, lists, numbers, citations) | `seo_rules/content/core_eeat.rs`: the mechanized CORE-EEAT subset on text pages of 250+ words: 20 items in eight groups, GEO and SEO pass rates and their mean, bands A to D, the three vetoes with the runbook's cap (one veto: at most 60, `CONTENT_EEAT_CAPPED`; two or more: no score, `CONTENT_EEAT_BLOCKED`). The score is an observation, `CONTENT_CORE_EEAT_SCORE`, never scored | `content/core_eeat.rs` (the source's `test_s3_core_eeat_cap.py`: the cap at 60, the block) | Landed |
| 24 | `hreflang_cluster.py` (24, direct) | Reciprocity, return links, redirect and noindex targets, multiple carriers; the language code was checked for shape only and `es-419`, `eng`, `en-UK` passed | `seo.rs::is_valid_hreflang` now judges what Google supports: an ISO 639-1 two-letter language (so `jp`, `cn`, `eng` fail), an optional script, an optional ISO 3166-1 region that is not a reserved code Google ignores (`en-UK`, `en-EU`, `de-UN`), no UN M.49 numeric region (`es-419`); the message names the fault and the fix (`jp` → `ja`). `i18n.rs` uses the same function | `seo.rs`, `links/i18n.rs` (the source's `test_hreflang_cluster.py` `LangCodeTests`) | Landed |
| 28 | `schema_lint.py` (28, direct) | `@id` absolute, dangling references, split entities, FAQ answer text, required fields | `seo_rules/schema/types.rs`: `ratingValue` outside `worstRating..bestRating` (1..5 when the bounds are not written), `SCHEMA_RATING_OUT_OF_RANGE`; template text left in the structured data (unfilled brackets, a standalone `TODO`, the reserved example domains), `SCHEMA_PLACEHOLDER_VALUE`. A relative `<loc>` was already refused at document level, stricter than the source's per-entry finding | `schema/tests.rs` (`rating_range_follows_the_written_bounds`, `placeholder_text_in_structured_data_is_reported`) | Landed |
| 1 | `site_audit.py` (1, direct) | Title and description length judged in **bytes** (`String::len()`), fixed bounds 30–60 and 120–160 | `seo.rs::market`: the length unit and bounds of the page's language as the source's `markets.json` records them: characters for the Latin markets (title 20–60, description 77–155; ru 55 and 80–160; de 65 and 75–150; vi 65), display columns for zh, ko and ja (a fullwidth character is 2), graphemes for th (combining marks uncounted). The byte count is gone: an umlaut or a han character is one character. The messages name the unit and the bounds. | `seo.rs` (the source's `test_s2a_site_audit_rules.py` B12/B13: the mixed Latin-CJK title, 31 han characters over the limit, zh and ko descriptions, every market's minimum below its limit) | Landed |
| 22 | `field_data.py` (22, partial) | `seo_probe/vitals` models the lab side from webfold's own render | `seo_field.rs`: the two sources' shapes and the official verdicts, the merge, the funnel CSV. The client is `seo_field/client.rs`: `collect` for one URL under one strategy (PSI's field and lab, then CrUX when a key is given, the field merged with PSI first), the CrUX skip without a key (a note, not a failure), the quota hint on 403 and 429, the 404 note, the input checks (http(s) only; a literal private, loopback, link-local, multicast, unspecified or documentation address, or `localhost`, is refused before any request), the pause between the URLs of a batch and not after the last, the exit-code matrix (0, 1 for a poor core metric in the field, 2 for an input error, 3 for no data from any source), the JSON and Markdown renders and the funnel CSV, all over a `Transport` the caller supplies. `cli/seo_field.rs` is `webfold-seo seo-field` (`--url`, `--urls`, `--strategy mobile|desktop|both`, `--crux-scope`, `--key`, `--crux-key`, `--delay`, `--timeout`, `--as-cwv-csv`, `--json`; keys from `PSI_API_KEY` and `CRUX_API_KEY`, CrUX falling back to the PSI key). `BackendTransport` is the engine's fetch layer, which issues GET requests only: PSI runs through it, and the CrUX record is a POST that layer cannot issue yet, which the run says in an error entry instead of pretending | `seo_field.rs`, `seo_field/client.rs` (the source's `test_field_data.py`: both sources merged, CrUX skipped without a key, the quota hint, the 404 note, the exit matrix, the batch pause, the JSON schema and both strategies, the Markdown labels, the input errors and the SSRF refusal, the transport over the fetch layer), `cli/seo_field.rs` (the help, the input errors, the exit codes, the file of URLs, the key fallback) | Landed (the CrUX POST waits on the engine's fetch layer gaining a method and a body) |
| 23 | `sitemap_audit.py` (23, direct) | The six buckets (`CRAWL_SITEMAP_NON_200`, `CRAWL_SITEMAP_REDIRECTING`, `CRAWL_NOINDEX_IN_SITEMAP`, `CRAWL_SITEMAP_NON_CANONICAL`, `CRAWL_SITEMAP_DISALLOWED`, `CRAWL_SITEMAP_DUPLICATES`), the three lastmod verdicts, the protocol limits, the sitemap hreflang annotations | The news half is row 32. Nothing else to port | the existing `crawl/tests.rs` and `crawl/probe_tests.rs` | Equivalent-ours |
| 18 | `ai_views.py` (18, direct) | The Markdown twin checks (`GEO_MARKDOWN_*`) and the agentic audits under `lighthouse/audits/agentic` | The check half exists. The generator half (a semantic HTML view and a Markdown view per page, token estimates, a section diff) writes artefacts a person then deploys; it is a product surface, not a check, and is not ported here | the existing geo tests | Equivalent-ours for the checks; the generator remains a product decision |
| 30 | `launch_check.py` (30, partial) | The auto-checkable items page by page (`lighthouse/audits/seo/*`, `seo_rules/crawl/*`) | `seo_report/launch.rs`: the pre-launch checklist runner over the audit's findings. The 25 items of `data/launch-checklist.json` in its order: 18 automatic items, each answered from the codes the audit emits, and 7 manual items listed with the owner and weight the checklist names. The two axes are kept apart as the source keeps them: the checklist's weight (block, warn, info) and the audit's verdict (pass, fail, warn, info, not applicable). A sitemap robots.txt does not declare and an hreflang set without x-default fall short without failing (the source rates both `warn`); an information item carries what the audit noticed and never fails; hreflang is not applicable on a site with no alternates (the source's `skip`). Only a failed blocking item is open at launch (`blocking_open`). In the MCP JSON as `launch_check`. One divergence: the source's `ai_crawlers` item asks a person to confirm when robots.txt names no AI crawler at all, which the audit has no finding for, so ours reads `info` when a crawler is disallowed and `pass` otherwise | `seo_report/launch.rs` (the checklist contract: 25 items, the weights' counts, every code a catalogue code, each verdict shape, the blockers) | Landed |

Four source judgments are recorded as divergences, not gaps: a missing description or H1 is `fail` in
ours (the source rates both `warn`, citing Google's documentation); the source's `--pub-name`
comparison for the news publication name has no audit input (the expected name is not known to the
audit), so only the name's internal consistency is judged; the launch checklist's `ai_crawlers` item
reads `info` when a crawler is disallowed and `pass` otherwise, where the source asks a person to
confirm when no AI crawler is named at all (the audit has no finding for an unmentioned crawler); and
the trust-signal score counts a quotation inside a blockquote once, where the source counts the
blockquote and then the same words again as a quoted span.

## The bench

`bench/seo-audit-bench` grows six site-scope defects for the new checks (its README lists them) and
runs the four tools over 29 sites. The report of this slice's wave is
`bench/seo-audit-bench/results/2026-12-26-s2/report.md`; the numbers are quoted in the pull request.

### The is-agent-ready trace (second review)

The first wave read is-agent-ready at 0.0 on every accuracy row. Traced through the five layers, from
its raw output to the ground truth:

- **Raw output and invocation.** One adapter run makes two invocations of the binary (`audit <url>
  --json`, then `--seo --aeo --geo`); on every fixture it audits one page (the start page) plus the
  origin's discovery paths, and never crawls. In all three runs of the wave its error and warning
  findings fall on exactly five sites and nowhere else: `site-robots-missing` (
  `isagentready:robots-txt-missing`), `site-sitemap-missing` (`isagentready:sitemap-missing`),
  `site-llms-txt-missing` (`isagentready:llms-txt-absent`), `site-robots-disallow-all` (
  `isagentready:seo-googlebot-blocked`, and the answer bots blocked) and `site-answer-bots-blocked`
  (`isagentready:aeo-searchbot-blocked`). The clean site gets information findings only.
- **Mapping.** `defects.json` carried no `isagentready:` id, so `mapping.mapped_keys` was empty for
  every planted pair; and `catalogue_from_raw` returned nothing for the tool, so nothing could be
  claimed. The zero was the bench's, not the tool's.
- **Scoring and ground truth.** Those five sites carry exactly the five site-scope planted pairs the
  tool's own checks correspond to. The fix names them: the five defects carry the `isagentready:` id
  each proven check emits, the tool's catalogue is the set of rules the adapter evaluated on the
  run's two documents (`tools/isagentready.py::evaluated_rules`, mirroring the parsers field by
  field; a test keeps them in step), and the ids are registered per family in `docs/seo/incumbents`.
  Nothing else is claimed: no other is-agent-ready rule fired on any fixture, so `html-varies`,
  `robots-blocks-ai-crawlers`, the well-known files and every `/d/` page defect stay unclaimed for it.
- **Controls.** Positive: each of the five shapes fires exactly its one rule and detects its defect
  (`ReviewScoringTests.test_isagent_ready_claims_and_detects_exactly_its_five_proven_checks`). Clean:
  the same tool on a clean origin reports no error or warning and detects none of the five.
- **Applicable recall, and what is undefined.** `recall_claimed` is over the claimed pairs and is
  the tool's applicable recall; `recall_all` stays over every planted pair, most of which it cannot
  reach. Its clean-page rates cover the start page it reported on and the report counts its other
  clean pages as not visited; its fixture pages per second is undefined; its precision on the `/d/`
  pages is not applicable. The report's Limits say each of these.

### Scoring corrections (second review)

- A finding that detects the site's own planted site-scope defect and lands on the root is the
  detection, not also a clean-page false positive (the earlier reports counted it twice).
- A run whose tool audited fewer pages than the site has clean pages (a non-crawling tool; a crawl
  that stops at robots.txt) is scored over the clean pages the tool reported on; the rest are counted
  as not visited.
- Fixture pages per second is given only for a full crawl of the fixture; audited pages per second,
  the tool's own page count over wall time, is given for every tool.
- Requests are counted on every server of a (tool, site) pair, the plain-http companion included.
- The four news classes carry no incumbent id: the generic rules first named for them fired on none
  of their fixtures, so they are unclaimed for the incumbents (a miss in `recall_all` only). The two
  redirect classes keep the one SEOmator rule each that fired on their fixture in every run; a claimed
  class its rule never detects distorts `recall_claimed`, so the rule is the evidence.

### Source review dispositions (second review)

| Finding | Disposition |
|---|---|
| Read the news namespace declaration when identifying sitemaps | The parser keeps every namespace the root declares; a document declaring the Google News namespace is a news document whether or not its entries carry the extension, so `NEWS_SITEMAP_NOT_NEWS` reaches the case (the collector's classification is tested end to end) |
| Verify entity presence rather than combining conditional absence codes | The structured-data item reads the home page's JSON-LD `@type` values (`launch_check` takes them); the Organization absence code is emitted only on a site with about or contact pages, so its absence never again reads as presence |
| Include folded categories in the fix estimate | The report carries its bucket scores (`SiteReport::bucket_scores`, from `seo_score::site_buckets`, the same numbers the site score is made of); the estimate reads the bucket a finding counts toward |
| Escape the URL field in the CWV CSV | `csv_field` escapes a comma, a quote or a line break as a CSV writer does |
| Avoid counting blockquote testimonials twice | A quotation inside a blockquote is the blockquote's; the same text repeated is one testimonial (the source counts both again; recorded as a divergence) |
| Include HTTP companion traffic in request counts | `request_count` sums every server of the pair |

## The coverage matrix reconciled

`skills/seo-suite/data/capability-matrix.json` is the matrix (the record's 141 Tier-A rows, with the
port's target, lane and ours per row). The fifteen script rows of this slice (lane S2) now name
their landed module, the webfold command that reaches it and a `landed` record pointing at this
document and the pull request; the parity test (`tests/test_capability_matrix.py`, 16 tests) passes.
Across the three targets: every S2 row targets T2 (`crates/webfold-seo`), except `launch_check.py`,
which is T1-data + T2 and whose data file ships in the package (`data/launch-checklist.json`); no S2
row targets T3 (the audit-product repository), whose rows are lane S4. Two rows are equivalent-ours
(`sitemap_audit.py`; `ai_views.py`'s check half, its generator being a product decision).

## What remains, and whose

| Work | Where | Owner |
|---|---|---|
| The CrUX record is a POST: the engine's fetch layer (`webfold-core` `FetchOptions`) gains a method and a body, and the live backend issues it; `seo_field/client.rs` then posts through `BackendTransport` instead of naming the gap | `src/crates/webfold-core/src/fetch.rs`, the live fetcher; `crates/webfold-seo/src/seo_field/client.rs` | the engine crate's maintainers (one field pair and one request path), then this slice's lane |
| The AI-views generator (a semantic HTML view and a Markdown view per page, token estimates, a section diff): a product surface, not a check | product decision | the owner |
| Slice S3: the measurement and content waves (record rows 3, 13, 14, 15, 33 to 41, 42 to 49, 50 to 57, 59, 62 to 65, 68 to 76, 82 to 86, 88 to 94, 96 to 101, 103) | `crates/webfold-seo` | the S3 lane, seated by the coordinator |
| Slice S4: the audit-product modules (monitoring, notify, the citation panel, lifecycle, plan, loops, remediation, the content queue) | `webfold-ai/webfold-audit` | the audit-product repository's lane |
| Slice S5: the bench's defect classes for the S3 and S4 checks | `bench/seo-audit-bench` | the S5 lane |
| Slice S6: attribution in the audit-product repository (its NOTICE and THIRD-PARTY-LICENSES.md do not exist yet) | `webfold-ai/webfold-audit` | the S4 lane |
| Slice S7: the T1 governance (self-check, link check, the matrix parity test, the freshness check in CI, the intel check on our sources) | `skills/seo-suite`, CI | the S7 lane |
