# What headless Chromium does that webfold does not (yet)

Measured 2026-10-29 against Chrome 141 (Playwright chromium-1194, headless) and webfold at this branch's head. Two probes in
`webfold-bench/tests/cdp-coverage` produce every number below; rerun them to refresh this file.

* `probe.py`: takes Chrome's own protocol definition (`/json/protocol`: 53 domains, 640 commands) and sends every command to
  webfold with empty parameters. **Answered** means any reply except JSON-RPC `-32601 method not found`, so it means the server
  dispatches the command, not that it behaves like Chrome. Eight commands that end the browser were not sent.
* `platform_probe.py`: 117 JavaScript expressions (globals and small behaviours) evaluated in a page on both engines.

Neither probe is a conformance test. The Lexbench result (`LEXBENCH-RESULTS.md`) is the behavioural evidence; this file is the map
of what that evidence does not reach.

## 1. Protocol coverage

| | answered | not answered |
|---|---:|---:|
| Stable commands (neither experimental nor deprecated) | 210 | 208 |
| Experimental | 27 | 151 |
| Deprecated | 5 | 31 |
| Not sent | 8 | |

**Every stable command in the domains an automation driver uses is answered**: `Page`, `Network`, `DOM`, `Input`,
`Emulation`, `Runtime`, `Target`, `Fetch`, `Security`, `Performance`, `Profiler`, `Tracing`, `Accessibility`, `DOMDebugger`,
`DOMStorage`, `Log`, `IO`, `Inspector`, `Autofill`, `Schema`. That is why 1928 of 1928 Lexbench attempts pass. The 208
unanswered stable commands are in DevTools-frontend and device-emulation domains:

| domain | answered | not answered | of those, neither experimental nor deprecated |
|---|---:|---:|---:|
| Overlay | 3 | 26 | 23 |
| CSS | 6 | 31 | 18 |
| BluetoothEmulation | 0 | 15 | 15 |
| Storage | 3 | 34 | 13 |
| WebAuthn | 0 | 13 | 13 |
| HeapProfiler | 0 | 12 | 12 |
| Memory | 0 | 11 | 11 |
| Animation | 0 | 10 | 10 |
| LayerTree | 0 | 9 | 9 |
| IndexedDB | 1 | 8 | 8 |
| FedCm | 0 | 7 | 7 |
| PWA | 0 | 7 | 7 |
| Cast | 0 | 6 | 6 |
| Extensions | 0 | 6 | 6 |
| CacheStorage | 0 | 5 | 5 |
| ServiceWorker | 7 | 5 | 5 |
| BackgroundService | 0 | 4 | 4 |
| DeviceAccess | 0 | 4 | 4 |
| Debugger | 19 | 14 | 4 |
| Audits | 2 | 3 | 3 |
| EventBreakpoints | 0 | 3 | 3 |
| SystemInfo | 0 | 3 | 3 |
| WebAudio | 0 | 3 | 3 |
| Browser | 12 | 8 | 2 |
| DOMSnapshot | 1 | 3 | 2 |
| DeviceOrientation | 0 | 2 | 2 |
| Media | 0 | 2 | 2 |
| Preload | 0 | 2 | 2 |
| Tethering | 0 | 2 | 2 |
| FileSystem | 0 | 1 | 1 |
| HeadlessExperimental | 0 | 3 | 1 |
| PerformanceTimeline | 0 | 1 | 1 |
| Console | 2 | 1 | 1 |
| Accessibility | 6 | 2 | 0 |
| Autofill | 4 | 0 | 0 |
| DOM | 33 | 20 | 0 |
| DOMDebugger | 7 | 3 | 0 |
| DOMStorage | 6 | 0 | 0 |
| Emulation | 19 | 27 | 0 |
| Fetch | 9 | 0 | 0 |
| IO | 3 | 0 | 0 |
| Input | 7 | 6 | 0 |
| Inspector | 2 | 0 | 0 |
| Log | 5 | 0 | 0 |
| Network | 18 | 18 | 0 |
| Page | 26 | 34 | 0 |
| Performance | 3 | 1 | 0 |
| Security | 4 | 1 | 0 |
| Target | 13 | 5 | 0 |
| Tracing | 2 | 3 | 0 |
| Profiler | 9 | 0 | 0 |
| Runtime | 17 | 6 | 0 |
| Schema | 1 | 0 | 0 |

Not answered, by what a user would notice:

* **Storage inspection**: `IndexedDB.*` (8 stable), `CacheStorage.*` (5), `Storage.getUsageAndQuota`, `clearDataForOrigin`,
  `clearDataForStorageKey` and the track/untrack family (13). The pages' own `indexedDB` and `caches` APIs are separate: see section 2.
* **CSS editing and coverage**: `CSS.setStyleTexts`, `setRuleSelector`, `addRule`, `createStyleSheet`, `getStyleSheetText`,
  `setStyleSheetText`, rule-usage tracking (18 stable). Reading styles (`getMatchedStylesForNode`, `getComputedStyleForNode`) works.
* **Debugging tools**: `Debugger.setScriptSource`; `HeapProfiler.*` (12) and `Memory.*` (11), which need a heap to inspect;
  `Overlay.*` (23, drawing highlights on the page); `Animation.*` (10); `LayerTree.*` (9); `EventBreakpoints.*`.
* **Device emulation and hardware**: `BluetoothEmulation.*` (15), `WebAuthn.*` virtual authenticators (13), `FedCm.*` (7),
  `DeviceAccess.*`, `Cast.*`, `PWA.*` (7), `Extensions.*` (6), `DeviceOrientation.*`, `SystemInfo.*`.
* **Page and network, experimental or deprecated only**: `Page.startScreencast`, `Page.captureSnapshot`, `Page.getResourceContent`,
  `Page.setDownloadBehavior` (`Browser.setDownloadBehavior` works), `Emulation.setVirtualTimePolicy`, `Network.setRequestInterception`
  (superseded by `Fetch`), `Network.getCertificate`, `Network.searchInResponseBody`.
* **Trivial**: `Console.disable`, `DOMSnapshot.enable/disable`, `PerformanceTimeline.enable`, `Media.enable`, `Preload.enable`,
  `Audits.checkContrast`. Each is an acknowledgement; worth doing for clients that call them unconditionally.
* **Served only while paused**: `Debugger.evaluateOnCallFrame`, `restartFrame`, `setVariableValue` work during a pause (Lexbench
  covers them) and read as missing to this probe when the page is running. Chrome answers them outside a pause with an error.

## 2. Web-platform APIs (page world)

117 probes: Chrome 98 true, webfold 56 true, 51 true on both (see the secure-context caveat below). **Chrome true, webfold not**:

* **Language**: `BigInt` (`typeof BigInt` is `undefined`; `1n` throws), `FinalizationRegistry`, `Atomics`.
* **Concurrency and modules of work**: `Worker`, `SharedWorker`, `MessageChannel`, `BroadcastChannel`, `WebAssembly`.
* **Graphics and media**: `HTMLCanvasElement` exists but `getContext('2d')` throws; no `OffscreenCanvas`, `ImageData`, `ImageBitmap`,
  `createImageBitmap`, WebGL, `AudioContext`, `Audio`, `MediaRecorder`, `RTCPeerConnection`, `speechSynthesis`; `Image.decode` and
  `canPlayType` are absent.
* **Streams and observers**: `ReadableStream`, `WritableStream`, `TransformStream`, `CompressionStream`, `DecompressionStream`,
  `ResizeObserver`, `PerformanceObserver`, `IntersectionObserverEntry`, `FileList`.
* **DOM**: `Range`, `Selection`, `XPathEvaluator`, `XSLTProcessor`, `FontFace`, `Highlight`, `Navigation`/`navigation`, `trustedTypes`.
* **Permissions-gated**: `Notification`, `PushManager`, `navigator.geolocation`.
* **CSS in the page world**: a box styled `width: calc(var(--w) + 10px)` does not measure 50 px in `getBoundingClientRect` (the probe only records that it is not 50; `CSS.supports('width','calc(1px + 2px)')` is true), and `Image.decode` is absent.

Both true and worth knowing: custom elements, shadow DOM, private fields, `toSorted`/`Object.groupBy`, `MutationObserver`,
`IntersectionObserver`, `fetch`, `WebSocket`, `EventSource`, grid layout through `getBoundingClientRect`, `matchMedia`.
The probes run on `about:blank`, an insecure context. Webfold reported `caches`, `crypto.subtle`, `navigator.serviceWorker` and `navigator.clipboard` there and Chrome did not,
because Chrome withholds secure-context APIs and webfold does not model the distinction; so the Chrome column undercounts what Chrome has on an https page (a rerun on an https fixture would settle it). One probe (`position:sticky` on a detached element) is also unreliable and is ignored.

### Legacy ASP.NET WebForms pages

Covered by `src/cdp/tests/aspnet.rs`, against an in-process site with a GridView whose pager is `javascript:__doPostBack(...)`,
a search form, a 302 after the POST, a cookie the POST needs, and a windows-1252 body. A Playwright client can page through the
grid (`aspnet.mjs`: 9/9 on Chromium and on this engine). What works: `document.forms`, `links`, `anchors`, `images` and `scripts`
are collections (by index, by `id` or `name`, with `item` and `namedItem`); a form has `elements`, `length`, named controls
(`form.__EVENTTARGET`), `action`, `method`, `submit()`, `requestSubmit()`, `reset()` and `onsubmit`; `form.submit()` sends the form
as a navigation (POST with its encoding, a redirect followed as GET, cookies carried) and does not fire `submit`, while
`requestSubmit()` and a submit button's click do; a `javascript:` link runs its code; the encoding comes from the BOM, the
Content-Type `charset` or a `<meta>` in the first 1024 bytes (`document.characterSet` reports it, and forms are sent in it); a
zero-delay `<meta http-equiv=refresh>` navigates; `element.inert` and Playwright's `non-inert` state; `textContent` keeps the
whitespace between elements; `page.content()` (`InjectedScript.documentContent`).

Not done: `form.reset()` fires `reset` but restores no defaults (a control's value is its `value` attribute, with no default kept
apart); `document.scripts` does not list executable scripts (the parser materializes only JSON-LD); a refresh with a delay is not
scheduled; collections are snapshots taken at each read; `document.all` is absent; a document with no charset is read as UTF-8
(Chromium's default depends on the locale); `page.content()` writes `<!DOCTYPE html>` for any doctype; shadow roots are not
serialized; a `setContent` document has no `html` or `body` element around its content (`document.body` is null, where Chromium
has one).

Verification, 2026-11-06 (re-run by the orchestrator, not only the author): `cargo test --locked --lib` 1671 passed, 0 failed, 4 ignored; the eight
`tests/cdp_*.rs` suites 135 passed, 0 failed; `aspnet.mjs` 9 of 9 against this engine and 9 of 9 against Chromium 153 (3 of 8 before the change); `cargo clippy` exits 0 with
warnings, none in lines this change added. Not run: Lexbench (its dataset is not in the checkout), so the 1,928 of 1,928 figure is not re-confirmed after this change;
`cargo fmt --check` already failed on the base for these files and is not made clean here (only the new test file is formatted). The commit titled "WIP, unverified" predates this
verification.

## 3. Rendering

`Page.captureScreenshot` and `Page.printToPDF` are answered, and the renderer is webfold's own (`RENDER.md`): deterministic, bundled
Liberation fonts, flexbox, rounded borders, gradients, shadows, images (PNG, JPEG, GIF first frame, lossless WebP, an SVG subset). The
layout gate compares 46 flex and 33 grid fixtures with Chromium within 0.5 px (`DOD-REGISTER.md` G1: met for the gated set, three
fixtures outside the gate deviate). `RENDER.md` still lists grid and floats under known gaps; it predates G1 and needs reconciling.
Remaining, from `RENDER.md` and `DOD-REGISTER.md`:

* `calc()`, CSS variables, `@media` in all positions, pseudo-classes and pseudo-elements, `!important` precedence.
* Real table layout (columns are equal width per row), parent/first-child margin collapsing, `position: sticky` (treated as relative).
* Elliptical or per-corner radii, `background-size` on gradients, SVG text, filters and clip-paths, lossy and animated WebP.
* Shaping: kerning, ligatures, complex scripts and bidi (G2, G3: no Arabic or Devanagari comparison with Chromium).
* Fonts: only twelve bundled Liberation subsets; no host font and no web fonts (`FontFace` absent), so any page that depends on a
  loaded font renders in a fallback.
* No canvas, video, WebGL or compositor-driven effects; animations render their settled end state and transitions never run.
* Screencast and scrolling or layer-based capture (`Page.startScreencast`, `LayerTree.*`) do not exist.
* PDF: gradients, shadows and mixed rounded borders are raster; `preferCSSPageSize` is refused (G4).
* Done in this session: `outline` is parsed and painted, `:focus`/`:focus-visible`/`:focus-within` match the focused element when rendering, and a focused element with no
  styled outline gets a 2 px ring; other state pseudo-classes (`:hover`, `:active`) are not applied to screenshots.
* Fingerprint surface (what a bot-detector reads, and what `--stealth` tries to spoof): `Object.defineProperty` on `navigator.languages` and `screen.width` has
  no effect, `defineProperty` on a created element does not return the value, `window.chrome` is undefined and `navigator.plugins` throws. `navigator.webdriver` is `false`.

No pixel-level comparison against Chrome has been run for whole pages; the layout gate compares boxes, not pixels.

## 4. What to do next, in order

1. **Cheap protocol acknowledgements** (a day): `Console.disable`, `DOMSnapshot.enable/disable`, `PerformanceTimeline.enable`, `Media`/`Preload`
   `enable`, `Page.setDownloadBehavior`, `Page.getResourceContent`, `SystemInfo.getInfo`, `Audits.checkContrast` (the rendered a11y audit already
   computes contrast), and the stable no-op `enable/disable` pairs. Unblocks clients that call them unconditionally.
2. **Storage domain**: `IndexedDB` and `CacheStorage` inspection plus `Storage.getUsageAndQuota`/`clearDataForOrigin`. Needs the pages' `indexedDB`
   and `caches` to be real stores first; the probe shows `indexedDB` and `caches` exist in the page world, but whether they persist and could be inspected is unmeasured.
3. **Language and runtime**: `BigInt`, streams (`ReadableStream` family), `Range`/`Selection`, `ResizeObserver`, `MessageChannel`/`BroadcastChannel`,
   `structuredClone` coverage. These are what real single-page apps trip on first; the interpreter is the bottleneck, not the protocol.
4. **Workers**: `Worker` on the interpreter (service workers already run in a second world, so the mechanism exists), then `SharedWorker`.
5. **`WebAssembly`**: no engine in tree; a decision, not a task. Options are a lifted interpreter or declaring it out of scope (Moli and
   Lightpanda results suggest most agent tasks do not need it, which is unmeasured here).
6. **CSS**: `calc()`/variables/pseudo-elements in layout, then table layout, then sticky; each has fixtures to gate against Chromium.
7. **Canvas 2D** (a software rasteriser exists in the painter): `getContext('2d')` returning a real context unblocks charting libraries and
   `toDataURL`-based fingerprinting checks.
8. **Out of scope unless a customer asks**: WebGL, WebRTC, `AudioContext`, Bluetooth, WebAuthn, FedCM, Cast, PWA, Extensions, Overlay,
   HeapProfiler, LayerTree. These are either hardware-bound or only meaningful with a real compositor.

A screenshot that matches Chrome pixel for pixel is a different goal from the above and is not one webfold should chase: its renderer is
deliberately deterministic and font-bundled. The useful measurable target is "layout boxes within 0.5 px" (met for flex and grid fixtures)
plus a pixel-diff corpus that records, not hides, the remaining differences; `ptyktos-qa` is the natural harness for that (see
`ENGINEERING-JOURNEY.md`).
