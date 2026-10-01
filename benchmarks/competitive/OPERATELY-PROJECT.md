# Operately project — created

Historical 2026-09-15 ledger. Remote project state, external recordings and fixture conformance below have not been revalidated against the current checkout. Original scope and commands are retained; current findings are in [the adversarial review](../../docs/ADVERSARIAL-REVIEW.md).

Remote project: `webfold-competitive-and-DYIWjPYAr6HHVKixx6VbSg`.
Latest checkpoint document: `2026-09-15-E8yMEzGkuV8395eWqFsUPU` (Navigation semantics and bounded load checkpoint 2026-09-15).

**Name:** Webfold competitive benchmarks and parity

**Purpose:** Establish and improve Webfold's measured position against Maxun, OpenSERP, Crawl4AI, Firecrawl and Steel. Reproduce their available tests, evaluate shared tasks on an equal playing field, fix measured gaps, and publish a verifiable scorecard and video demos.

**Success:** Every applicable task has a pinned test contract, a peer baseline, a Webfold result, quality/completion evidence, resource measurements or explicit missing measurements, and a reproducible command. Wins require the gates in PLAN.md. “Better on all fronts” remains an engineering target until every axis has supporting evidence.

| Milestone | Acceptance criteria | Current state |
|---|---|---|
| M0: Protocol and upstream evidence | Pin revisions; locate upstream tests; Astra review; freeze metric and corpus rules | Complete locally; PLAN-REVIEW.json records digest |
| M1: Reproducible adapters | Three non-Astra workers prepare isolated environments, input manifests and actual product adapters | In progress |
| M2: Matched baseline | Run available peer tests and Webfold on identical inputs; retain all failures; serialise timing jobs | Pending prepared adapters |
| M3: Measured improvements | Record initial gaps; fix development cases; preserve before/after evidence and untouched final holdout discipline | Pending baseline |
| M4: Verified scorecard and recordings | Astra audits raw results, claims and reproduction; publish local scorecard plus seven runnable recording recipes | Pending execution |

Tasks to create under M1: Crawl4AI upstream reproduction; OpenSERP parser regression replay; Firecrawl public fixture reproduction and restricted-eval boundary; Maxun workflow conformance; Steel browser/session inventory and local fixture adapter; shared result integration and timing coordination.

Tasks to create under M2: static conversion; local HTTP crawl; browser workflows; structured extraction; saved SERP parsing; live search when available; scope/freshness/recovery; operational capability matrix.

The user authorised creating the project and plan. Milestones M0–M5 and the bounded execution tasks are created remotely. No human owners or deadlines were invented. The latest checkpoint records the 429/503 CDP task boundary under smoke and normal k6 load; spike, recovery, and sustained stability remain open.
