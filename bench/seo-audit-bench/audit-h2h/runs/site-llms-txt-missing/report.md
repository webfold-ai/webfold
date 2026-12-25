# Webfold Audit - http://127.0.0.1:18503

Run 2026-12-23T11:19:13.691Z · mode url · 7 pages · mean score 71%

robots.txt read · llms.txt absent · 74 findings (warn + fail)

Non-gating: this run reports. It does not block a change.

## Signals that fired

| signal | label | fail | warn | n/a |
|---|---|---:|---:|---:|
| `ai-bot-access` | AI bot access | 0 | 7 | 0 |
| `citation-density` | Citation density | 7 | 0 | 0 |
| `faq-schema` | FAQ schema | 7 | 0 | 0 |
| `https` | HTTPS | 7 | 0 | 0 |
| `json-ld-relevance` | JSON-LD type relevance | 0 | 7 | 0 |
| `llms-txt-presence` | llms.txt presence | 7 | 0 | 0 |
| `outbound-authority-links` | Outbound authority links | 7 | 0 | 0 |
| `quotations` | Direct quotations | 7 | 0 | 0 |
| `youtube-embed` | YouTube embed | 7 | 0 | 0 |
| `readability` | Readability | 0 | 6 | 0 |
| `first-person` | First-person evidence | 1 | 0 | 0 |
| `h2-coverage` | H2 coverage | 0 | 1 | 0 |
| `length` | Page length | 1 | 0 | 0 |
| `structural-depth` | Structural depth (GEO-SFE) | 0 | 1 | 0 |
| `tables` | Tables | 1 | 0 | 0 |
| `no-js-content` | Main text without JavaScript | 0 | 0 | 7 |
| `product-description-opening` | Product description opening | 0 | 0 | 7 |

## http://127.0.0.1:18503/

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
| `citation-density` | fail | {"outboundLinks":0,"words":142,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":72,"wordsPerSentence":9.8,"syllablesPerWord":1.5,"lettersPerWord":4.7,"wordsPerParagraph":43,"mobileLinesPerParagraph":7} |
| `length` | fail | {"words":142} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |
| `llms-txt-presence` | fail | {"llmsTxt":false} |
| `first-person` | fail | {"language":"en","firstPersonSentences":0,"sentences":12} |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18503/about.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":988,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":72,"wordsPerSentence":16.9,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":51,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |
| `llms-txt-presence` | fail | {"llmsTxt":false} |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18503/contact.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":978,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":16.7,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":47,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |
| `llms-txt-presence` | fail | {"llmsTxt":false} |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18503/privacy.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":991,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":77,"wordsPerSentence":16.6,"syllablesPerWord":1.3,"lettersPerWord":4.5,"wordsPerParagraph":51,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |
| `llms-txt-presence` | fail | {"llmsTxt":false} |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18503/terms.html

Score 78% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 67% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":975,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |
| `llms-txt-presence` | fail | {"llmsTxt":false} |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18503/authors/ana-reyes.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":980,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":72,"wordsPerSentence":16.4,"syllablesPerWord":1.4,"lettersPerWord":4.7,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |
| `llms-txt-presence` | fail | {"llmsTxt":false} |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18503/editorial-policy.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":975,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":16.9,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |
| `llms-txt-presence` | fail | {"llmsTxt":false} |

Not applicable: `no-js-content`, `product-description-opening`

