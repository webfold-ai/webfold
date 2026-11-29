# Gap 2: external module scripts are never fetched, and static import/export has no loader

Minimal repro (`mod.html`):

    <script type="module" src="./main.js"></script>

with `main.js` = `import f, { x } from "./mod.js"; document.body.setAttribute("data-static-import", String(f()) + ":" + x);`

Observed: no request for `main.js` at all; `<body>` has no attributes. (An *inline* module with no `import` does run:
`inline_module_runs_and_nomodule_does_not`.)
Expected: `main.js` and `mod.js` are fetched (deferred, in order), evaluated once each, `<body data-static-import="42:41">`.

Shares the module loader of gap 1. Also `<link rel="modulepreload">` (SvelteKit emits 20 of them) is not fetched; harmless
until modules load, then it should warm the module map.
