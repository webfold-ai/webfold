# Firecrawl and Maxun versus Webfold: bounded report

## Firecrawl conversion smoke

Status: **MEASURED COMPONENT ONLY**.

On the same saved fixture and 25 warm conversions, the pinned Firecrawl
converter had a median conversion time of 521,299 ns. Webfold's existing Rust
content component had a median of 15,475 ns, or 33.69x lower component time.
This is not a full Firecrawl scrape/crawl/API comparison: browser startup,
network, retries, orchestration, process-tree resources and monetary cost are
outside this lane.

The fixture's simple output checks also expose a quality trade-off. Firecrawl
preserved a complete GFM table and rust code fence but leaked the fixture's
navigation/marketing text. Webfold omitted those prohibited tokens, while its
generic component resolved the relative guide link against the adapter base
URL and emitted a less complete table/code representation. The independent
T1 quality gate is therefore UNMEASURED; the timing number is directional.

## Maxun workflow

Status: **MEASURED CORE WORKFLOW ONLY**.

The pinned maxun-core source was built after installing its missing local
build tools (TypeScript and rimraf). Five cold local Chromium runs executed the
authored click-then-schema-extract workflow: all 5/5 produced Page 2, with a
median whole-process time of 6.08 s, maximum 6.49 s and median sampled command
RSS of 214,120 KiB. Raw logs and resource lines are in raw/maxun-runs/ and the
aggregate is raw/maxun-t3.json.

This is Maxun core conformance, not the full Maxun application. The workflow
fixture is newly authored, its status check is a smoke contract, and the
documented service stack, browser process-tree accounting and monetary cost
remain outside this lane. It cannot establish an all-front comparison.

On the same served page, Webfold now exposes a Maxun-shaped workflow contract
through `webfold workflow` and MCP `webfold_workflow`. Five cold local runs
reached the required Page 2 state and returned the structured status field on
every run. The Webfold process median was 7.92 ms and the observed maximum/p95
was 15.92 ms; this excludes a separate browser process because Webfold's
headless engine is in-process. It is a conformance and architecture observation,
not a whole-stack latency or cost win against Maxun's Chromium process.

The prior generic headless output remains in raw/webfold-t3-headless.txt as the
before measurement. The new aggregate is raw/webfold-t3-workflow.json.

Firecrawl's official scrape-evals workflow is also a separate restricted
surface requiring organisation access and credentials; this local converter
lane must not be described as a reproduction of that evaluation.
