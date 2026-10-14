# webfold vs Moli: same-harness CDP client comparison

Comparison of the Playwright and Puppeteer client batteries used by webfold's CDP matrix (`compat/gen_matrix.mjs`), run against Moli, next to the webfold results already recorded in `docs/CDP-CONFORMANCE.md`.

## Read this first: what was and was not run

- **Moli: run here.** Both batteries were run unmodified against `moli serve` (default mode, no `--layout`) on 127.0.0.1:9222.
- **webfold: not re-run.** The `webfold` release binary could not be built in this container (see "webfold build failure" below). The webfold column is copied from the committed `docs/CDP-CONFORMANCE.md` (its header records source commit `b52fbb1a8d01f8f2b3a0eb5967dd829dde8cc7f4`, debug build, measured on that commit). It is a recorded result, not a result of this comparison.
- **Not run:** the raw `compat/cdp_probe.py` probe, the trace proxy, and the per-method table (the proxy and the `webfold headless serve` invocation are webfold-specific; Moli was not put through them).
- **Not run:** `moli serve --layout`. An attempt at a layout-mode supplementary run was denied by the environment's permission classifier and was not retried.

## Totals

| Client | webfold (recorded) | Moli (run here) |
|---|---|---|
| Playwright `compat/parity.mjs` | 39 / 40 | 35 / 40 |
| Puppeteer `compat/puppeteer_parity.mjs` | 18 / 18 | 15 / 18 |

### Playwright operations (side by side)

| Operation | webfold (recorded, not re-run) | Moli 1.1.16 (run here) | Moli failure detail |
|---|---|---|---|
| connectOverCDP | PASS | PASS |  |
| newPage | PASS | PASS |  |
| goto(waitUntil:'load') | PASS | PASS |  |
| goto(waitUntil:'domcontentloaded') | PASS | PASS |  |
| waitForLoadState('load') | PASS | PASS |  |
| addInitScript runs before page | PASS | PASS |  |
| exposeFunction (Runtime.addBinding) | FAIL | PASS |  |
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
| **Total** | **39 / 40** | **35 / 40** | |

### Puppeteer operations (side by side)

| Operation | webfold (recorded, not re-run) | Moli 1.1.16 (run here) | Moli failure detail |
|---|---|---|---|
| puppeteer.connect | PASS | PASS |  |
| newPage | PASS | PASS |  |
| goto(waitUntil:'load') | PASS | PASS |  |
| evaluate(1+2) | PASS | PASS |  |
| title() | PASS | PASS |  |
| $eval #title textContent | PASS | PASS |  |
| $$ .row count | PASS | PASS |  |
| boundingBox #btn | PASS | PASS |  |
| click #btn | PASS | FAIL | Protocol error (Input.dispatchMouseEvent): Input.dispatchMouseEvent is not supported: coordinate-based mouse input requires layout hit testing; use DO |
| out after click | PASS | FAIL | got unclicked |
| type #inp | PASS | PASS |  |
| keyboard.press Backspace | PASS | PASS |  |
| setViewport 800x600 | PASS | PASS |  |
| setCookie + cookies() | PASS | PASS |  |
| setRequestInterception | PASS | PASS |  |
| content() bytes | PASS | PASS |  |
| screenshot bytes | PASS | FAIL | Protocol error (Page.captureScreenshot): Page.captureScreenshot is not supported: renderer layout is disabled; start Moli with --layout. |
| browser.disconnect | PASS | PASS |  |
| **Total** | **18 / 18** | **15 / 18** | |

## Failures

### Moli (run here)

| Client | Operation | Error |
|---|---|---|
| Playwright | locator.hover | locator.hover: Timeout 2500ms exceeded. |
| Playwright | click #btn | page.click: Timeout 2500ms exceeded. |
| Playwright | out after click | got unclicked |
| Playwright | check checkbox | page.check: Timeout 2500ms exceeded. |
| Playwright | screenshot bytes | page.screenshot: Protocol error (Page.captureScreenshot): Page.captureScreenshot is not supported: renderer layout is disabled; start Moli with --layo |
| Puppeteer | click #btn | Protocol error (Input.dispatchMouseEvent): Input.dispatchMouseEvent is not supported: coordinate-based mouse input requires layout hit testing; use DO |
| Puppeteer | out after click | got unclicked |
| Puppeteer | screenshot bytes | Protocol error (Page.captureScreenshot): Page.captureScreenshot is not supported: renderer layout is disabled; start Moli with --layout. |

### webfold (recorded in docs/CDP-CONFORMANCE.md, not re-run)

| Client | Operation | Recorded detail |
|---|---|---|
| Playwright | exposeFunction (Runtime.addBinding) | typeof string |

## Exact commands

Moli install and server (Moli 1.1.16, sha256 `ab31bbd79289fc6217ccdc82cf373d30a7150c66b35be6843236f90fdec17ebd`):

```sh
curl -sSL -o moli-installer.sh https://github.com/lexmount/moli/releases/latest/download/moli-installer.sh
sh moli-installer.sh            # installs /root/.local/bin/moli
moli --version                  # moli 1.1.16
moli serve --host 127.0.0.1 --port 9222
curl -s http://127.0.0.1:9222/json/version
```

Fixture (same `test.html` the matrix serves; the batteries default to port 8099):

```sh
cd compat && npm ci && python3 -m http.server 8099 --bind 127.0.0.1
```

Batteries against Moli (a fresh `moli serve` was started before each battery):

```sh
cd compat
WS=ws://127.0.0.1:9222/devtools/browser/moli-browser URL=http://127.0.0.1:8099/test.html node parity.mjs
WS=ws://127.0.0.1:9222/devtools/browser/moli-browser URL=http://127.0.0.1:8099/test.html node puppeteer_parity.mjs
```

The root endpoint `ws://127.0.0.1:9222` (which the matrix uses for webfold) returned HTTP 404 to Playwright's `connectOverCDP` for Moli, so the batteries use the `webSocketDebuggerUrl` Moli advertises in `/json/version`.

webfold build (attempted, failed):

```sh
CARGO_TARGET_DIR=/home/user/webfold/target cargo build --release --bin webfold
```

Server command the matrix would use for webfold (not run, because no binary was built): `<webfold> headless serve <port>`, per `compat/gen_matrix.mjs`. The task's `bin/wf-pw` path does not exist in this worktree; `gen_matrix.mjs` takes its binary from `--bin`.

## webfold build failure

```
error: no matching package named `apeiron` found
location searched: Git repository https://github.com/Ptyktos/superdocuments?rev=786e8bd#786e8bd3
required by package `superdocuments v0.8.1` ... of package `webfold v0.1.0`
```

Cause: the pinned `superdocuments` revision `786e8bd` (fetchable from GitHub) declares `apeiron = { path = "/home/ctown/orca/apeiron" }`, a local path that does not exist here. `Cargo.lock` resolves that `apeiron` to `https://github.com/Ptyktos/apeiron` at `a2b50938679888cba22e5174e8dce92dfb6414cc`. A temporary `[patch]` redirecting it was attempted in the worktree's `Cargo.toml` but the edit was denied by the environment's permission classifier; it was not applied, and the worktree was left unchanged. No Rust source was touched.

## Caveats

- The batteries are client-side only. Each row is one client operation's outcome, not a per-method CDP classification. A Moli PASS means the operation completed for that client; it does not establish Chrome parity.
- Moli's own error messages name `--layout` as the mode needed for coordinate mouse input and screenshots (`Input.dispatchMouseEvent`, `Page.captureScreenshot`). Those rows are FAIL in default mode and were not re-run in layout mode here.
- The recorded webfold table's header lists source commit `b52fbb1`; this worktree's HEAD is `c85c470` and the task's base commit `f5e3226` was not checked out. The webfold numbers therefore describe the recorded commit, not this HEAD.
- The webfold matrix's `compat/gen_matrix.mjs` cannot drive Moli: it spawns `<bin> headless serve <port>`, which is a webfold command line.
