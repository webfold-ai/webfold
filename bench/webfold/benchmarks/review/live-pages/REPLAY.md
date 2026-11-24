# Firecrawl URL corpus and live-page review

**2026-09-30 · local research evidence.** All 1,000 upstream rows have a retained
current acquisition outcome. Both real converters ran on 646 successful static
HTML responses. A separate 24-page browser review retains complete rendered
HTML before and after screenshots, both full converter outputs and differences.
There is no corpus accuracy score: these observations already contain useful
content failures in both converters.

Open [the comparison viewer](index.html) to inspect actual screenshots beside
complete outputs. [All acquisition outcomes](static/manifest.json),
[full static/rendered analysis](analysis-all/analysis.json),
[source visual review](visual-source-review.json),
[output visual review](visual-output-review.json) and
[additional counterexamples](harsh-review.json) retain the detailed evidence.

## Actual upstream dataset

The source is Firecrawl's [scrape-content-dataset-v1](https://huggingface.co/datasets/firecrawl/scrape-content-dataset-v1),
revision `aad2b002cd74147236ee6fb4fd7e2bcf28955c3c`. The retained
[CSV](upstream/1-0-0.csv) has SHA256
`47c0b99d51a325c618ef0e14e3f6eb15d420a1eaa196be3dc2e4d4e0b7926889`.
Its five columns are `id,url,truth_text,lie_text,error`. The
[pinned dataset card](https://huggingface.co/datasets/firecrawl/scrape-content-dataset-v1/blob/aad2b002cd74147236ee6fb4fd7e2bcf28955c3c/README.md)
dates the human-curated labels to 2025-10-21. It supplies selected core and
boilerplate snippets, without frozen HTML, screenshots or per-row categories.
Firecrawl's [published benchmark page](https://www.firecrawl.dev/benchmarks)
describes a 1,000-URL comparison. This experiment does not reproduce its hosted
service run or published accuracy measures.

The [upstream audit](upstream-review.json) verifies 1,000 rows, 150 blank core
fields, 163 blank boilerplate fields and 133 historical error rows. There are
847 rows with nonempty core text and no historical error, and 822 also have
boilerplate text. Historical labels are retained verbatim and never treated as
complete current-page gold. ID683 has a 3,438-character passage labelled both
core and boilerplate. Changed prices, listings and additional current article
paragraphs are reference drift, rather than automatic converter failures.

## Current acquisition and comparison

Evidence grade **tested**: the capture and integrity verification commands
returned exit 0; manifest hashes, all selected IDs, converter exits and complete
paired differences were checked. These are execution/integrity results, not
extraction-quality results.

| Static HTTP outcome | Rows |
|---|---:|
| Successful HTML, both converter invocations completed | 646 |
| HTTP error | 237 |
| Fetch error | 65 |
| Timeout | 25 |
| Unsupported static track | 22 |
| Policy refusal | 4 |
| Body size limit | 1 |
| **Retained denominator** | **1,000** |

The runner uses credential-free HTTP, no environment proxies, up to eight
workers, a 30-second acquisition deadline, an 8 MiB body bound, five redirects
and no retry. Every resolved address must be public; the connection is pinned
to a validated address with hostname-checked TLS. Compressed responses and
non-HTML documents are outside this static lane. Three malformed/whitespace
URLs and a nonpublic resolved address account for the four policy refusals.
Some successful HTML responses can still be challenges, login screens or
content-free shells. The counts do not measure either product's acquisition
coverage: both converter arms receive the same response from this harness.

An external termination interrupted the first process after 626 recorded
outcomes. A declared continuation completed the remaining 374. The original
worker, converter binary and options stayed frozen; hashes verify every
previously completed case, and 27 partial files were archived before pending
rows were attempted again. No failed row was replaced or removed.

Of the 646 successful pairs, 54 outputs are byte-identical and 592 differ in
content or structure. Webfold returns successful empty output on 58; the Rust
comparator on 56; 49 pairs are empty on both sides. Empty output is unscored,
and does not establish that a page lacks useful content. Token-set overlap and
byte length only rank disagreements for inspection. They ignore order,
structure, visibility and semantic importance, and are not precision, recall
or accuracy.

The shared immutable adapter SHA256 is
`d71d0977ccd49ca962b9f4a4937a36166b397f5c2c556bc4274aac039af19501`.
It contains Webfold's final 54-fixture review build and Firecrawl's Rust
`html-extractor` at `0a2b7432a20e356c2254f17e1b0acb2e79d88917`.
Its [source/build identity](static/converter-identity.json) connects to the
preceding frozen-source review. This is a local conversion comparison;
Firecrawl's hosted acquisition, browser orchestration and full API were not run.

## Screenshots and adversarial findings

The [original 20-page selection](visual-selection.json) was fixed using URLs
and historical source labels before current converter outputs were inspected.
It is a manually chosen exploratory sample, with no population confidence
interval or sealed-test status. Four [additional cases](harsh-selection.json)
were selected after inspecting the first 626 recorded static outcomes. They
remain a separate post-hoc group. All 24 retain both before/after HTML inputs;
all 48 snapshots were run through both converters (96 archived invocations).

Evidence grade **anchor** applies to AI judgements about useful content, chrome
and visibility. **Tested** applies to the actual invocations, saved bytes and
explicit source/output presence checks. These judgements are counterexamples
and repair evidence, without human-gold or formal-parser-proof status.

| Case | Source-grounded observation | Actual disagreement / residual |
|---|---|---|
| 158, services page | Three visible service headings and descriptions | Webfold returns zero bytes. The comparator extracts cookie-settings prose and omits all three services. Both fail. |
| 511, AI solutions | Visible business content and workflow sections | Webfold returns zero bytes; comparator retains 12,242 bytes including the checked core headings. Hidden/collapsed content still needs a precision policy. |
| 279, public information | Three useful resource links in a layout table | Webfold retains all three; comparator returns zero bytes. Webfold flattens nested layout into a coarse table. |
| 208, research profile | Current profile text is visible | Webfold is empty on the earlier static response but emits 2,293 bytes from rendered DOM. Acquisition tracks cannot be substituted for one another. |
| 5, SQL tutorial | Ordered inline SQL, examples and a seven-column data table | Webfold preserves SQL word order but emits 43,747 bytes with extensive menus/footer. Comparator emits 3,029 bytes and reorders highlighted SQL and inline prose. |
| 28, OAuth guide | Highlighted identifiers occur in saved DOM/code | Both omit critical call/provider identifiers. Webfold changes code line spacing/indentation; comparator flattens code and changes literal spacing. |
| 21, conversion page | Main current value and two conversion tables | Comparator's 398-byte output contains a community paragraph and omits main data. Webfold retains main data plus substantial unrelated conversion links. Source values change live. |
| 64, forum thread | Six posts are present | Comparator retains only the first post. Webfold retains six plus suggested-topic chrome; some reply-count cells are blank despite source numbers. |
| 65, annual data table | One visible 13-column table with 31 data rows | Both retain the annual table; Webfold adds substantial chrome. Twelve hidden monthly tables are not required visible content. |
| 79, news article | Title, available article paragraph, source HTML base | Webfold retains title/body plus extensive chrome; comparator omits title. Webfold ignores the source base when resolving a relative login link. |
| 6, school landing page | Five department links are the main page content | Webfold retains them; comparator returns footer/contact content while omitting the heading and department links. |

Five original cases are acquisition outcomes: login (11), denial (23), browser
challenge (37,70), and expired job (40). Two article pages expose partial
protected content, and ID96 displays staging filler. None is silently counted
as successful extraction of the historical requested content.

The browser's returned strings initially clipped large DOM documents. Earlier
`visual`, `visual-v2` and `visual-v3` attempts remain diagnostic artifacts only.
The final `visual-v4` and `visual-harsh` captures serialize each DOM atomically,
return it in 40,000-character chunks, verify reconstructed length and a full
noncryptographic checksum, and bind saved artifacts with SHA256. The
[capture audit](capture-audit.json) records those controls and actual JPEG sizes.
Browser-returned screenshot framing does not always match requested viewport
metadata. Seventeen of the original 20 and three of the additional four have
changing DOM around screenshots: exact screenshot-to-snapshot alignment remains
uncertain. Completeness establishes retained input bytes, not pixel visibility
or page readiness. Captures involve no login, challenge solving or UI expansion.

## Repair and evaluation priorities

1. Reduce the empty-output services/AI-solutions counterexamples on the actual
   scanner path. Introduce explicit structural containment/state contracts and
   detect meaningful source content disappearing without an extraction error.
2. Preserve code lexemes, indentation, whitespace and inline child order through
   a typed code-block representation. Mutation controls must fail on missing
   identifiers, token reordering and changed literals, rather than prose alone.
3. Resolve links against the document's declared HTML base and retain valid
   canonical targets; test absolute/relative/base/parent-path cases separately.
4. Define useful navigation by page purpose, with visibility and table-cell
   contracts. Main content on landing pages can be links; boilerplate removal
   must not discard them or numeric cells.
5. Extend source-first ordered-block annotations and independent adjudication.
   The current inspected corpus is development evidence. The separately planned
   1,200-page independent release still has zero collected under that protocol.

The constructive Lean results apply to the declared finite kernels/models.
These real-page failures prohibit interpreting zero axioms in those results as
proof of whole-parser correctness, web-content accuracy or acquisition coverage.
No performance improvement is claimed in this review.

## Re-running the comparison from the retained bytes

The 646 paired arms are **re-earnable offline**, not only replayable as numbers. The
immutable adapter is retained in the capture as `static/adapter.bin`, SHA256
`d71d0977ccd49ca962b9f4a4937a36166b397f5c2c556bc4274aac039af19501`, 4,389,656
bytes, and `corpus/final/adapter.bin.gz` (SHA256 `2f65cd98…`) decompresses to
exactly those bytes. Both capture manifests record that digest, and
`capture.py --verify benchmarks/review/corpus/final/manifest.json` reports
`adapter_binary: archive-verified`.

```bash
python3 tools/corpus_review/analyse_live.py \
  --input benchmarks/review/live-pages/static \
  --replay-adapter benchmarks/review/live-pages/static/adapter.bin
```

`--replay-adapter` binds that binary by digest against the capture's own recorded
adapter identity, re-hashes every artifact the capture carries, and re-runs the
bound binary over each frozen `input.html` to require the frozen `<arm>.md` bytes
back. Measured at `d71d0977…`: 7,876 artifacts and 444,028,708 bytes re-hashed,
**1,292 of 1,292 arms byte-identical**, exit 0 in 13.1 s. The receipt is
`target/review-gate/live-replay/analysis.json`. The gate writes its own executable
copy of the bound bytes there, so no `/tmp` install step is required, and a
repeated run replaces the receipt rather than refusing it.

| the replay establishes | the replay does not establish |
|---|---|
| every frozen artifact still hashes to its recorded digest, named by case id | acquisition: the 1,000 HTTP responses are retained bytes and are never re-fetched |
| the bound binary still produces all 1,292 frozen arm bytes from the frozen inputs | any new page, any live page, or any change in either converter's source |
| the reported static numbers, measured identical to `analysis-all/analysis.json` on the static track: 1,000 records, 561 ranked rows, the same status counts | rebuilding the comparator: `tools/corpus_review/Cargo.toml` still patches `/tmp/webfold-review-html-extractor`, absent from `~/.cargo/git/checkouts`, so the pinned binary is re-runnable and not rebuildable offline |

Controls, both exit 1 with a named case: one changed frozen `.md` byte is refused
before any execution, naming the id, the arm and the file; a `.md` change whose
`manifest.json` output, diff and completed-case digests are repaired to match passes
both digest passes and is refused by the replay itself, naming the id, the arm and
the first differing byte.

This section changes `analyse_live.py` and this file, so the digests
`verification.json` records for them are the ones that produced the archived
`analysis-all/` report, not this tree's: `analyse_live.py` `f4329eae…`, this
README `01b1dbe4…`. The archived report is unchanged.

`static/manifest.json` is the root of this chain. The replay binds artifacts to the
digests that manifest carries; nothing here checks the manifest against
`benchmarks/review-bundle`. `live_pages.verify` binds each `input.html` to the
decoded `source.body`, so the root of trust for the response bytes is
`source.body` plus the recorded acquisition options.

## Reproduction

```bash
# Reuse the retained, source-identified converter binary:
install -m 755 benchmarks/review/live-pages/static/adapter.bin /tmp/webfold-corpus-final-adapter
python3 tools/corpus_review/live_pages.py --self-test
python3 tools/corpus_review/live_pages.py capture \
  --csv benchmarks/review/live-pages/upstream/1-0-0.csv \
  --output /tmp/webfold-fresh-static --workers 8 --all
# If interrupted, preserve the folder and continue pending rows:
python3 tools/corpus_review/live_pages.py resume --output /tmp/webfold-fresh-static
python3 tools/corpus_review/live_pages.py --verify benchmarks/review/live-pages/static
python3 tools/corpus_review/analyse_live.py --self-test
# Offline, no acquisition: re-earn all 646 paired arms from the frozen bytes.
python3 tools/corpus_review/analyse_live.py \
  --input benchmarks/review/live-pages/static \
  --replay-adapter benchmarks/review/live-pages/static/adapter.bin
# The rendered track re-converts, so it needs the executable copy above:
python3 tools/corpus_review/analyse_live.py \
  --static benchmarks/review/live-pages/static \
  --visual benchmarks/review/live-pages/visual-v4 \
  --output /tmp/webfold-fresh-analysis
python3 tools/corpus_review/present_live.py
```

The [browser capture helper](https://github.com/webfold-ai/webfold/blob/main/tools/corpus_review/browser_capture_atomic.mjs)
is invoked only through the documented browser runtime. Frozen source/outputs
are local research captures; the CSV's MIT licence does not establish permission
to redistribute every downloaded website or screenshot. No publication or
upload was performed. [Verification logs](logs/) retain gate receipts.
