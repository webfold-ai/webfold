# Gap 3: web APIs that are undefined

Probe (`apis.html`) reads `typeof` of 21 APIs the SvelteKit runtime and typical GUIs touch. Present: `Promise.all`, `fetch`,
`URL`, `TextEncoder`, `structuredClone`, `queueMicrotask`, `requestAnimationFrame`, `MutationObserver`,
`IntersectionObserver`, `CSS`, `matchMedia`, `history.pushState`, `sessionStorage`, `AbortController`, `crypto.subtle`,
`Intl.DateTimeFormat`, `customElements`.

`undefined`: `ResizeObserver`, `BroadcastChannel`, `WebAssembly`, `Worker`.

    <script>document.body.setAttribute("data-t", [typeof ResizeObserver, typeof BroadcastChannel, typeof WebAssembly, typeof Worker].join())</script>

Observed: `undefined,undefined,undefined,undefined`. Expected: `function,function,object,function`.
Of these, `ResizeObserver` and `BroadcastChannel` are the likely first needs of the GUI after it boots; `WebAssembly`
and `Worker` are needed only by the wasm/worker paths (the CSP of the shell allows `worker-src 'self' blob:` and
`'wasm-unsafe-eval'`). Untested against the app beyond the typeof probe, because boot stops at gap 1.
