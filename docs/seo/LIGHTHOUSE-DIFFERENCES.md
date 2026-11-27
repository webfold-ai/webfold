# Lighthouse differences: the disagreeing audits of the heavier fixtures

Source: `webfold-bench/lighthouse-bench/results/2026-11-23-wide`, section 8 (audits where exactly one tool fails). The rows are every (site, audit) pair where the two tools' stored median verdicts differ, recomputed from `results.json` (median score over successful runs, fail below 0.9). Each row was re-run on the current webfold build (`webfold-seo-bench lighthouse`, one run) and compared with Lighthouse 13.6.0's raw result for the same site (`raw/lighthouse/<site>/run1`).

**This analysis is of the 2026-11-23 head.** The current head's aggregate is in
`bench/lighthouse-bench/results/2026-11-27/report.md`: 2,865 decided pairs, 2,817 agreeing (98.3%),
**30 where only Lighthouse fails and 18 where only webfold does, 0 of either in accessibility** (412
of 412 agree). §8 of that report lists the pairs the same way for that run. One row below no longer
reproduces: `a11y-duplicate-aria-id × agent-accessibility-tree` is `informative` for both tools at
the current head, so neither tool fails it (§2 of the 2026-11-27 report).

"Stored" is the verdict in the 2026-11-23 run (webfold / Lighthouse). "Now" is the current build. Status is pass/fail on the current build; "agree" means the two tools now give the same verdict.

## Classes

- **i**: a bug in webfold's audit or artifact, fixed in this work.
- **ii**: a fact webfold does not gather. The gap is recorded and the audit errors with it.
- **iii**: a difference between the two models that is not a bug. The reason is given.
- **U**: not traced. The row is listed with its verdicts; no cause is claimed.

## Counts

Rows: 36. Agree on the current build: 6. Still differ: 30.
By class: i 3, agree 3, ii 2, iii 13, U 15. ("agree" rows are classed by the stored-run change, see their notes.)

| Site | Audit | Stored (WF / LH) | Now WF | Now LH | Status | Class | Cause |
|---|---|---|---|---|---|---|---|
| a11y-duplicate-aria-id | agent-accessibility-tree | WF fail 0.0 LH pass 1 | fail(0.00) | pass(1.00) | differ | U | Not traced in this pass. The stored and current results disagree; the cause was not found. |
| bp-deprecated-api | deprecations | WF fail 0.0 LH pass 1 | fail(0.00) | pass(1.00) | differ | iii | The fixture plants a `document.domain` setter, which webfold reports from its own list. Lighthouse reads Chrome deprecation issues, which headless Chromium does not raise for this page. The README records this as a miss for both tools. |
| bp-geolocation-on-load | geolocation-on-start | WF fail 0.0 LH pass 1 | fail(0.00) | pass(1.00) | differ | iii | The fixture calls getCurrentPosition on load. Lighthouse does not see the request in headless Chromium (README: recorded as a miss); webfold records it in its prelude. |
| heavy-everything | bootup-time | WF pass 1.0 LH fail 0 | fail(0.50) | fail(0.00) | agree | i | Fixed here, same cause (the page runs its long task from `load`). |
| heavy-everything | first-contentful-paint | WF fail 0.71 LH pass 1 | fail(0.71) | pass(1.00) | differ | iii | webfold runs the render-blocking script in its own interpreter, and its parse share (not scaled, see item 2) is in the paint time. Lighthouse parses in V8. Model difference in parse cost. |
| heavy-everything | font-display-insight | WF pass 1.0 LH fail 0.5 | pass(1.00) | fail(0.50) | differ | iii | Lighthouse measures the invisible-text time; webfold judges the declared font-display strategy. Different definitions of the same risk. |
| heavy-everything | image-delivery-insight | WF fail 0.5 LH pass 1 | error | pass(1.00) | differ | ii | webfold lays out only the first 3000 elements (`MAX_ELEMENT_FACTS`), and this page has more, so later images have no displayed size. The audit errors with that gap, which is correct. Raising the cap is a cost decision, not made here. |
| heavy-everything | largest-contentful-paint | WF pass 0.91 LH fail 0.43 | pass(0.91) | fail(0.43) | differ | iii | webfold takes a text LCP as the FCP. Lighthouse waits for the web font the text needs (block period). webfold does not model font-blocked text. |
| heavy-everything | unsized-images | WF pass 1.0 LH fail 0.5 | error | fail(0.50) | differ | ii | Same as image-delivery-insight: displayed sizes stop at the 3000-element layout cap. |
| heavy-everything | unused-css-rules | WF pass 1.0 LH fail 0 | pass(1.00) | fail(0.00) | differ | U | Not traced in this pass. The stored and current results disagree; the cause was not found. |
| heavy-font-no-swap | cache-insight | WF pass 1.0 LH fail 0 | pass(1.00) | fail(0.00) | differ | U | Not traced in this pass. The stored and current results disagree; the cause was not found. |
| heavy-font-no-swap | interactive | WF pass 1.0 LH fail 0.88 | pass(1.00) | fail(0.88) | differ | iii | Font-blocked text: Lighthouse waits for the font (3905 ms), webfold does not model it (630 ms). |
| heavy-font-no-swap | largest-contentful-paint | WF pass 1.0 LH fail 0.52 | pass(1.00) | fail(0.52) | differ | iii | Same as heavy-font-no-swap interactive: text LCP waits for the font in Lighthouse only. |
| heavy-font-no-swap | network-dependency-tree-insight | WF pass 1.0 LH fail 0 | pass(1.00) | fail(0.00) | differ | U | Not traced in this pass. The stored and current results disagree; the cause was not found. |
| heavy-font-swap | cache-insight | WF pass 1.0 LH fail 0.5 | pass(1.00) | fail(0.50) | differ | U | Not traced in this pass. The stored and current results disagree; the cause was not found. |
| heavy-font-swap | network-dependency-tree-insight | WF pass 1.0 LH fail 0 | pass(1.00) | fail(0.00) | differ | U | Not traced in this pass. The stored and current results disagree; the cause was not found. |
| heavy-large-script | interactive | WF fail 0.55 LH pass 1 | fail(0.34) | pass(1.00) | differ | iii | The 1 MB script is parse work, which webfold runs in its own native parser at about 0.8 ms per KB. Item 2 leaves parse unscaled, since the JS index does not measure it. Lighthouse parses this bundle in about 10 ms. Real webfold cost, not a model artefact. |
| heavy-large-script | max-potential-fid | WF fail 0.0 LH pass 0.98 | fail(0.00) | pass(0.98) | differ | iii | Same parse cost as heavy-large-script interactive. |
| heavy-large-script | total-blocking-time | WF fail 0.25 LH pass 1 | fail(0.02) | pass(1.00) | differ | iii | Same parse cost as heavy-large-script interactive. The index calibration applies to execution only, and this page is almost all parse. |
| heavy-layout-shift | cls-culprits-insight | WF pass 1.0 LH fail 0 | fail(0.00) | informative | differ | U | Lighthouse reports this audit as informative in its first run and fail on the three-run median; webfold passes. Not traced. |
| heavy-long-task-1200 | bootup-time | WF pass 1.0 LH fail 0 | fail(0.50) | fail(0.00) | agree | i | Fixed here, same cause as heavy-long-task-400. |
| heavy-long-task-400 | bootup-time | WF pass 1.0 LH fail 0 | fail(0.50) | fail(0.00) | agree | i | Fixed here. The 400 ms task runs in the `load` dispatch, which was recorded as group `other` and so was not counted as scripting. Now scripting, attributed to the document; bootup-time matches (1 run). |
| heavy-redirect-chain | network-dependency-tree-insight | WF pass 1.0 LH fail 0 | pass(1.00) | fail(0.00) | differ | U | Not traced in this pass. The stored and current results disagree; the cause was not found. |
| heavy-request-chain | interactive | WF pass 1.0 LH fail 0.84 | pass(1.00) | fail(0.84) | differ | iii | Chained requests (CSS to font, script to JSON) after first paint. Lighthouse waits on them; webfold takes the text LCP and TTI at the FCP. |
| heavy-request-chain | largest-contentful-paint | WF pass 1.0 LH fail 0.4 | pass(1.00) | fail(0.40) | differ | iii | Same as heavy-request-chain interactive. |
| heavy-second-origin | errors-in-console | WF fail 0.0 LH pass 1 | pass(1.00) | pass(1.00) | agree | agree | Agrees in this build; the stored disagreement is not reproduced. Cause of the change not traced. |
| heavy-second-origin | first-contentful-paint | WF fail 0.86 LH pass 1 | fail(0.89) | pass(1.00) | differ | iii | webfold charges 50 ms per extra origin and its transfer time before paint. Lighthouse simulates the connection differently on loopback. Model difference. |
| heavy-second-origin | unminified-css | WF fail 0.0 LH pass 1 | fail(0.00) | pass(1.00) | differ | U | webfold's estimator is a port of Lighthouse's minification estimator and the thresholds match (10% JS, 5% CSS, 2048 bytes). Webfold reports the waste; Lighthouse reports no items for the same file, so its estimate is below its threshold. The difference is in the content Lighthouse measures, not traced further. |
| heavy-uncompressed-text | unused-css-rules | WF pass 1.0 LH fail 0 | pass(1.00) | fail(0.00) | differ | U | Not traced in this pass. The stored and current results disagree; the cause was not found. |
| perf-large-png-lcp | image-size-responsive | WF pass 1.0 LH fail 0 | pass(1.00) | fail(0.00) | differ | U | Not traced in this pass. The stored and current results disagree; the cause was not found. |
| perf-large-png-lcp | largest-contentful-paint | WF fail 0.82 LH pass 1 | fail(0.82) | pass(1.00) | differ | U | Not traced in this pass. The stored and current results disagree; the cause was not found. |
| perf-parser-blocking-scripts | render-blocking-insight | WF pass 1.0 LH fail 0 | fail(0.50) | fail(0.00) | agree | agree | Agrees in this build (both fail); not reproduced from the stored run. Cause not traced. |
| perf-redirect | network-dependency-tree-insight | WF pass 1.0 LH fail 0 | pass(1.00) | fail(0.00) | differ | U | Not traced in this pass. The stored and current results disagree; the cause was not found. |
| perf-render-blocking-css | render-blocking-insight | WF pass 1.0 LH fail 0 | fail(0.50) | fail(0.00) | agree | agree | Agrees in this build (both fail); not reproduced from the stored run. Cause not traced. |
| perf-render-blocking-css | unused-css-rules | WF pass 1.0 LH fail 0 | pass(1.00) | fail(0.00) | differ | U | Not traced in this pass. The stored and current results disagree; the cause was not found. |
| perf-unminified-js | unminified-javascript | WF fail 0.5 LH pass 1 | fail(0.50) | pass(1.00) | differ | U | webfold's estimator is a port of Lighthouse's minification estimator and the thresholds match (10% JS, 5% CSS, 2048 bytes). Webfold reports the waste; Lighthouse reports no items for the same file, so its estimate is below its threshold. The difference is in the content Lighthouse measures, not traced further. |

## Notes

- The parse finding (heavy-large-script, and the first-contentful-paint and parse rows) is a real cost in webfold: its parser takes about 0.8 ms per KB of function declarations. It is not a model artefact, and the index calibration cannot correct it (see `src/lighthouse/artifacts/scripts.rs`).
- "Now" values come from one run per site, so they are indicative (the stored medians used three).
