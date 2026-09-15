# Webfold competitive scorecard

Evidence cut: 2026-09-15 Australia/Hobart. This is the first execution
scorecard for the reviewed protocol. It separates quality, completion,
performance and capability coverage; it does not average unlike tasks.

## Measured rows

| Track | Peer | Webfold result | Peer result | Status and boundary |
|---|---|---:|---:|---|
| T2 local HTTP, 5 x 50 pages | Crawl4AI 0.9.3 | 250/250 markers; median 90.55 docs/s | 250/250 markers; median 8.19 docs/s | **DIRECTIONAL**: 11.74x paired median and lower sampled command RSS (27,284 vs 120,124 KiB); marker smoke quality, browser process-tree RSS, cost and independent intervals remain open |
| T1 saved HTML component | Firecrawl converter | median 15,475 ns | median 521,299 ns | **DIRECTIONAL COMPONENT**: 33.69x lower component time; not a full Firecrawl API/crawl run and independent-gold quality is open |
| T5 saved SERP parser, 19 cases | OpenSERP | **19/19 exact normalized cases** (six engines; result/empty/captcha/blocked) | All six parser-unit packages pass; 19 real parser fixtures replayed | **FIELD PARITY; PERFORMANCE UNMEASURED**: parser-only timing still needs a paired harness |

## Open rows

## Robustness and load boundary

The candidate passed the transport portion of the loopback k6 runs (14/14
smoke iterations and 214/214 normal iterations completed, with zero dropped
iterations and zero protocol or WebSocket errors). The declared content/task
thresholds failed on 429/503 navigations: the expected HTTP statuses were
observed, but the CDP DOM task did not complete as a successful content task.
Smoke median/p95 operation time was 223/642.6 ms; normal staged-load
median/p95 was 182.5/530 ms. These are candidate-only robustness observations,
not a peer win or a whole-host capacity claim. See
`benchmarks/competitive/robustness/RESULT-20260915.md` and the ignored raw run
directories for the complete evidence.

The recovery profile completed its scheduled stages but failed the stability
gate: 117 dropped iterations and p95 operation time of 5,473.2 ms under the
16-iteration/second overload and return to baseline. Protocol and WebSocket
errors stayed at zero, which locates the current boundary in task queueing and
completion rather than framing.

The spike profile likewise failed the stability gate: 303 completed iterations,
76 dropped iterations, and 5,003 ms p95 operation time at the 2-to-16
iterations/second schedule. The full library suite is now green at 186/186.

The bounded stability profile sustained 4 iterations/second for 75 seconds
(301 completed, 0 dropped, 184 ms median and 534 ms p95). Its only failures
were the known 429/503 content-task cases, so transport stability is supported
at that rate while full error-response correctness remains open.

| Peer | Applicable work | Current status | What is needed |
|---|---|---|---|
| Maxun | T3/T4/T7/T8 | **MEASURED CORE + WEBFOLD CONTRACT** | Maxun core: 5/5 exact local click/extract workflows; median 6.08 s and sampled RSS 214,120 KiB. Webfold's Maxun-shaped workflow contract: 5/5 Page 2 results, median 7.92 ms and p95 15.92 ms in the same local fixture. These are different process/browser scopes; full Maxun app stack, whole-stack memory and cost remain open |
| Firecrawl full stack | T1/T2/T3/T4/T7/T8 | **UNVERIFIED/BLOCKED** | The public scrape-evals workflow requires restricted repository access and credentials; run a self-hosted pinned stack or obtain the authorized eval surface |
| Steel | T3/T8 | **MEASURED** | Cold 5/5 exact workflows, median 1,542.52 ms (p95 1,931.75 ms); warm 5/5, median 204.65 ms; scrape/screenshot/PDF quick actions returned HTTP 200. Server startup, whole-stack memory, cost and independent rendering quality remain open |

## Webfold capability baseline

The existing dirty Fold build now exposes seven MCP tools, including
`webfold_serp_normalize` and `webfold_workflow` alongside fetch/headless/search,
social and PDF surfaces. CDP Browser.getVersion responded, while
Page.printToPDF and Page.captureScreenshot returned unsupported-method errors.
These are functional observations from the capability probe, not performance or
customer-outcome claims. The standalone Webfold dependency build remains
blocked, so the binary is labelled as a supplied dirty Fold build.

## How to read “beats all”

The target is not met by the current evidence. A strict all-front result would
need every applicable peer row to pass its independent quality/completion gate
and beat the predeclared performance interval while also reporting whole-stack
memory and actual cost. The current Crawl4AI, Firecrawl and Steel rows show
useful directional speed observations; OpenSERP exposes a real Webfold parser
gap; and the full Maxun application plus full Firecrawl have not yet produced
matched runs. No blanket
“Webfold beats everything” claim is justified.

Raw evidence and reproduction commands are in:

- [Crawl4AI report](crawl4ai/REPORT.md)
- [OpenSERP report](openserp/REPORT.md)
- [Firecrawl/Maxun report](firecrawl_maxun/REPORT.md)
- [Steel report](steel/REPORT.md)
- [Capability probe](capabilities/summary.json)
