# Webfold Audit - http://127.0.0.1:18501

Run 2026-12-23T11:18:54.191Z · mode url · 12 pages · mean score 72%

robots.txt read · llms.txt read · 108 findings (warn + fail)

Non-gating: this run reports. It does not block a change.

## Signals that fired

| signal | label | fail | warn | n/a |
|---|---|---:|---:|---:|
| `ai-bot-access` | AI bot access | 0 | 12 | 0 |
| `citation-density` | Citation density | 12 | 0 | 0 |
| `faq-schema` | FAQ schema | 12 | 0 | 0 |
| `https` | HTTPS | 12 | 0 | 0 |
| `outbound-authority-links` | Outbound authority links | 12 | 0 | 0 |
| `quotations` | Direct quotations | 12 | 0 | 0 |
| `readability` | Readability | 0 | 12 | 0 |
| `youtube-embed` | YouTube embed | 12 | 0 | 0 |
| `json-ld-relevance` | JSON-LD type relevance | 0 | 7 | 0 |
| `first-person` | First-person evidence | 1 | 0 | 0 |
| `h2-coverage` | H2 coverage | 0 | 1 | 0 |
| `length` | Page length | 1 | 0 | 0 |
| `structural-depth` | Structural depth (GEO-SFE) | 0 | 1 | 0 |
| `tables` | Tables | 1 | 0 | 0 |
| `no-js-content` | Main text without JavaScript | 0 | 0 | 12 |
| `product-description-opening` | Product description opening | 0 | 0 | 12 |

## http://127.0.0.1:18501/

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
| `citation-density` | fail | {"outboundLinks":0,"words":166,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":8.6,"syllablesPerWord":1.5,"lettersPerWord":4.8,"wordsPerParagraph":43,"mobileLinesPerParagraph":7} |
| `length` | fail | {"words":166} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |
| `first-person` | fail | {"language":"en","firstPersonSentences":0,"sentences":17} |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18501/about.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1001,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.9,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":51,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18501/contact.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":992,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":16.1,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":47,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18501/privacy.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":985,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":76,"wordsPerSentence":16.5,"syllablesPerWord":1.3,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18501/terms.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":997,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.9,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18501/authors/ana-reyes.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":998,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":72,"wordsPerSentence":15.9,"syllablesPerWord":1.4,"lettersPerWord":4.7,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18501/editorial-policy.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":997,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":76,"wordsPerSentence":16.4,"syllablesPerWord":1.3,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18501/articles/1.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":989,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":16,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18501/articles/2.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":989,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":16.3,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18501/articles/3.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1004,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":72,"wordsPerSentence":16.3,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":51,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18501/articles/4.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":987,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":16.2,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18501/articles/5.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":986,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":77,"wordsPerSentence":16.5,"syllablesPerWord":1.3,"lettersPerWord":4.4,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

