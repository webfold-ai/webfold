# Lighthouse 13.6.0 engine reference (for a Rust re-implementation)

Source root: `/tmp/claude-0/-home-user/0512be1d-602f-547c-8bf3-6b63d2d16cbb/scratchpad/incumbent-src/lighthouse`. All paths below are relative to that root. Everything was read as text; nothing was built or run.

**Important gap.** The Lantern simulator, the Lantern metric coefficients, the throttling preset constants (`Lantern.Simulation.Constants.throttling`), the insight models and their titles, the network analyzer, and the trace-engine processing all come from the npm package `@paulirish/trace_engine` (pinned at 0.0.69 in `yarn.lock`). That package is not on disk (no `node_modules`). `core/lib/lantern/lantern.js` is a re-export (`export * from '@paulirish/trace_engine/models/trace/lantern/lantern.js'`). The Lantern section below therefore documents the Lighthouse side only, and marks every missing constant or formula as "not on disk".

**Ambiguity.** `core/config/default-config.js` lists audits in two ways: (a) the `audits:` array of file paths, which the loader resolves to `core/audits/<path>.js`, and (b) `categories.*.auditRefs`, which use the audit `meta.id`. Paths and ids differ (for example `accessibility/accesskeys` has id `accesskeys`, and `metrics/interactive` has id `interactive`). All 162 paths map to unique ids, and every id in the category refs maps back to one path.

## Categories

Source: `core/config/default-config.js` lines 414-661 (`categories`), group titles lines 331-413 (`groups`). Five categories are defined: `performance`, `accessibility`, `best-practices`, `seo`, `agentic-browsing`. `agentic-browsing` has `categoryScoreDisplayMode: 'fraction'` (line 650). The `hidden` group (line 411-412) holds audits that are in the LHR but not displayed.

Three audit ids appear in two categories. The table in each category lists every ref; the duplicates are `cumulative-layout-shift` (performance weight 25, agentic-browsing weight 1), `document-title` (accessibility weight 7, seo weight 1), and `image-alt` (accessibility weight 10, seo weight 1).

Category titles and descriptions come from the `UIStrings` block (lines 13-123). The `categories` object also accepts `supportedModes` (navigation, timespan, snapshot): performance supports all three; accessibility, seo and agentic-browsing support navigation and snapshot; best-practices supports navigation, timespan and snapshot.

Group ids (line 331 onwards): `metrics`, `insights`, `diagnostics`, `a11y-best-practices`, `a11y-color-contrast`, `a11y-names-labels`, `a11y-navigation`, `a11y-aria`, `a11y-language`, `a11y-audio-video`, `a11y-tables-lists`, `seo-mobile`, `seo-content`, `seo-crawl`, `best-practices-trust-safety`, `best-practices-ux`, `best-practices-browser-compat`, `best-practices-general`, `webmcp`, `agent-accessibility`, `agent-discoverability`, `hidden`.

auditRefs in each category, with weight and group (copied from the config):

### `performance` (title "Performance"), 50 auditRefs

| auditRef id | weight | group |
|---|---|---|
| `first-contentful-paint` | 10 | metrics |
| `largest-contentful-paint` | 25 | metrics |
| `total-blocking-time` | 30 | metrics |
| `cumulative-layout-shift` | 25 | metrics |
| `speed-index` | 10 | metrics |
| `interaction-to-next-paint` | 0 | metrics |
| `cache-insight` | 0 | insights |
| `cls-culprits-insight` | 0 | insights |
| `document-latency-insight` | 0 | insights |
| `dom-size-insight` | 0 | insights |
| `duplicated-javascript-insight` | 0 | insights |
| `font-display-insight` | 0 | insights |
| `forced-reflow-insight` | 0 | insights |
| `image-delivery-insight` | 0 | insights |
| `inp-breakdown-insight` | 0 | insights |
| `lcp-breakdown-insight` | 0 | insights |
| `lcp-discovery-insight` | 0 | insights |
| `legacy-javascript-insight` | 0 | insights |
| `modern-http-insight` | 0 | insights |
| `network-dependency-tree-insight` | 0 | insights |
| `render-blocking-insight` | 0 | insights |
| `third-parties-insight` | 0 | insights |
| `viewport-insight` | 0 | insights |
| `interactive` | 0 | hidden |
| `max-potential-fid` | 0 | hidden |
| `unminified-css` | 0 | diagnostics |
| `unminified-javascript` | 0 | diagnostics |
| `unused-css-rules` | 0 | diagnostics |
| `unused-javascript` | 0 | diagnostics |
| `total-byte-weight` | 0 | diagnostics |
| `user-timings` | 0 | diagnostics |
| `bootup-time` | 0 | diagnostics |
| `mainthread-work-breakdown` | 0 | diagnostics |
| `long-tasks` | 0 | diagnostics |
| `non-composited-animations` | 0 | diagnostics |
| `unsized-images` | 0 | diagnostics |
| `bf-cache` | 0 | diagnostics |
| `network-requests` | 0 | hidden |
| `network-rtt` | 0 | hidden |
| `network-server-latency` | 0 | hidden |
| `main-thread-tasks` | 0 | hidden |
| `diagnostics` | 0 | hidden |
| `metrics` | 0 | hidden |
| `screenshot-thumbnails` | 0 | hidden |
| `final-screenshot` | 0 | hidden |
| `script-treemap-data` | 0 | hidden |
| `resource-summary` | 0 | hidden |
| `redirects` | 0 | hidden |
| `server-response-time` | 0 | hidden |
| `layout-shifts` | 0 | hidden |

### `accessibility` (title "Accessibility"), 76 auditRefs

| auditRef id | weight | group |
|---|---|---|
| `accesskeys` | 7 | a11y-navigation |
| `aria-allowed-attr` | 10 | a11y-aria |
| `aria-command-name` | 7 | a11y-aria |
| `aria-conditional-attr` | 7 | a11y-aria |
| `aria-deprecated-role` | 1 | a11y-aria |
| `aria-dialog-name` | 7 | a11y-aria |
| `aria-hidden-body` | 10 | a11y-aria |
| `aria-hidden-focus` | 7 | a11y-aria |
| `aria-input-field-name` | 7 | a11y-aria |
| `aria-meter-name` | 7 | a11y-aria |
| `aria-progressbar-name` | 7 | a11y-aria |
| `aria-prohibited-attr` | 7 | a11y-aria |
| `aria-required-attr` | 10 | a11y-aria |
| `aria-required-children` | 10 | a11y-aria |
| `aria-required-parent` | 10 | a11y-aria |
| `aria-roles` | 10 | a11y-aria |
| `aria-text` | 7 | a11y-aria |
| `aria-toggle-field-name` | 7 | a11y-aria |
| `aria-tooltip-name` | 7 | a11y-aria |
| `aria-treeitem-name` | 7 | a11y-aria |
| `aria-valid-attr-value` | 10 | a11y-aria |
| `aria-valid-attr` | 10 | a11y-aria |
| `button-name` | 10 | a11y-names-labels |
| `bypass` | 7 | a11y-navigation |
| `color-contrast` | 7 | a11y-color-contrast |
| `definition-list` | 7 | a11y-tables-lists |
| `dlitem` | 7 | a11y-tables-lists |
| `document-title` | 7 | a11y-names-labels |
| `duplicate-id-aria` | 10 | a11y-aria |
| `form-field-multiple-labels` | 3 | a11y-names-labels |
| `frame-title` | 7 | a11y-names-labels |
| `heading-order` | 3 | a11y-navigation |
| `html-has-lang` | 7 | a11y-language |
| `html-lang-valid` | 7 | a11y-language |
| `html-xml-lang-mismatch` | 3 | a11y-language |
| `image-alt` | 10 | a11y-names-labels |
| `input-button-name` | 10 | a11y-names-labels |
| `input-image-alt` | 10 | a11y-names-labels |
| `label` | 10 | a11y-names-labels |
| `link-in-text-block` | 7 | a11y-color-contrast |
| `link-name` | 7 | a11y-names-labels |
| `list` | 7 | a11y-tables-lists |
| `listitem` | 7 | a11y-tables-lists |
| `meta-refresh` | 10 | a11y-best-practices |
| `meta-viewport` | 10 | a11y-best-practices |
| `object-alt` | 7 | a11y-names-labels |
| `select-name` | 10 | a11y-names-labels |
| `skip-link` | 3 | a11y-names-labels |
| `tabindex` | 7 | a11y-navigation |
| `target-size` | 7 | a11y-best-practices |
| `td-headers-attr` | 7 | a11y-tables-lists |
| `th-has-data-cells` | 7 | a11y-tables-lists |
| `valid-lang` | 7 | a11y-language |
| `video-caption` | 10 | a11y-audio-video |
| `landmark-one-main` | 3 | a11y-best-practices |
| `autocomplete-valid` | 1 | a11y-best-practices |
| `presentation-role-conflict` | 1 | a11y-best-practices |
| `svg-img-alt` | 1 | a11y-best-practices |
| `focusable-controls` | 0 | - |
| `interactive-element-affordance` | 0 | - |
| `logical-tab-order` | 0 | - |
| `visual-order-follows-dom` | 0 | - |
| `focus-traps` | 0 | - |
| `managed-focus` | 0 | - |
| `use-landmarks` | 0 | - |
| `offscreen-content-hidden` | 0 | - |
| `custom-controls-labels` | 0 | - |
| `custom-controls-roles` | 0 | - |
| `table-duplicate-name` | 0 | a11y-best-practices |
| `empty-heading` | 0 | a11y-best-practices |
| `aria-allowed-role` | 0 | a11y-best-practices |
| `image-redundant-alt` | 0 | a11y-names-labels |
| `identical-links-same-purpose` | 0 | a11y-best-practices |
| `label-content-name-mismatch` | 0 | hidden |
| `table-fake-caption` | 0 | hidden |
| `td-has-header` | 0 | hidden |

### `best-practices` (title "Best Practices"), 21 auditRefs

| auditRef id | weight | group |
|---|---|---|
| `is-on-https` | 5 | best-practices-trust-safety |
| `redirects-http` | 1 | best-practices-trust-safety |
| `geolocation-on-start` | 1 | best-practices-trust-safety |
| `notification-on-start` | 1 | best-practices-trust-safety |
| `csp-xss` | 0 | best-practices-trust-safety |
| `has-hsts` | 0 | best-practices-trust-safety |
| `origin-isolation` | 0 | best-practices-trust-safety |
| `clickjacking-mitigation` | 0 | best-practices-trust-safety |
| `trusted-types-xss` | 0 | best-practices-trust-safety |
| `paste-preventing-inputs` | 3 | best-practices-ux |
| `image-aspect-ratio` | 1 | best-practices-ux |
| `image-size-responsive` | 1 | best-practices-ux |
| `doctype` | 1 | best-practices-browser-compat |
| `charset` | 1 | best-practices-browser-compat |
| `baseline` | 0 | best-practices-browser-compat |
| `js-libraries` | 0 | best-practices-general |
| `deprecations` | 5 | best-practices-general |
| `third-party-cookies` | 5 | best-practices-general |
| `errors-in-console` | 1 | best-practices-general |
| `valid-source-maps` | 0 | best-practices-general |
| `inspector-issues` | 1 | best-practices-general |

### `seo` (title "SEO"), 11 auditRefs

| auditRef id | weight | group |
|---|---|---|
| `is-crawlable` | 93 / 23 | seo-crawl |
| `document-title` | 1 | seo-content |
| `meta-description` | 1 | seo-content |
| `http-status-code` | 1 | seo-crawl |
| `link-text` | 1 | seo-content |
| `crawlable-anchors` | 1 | seo-crawl |
| `robots-txt` | 1 | seo-crawl |
| `image-alt` | 1 | seo-content |
| `hreflang` | 1 | seo-content |
| `canonical` | 1 | seo-content |
| `structured-data` | 0 | - |

### `agentic-browsing` (title "Agentic Browsing"), 7 auditRefs

| auditRef id | weight | group |
|---|---|---|
| `agent-accessibility-tree` | 1 | agent-accessibility |
| `webmcp-form-coverage` | 1 | webmcp |
| `webmcp-registered-tools` | 1 | webmcp |
| `webmcp-schema-validity` | 1 | webmcp |
| `cumulative-layout-shift` | 1 | - |
| `llms-txt` | 1 | agent-discoverability |
| `ard-schema` | 1 | agent-discoverability |



## Scoring

**Log-normal score for a numeric metric** (`core/audits/audit.js` `computeLogNormalScore` -> `shared/util.js` lines 425-434 -> `shared/statistics.js` lines 49-84 `getLogNormalScore({median, p10}, value)`):

1. Reject bad control points: throw if `median <= 0`, `p10 <= 0`, or `p10 >= median`.
2. If `value <= 0`, return `1`.
3. `INVERSE_ERFC_ONE_FIFTH = 0.9061938024368232` (closest double to erfc^-1(1/5)).
4. `xLogRatio = ln(max(MIN_VALUE, value / median))`; `p10LogRatio = -ln(max(MIN_VALUE, p10 / median))`.
5. `standardizedX = xLogRatio * INVERSE_ERFC_ONE_FIFTH / p10LogRatio`.
6. `complementaryPercentile = (1 - erf(standardizedX)) / 2`.
7. Clamp by band:
   - `value <= p10`: `max(0.9, min(1, cp))` (passing band, [0.9, 1]).
   - `p10 < value <= median`: `max(0.5, min(0.8999999999999999, cp))` (average band, [0.5, 0.9)).
   - `value > median`: `max(0, min(0.4999999999999999, cp))` (failing band, [0, 0.5)).

Check: at `value = p10`, `standardizedX = -0.9061938`, so `cp = 0.9`; at `value = median`, `cp = 0.5`. So p10 maps to 0.9 and median maps to 0.5 exactly.

`erf` is the Abramowitz and Stegun 7.1.26 approximation (`shared/statistics.js` lines 20-33): `t = 1/(1 + p*x)` with `p = 0.3275911`, polynomial coefficients `a1 = 0.254829592, a2 = -0.284496736, a3 = 1.421413741, a4 = -1.453152027, a5 = 1.061405429`, and `erf(x) = sign(x) * (1 - t*(a1 + t*(a2 + t*(a3 + t*(a4 + t*a5)))) * exp(-x*x))`.

**Boost and rounding** (`shared/util.js` lines 425-434): if `percentile > 0.9`, then `percentile += 0.05 * (percentile - 0.9)`. The result is `Math.floor(percentile * 100) / 100`. So scores are truncated to two decimals, not rounded.

**Binary audits**: the audit returns `score` directly, normally `Number(condition)` (1 pass, 0 fail). `Audit.generateAuditResult` (`core/audits/audit.js`) defaults to `binary` when `meta.scoreDisplayMode` is absent.

**Informative**: `_normalizeAuditScore` returns `1` for any informative result (`core/audits/audit.js`). The category code then gives it weight 0.

**Manual and notApplicable**: `_normalizeAuditScore` returns `null`. In `core/scoring.js`, items whose stored `scoreDisplayMode` is `notApplicable`, `informative` or `manual` get their weight forced to 0.

**metricSavings** (`Audit.generateAuditResult`): let `score` be the audit's own score. Then:
- if `score >= 0.9`, the result is `1`;
- else if any metricSavings value is truthy, the result is `0`;
- else the result is `0.5`.

Metric savings are first quantized (`Audit._quantizeMetricSavings`): negatives clamp to 0, then round to multiples of 50 ms for FCP, LCP, INP and TBT, and 0.001 for CLS.

**Score normalisation** (`_normalizeAuditScore`): scores for binary, numeric and metricSavings must be finite and in [0, 1]. They are rounded to two decimals with `Math.round(score*100)/100`. Out-of-range values throw.

**Display title**: if `meta.failureTitle` exists and the score is below 0.9, the failure title is shown instead of the pass title.

**Category score** (`core/scoring.js`):
- `scoreAllCategories` copies each auditRef, sets its weight to 0 when the audit result's `scoreDisplayMode` is `notApplicable`, `informative` or `manual`, and then computes the mean.
- `arithmeticMean(items)`: filter to `weight > 0`; return `null` if any remaining item's score is `null`; otherwise `clamp2(sum(score*weight) / sum(weight) || 0)`, where `clamp2(v) = Math.round(v*100)/100`.

**Score bands** (`shared/util.js` lines 13-18): `PASS_THRESHOLD = 0.9` gives label `pass`; `AVERAGE` has `minScore 0.5` and label `average`; below 0.5 is `fail`.

**Scoring modes excluded from category means**: `notApplicable`, `informative`, `manual` (`core/scoring.js`). `error` results carry `errorMessage` and `score: null`, which makes the category mean null if they carry weight.

## Performance metrics

Default options are in each audit's `defaultOptions()`. Values are `p10 / median` in milliseconds unless the unit is noted.

Mode selection: `Metric.compute_` (`core/computed/metrics/metric.js`) switches on `settings.throttlingMethod`. `simulate` calls `computeSimulatedMetric` and requires `gatherMode === 'navigation'`. `provided` and `devtools` call `computeObservedMetric`. The default is `simulate` (`core/config/constants.js` `defaultSettings.throttlingMethod`).

| Metric | Definition | Mobile p10 / median | Desktop p10 / median | Category weight (performance) | Source of value |
|---|---|---|---|---|---|
| FCP | First Contentful Paint | 1800 / 3000 | 934 / 1600 | 10 | Simulated: `LanternFirstContentfulPaint`. Observed: `processedNavigation.timings.firstContentfulPaint` (`core/computed/metrics/first-contentful-paint.js`). |
| LCP | Largest Contentful Paint | 2500 / 4000 | 1200 / 2400 | 25 | Simulated: `LanternLargestContentfulPaint`. Observed: trace. |
| TBT | Total Blocking Time, sum of blocking time after FCP | 200 / 600 | 150 / 350 | 30 | Simulated: `LanternTotalBlockingTime` (extras: FCP and TTI results). Observed: trace. Returns N/A when `gatherMode` is `timespan` and `throttlingMethod` is `simulate` (`core/audits/metrics/total-blocking-time.js`). |
| CLS | Cumulative Layout Shift (unitless) | 0.1 / 0.25 | 0.1 / 0.25 (flat) | 25 | Trace only (`core/computed/metrics/cumulative-layout-shift.js`). `options.p10`/`options.median` are flat. |
| Speed Index | Visual progress integral (ms) | 3387 / 5800 | 1311 / 2300 | 10 | Simulated: `LanternSpeedIndex` (extras: observed Speedline SI and FCP result). Observed: Speedline. |
| TTI (`interactive`) | Time to Interactive | 3785 / 7300 | 2468 / 4500 | 0 (hidden group) | Simulated: `LanternInteractive` (extra: LCP result). |
| INP (`interaction-to-next-paint`) | Worst interaction latency (ms) | 200 / 500 (flat) | 200 / 500 (flat) | 0 (metrics group) | Trace responsiveness (`core/computed/metrics/responsiveness.js`). N/A under simulate or when no interaction exists. |
| TTFB | Time to First Byte | Not an audit in the default config and not in any category. Computed in `core/computed/metrics/time-to-first-byte.js`. | | none | See below. |
| Max Potential FID | Longest task after FCP (ms) | 130 / 250 (flat) | 130 / 250 (flat) | 0 (hidden group) | Simulated: `LanternMaxPotentialFID`. Observed: trace. |

Notes:
- `interaction-to-next-paint` is in the performance category with weight 0 and group `metrics`. It is therefore displayed but does not change the performance score.
- TTFB has no audit and no category. The computed metric is used by insights and the LCP breakdown. Its simulated formula (`computeSimulatedMetric` in `core/computed/metrics/time-to-first-byte.js`) is:
  - `roundTrips = 2`; add 1 if the protocol does not start with `h3` (TCP); add 1 if the scheme is `https`.
  - `estimatedTTFB = rttMs * roundTrips + serverResponseTimeByOrigin[origin]`, where `rttMs` defaults to `throttling.mobileSlow4G.rttMs`.
  - `timing = max(observedTTFB, estimatedTTFB)`.
  - Observed TTFB (`computeObservedMetric`) is the LCP breakdown TTFB subpart when available, else `calculateDocFirstByteTs(request) - navigation.ts`.
- The scoring formula is shared by all numeric metrics; see Scoring above.

## Lantern

Status: **the simulator is not on disk.** `core/lib/lantern/lantern.js` only re-exports `@paulirish/trace_engine`. This section covers the Lighthouse wrappers that are on disk, and states clearly where the external code is needed.

### Lighthouse-side pipeline (on disk)

1. **Inputs**: `DevtoolsLog` (network records), `Trace` (main-thread events), `GatherContext.gatherMode`, `settings`.
2. **Network records**: `NetworkRecords.request(devtoolsLog)` (`core/computed/network-records.js`).
3. **Page dependency graph** (`core/computed/page-dependency-graph.js`):
   - Default path (`fromTrace: false`): filter out `data:` URLs, map each record with `NetworkRequest.asLanternNetworkRequest`, and call `Lantern.Graph.PageDependencyGraph.createGraph(mainThreadEvents, lanternRequests, URL)`. The graph builder is external.
   - Trace path (`fromTrace: true`): `Lantern.TraceEngineComputationData.createNetworkRequests` and `.createGraph`.
   - Selection in `core/computed/metrics/lantern-metric.js` `getComputationDataParams`: the env var `INTERNAL_LANTERN_USE_TRACE` selects the trace path; otherwise the devtools-log path is used.
4. **Network analysis** (`core/computed/network-analysis.js`): `Lantern.Core.NetworkAnalyzer.analyze(records)` returns `{throughput, rtt, additionalRttByOrigin, serverResponseTimeByOrigin}`. Fallback when analysis is null: `throughput: 0`, `rtt: Infinity`, two empty maps (with an error log). The analyzer is external.
5. **Load simulator** (`core/computed/load-simulator.js`): `throttling = {...throttling.mobileSlow4G, ...settings.throttling}` when `settings.throttling` is set, else `undefined`. Then `Lantern.Simulation.Simulator.createSimulator({...settings, throttling, networkAnalysis})`. The simulator class is external.
6. **Metric wrappers** (`core/computed/metrics/lantern-*.js`): each extends a `Lantern.Metrics.<Name>` class, calls `getComputationDataParams`, then `this.compute(params, extras)`. Errors pass through `lanternErrorAdapter`, which maps `LanternError` codes to `LighthouseError`. Extras per metric:
   - Speed Index: `observedSpeedIndex` from `Speedline` plus `fcpResult`.
   - TBT: `fcpResult` and `interactiveResult`.
   - TTI: `lcpResult`.
   - FCP, LCP, Max Potential FID: their own FCP or LCP extras as in each file.
   - Lantern metrics only support `gatherMode === 'navigation'` (`lantern-metric.js` throws otherwise).
7. **Result object**: the metric classes return a `LanternMetric` result that includes `timing` and `optimisticGraph` (the graphs used for savings). The optimistic and pessimistic timings and their blend are computed in the external `Lantern.Metrics` code.

### Byte-efficiency savings (on disk, `core/audits/byte-efficiency/byte-efficiency-audit.js`)

- `computeWasteWithGraph(results, graph, simulator, {label, providedWastedBytesByUrl})`:
  1. `before = simulator.simulate(graph)`.
  2. For each network node whose URL has wasted bytes: `transferSize = max(original - wastedBytes, 0)`.
  3. `after = simulator.simulate(graph)`.
  4. Restore the original transfer sizes.
  5. `savings = max(before.timeInMs - after.timeInMs, 0)`, rounded to the nearest 10 ms.
- `createAuditProduct` (navigation): `FCP` savings use the optimistic FCP graph. `LCP` savings are `max(LCP graph savings, LCP-record savings)`, where the LCP record savings are `simulator.computeWastedMsFromWastedBytes(lcpResult.wastedBytes)`.
- Non-navigation: `wastedMs = simulator.computeWastedMsFromWastedBytes(wastedBytes)`.
- Timespan with no transferred bytes: N/A with score 1.
- Overall score: `score = results.length ? 0 : 1`, then the metricSavings coercion.

### Constants (on disk)

Source: `docs/throttling.md` lines 22-27 and 46-48, and `core/config/constants.js`.

| Setting | Mobile (default) | Desktop |
|---|---|---|
| Simulated network (`throttling`, TCP RTT) | 150 ms RTT, 1638.4 Kbps throughput (docs say "Slow 4G", 1.6 Mbps down / 750 Kbps up) | 40 ms RTT, 10240 Kbps throughput |
| Simulated CPU (`cpuSlowdownMultiplier`) | 4 | 1 |
| DevTools throttling (`devtools` method): HTTP latency (`requestLatencyMs`) | 562.5 ms | 0 |
| DevTools throttling: download / upload | 1474.56 Kbps / 675 Kbps | 0 / 0 |
| DevTools throttling: CPU | 4x (`Emulation.setCPUThrottlingRate`) | 1x |

Confirmation: `core/test/results/sample_v2.json` `configSettings.throttling` (a devtools mobile run) holds `rttMs 150`, `throughputKbps 1638.4`, `requestLatencyMs 562.5`, `downloadThroughputKbps 1474.56`, `uploadThroughputKbps 675`, `cpuSlowdownMultiplier 4`.

Caveat: `docs/throttling.md` says these figures are "defined in the Lighthouse constants", but the code reads `Lantern.Simulation.Constants.throttling` from `@paulirish/trace_engine` (`core/config/constants.js` line 10). The file in this repo therefore does not define them. Treat the doc values as the documented defaults, not as the code's source of truth.

Other on-disk constants in `core/config/constants.js`:
- `defaultSettings`: `formFactor: 'mobile'`, `throttlingMethod: 'simulate'`, `maxWaitForFcp: 30000`, `maxWaitForLoad: 45000`, `pauseAfterFcpMs: 1000`, `pauseAfterLoadMs: 1000`, `networkQuietThresholdMs: 1000`, `cpuQuietThresholdMs: 1000`.
- `nonSimulatedSettingsOverrides` (used when throttling is not simulated): `pauseAfterFcpMs`, `pauseAfterLoadMs`, `networkQuietThresholdMs` and `cpuQuietThresholdMs` are all `5250`.
- Mobile emulation: 412 x 823, deviceScaleFactor 1.75, mobile true (Moto G Power 2022 user agent).
- Desktop emulation: 1350 x 940, deviceScaleFactor 1, mobile false.

### Not on disk (must come from `@paulirish/trace_engine`)

- The simulator loop (connection pool, TCP and TLS round trips, RTT and throughput use per request, CPU slowdown per cpu node, node start and end timing).
- The page dependency graph builder (node types, edge rules).
- The optimistic and pessimistic graph construction, and the coefficients that blend them for FCP, LCP, SI, TBT, and TTI.
- `Lantern.Core.NetworkAnalyzer` (RTT and throughput estimation).
- `docs/lantern.md` gives accuracy statistics only (for example FCP Spearman rho 0.811 against default Lighthouse, MAPE 23.1%), not the algorithm.

## Artifacts

Source: `core/config/default-config.js` lines 130-165 (`artifacts`). Gatherer files are under `core/gather/gatherers/`. "Protocol" gives the CDP domains found in the gatherer file. "In-page" means the gatherer runs a script with `executionContext.evaluate`.

| Artifact | Holds | How it is gathered |
|---|---|---|
| DevtoolsLog | Ordered log of DevTools protocol messages (network and page events) | `devtools-log.js`: Page.enable; log captured by the driver |
| Trace | Chrome trace events (devtools.timeline, blink.console) | `trace.js`: Tracing.start, Tracing.end, Tracing.tracingComplete, IO.read |
| RobotsTxt | robots.txt status, body, and validation input | `seo/robots-txt.js`: fetched from origin |
| WebMCP | WebMCP tools registered on the page | `webmcp.js`: WebMCP.enable, WebMCP.toolsAdded, WebMCP.toolsRemoved |
| WebMcpSchemaIssues | WebMCP schema issues | `webmcp-schema.js`: Audits.enable, Audits.issueAdded |
| LlmsTxt | llms.txt fetch result | `agentic/llms-txt.js`: fetched from origin |
| AgentResourceDiscovery | Agent resource discovery document | `agentic/ard.js`: in-page |
| Accessibility | axe-core results: violations, incomplete, notApplicable | `accessibility.js`: in-page axe run |
| AnchorElements | Anchors with href, rel, attributes, listeners | `anchor-elements.js`: DOM.getDocument, DOMDebugger.getEventListeners |
| ConsoleMessages | Console and violation log entries | `console-messages.js`: Log.enable, Log.entryAdded, Log.startViolationsReport, Runtime.consoleAPICalled |
| CSSUsage | Rule usage per stylesheet | `css-usage.js`: CSS.startRuleUsageTracking, CSS.stopRuleUsageTracking |
| Doctype | Doctype name, public and system IDs, compat mode | `dobetterweb/doctype.js`: in-page |
| Inputs | Inputs and paste-prevention flags | `inputs.js`: in-page |
| IFrameElements | iframe elements | `iframe-elements.js`: in-page |
| ImageElements | Images with natural and client sizes, computed styles, network URL | `image-elements.js`: DOM.getDocument, CSS.getMatchedStylesForNode |
| InspectorIssues | DevTools issues (mixed content, cookies, CSP, ads, quirks) | `inspector-issues.js`: Audits.enable, Audits.issueAdded |
| JsUsage | JS function coverage | `js-usage.js`: Profiler.startPreciseCoverage, Profiler.takePreciseCoverage |
| LinkElements | link elements (rel, hreflang, canonical) | `link-elements.js`: in-page |
| MainDocumentContent | Main document HTML | `main-document-content.js` |
| MetaElements | meta elements | `meta-elements.js`: in-page |
| NetworkUserAgent | User agent used in network requests | `network-user-agent.js`: Network.requestWillBeSent |
| Scripts | Parsed scripts (id, URL, source) | `scripts.js`: Debugger.enable, Debugger.scriptParsed, Debugger.getScriptSource |
| SourceMaps | Source maps for scripts | `source-maps.js` |
| Stacks | Detected JS and other stacks | `stacks.js`: in-page |
| Stylesheets | Stylesheet headers and text | `stylesheets.js`: CSS.enable, CSS.styleSheetAdded, CSS.getStyleSheetText |
| TraceElements | Elements associated with trace events (LCP, shifts, animations) | `trace-elements.js`: Animation.enable, Animation.animationStarted, plus trace association |
| ViewportDimensions | Layout viewport and window sizes | `viewport-dimensions.js`: in-page |
| FullPageScreenshot | Full-page screenshot | `full-page-screenshot.js`: Page.getLayoutMetrics, Emulation.setDeviceMetricsOverride, Page.captureScreenshot |
| BFCacheFailures | back/forward cache failure reasons | `bf-cache-failures.js`: Page.navigate, Page.getNavigationHistory, Page.navigateToHistoryEntry, Page.backForwardCacheNotUsed (performs navigations, so it runs last) |

Gatherer order: `FullPageScreenshot` runs after all node analysis, and `BFCacheFailures` runs last (config comments, lines 161-164).

## Opportunities and diagnostics

Each opportunity audit returns `displayValue`, `numericValue` (ms), `details` of type `opportunity` with `overallSavingsMs` and `overallSavingsBytes`, and `metricSavings`. The score is `results.length ? 0 : 1`, then the metricSavings coercion.

- **unused-javascript** (`byte-efficiency/unused-javascript.js`): for each script, `wastedBytes = round(compressionRatio * unusedJsSummary.wastedBytes)`. Items with `wastedBytes <= 20 * 1024` (`UNUSED_BYTES_IGNORE_THRESHOLD`) are dropped. Bundle source breakdown keeps sources with at least 512 bytes unused (`UNUSED_BYTES_IGNORE_BUNDLE_SOURCE_THRESHOLD`).
- **unused-css-rules** (`byte-efficiency/unused-css-rules.js`): keep stylesheets with `wastedBytes > 10 * 1024` (`IGNORE_THRESHOLD_IN_BYTES`).
- **unminified-javascript** (`byte-efficiency/unminified-javascript.js`): `wastedBytes = round(totalBytes * wastedRatio)`. Skip scripts with `wastedPercent < 10` or `wastedBytes < 2048`.
- **unminified-css** (`byte-efficiency/unminified-css.js`): same as JS with `wastedPercent < 5` and `wastedBytes < 2048`.
- **total-byte-weight** (`byte-efficiency/total-byte-weight.js`): numeric, not a savings audit. Score is log-normal over total transfer bytes (p10 2667*1024, median 4000*1024). The top 10 requests are listed.
- **Savings** for all byte-efficiency audits come from the simulator (see Lantern). Savings are `wastedMs` for the numeric value.
- **server-response-time** (`server-response-time.js`): pass is the `DocumentLatency` insight checklist item `serverResponseIsFast` (trace_engine, external). The displayed savings are `max(responseTime - TARGET_MS, 0)` with `TARGET_MS = 100`.
- **redirects** (`redirects.js`): sums per-redirect `wastedMs` (simulated under `simulate`); score 0 if any redirect row exists.
- **bootup-time** (`bootup-time.js`): per-URL scripting time with `thresholdInMs = 50` (`defaultOptions`); `totalBootupTime` is the displayed value.
- **mainthread-work-breakdown** (`mainthread-work-breakdown.js`): main-thread time per task group, multiplied by the CPU slowdown under `simulate`.
- **layout-shifts** (`layout-shifts.js`): lists shifts from root causes; `MAX_LAYOUT_SHIFTS = 15`.
- **unsized-images**, **image-aspect-ratio**, **image-size-responsive**: binary tests (see the TSV for details).
- **Insights** (`core/audits/insights/*.js`): `adaptInsightToAuditProduct` takes `insights.model[insightName]` from trace_engine. Score 0 for state `fail`, 1 for state `pass`, null otherwise (informative). Savings come from `insight.metricSavings`. The `category` of an insight (INP, CLS, LCP) adds a zero metric adorner. The insight titles, descriptions and thresholds are external.

## Result format

Top-level keys of the LHR (copied from `core/test/results/sample_v2.json`, version 13.6.0): `lighthouseVersion`, `requestedUrl`, `mainDocumentUrl`, `finalDisplayedUrl`, `finalUrl`, `fetchTime`, `gatherMode`, `runWarnings`, `userAgent`, `environment`, `audits`, `configSettings`, `categories`, `categoryGroups`, `stackPacks`, `entities`, `fullPageScreenshot`, `timing`, `i18n`.

Field meaning:
- `lighthouseVersion`: string (`13.6.0`).
- `requestedUrl`, `mainDocumentUrl`, `finalDisplayedUrl`, `finalUrl`: URLs before and after redirects.
- `fetchTime`: ISO timestamp.
- `gatherMode`: `navigation`, `timespan` or `snapshot`.
- `runWarnings`: array of strings.
- `userAgent`: emulated UA.
- `environment`: `{networkUserAgent, hostUserAgent, benchmarkIndex, credits}`.
- `configSettings`: effective settings, including `throttling` (`rttMs`, `throughputKbps`, `requestLatencyMs`, `downloadThroughputKbps`, `uploadThroughputKbps`, `cpuSlowdownMultiplier`), `throttlingMethod`, `formFactor`, `screenEmulation`, `emulatedUserAgent`, and onlyCategories and similar.
- `audits`: map from id to audit result (below).
- `categories`: map from id to `{id, title, score, supportedModes, auditRefs: [{id, weight, group}]}` (keys as in the sample LHR).
- `categoryGroups`: map from group id to `{title, description?}`.
- `stackPacks`, `entities`, `fullPageScreenshot`, `timing`, `i18n`: auxiliary data.

Audit result object (`Audit.generateAuditResult`, `core/audits/audit.js`): `id`, `title`, `description`, `score` (number or null), `scoreDisplayMode`, `numericValue`, `numericUnit` (`millisecond`, `unitless`, `byte`), `displayValue`, `explanation`, `errorMessage`, `errorStack`, `warnings`, `scoringOptions` (`{p10, median}` as used), `metricSavings` (`{FCP, LCP, INP, TBT, CLS}`), `details`, `guidanceLevel`.

Detail types (`core/audits/audit.js`): `table` (headings, items, summary), `opportunity` (headings, items, overallSavingsMs, overallSavingsBytes, sortedBy, skipSumming), `list` (items), `list-section` (title, description, value), `checklist` (items), `node` (lhId, path, selector, boundingRect, snippet, nodeLabel), `snippet` (lines, title, lineMessages, generalMessages, lineCount, node), `source-location` (url, urlProvider, line, column, original), `debugdata` (free-form), `subitems` (items).

## CLI

Source: `cli/cli-flags.js`, `cli/index.js`.

- Output: `--output` choices `json`, `html`, `csv` (line 418; multiple outputs allowed). `--output-path` (stdout, file, or a directory when auditing multiple URLs; line 329-333). HTML and CSV default to a file named after the URL and date.
- Form factor: `--form-factor` choices `mobile`, `desktop` (line 314). `--preset` choices `perf`, `experimental`, `desktop` (line 316).
- Throttling: `--throttling-method` choices `devtools`, `provided`, `simulate` (line 315). Options `throttling.rttMs`, `throttling.throughputKbps`, `throttling.requestLatencyMs` (lines 276-278), `throttling.downloadThroughputKbps`, `throttling.uploadThroughputKbps`, `throttling.cpuSlowdownMultiplier`.
- Screen emulation: `--screenEmulation.{mobile,width,height,deviceScaleFactor,disabled}`, and `--screenEmulation.disabled`. Also `--emulatedUserAgent`.
- Categories and audits: `--only-categories`, `--only-audits`, `--skip-audits`.
- Chrome: `--chrome-flags`, `--port`, `--hostname`, `--preset`.
- Timing: `--max-wait-for-load`, `--gather-mode`, `--audit-mode`, `--disable-storage-reset`, `--disable-full-page-screenshot`, `--ignore-status-code`.
- Logging: `--quiet`, `--verbose`, `--enable-error-reporting`.
- Utility: `--save-assets`, `--list-all-audits`, `--list-trace-categories`, `--list-locales`, `--view`, `--lantern-data-output-path` (line 293).
- Plugins: `--plugins` (line 297-301), loaded via `core/config/config-plugin.js`.
- Budgets: **not present**. A search of `cli/` and `core/config/` for "budget" finds nothing in this version.
- Config: `--config-path`.

## Numbers

Total audit rows in `lighthouse-audits.tsv`: 162 (one per unique audit id; equals the 162 entries of the `audits:` array in `core/config/default-config.js` lines 167-330, and the 162 unique ids in the category auditRefs; 165 refs in total because `cumulative-layout-shift`, `document-title` and `image-alt` appear in two categories each).

| family | rows |
|---|---|
| perf | 50 |
| a11y | 76 |
| content | 5 |
| crawl | 5 |
| links | 4 |
| security | 15 |
| schema | 1 |
| geo | 6 |

| category (primary) | rows |
|---|---|
| performance | 50 |
| accessibility | 76 |
| best-practices | 21 |
| seo | 9 |
| agentic-browsing | 6 |

| scoreDisplayMode | rows |
|---|---|
| numeric | 8 |
| binary | 83 |
| metricSavings | 28 |
| informative | 32 |
| manual | 11 |
| notApplicable | 0 |

Rows with weight > 0 in their primary category: 90.


Mode note: the 17 `insights/*` rows are written as `metricSavings`. Their real mode is dynamic (`core/audits/insights/insight-audit.js` lines 179-186): `metricSavings` when the insight reports savings, `numeric` when it passes or fails without savings, `informative` otherwise. The TSV uses one value per row, so this is a simplification.

Family rule (used for the TSV, see `gen_tsv.py` family()): first the explicit id lists (geo, crawl, content, links, security, schema), then the primary category (accessibility -> a11y, performance -> perf, seo -> content, best-practices -> security). Two consequences: `meta-viewport` and `target-size` are in the accessibility category, so they are `a11y`, not `links`; and `image-alt`, `document-title` are `a11y`, not `content`.

Category-level counts: the `Numbers` table counts each audit once, under its primary category (first category listed in the config). The three duplicated audits are counted under accessibility (`image-alt`, `document-title`) and performance (`cumulative-layout-shift`).
