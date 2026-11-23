# Network behaviour of page scripts in the render collector

The render collector (`src/seo_probe/render*`) runs each page's scripts in webfold's own runtime (`crate::cdp`'s
interpreter). This file records what a page script can cause on the network, before and after the change, and what
each claim is proven by. Probes: `src/seo_probe/render/network_tests.rs` (a loopback listener on 127.0.0.1 that
must receive nothing, and an in-memory backend that logs every URL it is asked for).

## Before (the tree this change started from)

Measured by running the probe tests on the untouched tree.

| Request kind | Sent? | Path | Hop guard | With `live_network` false | Method | Result |
|---|---|---|---|---|---|---|
| `fetch(url)` GET | no | none (`Engine::net_fetch` has no network context) | n/a | not sent | GET | page gets `TypeError: Failed to fetch`; content never arrives |
| `fetch(url, {method:'POST'})` | no | none | n/a | not sent | POST | TypeError |
| XHR GET | no | none | n/a | not sent | GET | `error` event; content never arrives |
| XHR POST | no | none | n/a | not sent | POST | `error` event |
| `navigator.sendBeacon` | no | not defined | n/a | not sent | - | `TypeError: sendBeacon is not a function` |
| dynamic `<script src>` | no | DOM record only | n/a | not sent | GET | script never runs |
| dynamic `<img src>` | no | DOM record only | n/a | not sent | GET | not fetched |
| `new Image().src` | no | none | n/a | not sent | GET | not fetched |
| `import()` / module script | no | `import` is not a runtime feature | n/a | not sent | - | `ReferenceError: import is not defined` |
| **WebSocket** | **yes** | `cdp::live::spawn_websocket`: a direct TCP connect | **bypassed** | **connected anyway** | - | **socket reached 127.0.0.1 (listener hit) with live_network false and true** |
| **EventSource** | **yes** | `cdp::live::spawn_eventsource`: a direct connect with cookies | **bypassed** | **connected anyway** | GET | **socket reached 127.0.0.1** |
| form `submit()` | no | `request_form_submit` sets a nav request nobody reads | n/a | not sent | - | not recorded |
| `location.href = …` | no | nav request nobody reads | n/a | not sent | - | not recorded |
| `window.open` | no | no-op | n/a | not sent | - | not recorded |
| service worker `register` | no | script fetch via `net_fetch`: fails | n/a | not sent | GET | rejected promise |
| `<iframe src>` inserted | no | not loaded | n/a | not sent | - | - |

So before this change: **WebSocket and EventSource bypassed the hop guard and `live_network`** (proof:
`probe_websocket_no_socket_offline`, `probe_websocket_no_socket_live`, `probe_eventsource_no_socket_live` failed with
`listener_hits=1`). No other kind reached a socket, and no request was sent with a non-GET method.

## After

| Request kind | Sent? | Path | Hop guard | With `live_network` false | Method | Result |
|---|---|---|---|---|---|---|
| `fetch(url)` GET | yes | audit's `cx.backend.fetch_with_metadata` (served on the audit thread) | yes, on every hop | backend only (in tests: the in-memory site) | GET | content renders; recorded `fetch`, `blocked: None` |
| `fetch` POST | only with `script_post` | direct request after `hop_guard::check_url`, no redirects, no cookies | yes, before the socket | not sent | POST | default: `blocked: "method"`, page gets TypeError |
| XHR GET | yes | as fetch GET (sync XHR too) | yes | backend only | GET | `load` runs with content; recorded `xhr` |
| XHR POST | only with `script_post` | as fetch POST | yes | not sent | POST | default: `blocked: "method"`, `error` event |
| `navigator.sendBeacon` | no | not defined (see gaps) | n/a | not sent | - | TypeError, not recorded |
| dynamic `<script src>` | yes | backend | yes | backend only | GET | script runs; content renders |
| dynamic `<img src>` / `new Image` | yes | backend | yes | backend only | GET | recorded `dynamic-image` |
| `import()` / module | no | runtime gap | n/a | not sent | - | `ReferenceError` (unchanged) |
| WebSocket | no | prelude stub (`window.WebSocket`), non-page code never constructs the native socket | n/a | not sent | - | closed socket, `error` then `close`, `unsupported_features` line |
| EventSource | no | prelude stub (`window.EventSource`) | n/a | not sent | - | as WebSocket |
| service worker `register` | no | `ServiceWorker` resource refused in `network::serve` | n/a | not sent | - | rejected, `unsupported_features` line |
| form `submit()` | no | nav request drained after each step | n/a | not sent | - | `script_navigations` gets the form's action URL |
| `location.href = …` | no | same | n/a | not sent | - | `script_navigations` |
| `window.open` | no | runtime no-op | n/a | not sent | - | not recorded (gap) |

Bounds per page (`network.rs`): 50 requests counted (blocked ones too); 2 MB per response body; 10 s of network time.
Past a bound the request fails with `net::ERR_INSUFFICIENT_RESOURCES` and `script_request_budget_exhausted` is set.
Network time does not count against the 3 s script budget (`engine_run::engine_elapsed`).

No credentials are added: the page's `Cookie`, `Authorization`, `Proxy-Authorization`, `Host`, `User-Agent` and
`Origin` headers are dropped; the backend adds its own. CORS is not enforced (a browser would block some cross-origin
reads; the render reads them).

## How it is wired

- `Engine::net_fetch` (`src/engine.rs`): when no connection lent a network context, it asks the embedder's
  `PageNet` (`src/cdp/subrequest.rs`) instead of failing. `None` keeps the old behaviour, so the CDP server path is
  unchanged. This is the only engine hook.
- The render's engine runs on its own thread; the audit's thread answers each `PageNetCall` with
  `render/network.rs::serve`. The engine thread holds no borrow of the backend.
- The prelude (`render/runtime.rs`) stubs `WebSocket`/`EventSource` and records what it refuses.

## Known residual risks and gaps

- POST goes through the transport client directly, not the backend trait (the trait has no method or body). The
  destination is checked by `check_url` first, but the connection resolves the host itself, so a DNS answer that
  changes between the check and the connect is not guarded. The positive POST path is not covered by a test (it needs
  loopback permitted); the negative paths are.
- HEAD is sent as GET with the body dropped.
- `navigator.sendBeacon` cannot be installed (the host `Navigator` refuses the property; the refusal is not catchable).
  A beacon is a TypeError: not sent, not recorded.
- WebSocket/EventSource are stubbed in the prelude, not refused in `src/cdp/pw/live.rs`. A Rust-side refusal there is
  still required for defence in depth: `construct_websocket` and `construct_eventsource` call `live::spawn_*` directly.
- `import()` is not supported; module scripts run as classic code (an `import` statement is a parse failure, recorded
  as unsupported).
- `document.currentScript` is not implemented; `readyState` has no `interactive` value (`host_window.rs`);
  top-level `let`/`const`/`class` are also properties of `window` (interpreter global scope). Tests for these are
  `#[ignore]` with the cause.
- A bare `location = url` assigns a global property instead of navigating (`src/cdp/pw/webapi.rs` handles only
  `location.href`); `window.open` is a no-op. Both are `#[ignore]` tests.
