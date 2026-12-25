# Webfold Audit vs the SEO audit bench

- Planted defects: **118** across 17 fixture sites
- Defects the audit claims (a signal maps): **34** in 34 defect kinds
- Claimed defects detected: **15** with the clean baseline removed (17 raw)

## Per claimed defect

| defect | planted | mapped signals | detected (raw) | detected (baseline removed) |
|---|---:|---|---:|---:|
| `article-headline-missing` | 1 | `json-ld-relevance` | 0 | 0 |
| `author-byline-missing` | 1 | `author-byline`, `byline-depth` | 1 | 1 |
| `breadcrumb-malformed` | 1 | `json-ld-validity` | 0 | 0 |
| `broken-internal-link` | 1 | `internal-linking` | 0 | 0 |
| `canonical-fragment` | 1 | `canonical` | 0 | 0 |
| `canonical-missing` | 1 | `canonical` | 1 | 1 |
| `canonical-multiple` | 1 | `canonical` | 0 | 0 |
| `canonical-other-host` | 1 | `canonical` | 0 | 0 |
| `canonical-redirect-target` | 1 | `canonical` | 0 | 0 |
| `content-dates-missing` | 1 | `date-markup` | 1 | 1 |
| `description-missing` | 1 | `meta-description` | 1 | 1 |
| `empty-heading` | 1 | `h2-coverage` | 0 | 0 |
| `excessive-links` | 1 | `internal-linking` | 0 | 0 |
| `h1-duplicate` | 1 | `h1-quality` | 1 | 1 |
| `h1-missing` | 1 | `h1-quality` | 1 | 1 |
| `heading-level-skip` | 1 | `h2-coverage` | 0 | 0 |
| `image-alt-missing` | 1 | `alt-text` | 1 | 1 |
| `json-ld-invalid` | 1 | `json-ld-validity` | 1 | 1 |
| `jsonld-missing-type` | 1 | `json-ld-validity` | 0 | 0 |
| `keyword-stuffing` | 1 | `info-density` | 0 | 0 |
| `llms-txt-missing` | 1 | `llms-txt-presence` | 1 | 1 |
| `local-business-no-address` | 1 | `json-ld-relevance` | 0 | 0 |
| `multiple-descriptions` | 1 | `meta-description` | 0 | 0 |
| `og-description-missing` | 1 | `open-graph` | 1 | 1 |
| `og-image-missing` | 1 | `open-graph` | 1 | 1 |
| `og-title-missing` | 1 | `open-graph` | 1 | 1 |
| `privacy-link-missing` | 1 | `privacy-terms` | 1 | 1 |
| `product-no-offers` | 1 | `json-ld-relevance` | 0 | 0 |
| `robots-blocks-ai-crawlers` | 1 | `ai-bot-access` | 1 | 0 |
| `table-no-headers` | 1 | `tables` | 0 | 0 |
| `thin-content` | 1 | `length` | 1 | 0 |
| `twitter-card-missing` | 1 | `twitter-card` | 1 | 1 |
| `viewport-missing` | 1 | `viewport` | 1 | 1 |
| `zoom-disabled` | 1 | `viewport` | 0 | 0 |

## Clean-page baseline (signals that fire on the clean fixture)

| signal | clean pages | class |
|---|---:|---|
| `faq-schema` | 100% | fixture-limit: a plain article has no FAQ |
| `outbound-authority-links` | 100% | fixture-limit: loopback origin, no authoritative external domain |
| `citation-density` | 100% | judgment: a short synthetic article cites little |
| `quotations` | 100% | judgment: no quoted source in the template |
| `readability` | 100% | heuristic: the audit's reading-level band on the template prose |
| `youtube-embed` | 100% | fixture-limit: no video on a static article |
| `ai-bot-access` | 100% | fixture-limit: offline run, no live bot probe |
| `json-ld-relevance` | 58% | unclassified |
| `structural-depth` | 8% | unclassified |
| `h2-coverage` | 8% | unclassified |
| `tables` | 8% | unclassified |
| `length` | 8% | unclassified |
| `first-person` | 8% | unclassified |

## Clean-page false positives (outside the baseline)

7 of 120 clean-page visits carry one (a warning or failure whose signal is not in the baseline above).

| signal | clean-page visits |
|---|---:|
| `llms-txt-presence` | 7 |

## Findings the bench does not cover (the audit's own vocabulary)

Novel: a signal that never fires on the clean fixture, so it is evidence of a change.

| signal | page-visits across the defect sites |
|---|---:|
| `freshness` | 7 |
| `json-ld-presence` | 6 |
| `lists` | 6 |
| `contact-info` | 6 |
| `page-weight` | 2 |
| `product-description-opening` | 1 |

Also fires on the clean fixture (baseline, not evidence):

| signal | page-visits | clean pages |
|---|---:|---:|
| `faq-schema` | 222 | 100% |
| `outbound-authority-links` | 222 | 100% |
| `citation-density` | 222 | 100% |
| `quotations` | 222 | 100% |
| `youtube-embed` | 222 | 100% |
| `readability` | 206 | 100% |
| `structural-depth` | 24 | 8% |
| `first-person` | 23 | 8% |

