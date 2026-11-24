# DevDex docs track: DERIVED page-reading metric "gold-snippet survival" (protocol, committed before any result)

Governing documents: `bench/external-eval/README.md` (round-5 conventions: same decoded bytes to every tool, deviations numbered), `bench/docs/REPRODUCIBILITY.md`,
`../obcode/PROTOCOL.md` (shared extractor set, tokenizer, fetch rules; sections 2, 4 and the tokenizer line of 5 apply here unchanged),
registry entry `firecrawl-devdex` in `../REGISTRY.md`.

## 0. What this is, and what it is not

DevDex (https://www.firecrawl.dev/benchmarks/devdex, https://github.com/firecrawl/benchmark-devdex, MIT) scores an LLM agent (claude-opus-4-8) that
searches and cites repositories, issues/PRs and docs pages: recall@10 and MRR@10 by canonical URL. **It is not run here** (agent arms need an
Anthropic key, about $0.28 per item per the README, and a developer search index).

**This directory is OUR derived metric, not DevDex's.** It uses only the part of the public docs-track records that a page reader can be asked about with
no LLM and no search: the record's `expected_answer` is a one-sentence fact taken from a real documentation page. Question: after the tool reads that
page, do the fact's checkable anchors (code spans, numbers, identifiers) survive in the tool's output? Nothing here is a DevDex number, a rank, or a
statement about any DevDex arm.

## 1. Data

`devdex/gt/docs_public.jsonl` at the pinned revision (SOURCES in `fetch_dataset.sh`): 201 public records of the 386-record docs track. Fields used:
`id, query, expected_answer, canonical_sources {repo_files, site, page_stems}`. The record carries **no docs-page URL**.

## 2. Page resolution (deviation D1, ours)

`resolve_pages.py` reads each site's sitemap(s) (robots.txt `Sitemap:` lines, else `/sitemap.xml`; in memory, <= 15 MB each, at most 12 per host) and
selects the URL under `site` whose last path segment equals the record's `page_stem`; ties are broken by overlap with the repo file path; a tie that is not
broken is `ambiguous` and the record is not scored. Counts of resolved / ambiguous / none are reported. A record resolved to the wrong page is removed by the
ceiling check (section 4) when the page does not contain the anchors, but a wrong page that happens to contain them would count; survival numbers are therefore
upper bounds (anchors are also weak discriminators: see the false-positive control). The ceiling uses the page's whole document text, which includes
collapsed tabs and other panels a browser would not show by default.

## 3. Anchors (fixed before any page was fetched)

From `expected_answer`: (a) every backtick code span; (b) every token with a digit and length >= 3, or letters and digits mixed; (c) every token containing `_`,
`::`, an interior capital (camelCase) or a `.`-joined dotted name. Lower-cased single dictionary words are never anchors. A record with no anchor is excluded
(counted). Matching is exact and case-sensitive, after collapsing whitespace in both texts and removing markdown backslash escapes (`\_`, `\*`, ...) from the
tool output (the same rule for every tool, because html2text-style converters escape underscores).

## 4. Metrics (all per record, then aggregated; every table shows the denominator)

- `ceiling`: all anchors occur in the page's own visible text (whole document, bench/scripts/styles removed, whitespace collapsed). Records failing this are
  reported as **not an extractor gap** (stale or different page, JS shell, wrong resolution) and excluded from gap counts.
- `survival` (primary) = share of ceiling records for which **all** anchors occur in the extractor's output; `recall` = mean fraction of anchors found.
- `gap` = ceiling true and survival false; each gap record is listed with the missing anchors so it can be isolated.
- `tokens`: tiktoken `o200k_base` of the delivered text (median over fetched pages), with the page's visible-text token count as the floor reference.
- False-positive control: anchors of another record (same site, different page) against each output; expected about 0.
- Extractors: as `../obcode/PROTOCOL.md` section 4 (`raw_html`, `webfold`, `trafilatura`, `readability`, `html2text`) plus `webfold_live`. Same decoded bytes to
  the first five. No flags tuned.

## 5. What this does not show

Not DevDex recall/MRR; not search or agent quality; not a statement about any vendor's index or MCP; the fact is a paraphrase-level answer and its anchors are
only the checkable part of it; sites differ (docs frameworks, SPA shells); pages may differ from the page the record was written from (records date from 2026);
the resolution step is ours and imperfect; the 201 records are the public half only.
