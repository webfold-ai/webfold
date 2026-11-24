# Firecrawl and Maxun competitive benchmark evidence

This directory holds two separate measurements. Firecrawl has a runnable
conversion-only adapter for the pinned Go HTML-to-Markdown library. Maxun has
an authored browser workflow fixture and a measured maxun-core run after
installing the missing local build tools. Neither result represents the hosted
Firecrawl API or the full Maxun application.

Firecrawl source: firecrawl/firecrawl at
51bdd34f1ae5983dde2fedb66a867e048d0886d5. The adapter uses the product's
html-to-markdown converter and GitHub-flavoured/code-block plugins. The
Webfold arm uses the existing Rust content_demo_bench primitive. Both arms
warm once, then time 25 conversions of the same saved HTML bytes; file reads
and JSON output are outside the measured loop.

Maxun source: getmaxun/maxun at
5b946a3d7c0676e53da92900c311e5ab21af4772. The T3 and T4 JSON fixtures are
new conformance cases, not an official Maxun benchmark. The measured core run
uses local Chromium; a full application run still needs the documented service
stack.

Reproduce the core workflow with the pinned scratch checkout:

    MAXUN_CORE_ROOT=/home/ctown/projects/.agent-work/webfold-competitive/firecrawl-maxun/upstream/maxun/maxun-core +      node bench/scripts/maxun-core-runner.js fixtures/maxun_t3_click_then_extract.json http://127.0.0.1:18490
