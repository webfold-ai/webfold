# Native View checks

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

The JSONL registry in src/evaluation contains 32 versioned designs, 19 P0. Catalogue entries remain designs until all their acceptance criteria are verified. The menu fixture covers parts of the journey. Offline replay checks captured DOM, fixture identity, row, quote and typed answer. It does not authenticate the producer. On 2027-01-02 three captures each rejected all eight mutations. Both local clients passed delayed fetch, selector timeout, fill, select, click, screenshot and a second process reading saved storage. The separate login-mfa fixture passed 49 checks including XHR and fetch sign-in.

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

Candidate SHA-256 e58b90791e8c1b972d3a86cecfc99ec3e5629032172c5d0375ee184a31ef2558. This small fixture cannot establish general website compatibility or performance parity.
