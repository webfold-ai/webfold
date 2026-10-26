# Webfold architecture

Webfold has distinct conversion, acquisition and execution paths. The library
contains Rust dependencies; local HTML conversion requires no browser process.

## Conversion and state

`src/html_extract.rs` owns `to_blocks`, `Template`, `render` and chunk helpers;
`src/lib.rs` re-exports them. `to_blocks(&str, base)` scans UTF-8 input into
`Block { md: String, sig: u64, links: Vec<String> }` values. It slices tag and
attribute regions, maintains growable stacks, and allocates Markdown, links
and hydration payloads. Selected script payloads are decoded when the initial
text has fewer than 50 words. This is not a zero-allocation or fixed-memory path.

Tables are accumulated by `src/html_extract/table.rs` and emitted as one block.
An all-`th` first row supplies column headings; other tables receive empty
headings without promoting a data row. Ragged rows retain empty positions.
Rectangular output, including generated header/separator cells, is allowed only
when its cell slots fit `2 * source_cells + maximum_width`; otherwise source
rows become unpadded pipe lines. Spans are not expanded. Nested tables flatten
into their containing cell, and nested text copying remains unbounded by a
linear-time proof. Whole tables now form the signature/frequency unit.

`norm_sig` normalizes whitespace and lowercase text before a 64-bit `mix2`
fold. This is a non-cryptographic signature with possible collisions.

`Template::fold` counts each signature at most once per page, using a temporary
presence table. Counts and page totals wrap modulo 2^32. `render` traverses
blocks in source order and omits those whose stored frequency meets the
threshold. Recurrence is a classification heuristic: repeated valid article
content can also be removed. Counts describe page occurrence only before
rollover; collisions can combine unrelated blocks.

```mermaid
flowchart LR
  HTML[HTML string] --> Scan[to_blocks]
  Scan --> Blocks[Markdown blocks]
  Blocks --> Count[Template page counts]
  Blocks --> Render[render]
  Count --> Render
  Render --> MD[Markdown string]
```

## Acquisition and execution

`Webfold::scrape` calls its `FetchBackend`, decodes the response and converts
HTML. `NativeFetcher` uses the `transport` client; its proxy route invokes
`curl`. The native and proxy routes have different status/timeout behavior,
recorded in the [review](docs/ADVERSARIAL-REVIEW.md).

`Webfold::scrape_tiered` delegates to `scrape_tiered_with_budget` with three
acquisition actions. The URL `scrape` CLI uses this path and adds an outer
configurable deadline; local files and `md` retain direct conversion. Initial
HTTP requests omit URL fragments while extraction retains the complete selector.
The executing typed selector maps Clean/Blocked/Empty responses and the compiled
DOM-navigation or conversion-only capability to a closed strategy table. A
successful empty response with DOM navigation can acquire a same-origin HTTPS ReDoc specification
and render the requested operation. Initial fetch, recognized specification fetch
and fallback navigation each reserve one action before execution. Redirects,
transport retries and robots requests are outside this action count.

Fallback `headless::Page::goto_async` fetches, converts and builds a DOM. It does
not execute JavaScript. The separate `Engine::goto_async` lifts and executes a
supported inline JavaScript fragment through the substrate. Hydration parsing
also occurs inside `to_blocks`. There is no managed Chromium pool or measured
80/15/5 percent distribution of pages among tiers.

Native builds additionally expose `scrape_rendered_with_budget` through the
explicit `scrape --render` CLI. `src/acquisition/browser.rs` connects to a Chromium that
someone else runs (CDP endpoint; webfold launches no browser), opens a fresh
disposable browser context, executes the actual page,
and observes computed CSS visibility and same-origin frames. A validating
forward proxy checks resolved upstream addresses before connecting; private
addresses are refused in production. A deadline and connection, byte, DOM-node,
frame and interaction limits bound this adapter. This is a separate client of
Chromium's CDP service from Webfold's own CDP server described below.

Navigation reserves one action. Explicit scrolling and ordinary FAQ disclosure
activation consume the same remaining action budget. Disclosures preserve the
observed open panel before an exclusive accordion closes it. Explicit document
selectors retain source-ordered eligible regions and admit only contained
frames/disclosures. Scoped readiness checks the retained visible body; raw
whole-page text is diagnostic. Invalid scope, missing readiness, access checks
and HTTP failures retain distinct outcomes.

`--include-link-labels` opts into observed visible HTTP(S) link-button labels (input values or button child text)
outside forms; the default omits input values. Other controls, form values and
input-level ARIA-hidden values remain omitted. The normal HTML ARIA/form policies
continue to govern retained ancestors. Source mutants and real Chromium fixtures
check these paths. Formal coverage remains the extracted pure kernels and flow
models; Chromium effects have runtime test evidence.

`System::new(65536, origin)` initializes the linear
memory buffer; DOM nodes, strings and boxed terms allocate outside it.
`eval` supplies a 256-step budget, while `eval_bounded` accepts an explicit
budget. A step can recurse and clone terms. Neither constant time per step nor
a 64 KiB bound on total engine memory follows from these interfaces.

`src/cdp.rs` (module tree `src/cdp/`) exposes a CDP subset over WebSockets in flatten mode.
Every method is exactly one of implemented, named no-op, or unsupported (JSON-RPC -32601);
there is no silent-success fallback. The `match` in `src/cdp/dispatch.rs` is the capability
authority, `src/cdp/caps.rs` mirrors it (a unit test scans the source to keep the two equal),
and the class of every method is queryable with `webfold.getCapabilities` and
`webfold headless capabilities`. Implemented areas: page lifecycle and navigation events,
Runtime (evaluate/callFunctionOn/bindings/exceptions), DOM with rich-layout geometry
(box model, quads, hit testing, scrolling), Input with real focus/hover/form semantics,
Network/Fetch/Storage for document requests (cookie jar per browser context, request pausing),
Emulation (viewport, device scale factor, media, locale, UA, script switch, geolocation),
screenshots through `render::render_page`, Targets/BrowserContexts/Browser windows,
Accessibility, CSS, DOMSnapshot and `webfold.auditAccessibility` on the `a11y`/`css` modules.
Measured behaviour against Playwright and Puppeteer, and what is still missing, is in
[docs/CDP-CONFORMANCE.md](docs/CDP-CONFORMANCE.md). Page script runs on the lifted-JS engine,
not V8, so the clients' injected-script bundles cannot run. Instead `src/cdp/pw/` interprets the
in-page functions those clients send through `Runtime.callFunctionOn` (a small JavaScript
interpreter plus native stand-ins for Playwright's `InjectedScript` and Puppeteer's
`PuppeteerUtil`) against the engine's document, layout and accessibility tree, so locators,
`fill`/`click`/`check`/`selectOption`, `page.content()` and `$eval`/`$$eval` work through the
unmodified clients. The supported surface is in `webfold.getCapabilities` (`inPageFunctions`);
a function outside it is an error, not a success. This is webfold's own execution, not Chrome's.

The current parser rejects
unterminated arrays, calls and objects before evaluation. That repair does not
bound all parsing, recursive reductions or WebAssembly calls. WebAssembly has
no instruction fuel, and navigation retains existing page storage and runtime
state when its reported origin changes. These remain runtime review findings.

Screenshots have two paths. The legacy path (`layout::layout_page` -> `render::ops_to_screenshot`,
5x7 bitmap font) is what the a11y geometry checks and the MCP handlers use (CDP `Page.captureScreenshot` and
`Page.getLayoutMetrics` no longer do). The
deterministic renderer (`render::render_page`, rich layout mode, bundled vector fonts,
gradients/shadows/images/clipping/stacking, full-page capture) is described in
[docs/RENDER.md](docs/RENDER.md), including its claim scope (stable webfold-rendered regression,
never "matches Chrome"), known layout gaps and the determinism policy.

`htmlfold` and `pdfcn` are not exported runtime modules. The subtree-signature
path privately includes `htmlfold/dom.rs`; the remaining renderer/parser files
are detached source and do not establish capabilities of the built crate.

## Documents and application protocols

`src/document.rs` converts Office/ebook/CSV inputs and provides a caller-keyed
cache. ZIP/XML paths impose entry/count/expanded-byte checks; those checks are
not a global bound over every supported format or the entire process.
Cached and uncached conversion require separate benchmark contracts.

Crawl, index, jobs, MCP and CLI modules compose these primitives. WARC paths
separate record reading/decompression from conversion; `.warc.gz` uses an
external `gunzip` process. PDF CLI conversion can delegate to `pdffold`.
See [structured conversion](docs/STRUCTURED-CONVERSION.md) for entry points.

## CSS cascade and accessibility audit

`src/css/` parses inline `<style>` blocks and evaluates them: `!important`, UA/author/inline
origin, `@layer`, specificity and source order, `@media` against an explicit `MediaFeatures`
value, attribute and sibling selectors, and structural/state pseudo-classes. State pseudo-classes
(`:hover`, `:focus`, `:focus-visible`, ...) match only when a caller forces them through
`computed_style_with_state`. Unsupported selectors are recorded, not guessed. `layout.rs` still
consumes `cascade_declarations` and applies inline `style` last.

`src/a11y/` builds on that cascade, the layout geometry and the DOM: accessible name and
description (accname subset), a Chromium-shaped accessibility tree (`ax_tree`), and 23 WCAG rules
behind `audit_all`. Each finding is deterministic or advisory; `rule_catalog()` documents the
split per rule. Everything is static: no script runs, so script-driven keyboard traps or focus
styles are outside what these rules can see. Evidence is the fixture corpus in
`tests/a11y_corpus/` plus the mutation controls in `tools/webfold/a11y_controls.py`.

## Proof and complexity boundaries

The [formal suite](proof/README.md) proves properties of finite word kernels
and a separate bounded-state model. The template frequency/threshold Rust
kernels are directly shared with the runtime. Other model predicates have
open source-correspondence obligations. Model acceptance of an address is
not a network-level SSRF policy.

The scanner advances through input, but that alone does not prove linear
time: closing tags search stacks, hydration parses additional data, and output
size can grow with nesting. Stacks currently have no enforced depth-64 cap.
Hash-table lookup is not established here as deterministic worst-case O(1).
The [formal requirements](docs/SPEC-ALGEBRAIC-EXTRACTION.md) distinguish these
open bounds from checked results. Current performance evidence is linked from
the [README](README.md); no latency or RSS limit is an architecture guarantee.
