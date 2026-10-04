# Independent extraction dataset and research tasks

The first dataset release targets 1,200 independently annotated pages from at
least 120 registrable domains. These are collection targets. No pages have been
collected under this protocol. The 54 public development fixtures remain a
separate regression set.

## Dataset collection and annotation

This role owns source selection, capture receipts, annotation instructions,
annotation coordination and the dataset description for the paper. Start with
60 pages from 12 domains. Review that pilot before collecting the remaining
1,140 pages. Pilot pages become development data once reviewed.

Collect 200 pages in each stratum: articles, documentation, products, forums,
tables and hydrated applications. Assign one primary stratum per page. Record
other features separately. Include at least three language tags and two writing
systems across the release, short and long pages, malformed markup, figures,
code and relative links. Document selection failures and unavailable pages.
Do not replace a failure with an easier page without recording the replacement.

Allocate 300 pages to development and 900 to the sealed test set. Each stratum
has 50 development pages and 150 test pages. A registrable domain belongs to
one split. Mirror domains and pages from the same publisher/template family
share a `group` and belong to the same split too. Limit each domain to ten
pages. The checker derives domains using the pinned public-suffix list at
`a179a48c465e818cfd8d626691cb317985da87fb`, including wildcard, exception
and internationalised rules. Review this pin before changing it.

Select sources before viewing converter outputs. Capture a fixed HTML input,
its URL, final URL, UTC time, HTTP status, language tag, byte count and SHA-256.
Record the permission basis and its source URL. Keep redistribution status
explicit. A repository licence does not establish rights for every embedded
page. Sources without a redistribution basis can support a private experiment,
but cannot enter the public release gate.

Static captures and rendered-DOM captures form separate tracks. For rendered
pages retain browser version, readiness rule and capture timing. Both converters
receive the same frozen UTF-8 bytes and base URL. Live Firecrawl service tests
need a separate acquisition protocol, version record and resource budget.
Do not combine those timings with Rust html-extractor conversion timings.

Two annotators independently label each page without seeing converter outputs.
Use anonymous role IDs in public receipts. Each annotation JSON includes its
`role_id`, `page_id` and ordered `blocks`. Retain both annotation hashes,
agreement measures and an adjudicated gold JSON file. The manifest records
`ordered-block-exact-fraction`: equal blocks at the same position, divided by
the larger block count. The checker recomputes this score from both annotations
and compares it within 10⁻¹². Agreed gold must match both annotation lists.
A score below one requires adjudication by a third role. Record whether the gold was agreed or adjudicated. The sealed
labels stay outside the development checkout until the evaluation freeze.
A field stating that a page is sealed is a receipt, not an access control.

Gold contains ordered blocks with `kind` and `text`. Kinds are `heading`,
`paragraph`, `list`, `table`, `code`, `link` and `caption`. Headings record level;
links record resolved targets; code records language and literal text; tables
record rectangular cell rows; lists record ordered/unordered status and items.
Do not derive gold from either competitor. Content selection follows a written
page-purpose policy: retain the information requested by that page, including
useful captions; label navigation, repeated chrome and adverts separately.

Hand back the manifest, captured inputs, both annotations, adjudicated gold,
selection/failure log, domain grouping rationale and a methods paragraph.
Run the manifest gate during collection:

```sh
python3 tools/webfold/check_dataset.py benchmarks/dataset/manifest.json
```

For a completed public release, run the same command with `--release`. The
checker verifies receipts, hashes, annotation provenance fields and split
separation. It does not judge whether labels match the page. Independent
annotation review and source-permission review remain separate acceptance
conditions. Permission fields record decisions; the checker cannot establish
rights from a URL or licence string.

## Evaluation and artifact engineering

This role owns a runner that retains complete outputs and compares them with
sealed gold. Freeze tool revisions, options, input hashes, readiness policy
and metrics before opening the test labels. Keep excluded/failing cases in the
denominator and report refusal separately. Use the same snapshots for every arm.

Report token precision, recall and F1 with a declared tokenizer. Report ordered
block agreement, heading levels, link targets, table cells and code preservation
separately. Define the Markdown parser and normalisation policy before scoring.
Blank output scores zero recall. Excess text lowers precision. Report page and
domain averages, per-stratum distributions and paired intervals from a domain
bootstrap. Timing uses five independent paired runs, randomised arm order and
recorded CPU affinity. Quality failures remain visible in latency tables.

The oracle must reject reordered sections, duplicated paragraphs, wrong links,
missing headings, changed code, damaged tables and appended junk. Removing
these checks must turn their focused gate red. Hand back raw outputs, per-case
scores, timings, failure classifications and scripts that regenerate tables.
The current manifest checker supplies no structural scorer.

## Formal methods and manuscript

This role owns the scalar arithmetic arguments, a runtime correspondence plan,
proof controls and the paper's formal sections. Current frequency kernels have
commutativity, both identities, rollover and associativity under a no-overflow
precondition. Full modular associativity and the whole-map fold remain open.
The map proof must distinguish absent entries, per-page deduplication,
signature collisions and rollover. The parser model must derive transitions
from the runtime scanner before claiming containment for arbitrary inputs.

The manuscript role owns research questions, claim-to-artifact links, related
work, methods, tables and response to review. Keep implementation design,
proved model properties and measured results distinct. Every contributor
reviews the final methods and conclusions. Record contributions by role and
agree authorship from completed research work and review responsibility.

## Primary sources for dataset design

[CleanEval](https://sigwac.org.uk/cleaneval/lrec08-cleaneval.pdf) evaluates web-page
cleaning. The [Web Content Extraction Benchmark](https://github.com/chatnoir-eu/web-content-extraction-benchmark)
provides a combined format for eight existing datasets. The
[article extraction benchmark](https://github.com/scrapinghub/article-extraction-benchmark)
provides article-body labels and precision/recall evaluation. These can serve
as external comparison sets after pinning revisions and reviewing source rights.
They do not replace the new sealed set or provide Markdown structure labels.

The [Trafilatura system paper](https://aclanthology.org/2021.acl-demo.15/)
provides a published extraction baseline. Converter options and dataset overlap
must be checked before comparing results with it.
