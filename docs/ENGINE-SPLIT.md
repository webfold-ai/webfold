# Engine split: the measured cut, and the plan

Status: plan with measured evidence, Orca item 422. Base `origin/main` 33e6c32. The two owner
orders that are *code* in this PR are recorded in `DEPENDENCY-DISPOSITION.md`; this file is the
engine split itself, which the measurements below show cannot be done as one cut without first
deciding the crate boundary.

## What the brief asks

`view`, `cdp`, `layout`, `css`, `render`, `wasm`, `a11y`, `lift` move out of `webfold` into a
standalone `webfold-view` crate; `webfold` keeps fetch/search/WARC and proves with a
`--no-default-features` build that the engine is not in it; the sink stack leaves `native`.

## How the cut was measured

The module graph is the set of `crate::<module>` references in `src/**/*.rs` at the base commit,
restricted to the 117 top-level modules that actually exist (an item re-exported at the crate
root, such as `chunk_markdown`, is not a module and is dropped). Then: strongly connected
components (Tarjan), the dependency closure of the eight named modules, and the modules outside
that closure that reference into it.

Reproduce with a short script: walk `src`, map each file to its top-level module, collect
`crate::([A-Za-z_][A-Za-z0-9_]*)` pairs, keep the targets that are modules, then run Tarjan and
a closure. The numbers below are that run at 33e6c32.

## The measurement

- 117 modules, 317 module-to-module edges, 97 strongly connected components.

The components larger than one module (the parts that cannot be separated without an interface):

| Size | Members |
|---|---|
| 7 | `a11y`, `cdp`, `engine`, `profile`, `secrets`, `syscall`, `webmcp` |
| 7 | `lighthouse`, `mcp`, `seo_audit`, `seo_probe`, `seo_report`, `seo_rules`, `seo_score` |
| 5 | `css`, `dom`, `headless`, `html_extract`, `residential_proxy` |
| 2 | `fetch`, `net_policy` |
| 2 | `layout`, `render` |
| 2 | `folder`, `folder_ix` |
| 2 | `jobs`, `security_headers` |

Every named module except `wasm`, `lift` and `view` sits inside one of those components with
modules the brief does **not** name: `a11y` and `cdp` are welded to `engine`, `syscall`,
`profile`, `secrets` and `webmcp`; `css` to `dom` and `headless`; `layout` to `render`.

The dependency closure of the eight named modules is **31 modules**:

    a11y acquisition cdp charset csp css document dom engine fetch fold headless
    html_extract http_cache identity layout lift net_policy pdf_out profile render
    residential_proxy secrets stealth substrate syscall totp view wasm webbotauth webmcp

No module in that closure references anything outside it (0 edges out), so it is a closed set:
a `webfold-view` holding exactly it would compile as a leaf. But **33 modules outside the
closure reference into it (90 edges)**, and they are not a fringe: `mcp` (9), `workflow` (5),
`bulk` (5), `news_crawl` (3), `registry` (3), `social` (3), `search`, `serp`, `crawl_index`,
`warc`, `record`, `sitemap`, `jobs`, `arxiv`, `youtube`, `streaming_crawl`, `verify`, `summarize`,
`watch`, `batch`, `security_headers`, `scrape_options`, `cookie_import`, `htmlfold`, the SEO
family, `lib` and `bin`.

That is the finding: the engine is the *bottom* of the stack, and the crawler/search layer sits
on it. A one-way `webfold-view` dependency on `webfold` is impossible (that would be a Cargo
cycle), and a one-way `webfold` dependency on `webfold-view` means the 33 referencing modules
must either move into `webfold-view` or be cut off from the engine.

## The boundary options

1. **Move the upper layer too (webfold becomes thin).** Put the closed set *and* the 33
   referencing modules into `webfold-view`; `webfold` keeps only what references neither. This
   is the smallest amount of *untangling* but the largest move - by the reverse closure it is 68
   modules, i.e. most of the crate - and it contradicts "webfold core keeps fetch/search/WARC".
2. **A base crate (`webfold-core`) under both.** The engine's real dependencies (dom, substrate,
   syscall, engine, fetch, headless, css, html_extract, ...) go to a base crate; `webfold` and
   `webfold-view` both depend on it. This is the only shape that gives a true one-way cut with
   the named modules in `webfold-view`, and it costs one more published crate.
3. **The consumer direction (today's `view`).** `webfold-view` depends on `webfold` and hosts
   the render/interaction surface on top of it (the old crate's shape, now `src/view`). It is
   what exists now; it does not take the engine out of `webfold`, so it does not satisfy the
   brief's no-default-features proof.

The evidence supports option 2 for the brief as written. Option 1 is what the code would allow
soonest, but it is a different product decision and needs the owner's word.

## The ordered plan (option 2)

Each step has one gate and must be green before the next.

1. **`webfold-core`: the base crate.** Move the leaf primitives first, by SCC: `substrate`,
   `wasm`, `lift`, `fold`, `identity`, `stealth`, `webbotauth`, `charset`, `csp`, `http_cache`,
   `acquisition`. Gate: `cargo build -p webfold-core`.
2. **The DOM/headless component** (`css`, `dom`, `headless`, `html_extract`, `residential_proxy`)
   into `webfold-core`. Gate: `cargo build -p webfold-core -p webfold`.
3. **The engine component** (`engine`, `syscall`, `profile`, `secrets`, `webmcp`, `a11y`, `cdp`)
   into `webfold-view`, which depends on `webfold-core`. This is where the `engine`↔`cdp` cycle
   becomes an intra-crate detail instead of a Cargo cycle. Gate: `cargo build -p webfold-view`.
4. **`layout`, `render`, `pdf_out`, `view`, `fetch`** to their side (fetch stays in `webfold`;
   the render trio goes to `webfold-view`). Gate: the same build.
5. **Cut the 90 reverse edges**, module by module, by moving the consumer or giving it a narrow
   `webfold-core` API. The list is the measurement above, biggest first (`mcp`, `workflow`,
   `bulk`, ...). Gate after each: `cargo build -p webfold --no-default-features`.
6. **The proof.** `cargo tree -p webfold --no-default-features -e normal` contains no
   `webfold-view`; `cargo build -p webfold --no-default-features` is green. Record the gate
   numbers for base and head.

## What this PR does toward it

- The sink stack is out of `native` (its own `sink` feature) - the consumer-boundary half of the
  brief, landed.
- The SQLite C build is out of `native` and out of the graph (iotadb's read-only reader behind
  `cookie-import`) - the owner's SQLite order, landed.
- `docs/view/THREAT-MODEL.md` - the model the `webfold-view` crate must carry, committed now.
- This measurement - the cut is now a number, not an intention.

## Post-PR-#290 / PR-#294 updated cut measurement (base `8a44d22d`)

After `webfold-seo` moved to `crates/webfold-seo` (#290) and `webfold-core` took 8 leaf modules
(`csp`, `fold`, `identity`, `lift`, `stealth`, `substrate`, `wasm`, `webbotauth`; #294), 99
local modules remain in `src/lib.rs`, and the remaining split separates cleanly into two closed
layers:

- **Foundation layer -> `webfold-core` (10 modules, 23,934 lines):** `acquisition`, `charset`,
  `document`, `dom`, `fetch`, `headless`, `html_extract`, `http_cache`, `net_policy`,
  `residential_proxy`. Outward edges outside this set: **0**, except 4 call sites into `css`
  (`src/dom.rs:414` `PropertyDef`, `src/html_extract/content.rs:158,199` `state_toggle_hidden` /
  `state_shows`, `src/headless.rs:512` `select_first`).
- **Engine/view layer -> `webfold-view` (13 modules, 112,681 lines):** `a11y`, `cdp`, `css`,
  `engine`, `layout`, `pdf_out`, `profile`, `render`, `secrets`, `syscall`, `totp`, `view`,
  `webmcp`. Outward edges outside `(foundation | engine)`: **0** across all 13 modules.
- **Done in Phase B PR #1:** `corosensei` moved out of `native` behind
  `js-coroutines` (then non-default; the package default enables it for the CLI binaries since
  Orca item 544, and the library still builds without it); `README.md` feature table restated;
  `cargo check -p webfold --no-default-features`
  and `cargo test -p webfold --no-default-features --lib` pass green with `a11y`, `cdp`,
  `engine`, `layout`, `render`, `pdf_out`, `view` gated out while `fetch`, local search, and
  `warc` stay in.
- **Remaining:** Step 2 (move the 10 foundation modules into `webfold-core`, breaking the 4
  `css` edges) and Step 3 (create `src/crates/webfold-view` with `THREAT-MODEL.md` and move the
  13 engine modules into it, wiring `webfold`'s optional `view` feature to `webfold-view`).
