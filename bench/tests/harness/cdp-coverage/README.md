# cdp-coverage

Two probes of webfold's CDP server. Rust port of the former `bench/tests/cdp-coverage/probe.py` and `platform_probe.py` (raw CDP over `tokio-tungstenite`).

```
cargo build --release -p cdp-coverage
WEBFOLD_BIN=/path/to/webfold target/release/cdp-coverage commands [data/protocol.json] [coverage.json]
CHROME_BIN=/path/to/chrome WEBFOLD_BIN=/path/to/webfold target/release/cdp-coverage platform [platform.json]
```

## `commands`: which commands of Chrome's DevTools protocol does webfold answer?

`data/protocol.json` is Chrome's own `/json/protocol` (640 commands). Every command is sent with empty parameters, once on a page session and once at
the browser level. `missing` is JSON-RPC -32601 (method not found) on both; `present` is any other reply, including an error about the parameters;
`timeout` is no reply in 4 s. So "present" means the server dispatches the command, not that it behaves like Chrome. Commands that end the browser
(`Browser.close`, `Target.closeTarget`, ...) are `skipped`. Debugger commands only served while the page is paused (`evaluateOnCallFrame`,
`restartFrame`, `setVariableValue`) read as missing. The output file has the same bytes as the Python one.

## `platform`: which web-platform globals and behaviours exist in webfold's page world versus Chrome?

117 JavaScript expressions (99 `typeof X!=='undefined'` probes and 18 small behaviour checks) are evaluated with `Runtime.evaluate` in a page on both
engines; "true" means the value was exactly `true` without throwing. Presence is not conformance: a global that exists may still be partial.
Output is `{expr: {chrome, webfold}}`, same bytes as the Python one.

## Recorded results and port parity

`recorded/` holds the Python outputs of 2026-10-29. Port check, 2026-11-04, same machine, Chrome chromium-1194 and the webfold binary at hand:

* `commands`: 242 present, 390 missing, 8 skipped of 640; the Rust output is byte-identical to the Python output run alongside it and to
  `recorded/coverage-2026-10-29.json`.
* `platform`: Chrome true on 98 of 117 (same as recorded). webfold true on 57, where the recorded run had 56: webfold has changed since, and
  `navigator.geolocation` is now present. Apart from that one probe the output equals `recorded/platform-2026-10-29.json`, and it is
  byte-identical to the Python output run alongside it (same stdout, too).

## Does not cover

Behaviour of the commands (only dispatch), commands with non-empty parameters, events, any engine other than webfold for `commands`, and
conformance of the platform features beyond the 117 probes.
