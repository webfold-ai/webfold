# webfold vs Moli: same-harness CDP client comparison

Comparison of the Playwright and Puppeteer client batteries used by webfold's CDP matrix (`src/compat/gen_matrix.mjs`). The webfold column is a fresh run on 2026-10-15 against the release build; the Moli column is the result recorded earlier, next to it.

## Read this first: what was and was not run

- **webfold: run 2026-10-15, release build.** Both batteries were run unmodified against `webfold headless serve` using the release binary built from source commit `f98fb93` (the G6 bindings revision, round 4): `target/release/webfold`, sha256 `5a9b7171c64f63dd6cc6df29c74ea56fa3d001aef21b25851e722f5052e7d50f`, built with `cargo build --release --locked --bin webfold` (CARGO_TARGET_DIR outside the worktree). The Playwright battery, with the `exposeFunction` step, runs 40 / 40 on this build; the full matrix is `node src/compat/gen_matrix.mjs --bin <that binary> --label after`, recorded in `docs/CDP-CONFORMANCE.md`. The full matrix for the same binary is in `docs/CDP-CONFORMANCE.md` (its header records the commit, the sha256 and the profile).
- **Moli: not re-run here. The Moli column is the result recorded earlier** (Moli 1.1.16, batteries run on the earlier date recorded in the git history of this file). Moli is not available in this container, so it could not be run again for this comparison.
- **Puppeteer is not a like-for-like total for webfold.** The webfold Puppeteer battery stops at its `newPage` step, because `newPage` sends `Audits.enable`, which this build refuses with JSON-RPC -32601 (see G5 in `docs/DOD-REGISTER.md`). Its remaining operations are not run, so the webfold total is 2 of 3 steps; the Moli total is 15 of 18 operations.
- **Not run:** the raw `src/compat/cdp_probe.py` probe (it is in the matrix, not in this table), the trace proxy per-method table (it is in `docs/CDP-CONFORMANCE.md`), and `moli serve --layout`. An attempt at a layout-mode supplementary run was denied by the environment's permission classifier and was not retried.

## Totals

| Client | webfold (2026-10-15, release, run here) | Moli 1.1.16 (recorded earlier, not re-run) |
|---|---|---|
| Playwright `src/compat/parity.mjs` | 40 / 40 | 35 / 40 |
| Puppeteer `src/compat/puppeteer_parity.mjs` | 2 / 3 steps (stops at `newPage`) | 15 / 18 |

### Playwright operations (side by side)

| Operation | webfold (2026-10-15, run here) | Moli 1.1.16 (recorded earlier) | Moli failure detail |
|---|---|---|---|
| connectOverCDP | PASS | PASS |  |
| newPage | PASS | PASS |  |
| goto(waitUntil:'load') | PASS | PASS |  |
| goto(waitUntil:'domcontentloaded') | PASS | PASS |  |
| waitForLoadState('load') | PASS | PASS |  |
| addInitScript runs before page | PASS | PASS |  |
| exposeFunction (Runtime.addBinding) | PASS | PASS |  |
| page.on(console) | PASS | PASS |  |
| setContent | PASS | PASS |  |
| evaluate(1+2) | PASS | PASS |  |
| evaluate(document.title) | PASS | PASS |  |
| title() | PASS | PASS |  |
| evaluate(h1 text) | PASS | PASS |  |
| locator #title textContent | PASS | PASS |  |
| locator a count | PASS | PASS |  |
| locator .row count | PASS | PASS |  |
| locator li:nth-child(2) text | PASS | PASS |  |
| locator.boundingBox | PASS | PASS |  |
| locator.isVisible (visible) | PASS | PASS |  |
| locator.isVisible (display:none) | PASS | PASS |  |
| locator.hover | PASS | FAIL | locator.hover: Timeout 2500ms exceeded. |
| click #btn | PASS | FAIL | page.click: Timeout 2500ms exceeded. |
| out after click | PASS | FAIL | got unclicked |
| fill #inp | PASS | PASS |  |
| input event fired by fill | PASS | PASS |  |
| type #inp | PASS | PASS |  |
| press Backspace | PASS | PASS |  |
| check checkbox | PASS | FAIL | page.check: Timeout 2500ms exceeded. |
| selectOption | PASS | PASS |  |
| Tab moves focus | PASS | PASS |  |
| context.addCookies + cookies() | PASS | PASS |  |
| setExtraHTTPHeaders | PASS | PASS |  |
| page.route fulfill | PASS | PASS |  |
| setViewportSize 800x600 | PASS | PASS |  |
| emulateMedia dark | PASS | PASS |  |
| content() bytes | PASS | PASS |  |
| screenshot bytes | PASS | FAIL | page.screenshot: Protocol error (Page.captureScreenshot): Page.captureScreenshot is not supported: renderer layout is disabled; start Moli with --layo |
| newContext isolates cookies | PASS | PASS |  |
| page.close | PASS | PASS |  |
| browser.close | PASS | PASS |  |
| **Total** | **40 / 40** | **35 / 40** | |

### Puppeteer operations (side by side)

| Operation | webfold (2026-10-15, run here) | Moli 1.1.16 (recorded earlier) | Moli failure detail |
|---|---|---|---|
| puppeteer.connect | PASS | PASS |  |
| newPage | FAIL | PASS |  |
| goto(waitUntil:'load') | not run (battery stops at newPage) | PASS |  |
| evaluate(1+2) | not run (battery stops at newPage) | PASS |  |
| title() | not run (battery stops at newPage) | PASS |  |
| $eval #title textContent | not run (battery stops at newPage) | PASS |  |
| $$ .row count | not run (battery stops at newPage) | PASS |  |
| boundingBox #btn | not run (battery stops at newPage) | PASS |  |
| click #btn | not run (battery stops at newPage) | FAIL | Protocol error (Input.dispatchMouseEvent): Input.dispatchMouseEvent is not supported: coordinate-based mouse input requires layout hit testing; use DO |
| out after click | not run (battery stops at newPage) | FAIL | got unclicked |
| type #inp | not run (battery stops at newPage) | PASS |  |
| keyboard.press Backspace | not run (battery stops at newPage) | PASS |  |
| setViewport 800x600 | not run (battery stops at newPage) | PASS |  |
| setCookie + cookies() | not run (battery stops at newPage) | PASS |  |
| setRequestInterception | not run (battery stops at newPage) | PASS |  |
| content() bytes | not run (battery stops at newPage) | PASS |  |
| screenshot bytes | not run (battery stops at newPage) | FAIL | Protocol error (Page.captureScreenshot): Page.captureScreenshot is not supported: renderer layout is disabled; start Moli with --layout. |
| browser.disconnect | PASS | PASS |  |
| **Total** | **2 / 3 steps** | **15 / 18** | |

## Failures

### Moli (recorded earlier, not re-run)

| Client | Operation | Error |
|---|---|---|
| Playwright | locator.hover | locator.hover: Timeout 2500ms exceeded. |
| Playwright | click #btn | page.click: Timeout 2500ms exceeded. |
| Playwright | out after click | got unclicked |
| Playwright | check checkbox | page.check: Timeout 2500ms exceeded. |
| Playwright | screenshot bytes | page.screenshot: Protocol error (Page.captureScreenshot): Page.captureScreenshot is not supported: renderer layout is disabled; start Moli with --layout. |
| Puppeteer | click #btn | Protocol error (Input.dispatchMouseEvent): Input.dispatchMouseEvent is not supported: coordinate-based mouse input requires layout hit testing; use DOM |
| Puppeteer | out after click | got unclicked |
| Puppeteer | screenshot bytes | Protocol error (Page.captureScreenshot): Page.captureScreenshot is not supported: renderer layout is disabled; start Moli with --layout. |

### webfold (run 2026-10-15)

| Client | Operation | Error |
|---|---|---|
| Playwright | none: all 40 operations pass | |
| Puppeteer | newPage | Protocol error (Audits.enable): Audits.enable is not supported by webfold's CDP subset |

## Exact commands

Moli install and server (recorded earlier; Moli 1.1.16, sha256 `ab31bbd79289fc6217ccdc82cf373d30a7150c66b35be6843236f90fdec17ebd`). Not re-run for this comparison:

```sh
curl -sSL -o moli-installer.sh https://github.com/lexmount/moli/releases/latest/download/moli-installer.sh
sh moli-installer.sh            # installs /root/.local/bin/moli
moli --version                  # moli 1.1.16
moli serve --host 127.0.0.1 --port 9222
```

webfold build and server (2026-10-15, source commit `f98fb93`):

```sh
CARGO_TARGET_DIR=/home/user/wf-build/target cargo build --release --locked --bin webfold
/home/user/wf-build/target/release/webfold headless serve 9334 &
cd compat && python3 -m http.server 8099 --bind 127.0.0.1 &
```

Batteries against webfold (the same server was used for both):

```sh
cd compat
WS=ws://127.0.0.1:9334 URL=http://127.0.0.1:8099/test.html node parity.mjs
WS=ws://127.0.0.1:9334 URL=http://127.0.0.1:8099/test.html node puppeteer_parity.mjs
```

Full matrix (fresh server and trace proxy per client, writes `docs/CDP-CONFORMANCE.md`), run from the worktree at `f98fb93` with `src/compat/node_modules` linked to the installed `playwright-core`, `puppeteer-core` and `ws`:

```sh
node src/compat/gen_matrix.mjs --bin /home/user/wf-build/target/release/webfold --profile "release (cargo build --release --locked --bin webfold)" --label after --out-md docs/CDP-CONFORMANCE.md --out-json docs/cdp-conformance.json
```

## Caveats

- The batteries are client-side only. Each row is one client operation's outcome, not a per-method CDP classification. A PASS means the operation completed for that client; it does not establish Chrome parity.
- Moli's own error messages name `--layout` as the mode needed for coordinate mouse input and screenshots (`Input.dispatchMouseEvent`, `Page.captureScreenshot`). Those rows are FAIL in default mode and were not re-run in layout mode here.
- The webfold numbers describe source commit `f98fb93` (the binary's tree), not the earlier commits `bec453b`, `bbc2d3a` or `3d3e694`; the matrix doc records that commit as its source for the run. The round-3 build (`bec453b`) also passed the Playwright battery at 40 / 40; this run is the round-4 build.
- The webfold `exposeFunction` PASS is a round trip to the client callback. On the real Playwright path the client's `deliverBindingResult` arrives as a serialized object (`{o: [{k, v}]}`), which the server decodes, so the outstanding `(name, seq)` call is settled once: a second delivery, or one for a call never made, is a TypeError. A live Playwright 1.61.1 probe of the earlier build (`bbc2d3a`) showed both deliveries answered without an exception; the round-3 build (`bec453b`) passes the same `exposeFunction` step of the battery (40 / 40). The page-side promise of the call still never settles (the engine has no promises).
- Out of scope of the binding model (`MoliSpec.Binding`): `Runtime.disable` answers -32601 and never resets the binding state; the fake isolated worlds share the engine's globals, so a binding scoped to the utility world is unreachable from a utility-world evaluation (Puppeteer's aria selectors). Both are stated in the matrix notes.
- The webfold Puppeteer battery does not reach its other operations; they are not run, not passed.
- `src/compat/gen_matrix.mjs` drives webfold only: it spawns `<bin> headless serve <port>`, which is a webfold command line.
- Binding argument values (rounds 3 and 4): a computed argument is evaluated as the page evaluates it, including a page read such as `document.title` or `window.innerWidth` and a page global's kind (`window.g = "5"` stays a string, `null` and `undefined` stay distinct), and a call whose argument cannot be evaluated throws a TypeError on a binding route. The limits (a fractional literal, a call inside an argument) are stated in the matrix notes (`docs/CDP-CONFORMANCE.md`, Notes).
