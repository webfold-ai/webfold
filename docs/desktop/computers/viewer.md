# The browser viewer

There is no viewer code in this repository, by rule: the harness is Rust, and the only
TypeScript we accept is browser-side UI that renders and nothing else.

## What the viewer is

The stream endpoint speaks **RFB over binary WebSocket frames**, which is exactly what
[noVNC](https://github.com/novnc/noVNC) expects. An unmodified noVNC `RFB` object connects with:

```js
new RFB(element, `wss://${host}/v1/computers/${id}/stream?token=${token}`, { wsProtocols: ['binary'] })
```

(Verified with noVNC 1.7.0 in Chromium 141: handshake, ZRLE decode, keyboard, pointer, view-only
and control tokens, desktop name. See "Verified against real software" in `README.md`.)

Notes for whoever writes the wrapper:

* The token goes in the query string because a browser WebSocket cannot set headers. It is a
  short-lived capability, so keep it out of logs and referrers (the gateway sends
  `Referrer-Policy: no-referrer`).
* The **platform proxy** in front of the gateway must add the tenant header; the page cannot and
  must not.
* The page must be served from an origin listed in the gateway's `allowed_origins`.
* `view` versus `control` is decided by which token the page was given. noVNC's own `viewOnly`
  option is cosmetic; the server drops input from a `view` token whatever the client does.
* Takeover and handback are REST calls (`POST …/takeover`, `…/handback` with the `control` token as a
  Bearer header), made by the wrapper's buttons; the stream only carries pixels and input.
  After a handback the same socket stays open but its input is ignored until the next takeover.
* Show the holder and state from `GET /v1/computers/{id}`; poll it, or react to the stream closing
  (WebSocket close code `1008` means the token expired or was revoked or the Computer closed).
* Cut text (clipboard) from the page is dropped by the server. Do not build UI that promises
  clipboard transfer yet.

## Components that will wrap it

The browser UI is lifted from `autonoma-gui` (Apache-2.0) as render-only components, restyled to our
tokens, with all state decisions made by the gateway:

* the **screen embed** (`infra/sandboxes/computer/embed.html` and its `clipboard-bridge.js`,
  `mobile-keyboard.js` helpers in `autonoma-gui`) becomes a thin custom element that owns one noVNC
  `RFB` and exposes `connect(url)`, `disconnect()`, `scale`, and events `connected`, `closed(code)`;
* the **viewer frame** from `apps/web/src/pages/Shell.tsx` (the sandboxed iframe,
  `sandbox="allow-scripts allow-pointer-lock"`, plus the Release / "I'm done" buttons and the takeover
  banner) becomes a panel that calls the gateway's takeover and handback endpoints.

No TypeScript is added by this slice. noVNC itself is MPL-2.0 and is loaded by the page, not vendored here.
