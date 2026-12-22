# Ledger - the item 782 lift, per-file accounting

Every source surface of the coverage record's T1 slice lands here
PORTED, RE-AUTHORED, or N-A with its named reason. The capability rows
(Tier A) live in `data/capability-matrix.json` with their targets and
lanes; this ledger names the file-level state for Tiers G and H and the
porting decisions that are not row-shaped. Zero unexplained rows.

Source: everyinfra/seo-skills@main commit c8395223017149886d3af1f6855005745abe1882
(Apache-2.0, upstream VERSION 0.48.5). Record of record:
the item 782 coverage record (private port record; referenced from the Operately task),
`.item-782/coverage-record.md` (commit 2b59b64).

## Tier A - capability matrix (141 rows)

Carried as `data/capability-matrix.json`, statuses unchanged
(76 stable / 64 beta / 1 draft), every row gaining `target`, `lane`,
`port_shape` and `ours` from the record's A1 table.

### Scripts shipped in this package (21 PORTED)

- `scripts/doctor.py` (record row 17, T1)
- `scripts/freshness.py` (record row 60, T1)
- `scripts/gsc_api.py` (record row 82, T2) - also in package as the workflow layer's library: required in-package by ops.py (GSC pull path); engine parity stays T2
- `scripts/guard_hook.py` (record row 78, T1)
- `scripts/hreflang_cluster.py` (record row 24, T2) - also in package as the workflow layer's library: required in-package by site_crawl.py and sitemap_audit.py; engine parity stays T2
- `scripts/intel_check.py` (record row 81, T1)
- `scripts/lifecycle.py` (record row 69, T1-data + T3) - also in package as the workflow layer's library: required in-package by onboard.py, ops.py and teach.py; engine parity stays T1-data + T3
- `scripts/link_check.py` (record row 80, T1)
- `scripts/loops.py` (record row 72, T1-data + T3) - also in package as the workflow layer's library: required in-package by onboard.py and ops.py; engine parity stays T1-data + T3
- `scripts/notify.py` (record row 64, T3) - also in package as the workflow layer's library: required in-package by ops.py (alert routing); engine parity stays T3
- `scripts/onboard.py` (record row 70, T1)
- `scripts/ops.py` (record row 76, T1 + T3)
- `scripts/playbook.py` (record row 73, T1)
- `scripts/pm_context.py` (record row 75, T1)
- `scripts/project.py` (record row 67, T1)
- `scripts/self_check.py` (record row 79, T1)
- `scripts/site_crawl.py` (record row 21, T2) - also in package as the workflow layer's library: required in-package by project.py, ops.py and playbook.py (workflow layer); engine parity stays T2
- `scripts/sitemap_audit.py` (record row 23, T2) - also in package as the workflow layer's library: required in-package by ops.py (light-check sitemap parsing); engine parity stays T2
- `scripts/ste_lint.py` (record row 44, T1)
- `scripts/teach.py` (record row 74, T1)
- `scripts/text_metrics.py` (record row 45, T1)

`scripts/tooling.py` is ours (no upstream row): the routing registry that
resolves every row to its landing target and reports pending lanes.

Deferred rows (2), kept deferred per the record: `yt_outlier.py` (row 58: video-channel analytics is outside webfold/audit product sco), `ga4_api.py` (row 87: docs/seo/CAPABILITY-GAPS.md records the decision "GA4 and Cl).

### T1-data rows (data lands here; the script lands per its co-target)

- row 30 `launch_check.py`: data half -> `data/launch-checklist.json`; script half -> + T2 (S1(data) + S2)
- row 38 `payment_intent.py`: data half -> `data/markets.json`; script half -> + T2 (S1(data) + S3)
- row 42 `market_lint.py`: data half -> `data/markets.json`; script half -> + T2 (S1(data) + S3)
- row 43 `local_format.py`: data half -> `data/markets.json`; script half -> + T2 (S1(data) + S3)
- row 48 `market_fit.py`: data half -> `data/markets.json`; script half -> + T3 (S1(data) + S4)
- row 69 `lifecycle.py`: data half -> `data/lifecycle.json`; script half -> + T3 (S1(data) + S4)
- row 71 `plan.py`: data half -> `data/playbooks.json`; script half -> + T3 (S1(data) + S4)
- row 72 `loops.py`: data half -> `data/loops.json`; script half -> + T3 (S1(data) + S4)

The remaining 81 script rows land in crates/webfold-seo (S2/S3) or
the audit-product repository (S4) per their matrix rows; the package routes to
them through `scripts/tooling.py`.

### Templates (25, all PORTED)

- `templates/audit/entity-audit.md`
- `templates/audit/full-seo-audit.md`
- `templates/audit/on-page-audit.md`
- `templates/audit/report-modes.md`
- `templates/audit/technical-audit.md`
- `templates/content/ai-use-policy.md`
- `templates/content/content-brief.md`
- `templates/content/pre-publish-checklist.md`
- `templates/content/trend-jack-playbook.md`
- `templates/monitor/ai-visibility-monthly.md`
- `templates/monitor/ai-visibility-weekly.md`
- `templates/monitor/alert-playbook.md`
- `templates/monitor/backlink-report.md`
- `templates/monitor/citation-outreach-brief.md`
- `templates/monitor/forecast-report.md`
- `templates/monitor/performance-report.md`
- `templates/monitor/postmortem.md`
- `templates/monitor/rank-report.md`
- `templates/research/competitor-analysis-output.md`
- `templates/research/competitor-pages-plan.md`
- `templates/research/content-gap-output.md`
- `templates/research/content-strategy-plan.md`
- `templates/research/keyword-research-output.md`
- `templates/research/prompt-bank.md`
- `templates/research/serp-analysis-output.md`

### Trunk references (13, all PORTED)

- `references/content/geo-evidence.md`
- `references/monitoring/ci-gates.md`
- `references/monitoring/continuous-operations.md`
- `references/overview/capability-map.md`
- `references/overview/data-onboarding.md`
- `references/overview/data-source-contract.md`
- `references/overview/intake-checklists.md`
- `references/overview/intel-sources.md`
- `references/overview/multilingual-workflow.md`
- `references/overview/routing-rules.md`
- `references/overview/site-type-playbooks.md`
- `references/research/niubigeo-deep-read.md`
- `references/technical/deprecated-signals.md`

## Tier B - data layer (181 rows, all PORTED)

- `data/capability-matrix.json` (141 rows + port block) - carried, adapted with the record's mapping
- `data/playbooks.json` (53 plays / 12 themes / 6 metrics_by_stage) - carried
- `data/lifecycle.json` (6 stage_thresholds / 6 stages / 7 change_events / 6 maturity_levels / 5 maturity dimensions / 6 dim_priority_by_stage) - carried
- `data/launch-checklist.json` (25 items) - carried
- `data/loops.json` (6 loops) - carried
- `data/onboarding.json` (6 rings) - carried
- `data/markets.json` (18 markets / 7 payment-word groups / 7 serp_occupancy tables / 5 complaint_lookalikes) - carried from upstream `scripts/markets.json`

JSON attribution lives at package level (this package's NOTICE and
webfold THIRD-PARTY-NOTICES.md).

## Tier C - agents, commands, workflows, hook (15 rows)

- `agents/auditor.md`, `agents/red-team.md`, `agents/researcher.md` - RE-AUTHORED in English house voice, wired to webfold tooling
- `commands/start.md`, `lifecycle.md`, `weekly.md`, `launch.md`, `site-move.md`, `teach.md`, `report.md` - RE-AUTHORED, same
- `hooks/hooks.json` - PORTED, install path adapted to this package's layout
- upstream `.github/workflows/intel-update.yml` - ADAPTED to webfold CI: `.github/workflows/skills-governance.yml` + the intel refresh cadence (repo-level file, not in-package)
- upstream `.github/workflows/release-gate.yml` - ADAPTED to webfold's release process: the package's self-check + parity + voice gate are the release gate for skill changes (GOVERNANCE.md)
- upstream `.github/workflows/seo-monitor.yml` - S4: lands as the the audit-product repo server's scheduled scan; recorded, not implemented here
- upstream `.github/workflows/trend-watch.yml` - S3: the trend-gate engine lands in crates/webfold-seo first; the scheduler follows it

## Tier D - evals (6 rows)

- 5 scenario suites (`evals/start-first-screen`, `start-small-task`,
  `teach-check-confirm-first`, `teach-deny-rule`,
  `weekly-respects-deny`) with their graders - PORTED with attribution
  headers; path references adapted to this package's layout; the
  interaction fixtures keep their source language (they test the
  interaction protocol, not prose)
- the harness (`evals/harness/` from upstream `tools/evals/`) - PORTED

## Tier E - host adaptations (10 rows)

- `HOSTS.md` RE-AUTHORED: the 10 upstream hosts collapse onto webfold's
  supported-host matrix (Claude Code first-class, AGENTS.md-standard
  hosts, zcode recorded out of scope per the record)

## Tier F - packaging (6 rows)

- `manifest.json` - RE-AUTHORED (webfold skill registry, both packages)
- upstream `.claude-plugin/plugin.json` - N-A for this port: webfold has no plugin distribution channel; the row is reserved, decide when one exists
- upstream `.claude-plugin/marketplace.json` - N-A, same condition
- upstream `.zcode-plugin/plugin.json` - N-A per the record (host out of scope)
- upstream `action.yml` - RE-AUTHORED as `action.yml` (composite wrap of the webfold audit chain for webfold repos)
- upstream `install.sh` - RE-AUTHORED (repo-native install path)

## Tier G - supporting references (148 rows)

### Trunk references (13 rows) - PORTED (see Tier A list)

### Market portals (18 rows) - PORTED as market data, carried in the
source language with per-file attribution headers (1 gate adaptation,
listed under Adapted-text changes):

- `references/markets/ar.md`
- `references/markets/de.md`
- `references/markets/en.md`
- `references/markets/es.md`
- `references/markets/fr.md`
- `references/markets/hi.md`
- `references/markets/id.md`
- `references/markets/it.md`
- `references/markets/ja.md`
- `references/markets/ko.md`
- `references/markets/nl.md`
- `references/markets/pl.md`
- `references/markets/pt.md`
- `references/markets/ru.md`
- `references/markets/th.md`
- `references/markets/tr.md`
- `references/markets/vi.md`
- `references/markets/zh.md`

### Topical notes (123 files) - PORTED, source-language carry with per-file
attribution headers; the linked-only third-party policy of the upstream
NOTICE carries forward (every note keeps its own sources section):

- `references/content/ai-citation-patterns.md`
- `references/content/ai-writing-detection.md`
- `references/content/asd-ste100-web-writing.md`
- `references/content/brand-records.md`
- `references/content/chinese-ai-search-guide.md`
- `references/content/citability-scoring.md`
- `references/content/community-seo-playbook.md`
- `references/content/content-decay-signals.md`
- `references/content/content-patterns.md`
- `references/content/content-refresh-playbook.md`
- `references/content/content-structure-templates.md`
- `references/content/deep-research-protocol.md`
- `references/content/discover-news-seo.md`
- `references/content/ecommerce-geo-ladder.md`
- `references/content/geo-evidence-bank.md`
- `references/content/geo-evidence.md`
- `references/content/geo-platform-differences.md`
- `references/content/geo-scoring-rubric.md`
- `references/content/image-search-seo.md`
- `references/content/llms-txt-guide.md`
- `references/content/meta-tag-formulas.md`
- `references/content/question-alignment.md`
- `references/content/quotable-content-examples.md`
- `references/content/title-formulas.md`
- `references/content/ugc-site-search.md`
- `references/content/video-geo-guide.md`
- `references/lifecycle/loops-and-site-move.md`
- `references/lifecycle/stage-0-idea.md`
- `references/lifecycle/stage-1-prelaunch.md`
- `references/monitoring/agent-growth-loop.md`
- `references/monitoring/alert-threshold-guide.md`
- `references/monitoring/brand-mention-monitoring.md`
- `references/monitoring/ci-gates.md`
- `references/monitoring/continuous-operations.md`
- `references/monitoring/kpi-definitions.md`
- `references/monitoring/link-quality-rubric.md`
- `references/monitoring/local-grid-ranking.md`
- `references/monitoring/ops-agenda.md`
- `references/monitoring/outreach-templates.md`
- `references/monitoring/penalty-recovery.md`
- `references/monitoring/program-management.md`
- `references/monitoring/report-templates.md`
- `references/monitoring/seo-drift-monitoring.md`
- `references/monitoring/tracking-setup-guide.md`
- `references/overview/capability-appendix.md`
- `references/overview/capability-map.md`
- `references/overview/data-onboarding.md`
- `references/overview/data-source-contract.md`
- `references/overview/facts.md`
- `references/overview/freshness-log-20261011.md`
- `references/overview/intake-checklists.md`
- `references/overview/intel-sources.md`
- `references/overview/lifecycle-stages.md`
- `references/overview/multilingual-workflow.md`
- `references/overview/onboarding.md`
- `references/overview/pipeline-completeness.md`
- `references/overview/playbook.md`
- `references/overview/routing-rules.md`
- `references/overview/script-catalog.md`
- `references/overview/self-update-protocol.md`
- `references/overview/site-type-playbooks.md`
- `references/overview/strategy-fit.md`
- `references/research/backlink-directory.md`
- `references/research/backlink-profile-analysis.md`
- `references/research/battlecard-template.md`
- `references/research/borrow-specs.md`
- `references/research/classic-quick-wins.md`
- `references/research/competitive-landscape.md`
- `references/research/competitor-content-architecture.md`
- `references/research/competitor-page-patterns.md`
- `references/research/competitor-section-templates.md`
- `references/research/content-strategy-framework.md`
- `references/research/directory-submissions.md`
- `references/research/domain-strategy.md`
- `references/research/gap-analysis-frameworks.md`
- `references/research/keyword-intent-taxonomy.md`
- `references/research/link-intelligence.md`
- `references/research/multilingual-geo-evidence.md`
- `references/research/niubigeo-deep-read.md`
- `references/research/positioning-frameworks.md`
- `references/research/scoring-calibration.md`
- `references/research/search-everywhere-optimization.md`
- `references/research/serp-data-models.md`
- `references/research/serp-feature-taxonomy.md`
- `references/research/site-networks.md`
- `references/research/topic-cluster-templates.md`
- `references/technical/LCP.md`
- `references/technical/agent-protocols.md`
- `references/technical/agent-readiness.md`
- `references/technical/ahrefs-site-audit-coverage.md`
- `references/technical/ai-crawler-policy.md`
- `references/technical/audit-rule-catalog.md`
- `references/technical/audit-tool-output.md`
- `references/technical/brand-serp-methodology.md`
- `references/technical/cwv-playbook.md`
- `references/technical/deprecated-signals.md`
- `references/technical/edge-seo.md`
- `references/technical/entity-signal-checklist.md`
- `references/technical/event-library.md`
- `references/technical/ga4-implementation.md`
- `references/technical/gtm-implementation.md`
- `references/technical/head-elements.md`
- `references/technical/hreflang-validation.md`
- `references/technical/http-status-codes.md`
- `references/technical/knowledge-graph-guide.md`
- `references/technical/link-architecture-patterns.md`
- `references/technical/log-analysis.md`
- `references/technical/mermaid-templates.md`
- `references/technical/mobile-seo.md`
- `references/technical/naver-searchadvisor.md`
- `references/technical/navigation-patterns.md`
- `references/technical/playbooks.md`
- `references/technical/programmatic-seo-gates.md`
- `references/technical/programmatic-seo-playbook.md`
- `references/technical/redirects-canonical.md`
- `references/technical/rendering-seo.md`
- `references/technical/robots-txt-reference.md`
- `references/technical/schema-examples.md`
- `references/technical/schema-templates.md`
- `references/technical/scoring-rubric.md`
- `references/technical/semantic-html.md`
- `references/technical/site-type-templates.md`
- `references/technical/validation-guide.md`

## Tier H - repo-support (30 rows)

- `README.md` - RE-AUTHORED (package readme, English)
- upstream README.en/es/tr/zh-CN.md - N-A: single-language docs policy (house voice is English); named, not dropped
- `CHANGELOG.md` - RE-AUTHORED, seeded with the upstream VERSION 0.48.5 baseline note
- `CONTRIBUTING.md` - RE-AUTHORED (upstream's as method reference)
- upstream CONTRIBUTING.zh-CN.md - N-A: same language policy
- upstream CONTRIBUTORS.md - N-A (upstream-specific; the upstream authors are attributed in NOTICE/ATTRIBUTION.md)
- `HOSTS.md` - PORTED as RE-AUTHORED (Tier E)
- upstream PACKAGING.md - N-A: upstream-specific method reference; our packaging decisions are recorded in GOVERNANCE.md
- `LICENSE` - PORTED verbatim (Apache-2.0 text; required)
- upstream `NOTICE` - PRESERVED VERBATIM in this package's `NOTICE` and in webfold `THIRD-PARTY-NOTICES.md`
- `hooks/hooks.json` - PORTED (Tier C)
- upstream `skills/seo-suite/examples/` (7 rows) - PORTED where they encode behavior: ai-views, citation panel, envelope chain, site-audit chain, trend gate, plus `CONVENTIONS.md` and `README.md`; pure demo reports recorded N-A here by inspection (each demo-only file is listed in the examples tree below)
- upstream `deployments/*` (3 rows) - N-A: upstream run evidence, not capability
- upstream `audits/2026-10-21-reference-check` - N-A: upstream provenance evidence
- upstream `tools/testsites/next-site` - N-A: replaced by webfold's bench fixtures
- upstream `.github/scripts/check_contribution.py` + `.github/state/*` - N-A for direct port: webfold's CI uses skills-governance.yml; the intel-state baseline convention is carried by `scripts/intel_check.py`
- upstream `.github/ISSUE_TEMPLATE/*` + PR template - N-A: upstream-specific

### Examples inventory

- `examples/CONVENTIONS.md`
- `examples/README.md`
- `examples/gold-standard-keyword-research.md`
- `examples/envelope-chain-example.com-20261011/REPORT.md`
- `examples/envelope-chain-example.com-20261011/evidence/01-site-audit.json`
- `examples/envelope-chain-example.com-20261011/evidence/02-health-score.json`
- `examples/envelope-chain-example.com-20261011/evidence/02-health-score.md`
- `examples/envelope-chain-example.com-20261011/evidence/03-prioritize.json`
- `examples/envelope-chain-example.com-20261011/evidence/03-prioritize.md`
- `examples/envelope-chain-example.com-20261011/evidence/04-envelope/REPORT.md`
- `examples/envelope-chain-example.com-20261011/evidence/04-envelope/audit-data.json`
- `examples/envelope-chain-example.com-20261011/evidence/04-envelope/findings/discoverability.md`
- `examples/envelope-chain-example.com-20261011/evidence/04-envelope/findings/indexability.md`
- `examples/envelope-chain-example.com-20261011/evidence/04-envelope/findings/rankability.md`
- `examples/citation-panel-demo-20261010/REPORT.md`
- `examples/citation-panel-demo-20261010/panel.json`
- `examples/citation-panel-demo-20261010/inputs/prompts.csv`
- `examples/citation-panel-demo-20261010/inputs/run-chatgpt-20261007.csv`
- `examples/citation-panel-demo-20261010/inputs/run-chatgpt-20261008.csv`
- `examples/citation-panel-demo-20261010/inputs/run-chatgpt-20261009.csv`
- `examples/citation-panel-demo-20261010/inputs/run-perplexity-20261007.csv`
- `examples/citation-panel-demo-20261010/inputs/run-perplexity-20261008.csv`
- `examples/citation-panel-demo-20261010/inputs/run-perplexity-20261009.csv`
- `examples/citation-panel-demo-20261010/evidence/01-report.md`
- `examples/citation-panel-demo-20261010/runs/chatgpt-2026-10-07.json`
- `examples/citation-panel-demo-20261010/runs/chatgpt-2026-10-08.json`
- `examples/citation-panel-demo-20261010/runs/chatgpt-2026-10-09.json`
- `examples/citation-panel-demo-20261010/runs/perplexity-2026-10-07.json`
- `examples/citation-panel-demo-20261010/runs/perplexity-2026-10-08.json`
- `examples/citation-panel-demo-20261010/runs/perplexity-2026-10-09.json`
- `examples/ai-views-example.com-20261011/REPORT.md`
- `examples/ai-views-example.com-20261011/inputs/example.com.html`
- `examples/ai-views-example.com-20261011/ai-views/example-com/ai-view.html`
- `examples/ai-views-example.com-20261011/ai-views/example-com/ai-view.md`
- `examples/ai-views-example.com-20261011/ai-views/example-com/stats.json`
- `examples/ai-views-example.com-20261011/evidence/01-ai-views.json`
- `examples/ai-views-example.com-20261011/evidence/02-stats.json`
- `examples/ai-views-example.com-20261011/evidence/03-ai-view.md`
- `examples/ai-views-example.com-20261011/evidence/04-before-after.diff`
- `examples/trend-gate-geo-survey-20261011/CORRECTION.md`
- `examples/trend-gate-geo-survey-20261011/angle-7-viewpoints.md`
- `examples/trend-gate-geo-survey-20261011/brief.md`
- `examples/trend-gate-geo-survey-20261011/product-vertical-config.json`
- `examples/citation-decision-demo-20261011/REPORT.md`
- `examples/citation-decision-demo-20261011/panel.json`
- `examples/citation-decision-demo-20261011/inputs/answers-g2-com.json`
- `examples/citation-decision-demo-20261011/inputs/domain-class.json`
- `examples/citation-decision-demo-20261011/inputs/owned-relevance.json`
- `examples/citation-decision-demo-20261011/inputs/prompts.txt`
- `examples/citation-decision-demo-20261011/inputs/run-chatgpt-20261009.csv`
- `examples/citation-decision-demo-20261011/inputs/run-chatgpt-20261010.csv`
- `examples/citation-decision-demo-20261011/inputs/run-chatgpt-20261011.csv`
- `examples/citation-decision-demo-20261011/inputs/run-perplexity-20261009.csv`
- `examples/citation-decision-demo-20261011/inputs/run-perplexity-20261010.csv`
- `examples/citation-decision-demo-20261011/inputs/run-perplexity-20261011.csv`
- `examples/citation-decision-demo-20261011/evidence/01-citation-gaps.csv`
- `examples/citation-decision-demo-20261011/evidence/01-citation-gaps.json`
- `examples/citation-decision-demo-20261011/evidence/01-citation-gaps.md`
- `examples/citation-decision-demo-20261011/evidence/02-cite-domain.json`
- `examples/citation-decision-demo-20261011/evidence/02-cite-domain.md`
- `examples/citation-decision-demo-20261011/runs/chatgpt-2026-10-09.json`
- `examples/citation-decision-demo-20261011/runs/chatgpt-2026-10-10.json`
- `examples/citation-decision-demo-20261011/runs/chatgpt-2026-10-11.json`
- `examples/citation-decision-demo-20261011/runs/perplexity-2026-10-09.json`
- `examples/citation-decision-demo-20261011/runs/perplexity-2026-10-10.json`
- `examples/citation-decision-demo-20261011/runs/perplexity-2026-10-11.json`
- `examples/site-audit-chain-example.com-20261010/REPORT.md`
- `examples/site-audit-chain-example.com-20261010/evidence/01-site-audit.json`
- `examples/site-audit-chain-example.com-20261010/evidence/01-site-audit.pure.json`
- `examples/site-audit-chain-example.com-20261010/evidence/02-health-score.md`
- `examples/site-audit-chain-example.com-20261010/evidence/03-fix-plan.md`

## Language policy

Authored control surfaces (SKILL.md, GOVERNANCE.md, agents, commands,
HOSTS.md, README, CONTRIBUTING, CHANGELOG, this ledger, tests) are in
English house voice. Carried upstream notes (references, templates,
eval fixtures, examples) keep their source language - they are the
upstream's own Apache-2.0 text, carried with per-file attribution
headers; an English re-voice of each carried note is a named follow-up
tracked by `scripts/freshness.py` dates and this ledger. The copy-voice
gate polices both languages' surfaces (its patterns are language-
independent hedge shapes).

## Adapted-text changes to carried content

1. `references/markets/vi.md` line 60: the quoted Moz phrase restated as
   the linked fact (house copy-voice gate, negation-in-benefit pattern).
2. Script adaptations: the tooling-routing patches listed per file in the
   git history of this PR; each patched file names its adaptation in its
   attribution header.

