# kernel-contract

Kernel's CDP-endpoint contract against webfold and Chrome for Testing (the engine Kernel's images ship). Rust port of the former
`bench/tests/kernel-contract/run.sh` + `contract.py`, which were ported from kernel/kernel-images `server/e2e`
(`TestCDPProxyJSONEndpoints`, `TestAgentBrowserCDPProxy`, the CDP reconnect test).

```
cargo build --release -p kernel-contract
WEBFOLD_BIN=.../webfold CHROME_BIN=.../chrome target/release/kernel-contract [webfold] [chrome]
```

Defaults (as `run.sh` had): `bench/tests/lexbench/build_artifacts/{bench/webfold/bin/webfold,chrome-for-testing/bin/chrome}` and
`bench/tests/lexbench/node_modules/.bin/agent-browser` (first `cd bench && cargo run -p bench-fetch -- fetch lexbench` to restore `package.json` and the lockfile, then `npm ci` in `bench/tests/lexbench`; override with `AGENT_BROWSER_BIN`). With no
argument both engines run, webfold first. Chrome is started with `--headless=new --no-sandbox`. Exit 1 if any check fails.

14 checks per engine: `/json` and `/json/list` are non-empty arrays whose `webSocketDebuggerUrl` is on the port the client used;
`/json/version` has `Browser`, `Protocol-Version` and a ws URL on that port; the browser websocket answers `Browser.getVersion`; the
page websocket evaluates `1+2` without a `sessionId`; a page created by a closed connection is still there for a new one and in
`/json/list`; and the real `agent-browser` CLI (a Node program, deliberately kept as the external client under test) can
`snapshot --json` via `--cdp <port>` and `--cdp http://...`, `open` a URL, `get url` and `get title`.

The local fixture page server is built in (the Python `http.server` is gone).

## Parity (2026-11-04)

| | Python original | Rust port |
|---|---|---|
| webfold | 14/14 (`run.sh`) | 14/14 |
| Chrome (Playwright Chromium 141, `/opt/pw-browsers/chromium-1194`) | 14/14 (`contract.py`, started as `run.sh` starts it) | 14/14 |

**Chrome for Testing 151 was not used in either run**: in this checkout `bench/tests/lexbench/build_artifacts/chrome-for-testing/bin/chrome_crashpad_handler`
lacks the execute bit, so Chrome aborts on start (`posix_spawn ... Permission denied`) and the original `run.sh` fails its chrome half
here with "json/list reachable: connection refused". That is an environment fault, not a port difference; with `CHROME_BIN` pointing
at another Chrome both versions pass. The Rust port reports the same failure shape when an engine is not up
(`FAIL json/list reachable`, exit 1; checked with `WEBFOLD_BIN=/bin/true`).

## Not covered

No Docker/Kernel image; the engine is started directly. Chrome ignores `Connection: close`, so the HTTP client reads by
`Content-Length` instead of to EOF.
