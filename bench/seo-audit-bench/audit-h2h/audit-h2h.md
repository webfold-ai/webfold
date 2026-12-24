# Webfold Audit vs the SEO audit bench

- Fixture sites scored: **16**
- Planted defects: **118**
- Claimed by a signal that evaluates the defect: **18 defect kinds**
- Detected: **15 of 18**, **15 of 16 measurable** (17 raw before baseline removal)
- Lost to the clean-page baseline: **2** - `robots-blocks-ai-crawlers` (`ai-bot-access` fires on 100% of clean pages); `thin-content` (`length` fires on 8% of clean pages)
- Not detected among the measurable: **1**: `table-no-headers`
- Claimed mappings whose signal is itself in the baseline: **3**: `robots-blocks-ai-crawlers`, `table-no-headers`, `thin-content` - a raw hit on these would be removed; only the two that did fire count as losses above.

## Per claimed defect

| defect | planted | mapped signals | signal in baseline | detected (raw) | detected (baseline removed) |
|---|---:|---|---:|---:|---:|
| `author-byline-missing` | 1 | `author-byline` | no | 1 | 1 |
| `canonical-missing` | 1 | `canonical` | no | 1 | 1 |
| `content-dates-missing` | 1 | `date-markup` | no | 1 | 1 |
| `description-missing` | 1 | `meta-description` | no | 1 | 1 |
| `h1-duplicate` | 1 | `h1-quality` | no | 1 | 1 |
| `h1-missing` | 1 | `h1-quality` | no | 1 | 1 |
| `image-alt-missing` | 1 | `alt-text` | no | 1 | 1 |
| `json-ld-invalid` | 1 | `json-ld-validity` | no | 1 | 1 |
| `llms-txt-missing` | 1 | `llms-txt-presence` | no | 1 | 1 |
| `og-description-missing` | 1 | `open-graph` | no | 1 | 1 |
| `og-image-missing` | 1 | `open-graph` | no | 1 | 1 |
| `og-title-missing` | 1 | `open-graph` | no | 1 | 1 |
| `privacy-link-missing` | 1 | `privacy-terms` | no | 1 | 1 |
| `robots-blocks-ai-crawlers` | 1 | `ai-bot-access` | yes | 1 | 0 |
| `table-no-headers` | 1 | `tables` | yes | 0 | 0 |
| `thin-content` | 1 | `length` | yes | 1 | 0 |
| `twitter-card-missing` | 1 | `twitter-card` | no | 1 | 1 |
| `viewport-missing` | 1 | `viewport` | no | 1 | 1 |

## Mappings dropped (the signal cannot fail on the defect)

16 claimed mappings are not in the table above: the signal does not evaluate the defect, so it cannot fail when the defect is present. A mapping that cannot fail is not a detection claim.

| defect | signal it was mapped to | why it cannot evaluate the defect |
|---|---|---|
| `canonical-fragment` | `canonical` | the signal checks only that a canonical tag is present; the target, host, fragment and multiplicity are Action Center evidence, not this signal |
| `canonical-multiple` | `canonical` | the signal reads the first canonical tag's presence, not how many there are |
| `canonical-other-host` | `canonical` | the signal does not resolve the canonical target's host |
| `canonical-redirect-target` | `canonical` | the signal does not follow or compare the canonical target |
| `zoom-disabled` | `viewport` | the signal checks that the viewport meta tag is present, not what it contains |
| `multiple-descriptions` | `meta-description` | the signal reads the first description tag's length only |
| `broken-internal-link` | `internal-linking` | the signal counts internal links; it never resolves them |
| `excessive-links` | `internal-linking` | the signal counts internal links but has no upper bound to exceed |
| `empty-heading` | `h2-coverage` | the signal counts h2 elements; an empty h2 still counts |
| `heading-level-skip` | `h2-coverage` | the signal counts h2 elements; it does not read the heading level sequence |
| `breadcrumb-malformed` | `json-ld-validity` | the planted BreadcrumbList is valid JSON-LD with a schema.org context and an @type; missing position/item is not what this signal checks |
| `jsonld-missing-type` | `json-ld-validity` | the planted block without an @type is still valid JSON-LD with a schema.org context; the signal checks parse validity and context, and the recorded run raised no finding on the @type-less node |
| `article-headline-missing` | `json-ld-relevance` | the signal checks whether any high-value @type is present, not whether an Article has a headline |
| `product-no-offers` | `json-ld-relevance` | the signal checks @type presence, not a Product's offers |
| `local-business-no-address` | `json-ld-relevance` | the signal checks @type presence, not a LocalBusiness's address |
| `keyword-stuffing` | `info-density` | info-density is not a registered signal |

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

- `site-llms-txt-missing`: 7 visits on 7 clean pages, signal(s) `llms-txt-presence`; its planted site-scoped defect is `llms-txt-missing`.
- A site-scoped defect is planted once for its site, and the scorer calls a page clean when it ignores site-scope defects, so the visits above are one defect counted on each of its own site's clean pages - not independent false positives.
- Other false positives, not attributable to a site-scoped defect: **0**

## Findings the bench does not cover (the audit's own vocabulary)

Novel: a signal that never fires on the clean fixture, so it is evidence of a change.

| signal | page-visits across the defect sites |
|---|---:|
| `freshness` | 7 |
| `internal-linking` | 6 |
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
| `json-ld-relevance` | 112 | 58% |
| `structural-depth` | 24 | 8% |
| `first-person` | 23 | 8% |
| `h2-coverage` | 22 | 8% |

