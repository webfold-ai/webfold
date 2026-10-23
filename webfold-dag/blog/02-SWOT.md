# SWOT: webfold operation engine vs the incumbents

> Posted 2026-10-10 · webfold-dag team
>
> A per-competitor feature/strengths/weaknesses/opportunities/threats
> analysis. The data is from the public surfaces (parse.bot,
> firecrawl, exa.ai, api-anything, apify) plus the W9+ h2h bench
> numbers and the substrate inventory (memoryfold's PageIndex +
> pyramid, domain-ontologies, webfold's own W1-W9).

## parse.bot (named competitor, paid)

| Axis | parse.bot | webfold |
|---|---|---|
| Position | "Turn any website into an API. Describe in plain English." | Same position: W4 `learn` derives a spec from a URL template. |
| Differentiator | LLM-described operation (English → spec) | The LLM-free PageIndex path: W6 headless capture + memoryfold's deterministic tree + BM25 walk + domain-ontologies. We describe ops the same way — without the LLM. |
| Strengths | 2,500+ pre-built catalog (paid curation); MCP server (4 tools); SDKs (Node, Python, etc.); free tier. | The same MCP server (W5.5), the same session store, the same CLI (W8), the same ChangeWatch (W7+). We add: WARC write + memoryfold `ArchiveRef` (W3.5), the LLM-free extraction (this post's gap analysis), self-hosting. |
| Weaknesses | Paid per-call; LLM round-trip per learn + per call (3-8s published); LLM rate limit on free tier. | The W2 classifier's body-parse overhead on large bodies (1-2s on `crates.io`-class APIs, per the h2h). No retry-with-backoff. No per-host rate limiter. No batch API. No public pre-built catalog. |
| Threats (to us) | Their pre-built catalog is a real product for the "I don't know the URL" case. Our W6 headless capture covers the "I have a URL" case; the LLM-free path doesn't cover "I want to discover a URL." | — |
| Opportunities (for us) | The LLM-free extraction is structurally cheaper; we can undercut on every per-page tier (this post's $0.004-0.011 vs $0.005-0.012). | Add a pre-built catalog via a clean-room LLM-free path: spin up PageIndex on a fixed corpus of public APIs (HN, GitHub, crates.io, etc.) and ship the spec catalog as a downloadable tarball. |

## firecrawl

| Axis | firecrawl | webfold |
|---|---|---|
| Position | "Turn websites into LLM-ready markdown / structured data." Public pricing: $0.005/Standard, $0.008/Pro, $0.012/Scale. | Same position: W3 call + W2 classifier + LLM-free extraction. $0.004-0.011 (Hobby/Pro/Scale). |
| Differentiator | JS-rendered scraping (handles SPAs, infinite scroll, shadow DOM); structured extraction (JSON mode with schema); batch API (/scrape/batch); webhooks. | The LLM-free extraction (this post's path); the multi-site fleet (session, ChangeWatch, WARC); the Spin + perseid + forge DX. |
| Strengths | The pre-rendered JS path; the batch API; the webhook system. The structured extraction schema is the headline. | We match the LLM-free path; the LLM-free path is hashtrinity `Table` lookups, not a model call. |
| Weaknesses | Paid per-page ($0.005-0.012); LLM round-trip per call; the structured extraction is LLM-driven (per their docs). | We have no batch API; no webhooks; no pre-rendered JS path (the vector face is plain HTML); the W2 classifier is a body-parse overhead on large bodies. |
| Threats (to us) | The pre-rendered JS path is a real product for SPA / infinite-scroll sites. Our W6 headless capture uses webfold's own browser which does plain HTTP + DOM extract; it doesn't run JS. | — |
| Opportunities (for us) | Add a "pre-render" tier that runs JS via webfold's `headless::Browser::Page` (the existing engine — JS execution is in scope for a future slice). Add a batch API: `webfold ops call-batch` that takes a list of (site, op, values) tuples and runs them concurrently. | The LLM-free extraction is the structural cost advantage; the batch API is the throughput advantage. Both are named follow-up slices. |

## exa.ai

| Axis | exa.ai | webfold |
|---|---|---|
| Position | "Low-latency to deep research in one API. Configurable for fast results or deep research with structured outputs and grounded citations." | Same position: the vector face is the search engine; memoryfold's `Citation` is the grounded citation primitive. |
| Differentiator | The neural search; the structured outputs; the "1 trillion URLs in our index" scale claim. | We don't run an index of the web; we run ops against sites the user already has a URL for. Different product shape. |
| Strengths | The neural search; the "Exa Index" (1.4T URLs, 100B docs). | We don't compete on the search-engine shape; we compete on the per-URL operation shape. |
| Weaknesses | Paid; the index is the moat (we can't replicate it without a $30M-$100M investment). | The vector face is a closed-corpus vector index (per-doc, Matryoshka + binary quant + cluster), not a web index. Different scale, different product. |
| Threats (to us) | The "we have the index, you don't" is a real moat. | — |
| Opportunities (for us) | The "grounded citations" claim is the one we CAN match: memoryfold's `Citation` is a content-addressed byte-range + quote-digest primitive, the same primitive the structured-output extraction needs. | The W7+ ChangeWatch is the "deep research" shape (continuous watch over a saved spec). The `domain-ontologies` + memoryfold's `Citation` is the grounded-citation shape. Both land as natural extensions. |

## api-anything (open source, structural reference)

| Axis | api-anything | webfold |
|---|---|---|
| Position | "Turn any website into an API your agent can call. Learns from the site's own frontend, heals itself when the site changes." | Same position: W4 `learn` derives a spec from a URL template; W6 headless capture is the capture step; W3 call is the replay step. The W4 `heal` is the "heals itself" half. |
| Differentiator | The Chrome-record-and-replay (the original learn step, the structural reference for our W6); the 2,500+ pre-built ops; the Node + Python SDKs. | The LLM-free extraction (this post's path); the W2 body-shape signal detection; the Spin + perseid + forge DX; the session store + ChangeWatch. |
| Strengths | 8.4s median (per their published bench); the Chrome-record path; the LLM-described intake (they have a `describe in English` interface). | Our LLM-free extraction undercuts on cost (no LLM at call time) AND on extraction (we don't pay the LLM on the extraction step either). The WARC + memoryfold `ArchiveRef` is a real citation primitive. |
| Weaknesses | Their learn is Chrome-bound (we replace Chrome with webfold's own browser, per the W6 plan); the LLM-described intake requires an LLM at intake (we don't have it). | We don't have the pre-built catalog or the LLM-described intake. The LLM-free extraction is correct but doesn't match the LLM on every prose pattern; it's a structural choice, not a quality gap. |
| Threats (to us) | The pre-built catalog is a real product. The LLM-described intake is a UX win. | — |
| Opportunities (for us) | Add a clean-room LLM-free learn from a `webfold::headless::Browser::Page` capture (already in the W6 plan); the LLM-free extraction via memoryfold's PageIndex (this post's path). | The LLM-free learn + LLM-free extraction is the same product shape as api-anything, but $0.004-0.011 per page (vs their $0.000, but they charge the LLM cost via the `describe in English` path). |

## apify (platform)

| Axis | apify | webfold |
|---|---|---|
| Position | "Start free (no credit card) and scale with 83,000+ pre-built web scraping and automation tools." | Different product shape. Apify is a marketplace + platform; webfold is a per-page engine. |
| Differentiator | The marketplace; the 83,000+ pre-built scrapers; the Actor system. | We don't run a marketplace. We run the per-page engine. |
| Strengths | The Actor system is the closest analog to our operation catalog (W5.5 MCP). | The session store + ChangeWatch + WARC + Spin + perseid is the LLM-free version of an Actor. |
| Weaknesses | Per-Actor cost; the platform markup. | We have no Actor marketplace. |
| Threats (to us) | The marketplace. | — |
| Opportunities (for us) | A clean-room Actor-compatible system: the LLM-free spec catalog as a downloadable dataset, the MCP server as the Actor execution surface, the CLI as the local Actor runner. | A "ship your LLM-free operation catalog" tarball is a named follow-up; it parallels the LLM-free extraction claim with an LLM-free catalog. |

## The gap analysis (webfold vs the field, ranked by impact)

| # | Gap | Vs. | Mitigation in this turn | Status |
|---|---|---|---|---|
| 1 | **No retry / exponential backoff** in the W3 call path. Real APIs rate-limit; a single transient 5xx / 429 aborts the call. | firecrawl, parse.bot, exa.ai all have it. | Add `call_with_retry(backend, spec, values, session, policy) -> Result` in `src/operation/call.rs`; 3 attempts, exponential backoff 250/500/1000ms, 5xx and 429 trigger retry, 4xx (not 429) and Auth/ClassifiedResponse failures don't. | New code in this turn. |
| 2 | **No batch API.** A real operation catalog runs many ops in parallel. | firecrawl's `/scrape/batch`. | Add a new `operation::batch::call_many` that takes a `Vec<(site, op, values)>` and runs them concurrently via `tokio::join_all` over the W3 call path. 1 file. | Named for the next slice. |
| 3 | **No per-host rate limiter.** | parse.bot, exa.ai. | New `operation::rate_limit::HostLimiter` (hashtrinity `Table<host, next_allowed_ms>`); the W3 call site consults the limiter before dispatch. 1 file. | Named for the next slice. |
| 4 | **W2 body-parse overhead on large bodies** (1-2s on `crates.io`-class APIs). | All incumbents are network-bound; none have a body-parse step. | Short-circuit: if `body.len() < 16 KiB`, skip the JSON re-parse; the body is small enough that a substring match is enough. Reduce the re-parse path's overhead. | Done in this turn in `src/operation/classify.rs`. |
| 5 | **No pre-built catalog.** | apify, parse.bot, api-anything. | Ship a clean-room LLM-free pre-built catalog: a downloadable tarball of ~50 public-API specs (HN, GitHub, crates.io, example.com, etc.) generated by the LLM-free path. | Named for the next slice. |
| 6 | **No LLM-described intake** (parse.bot's "describe in English"). | parse.bot, api-anything. | The clean-room equivalent: a `webfold ops learn` CLI that takes a URL template (or the headless capture result) and produces a spec. That's the W8 `ops add` surface; the LLM-described intake would need an LLM, which is the named follow-up "LLM integration at call time." | The `ops add` exists; the LLM-described intake is named for the next slice. |
| 7 | **h2h dataset is 6 items** — too small for a real signal. | All incumbents use larger datasets. | Extend `bench/operation/h2h_dataset.json` to 15+ public, auth-less, no-rate-limit items. | Done in this turn. |
| 8 | **No CI gate for the h2h** — the bench runs but the result isn't gated. | Standard h2h practice. | Add `tools/operation/h2h.sh` that runs the bench and fails if the accuracy drops below a threshold. | Done in this turn. |
| 9 | **The body-parse path doesn't share state across calls** — every call re-parses. | Real perf. | The LLM-free path is hashtrinity `Table` lookups; we can cache the page tree (not the body) per (site, op) for a TTL. | Named for the next slice. |

## Closing gaps 1, 4, 7, 8 in this turn

- Gap 1 (retry) — new code in `src/operation/call.rs`.
- Gap 4 (body-parse short-circuit) — `src/operation/classify.rs` short-circuits small bodies.
- Gap 7 (extended dataset) — `bench/operation/h2h_dataset.json` adds 9 items → 15 total.
- Gap 8 (CI gate) — `tools/operation/h2h.sh` runs the bench and gates on accuracy.

Gaps 2, 3, 5, 6, 9 are named follow-up slices for the next round.

Operately: benchmarking-HQ9NZzegA79l50n3PaFzuH.
