# Webfold competitive benchmarks

This is the execution project for comparing Webfold with Maxun, OpenSERP, Crawl4AI, Firecrawl and Steel using available upstream tests and explicitly separate shared workloads.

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

The earlier [business explanation and video pack](../../../.agent-work/marketing-checkouts/content-production/ptyktos-webfold-autofold-2026-09-14/README.md) are separate deliverables. Their five-page Firecrawl conversion smoke result is not the benchmark programme's final score. Steel is included as a browser/session peer on T3/T8; it is not treated as a SERP parser or raw converter.
