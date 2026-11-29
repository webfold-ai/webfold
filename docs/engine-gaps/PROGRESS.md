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
| 4 | `load` / `error` on a dynamically inserted `<link rel=stylesheet>` (fetched through the engine's network context) | **not yet re-run**: written and unit-tested only after the box gate reopens (box under load when this was written) | | the remaining `0 is not a function` is not located: the engine gives no stack trace for it |

## Open gaps at this point

1. **`TypeError: 0 is not a function` from `app.nodes[0]()`** (SvelteKit's first route node, through the Vite preload helper). Isolated so
   far: `__vite__mapDeps`, the helper with no deps, and with JS deps all work; with a CSS dep the helper hangs on the missing `load`
   (fixed in step 4). The `0 is not a function` is raised when the node loader runs; repro:
   `import('/app/_app/immutable/entry/app.*.js').then(a => a.nodes[0]())`. Needs a stack trace: the engine's `Error.stack` has only the message line.
2. **Linked stylesheets are not applied to layout**: only `<style>` elements feed `collect_stylesheet`; the fetched CSS of a `<link>` is dropped after `load` fires.
3. **Error stacks**: `e.stack` is the message only, which makes failures inside minified bundles slow to locate.
4. Module loader limits (docs in `src/cdp/pw/modules.rs`): `import()` evaluates synchronously, namespaces are snapshots, no import maps, no top-level-await suspension, `this` at module top level is `window`.
