# One native View target per operator

Run the browser locally with exactly one trusted operator per process. The CLI, loopback HTTP listener and stdio MCP use the same LocalBrowser and LivePage. The hosted website_audit protocol uses the same LivePage in an isolated process and has a smaller operation set.

| Interface | Start | Request |
| --- | --- | --- |
| CLI | `webfold headless session` | One JSON object per line |
| Local API | `webfold headless api 17864` | POST /v1/browser with JSON and the bearer token |
| MCP | `webfold-mcp` | tools/call webfold_browser with JSON arguments |

For the loopback API, supply a dedicated randomly generated WEBFOLD_BROWSER_TOKEN of at least 32 ASCII characters in the process environment. The server binds to IPv4 loopback only. Never expose the port externally or share the token. It grants control of the operator's browser and access to the configured profile. The separate search API does not mount these handlers. Use a different process and profile for each operator. The hosted service must use the isolated worker and its tenant checks.

For persistence set WEBFOLD_PROFILE_DIR and WEBFOLD_PROFILE_SEED before starting. Preserve the seed in the operator secret store. Use a different WEBFOLD_KLEIS_SEED and the existing WEBFOLD_KLEIS_DIR for named credentials configured via login-put. Treat the process and its outputs as private. Never put passwords in fill, command arguments, benchmark receipts or logs. Use login with a credential name and set its check_url to a page requiring authentication. An authenticated result is heuristic. Independently check protected content or a server-side outcome before relying on it.

```jsonl
{"action":"open","url":"https://example.com/login","selector":"form"}
{"action":"login","credential":"example"}
{"action":"observe"}
{"action":"viewport","width":390,"height":844}
{"action":"wait","selector":"#orders","timeout_ms":5000}
{"action":"click_element","selector":"#orders"}
{"action":"audit"}
{"action":"close"}
```

The same profile may be reopened after the process stops. This restores persisted browser data, including cookies and local storage. It does not resume JavaScript heaps, live tabs or in-flight transactions. Closing a target does not log out of the site. Do not replay a write with an unknown outcome.

## Scoring and replay

The local /v1/eval POST route and webfold_eval MCP tool accept the same inline JSON. Use operation search, show or gaps with query, replay or cite with receipt, or score or diff with left and right JSONL strings. The HTTP body limit is one MiB for evaluation and 8 KiB for browser actions. The CLI also supports file inputs.

```sh
webfold eval score labels.jsonl predictions.jsonl > candidate.jsonl
webfold eval diff baseline.jsonl candidate.jsonl
webfold eval lexbench RUN/run_manifest.json RUN/results.jsonl
node scoring.mjs
node lexbench.mjs RUN
```

Use distinct sample IDs. For exact structured projections supply id, case and expected on the label side and id and actual on the prediction side. Arrays preserve order and repetitions. A missing key differs from an explicit null. For WF-026 provide series, year, unit and value on each side with absolute_tolerance on the label. For WF-028 and WF-032 provide aliases on the label, answer on the prediction, and page (one-based) and region (normalised left, top, right, bottom) on both. Minimum intersection over union is 0.5. WF-032 also requires matching row, header and zoom. Use a separate sample per zoom. These are Webfold projection tests. They do not run an upstream model or prove dataset accuracy.

The scorer locks the exact label bytes. Missing predictions fail and unexpected or duplicate identifiers invalidate a run. The diff rejects different label digests. The Lexbench reader checks one run and binary, no fallback, versions and unique attempts 1–3. The first line gives aggregate results. Subsequent lines enumerate exceptions. The Node wrapper exits nonzero on a failed gate and tests duplicate, missing, mixed binary and fallback controls. regressions.jsonl covers the three historical cases alone.

## Cross-repository protocol test

Build the view_contract_worker example with default features. In the SaaS repository, from tools/website-audit-contract-fixture, set WEBFOLD_ISOLATED_BROWSER to its absolute path and run `cargo test --test view -- --ignored`. This example serves one controlled loopback page for a fixed fixture name. Never use it as a production launcher. It exercises the API adapter, worker protocol, target and access checks independently of deployment.

## 2 January 2027 fixture results

The final candidate in final.jsonl also ran session.mjs and boundary.mjs. The six profile transitions in sessions.jsonl passed including CLI → HTTP, HTTP → MCP and MCP → CLI. Each trial registers a synthetic fixture credential, waits for hydration, checks responsive visibility at 390 and 1440 CSS pixels, fills and selects a variant, captures PNG, signs in and checks the protected route. A new process opens the same sealed profile, checks both local storage and the authenticated page, signs out and checks loss of access. The loopback HTTP client also checks unauthorised rejection and catalogue access.

The four trials in boundary.jsonl varied the hydration timer from 0 to 2,000 ms. Each covered click was refused, the page still reported zero effects, and a click after dismissal produced exactly one effect. These checks exercise a specific layout and do not establish general stacking-context support.

The separate login-mfa harness passed 49 checks. The API adapter test passed against the real worker frame loop with viewport resizing, cross-workspace denial, a verified authorised click, an audit and close. The synthetic protocol and schema suite separately passed 12 checks.
