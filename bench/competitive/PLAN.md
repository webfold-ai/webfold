# Webfold competitive benchmark programme

Status: Astra reviewed, corrections incorporated, execution approved on 2026-09-15 Australia/Hobart. Protocol revision 1 plus Steel amendment on 2026-09-15. Product target: Webfold should outperform Maxun, OpenSERP, Crawl4AI, Firecrawl and Steel on their applicable jobs. Results must establish whether it does; a target is not a measured claim.

## What beating a competitor means

A comparison unit is `(task, corpus, output contract, resource profile, product configuration)`. A renderer, SERP service, HTML converter and hosted extraction API are different units. A fast response missing required output loses the task.

We track three independent results: capability coverage, correctness, and resource performance. Unsupported required functionality counts against Webfold's coverage, not as a missing competitor row. An unavailable private test or unavailable service is BLOCKED, not a win. A product without that job has N/A for that track; N/A contributes no win.

The desired release gate is no observed quality or completion regression on any required track, and a demonstrated performance advantage on the applicable tracks. A strict dominance claim requires equal-or-better quality, completion, p95 latency, throughput, whole-stack memory and measured cost on every declared comparison, with at least one strict advantage in each task. If these conflict, report the trade-off; do not combine unlike axes into one flattering score. One passing suite cannot establish “all fronts.”

Unobserved monetary cost or whole-stack resource usage is `UNMEASURED`, which prevents strict dominance on that axis. Free software does not mean zero operating cost. Sampled process-tree RSS is labelled sampled RSS; it does not become an exact cgroup peak or whole-host peak.

## Upstream evidence to reproduce first

| Project | Pinned source | Public benchmark surface found | Reproduction boundary |
|---|---|---|---|
| OpenSERP | `karust/openserp@29c7b0fbe09640160efcfc1f1e04e60e0fbe60e9` | Six engine `testdata/` directories; `parse_html_test.go`, search/error tests | Replay identical saved SERP HTML through each tool's real parser; compare normalized titles, URLs, rank, snippets, and block/empty classification. Fixtures are public regression data, not unseen holdout. |
| Crawl4AI | `unclecode/crawl4ai@862f6bccb9c063f49b9d42701baa0eea17a4993f` | `bench/tests/memory/run_benchmark.py`, `test_stress_sdk.py`, async extraction configurations | Its generator uses random content and external Picsum images. Generate once, hash and reuse. Keep untouched upstream execution separate from a hermetic shared derivative whose images are local and identical for both arms. First run its quick 50-URL/4-session profile, then 100-URL/8-session profile if resources permit. Preserve original metrics alongside common external instrumentation. |
| Firecrawl | `firecrawl/firecrawl@51bdd34f1ae5983dde2fedb66a867e048d0886d5` | Public API/test-site fixtures; `.github/workflows/scrape-evals.yml` dispatches to `firecrawl/scrape-evals`; production workflow requires secret eval endpoint/key | The separate scrape-evals repo returns unauthenticated 404. Its workflow requires organisation membership and a PAT. Record restricted benchmark access; do not claim that a substitute reproduces it. Use runnable public fixtures and declare shared extensions separately. |
| Maxun | `getmaxun/maxun@5b946a3d7c0676e53da92900c311e5ab21af4772` | No benchmark/eval/fixture path found in the full recursive tree scan; inspect core dependencies and documented robots before concluding absence | Reproduce documented scrape/extract/pagination workflows using shared local fixtures. Label these newly authored conformance tests; do not invent an official Maxun score. |
| Steel | `steel-dev/steel-browser@2b41124d8e2953b0afe355c534e3c9aa71edae26` | API quick actions for scrape, screenshot and PDF; session/CDP workflow; local API/UI Docker deployment | Steel is a browser API and session service, so it is applicable to dynamic/browser and operation tracks, not a raw SERP-parser comparison. Use the same local dynamic fixture, viewport, readiness and output checks. A Steel server/container and browser are required for a timed run. |

Primary evidence URLs use `https://github.com/<repo>/blob/<commit>/<path>`. Tree snapshots were fetched from GitHub's API; inspect the actual pinned files before implementing an adapter. The supplied OpenAlternative pages are discovery links, not benchmark authorities.

## Test tracks

| ID | Job and output contract | Applicable peers | Quality and completion | Performance scope |
|---|---|---|---|---|
| T1 | Saved HTML → main content Markdown | Firecrawl converter, Crawl4AI extraction, Maxun extraction where exposed | Required content precision/recall, heading/list/code/table structure, resolved link fidelity; empty/error outcomes | One process per arm, startup excluded only in a separately labelled warm conversion track; CPU/RSS measured |
| T2 | Local HTTP corpus → usable documents | Crawl4AI, Firecrawl self-hosted, Maxun | Exact expected document coverage and content checks; redirects, errors, duplicates retained | Whole request/job latency; 1, 4 and 8 concurrent jobs; full stack process-tree/cgroup memory |
| T3 | Dynamic page/workflow → required final content | Crawl4AI, Maxun, Firecrawl browser/actions, Steel | JS-created content, click, pagination, wait, session continuity; each capability separately tested | Browser startup cold track and persistent-browser warm track; same viewport, readiness and assets |
| T4 | HTML → structured records | Maxun, Crawl4AI, Firecrawl | Schema validity, field precision/recall, exact numeric/date values, missing/null distinction | Deterministic selector track separate from LLM extraction; same model/version/prompt/budget for LLM comparison |
| T5 | Saved SERP → normalized search results | OpenSERP | All upstream engine fixtures, expected URLs/titles/ranks, block/no-result cases | Parser-only exact bytes; no browser or network advantage mixed into parser rates |
| T6 | Live query → search results | OpenSERP; other peers only if configured | Same engines, query, locale, top-k, timestamp window; result validity and honest error classification | Same egress, concurrency 1, interleaved tool order; stop on rate limits and honour Retry-After |
| T7 | Crawl/site map and repeated retrieval | Crawl4AI, Maxun, Firecrawl | Discovered/fetched URL set, scope/depth/robots, dedupe, recovery; freshness explicit | Equal max pages/depth/rate/concurrency; cache-cold and cache-warm results separated |
| T8 | Product coverage and operation | All, on applicable capabilities | APIs, deployment, workflow creation, scheduling/webhooks, session support, provenance; evidence per feature | Setup time and operator actions separately from runtime; no UI superiority inferred from CLI timings |

Earlier Heritrix, Wayback, Common Crawl and WeasyPrint/PDF tracks remain in the marketing demo pack. They are separate acquisition/rendering jobs, not replacements for T1–T8.

### Steel amendment

Steel's pinned repository describes a browser API with session management,
Puppeteer/CDP compatibility, and quick actions for scrape, screenshot and PDF.
The amendment therefore adds Steel only to T3 and T8. It does not turn a browser
session service into a content-conversion or SERP-parser peer. The matched Steel
fixture must run against a local server with the same Chromium executable,
viewport, readiness condition, asset bytes and cold/warm policy used by the
other browser arms. If the server cannot be built or started, the row is
`BLOCKED`, not a Webfold win.

### Frozen decision rules for revision 1

Required comparisons are all applicable cells in T1–T8 above. An agent must name the exact subcases before timing. A missing supported adapter or failed product feature remains visible; it cannot be dropped from the matrix.

| Track | Primary quality gate | Preselected performance metric |
|---|---|---|
| T1 | At least 0.98 macro content-token F1 on independent gold, all required structural/link checks; where no valid gold exists report quality UNMEASURED and no win | Median paired per-document conversion latency |
| T2 | All known required local documents returned correctly; upstream-only smoke content checks cannot establish broader quality | Correct completed documents per wall second for the whole job |
| T3 | Exact final state/content for every declared workflow; timeout/error is failure | Median paired workflow completion latency |
| T4 | 100% schema validity, at least 0.99 field precision and recall, all declared numeric/date sentinels exact | Median paired extraction latency |
| T5 | All upstream parser assertions and required normalized fields correct, including block/empty classification | Median paired fixture parsing latency |
| T6 | Result schema/URLs valid, at least baseline completion; relevance UNMEASURED without independent human labels | Median paired query completion latency, with timeout/failure rates beside it |
| T7 | Exact expected in-scope URL set and all declared freshness/recovery checks | Correct completed documents per wall second for the whole job |
| T8 | Each capability proven by an actual acceptance case; source-only is unverified | No aggregate runtime winner; report setup/operator effort separately |

A performance WIN requires both the quality gate and a paired 95% interval beyond the preregistered 10% advantage threshold on that track's primary metric. Resample independent cases or independent whole-job blocks; never repetitions as new documents. If sample size, quality or interval is insufficient, label DIRECTIONAL or INCONCLUSIVE. Median/p95/throughput secondary observations cannot replace the preselected metric after seeing results. Strict all-axis dominance also requires the other axes in the release gate to pass.

### Parity amendment: SERP and dynamic workflow contracts

Webfold now implements the two previously missing apples-to-apples boundaries.
The SERP contract is engine-neutral (`rank`, `absolute_rank`, `url`, `title`,
`snippet`, `ad`) with `results`, `empty`, `captcha`, and `blocked`
classifications. The dynamic workflow contract accepts Maxun's `where`/`what`
shape as well as a compact `steps` shape and supports navigation, selector
clicks, waits, JavaScript evaluation, and structured extraction. Both CLI and
MCP entrypoints use these same Rust implementations. The saved OpenSERP oracle
is now 19/19 exact; the local Maxun-shaped click/extract workflow is 5/5 exact.
Those are conformance results. Parser-only peer timing, browser process-tree
accounting, independent holdouts, and whole-stack cost remain separate gates.

## Equal playing field

1. Pin all revisions, dependency lockfiles, browser versions and binary/container digests. Webfold's current standalone dependency build issue must be disclosed; a Fold sibling build gets its own source label.
2. Save a corpus manifest with input hashes, expected outputs, fixture origins and licences. Freeze it and the metric configuration before timed runs. Separate upstream regression cases, development cases and held-out cases; do not optimise against held-out labels. Final unseen cases are opened once per declared release. After inspection they become regression data; further fixes need fresh heldout data to support generalisation claims.
3. Both arms receive identical bytes for offline tracks and identical local URLs/assets for HTTP tracks. Treat captured/live and static/JS cases as distinct strata. Gold content cannot come from either competitor's output.
4. Use the same declared hardware, CPU affinity/cgroup quota and memory cap. Run arms sequentially in alternating/randomised order; never run competing timing jobs or builds simultaneously. CPU count and concurrency are different settings.
5. Declare cold startup, warm process, cache state, retries, timeouts, redirects, browser readiness, resource blocking and output-writing boundaries. Include every required subprocess/service in whole-stack measurements. Parent RSS alone is insufficient for a browser/server stack.
6. Use release Rust, locked Go/Node/Python dependencies and the upstream recommended production configuration. Default and tuned tracks are separate; both receive the same tuning opportunity. An adapter may translate transport/schema, not replace the product's extraction/parser with a rival implementation.
7. LLM calls, proxies, residential egress and paid APIs are optional separate tracks. Never use undisclosed paid services or asymmetric credentials as a performance advantage. Token/cost figures require actual recorded usage; no cost-per-document inference from runtime alone.
8. Keep failed, timed-out, blocked and empty attempts in the denominator. Report completion rate and quality before throughput. Retries count toward latency/resources. Missing dependencies are BLOCKED; supported-but-wrong results are FAIL.
9. For small regression corpora report exact case counts and per-case results. For performance, target five independent alternating blocks after one declared warm-up, with per-document samples. A smoke/one-run result cannot establish significance. Any intervals must resample independent documents/jobs, not pretend repeated executions are new documents.
10. Publish median/p95 latency, qualified throughput (correct completed documents/s), peak full-stack memory, CPU time, output bytes and actual monetary cost where observable. Report per-stratum and paired results; do not divide unmatched extrema.
11. Predefine practical targets: quality/completion no worse; at least 10% lower median/p95 latency or 10% higher qualified throughput, outside measured noise, for a performance-win label. Memory/cost improvements require separate evidence. These are engineering targets, not promised outcomes.
12. Optimisation follows a recorded baseline. A change must improve development cases, pass existing tests, and then run once on the frozen final holdout. Regression sets can be repeated but do not remain unseen. Preserve before/after source and scores. Three failed approaches stop that line of work and produce a located boundary, per workspace rules.

## Execution and ownership

M0 — root writes this protocol and collects upstream source evidence; Astra verifies fairness, metric validity and boundaries. Freeze the reviewed revision before worker execution.

M1 — non-Astra worker A: Crawl4AI upstream reproduction and shared HTTP/content adapter. Worker B: OpenSERP upstream fixture reproduction and Webfold parser evaluation. Worker C: Firecrawl public test-site/evaluation access and Maxun workflow adapter. Root owns shared result schema, runner integration, timing scheduling and Operately project updates. Workers own disjoint files and isolated environments. Each submits a source-grounded run recipe before heavyweight setup. Upstream installs are task-local; preserve existing services and dirty worktrees.

M2 — prepare fixtures/dependencies in parallel, then serialise timed benchmark runs through the root coordinator. First reproduce peer tests, then run Webfold under the same job contract. Do not stop at proposed scripts if prerequisites are available.

M3 — record capability gaps and actual losses; make bounded Webfold fixes on development cases. Changes use existing Fold primitives and relevant source/proof anchors. Python is measurement/orchestration glue; Webfold product computation stays in Rust. Freeze a new revision and repeat affected comparisons, preserving the baseline.

M4 — Astra reviews raw evidence, implementation and claims. Root produces `RESULTS.md`, machine-readable records, reproducible commands, failure ledger, seven selected recording scenarios, and bounded marketing wording. Each Operately milestone has acceptance evidence and remaining blockers.

Initial resource limit: at most three setup workers, one timing worker, 8 concurrent crawl jobs, 4 CPUs/4 GiB per whole-stack arm when the host can enforce that limit, and 8 GiB additional local artifacts. Host currently has about 18 GiB free. If a recommended stack cannot fit, report its required resources and run the matched profile on an appropriate host; do not handicap one arm and declare victory.

## Operately project payload

Title: **Webfold competitive benchmarks and parity**. Description: reproduce available upstream benchmarks, define equal task contracts, measure Webfold against Maxun/OpenSERP/Crawl4AI/Firecrawl/Steel, fix measured gaps, and publish verifiable results. Status: planning until M0 review passes. Milestones: M0 protocol; M1 upstream inventory/adapters; M2 matched baseline; M3 gap fixes; M4 verified scorecard/demos. The user has authorised creating this project and plan; no separate posting approval is needed.

Connection state: the configured Operately endpoint is `https://projects.tas.twn.network/mcp`, but its tools are not exposed in this session. A newer-protocol initialize request succeeded; direct tool-list requests failed. Further direct probes stopped under the workspace three-attempt rule. Project creation is pending a working MCP session. This does not block local review or benchmark execution.
