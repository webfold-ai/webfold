# Engine gaps found by booting the real Webfold GUI

Workload: the SvelteKit single-page app of `webfold-webgui` (main `f669b35f`, built with
`nix build .#webgui-spa`, 25 MB), served as static files under `/app/`, loaded through `webfold headless serve`
with `examples/gui_boot_probe.rs` as the CDP client. Each gap has a minimal repro that a fixture page reproduces on its own.

## How far it gets (debug build, loopback override on)

| | `webfold` v0.1.0 | after #240 (`currentScript`) | after #245 (module loader) | with this PR |
|---|---|---|---|---|
| first failure | `Cannot read properties of undefined (reading 'parentElement')` | `import is not defined` | `Cannot read properties of undefined (reading 'getItem')`, then an empty body | none: no exception, no console error |
| `body.innerText` | 0 | 0 | 0 | **953 chars**, 552 elements, 13 buttons, 28 links |
| interactive | no | no | no | **yes**: a click client-routes to another view |

Evidence: `evidence/`; the step-by-step table is `PROGRESS.md`.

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

The engine now boots the GUI (see PROGRESS.md for the step-by-step table and the open gaps). `missing-web-apis.md` lists the web APIs
that are still undefined. `docs/js-debugging.md` describes the stack, rejection and trace aids that located each gap.
