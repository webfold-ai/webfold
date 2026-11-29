# Gap 1: dynamic `import()` is not defined

Blocks the real GUI: SvelteKit's boot script is

    Promise.all([import("/app/_app/immutable/entry/start.js"), import("/app/_app/immutable/entry/app.js")])
      .then(([kit, app]) => kit.start(app, element));

Minimal repro (`dyn.html`, with `mod.js` = `export const x = 41; export default function f(){ return x + 1 }`):

    <script>import("./mod.js").then(function(m){document.body.setAttribute("data-dyn", String(m.default()))})</script>

Observed: `Runtime.exceptionThrown: Uncaught ReferenceError: import is not defined`; no request for `mod.js`.
Expected: `mod.js` is fetched, evaluated as a module, and `<body data-dyn="42">`.

Needs: a module loader (fetch by URL relative to the importing script, a per-page module map keyed by URL, namespace
objects with live bindings, `import.meta.url`, top-level await, CSP `script-src` check per fetch), and `import` as an
expression in the parser (`src/cdp/pw/parse.rs`). Not done here: it is a feature, not a one-line fix.
