# WPT (Web Platform Tests) — vendored as a reference corpus

The actual WPT corpus is NOT vendored here because it is large
(>1.5GB across 80,000+ tests) and we want the substrate's
regression surface to use a stable, public mirror. The pointer:

- Upstream: https://github.com/web-platform-tests/wpt
- License: BSD-3-Clause (license-clean)
- Subset relevant to webfold: HTML, CSS, DOM, URL, fetch, XHR,
  WebSocket, Web Workers, Web Storage. Subsetting is per-track
  and lives in `bench/wpt-subset/`.

The webfold substrate's WPT lane:

1. `webfold bench wpt` runs the HTML/CSS/URL/DOM subset of WPT
   through `webfold::fetch` + `webfold::extract`. The
   pass/fail rate is the substrate's HTML-fidelity regression
   surface.
2. The WPT result is one of the three columns in every
   competitive comparison: quality (vs the WPT golden),
   latency (median over 7 cold + 7 hot samples), RSS peak.
3. The WPT lane does NOT require a real browser. WPT is HTML
   and CSS — the substrate (`webfold::fetch` +
   `webfold::html_extract`) handles it. The Lexbench task
   suite is for the real-browser lanes (CDP, WebDriver).

See `bench/parity-harness/REGRESSION-PLAN.md` §2 for the fixture-
registry plan that the WPT subset feeds into.
