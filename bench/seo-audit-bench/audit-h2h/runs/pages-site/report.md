# Webfold Audit - http://127.0.0.1:18502

Run 2026-12-23T11:18:57.978Z · mode url · 116 pages · mean score 74%

robots.txt read · llms.txt read · 964 findings (warn + fail)

Non-gating: this run reports. It does not block a change.

## Signals that fired

| signal | label | fail | warn | n/a |
|---|---|---:|---:|---:|
| `ai-bot-access` | AI bot access | 0 | 116 | 0 |
| `citation-density` | Citation density | 114 | 2 | 0 |
| `faq-schema` | FAQ schema | 116 | 0 | 0 |
| `https` | HTTPS | 116 | 0 | 0 |
| `outbound-authority-links` | Outbound authority links | 116 | 0 | 0 |
| `quotations` | Direct quotations | 116 | 0 | 0 |
| `youtube-embed` | YouTube embed | 116 | 0 | 0 |
| `readability` | Readability | 0 | 110 | 1 |
| `json-ld-relevance` | JSON-LD type relevance | 1 | 7 | 0 |
| `structural-depth` | Structural depth (GEO-SFE) | 1 | 3 | 0 |
| `first-person` | First-person evidence | 3 | 0 | 0 |
| `length` | Page length | 2 | 1 | 0 |
| `meta-description` | Meta description | 2 | 1 | 0 |
| `open-graph` | Open Graph metadata | 0 | 3 | 0 |
| `h1-quality` | H1 quality | 1 | 1 | 0 |
| `h2-coverage` | H2 coverage | 1 | 1 | 0 |
| `page-weight` | Page weight | 2 | 0 | 0 |
| `tables` | Tables | 2 | 0 | 0 |
| `alt-text` | Alt-text | 1 | 0 | 0 |
| `author-byline` | Author byline | 1 | 0 | 0 |
| `canonical` | Canonical URL | 1 | 0 | 0 |
| `date-markup` | Date markup | 1 | 0 | 0 |
| `freshness` | Freshness | 1 | 0 | 0 |
| `json-ld-validity` | JSON-LD validity | 1 | 0 | 0 |
| `privacy-terms` | Privacy + terms | 0 | 1 | 0 |
| `product-description-opening` | Product description opening | 0 | 1 | 115 |
| `twitter-card` | Twitter card | 1 | 0 | 0 |
| `viewport` | Viewport meta | 1 | 0 | 0 |
| `no-js-content` | Main text without JavaScript | 0 | 0 | 116 |

## http://127.0.0.1:18502/

Score 63% · coverage 33/49 signals · HTTP 200

structure 74% · authority 57% · content 50% · trust 75% · eeat 67%

| signal | status | evidence |
|---|---|---|
| `structural-depth` | warn | {"depth":2,"levelSkips":0,"levels":[1,2]} |
| `json-ld-relevance` | warn | {"types":["organization","website","person","collectionpage"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `h2-coverage` | warn | {"h2Count":1} |
| `tables` | fail | {"tables":0,"structuredTables":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":605,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `length` | warn | {"words":605} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |
| `first-person` | fail | {"language":"en","firstPersonSentences":0,"sentences":123} |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/control.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":983,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":16.2,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/about.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":989,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":16.3,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/contact.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":991,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":16,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":47,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/privacy.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":980,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":16.1,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/terms.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":999,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":16.2,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":51,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/authors/ana-reyes.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":985,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":16.2,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/editorial-policy.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":993,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":16.4,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/clean/1.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":994,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":16.1,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/clean/2.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":984,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":16.2,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/clean/3.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":992,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":71,"wordsPerSentence":16.1,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/clean/4.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":988,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":71,"wordsPerSentence":16,"syllablesPerWord":1.4,"lettersPerWord":4.7,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/clean/5.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":986,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":76,"wordsPerSentence":16.2,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/clean/6.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":985,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":16.2,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/title-missing.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1007,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":72,"wordsPerSentence":15.5,"syllablesPerWord":1.4,"lettersPerWord":4.7,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/title-too-long.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1012,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/description-missing.html

Score 73% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 58% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1011,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.9,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |
| `meta-description` | fail | {"length":0} |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/description-too-long.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 67% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":997,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.3,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |
| `meta-description` | warn | {"length":298} |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/h1-missing.html

Score 72% · coverage 33/49 signals · HTTP 200

structure 82% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `structural-depth` | warn | {"depth":2,"levelSkips":0,"levels":[2,3]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `h1-quality` | fail | {"count":0,"length":0,"text":""} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1006,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.3,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":48,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/h1-duplicate.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `h1-quality` | warn | {"count":2,"length":27,"text":"Second heading on this page"} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1003,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":72,"wordsPerSentence":15.4,"syllablesPerWord":1.4,"lettersPerWord":4.7,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/canonical-missing.html

Score 73% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 58% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1003,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":15.7,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |
| `canonical` | fail | {"canonical":null} |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/canonical-other-host.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1006,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.8,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/canonical-fragment.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1009,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":77,"wordsPerSentence":15.9,"syllablesPerWord":1.3,"lettersPerWord":4.5,"wordsPerParagraph":51,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/canonical-multiple.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1006,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":72,"wordsPerSentence":15.5,"syllablesPerWord":1.4,"lettersPerWord":4.7,"wordsPerParagraph":51,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/viewport-missing.html

Score 73% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 58% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1003,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.5,"syllablesPerWord":1.4,"lettersPerWord":4.7,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |
| `viewport` | fail | {"viewport":false} |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/lang-missing.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1010,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/doctype-missing.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1008,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":77,"wordsPerSentence":16.1,"syllablesPerWord":1.3,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/charset-missing.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1001,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":15.7,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/multiple-titles.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1001,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/multiple-descriptions.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":995,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":72,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/meta-in-body.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":996,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.9,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/favicon-missing.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1002,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.5,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/og-title-missing.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 90% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `open-graph` | warn | {"present":["og:description","og:image","og:type"],"missing":["og:title"]} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":991,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":15.5,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/og-description-missing.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 90% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `open-graph` | warn | {"present":["og:title","og:image","og:type"],"missing":["og:description"]} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1006,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":76,"wordsPerSentence":15.5,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/og-image-missing.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 90% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `open-graph` | warn | {"present":["og:title","og:description","og:type"],"missing":["og:image"]} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1011,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":51,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/twitter-card-missing.html

Score 73% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 58% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1007,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.8,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |
| `twitter-card` | fail | {"card":null,"hasImage":true} |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/og-url-mismatch.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1001,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.7,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/thin-content.html

Score 64% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 33% · trust 75% · eeat 67%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":168,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `length` | fail | {"words":168} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |
| `first-person` | fail | {"language":"en","firstPersonSentences":0,"sentences":11} |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/keyword-stuffing.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1272,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":48,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/lorem-ipsum.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1029,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":15.7,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":49,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/broken-html.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1013,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/mojibake.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1000,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":76,"wordsPerSentence":15.2,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":47,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/unrendered-template-markup.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1016,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":76,"wordsPerSentence":15.7,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":48,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/stale-copyright.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1004,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.7,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/dev-leakage.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":["staging.northbridge-beds.invalid"],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":1,"words":1018,"per1000Words":1} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":15.2,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":48,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/heading-level-skip.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 89% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `structural-depth` | warn | {"depth":4,"levelSkips":1,"levels":[1,2,3,4]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1000,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":77,"wordsPerSentence":15.4,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/hidden-text.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1033,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.7,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":49,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/meta-refresh-redirect.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":997,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/canonical-redirect-target.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":998,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/html-size-large.html

Score 73% · coverage 33/49 signals · HTTP 200

structure 85% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `page-weight` | fail | {"htmlKb":1103} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":995,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/image-alt-missing.html

Score 73% · coverage 33/49 signals · HTTP 200

structure 85% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `alt-text` | fail | {"images":1,"decorative":0,"withAlt":0,"ratio":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":995,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/image-dimensions-missing.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":992,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":15.8,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/image-broken.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1001,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":78,"wordsPerSentence":15.7,"syllablesPerWord":1.3,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/image-filename-quality.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1009,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":51,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/excessive-links.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":2204,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":36.2,"syllablesPerWord":1.1,"lettersPerWord":4.6,"wordsPerParagraph":114,"mobileLinesPerParagraph":16} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/broken-internal-link.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1010,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":78,"wordsPerSentence":15.9,"syllablesPerWord":1.3,"lettersPerWord":4.4,"wordsPerParagraph":48,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/broken-fragment.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1010,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.3,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":48,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/redirect-chain-link.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1007,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":76,"wordsPerSentence":15.5,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":47,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/nofollow-internal.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":997,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":15.4,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":47,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/localhost-link.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":["localhost"],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":1,"words":1015,"per1000Words":1} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.4,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":48,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/external-broken-link.html

Score 76% · coverage 33/49 signals · HTTP 200

structure 92% · authority 64% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":["broken-external.invalid"],"trustedSources":[]} |
| `citation-density` | warn | {"outboundLinks":1,"words":1000,"per1000Words":1} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":72,"wordsPerSentence":15.4,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":47,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/hreflang-no-return.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1001,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":77,"wordsPerSentence":15.7,"syllablesPerWord":1.3,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/hreflang-invalid-code.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1008,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.5,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":51,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/skip-link-missing.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":993,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/main-landmark-missing.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1017,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":76,"wordsPerSentence":15.7,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":51,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/button-no-name.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1007,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.5,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/input-no-label.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1011,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.7,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":51,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/select-no-name.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1002,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.4,"syllablesPerWord":1.4,"lettersPerWord":4.7,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/low-contrast-text.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1011,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":78,"wordsPerSentence":15.9,"syllablesPerWord":1.3,"lettersPerWord":4.5,"wordsPerParagraph":48,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/tiny-tap-target.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1002,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":72,"wordsPerSentence":15.2,"syllablesPerWord":1.4,"lettersPerWord":4.7,"wordsPerParagraph":47,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/positive-tabindex.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1003,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.4,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/duplicate-id.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1013,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":77,"wordsPerSentence":15.1,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":45,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/iframe-no-title.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1013,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":51,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/empty-heading.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1011,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":51,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/table-no-headers.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1003,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.7,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/aria-invalid-role.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1008,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":15.3,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":48,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/aria-hidden-focusable.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1000,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.7,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/focus-outline-removed.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1004,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":15.5,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/zoom-disabled.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1007,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":72,"wordsPerSentence":15.5,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/empty-link-text.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1004,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":71,"wordsPerSentence":15.4,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/lang-invalid.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1011,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":72,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":51,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/generic-link-text.html

Score 79% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 67% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1017,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/input-image-no-alt.html

Score 79% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 67% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":995,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/svg-no-name.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":999,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":76,"wordsPerSentence":15.7,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/aria-hidden-body.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":995,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":77,"wordsPerSentence":15.9,"syllablesPerWord":1.3,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/list-structure.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":997,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.1,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":47,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/dom-size-large.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":997,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":76,"wordsPerSentence":15.4,"syllablesPerWord":1.4,"lettersPerWord":11.3,"wordsPerParagraph":47,"mobileLinesPerParagraph":15} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/lazy-above-fold.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1004,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":76,"wordsPerSentence":15.8,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/font-display-missing.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":996,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":76,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/render-blocking-script.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1006,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.8,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/huge-inline-script.html

Score 77% · coverage 33/49 signals · HTTP 200

structure 85% · authority 57% · content 67% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `page-weight` | fail | {"htmlKb":1066} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1000,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/security-form-action-http.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1003,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.4,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/password-field-http-form.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1002,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":76,"wordsPerSentence":15.7,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/mixed-content-image.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":997,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":71,"wordsPerSentence":15.4,"syllablesPerWord":1.4,"lettersPerWord":4.7,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/protocol-relative-script.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":998,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.4,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/sri-missing-external-script.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1003,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.5,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/target-blank-no-rel.html

Score 76% · coverage 33/49 signals · HTTP 200

structure 92% · authority 64% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":["vendor-docs.invalid"],"trustedSources":[]} |
| `citation-density` | warn | {"outboundLinks":1,"words":996,"per1000Words":1} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":71,"wordsPerSentence":15.1,"syllablesPerWord":1.4,"lettersPerWord":4.7,"wordsPerParagraph":47,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/inline-secret-key.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1000,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.7,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/token-in-localstorage.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1004,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":76,"wordsPerSentence":15.8,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/generator-version-disclosure.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":997,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/obfuscated-script.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1004,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.8,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/cookie-flags-missing.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1015,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":76,"wordsPerSentence":15.9,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":51,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/privacy-link-missing.html

Score 71% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 83%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":996,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |
| `privacy-terms` | warn | {"privacy":false,"terms":true} |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/author-byline-missing.html

Score 72% · coverage 33/49 signals · HTTP 200

structure 92% · authority 43% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":997,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `author-byline` | fail | {"schemaAuthor":false,"metaAuthor":false,"relAuthor":false,"textByline":false} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":76,"wordsPerSentence":15.5,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/content-dates-missing.html

Score 69% · coverage 33/49 signals · HTTP 200

structure 92% · authority 29% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1006,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `date-markup` | fail | {"dateSignals":0} |
| `freshness` | fail | {"reason":"no date markup"} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.3,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/geo-meta-invalid.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1000,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.4,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/json-ld-invalid.html

Score 71% · coverage 33/49 signals · HTTP 200

structure 77% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-validity` | fail | {"blocks":1,"parsed":0,"wellFormedNodes":0} |
| `json-ld-relevance` | fail | {"types":[]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":997,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/article-headline-missing.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1014,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":72,"wordsPerSentence":15.9,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":51,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/product-no-offers.html

Score 75% · coverage 34/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1005,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.8,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `product-description-opening` | warn | {"reason":"ChatGPT appears to stop reading a product description after about 40 words or 250 characters, here at \"…kit for a small garden bed.\". Product type named there: yes. Key attributes there: steel.","cut":41,... |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`

## http://127.0.0.1:18502/d/breadcrumb-malformed.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1004,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":15.5,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/jsonld-missing-type.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1009,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":76,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/local-business-no-address.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1015,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":15.7,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":51,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/js-article-content.html

Score 50% · coverage 32/49 signals · HTTP 200

structure 71% · authority 57% · content 0% · trust 75% · eeat 67%

| signal | status | evidence |
|---|---|---|
| `structural-depth` | fail | {"depth":1,"levelSkips":0,"levels":[1]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `h2-coverage` | fail | {"h2Count":0} |
| `tables` | fail | {"tables":0,"structuredTables":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":25,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `length` | fail | {"words":25} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |
| `first-person` | fail | {"language":"en","firstPersonSentences":0,"sentences":1} |

Not applicable: `no-js-content`, `readability`, `product-description-opening`

## http://127.0.0.1:18502/d/js-title-description.html

Score 73% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 58% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":1004,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":15.8,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |
| `meta-description` | fail | {"length":0} |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/js-noindex-added.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":995,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":72,"wordsPerSentence":15.3,"syllablesPerWord":1.4,"lettersPerWord":4.7,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18502/d/js-canonical-changed.html

Score 75% · coverage 33/49 signals · HTTP 200

structure 92% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":999,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":15.6,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

