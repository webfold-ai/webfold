# Webfold Audit - connection, head-to-head and demonstration

Operately: `orchestrate-active-pi-21-FJNEflstpE6xKp7tB2o4OR`

This directory is the measured record of connecting `webfold-ai/webfold-audit`
(our Ansvisor fork) to `webfold-ai/webfold`, and of comparing it before and
after. Everything here is re-runnable; the commands are at the end.

## 1. What landed

| repository | change |
|---|---|
| `webfold-ai/webfold-audit` | PR 2 (`feat(audit): port S4 measurement, monitoring, ops and workflow modules`) reviewed and merged: 161 slice tests pass, ESLint and Prettier clean, the full server suite has only the two failures that reproduce on the base commit. |
| `webfold-ai/webfold-audit` | a local/CI audit CLI, `server/src/bin/audit-pages.js`, on top of the existing signal engine (`auditContextOf` -> `runSignals` -> `scoreAudit`): no database, no proxy, no third party, same-origin only. |
| `webfold-ai/webfold` | `.github/workflows/audit.yml` (non-gating, reports only, skips with no token) and `bench/seo-audit-bench/run_webfold_audit.sh` (the local run the owner can watch). |

The CI job and the local run are the same command. The CI job reads
`https://webfold.ai` with the plain reader and keeps its findings as an
artifact; it never queries an AI platform, never uses the Scrape.do/Firecrawl
proxy and publishes nothing. A run that samples AI platforms needs provider
keys and third-party requests, so it stays a separate, owner-run thing.

## 2. Head-to-head against the bench's ground truth

The existing bench (`bench/seo-audit-bench/`) plants 118 defects across 17
generated fixture sites. `audit_h2h.py` scores Webfold Audit against the same
ground truth. The mapping from a defect to an audit signal is written out in
that script, one line per defect; a defect with no audit signal is reported as
not claimed, not guessed.

- **118** planted defects, **34** claimed by an audit signal (34 defect kinds).
- **15 of 34** claimed defects detected, with the clean-page baseline removed
  (**17** raw). The two baseline casualties are `thin-content` (the `length`
  signal also fires on the clean template) and `robots-blocks-ai-crawlers` (the
  live bot probe has no network in an offline run).
- **7 of 120** clean-page visits carry a false positive outside the audit's own
  baseline - all of them `llms-txt-presence` on the site that deliberately has
  no `llms.txt`.
- The audit's own vocabulary that the bench does not cover at all, and that
  never fires on a clean page (so it is evidence of a change): `freshness`,
  `json-ld-presence`, `lists`, `contact-info`, `page-weight`,
  `product-description-opening`.
- Signals that also fire on the clean fixture (baseline, not evidence): five
  are 100% (`faq-schema`, `outbound-authority-links`, `citation-density`,
  `quotations`, `youtube-embed`, plus `readability`), and `structural-depth`
  and `first-person` fire on 8%.

The full table is `audit-h2h.md`, the machine record `audit-h2h.json`.

## 3. Before and after on a real webfold tree

Two points in time, every Markdown page rendered to HTML and read by the audit:

- **before**: `348bf1d3` (the commit before the seo-suite lift landed on main)
- **after**: `0407467b` (the seo-suite lift, Orca item 782)

| | before | after |
|---|---:|---:|
| pages | 694 | 943 |
| findings | 15,538 | 20,535 |
| mean score | 29.4% | 30.6% |

On the **694 pages both trees share**, every signal has the same count after
the change except `length`, which loses one. All of the +249 pages' findings
are the new documentation pages being read at all: the audit adds 249 pages of
coverage, it does not change its verdict on a page that existed before. That is
the honest result - the lift is new content, not a fixed defect. The table is
`tree-before-after.txt`.

## 4. The owner's demonstration

`webfold-ai-report.md` is a live run over `https://webfold.ai` from the estate
container: **12 pages, 109 findings, mean score 69%**. The strongest findings
are `faq-schema`, `quotations`, `youtube-embed`, `author-byline`, `date-markup`
and `freshness` on most pages, with `json-ld-relevance`, `readability`,
`meta-description` and `h1-quality` on a few. `webfold-ai-findings.json` is the
same run as data. Open `demo.html` for the same in a browser.

## 5. The comparison: audit vs Ansvisor vs ora.ai vs the lineup we took

The comparison set, from the record:

- **audit (ours)**: the fork's own README platform table (13 AI platforms,
  front-end vs logged-in scraping) and its measured offline audit.
- **upstream Ansvisor**: the same upstream README, at the fork point
  `d63a55288` (`docs/webfold-audit.md`).
- **ora.ai**: it appears in our record only in the seo-suite's `llms-txt-guide`
  as the agent study "Vercel + ora.ai, 25 sites, 1,033 runs". It is not a
  product whose lineup we hold.
- **the lineup we took**: `skills/seo-suite/data/capability-matrix.json`
  (branch 782): 103 scripts, 25 templates, 13 references; 76 stable, 64 beta,
  1 draft.

| row | audit (ours) | upstream Ansvisor | ora.ai | lineup we took | status | source / receipt |
|---|---|---|---|---|---|---|
| sampling answers on AI platforms | same 13-platform table in code | documents 13 platforms | not a product in our record | no equivalent script | **not measured** - needs provider keys and third-party requests | audit `README.md`; `docs/webfold-audit.md` |
| page-level AEO/GEO signals | 35 of 49 implemented | same rubric v1.4 | - | `ai_views.py` maps to webfold `lighthouse/audits/agentic` | **measured** - coverage printed by every run | `server/src/lib/audit/rubric.json`; `capability-matrix.json` |
| llms.txt handling | `llms-txt-presence` | documented | cited as a study, not a tool | `llmstxt.py` maps to `src/seo_rules/geo/agent.rs` | **measured** - detects the bench's missing-llms.txt site | audit run fixtures; `capability-matrix.json` |
| AI/GEO citations | `cite-domain`, `citation-panel` (merged) | documented | - | `cite_domain.py` maps to "citation-sources surface in Ansvisor - partial" | **not measured** end-to-end - the sampling that feeds it needs keys | `capability-matrix.json`; PR 2 |
| competitor tracking | `/dashboard/competitors`, comparison views | documented | - | - | **not measured** - needs a running app and accounts | `docs/guides/competitors.mdx` |
| site-audit fetch | proxy in the app; plain reader added here | proxy | - | `site_audit.py` maps to webfold `seo-audit` | **measured** for the plain reader; **not measured** for the proxy | `server/src/lib/audit/fetcher.js`; this run |
| MCP / agent surface | `/api/mcp`, `run_site_audit`, `get_site_audit` | documented | - | - | **not measured** - needs a deployed service and registration | `docs/webfold-audit.md` |
| platform coverage per answer | 13 | 13 | - | - | **not measured** - same reason as row 1 | upstream `README.md` |

Rows marked not measured are marked because they need a paid account, a
credential or a third-party request the owner has not authorised. They are not
filled from the upstream's marketing.

## 6. What is left for the owner

- Set `WEBFOLD_AUDIT_READ_TOKEN` (a read-only token for the private audit repo)
  to turn the CI job from "skipped" into "reports". It is non-gating either way.
- Decide whether the CI job should gate after it has run for a while.
- Decide whether to authorise a real AI-platform sampling run (provider keys,
  third-party requests) - that is what would fill the not-measured rows.
- Bump `AUDIT_REF` in the workflow to a released SHA when the audit cuts one.

## Re-running

```sh
# in the estate container (node is refused on the workstation)
cd webfold-audit/server
node src/bin/audit-pages.js --url https://webfold.ai --max-pages 20 --out out/

# local run through the webfold script
WEBFOLD_AUDIT_DIR=/path/to/webfold-audit bash bench/seo-audit-bench/run_webfold_audit.sh

# head-to-head (needs the fixture runs from audit-pages.js)
python3 bench/seo-audit-bench/audit_h2h.py --runs <runs-dir>
```
