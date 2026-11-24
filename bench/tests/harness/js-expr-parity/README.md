# js-expr-parity

Ordinary page-script JavaScript, evaluated over raw CDP (`Runtime.evaluate`, `returnByValue`, `awaitPromise`) on each engine, each engine's answer compared with
Chrome's. Rust port of the former `bench/tests/js-expr-parity/run.sh` + `run.mjs` (which drove the engines through puppeteer-core); the expressions stay in
`exprs.json` (68 of them: arithmetic, strings, arrays, JSON, promises and async functions, DOM reads on `pages/page.html`, `getComputedStyle`).

**Why.** The engines' own CDP batteries evaluate `1+2` and DOM reads the CDP layer answers natively; real clients (`wait_for_function`, evaluate with code) send
general JavaScript. This counts how much of it each engine answers the same as Chrome.

```
cargo build --release -p js-expr-parity
CHROME_BIN=... WEBFOLD_BIN=... MOLI_BIN=... LIGHTPANDA_BIN=... target/release/js-expr-parity [--diff] [--json out.json] [--page page-wellformed.html] [--exprs file.json]
# or against engines that are already running (Chrome is the reference and must be named chrome):
target/release/js-expr-parity chrome=9441 webfold=9442 moli=9443 lightpanda=9444 --diff
```

With no endpoints it starts the engines whose `*_BIN` variable is set (Chrome with `--headless=new --no-sandbox`; webfold `headless serve PORT`; Moli and
Lightpanda `serve --host 127.0.0.1 --port PORT`), serves `pages/` itself, navigates a fresh target to the page, waits for `readyState` complete, then
evaluates every expression with a 4 s limit. A match is the same JSON text as Chrome (`JSON.stringify` of the by-value result; `undefined` is
`"__undefined__"`; NaN/Infinity print `null` as in JS; an exception or timeout is an `ERR:` string, so two engines failing differently do not match).
`--diff` lists the differing expressions; `--json` writes `{expressions, results}` as the Node version did.

## Result and port parity (2026-11-04)

Run on the same machine as the original, against the artifacts in `bench/tests/lexbench/build_artifacts` (Chrome for Testing 151, Moli 1.1.19, Lightpanda
1.1.0-nightly, webfold at hand): the Node/puppeteer original and the Rust port both gave **Chrome 68/68, webfold 67/68, Moli 68/68, Lightpanda 68/68**, and
the 272 per-expression results (68 x 4 engines) were identical between the two. The port also gave the same counts on Chromium 1194 with
`/home/user/engines/{moli,lightpanda}`, and on `pages/page-wellformed.html`. The one difference is `getComputedStyle(document.body).display`: `inline` in
webfold, `block` in Chrome. That difference is fixed (webfold PR #135, merged 2026-11-11): **webfold 68/68** against Chromium 1243.

## Extended set (2026-11-11)

`exprs-extended.json` holds 300 further expressions (80 language core, 90 built-ins, 30 async, 100 DOM and web APIs on `pages/page.html`; none duplicated from `exprs.json`), run with `--exprs exprs-extended.json`. Chromium 1243 on the same machine answers all 300; webfold went from **260/300 to 294/300** with the fixes in webfold PR #135. The six that still differ: `yield` receiving a value from `next(v)` (generators are materialised eagerly), `Object.freeze` writes throwing in strict mode (strictness is not tracked), async function ordering of `await` (a synchronous continuation), setting `.checked` or `.value` on an input must not write the attribute (needs a dirty-value state), and the `<svg>` root tag name from `DOMParser` (SVG tag names are upper-cased, as through `innerHTML`). The expressions were written by a model agent from a brief and checked against Chromium only; they sample common page code and are not a conformance suite.

## Differences from the puppeteer version

It talks CDP directly (`Target.createTarget`, `Target.attachToTarget` flat session, `Page.navigate`) and does not send what puppeteer sends around an
evaluation (`Runtime.enable`, a `sourceURL` comment, a `contextId`). Error text is the exception's first description line, not puppeteer's wrapper. Object key
order is kept as the engine returned it (webfold returned `{"a":2,"b":1}` for `({b:1,a:2})` in an ad-hoc check, Chrome `{"b":1,"a":2}`: not in `exprs.json`).

## Does not cover

Only 68 expressions on a 3-element-list page: this measures whether common script runs, not conformance. Values are compared as JSON, so non-JSON results (functions,
DOM nodes, symbols) are not distinguished. One page, one navigation, no network.

## More sets (2026-11-11)

Each is a flat JSON array run with `--exprs <file>`; Chromium 1243 answers every expression of every set on the same machine.

| Set | Expressions | webfold |
|---|---:|---:|
| `exprs.json` (original) | 68 | 68 |
| `exprs-extended.json` | 300 | 294 |
| `exprs-bigint.json` (BigInt: literals, operators, conversions, `BigInt64Array`, `DataView`, prototype forms) | 388 | 388 |
| `exprs-bytes.json` (ArrayBuffer, typed arrays, DataView, aliasing, coercion, detach, structured clone) | 277 | 277 |
| `exprs-f16.json` (`Float16Array`, `Math.f16round`, `DataView` half-float methods) | 53 | 53 |
| `exprs-protos.json` (builtin prototype objects, chains, descriptors, user patches, function name/length) | 604 | 514 (work in progress) |

The expressions in the extended, BigInt and bytes sets were written by model agents from a brief and checked against Chromium only. They sample common page code and are not a conformance suite. The 90 that differ in the prototypes set are function `name`/`length` descriptors, `Function.prototype.toString` for natives and classes, `Array.prototype` as an array, `Symbol.hasInstance`, and strict-mode writes to frozen prototypes (strictness is not tracked yet); they are being worked on.


## Page-script engine: generators, async ordering, forms, SVG, `%TypedArray%.from` (2026-11-13)

Four more sets, each a flat JSON array run with `--exprs <file>` against Chromium 1243 (every expression is answered by Chromium; none was dropped to raise a score).
The expressions were written by a model agent from a brief and checked against Chromium only; they sample common page code and are not a conformance suite.

| Set | Expressions | webfold, tree before this work | webfold, `ccr-11c60241-gen-async` |
|---|---:|---:|---:|
| `exprs.json` | 68 | 68 | 68 |
| `exprs-extended.json` | 300 | 297 | 300 |
| `exprs-bigint.json` | 388 | 388 | 388 |
| `exprs-bytes.json` | 277 | 277 | 277 |
| `exprs-f16.json` | 60 | 60 | 60 |
| `exprs-protos.json` | 604 | 604 | 604 |
| `exprs-svg.json` (SVG and MathML tag/attribute case, namespaces, selectors on foreign elements) | 198 | 198 | 198 |
| `exprs-gen-async.json` (lazy generators, `yield` protocol, microtask/macrotask order of async functions, async generators) | 217 | 181 | 206 |
| `exprs-typedarray-from.json` (`%TypedArray%.from`/`.of` on every element type, receivers, subclasses, coercion) | 483 | 389 | 451 |
| `exprs-forms.json` (dirty value/checkedness/selectedness, `defaultValue`, reset, radio groups, select, textarea, value sanitization) | 250 | 89 | 178 |

"Before" is the tree at the start of this work (main plus the %TypedArray% and SVG commits), measured with the same harness; the sets that predate the work were measured on the same binary.

Still different (listed in the pull request): constructors of generator, async and async-generator functions (`GeneratorFunction`, `AsyncFunction` as `g.constructor`), `yield*` over a built-in array iterator shares no state, `AggregateError` as a constructor name, `MessageChannel`, `requestAnimationFrame` timing, `for await` over a sync iterable of promises; `%TypedArray%.from` on a user constructor or a subclass (the result is the parent type), property descriptors of `%TypedArray%.from/.of`, calling `%TypedArray%` itself; in the forms set `form.elements`/named access, validity, selection ranges, `setRangeText`, `select.add/remove/length`, radio exclusion through `setAttribute('checked')`.
