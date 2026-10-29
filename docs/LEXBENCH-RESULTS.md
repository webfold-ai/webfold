# Lexbench results and the engine behind them

Yardstick: Lexbench (1,928 tasks; `webfold-ai/webfold-bench`, `tests/lexbench`), webfold against the same tasks Chrome, Moli and
Lightpanda are scored on (Chrome 100%, Moli 80.2%, Lightpanda 61.4% in the recorded runs). `full_webfold16` is every task in one run on one binary.

| Run | Passed | Notes |
|---|---|---|
| `full_webfold8` | 86.8% | |
| `full_webfold10` | 91.6% (1766/1928) | last run before the work below |
| `full_webfold15` | 99.9% (1926/1928) | `restartFrame` and service workers still missing |
| `full_webfold16` | **100% (1928/1928)** | one full run, the final binary |

This is a compatibility result on one suite. It says nothing about security or performance against Chrome; no head-to-head
measurement of either has been made.

## What was added to get there

- **Debugger** (`src/cdp/pw/debug.rs`, `src/cdp/debugger.rs`, `src/cdp/hub.rs`). `debugger;`, `Debugger.pause`, `stepInto/Over/Out`,
  `resume`, `continueToLocation`, `evaluateOnCallFrame`, `setVariableValue`, `restartFrame`. The interpreter is synchronous, so a
  paused page waits on the connection's message `Hub` from inside the interpreter: each connection's socket is read and written by a
  thread of its own (`cdp::hub`), and the paused interpreter serves `Debugger.*` commands itself; anything else the client sends is set
  aside until the resume. A pause releases by itself after 120 s. Scripts parsed for a page carry a script tag and a line per
  statement, so `setBreakpointByUrl`, `setBreakpoint` and `continueToLocation` stop at the statement on that line.
- **WebSocket and EventSource** (`src/cdp/live`, `src/cdp/pw/live.rs`). Each connection runs on a thread; the interpreter polls it between
  tasks. WebSocket uses the `tokio-tungstenite` already in the tree (with its rustls feature for `wss://`), with a lenient handshake
  for servers that answer `HTTP/1.0 101`. The EventSource stream decoder is lifted from Moli (see `THIRD-PARTY-NOTICES.md`).
  `Network.webSocket*` and `Network.eventSourceMessageReceived` are emitted.
- **Service workers** (`src/cdp/pw/sw.rs`). `navigator.serviceWorker.register` fetches the script, runs it in a world of its own and takes it
  through `install` and `activate`; `fetch` events answer the requests of controlled pages (`respondWith`); `clients.claim`,
  `skipWaiting`, `getRegistration(s)`, `unregister`; `Network.setBypassServiceWorker`. `push` (via `ServiceWorker.deliverPushMessage`
  and `pushManager`), `sync` (`ServiceWorker.dispatchSyncEvent` and `sync.register`), `postMessage` both ways with `clients.matchAll`,
  one registration per scope and browser-context partition, the `ServiceWorker` domain (`enable`, `workerRegistrationUpdated`,
  `workerVersionUpdated`, `stopWorker`, `unregister`), and registrations persisted with `--profile` and booted dormant at the next start.
- **Content-Security-Policy** (`src/csp.rs`). Inline scripts and handlers are refused under `script-src`/`default-src`
  (nonces honoured, `sha256/384/512` hash sources compared with the script body, `'unsafe-inline'`, `'strict-dynamic'`); external
  scripts are checked against the policy's host sources; violations raise `Audits` issues and a console error; `Page.setBypassCSP`.
- **Scripts**: external `<script src>` run on load (held for `Fetch` patterns), scripts added to the document run when inserted,
  `document.open/write/close`.
- **Fetch**: response-stage interception (`getResponseBody`, `takeResponseBodyAsStream`, `continueResponse`), authentication challenges
  (`authRequired`, `continueWithAuth`), extra headers in `requestPaused`, a per-context subresource cache (`requestServedFromCache`).
- **DOM domain events** (`childNodeInserted/Removed/CountUpdated`, `characterDataModified`, `attributeModified/Removed`, `documentUpdated`),
  `DOM.setNodeValue`, doctype node in `getDocument`.
- **Profiler and Tracing**: the interpreter's call stack is sampled while a profile runs (`Profiler.start/stop`, `console.profile`);
  `Tracing` records the client's commands as trace events (dataCollected or a stream).
- **Smaller**: permissions (`Browser.setPermission/grantPermissions`, `navigator.permissions.query`), `Page.getAppManifest`,
  `DOMDebugger.getEventListeners`, accessor properties in `Runtime.getProperties`, a promise result without `awaitPromise` is a promise
  object, `Network.dataReceived`, `QuirksModeIssue`, accessibility tree without unrendered nodes and with `Iframe` roles and `frameId`,
  computed values in `DOMSnapshot`, `scrollBy`, key names from control characters, the `HTML*Element` interface globals, per-context
  storage partitions, browser-session auto-attach of tab targets (Puppeteer's bootstrap), and one session per attach unless the
  client adopts the auto-attached one.

## Limits

- Breakpoints bind at statement boundaries; columns inside a line are not told apart.
- A service worker runs on the page's interpreter thread (in a world of its own), not in a process of its own. Push is delivered by the
  client (`ServiceWorker.deliverPushMessage`); there is no push service. Background sync is dispatched by the client, not by connectivity.
- `HTTP/1.0 101` WebSocket handshakes are accepted only over `ws://`.
- CSP: `script-src` and `default-src` are enforced for inline and external scripts; other directives are parsed but not enforced.
- Page and navigation requests ask for `Connection: close`, so a server that honours it gets a connection per request.
