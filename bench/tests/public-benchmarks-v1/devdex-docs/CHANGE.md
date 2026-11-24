# webfold changes found by the DevDex docs-survival run (webfold-ai/webfold PR from branch `ccr-11c60241-eval`, base origin/main `ede592c`)

Binaries: before = prebuilt release `webfold v0.1.0` at `ede592c` (sha256 0e0778e0e51821209bbb96e131e0c522078ce2d6bfc88a2403edfee818692239); after = the same commit plus the two edits below, built with
`CARGO_BUILD_JOBS=2 CARGO_PROFILE_RELEASE_DEBUG=0` (sha256 c3e57a40506e386db6b0e598c9f73b5c5081147521a770339987d4eacdc52bfc). Same saved page bytes for both (`results/2026-11-12/pages.json`).

## Failures isolated (each reproduced on a minimal synthetic fixture, not a copy of the page)

1. **Callout asides dropped.** `<aside role="note">` inside `<main><article>` was removed as complementary chrome (`content.rs`: an aside inside main was a hard drop).
   Real page: a Cloudflare docs "Note" card holding "limited to 1,000 websites"; DevDex record `doc::src/content/docs/web-analytics/limits.mdx#0`.
2. **Line breaks lost in code written as one `<div>` per line inside `<pre>`.** `A=trueB=default` instead of two lines. Real pages: PostHog, Strawberry, Temporal docs
   (the Strawberry `import strawberryfrom strawberry import relay` case).

## Change

`src/html_extract/content.rs`: (1) an `<aside>` inside main/article is content when it has `role="note"` or an `admonition`, `callout` or `starlight-aside*` class;
(2) closing a block `<div>` inside `<pre>` emits a newline unless the text already ends with one. Tests: `bench/tests/callout_and_div_code_lines_review.rs` (7 tests, including
two that must still drop a plain aside and an aside outside main, and one that checks no blank line before the closing fence).

## Verification

- Synthetic fixture check: the same synthetic page through both binaries (before: `truePOSTHOG...` joined, note absent; after: separate lines, note present).
- DevDex docs-survival, webfold row (ceiling records 35): all anchors survive 31 -> 32; mean anchor recall 0.919 -> 0.9476;
  median o200k tokens 2162 -> 2184. Only the Cloudflare limits record flipped. The div-line fix is verified by its unit tests and the diff below,
  not by this metric (no anchor of a scored record was a multi-line code anchor except the PostHog Laravel record, which fails for a different reason).
- Blast radius (`compare_binaries.py`, `results/2026-11-12/binary_diff.json`): 63 saved pages (38 DevDex, 12 OB-Code, 13 registry pages), 12 changed; every changed page was inspected:
  code blocks regained their line breaks (strawberry, posthog, temporal pages) and callout cards appeared (Cloudflare). Unexplained side effect: the boilerplate link
  "Skip to content" disappeared on 2 pages and appeared on 1 (a content/chrome heuristic reacting to the added text); recorded, not fixed.
- The 7 fixtures of the new test file replayed through `webfold scrape` with both binaries (not the cargo test): 3 loss cases fail before and pass after (callout role=note, admonition class,
  div-per-line code); 4 guard cases pass before and after (plain aside dropped, aside outside main dropped, newline-text divs not doubled, whole-block div wrapper without a blank line before the fence).
- Cargo test suites (`callout_and_div_code_lines_review`, `live_content_review`, `firecrawl_compat`, `extraction_review`): queued behind other agents on the shared target directory, NOT OBSERVED when this was written
  (PR https://github.com/webfold-ai/webfold/pull/142 is a draft for that reason). Not run at all: `--lib`, the full workspace, `check.sh`, `controls.sh`, `proof/audit.py`.

## Remaining failures (not fixed)

- PostHog Laravel record (`'batch_size' => 1`): the output has no `batch_size` at all; the code block sits in a nested scroll-area container; mechanism not found.
- Bun test configuration record (`coverageIgnoreSourcemaps = true`): one code block after a repeated `DocFence` block is dropped only inside the full page; the page was
  reduced by element deletion from 129 to 6 children but the outer page (99 KB) is still needed to reproduce, so no minimal synthetic fixture exists; not diagnosed.
- Strawberry `GraphQL` anchor: an anchor artefact (the word occurs only in navigation), not a content loss.
- ServiceNow documentation pages are JavaScript shells; `webfold scrape --render` without a browser endpoint did not hydrate even a trivial script-built page
  (`obcode/results/2026-11-12/render_control.json`), so the render path was not exercised.
