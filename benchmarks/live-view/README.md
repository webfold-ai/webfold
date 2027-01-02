# Native View checks

See [operator setup, API and scoring](OPERATOR.md) for the single-operator interfaces and the paired worker test.

Webfold implements CDP. Only the optional four-way comparison launches Chromium as an independent subject. The CLI, local MCP and scoped API worker use the in-process Rust engine. Cubicle provides tenant and remote sandbox infrastructure.

## Local sessions

Start `webfold headless session` and send one JSON object per line. The stdio MCP tool `webfold_browser` accepts the same objects as its arguments. Keep one process per operator. Use an operator-owned WEBFOLD_PROFILE_DIR and the existing sealed profile configuration for restart persistence. An open replaces the current page. A timeout can leave the outcome unknown, so check state before repeating a write.

```jsonl
{"action":"open","url":"https://example.com/","selector":"h1","timeout_ms":5000}
{"action":"observe"}
{"action":"audit"}
{"action":"close"}
```

Login on a local target uses a configured credential name. The hosted website_audit worker has no credential or profile path parameter. It retains a live target for the scoped session lifetime. Worker exit discards that target.

## Reproduce

Set WEBFOLD_BIN and WEBFOLD_MCP to the built executables. Use a current Node with WebSocket. Run from this directory on an isolated host.

```sh
node session.mjs
node replay.mjs
"$WEBFOLD_BIN" eval search hydration
"$WEBFOLD_BIN" eval show WF-004
"$WEBFOLD_BIN" eval gaps extraction
"$WEBFOLD_BIN" eval run menu --allow-loopback > menu.json
"$WEBFOLD_BIN" eval replay menu.json
"$WEBFOLD_BIN" eval cite menu.json
```

The JSONL registry in src/evaluation contains 32 versioned designs, 19 P0. Catalogue entries remain designs until all their acceptance criteria are verified. The menu fixture covers parts of the journey. Offline replay checks captured DOM, fixture identity, row, quote and typed answer. It does not authenticate the producer. On 2027-01-02 three captures each rejected all eight mutations. The CLI, local API and stdio MCP passed delayed fetch, selector timeout, fill, select, click, screenshot and a second process reading saved storage. The separate login-mfa fixture passed 49 checks including XHR and fetch sign-in.

## Matched journey

Also set MOLI_BIN, BLOOD_BIN and CHROMIUM, then run `node journey.mjs`. Ports 19451–19454 must be available. Extra arguments apply only to the reference Chromium process. In the isolated test environment Chromium required --no-sandbox --no-zygote --single-process. Do not use those options for general browsing.

Each trial clears its storage key, waits for delayed JS, clicks a position set by external flex CSS and checks localStorage on the next navigation. Trials share one target per engine. Pass requires every step. baseline.jsonl and final.jsonl retain the individual observations. Timings are diagnostic because the candidate is a debug build and other jobs ran concurrently.

| Engine | Ready | Click | Restored |
| --- | ---: | ---: | ---: |
| Webfold v0.2.0 | 3/3 | 0/3 | 0/3 |
| Webfold View v0.3.0 candidate | 3/3 | 3/3 | 3/3 |
| Moli 1.1.39 | 3/3 | 3/3 | 3/3 |
| Blood Browser 0.1.14 | 3/3 | 3/3 | 3/3 |
| Chromium 158.0.8127.0 | 3/3 | 3/3 | 3/3 |

Candidate SHA-256 62b30a0ae7e73fc401b0ca53a29a2b411eb00969e00345dac9d7a8c98bdd2178. This small fixture cannot establish general website compatibility or performance parity.

# Live View CDP interaction check

Build with `cargo build --locked -p webfold-view --features js-coroutines --example fixture_cdp`.
On a disposable isolated benchmark host, set VIEW_SERVER to the absolute path
of target/debug/examples/fixture_cdp and CHROMIUM to a Chromium executable.
Run `node benchmarks/live-view/probe.mjs` with Node 22 or newer. Additional
arguments are Chromium flags. The fixture server permits loopback only as a
test policy override. Never expose it to other users or production traffic.

The fixture requires a script mutation from SHELL to READY, a real CDP mouse
press/release, a second mutation to CLICKED, and exactly one main-document
request per iteration. Both engines reuse a target. Timings include CDP calls,
DOM polling and the local HTTP server. They exclude process and target creation.

## Local diagnostic run

local.jsonl records all six sequential trials per engine, Webfold first.
The server linked a cached debug webfold-view library from the local checkout
at 4e88dd0d31cc2a354b3ef29e796a04938fe5e0fc (artifact 698986dcebffb6b9).
It exercises the underlying engine and CDP, not the changed LivePage wrapper.
Chromium 158.0.8127.0 ran single-process with no zygote and its internal sandbox
disabled in the isolated test environment for this local HTML only. The harness
defaults retain the sandbox. Earlier attempts had GPU startup errors, timeouts
and stale DOM handles. The final harness retries stale document reads within
the same 18-second limit for both engines. This shared host was under memory
pressure. Results are suitable for functional diagnosis only, with no fleet
or release performance inference.
