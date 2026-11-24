# needle — Keenable AI's live search benchmark

Reference: <https://www.marktechpost.com/2026/08/31/keenable-ai-open-sources-needle-a-live-search-benchmark-that-rebuilds-its-query-set-every-hour/amp/>

## What it is

NEEDLE (News, Everyday, Expert, Deep-tail, Legal Evaluation) is a
live open-source search benchmark from Keenable AI that rebuilds its
query set hourly from fresh public sources rather than freezing one
fixed corpus. The key design move: a search agent has a fetch tool,
and if the gold labels sit in a public dataset the agent can
download them mid-evaluation and skip retrieval entirely. NEEDLE
sidesteps that by regenerating queries from RSS / Google Trends /
SEC XBRL / arXiv / Europe PMC / CourtListener / public agent-trajectory
releases on a fixed cadence.

15 search APIs are scored under one protocol; every score is read
against `ultimate`, a pooled oracle engine that marks what the
whole field managed to find. The gap to `ultimate` is an upper
bound on agentic search quality as it stands today.

## The five verticals

| vertical | what it tests | query source | metric |
|---|---|---|---|
| News | newest item projection | ~124 curated RSS feeds + Google Trends, hourly | LLM judge 0-4, nDCG@5 with duplicate-URL penalty |
| Finance | registry facts + 10-Q figures | Wikidata + GLEIF + SEC XBRL, daily | answer-recall@5 |
| Scholar | 4 query styles per paper (degraded title, full-text-only, NL clue, hedged tip-of-the-tongue) | arXiv, daily | identifier match (known-item) |
| Deep-tail | rare-word queries | public agent-trajectory releases (DeepResearchGym, OpenResearcher, LRAT), daily | LLM judge 0-4, nDCG@5 |
| Legal | recent CourtListener opinions across 14 federal courts + eCFR sections | CourtListener, daily | identifier match (known-item) |

## Why this lives in webfold's competitive directory

Webfold is a platform-agnostic web extraction layer. The five
NEEDLE verticals all hit web extraction in different ways — News
fetches fresh RSS / HTML pages, Finance consumes SEC XBRL and
Wikidata JSON-LD, Scholar is HTML / PDF retrieval, Deep-tail
exercises retrieval robustness on obscure queries, Legal walks
court-document HTML. NEEDLE is the canonical external test of the
"is your extraction path fast enough + clean enough for an agent
to act on?" question that webfold exists to answer.

Webfold is **not directly comparable** to the 15 search APIs NEEDLE
scores — those are upstream search engines (Exa, Keenable,
Perplexity, Google, etc). The right comparison is "how much of the
gap from your engine to `ultimate` does Webfold's extraction
narrow?" — a downstream quality effect on whatever the engine
returns.

## How to run

```bash
# NEEDLE itself (open-source, Python CLI):
uv sync
needle generate   # pulls fresh RSS / XBRL / CourtListener
needle run --engines=exa,keenable,perplexity

# Per-vertical scoring:
needle score --vertical=news   --judge=openrouter/anthropic/claude-sonnet-4.5
needle score --vertical=finance
needle score --vertical=scholar
needle score --vertical=deep-tail
needle score --vertical=legal
```

NEEDLE needs an OpenRouter key for judging plus one API key per
engine tested. Runs on a laptop or in CI.

## Status

This directory is a **reference** — NEEDLE is a public external
benchmark, not a Webfold-internal harness. Use it as the oracle
when validating that Webfold's extraction quality is sufficient
for downstream agent consumption, by running:

1. Pick a NEEDLE engine to act as the upstream (default: Keenable
   itself, since it's open and well-priced).
2. Capture the engine's `top-5` for each NEEDLE query.
3. Pipe those URLs through `webfold scrape` and compare the
   `nDCG@5` of the engine's snippets vs Webfold's cleaned markdown
   on the same evidence.
4. Report the delta per vertical in `REPORT.md` (skeleton below).

## Files

- `README.md` — this file
- `REPORT.md` — placeholder for captured NEEDLE results + Webfold
  delta-per-vertical table; populate as runs complete
- `bench/scripts/` — one-shot scripts that capture engine outputs and
  run Webfold over the URLs
