# Webfold Audit - https://webfold.ai

Run 2026-12-23T11:22:45.853Z · mode url · 12 pages · mean score 69%

robots.txt read · llms.txt read · 109 findings (warn + fail)

Non-gating: this run reports. It does not block a change.

## Signals that fired

| signal | label | fail | warn | n/a |
|---|---|---:|---:|---:|
| `faq-schema` | FAQ schema | 12 | 0 | 0 |
| `outbound-authority-links` | Outbound authority links | 11 | 1 | 0 |
| `quotations` | Direct quotations | 12 | 0 | 0 |
| `youtube-embed` | YouTube embed | 12 | 0 | 0 |
| `author-byline` | Author byline | 10 | 0 | 0 |
| `date-markup` | Date markup | 8 | 0 | 0 |
| `freshness` | Freshness | 8 | 0 | 0 |
| `tables` | Tables | 8 | 0 | 0 |
| `json-ld-relevance` | JSON-LD type relevance | 0 | 7 | 0 |
| `readability` | Readability | 1 | 5 | 0 |
| `first-person` | First-person evidence | 3 | 2 | 0 |
| `length` | Page length | 1 | 4 | 0 |
| `meta-description` | Meta description | 0 | 3 | 0 |
| `h1-quality` | H1 quality | 0 | 1 | 0 |
| `alt-text` | Alt-text | 0 | 0 | 12 |
| `no-js-content` | Main text without JavaScript | 0 | 0 | 12 |
| `product-description-opening` | Product description opening | 0 | 0 | 12 |

## https://webfold.ai/

Score 75% · coverage 32/49 signals · HTTP 200

structure 83% · authority 43% · content 67% · trust 92% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `tables` | fail | {"tables":0,"structuredTables":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":["trust.webfold.ai","linkedin.com"],"trustedSources":[]} |
| `quotations` | fail | {"quotations":0} |
| `date-markup` | fail | {"dateSignals":0} |
| `freshness` | fail | {"reason":"no date markup"} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `meta-description` | warn | {"length":217} |

Not applicable: `no-js-content`, `alt-text`, `product-description-opening`

## https://webfold.ai/about/

Score 64% · coverage 32/49 signals · HTTP 200

structure 79% · authority 29% · content 33% · trust 100% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `tables` | fail | {"tables":0,"structuredTables":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":["trust.webfold.ai","linkedin.com"],"trustedSources":[]} |
| `quotations` | fail | {"quotations":0} |
| `author-byline` | fail | {"schemaAuthor":false,"metaAuthor":false,"relAuthor":false,"textByline":false} |
| `date-markup` | fail | {"dateSignals":0} |
| `freshness` | fail | {"reason":"no date markup"} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":43,"wordsPerSentence":12.4,"syllablesPerWord":1.8,"lettersPerWord":5.5,"wordsPerParagraph":22,"mobileLinesPerParagraph":4} |
| `length` | warn | {"words":466} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |

Not applicable: `no-js-content`, `alt-text`, `product-description-opening`

## https://webfold.ai/agent-onboarding/

Score 53% · coverage 32/49 signals · HTTP 200

structure 79% · authority 29% · content 17% · trust 100% · eeat 67%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `tables` | fail | {"tables":0,"structuredTables":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":["trust.webfold.ai","linkedin.com"],"trustedSources":[]} |
| `quotations` | fail | {"quotations":0} |
| `author-byline` | fail | {"schemaAuthor":false,"metaAuthor":false,"relAuthor":false,"textByline":false} |
| `date-markup` | fail | {"dateSignals":0} |
| `freshness` | fail | {"reason":"no date markup"} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":8.2,"syllablesPerWord":1.5,"lettersPerWord":4.6,"wordsPerParagraph":13,"mobileLinesPerParagraph":2} |
| `length` | fail | {"words":391} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `first-person` | fail | {"language":"en","firstPersonSentences":0,"sentences":17} |

Not applicable: `no-js-content`, `alt-text`, `product-description-opening`

## https://webfold.ai/agents/

Score 65% · coverage 32/49 signals · HTTP 200

structure 79% · authority 29% · content 50% · trust 100% · eeat 83%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `tables` | fail | {"tables":0,"structuredTables":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":["trust.webfold.ai","linkedin.com"],"trustedSources":[]} |
| `quotations` | fail | {"quotations":0} |
| `author-byline` | fail | {"schemaAuthor":false,"metaAuthor":false,"relAuthor":false,"textByline":false} |
| `date-markup` | fail | {"dateSignals":0} |
| `freshness` | fail | {"reason":"no date markup"} |
| `length` | warn | {"words":465} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `first-person` | warn | {"language":"en","firstPersonSentences":1,"sentences":24} |

Not applicable: `no-js-content`, `alt-text`, `product-description-opening`

## https://webfold.ai/api/

Score 64% · coverage 32/49 signals · HTTP 200

structure 79% · authority 29% · content 50% · trust 92% · eeat 83%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `tables` | fail | {"tables":0,"structuredTables":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":["trust.webfold.ai","linkedin.com"],"trustedSources":[]} |
| `quotations` | fail | {"quotations":0} |
| `author-byline` | fail | {"schemaAuthor":false,"metaAuthor":false,"relAuthor":false,"textByline":false} |
| `date-markup` | fail | {"dateSignals":0} |
| `freshness` | fail | {"reason":"no date markup"} |
| `length` | warn | {"words":488} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `meta-description` | warn | {"length":180} |
| `first-person` | warn | {"language":"en","firstPersonSentences":1,"sentences":30} |

Not applicable: `no-js-content`, `alt-text`, `product-description-opening`

## https://webfold.ai/archive/

Score 61% · coverage 32/49 signals · HTTP 200

structure 79% · authority 29% · content 50% · trust 100% · eeat 67%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `tables` | fail | {"tables":0,"structuredTables":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":["trust.webfold.ai","linkedin.com"],"trustedSources":[]} |
| `quotations` | fail | {"quotations":0} |
| `author-byline` | fail | {"schemaAuthor":false,"metaAuthor":false,"relAuthor":false,"textByline":false} |
| `date-markup` | fail | {"dateSignals":0} |
| `freshness` | fail | {"reason":"no date markup"} |
| `length` | warn | {"words":472} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `first-person` | fail | {"language":"en","firstPersonSentences":0,"sentences":26} |

Not applicable: `no-js-content`, `alt-text`, `product-description-opening`

## https://webfold.ai/australian-privacy-principles/

Score 65% · coverage 32/49 signals · HTTP 200

structure 79% · authority 36% · content 33% · trust 100% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `tables` | fail | {"tables":0,"structuredTables":0} |
| `outbound-authority-links` | warn | {"authorityHosts":["oaic.gov.au"],"count":1,"authorityKinds":{"oaic.gov.au":"official"},"otherHosts":["trust.webfold.ai","linkedin.com"],"trustedSources":[]} |
| `quotations` | fail | {"quotations":0} |
| `author-byline` | fail | {"schemaAuthor":false,"metaAuthor":false,"relAuthor":false,"textByline":false} |
| `date-markup` | fail | {"dateSignals":0} |
| `freshness` | fail | {"reason":"no date markup"} |
| `readability` | fail | {"language":"en","formula":"flesch","readingScore":28,"wordsPerSentence":14.2,"syllablesPerWord":1.9,"lettersPerWord":5.8,"wordsPerParagraph":41,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |

Not applicable: `no-js-content`, `alt-text`, `product-description-opening`

## https://webfold.ai/benchmarks/

Score 67% · coverage 32/49 signals · HTTP 200

structure 79% · authority 29% · content 50% · trust 92% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `tables` | fail | {"tables":0,"structuredTables":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":["trust.webfold.ai","linkedin.com"],"trustedSources":[]} |
| `quotations` | fail | {"quotations":0} |
| `author-byline` | fail | {"schemaAuthor":false,"metaAuthor":false,"relAuthor":false,"textByline":false} |
| `date-markup` | fail | {"dateSignals":0} |
| `freshness` | fail | {"reason":"no date markup"} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":81,"wordsPerSentence":5,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":5,"mobileLinesPerParagraph":1} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `meta-description` | warn | {"length":171} |

Not applicable: `no-js-content`, `alt-text`, `product-description-opening`

## https://webfold.ai/benchmarks/browser-compatibility/

Score 84% · coverage 32/49 signals · HTTP 200

structure 92% · authority 71% · content 67% · trust 100% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":["trust.webfold.ai","linkedin.com"],"trustedSources":[]} |
| `quotations` | fail | {"quotations":0} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |

Not applicable: `no-js-content`, `alt-text`, `product-description-opening`

## https://webfold.ai/benchmarks/bulk-sitemap/

Score 77% · coverage 32/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 100% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":["trust.webfold.ai","linkedin.com"],"trustedSources":[]} |
| `quotations` | fail | {"quotations":0} |
| `author-byline` | fail | {"schemaAuthor":false,"metaAuthor":false,"relAuthor":false,"textByline":false} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":10.7,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":14,"mobileLinesPerParagraph":2} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |

Not applicable: `no-js-content`, `alt-text`, `product-description-opening`

## https://webfold.ai/benchmarks/crw-h2h/

Score 81% · coverage 32/49 signals · HTTP 200

structure 92% · authority 57% · content 67% · trust 100% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":["trust.webfold.ai","linkedin.com"],"trustedSources":[]} |
| `quotations` | fail | {"quotations":0} |
| `author-byline` | fail | {"schemaAuthor":false,"metaAuthor":false,"relAuthor":false,"textByline":false} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |

Not applicable: `no-js-content`, `alt-text`, `product-description-opening`

## https://webfold.ai/benchmarks/documents/

Score 69% · coverage 32/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 100% · eeat 67%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `h1-quality` | warn | {"count":1,"length":19,"text":"Document conversion"} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":["trust.webfold.ai","linkedin.com"],"trustedSources":[]} |
| `quotations` | fail | {"quotations":0} |
| `author-byline` | fail | {"schemaAuthor":false,"metaAuthor":false,"relAuthor":false,"textByline":false} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":72,"wordsPerSentence":8.3,"syllablesPerWord":1.5,"lettersPerWord":4.7,"wordsPerParagraph":8,"mobileLinesPerParagraph":2} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `first-person` | fail | {"language":"en","firstPersonSentences":0,"sentences":86} |

Not applicable: `no-js-content`, `alt-text`, `product-description-opening`

