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
| 5 | `matchMedia` returns a MediaQueryList with `addEventListener` / `addListener` / `removeListener`; `document.fonts` is a settled FontFaceSet and an event target | **no**: the boot completes with no console error and no exception, `<head>` gets 55 preload/stylesheet `<link>` elements (93 elements in all), but `<body>` still holds only SvelteKit's empty container `<div style="display: contents">` | `kit.start` returns; nothing is mounted | not located: no error is raised any more. Calling `kit.start` a second time by hand fails with `TypeError: Cannot read properties of undefined (reading 'call')` |

Stopped here: what is left is a silent failure inside the minified Svelte runtime (no exception, no console output, nothing mounted), which needs an
engine debugging aid (`Error.stack` with function names, or a way to trace the interpreter) before it can be located by anything but bisection.

## Open gaps at this point

1. **Error messages without the receiver**: `x.addEventListener is not a function` is reported as `addEventListener is not a function`, and `Error.stack` is only the message line. Every gap in steps 3 to 5 was located by hand-testing the minified bundle; stack traces with function names would have saved most of that time.
2. **Linked stylesheets are not applied to layout**: only `<style>` elements feed `collect_stylesheet`; the fetched CSS of a `<link>` is dropped after `load` fires.
3. **Error stacks**: `e.stack` is the message only, which makes failures inside minified bundles slow to locate.
4. Module loader limits (docs in `src/cdp/pw/modules.rs`): `import()` evaluates synchronously, namespaces are snapshots, no import maps, no top-level-await suspension, `this` at module top level is `window`.
