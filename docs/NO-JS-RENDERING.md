# Rendering without running JavaScript

webfold reads client-rendered pages (single-page apps, islands, web components) without a script
engine. The reason it can: a page that renders in a browser must carry its data in the bytes it
sends, so that data can be read as data. This is a closed-form, single-pass reader. It never
evaluates, never fetches a second time, and its cost is linear in the page.

Tests: `tests/spa_nojs_review.rs` over `tests/fixtures/spa/` (34 cases), plus
`tests/empty_hydration_review.rs`, `hydration_authority_review.rs`, `hydration_scope_review.rs`.
Code: `src/html_extract.rs` (scanner and the framework payload readers),
`src/html_extract/state_blobs.rs` (state globals, islands, noscript),
`src/html_extract/script_authority.rs` (what counts as a standalone assignment),
`src/html_extract/content.rs` (declarative shadow DOM).

## Order of authority

1. **Rendered HTML.** Whatever the server already rendered (Gatsby, Vue/Nuxt SSR, Next SSR, Astro
   static, Hotwire/Turbo, custom elements with light-DOM children). Declarative shadow roots
   (`<template shadowrootmode>` or the older `shadowroot`) are part of the rendered tree, at any
   nesting depth, including Lit's SSR comments and `<slot>` fallback content. A template without
   that attribute is inert, as in a browser.
2. **Framework payloads** (read only when the page is sparse): `__NEXT_DATA__` (fields at
   `pageProps` top level, and `sections[]`), `__NUXT_DATA__` (Nuxt 3 index-linked array),
   SvelteKit payloads, `window.__remixContext`, Angular TransferState (`ng-state`, `*-state`),
   Next App Router RSC chunks, JSON-LD.
3. **State globals** (sparse only): a script that is exactly `[window.]NAME = {json};` for
   `__NUXT__`, `__INITIAL_STATE__`, `__PRELOADED_STATE__`, `__APOLLO_STATE__`, `__INITIAL_DATA__`.
   Read with the strict reader below.
4. **Qwik and Solid state** (sparse only, strict reader): `qwik/json` and `_$HY.r[...]` literals.
5. **Astro islands** (sparse only): `<astro-island props="...">`, unwrapping Astro's `[0, value]`
   and `[1, [values]]` encoding, strict reader.
6. **`<noscript>` bodies** (sparse only), minus the "enable JavaScript" notice.

"Sparse" means fewer than 50 words of rendered text. A page that rendered its content never has
state appended; later sources are skipped once an earlier one fills the page, and a later source
never repeats a block an earlier one emitted (tested, with mutation controls for both).

## The strict reader

State globals hold everything the app knows: the session user, feature flags, API keys, routes.
The loose framework readers take any `title/name/description/text` they meet. The strict reader
used for sources 3 and 4 emits an object only when it has a title key (`title`, `headline`,
`heading`) **and** a body key (`articleBody`, `body`, `content`, `markdown`, `text`) with at least
eight words. A `user.name`, a flag's `description` and a config block fail that test (the Nuxt 2
case carries all three and is asserted to leak none of them). Depth is capped at 8 and a blob at
200,000 nodes and 8 MiB.

## Refusals, on purpose

| Input | Result | Why |
|---|---|---|
| `window.__NUXT__ = (function(a,b){...}(...))` (production Nuxt 2) | shell | needs evaluation; refused rather than guessed |
| `__NEXT_DATA__` with the article under `pageProps.post` | shell | nested props are state and configuration; held by `hydration_authority_review` |
| any `<script type="application/json">` not named above | shell | page state, not content; held by `empty_hydration_review` |
| `window.state = {...}` (name not in the list) | shell | only named framework globals are read |
| `<meta name=description>` / `og:title` only | shell | metadata is not page content |
| `<template>` without `shadowrootmode` | inert | as in a browser |
| data fetched by the client after load, nothing in the HTML | shell | there is nothing to read |
| `<noscript>You need to enable JavaScript...</noscript>` | shell | the notice is not content |

A shell is not an error to hide: `webfold route` classifies it `extraction_invalid` (a 200 is not a
success until extraction verifies), so it shows in the failure counts by host and the policy can
decide what, if anything, to try next. How often it happens on a given corpus is a measurement, not
an assumption.

## Compatibility

| Framework / pattern | Server-rendered | Payload recovered when shell |
|---|---|---|
| Next (pages router) | yes | yes, top-level `pageProps` fields and `sections[]` |
| Next (app router) | yes | RSC chunks |
| Nuxt 3 | yes | `__NUXT_DATA__` |
| Nuxt 2 | yes | JSON-object `window.__NUXT__` only |
| SvelteKit | yes | fetched-data payloads |
| Remix | yes | `window.__remixContext` |
| Angular (SSR) | yes | TransferState |
| Vue / Vuex SSR, Redux, Apollo | yes | `__INITIAL_STATE__`, `__PRELOADED_STATE__`, `__APOLLO_STATE__` |
| Astro | yes | island props |
| Gatsby | yes | (rendered) |
| Lit, Stencil, any declarative shadow DOM | yes | (rendered, nested roots, slots) |
| Hotwire / Turbo, htmx, custom elements | yes | (rendered) |
| Qwik 1.x | yes | `qwik/json` object table, strict reader (verified on live qwik.dev pages) |
| SolidStart | yes | `_$HY.r[...]` literals, strict reader, no evaluation (verified on live docs.solidjs.com) |
| Marko 6 | yes | not readable: minified property names (verified on live markojs.com) |
| Marko 5 (`$MC`), Qwik 2 | - | not implemented; shapes not verified |
| Client-only React/Vue/Svelte shell | no | nothing to read |

## Cost

Sparse-page recovery is a fallback and linear in the bytes. Measured on release, one machine,
synthetic shells (`webfold md`): a 4.1 MB `__INITIAL_STATE__` of 30,000 article objects 561 ms
(8,117 blocks); 40,000 Astro islands in 6.9 MB 333 ms; 60,000 noscript paragraphs in 5.6 MB 623 ms.
That is slower per byte than rendered HTML (about 30 ms for 5 MB) because the state is parsed as
JSON and every object becomes a block; pages that render their content never pay it.

## Honest limits

- Content that exists only after a client-side fetch or interaction cannot be seen without running
  the page. Nothing here claims to.
- Slots are composed by a source rewrite (`src/html_extract/slots.rs`): light children go where
  their `<slot name>` is (default slot for unnamed children and text), a slot nobody fills shows its
  fallback, a name is consumed by its first slot. Deliberate deviations from a browser: light
  children assigned to no slot are appended after the composed content instead of dropped, a
  shadow root with no `<slot>` is left as it was (shadow content, then light children), and a
  `<slot>` inside another slot's fallback is not projected. A host the rewrite cannot parse
  cleanly (stray close tags, unterminated elements) is left untouched.
- Qwik's and Solid's payloads are only read when they hold an article-shaped object (title plus body of eight words or more); the docs pages checked carry only a title and description there, which is correct to leave unread.
- Closed shadow roots built by script are not visible (no declarative form exists for them).
- The fixtures are shaped like each framework's real output but are hand-built; a corpus run on
  live pages (counting recovered against shell by host) is the next measurement and is not done.

## Live pages (measured 2026-10-25, one network, one run)

`tests/spa_live_corpus.rs` (ignored, needs the network) fetches 37 real pages through webfold's own
`NativeFetcher`, extracts them with `to_blocks`, and records per page whether the text was in the
rendered HTML, was recovered from a payload, or is a shell; `tools/spa_corpus/summarize.py` tabulates.
Raw rows: `data/spa-live-2026-10-25.jsonl`. URL list and the keyword each page must contain:
`tests/data/spa-live-urls.json`.

| framework | urls | rendered | recovered | shell | http error |
|---|---|---|---|---|---|
| Next | 5 | 4 | 0 | 0 | 1 (hashicorp.com, 429) |
| Nuxt | 3 | 3 | 0 | 0 | 0 |
| Remix / React Router | 2 | 2 | 0 | 0 | 0 |
| SvelteKit | 2 | 2 | 0 | 0 | 0 |
| Angular | 2 | 2 | 0 | 0 | 0 |
| Astro | 3 | 3 | 0 | 0 | 0 |
| Qwik | 3 | 3 | 0 | 0 | 0 |
| Solid | 3 | 2 | 0 | 1 (www.solidjs.com, 3.6 KB) | 0 |
| Marko 6 | 1 | 1 | 0 | 0 | 0 |
| Lit and other web components | 5 | 5 | 0 | 0 | 0 |
| Gatsby | 2 | 2 | 0 | 0 | 0 |
| other (SPA shells, GitHub, VitePress, htmx) | 6 | 4 | 0 | 2 (excalidraw.com, todomvc.com) | 0 |
| **all** | 37 | 33 | 0 | 3 | 1 |

What it says, and what it does not:

- Every server-rendering framework page in the sample already has its text in the HTML (33 of 36
  fetched). The recovery sources never ran on a live page, so **no live recovered-versus-shell
  rate exists for them**; the three shells are genuine client-only apps (645 bytes to 6.9 KB of
  HTML, nothing in a payload) and nothing was available to recover.
- "Rendered" means at least 50 words and the expected keyword present. The keyword check is weak: it
  would not catch a page that returned the wrong article. No page returned the wrong content by that
  test; that is an absence of evidence of a weak detector, not proof.
- Payload-only simulation (the rendered body removed, scripts and islands kept) estimates what the
  payloads alone would recover. Medians: Nuxt 5,435 words against 831 rendered (2 of 3 pages at
  least 50 words, and more text than the page shows, so the loose `__NUXT_DATA__` reader also
  picks up non-article strings); Next 19 against 463 (1 of 4); Gatsby 1; Angular, Astro, Qwik,
  Remix, SvelteKit, Solid, Marko and web components 0. The strict reader finds nothing in Qwik and
  Solid docs payloads because those hold titles and descriptions, not article bodies.
- Not covered: hosts that block the fetcher (hashicorp.com answered 429), pages behind consent or
  login, and any large-scale sample. 37 URLs is a probe, not a survey.
