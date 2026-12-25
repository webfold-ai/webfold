# Webfold Audit - http://127.0.0.1:18507

Run 2026-12-23T11:19:23.071Z · mode url · 7 pages · mean score 71%

robots.txt read · llms.txt read · 67 findings (warn + fail)

Non-gating: this run reports. It does not block a change.

## Signals that fired

| signal | label | fail | warn | n/a |
|---|---|---:|---:|---:|
| `ai-bot-access` | AI bot access | 7 | 0 | 0 |
| `citation-density` | Citation density | 7 | 0 | 0 |
| `faq-schema` | FAQ schema | 7 | 0 | 0 |
| `https` | HTTPS | 7 | 0 | 0 |
| `json-ld-relevance` | JSON-LD type relevance | 0 | 7 | 0 |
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

## http://127.0.0.1:18507/

Score 58% · coverage 33/49 signals · HTTP 200

structure 74% · authority 57% · content 33% · trust 67% · eeat 67%

| signal | status | evidence |
|---|---|---|
| `structural-depth` | warn | {"depth":2,"levelSkips":0,"levels":[1,2]} |
| `json-ld-relevance` | warn | {"types":["organization","website","person","collectionpage"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `h2-coverage` | warn | {"h2Count":1} |
| `tables` | fail | {"tables":0,"structuredTables":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":141,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `length` | fail | {"words":141} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | fail | {"aiBotsMentioned":[],"blocked":true,"blockedBots":["gptbot","oai-searchbot","chatgpt-user","claudebot","anthropic-ai","perplexitybot","google-extended"],"bots":[{"key":"gptbot","name":"GPTBot","robots":"blocked","htt... |
| `first-person` | fail | {"language":"en","firstPersonSentences":0,"sentences":12} |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18507/about.html

Score 73% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 67% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":982,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":72,"wordsPerSentence":16.7,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | fail | {"aiBotsMentioned":[],"blocked":true,"blockedBots":["gptbot","oai-searchbot","chatgpt-user","claudebot","anthropic-ai","perplexitybot","google-extended"],"bots":[{"key":"gptbot","name":"GPTBot","robots":"blocked","htt... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18507/contact.html

Score 73% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 67% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":979,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":73,"wordsPerSentence":16.4,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":47,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | fail | {"aiBotsMentioned":[],"blocked":true,"blockedBots":["gptbot","oai-searchbot","chatgpt-user","claudebot","anthropic-ai","perplexitybot","google-extended"],"bots":[{"key":"gptbot","name":"GPTBot","robots":"blocked","htt... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18507/privacy.html

Score 73% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 67% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":978,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":75,"wordsPerSentence":16.7,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | fail | {"aiBotsMentioned":[],"blocked":true,"blockedBots":["gptbot","oai-searchbot","chatgpt-user","claudebot","anthropic-ai","perplexitybot","google-extended"],"bots":[{"key":"gptbot","name":"GPTBot","robots":"blocked","htt... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18507/terms.html

Score 73% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 67% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":985,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":76,"wordsPerSentence":17.1,"syllablesPerWord":1.3,"lettersPerWord":4.4,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | fail | {"aiBotsMentioned":[],"blocked":true,"blockedBots":["gptbot","oai-searchbot","chatgpt-user","claudebot","anthropic-ai","perplexitybot","google-extended"],"bots":[{"key":"gptbot","name":"GPTBot","robots":"blocked","htt... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18507/authors/ana-reyes.html

Score 73% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 67% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":977,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":16.6,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | fail | {"aiBotsMentioned":[],"blocked":true,"blockedBots":["gptbot","oai-searchbot","chatgpt-user","claudebot","anthropic-ai","perplexitybot","google-extended"],"bots":[{"key":"gptbot","name":"GPTBot","robots":"blocked","htt... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18507/editorial-policy.html

Score 73% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 67% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":982,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":72,"wordsPerSentence":16.7,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | fail | {"aiBotsMentioned":[],"blocked":true,"blockedBots":["gptbot","oai-searchbot","chatgpt-user","claudebot","anthropic-ai","perplexitybot","google-extended"],"bots":[{"key":"gptbot","name":"GPTBot","robots":"blocked","htt... |

Not applicable: `no-js-content`, `product-description-opening`

