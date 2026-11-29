# Debugging page script in the webfold engine

**Error stacks.** `error.stack` is the `name: message` line followed by one `    at name (script:line)` line per function
that was running when the error was made (innermost first, at most 10, as Chrome's `Error.stackTraceLimit`). A function
without a name is `<anonymous>`. Module code carries positions: `at boom (http://host/m.js:2)`, and the top-level frame
of a module is `at <script> (http://host/main.js:2)`. Classic scripts carry positions only while the trace is on
(`at f (http://host/page#script-0:3)`); without it a frame is just `at f`. Lines, not columns.

**Uncaught errors** reach `Runtime.exceptionThrown` with the stack in the description.

**Unhandled rejections.** A promise rejected with no handler by the end of the microtask drain is reported as
`Uncaught (in promise) <stack>` (Chrome's `Uncaught (in promise)`), in `Runtime.exceptionThrown` and in the render
audit's `js_errors`. Before this, a rejected promise nobody handled vanished.

**Trace.** `WEBFOLD_JS_TRACE=throw|calls|all` (comma separated), `webfold headless serve --js-trace[=throw,calls,all]`, or
`Engine::set_js_trace`. Lines are `console.debug("[js-trace] …")` on the page console (so a CDP client sees them as
`Runtime.consoleAPICalled`) and on stderr:

| flag | lines |
|---|---|
| `throw` | `throw <value>` for a non-Error value thrown (with where), `caught <stack>` for every `catch` entered (the swallowed errors), `promise rejected: <stack>`, `module <url> failed: <stack>` |
| `calls` | `call <name> depth=<n> from <caller (position)>` for every page function call |

A document gets at most 20 000 trace lines; the last one says so.

Probe: `cargo build --example gui_boot_probe`, then
`gui_boot_probe ws://127.0.0.1:PORT/ http://host/page 8000` prints lifecycle, requests, console (the trace included),
exceptions and DOM facts.
