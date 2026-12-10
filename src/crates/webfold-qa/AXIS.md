# Native AXIS increment — item134

Operately: `port-netlify-axis-into-3B66Fx8S4GEk8jqUCHNUC`.
Evidence grade: **tested** for the native arithmetic and its pinned-upstream
fixtures listed under [Status](#status) (19 tests in the house build target);
**anchor** for the rest of the upstream contract. No end-to-end parity,
readiness, deployed-journey, performance or licence-closure certification is
claimed.

## Immutable upstream and licence boundary

Inspected upstream: <https://github.com/netlify/axis>, maintained default `main`
resolved to `04d79d72fa2bae8f440f1f1d208b2a20c0e183e5` (commit date
2026-11-18, logo update #77). This is the fixed contract for this task, not a
floating dependency. Immutable source links:

- [README](https://github.com/netlify/axis/blob/04d79d72fa2bae8f440f1f1d208b2a20c0e183e5/README.md)
- [public API](https://github.com/netlify/axis/blob/04d79d72fa2bae8f440f1f1d208b2a20c0e183e5/src/index.ts)
- [actual LICENSE](https://github.com/netlify/axis/blob/04d79d72fa2bae8f440f1f1d208b2a20c0e183e5/LICENSE)

The actual LICENSE reads MIT, Copyright (c) 2026 Netlify; reproduced below.
The recursive tree at this revision contains no NOTICE file. This is an
observation about that tree, not an assurance about all dependencies, brands,
assets, adapters or future revisions. Only the deterministic arithmetic and
aggregation behavior below is translated. No upstream runtime, asset, dependency,
vendor adapter, enterprise or non-OSI code is imported; no JS sidecar or service
is added. Upstream source inspection receipts are retained locally under
`.cache/axis134/upstream/`; those reference files are not runtime dependencies.

## Placement, reuse and exposure

Home authorized additive `src/crates/webfold-qa/src/axis.rs` and exactly one
`pub mod axis;` export in its existing `src/lib.rs`. The increment was written
at `5ba44054` and is rebased onto `2af2a389` (origin/main when the tests ran)
on `yokoszn/native-axis-134`; the rebase was a clean three-file additive diff.
No manifest, lock, pin, root,
shared route/auth seam, existing readiness implementation or held101/117/116/
126/133 path is changed. A filename is not a broader custody grant.

Existing capabilities read directly:

- `webfold-qa` already owns native agent QA (`agent/invariant.rs`,
  `agent/rendered.rs`), evidence certificates, baseline pixel comparison,
  HTML/JUnit/JSON reports, and an LLM gateway. Those are not AXIS scenario
  execution or transcript grading; static readiness is not goal achievement.
- Existing `serde`, `thiserror` and standard-library arithmetic are reused;
  no dependency or Cargo change is needed. The public Rust API is
  `webfold_qa::axis`, compiled through the existing library's module graph.
- `gateway/proxy.rs` is a future judge integration candidate, not called here:
  this increment takes **already judged/classified** observations and never
  invents a transcript, executes an agent or calls a provider.
- `ARCHITECTURE.md` and `docs/INVESTOR_TECHNICAL_PRIMER.md` are absent at this
  base; MAINTAINERS records the architecture deletion. Current extraction
  pipeline and MAINTAINERS were read; old architecture prose is not evidence.

Example caller composition (illustrative, not an executed journey):

```rust
use webfold_qa::axis::{aggregate, composite, Run, DEFAULT_WEIGHTS};
let score = composite([100.0, 80.0, 60.0, 90.0], DEFAULT_WEIGHTS)?;
let result = aggregate(&[Run {
    run_index: 1, axis_score: score, failed: false, withheld: false,
}])?;
assert_eq!(result.representative, Some(0));
```

No new HTTP/CLI route is exposed. Library API exposure is not SaaS exposure.

## Whole fixed-revision contract, retained beyond this increment

The maintained contract is larger than a four-number formula. These obligations
remain in item134; unimplemented rows are not waived by this first slice.

| Maintained area / source | Native increment / remaining gap |
| --- | --- |
| `config/loader.ts`, `validator.ts`: JSON/TS config, profiles, deep overlays, inline/path/glob/remote scenarios, selectors, variants, agent filters and resolved judge weights | Only odd configured run count 1..19 validation; full loader/discovery/validation still pending |
| `types/scenario.ts`, `runner/runner.ts`: prompts, criteria/string judge, scenario/agent matrix, run precedence, run-major scheduling, concurrency, budgets, workspace isolation, retry/failure semantics | No runner implemented; requires native execution authority, limits and exact scenario contract |
| `runner/lifecycle.ts`, artifacts/repo cache: setup/teardown/beforeAll/afterAll scripts, copies, repositories and artifact collection | Pending; do not run shell actions just to mimic upstream |
| `adapters/`, registry, ACP/custom adapters, MCP, skills, sessions, agent naming, token estimation | Pending; existing native tools are candidates, not adapter parity |
| `transcript/`: provider normalization, tool pairing, URL extraction, classification and category tagging | Pending; supplied `Audit` values are already category-selected and carry resolved context bytes |
| `scoring/goal-achievement.ts`: external judge, bounded transcript prompting, string and criterion grade parsing, clamp/round/weighted criterion score | `goal_score` implements the final arithmetic only; no judge/parser/defaulting protocol |
| `scoring/deep-eval.ts`, `judge.ts`, prompt templates, sparse index, speed heuristics, necessity, patterns and response recovery | Pending; callers supply explicit observations, not fabricated defaults for judge failure |
| `scoring/category-score.ts`: context-weighted success/weight/relevance, severity-weighted speed, category weights and log-normal calibration | `category_score` implements default calibration and numerical aggregation on preselected audits; no ID/category join, audit counts/rationales, custom calibration or serialized upstream result schema |
| `scoring/composite.ts`: four weights, nonnegative/sum tolerance, rounded weighted score | `composite`; default [0.4,0.2,0.2,0.2], no renormalization, +/-0.01 tolerance |
| `scoring/index.ts`: orchestration, failed vs withheld results, scoring/report pipeline | No native orchestration; `Run` explicitly carries failure/withheld status, withheld has precedence |
| `scoring/aggregate.ts`: group by scenario/agent identity, stable run ordering, real representative nearest composite median, sample spread, reliability excluding withheld | `aggregate` handles **one caller-selected pair** with stable lowest-run-index ties, real original-slice representative index, rounded composite spread and explicit reliability; multi-pair grouping/report projection pending |
| `baselines/compare.ts`: matched report rows, new scenario accounting, max(1,2 sigma) band, reliability override, dimension/duration/token bands and separate significance | `compare_baseline` handles one matched composite row plus reliability only; no matching/new-row/store/per-metric/significance implementation |
| `baselines/significance.ts`, `metrics.ts`: Welch test, beta/gamma functions, effect sizes, metric sampling | Pending; band verdict must never be labeled statistical significance |
| `baselines/store.ts`, `reports/`: repeat-aware baseline persistence, paths, raw transcripts, JSON manifest/reader, static HTML UI | Pending; existing QA evidence/report types are not a substitute for upstream formats |
| CLI run/reports/baseline/init, terminal UI, failed retry, JSON modes, release/CI/docs surface | Pending; library-only increment, no upstream CLI compatibility claim |

### Admissible inputs and authority

All score-bearing public inputs must be finite. Composite/category/run scores
are checked in their documented domains; weights and baseline sigma are finite
and nonnegative; reliability is 0..1. This deliberately rejects NaN/Infinity and
malformed values that JS number types can carry. Criterion grades are rounded
and clamped to 0..10 as upstream does. Goal weights must be resolved by the
caller; missing criteria must be explicit zero grades. Composite's tolerated
weight-sum drift can yield 101; aggregation intentionally accepts only 0..100
run scores (use normalized weights for that path). No hidden clipping or
renormalization is performed.

Empty goal criteria score zero; empty category audits default to perfect as
upstream does (not an evidence claim). Empty/all-unscored pairs have no spread
or representative. Crashes count against reliability, withheld judgments do
not; the caller must classify them correctly. No score is generated from an
unparseable judge response. Even survivor counts are allowed after crashes;
the representative is a real run, tied toward the lowest run index, retaining
input order on equal indices. Baseline reliability is optional; if either side
records it the unrecorded side defaults to1, matching upstream.

Scoring arithmetic is O(n) time/O(1) auxiliary memory. Pair aggregation is
O(n log n) time/O(n) scratch, bounded by caller slice length, not a network
stream bound. There is no network or filesystem I/O, process execution, secret
access or new SSRF surface in this module. This does not certify the existing
QA dependency closure or add formal kernel proof claims.

## Status

Truth table for the native increment. "Implemented" names the function and its
line in `src/crates/webfold-qa/src/axis.rs`; "fixture" is the test that runs it.
Every green row executed in the house build target on 2026-12-10 with
`cargo test --locked -p webfold-qa --lib axis::tests -- --test-threads=1`
(rustc 1.97.0, Linux x86_64). Three critical invariants were additionally
checked by mutation controls (below); the other green rows are executable
fixtures, not mutation-verified.

| Capability | Implemented (file:line) | Fixture that proves it | Runs green |
| --- | --- | --- | --- |
| Composite weighted score, default weights, nearest-integer rounding | `composite` (axis.rs:31) | `axis_composite_upstream_fixture`, `axis_composite_rounds_and_accepts_weight_tolerance` | yes |
| Weight validation: non-negative, not all zero, sum 1 +/- 0.01, no renormalization | `composite` (axis.rs:31) | `axis_rejects_bad_composite_inputs`, `axis_composite_rounds_and_accepts_weight_tolerance` | yes |
| Goal-achievement weighted criteria, grade rounded and clamped 0..10, empty or zero weight scores 0 | `goal_score` (axis.rs:61) | `axis_goal_weighted_clamped_and_empty`, `axis_upstream_shaped_scenario_pipeline` | yes |
| Category dimensions: context-weighted success/weight/relevance, severity-weighted speed, environment/service versus agent weights, empty audits default perfect | `category_score` (axis.rs:130) | `axis_empty_audits_and_category_authority`, `axis_speed_severity_and_context_weighting`, `axis_upstream_shaped_scenario_pipeline` | yes |
| Default log-normal calibration (median 0.5, sigma 0.4), saturation at 0 and 1 | `calibrated` (axis.rs:109) | `axis_empty_audits_and_category_authority`, `axis_upstream_shaped_scenario_pipeline` | yes |
| Run-count domain: odd, 1..=19 | `validate_run_count` (axis.rs:271) | `axis_configured_repeats_are_odd_and_bounded` | yes |
| Repeat partition: scored, agent-failed, judge-withheld; withheld takes precedence | `aggregate` (axis.rs:213) | `axis_crash_vs_withheld_reliability`, `axis_empty_and_unmeasurable_pairs` | yes |
| Repeat statistics: median (even count averages the middles), min, max, mean, sample (n-1) stdev, two-decimal rounding | `aggregate` (axis.rs:213) | `axis_spread_uses_sample_not_population_deviation`, `axis_statistics_match_upstream_aggregate_fixtures` | yes |
| Representative run: nearest composite median, tie to lowest run index, real run for even survivor counts, failed/withheld excluded | `aggregate` (axis.rs:213) | `axis_representative_is_real_median_not_first_or_best`, `axis_even_survivor_tie_uses_lowest_index`, `axis_representative_ignores_failed_and_withheld_runs` | yes |
| Reliability: succeeded / measurable total / withheld | `aggregate` (axis.rs:213) | `axis_crash_vs_withheld_reliability`, `axis_representative_ignores_failed_and_withheld_runs` | yes |
| Baseline band max(1, 2*sigma) and unchanged/improved/regressed verdict | `compare_baseline` (axis.rs:298) | `axis_baseline_noise_fixtures_and_boundaries`, `axis_noise_band_matches_upstream_widths` | yes |
| Reliability drop > 0.01 overrides score movement; an unrecorded side defaults to 1 | `compare_baseline` (axis.rs:298) | `axis_reliability_overrides_score_improvement`, `axis_noise_band_matches_upstream_widths` | yes |
| Finite, bounded public inputs (the Rust contract is stricter than upstream's permissive number types) | `bounded` (axis.rs:22) | `axis_rejects_bad_composite_inputs`, `axis_baseline_rejects_nonfinite_and_invalid_reliability`, `axis_empty_and_unmeasurable_pairs` | yes |

The following Axis capabilities are **NOT-PORTED**. A truthful gap is listed
rather than a false parity claim.

| Capability Axis has that this module does not | Reason |
| --- | --- |
| Config loader/validator beyond run count: JSON/TS config, profiles, deep overlays, inline/path/glob/remote scenarios, selectors, variants, agent filters, resolved judge weights | No config surface is added by this library-only increment; the upstream loader contract is not implemented. |
| Runner: prompt execution, scenario/agent matrix, run precedence and run-major scheduling, concurrency, budgets, workspace isolation, retry/failure semantics | Would execute agents; no native execution authority or enforced limits in this increment. |
| Lifecycle, artifacts and repo cache: setup/teardown/beforeAll/afterAll scripts, copies, repositories, artifact collection | Would run shell actions and manage repositories; not implemented. |
| Adapters, registry, ACP/custom adapters, MCP, skills, sessions, agent naming, token estimation | Existing native tools are candidates, not adapter parity; none is ported here. |
| Transcript normalization: provider normalization, tool pairing, URL extraction, classification and category tagging | The API accepts already classified audits; there is no transcript parser. |
| Judge and prompt pipeline: external judge call, bounded transcript prompting, string and criterion grade parsing/defaulting, deep-eval, sparse index, speed heuristics, necessity generation, patterns, response recovery | No judge or provider integration; `goal_score` is the arithmetic only. |
| Category orchestration: audit/category join by id, interactionCount, auditedCount, audits and necessity result objects, custom calibration, serialized upstream result schema | Callers preselect audits and supply necessity; only the default calibration and the numeric aggregation are ported. |
| Composite/index orchestration and the scoring/report pipeline | No orchestration layer; `composite` is one pure function. |
| Multi-pair grouping (`pairKey`, `groupRunsByPair`, `aggregateByPair`) and report projection | `aggregate` handles one caller-selected pair. |
| Full baseline comparison: matched report rows, new-scenario accounting, per-metric/duration/token bands, stored reliability, separate significance | `compare_baseline` compares one matched composite row with an optional sigma and reliability pair. |
| Welch t-test, beta/gamma functions, effect sizes, metric sampling | Not ported; the band verdict is never labelled statistical significance. |
| Baseline store and reports: repeat-aware persistence, paths, raw transcripts, JSON manifest/reader, static HTML UI | Existing QA report types are not a substitute for upstream formats. |
| CLI, terminal UI, failed retry, JSON modes, release/CI/docs surface | Library-only increment; no upstream CLI compatibility claim. |
| `ScoreSpread.n` and `representativeRunIndex` fields | `Aggregate` returns the representative as an index into the caller's original slice (evidence preserving) and omits `n`; `reliability.succeeded` carries the count. A documented representation gap, not a parity claim. |

## Focused gate and negative controls

Counts on the exact candidate source (house build target, 2026-12-10):

| Checkpoint | Written | Run | Passed | Command |
| --- | --- | --- | --- | --- |
| Original increment, before this pass | 14 | 0 | 0 | never executed |
| Original increment, first execution | 14 | 14 | 14 | `cargo test --locked -p webfold-qa --lib axis::tests -- --test-threads=1` |
| After five parity fixtures and the clippy fix | 19 | 19 | 19 | same |
| Whole crate | 168 | 168 | 168 | `cargo test --locked -p webfold-qa` |
| Clippy, all targets | - | - | clean | `cargo clippy --locked -p webfold-qa --all-targets -- -D warnings` |

The five added parity fixtures are `axis_composite_rounds_and_accepts_weight_tolerance`,
`axis_statistics_match_upstream_aggregate_fixtures`,
`axis_representative_ignores_failed_and_withheld_runs`,
`axis_noise_band_matches_upstream_widths` and
`axis_upstream_shaped_scenario_pipeline`. Their expected numbers were derived by
reading the pinned upstream source and unit tests listed above; no upstream JS
program was executed. One clippy finding was fixed: `count % 2 == 0` became
`count.is_multiple_of(2)` in `validate_run_count`.

Negative mutation controls ran in the disposable house checkout. Each mutation
was applied to `axis.rs` alone, the named fixture was run, and the exact clean
bytes were restored afterwards.

| Mutation | Required red | Observed |
| --- | --- | --- |
| Reverse the representative distance comparison `<` to `>` | `axis_representative_is_real_median_not_first_or_best` fails, not a compile error | FAILED: 0 passed, 1 failed; `Some(0)` versus `Some(2)`; exit 101 |
| Set the baseline band floor from 1 to 0 | `axis_baseline_noise_fixtures_and_boundaries` fails | FAILED: 0 passed, 1 failed; `Regressed` versus `Unchanged`; exit 101 |
| Count withheld runs in reliability's denominator | `axis_crash_vs_withheld_reliability` fails | FAILED: 0 passed, 1 failed; total 3 versus 2; exit 101 |
| Restore the clean source | 19 passed | bytes identical (`sha256 ee8670d6518d6baad3a9e573e54497ebb40dc4f6e0ade507ca5b56edb964bac7`); 19 passed |

These are source-level mutation controls, not a differential execution of the
upstream JS program. Repository aggregate fmt/clippy/test/proof gates and a real
exposed agent/doc scenario remain separate acceptance obligations; the remaining
item134 contracts are listed as NOT-PORTED above. No deployed journey or
readiness evidence exists for this increment.

## Retained MIT notice

MIT License

Copyright (c) 2026 Netlify

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
