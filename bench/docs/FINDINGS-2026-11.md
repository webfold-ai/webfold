# Findings from the 2026-11-03/04 verification, head-to-heads and harness ports

What the work turned up in webfold and its tooling, with its status. "Fixed" names the webfold commit on `claude/totp-secrets`; "open" means nothing was done about it. Numbers are from runs on one 4-core VM; read ratios, not digits.

## Fixed in webfold

| finding | evidence | fix |
|---|---|---|
| HTTP requests stalled ~40 ms each: the pinned `webfold-ai/transport` wrote every header with its own `write_all` on a socket without `TCP_NODELAY`; Nagle plus the server's delayed ACK held the request tail back | `Page.navigate` of a 0-row page 42.3 ms, a 2,000-row page 47.6 ms (`bench/cdp-latency`); after: 0.64 ms and 4.8 ms | `f701e82`, `80c913d`: patched transport vendored in `third_party/transport` (upstream push was refused; the same diff belongs in webfold-ai/transport) |
| `DOM.*` commands deep-copied the whole document arena on every call, so `DOM.getDocument` depth 0 on 8,000 rows cost as much as depth -1 (~250 ms) | depth 0: 0.44 ms, depth 1: 0.38 ms after (`bench/cdp-latency`) | `4bdd407`: read the live document under the engine lock |
| Script scan on every load did 14 substring searches per tag and lowercased a copy of the document per `<script>`; every command walked the whole tree for iframes; the CDP server rendered Markdown nobody reads | callgrind: 54% of load in the scan; 2,000-row load 31 -> 12 ms, `Runtime.evaluate 1+1` on 8,000 rows 6.9 -> 0.9 ms | `1044c26` |
| Puppeteer `::-p-text()` threw: `Document.parentNode` was `undefined` (Chrome: `null`) | found by re-recording the wire fixtures with the real clients | `a967438` |
| A `callFunctionOn` naming another page's object id ran on that page instead of failing as a foreign-world id | `object_ids_belong_to_the_page_that_minted_them` | `a967438` |
| `Runtime.addBinding` / `exposeFunction` bindings did not reach interpreted code | 6 `cdp_lifecycle` tests | `b07d35c` |
| `navigator.language/languages/maxTouchPoints`, geolocation ignored the emulation; page handlers ran with script execution disabled | `cdp_emulation`, `cdp_targets` | `d55fed5` |
| Python Playwright `eval_on_selector("a", "els => ...")` (absent `isFunction`) returned `null`; `:not() :is() :where() :has()` in a Playwright CSS selector matched nothing | found by the Scrapling head-to-head | `a91d39d` |
| Chromium was only found at `/opt/google/chrome/chrome` and refused to start as root | 22 `browser_acquisition_review` tests | `e388d36` |

## Open in webfold

* `real_world_stress::test_massive_document_throughput_and_scaling`: 5 MB extraction takes 217-314 ms against a 100 ms bound. Already logged in `bench/docs/DOD-REGISTER.md`; not established whether a regression.
* `1n` evaluates to the string `"n"` (Chrome reports that a BigInt cannot be serialized). By-value objects come back with sorted keys (`({b:1,a:2})` gives `{"a":2,"b":1}`). `getComputedStyle(document.body).display` is `inline` (Chrome: `block`). `webfold scrape <url> --json` prints Markdown, not JSON.
* `DOM.getDocument` at full depth costs ~250 ms on 8,000 rows (~40,000 nodes): output size plus two hash inserts per node; not optimised. `Target.closeTarget` takes ~17 ms.
* `folder-search` is slower with its saved index than without: the JSON cache is parsed on every call (0.5 s with, 0.37 s rebuilding 483 files); a CLI cannot amortise it.
* The offline `webfold scrape <url>` refuses loopback destinations by policy, so local-fixture benchmarks must drive the CDP server.
* One unexplained `engine-h2h` run where webfold failed 26 of 363 tasks (connection reset, then refused); not reproduced in 21 further repeats or a clean full run.

## Findings about the comparisons

* The competitive peers (Crawl4AI, Maxun, Steel, Firecrawl converter, OpenSERP) were run on 2026-09-15; an earlier version of the verification page wrongly listed them as not run. Full status per peer: `bench/docs/BENCHMARK-CATALOG.md`.
* Scrapling and xerj were added (`bench/scrapling-h2h`, `bench/xerj-h2h`). xerj is a search engine: the only shared job is local folder search (hit@1 0.846 webfold vs 0.783 xerj on 240 corpus-derived queries). Scrapling vs webfold on a JS page: 908 ms vs 3.3 ms; on a static fetch Scrapling is faster (9.3 vs 12.0 ms).
* Driving webfold through Python Playwright added ~5 ms per call and hid the 40 ms stall behind client overhead; a raw-CDP Rust lane (`bench/cdp-latency`) exposed it.
* `xerj autoindex` keeps a resume journal in `~/.xerj/autoindex`; after wiping a node's data directory, delete it or the next run skips every file and scores 0.0.
* The Chrome-for-Testing half of `kernel-contract` could not run: its `chrome_crashpad_handler` is not executable here. The port ran on Chromium 141.
* The WCXB data was re-fetched (the checkout used on 2026-11-03 was lost). The benchmark's `evaluate.py` is not run (the environment blocks unreviewed third-party code); its 40-line word-F1 is reimplemented in `bench/tests/harness/wcxb` and reproduces test F1 0.8146 and 0.8608 and, on the current build, dev 0.8351.

## Process

* Fixture servers in benchmarks must read a request to its blank line (it can arrive in several segments) and answer in one write with `TCP_NODELAY`; two of the first lane drafts were wrong in exactly these two ways.
* The Python lanes were ported to Rust (`bench/tests/harness/*`); an original was deleted only after its port reproduced the recorded result. Unported: the Scrapling arm (a Python library), `login-mfa/lane.mjs` (exercises unmodified puppeteer-core), `bench/external-eval/`, `bench/stealth/PROBES/`, `competitive/contract_checks` and the warc bench (they wrap Python peer libraries or are archives), and Lexbench's vendored runner.
