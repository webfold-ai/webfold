# Webfold Audit - http://127.0.0.1:18510

Run 2026-12-23T11:19:30.143Z · mode url · 8 pages · mean score 63%

robots.txt read · llms.txt read · 96 findings (warn + fail)

Non-gating: this run reports. It does not block a change.

## Signals that fired

| signal | label | fail | warn | n/a |
|---|---|---:|---:|---:|
| `ai-bot-access` | AI bot access | 0 | 8 | 0 |
| `citation-density` | Citation density | 8 | 0 | 0 |
| `faq-schema` | FAQ schema | 8 | 0 | 0 |
| `https` | HTTPS | 8 | 0 | 0 |
| `json-ld-relevance` | JSON-LD type relevance | 1 | 7 | 0 |
| `outbound-authority-links` | Outbound authority links | 8 | 0 | 0 |
| `quotations` | Direct quotations | 8 | 0 | 0 |
| `youtube-embed` | YouTube embed | 8 | 0 | 0 |
| `readability` | Readability | 0 | 7 | 1 |
| `first-person` | First-person evidence | 2 | 0 | 0 |
| `h2-coverage` | H2 coverage | 1 | 1 | 0 |
| `length` | Page length | 2 | 0 | 0 |
| `structural-depth` | Structural depth (GEO-SFE) | 1 | 1 | 0 |
| `tables` | Tables | 2 | 0 | 0 |
| `author-byline` | Author byline | 1 | 0 | 0 |
| `canonical` | Canonical URL | 1 | 0 | 0 |
| `contact-info` | Contact info | 1 | 0 | 0 |
| `date-markup` | Date markup | 1 | 0 | 0 |
| `freshness` | Freshness | 1 | 0 | 0 |
| `h1-quality` | H1 quality | 1 | 0 | 0 |
| `internal-linking` | Internal linking | 1 | 0 | 0 |
| `json-ld-presence` | JSON-LD presence | 1 | 0 | 0 |
| `json-ld-validity` | JSON-LD validity | 1 | 0 | 0 |
| `lists` | Lists | 1 | 0 | 0 |
| `meta-description` | Meta description | 1 | 0 | 0 |
| `open-graph` | Open Graph metadata | 1 | 0 | 0 |
| `privacy-terms` | Privacy + terms | 1 | 0 | 0 |
| `twitter-card` | Twitter card | 1 | 0 | 0 |
| `viewport` | Viewport meta | 1 | 0 | 0 |
| `alt-text` | Alt-text | 0 | 0 | 1 |
| `no-js-content` | Main text without JavaScript | 0 | 0 | 8 |
| `product-description-opening` | Product description opening | 0 | 0 | 8 |

## http://127.0.0.1:18510/

Score 55% · coverage 33/49 signals · HTTP 200

structure 74% · authority 57% · content 17% · trust 75% · eeat 67%

| signal | status | evidence |
|---|---|---|
| `structural-depth` | warn | {"depth":2,"levelSkips":0,"levels":[1,2]} |
| `json-ld-relevance` | warn | {"types":["organization","website","person","collectionpage"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `h2-coverage` | warn | {"h2Count":1} |
| `tables` | fail | {"tables":0,"structuredTables":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":145,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":9.3,"syllablesPerWord":1.5,"lettersPerWord":4.8,"wordsPerParagraph":43,"mobileLinesPerParagraph":7} |
| `length` | fail | {"words":145} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |
| `first-person` | fail | {"language":"en","firstPersonSentences":0,"sentences":13} |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18510/about.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":972,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":16.9,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18510/contact.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":994,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":71,"wordsPerSentence":16.7,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":48,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18510/privacy.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":978,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":16.7,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18510/terms.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":990,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":71,"wordsPerSentence":16.5,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18510/authors/ana-reyes.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":970,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":16.8,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18510/editorial-policy.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":983,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":17.1,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18510/broken.html

Score 6% · coverage 31/49 signals · HTTP 500

structure 10% · authority 14% · content 0% · trust 8% · eeat 0%

| signal | status | evidence |
|---|---|---|
| `structural-depth` | fail | {"depth":1,"levelSkips":0,"levels":[1]} |
| `internal-linking` | fail | {"internalLinks":0} |
| `json-ld-presence` | fail | {"blockCount":0} |
| `json-ld-validity` | fail | {"reason":"no JSON-LD blocks"} |
| `json-ld-relevance` | fail | {"types":[]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `h1-quality` | fail | {"count":1,"length":8,"text":"HTTP 500"} |
| `h2-coverage` | fail | {"h2Count":0} |
| `lists` | fail | {"lists":0,"listsWith3PlusItems":0} |
| `tables` | fail | {"tables":0,"structuredTables":0} |
| `open-graph` | fail | {"present":[],"missing":["og:title","og:description","og:image","og:type"]} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":2,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `author-byline` | fail | {"schemaAuthor":false,"metaAuthor":false,"relAuthor":false,"textByline":false} |
| `date-markup` | fail | {"dateSignals":0} |
| `freshness` | fail | {"reason":"no date markup"} |
| `length` | fail | {"words":2} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |
| `canonical` | fail | {"canonical":null} |
| `viewport` | fail | {"viewport":false} |
| `twitter-card` | fail | {"card":null,"hasImage":false} |
| `meta-description` | fail | {"length":0} |
| `first-person` | fail | {"language":"en","firstPersonSentences":0,"sentences":1} |
| `privacy-terms` | fail | {"privacy":false,"terms":false} |
| `contact-info` | fail | {"mailto":false,"tel":false,"contactLink":false,"emailInText":false} |

Not applicable: `no-js-content`, `alt-text`, `readability`, `product-description-opening`

