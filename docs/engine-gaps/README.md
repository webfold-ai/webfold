# Engine gaps found by booting the real Webfold GUI

Workload: the SvelteKit single-page app of `webfold-webgui` (main `f669b35f`, built with
`nix build .#webgui-spa`, 25 MB), served as static files under `/app/`, loaded through `webfold headless serve`
with `examples/gui_boot_probe.rs` as the CDP client. Each gap has a minimal repro that a fixture page reproduces on its own.

## How far it gets (this branch, debug build, loopback override on)

| Step | Before this PR | After this PR |
|---|---|---|
| shell HTML fetched, `theme-boot.js` fetched | yes | yes |
| SvelteKit inline boot script | `TypeError: Cannot read properties of undefined (reading 'parentElement')` (`document.currentScript` undefined) | passes `document.currentScript.parentElement`; next failure is `import(...)` (gap 1) |
| entry modules (`start.*.js`, `app.*.js`) fetched | no | no (gap 1) |
| hydration / fetch calls from the app | not reached | not reached |
| `document.body.innerText.length` | 0 | 0 |
| screenshot (`Page.captureScreenshot`) | returns a PNG of the empty shell | same |

So the GUI does not render yet. The two gaps below are, in order, what stands between the engine and a rendered GUI.

## Loopback

The fetch layer refuses loopback (SSRF guard). `--allow-loopback` (or `WEBFOLD_ALLOW_LOOPBACK=1`) is the one operator
override, set once in `main` through `fetch::hop_guard::set_destination_policy`. Before this PR the `scrape --render`
path (`acquisition/browser.rs`) ignored it: `BrowserOptions::allow_loopback_for_tests` defaulted to `false`, so
`WEBFOLD_ALLOW_LOOPBACK=1 webfold scrape http://127.0.0.1:PORT/ --render` still failed with
`browser address is not public or exceeds DNS bound`. It now defaults to the process-wide policy.
`webfold headless serve` / `run` never had a guard of their own (the CDP server fetches through the engine).
Private non-loopback addresses stay refused in every path.

    WEBFOLD_ALLOW_LOOPBACK=1 webfold scrape http://127.0.0.1:8080/ --render     # past the address check
    webfold scrape http://127.0.0.1:8080/ --render                              # refused, as before

## The gaps

1. [dynamic-import.md](dynamic-import.md): `import(...)` is a `ReferenceError`. SvelteKit's boot script is two of them.
2. [module-script-src.md](module-script-src.md): `<script type="module" src>` is never fetched or run, and static
   `import` / `export` between modules has no loader.
3. [missing-web-apis.md](missing-web-apis.md): `ResizeObserver`, `BroadcastChannel`, `WebAssembly`, `Worker` are undefined.

Reproduce: `webfold headless serve 18392`, then
`gui_boot_probe ws://127.0.0.1:18392/ http://127.0.0.1:PORT/app/ 10000` (build: `cargo build -p webfold --example gui_boot_probe`).
