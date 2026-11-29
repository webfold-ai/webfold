# Progress: booting the real Webfold GUI in the webfold engine

Workload: `webfold-webgui` main `f669b35f`, `nix build .#webgui-spa` (25 MB static SPA), `webfold headless serve` with
`WEBFOLD_ALLOW_LOOPBACK=1`, `examples/gui_boot_probe.rs` as the CDP client, `examples/spa_static.rs` as the static server
with the SPA fallback. Debug build. Each row is a re-run after the feature named.

| Step | Feature landed | Body text rendered? | Hydrated? | Next error |
|---|---|---|---|---|
| 0 | (#240 base) `document.currentScript` | no (0 chars) | no | `ReferenceError: import is not defined` |
| 1 | ES module loader (module scripts, static graph, dynamic `import()`, `import.meta`) | no (0 chars) | no | `TypeError: Cannot read properties of undefined (reading 'data')`: `globalThis.__sveltekit_x` undefined |
| 2 | implicit global assigned inside a block is global (`__sveltekit_x = {...}` is the first statement of a `{ }`) | yes: SvelteKit's own error page, "404 Internal Error" (18 chars) | the router started | `Error: Not found: /app/` (`/app/` is not a client route, trailingSlash is `never`) and `TypeError ... (reading 'getItem')` (`window.localStorage` undefined) |
| 3 | `new URL(url)` / `String(url)` convert a `URL` to its `href`; `window.localStorage` / `window.sessionStorage` | no (the app's root div only) | the router no longer reports "Not found" | `app.nodes[0]()` rejects with `TypeError: 0 is not a function`; and a dynamically inserted `<link rel=stylesheet>` never fires `load`, so Vite's preload helper (`chunks/D4nn9Y_6.js`) waits forever |
| 4 | `load` / `error` on a dynamically inserted `<link rel=stylesheet>`; `list[0]()` (calling an array element / computed property that holds a function: it was `TypeError: 0 is not a function`, a bug in the installed v0.1.0 too); `"".constructor` (String/Number/Boolean/BigInt wrappers) | no (500 "Internal Error" page, 18 chars): the first route node and its CSS load | the router runs the layout | `TypeError: addEventListener is not a function` (`matchMedia(...).addListener` missing and `document.fonts` not an event target) |
| 5 | `matchMedia` returns a MediaQueryList with `addEventListener` / `addListener` / `removeListener`; `document.fonts` is a settled FontFaceSet and an event target | no: the boot raised no exception and mounted nothing | | **the debugging aid** (see `docs/js-debugging.md`) made the silent failure visible: `Uncaught (in promise) TypeError: Cannot read properties of undefined (reading 'get')` at `Mt (Cb637Xs8.js:1)` |
| 6 | **Error stacks, `Uncaught (in promise)` reports, `--js-trace`** | no | | `Object.getOwnPropertyDescriptor(Node.prototype, "firstChild")` was `undefined` (Svelte calls `.get` on it) |
| 7 | DOM accessor descriptors on `Node` / `Element` / `Text` / ... prototypes | no | | `ReferenceError: Comment is not defined` |
| 8 | `Comment` / `CharacterData` (real comment nodes: `nodeType` 8, `<!--…-->`) | no | | `TypeError: filter is not a function`: `Proxy` over an array (`$state([])`) |
| 9 | Array methods through a `Proxy` of an array; a `Proxy` handler may omit traps; `Reflect.get(arr, "length", receiver)` | no | | `TypeError: Cannot read properties of null (reading 'nodeName')`: markup given to the DOM by script dropped whitespace text nodes and comments, so Svelte's `firstChild` / `nextSibling` walk ran off the end |
| 10 | script markup keeps whitespace text nodes and comments (`<!>`); `cloneNode` keeps comments | no | | `TypeError: before is not a function` (`before` / `after` / `replaceWith` on text and comment nodes) |
| 11 | ChildNode methods on text and comment nodes | no | | `ReferenceError: HTMLMediaElement is not defined` |
| 12 | `HTMLMediaElement`, `HTMLPictureElement` | **yes: 890 chars, 522 elements** ("Webfold Toggle Sidebar New chat Chat Projects ..."), `Uncaught Error: Script execution budget exceeded` after 30 s | the app is mounted | the debug build needs more than the 30 s default budget: with `WEBFOLD_JS_BUDGET_MS=600000` the next error is `getPropertyPriority is not a function` |
| 13 | `style.getPropertyPriority` / `item` | yes: 953 chars, title "Webfold" | | `TypeError: set is not a function`: a data property descriptor claimed a `set` method; `history.scrollRestoration` could not be set |
| 14 | a plain object has no `get` / `set`; `history.scrollRestoration` is settable | yes | | `ReferenceError: SVGAElement is not defined` (SvelteKit's link-click handler) |
| 15 | the SVG element interfaces | **yes: 953 chars, 552 elements, 13 buttons, 28 links, title "Webfold"; no exception, no console error; clicking "Sources" client-routes to the Sources view (953 -> 1157 chars)** | **yes**: the router runs, the session check `GET /api/gui/session` is made, a click handler runs | none |

## Where it stands

The SPA body renders and the app is live: it mounts, routes on the client, calls the API (`/api/gui/session`, which the static test server 404s, and the app shows "Service unavailable" for) and reacts to clicks. Transcript and screenshot:
`docs/engine-gaps/evidence/` (`gui-boot-home.txt`, `gui-click-sources.txt`, `gui-home.png`), explained in `gui-boot-transcript.md`.

## Open gaps

1. **Linked stylesheets are not applied to layout** (only `<style>` elements are): the screenshot shows the right text and structure with no CSS. `load` / `error` fire on a `<link rel=stylesheet>`, so pages that wait for it proceed, but the fetched CSS is dropped.
2. **Speed**: the interpreter is a tree walker and the build used here is `debug`: booting the home page takes about 60 s, over the 30 s default script budget (`WEBFOLD_JS_BUDGET_MS`, set to 600000 for these runs). A release build was not measured.
3. **Outbound analytics**: the app posts to `posthog.tas.twn.network` from the engine (two `POST`s). A QA run that must stay offline needs the network policy to refuse non-loopback hosts.
4. `ResizeObserver`, `BroadcastChannel`, `WebAssembly`, `Worker` are still undefined (docs/engine-gaps/missing-web-apis.md); the home page does not need them, other routes were not exercised.
5. Module-loader limits (top of `src/cdp/pw/modules.rs`): `import()` evaluates synchronously, namespaces are snapshots, no import maps, top-level `await` does not suspend, `this` is `window` at module top level.
6. Comments are nodes of the text arena with a flag: layout and `innerText` skip them in `inner_text` / `textContent`, but a non-empty comment still reaches layout code that reads text nodes directly.
7. Only the home route and one client-side navigation (Sources) were exercised, not forms, the chat view or a signed-in session.
