# Webfold recording status

Historical 2026-09-15 ledger. Remote project state, external recordings and fixture conformance below have not been revalidated against the current checkout. Original scope and commands are retained; current findings are in [the adversarial review](../../docs/ADVERSARIAL-REVIEW.md).

Evidence cut: 2026-09-15 Australia/Hobart. The latest retained demo run is
under `/home/ctown/projects/.agent-work/marketing-checkouts/content-production/ptyktos-webfold-autofold-2026-09-14/results/` with UTC prefix `20260914T140...`.

The pack writes an asciinema-v2-compatible `terminal.cast` from emitted output;
its README explicitly says this is not a PTY recording. The latest seven Webfold
directories also contain `video.mp4` files. Their files are retained, but the
pack's run script does not establish the capture tool, screen source, audio, or
operator narration, so they are recorded as video artifacts rather than verified
live terminal casts. No claim below relies on video alone; each row points to its
machine-readable result.

| Scene | Run result | Cast artifact | Video artifact | What is actually shown | Recording boundary |
|---|---|---|---|---|---|
| `w1` saved HTML conversion | `MEASURED`; both arms 12/12 sparse named checks; component timing | present: `20260914T140826.341083Z-w1/terminal.cast` | present: `video.mp4` | five saved pages through Webfold and pinned Firecrawl converter | conversion component smoke; no full Firecrawl crawler/API, independent gold, or cost |
| `w2` live request | `MEASURED`; 9/9 usable-content checks per client | present: `20260914T140833.239056Z-w2/terminal.cast` | present: `video.mp4` | three public static URLs, local Webfold beside configured Firecrawl service | client-observed remote/local request timing; no provider parity or universal speed claim |
| `w3` metadata and links | `PASS`; loopback fixture field checks | present: `20260914T140854.854323Z-w3/terminal.cast` | present: `video.mp4` | HTTP status, title, source URL, text and resolved link | typed metadata/content fixture; not arbitrary structured extraction |
| `w4` search discovery | `PARTIAL`; Google/Bing fetched-unvalidated, DuckDuckGo challenge-like block, SearXNG unconfigured | present: `20260914T140855.381224Z-w4/terminal.cast` | present: `video.mp4` | honest external outcome classification | no ranking/relevance, freshness, or live parser quality claim |
| `w5` Common Crawl/WARC | `MEASURED`; three complete responses from bounded prefix | present: `20260914T140857.659699Z-w5/terminal.cast` | present: `video.mp4` | range bytes, selected WARC responses, HTML/Markdown conversion | three-response archive wiring check; no archive-scale quality or throughput |
| `w6` Wayback and Heritrix | `PARTIAL`; Wayback availability HTTP 429; latest Heritrix loopback capture 4/4 | present: `20260914T140900.863619Z-w6/terminal.cast` | present: `video.mp4` | rate-limited Wayback result and separate Heritrix lifecycle/WARC result | no live replay; Heritrix time includes JVM startup and is not a Webfold comparison |
| `w7` local index after source stop | `PASS`; three local queries after source shutdown | present: `20260914T140909.739284Z-w7/terminal.cast` | present: `video.mp4` | crawl once, stop source, query saved index | local index persistence/query behavior only; no MemoryFold/SangDB integration |

`p1` also has a cast and an MP4 in `20260914T140910.286676Z-p1/`, but its
machine-readable result is `BLOCKED`: the Bedrock `htmlfold` executable was
absent after an `ENOSPC` build failure. The artifact is therefore a blocked
attempt, not a PDF demo result. The seven AutoFold scenes have the same retained
cast/video pattern in `20260914T140910.310670Z-a1` through `a7`; they are
synthetic routing demonstrations and are outside this Webfold recording ledger.

## Missing recording faces

The following faces have a source-backed recipe or module but no retained video
run with an acceptance result:

| Face | Status | Required recording evidence |
|---|---|---|
| p1 Bedrock `htmlfold` versus WeasyPrint | `BLOCKED` | Build/configure the declared Bedrock binary, then retain the three matched fixture PDFs, `pdfinfo`, text diagnostics, page PNGs, resource lines and visual review |
| p2 PDF input to Markdown/chunks | `UNVERIFIED` | Known PDF, `pdffold` binary/hash, chunk count, non-empty text sentinels, JSONL and timing |
| p3 headless navigation/DOM/CDP | `PARTIAL` recipe | Per-operation JSON for navigation, title, selector, click, fill, evaluate and content on an owned loopback fixture |
| p4 CDP screenshot/print | `UNSUPPORTED` probe result | Retain the negative `-32601` methods now; positive recording requires implementing and testing the methods first |
| p5 sitemap map | `UNVERIFIED` | Current launcher, sitemap/index hashes, URL metadata, recursion and duplicate suppression; page bodies must remain unfetched |
| p6 batch/streaming crawl | `UNVERIFIED` | Fixture directory or current MCP call, event stream, counts, failures, retries, wall time and RSS |
| p7 social routes | `UNVERIFIED` | Platform registry plus one owned/public read/search/crawl result with auth/friction outcome and raw response |
| p8 proxy/FlareSolverr-compatible service | `UNVERIFIED` | Owned loopback request, service status, interception log, stop result; no CAPTCHA bypass claim |
| p9 SEO/structured/brand/diff | `UNVERIFIED` | Current launcher, deterministic fixture outputs, and separate provider/model/configuration for LLM extraction |
| p10 change watch | `UNVERIFIED` | Two snapshots, old/new hashes, classified diff, notification artifact and watcher lifecycle |
| p11 RSS/Atom/JSON Feed | `PLANNED` separate Bedrock surface | Configured fetcher plus explicit Bedrock command and wire-format result |
| p12 Office/XLSX/DOCX/PPTX and OCR | `PLANNED` | Named connector, fixture, output contract and current CLI/MCP entrypoint; source comments are not execution evidence |
| p13 standalone `pdfcn`/`htmlfold` source | `UNVERIFIED` source-only | Export/build a current executable and retain its command contract before recording |

The competitive robustness faces also have no recording: malformed inputs,
timeouts, retry/backoff storms, isolation, cancellation, restart/recovery,
soak, CPU/memory/disk limits, OOM behavior, protocol stress, and k6 load. Later
k6 scripts and a bounded results report exist under `robustness/`; this
recording ledger does not establish that those runs were recorded on video.
