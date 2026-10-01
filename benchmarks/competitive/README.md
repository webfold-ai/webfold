# Webfold competitive benchmarks

This is the execution project for comparing Webfold with Maxun, OpenSERP, Crawl4AI, Firecrawl and Steel using available upstream tests and explicitly separate shared workloads.

Current conversion results and proof scope are in the [project README](../../README.md).
This directory preserves earlier task-specific experiments and their raw artifacts.
The [adversarial review](../../docs/ADVERSARIAL-REVIEW.md) records corrections and
missing provenance.

[PLAN.md](PLAN.md) defines the equal playing field, mandatory comparison matrix, quality gates and preselected performance metrics. [PLAN-REVIEW.json](PLAN-REVIEW.json) records Astra's review and the frozen plan digest. [upstreams.json](upstreams.json) pins the four upstream revisions.

[TECHNOLOGIES.md](TECHNOLOGIES.md) maps Webfold's measured SERP/workflow contracts against scraping, browser, crawler, archive and rendering technologies. It labels unmeasured cells explicitly instead of treating capability overlap as a performance result.

[CONTRACTS.md](CONTRACTS.md) documents the JSON shapes and CLI/MCP entrypoints used for SERP normalization and dynamic workflows.

Execution ownership:

| Directory | Worker | Work |
|---|---|---|
| `crawl4ai/` | GPT-5.6 Terra | Upstream stress reproduction and matched local crawl/content tests |
| `openserp/` | GPT-5.6 Terra | Upstream SERP fixtures, assertions and Webfold parser comparison |
| `firecrawl_maxun/` | GPT-5.6 Terra | Public Firecrawl tests and Maxun workflow comparisons |
| `steel/` | Coordinator | Pinned Steel browser/session inventory and matched T3/T8 contract |
| Root files | Coordinator, verified by Astra | Protocol, timing schedule, aggregate results and Operately handoff |

Workers prepare environments in parallel. Timed runs require a coordinator grant; other workers pause builds and resource-heavy work during each measured run. Unsupported functionality, product failures and inaccessible upstream evaluations remain in the final matrix. The saved SERP lane now has exact 19/19 field parity and the dynamic workflow contract has a 5/5 local conformance run; these do not establish whole-stack dominance.

Earlier business/video artifacts referenced an external working checkout that
is absent here; their five-page smoke result is not this programme's final
score. Steel remains a browser/session peer on T3/T8, not a raw SERP parser.
