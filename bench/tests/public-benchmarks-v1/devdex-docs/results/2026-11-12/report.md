# DevDex docs-track gold-snippet survival: report (OUR derived metric, NOT DevDex recall/MRR, no rank)

Run 2026-11-12T07:33:05Z; tokenizer tiktoken 0.14.0 o200k_base; trafilatura 2.3.1, readability-lxml 0.9, html2text 2025.4.15. Protocol: PROTOCOL.md.

Public docs-track records: 201. Excluded before fetching: {'no_anchor': 90, 'unresolved': 59, 'ambiguous': 14}. Records with a resolved page: 38. Fetch status: {'ok': 38}. Pages fetched OK: 38; of them **ceiling true** (every anchor is in the page's own visible text): 35. Median visible-text tokens per fetched page: 2208.5.

## Survival on ceiling records (all anchors of the expected answer present in the tool's output)

| tool | ceiling records | all anchors survive | mean anchor recall | median o200k tokens (ceiling records) | median tokens (all fetched) | errors | empty | false-positive control (all-present / trials) |
|---|---|---|---|---|---|---|---|---|
| raw_html | 35 | 29 | 0.9048 | 65394 | 61857.5 | 0 | 0 | 12 / 88 |
| webfold | 35 | 31 | 0.919 | 2162 | 2173.0 | 0 | 0 | 5 / 88 |
| trafilatura | 35 | 29 | 0.8714 | 1754 | 1643.0 | 0 | 0 | 4 / 88 |
| readability | 35 | 29 | 0.9048 | 1811 | 1877.5 | 0 | 0 | 4 / 88 |
| html2text | 35 | 35 | 1.0 | 4653 | 4621.0 | 0 | 0 | 8 / 88 |
| webfold_live | 35 | 31 | 0.919 | 2197 | 2213.0 | 0 | 0 | 5 / 88 |

## Gap records (ceiling true, tool output lacks at least one anchor), by tool

- **raw_html**: 6 gaps: doc::content/docs/functions/math-abs.md#0, doc::apps/docs/content/troubleshooting/certain-operations-are-too-complex-to-perform-directly-using-the-client-libraries-8JaphH.mdx#0, doc::contents/docs/libraries/laravel.md#1, doc::contents/docs/workflows/push-notifications/ios.mdx#0, doc::bench/docs/guides/http/file-uploads.mdx#0, doc::bench/docs/test/configuration.mdx#3
- **webfold**: 4 gaps: doc::bench/docs/errors/node-id-annotation.md#0, doc::contents/docs/libraries/laravel.md#1, doc::src/content/docs/web-analytics/limits.mdx#0, doc::bench/docs/test/configuration.mdx#3
- **trafilatura**: 6 gaps: doc::content/docs/functions/math-abs.md#0, doc::bench/docs/errors/node-id-annotation.md#0, doc::contents/docs/libraries/laravel.md#1, doc::src/content/docs/web-analytics/limits.mdx#0, doc::contents/docs/workflows/push-notifications/ios.mdx#0, doc::bench/docs/integrations/flask.md#2
- **readability**: 6 gaps: doc::bench/docs/errors/node-id-annotation.md#0, doc::contents/docs/libraries/laravel.md#1, doc::bench/docs/docs/genai/tracing/integrations/listing/claude_agent_sdk_typescript.mdx#1, doc::contents/docs/workflows/push-notifications/ios.mdx#0, doc::bench/docs/guides/http/file-uploads.mdx#0, doc::bench/docs/test/configuration.mdx#3
- **html2text**: 0 gaps
- **webfold_live**: 4 gaps: doc::bench/docs/errors/node-id-annotation.md#0, doc::contents/docs/libraries/laravel.md#1, doc::src/content/docs/web-analytics/limits.mdx#0, doc::bench/docs/test/configuration.mdx#3

## Per-site fetch outcomes

| site | resolved records | fetched OK | ceiling |
|---|---|---|---|
| bun.com | 5 | 5 | 5 |
| dagster.io | 1 | 1 | 1 |
| developers.cloudflare.com | 5 | 5 | 4 |
| docs.docker.com | 1 | 1 | 1 |
| docs.pola.rs | 4 | 4 | 4 |
| docs.temporal.io | 2 | 2 | 1 |
| docs.weaviate.io | 2 | 2 | 2 |
| mlflow.org | 3 | 3 | 3 |
| neon.com | 3 | 3 | 3 |
| orm.drizzle.team | 3 | 3 | 3 |
| posthog.com | 3 | 3 | 2 |
| rerun.io | 1 | 1 | 1 |
| strawberry.rocks | 3 | 3 | 3 |
| supabase.com | 2 | 2 | 2 |

## What this does not show

Not DevDex's recall@10 or MRR@10, not search or agent quality, not any vendor arm; the expected answer's anchors are only its checkable part; page resolution (sitemap stem match) is ours; pages may differ from those the records were written from; 201 public records only. See PROTOCOL.md section 5.
