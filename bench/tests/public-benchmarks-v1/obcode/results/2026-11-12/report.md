# OB-Code page-reading proxy: report (PROXY, not the Openbenchmarks metric; no rank on any board)

Run 2026-11-12T07:21:57Z; webfold v0.1.0 sha256 `0e0778e0e5182120`; tokenizer tiktoken 0.14.0 o200k_base; cap 16000 chars; trafilatura 2.3.1, readability-lxml 0.9, html2text 2025.4.15. Protocol: PROTOCOL.md.

## 1. What could be fetched (30 public tickets, 30 gold source URLs)

| status | pages |
|---|---|
| http_error | 8 |
| ok | 12 |
| robots_disallow | 10 |

| host | status counts |
|---|---|
| community.sap.com | robots_disallow: 10 |
| community.workday.com | http_error 404: 8 |
| doc.workday.com | ok: 2 |
| www.servicenow.com | ok: 10 |

Tickets with at least one primary needle: 24 of 30. Judge validation (official `score_needles`, gold passes and starter fails): 24 of 24 scored tickets.

## 2. Scorable pages (the table that would carry the comparison)

Pages fetched OK: 12. Of them, tickets with primary needles: 6. **Pages whose raw HTML contains every primary needle (the ceiling): 0.**

With a ceiling of zero pages no extractor can be scored: there is no recall, no gap and no comparison in this run, and none is claimed. Every ServiceNow page is a JavaScript application shell (the raw HTML is ~8.4 KB and contains no documentation text); the two Workday pages that loaded belong to tickets with no derivable primary needle; SAP community pages are disallowed by robots.txt for generic crawlers; the Workday OpenAPI file URLs return HTTP 404.

## 3. Per-page output size on pages that returned HTTP 200 (what each tool delivered; NOT recall)

| page | raw chars | webfold chars / o200k tokens | trafilatura chars / o200k tokens | readability chars / o200k tokens | html2text chars / o200k tokens | webfold_live chars / o200k tokens | webfold_live_render chars / o200k tokens |
|---|---|---|---|---|---|---|---|
| 10 www.servicenow.comversions-api.html | 8457 | 22 / 3 | 120 / 20 | 23 / 3 | 122 / 20 | 22 / 3 | 22 / 3 |
| 11 www.servicenow.comwsd_reservation_invitees-api | 8455 | 22 / 3 | 120 / 20 | 23 / 3 | 122 / 20 | 22 / 3 | 22 / 3 |
| 12 www.servicenow.comagent-api.html | 8457 | 22 / 3 | 120 / 20 | 23 / 3 | 122 / 20 | 22 / 3 | 22 / 3 |
| 13 www.servicenow.comc_AttachmentAPI.html | 8457 | 22 / 3 | 120 / 20 | 23 / 3 | 122 / 20 | 22 / 3 | 22 / 3 |
| 14 www.servicenow.comai-assets-inventory-api.html | 8457 | 22 / 3 | 120 / 20 | 23 / 3 | 122 / 20 | 22 / 3 | 22 / 3 |
| 15 www.servicenow.comc_ServiceCatalogAPI.html | 8457 | 22 / 3 | 120 / 20 | 23 / 3 | 122 / 20 | 22 / 3 | 22 / 3 |
| 16 www.servicenow.comexternal-content-ingestion-a | 8456 | 22 / 3 | 120 / 20 | 23 / 3 | 122 / 20 | 22 / 3 | 22 / 3 |
| 17 www.servicenow.comchangesets-api.html | 8457 | 22 / 3 | 120 / 20 | 23 / 3 | 122 / 20 | 22 / 3 | 22 / 3 |
| 18 www.servicenow.comservice-order-open-api.html | 8456 | 22 / 3 | 120 / 20 | 23 / 3 | 122 / 20 | 22 / 3 | 22 / 3 |
| 19 www.servicenow.comwsd_unified-search-api.html | 8456 | 22 / 3 | 120 / 20 | 23 / 3 | 122 / 20 | 22 / 3 | 22 / 3 |
| 26 doc.workday.comweb-services-and-api-integra | 151783 | 37631 / 7647 | 32087 / 6539 | 35756 / 7362 | 39619 / 8349 | 37743 / 7675 | 37743 / 7675 |
| 28 doc.workday.comusing-report-data-with-workd | 82482 | 11919 / 2488 | 11745 / 2429 | 11780 / 2461 | 14850 / 3263 | 11919 / 2488 | 11919 / 2488 |

ServiceNow rows: webfold, with and without `--render`, returns the 22-character placeholder `Loading application...` (`blocks_content: 1`, no signal that rendering failed). Whether a real browser would recover the documentation text from the same URL was not established here (no usable renderer), so this is recorded as an observation, not as a measured webfold gap.

## 4. False-positive control (other tickets' needle sets against each output; expected 0)

| extractor | trials | all-present |
|---|---|---|
| raw_html | 282 | 0 |
| webfold | 282 | 0 |
| trafilatura | 282 | 0 |
| readability | 282 | 0 |
| html2text | 282 | 0 |
| webfold_live | 466 | 0 |
| webfold_live_render | 466 | 0 |

## 5. What this does not show

Not task completion, not search quality, not the study's token totals, not a vendor comparison, no webfold rank; see PROTOCOL.md section 7. In this run the proxy could not be scored at all on the public set, which is itself the finding: the 30 public tickets' gold pages cannot be used as a static page-reading corpus from a polite, robots-compliant client without a JS renderer.
