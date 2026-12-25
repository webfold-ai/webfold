# Webfold Audit - http://127.0.0.1:18513

Run 2026-12-23T11:19:37.254Z · mode url · 11 pages · mean score 48%

robots.txt read · llms.txt read · 179 findings (warn + fail)

Non-gating: this run reports. It does not block a change.

## Signals that fired

| signal | label | fail | warn | n/a |
|---|---|---:|---:|---:|
| `ai-bot-access` | AI bot access | 0 | 11 | 0 |
| `citation-density` | Citation density | 11 | 0 | 0 |
| `faq-schema` | FAQ schema | 11 | 0 | 0 |
| `https` | HTTPS | 11 | 0 | 0 |
| `json-ld-relevance` | JSON-LD type relevance | 4 | 7 | 0 |
| `outbound-authority-links` | Outbound authority links | 11 | 0 | 0 |
| `quotations` | Direct quotations | 11 | 0 | 0 |
| `youtube-embed` | YouTube embed | 11 | 0 | 0 |
| `readability` | Readability | 0 | 6 | 4 |
| `first-person` | First-person evidence | 5 | 0 | 0 |
| `h2-coverage` | H2 coverage | 4 | 1 | 0 |
| `length` | Page length | 5 | 0 | 0 |
| `structural-depth` | Structural depth (GEO-SFE) | 4 | 1 | 0 |
| `tables` | Tables | 5 | 0 | 0 |
| `author-byline` | Author byline | 4 | 0 | 0 |
| `canonical` | Canonical URL | 4 | 0 | 0 |
| `contact-info` | Contact info | 4 | 0 | 0 |
| `date-markup` | Date markup | 4 | 0 | 0 |
| `freshness` | Freshness | 4 | 0 | 0 |
| `h1-quality` | H1 quality | 4 | 0 | 0 |
| `internal-linking` | Internal linking | 4 | 0 | 0 |
| `json-ld-presence` | JSON-LD presence | 4 | 0 | 0 |
| `json-ld-validity` | JSON-LD validity | 4 | 0 | 0 |
| `lists` | Lists | 4 | 0 | 0 |
| `meta-description` | Meta description | 4 | 0 | 0 |
| `open-graph` | Open Graph metadata | 4 | 0 | 0 |
| `privacy-terms` | Privacy + terms | 4 | 0 | 0 |
| `twitter-card` | Twitter card | 4 | 0 | 0 |
| `viewport` | Viewport meta | 4 | 0 | 0 |
| `alt-text` | Alt-text | 0 | 0 | 4 |
| `no-js-content` | Main text without JavaScript | 0 | 0 | 11 |
| `product-description-opening` | Product description opening | 0 | 0 | 11 |

## http://127.0.0.1:18513/

Score 59% · coverage 33/49 signals · HTTP 200

structure 74% · authority 57% · content 33% · trust 75% · eeat 67%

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
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |
| `first-person` | fail | {"language":"en","firstPersonSentences":0,"sentences":12} |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18513/about.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":971,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":71,"wordsPerSentence":16.8,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18513/contact.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":977,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":16.7,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":47,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18513/editorial-policy.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":972,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":16.8,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18513/authors/ana-reyes.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":975,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":16.9,"syllablesPerWord":1.4,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":8} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18513/__ORIGIN2__/guides/raised-beds.html

Score 6% · coverage 31/49 signals · HTTP 404

structure 10% · authority 14% · content 0% · trust 8% · eeat 0%

| signal | status | evidence |
|---|---|---|
| `structural-depth` | fail | {"depth":1,"levelSkips":0,"levels":[1]} |
| `internal-linking` | fail | {"internalLinks":0} |
| `json-ld-presence` | fail | {"blockCount":0} |
| `json-ld-validity` | fail | {"reason":"no JSON-LD blocks"} |
| `json-ld-relevance` | fail | {"types":[]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `h1-quality` | fail | {"count":1,"length":8,"text":"HTTP 404"} |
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

## http://127.0.0.1:18513/__ORIGIN2__/guides/compost.html

Score 6% · coverage 31/49 signals · HTTP 404

structure 10% · authority 14% · content 0% · trust 8% · eeat 0%

| signal | status | evidence |
|---|---|---|
| `structural-depth` | fail | {"depth":1,"levelSkips":0,"levels":[1]} |
| `internal-linking` | fail | {"internalLinks":0} |
| `json-ld-presence` | fail | {"blockCount":0} |
| `json-ld-validity` | fail | {"reason":"no JSON-LD blocks"} |
| `json-ld-relevance` | fail | {"types":[]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `h1-quality` | fail | {"count":1,"length":8,"text":"HTTP 404"} |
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

## http://127.0.0.1:18513/privacy.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":975,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":74,"wordsPerSentence":16.6,"syllablesPerWord":1.4,"lettersPerWord":4.6,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18513/terms.html

Score 74% · coverage 33/49 signals · HTTP 200

structure 88% · authority 57% · content 50% · trust 75% · eeat 100%

| signal | status | evidence |
|---|---|---|
| `json-ld-relevance` | warn | {"types":["organization","website","person","webpage","breadcrumblist"]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `outbound-authority-links` | fail | {"authorityHosts":[],"count":0,"authorityKinds":{},"otherHosts":[],"trustedSources":[]} |
| `citation-density` | fail | {"outboundLinks":0,"words":980,"per1000Words":0} |
| `quotations` | fail | {"quotations":0} |
| `readability` | warn | {"language":"en","formula":"flesch","readingScore":77,"wordsPerSentence":16.7,"syllablesPerWord":1.3,"lettersPerWord":4.5,"wordsPerParagraph":50,"mobileLinesPerParagraph":7} |
| `youtube-embed` | fail | {"youtubeEmbed":false} |
| `https` | fail | {"https":false,"mixedContentRefs":0} |
| `ai-bot-access` | warn | {"aiBotsMentioned":[],"blocked":false,"blockedBots":[],"bots":[{"key":"gptbot","name":"GPTBot","robots":"allowed","http":null,"live":null},{"key":"oai-searchbot","name":"OAI-SearchBot","robots":"allowed","http":null,"... |

Not applicable: `no-js-content`, `product-description-opening`

## http://127.0.0.1:18513/authors/__ORIGIN2__/guides/raised-beds.html

Score 6% · coverage 31/49 signals · HTTP 404

structure 10% · authority 14% · content 0% · trust 8% · eeat 0%

| signal | status | evidence |
|---|---|---|
| `structural-depth` | fail | {"depth":1,"levelSkips":0,"levels":[1]} |
| `internal-linking` | fail | {"internalLinks":0} |
| `json-ld-presence` | fail | {"blockCount":0} |
| `json-ld-validity` | fail | {"reason":"no JSON-LD blocks"} |
| `json-ld-relevance` | fail | {"types":[]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `h1-quality` | fail | {"count":1,"length":8,"text":"HTTP 404"} |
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

## http://127.0.0.1:18513/authors/__ORIGIN2__/guides/compost.html

Score 6% · coverage 31/49 signals · HTTP 404

structure 10% · authority 14% · content 0% · trust 8% · eeat 0%

| signal | status | evidence |
|---|---|---|
| `structural-depth` | fail | {"depth":1,"levelSkips":0,"levels":[1]} |
| `internal-linking` | fail | {"internalLinks":0} |
| `json-ld-presence` | fail | {"blockCount":0} |
| `json-ld-validity` | fail | {"reason":"no JSON-LD blocks"} |
| `json-ld-relevance` | fail | {"types":[]} |
| `faq-schema` | fail | {"faqPage":false,"questionCount":0} |
| `h1-quality` | fail | {"count":1,"length":8,"text":"HTTP 404"} |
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

