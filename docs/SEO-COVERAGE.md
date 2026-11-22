# SEO coverage against the incumbents

This table is generated from the `COVERAGE` tables in `src/seo_rules/` and the incumbent lists. It is not hand-written. Regenerate it after changing a rule family.

**Coverage is not 100%.** Of 753 incumbent entries (the SEOmator 398 and the squirrelscan rule pages, with some overlap), 583 map to a finding code. The rest are listed below with the reason, grouped by family. Many mapped rows are partial: each row's family file states what the rule does and does not check.

## Per family

| Family | Mapped | Total | Main reasons for the unmapped rows |
|---|---:|---:|---|
| a11y | 100 | 109 | Needs computed style or rendering (colour contrast, focus, touch targets) or linked stylesheets. |
| content | 125 | 134 | SERP font metrics, a reading-level threshold, CSS colour parsing, stylesheet-based hiding, or an LLM quality score. |
| crawl | 51 | 96 | Needs sitemap lastmod or per-file sizes, sitemap XML parse status, per-hop redirect codes, an uppercase-URL probe or AMP fetch. |
| geo | 54 | 67 | Needs probes for .well-known paths, the License URL, GPTBot/Claude-User/ChatGPT-User user agents, a rendered DOM, or cloud-only services. |
| links | 115 | 144 | Needs external link requests, a second fetch with a mobile user agent, rendered styles, or a natural image size. Some are informational only. |
| perf | 38 | 79 | Needs a browser for Core Web Vitals and unused code, identity-encoding removal for compression, negotiated HTTP version, or an advisory database. |
| schema | 48 | 48 | None unmapped. Several squirrelscan rules are approximations: each check covers only part of its twin rule. |
| security | 52 | 76 | Needs a TLS handshake, active API probing, a crawler user-agent refetch, a rendered DOM, or external threat-intelligence data. |
| **total** | **583** | **753** | |

Some incumbents are implemented through a finding code that another incumbent in the same family already uses. They are not repeated in the tables, so the mapped count is a lower bound.

## Mapped incumbents

| Incumbent | Finding code(s) |
|---|---|
| `seomator:a11y-accesskey-unique` | `A11Y_ACCESSKEY_UNIQUE` |
| `seomator:a11y-aria-hidden-body` | `A11Y_ARIA_HIDDEN_BODY` |
| `seomator:a11y-aria-hidden-focusable` | `A11Y_ARIA_HIDDEN_FOCUSABLE` |
| `seomator:a11y-aria-labels` | `A11Y_ARIA_LABELS`, `A11Y_ARIA_LABELS_BUTTONS` |
| `seomator:a11y-aria-required` | `A11Y_ARIA_REQUIRED` |
| `seomator:a11y-aria-valid` | `A11Y_ARIA_VALID` |
| `seomator:a11y-autocomplete` | `A11Y_AUTOCOMPLETE` |
| `seomator:a11y-axe-aria` | `A11Y_AXE_ARIA` |
| `seomator:a11y-axe-frames` | `A11Y_AXE_FRAMES` |
| `seomator:a11y-axe-keyboard` | `A11Y_AXE_KEYBOARD` |
| `seomator:a11y-axe-landmarks` | `A11Y_AXE_LANDMARKS` |
| `seomator:a11y-axe-language` | `A11Y_AXE_LANGUAGE` |
| `seomator:a11y-axe-lists` | `A11Y_AXE_LISTS` |
| `seomator:a11y-axe-media` | `A11Y_AXE_MEDIA` |
| `seomator:a11y-axe-names` | `A11Y_AXE_NAMES` |
| `seomator:a11y-axe-other` | `A11Y_AXE_OTHER` |
| `seomator:a11y-axe-tables` | `A11Y_AXE_TABLES` |
| `seomator:a11y-button-name` | `A11Y_BUTTON_NAME` |
| `seomator:a11y-duplicate-id` | `A11Y_DUPLICATE_ID` |
| `seomator:a11y-empty-heading` | `A11Y_EMPTY_HEADING` |
| `seomator:a11y-form-labels` | `A11Y_FORM_LABELS` |
| `seomator:a11y-form-multiple-labels` | `A11Y_FORM_MULTIPLE_LABELS` |
| `seomator:a11y-heading-order` | `A11Y_HEADING_ORDER` |
| `seomator:a11y-identical-links-purpose` | `A11Y_IDENTICAL_LINKS_PURPOSE` |
| `seomator:a11y-iframe-title` | `A11Y_IFRAME_TITLE` |
| `seomator:a11y-input-image-alt` | `A11Y_INPUT_IMAGE_ALT` |
| `seomator:a11y-label-name-mismatch` | `A11Y_LABEL_NAME_MISMATCH` |
| `seomator:a11y-landmark-regions` | `A11Y_LANDMARK_REGIONS` |
| `seomator:a11y-link-text` | `A11Y_LINK_TEXT` |
| `seomator:a11y-list-structure` | `A11Y_LIST_STRUCTURE` |
| `seomator:a11y-main-landmark` | `A11Y_MAIN_LANDMARK` |
| `seomator:a11y-object-alt` | `A11Y_OBJECT_ALT` |
| `seomator:a11y-presentation-role-conflict` | `A11Y_PRESENTATION_ROLE_CONFLICT` |
| `seomator:a11y-redundant-alt` | `A11Y_REDUNDANT_ALT` |
| `seomator:a11y-skip-link` | `A11Y_SKIP_LINK` |
| `seomator:a11y-svg-img-alt` | `A11Y_SVG_IMG_ALT` |
| `seomator:a11y-tabindex-positive` | `A11Y_TABINDEX_POSITIVE` |
| `seomator:a11y-table-caption` | `A11Y_TABLE_CAPTION` |
| `seomator:a11y-table-headers` | `A11Y_TABLE_HEADERS` |
| `seomator:a11y-valid-lang-element` | `A11Y_VALID_LANG_ELEMENT` |
| `seomator:a11y-video-captions` | `A11Y_VIDEO_CAPTIONS` |
| `seomator:a11y-xml-lang-mismatch` | `A11Y_XML_LANG_MISMATCH` |
| `seomator:a11y-zoom-disabled` | `A11Y_ZOOM_DISABLED` |
| `seomator:content-article-links` | `CONTENT_ARTICLE_LINKS` |
| `seomator:content-broken-html` | `CONTENT_BROKEN_HTML` |
| `seomator:content-date-agreement` | `CONTENT_DATE_AGREEMENT` |
| `seomator:content-duplicate-description` | `CONTENT_DUPLICATE_DESCRIPTION` |
| `seomator:content-duplicate-exact` | `CONTENT_DUPLICATE_EXACT` |
| `seomator:content-duplicate-h1` | `CONTENT_DUPLICATE_H1` |
| `seomator:content-duplicate-near` | `CONTENT_DUPLICATE_NEAR` |
| `seomator:content-heading-hierarchy` | `CONTENT_HEADING_HIERARCHY` |
| `seomator:content-heading-length` | `CONTENT_HEADING_LENGTH` |
| `seomator:content-heading-unique` | `CONTENT_HEADING_UNIQUE` |
| `seomator:content-hidden-text` | `CONTENT_HIDDEN_TEXT` |
| `seomator:content-keyword-stuffing` | `CONTENT_KEYWORD_STUFFING` |
| `seomator:content-meta-in-body` | `CONTENT_META_IN_BODY` |
| `seomator:content-mime-type` | `CONTENT_MIME_TYPE` |
| `seomator:content-mojibake` | `CONTENT_MOJIBAKE` |
| `seomator:content-placeholder-text` | `CONTENT_PLACEHOLDER_TEXT` |
| `seomator:content-stale-copyright` | `CONTENT_STALE_COPYRIGHT` |
| `seomator:content-text-html-ratio` | `CONTENT_TEXT_HTML_RATIO` |
| `seomator:content-thin-vs-site` | `CONTENT_THIN_VS_SITE` |
| `seomator:content-title-pattern` | `CONTENT_TITLE_PATTERN` |
| `seomator:content-title-same-as-description` | `CONTENT_TITLE_SAME_DESCRIPTION` |
| `seomator:content-title-same-as-h1` | `CONTENT_TITLE_SAME_H1` |
| `seomator:content-unrendered-markup` | `CONTENT_UNRENDERED_MARKUP` |
| `seomator:content-word-count` | `CONTENT_WORD_COUNT` |
| `seomator:core-canonical-attributes` | `CORE_CANONICAL_ATTRIBUTES` |
| `seomator:core-canonical-conflicting` | `CORE_CANONICAL_HEADER` |
| `seomator:core-canonical-external` | `CORE_CANONICAL_EXTERNAL` |
| `seomator:core-canonical-fragment` | `CORE_CANONICAL_FRAGMENT` |
| `seomator:core-canonical-header` | `CORE_CANONICAL_HEADER` |
| `seomator:core-canonical-http-mismatch` | `CORE_CANONICAL_HTTP_MISMATCH` |
| `seomator:core-canonical-loop` | `CORE_CANONICAL_LOOP` |
| `seomator:core-canonical-multiple` | `CORE_CANONICAL_MULTIPLE` |
| `seomator:core-canonical-outside-head` | `CORE_CANONICAL_OUTSIDE_HEAD` |
| `seomator:core-canonical-present` | `CORE_CANONICAL_PRESENT` |
| `seomator:core-canonical-to-homepage` | `CORE_CANONICAL_TO_HOMEPAGE` |
| `seomator:core-canonical-to-noindex` | `CORE_CANONICAL_TO_NOINDEX` |
| `seomator:core-canonical-valid` | `CORE_CANONICAL_VALID` |
| `seomator:core-description-length` | `CORE_DESCRIPTION_LENGTH` |
| `seomator:core-description-present` | `CORE_DESCRIPTION_PRESENT` |
| `seomator:core-favicon-present` | `CORE_FAVICON_PRESENT` |
| `seomator:core-h1-present` | `CORE_H1_PRESENT` |
| `seomator:core-h1-single` | `CORE_H1_SINGLE` |
| `seomator:core-nosnippet` | `CORE_NOSNIPPET` |
| `seomator:core-obsolete-robots-directives` | `CORE_OBSOLETE_ROBOTS` |
| `seomator:core-robots-directive-mismatch` | `CORE_ROBOTS_DIRECTIVE_MISMATCH` |
| `seomator:core-robots-meta` | `CORE_ROBOTS_META` |
| `seomator:core-title-length` | `CORE_TITLE_LENGTH` |
| `seomator:core-title-present` | `CORE_TITLE_PRESENT` |
| `seomator:core-title-unique` | `CORE_TITLE_UNIQUE` |
| `seomator:core-unavailable-after` | `CORE_UNAVAILABLE_AFTER` |
| `seomator:core-viewport-present` | `CORE_VIEWPORT_PRESENT` |
| `seomator:crawl-blocked-images` | `CRAWL_BLOCKED_IMAGES` |
| `seomator:crawl-blocked-resources` | `CRAWL_BLOCKED_RESOURCES` |
| `seomator:crawl-canonical-chain` | `CRAWL_CANONICAL_CHAIN` |
| `seomator:crawl-canonical-form-drift` | `CRAWL_CANONICAL_FORM_DRIFT` |
| `seomator:crawl-canonical-loop` | `CRAWL_CANONICAL_LOOP` |
| `seomator:crawl-canonical-redirect` | `CRAWL_CANONICAL_REDIRECT` |
| `seomator:crawl-canonical-to-disallowed` | `CRAWL_CANONICAL_TO_DISALLOWED` |
| `seomator:crawl-crawl-delay` | `CRAWL_CRAWL_DELAY` |
| `seomator:crawl-hreflang-disallowed-target` | `CRAWL_HREFLANG_DISALLOWED_TARGET` |
| `seomator:crawl-hreflang-incoming-conflict` | `CRAWL_HREFLANG_INCOMING_CONFLICT` |
| `seomator:crawl-hreflang-reciprocity` | `CRAWL_HREFLANG_RECIPROCITY` |
| `seomator:crawl-hreflang-to-disallowed` | `CRAWL_HREFLANG_TO_DISALLOWED` |
| `seomator:crawl-hreflang-to-noindex` | `CRAWL_HREFLANG_TO_NOINDEX` |
| `seomator:crawl-indexability-conflict` | `CRAWL_ROBOTS_NOINDEX_CONFLICT` |
| `seomator:crawl-indexable-not-in-sitemap` | `CRAWL_INDEXABLE_NOT_IN_SITEMAP` |
| `seomator:crawl-noindex-in-sitemap` | `CRAWL_NOINDEX_IN_SITEMAP` |
| `seomator:crawl-pagination-broken` | `CRAWL_PAGINATION_BROKEN` |
| `seomator:crawl-pagination-canonical` | `CRAWL_PAGINATION_CANONICAL` |
| `seomator:crawl-pagination-loop` | `CRAWL_PAGINATION_LOOP` |
| `seomator:crawl-pagination-noindex` | `CRAWL_PAGINATION_NOINDEX` |
| `seomator:crawl-pagination-sequence` | `CRAWL_PAGINATION_SEQUENCE` |
| `seomator:crawl-pdf-size` | `CRAWL_PDF_SIZE` |
| `seomator:crawl-schema-noindex-conflict` | `CRAWL_SCHEMA_NOINDEX_CONFLICT` |
| `seomator:crawl-sitemap-disallowed` | `CRAWL_SITEMAP_DISALLOWED` |
| `seomator:crawl-sitemap-domain` | `CRAWL_SITEMAP_DOMAIN` |
| `seomator:crawl-sitemap-duplicate-urls` | `CRAWL_SITEMAP_DUPLICATES` |
| `seomator:crawl-sitemap-non-canonical` | `CRAWL_SITEMAP_NON_CANONICAL` |
| `seomator:cwv-ttfb` | `PERF_TTFB_ESTIMATE` |
| `seomator:eeat-about-page` | `EEAT_ABOUT_MISSING`, `EEAT_ABOUT_THIN` |
| `seomator:eeat-affiliate-disclosure` | `EEAT_AFFILIATE_UNDISCLOSED` |
| `seomator:eeat-author-byline` | `EEAT_AUTHOR_MISSING` |
| `seomator:eeat-author-expertise` | `EEAT_AUTHOR_EXPERTISE_MISSING` |
| `seomator:eeat-citations` | `EEAT_CITATIONS_MISSING` |
| `seomator:eeat-contact-page` | `EEAT_CONTACT_METHODS`, `EEAT_CONTACT_MISSING` |
| `seomator:eeat-content-dates` | `EEAT_DATE_MISSING`, `EEAT_DATE_MODIFIED_MISSING` |
| `seomator:eeat-disclaimers` | `EEAT_DISCLAIMER_MISSING` |
| `seomator:eeat-editorial-policy` | `EEAT_EDITORIAL_MISSING` |
| `seomator:eeat-geo-meta` | `LOCAL_GEO_META_MISSING` |
| `seomator:eeat-nap-consistency` | `LOCAL_NAP_ADDRESS_MISMATCH`, `LOCAL_NAP_FORMAT_DRIFT`, `LOCAL_NAP_PHONE_MISMATCH` |
| `seomator:eeat-physical-address` | `EEAT_ADDRESS_MISSING` |
| `seomator:eeat-privacy-policy` | `EEAT_PRIVACY_MISSING`, `EEAT_PRIVACY_UNLINKED` |
| `seomator:eeat-terms-of-service` | `EEAT_TERMS_MISSING` |
| `seomator:eeat-trust-signals` | `EEAT_TRUST_SIGNALS_MISSING` |
| `seomator:eeat-ymyl-detection` | `EEAT_YMYL_DETECTED` |
| `seomator:geo-agents-md` | `GEO_AGENTS_MD` |
| `seomator:geo-ai-bot-access` | `AGENT_AI_CRAWLER_CLASS_BLOCKED`, `AI_CRAWLER_BLOCKED` |
| `seomator:geo-content-signals` | `AGENT_CONTENT_SIGNAL_CONFLICT`, `AGENT_CONTENT_SIGNAL_INVALID` |
| `seomator:geo-content-structure` | `GEO_CONTENT_STRUCTURE` |
| `seomator:geo-llms-txt` | `GEO_LLMS_TXT_FORMAT`, `GEO_LLMS_TXT_HTML_FALLBACK` |
| `seomator:geo-markdown-page` | `GEO_MARKDOWN_PAGE_NOT_ADVERTISED` |
| `seomator:geo-markdown-response` | `GEO_MARKDOWN_NEGOTIATION_ERROR`, `GEO_MARKDOWN_UNAVAILABLE` |
| `seomator:geo-noai-signals` | `GEO_NOAI_DECLARED` |
| `seomator:geo-schema-drift` | `GEO_SCHEMA_DRIFT` |
| `seomator:geo-semantic-html` | `GEO_SEMANTIC_HTML_MISSING` |
| `seomator:htmlval-base-url` | `HTMLVAL_BASE_URL` |
| `seomator:htmlval-body-structure` | `HTMLVAL_BODY_STRUCTURE` |
| `seomator:htmlval-invalid-head` | `HTMLVAL_INVALID_HEAD` |
| `seomator:htmlval-lorem-ipsum` | `HTMLVAL_LOREM_IPSUM` |
| `seomator:htmlval-missing-charset` | `HTMLVAL_CHARSET` |
| `seomator:htmlval-missing-doctype` | `HTMLVAL_DOCTYPE` |
| `seomator:htmlval-multiple-descriptions` | `HTMLVAL_MULTIPLE_DESCRIPTIONS` |
| `seomator:htmlval-multiple-heads` | `HTMLVAL_MULTIPLE_HEADS` |
| `seomator:htmlval-multiple-titles` | `HTMLVAL_MULTIPLE_TITLES` |
| `seomator:htmlval-noscript-in-head` | `HTMLVAL_NOSCRIPT_IN_HEAD` |
| `seomator:htmlval-size-limit` | `HTMLVAL_SIZE_LIMIT` |
| `seomator:htmlval-title-outside-head` | `HTMLVAL_TITLE_OUTSIDE_HEAD` |
| `seomator:i18n-hreflang` | `I18N_HREFLANG_MISSING` |
| `seomator:i18n-hreflang-incoming-invalid` | `I18N_HREFLANG_INCOMING_INVALID` |
| `seomator:i18n-hreflang-lang-mismatch` | `I18N_HREFLANG_LANG_MISMATCH` |
| `seomator:i18n-hreflang-multiple-methods` | `I18N_HREFLANG_MULTIPLE_METHODS` |
| `seomator:i18n-hreflang-return-links` | `I18N_HREFLANG_NO_RETURN` |
| `seomator:i18n-hreflang-to-broken` | `I18N_HREFLANG_TO_BROKEN` |
| `seomator:i18n-hreflang-to-noindex` | `I18N_HREFLANG_TO_NOINDEX` |
| `seomator:i18n-hreflang-to-non-canonical` | `I18N_HREFLANG_TO_NON_CANONICAL` |
| `seomator:i18n-lang-attribute` | `I18N_LANG_FORMAT` |
| `seomator:images-alt-length` | `IMG_ALT_TOO_LONG` |
| `seomator:images-alt-present` | `IMG_ALT_MISSING` |
| `seomator:images-alt-quality` | `IMG_ALT_QUALITY` |
| `seomator:images-broken` | `IMG_BROKEN` |
| `seomator:images-dimensions` | `IMG_DIMENSIONS_MISSING` |
| `seomator:images-figure-captions` | `IMG_FIGURE_NO_CAPTION` |
| `seomator:images-filename-quality` | `IMG_FILENAME_QUALITY` |
| `seomator:images-inline-svg-size` | `IMG_INLINE_SVG_LARGE` |
| `seomator:images-lazy-loading` | `IMG_LAZY_MISSING` |
| `seomator:images-modern-format` | `IMG_LEGACY_FORMAT` |
| `seomator:images-picture-element` | `IMG_PICTURE_NO_FALLBACK` |
| `seomator:images-responsive` | `IMG_NOT_RESPONSIVE` |
| `seomator:images-size` | `IMG_FILE_SIZE_LARGE` |
| `seomator:js-ajax-crawling-scheme` | `JS_STATIC_HASHBANG_URL` |
| `seomator:js-blocked-resources` | `JS_STATIC_BLOCKED_RESOURCE` |
| `seomator:js-document-write` | `JS_STATIC_DOCUMENT_WRITE` |
| `seomator:js-failed-requests` | `JS_STATIC_FAILED_SUBRESOURCE` |
| `seomator:js-ssr-check` | `JS_STATIC_CLIENT_RENDERED_SHELL` |
| `seomator:legal-cookie-consent` | `LEGAL_COOKIE_CONSENT` |
| `seomator:links-anchor-text` | `LINK_ANCHOR_EMPTY`, `LINK_ANCHOR_GENERIC` |
| `seomator:links-broken-fragment` | `LINK_BROKEN_FRAGMENT` |
| `seomator:links-chrome-inbound` | `LINK_CHROME_ONLY_INBOUND` |
| `seomator:links-dead-end-pages` | `LINK_DEAD_END` |
| `seomator:links-depth` | `LINK_CLICK_DEPTH` |
| `seomator:links-excessive` | `LINK_EXCESSIVE_LINKS` |
| `seomator:links-external-count` | `LINK_EXTERNAL_COUNT` |
| `seomator:links-https-downgrade` | `LINK_HTTPS_DOWNGRADE` |
| `seomator:links-inbound-all-nofollow` | `LINK_INBOUND_ALL_NOFOLLOW` |
| `seomator:links-inbound-anchor-text` | `LINK_INBOUND_GENERIC_ANCHORS` |
| `seomator:links-inbound-low-quality` | `LINK_INBOUND_ALL_NOFOLLOW` |
| `seomator:links-inbound-mixed-follow` | `LINK_INBOUND_MIXED_FOLLOW` |
| `seomator:links-internal-present` | `LINK_DEAD_END` |
| `seomator:links-invalid` | `LINK_INVALID_HREF` |
| `seomator:links-local-file` | `LINK_FILE_PROTOCOL_HREF` |
| `seomator:links-localhost` | `LINK_LOCALHOST_HREF` |
| `seomator:links-nofollow-appropriate` | `LINK_NOFOLLOW_INTERNAL` |
| `seomator:links-nofollow-internal` | `LINK_NOFOLLOW_INTERNAL` |
| `seomator:links-non-http-protocol` | `LINK_NON_HTTP_PROTOCOL` |
| `seomator:links-onclick` | `LINK_ONCLICK_NAV` |
| `seomator:links-orphan-pages` | `LINK_ORPHAN_PAGE` |
| `seomator:links-tel-mailto` | `LINK_TEL_MAILTO_FORMAT` |
| `seomator:links-weak-inbound` | `LINK_WEAK_INBOUND` |
| `seomator:links-whitespace-href` | `LINK_WHITESPACE_HREF` |
| `seomator:mobile-image-maps` | `MOBILE_IMAGE_MAP` |
| `seomator:mobile-multiple-viewports` | `MOBILE_VIEWPORT_MULTIPLE` |
| `seomator:mobile-viewport-content` | `MOBILE_VIEWPORT_CONTENT` |
| `seomator:mobile-viewport-width` | `MOBILE_VIEWPORT_FIXED_WIDTH` |
| `seomator:perf-asset-cache-policy` | `PERF_ASSET_CACHE_SHORT` |
| `seomator:perf-cache-policy` | `PERF_CACHE_HEADERS_MISSING` |
| `seomator:perf-dom-size` | `PERF_DOM_LARGE` |
| `seomator:perf-duplicate-js` | `PERF_DUPLICATE_JS` |
| `seomator:perf-font-loading` | `PERF_FONT_DISPLAY_MISSING` |
| `seomator:perf-image-encoding` | `PERF_IMAGE_ENCODING` |
| `seomator:perf-js-file-size` | `PERF_INLINE_JS_LARGE` |
| `seomator:perf-lazy-above-fold` | `PERF_LAZY_ABOVE_FOLD` |
| `seomator:perf-lcp-hints` | `PERF_LCP_NOT_PRELOADED` |
| `seomator:perf-legacy-javascript` | `PERF_LEGACY_POLYFILL` |
| `seomator:perf-minify-css` | `PERF_UNMINIFIED_CSS` |
| `seomator:perf-minify-js` | `PERF_UNMINIFIED_JS` |
| `seomator:perf-page-weight` | `PERF_PAGE_WEIGHT_LARGE` |
| `seomator:perf-render-blocking` | `PERF_BLOCKING_SCRIPT_HEAD` |
| `seomator:perf-response-time` | `PERF_RESPONSE_TIME_SLOW` |
| `seomator:perf-source-maps` | `PERF_SOURCE_MAP_EXPOSED` |
| `seomator:perf-video-for-animations` | `PERF_GIF_ANIMATION` |
| `seomator:redirect-http-refresh` | `REDIRECT_HTTP_REFRESH` |
| `seomator:redirect-javascript` | `REDIRECT_JAVASCRIPT` |
| `seomator:redirect-meta-refresh` | `REDIRECT_META_REFRESH` |
| `seomator:redirect-type` | `REDIRECT_TYPE` |
| `seomator:schema-article` | `SCHEMA_ARTICLE_FIELD_MISSING` |
| `seomator:schema-breadcrumb` | `SCHEMA_BREADCRUMB_MISSING` |
| `seomator:schema-entity-conflict` | `SCHEMA_ENTITY_CONFLICT` |
| `seomator:schema-entity-dangling` | `SCHEMA_ENTITY_DANGLING` |
| `seomator:schema-entity-id` | `SCHEMA_ENTITY_ID_MISSING` |
| `seomator:schema-entity-split` | `SCHEMA_ENTITY_SPLIT` |
| `seomator:schema-entity-type-drift` | `SCHEMA_ENTITY_TYPE_DRIFT` |
| `seomator:schema-faq` | `SCHEMA_FAQ_ANSWER_TEXT_MISSING` |
| `seomator:schema-local-business` | `SCHEMA_LOCAL_BUSINESS_FIELD_MISSING` |
| `seomator:schema-organization` | `SCHEMA_ORGANIZATION_FIELD_MISSING` |
| `seomator:schema-present` | `SCHEMA_STRUCTURED_DATA_MISSING` |
| `seomator:schema-product` | `SCHEMA_PRODUCT_FIELD_MISSING` |
| `seomator:schema-rating-scope` | `SCHEMA_RATING_NOT_VISIBLE`, `SCHEMA_RATING_OFF_TOPIC` |
| `seomator:schema-required-fields` | `SCHEMA_REQUIRED_FIELD_MISSING` |
| `seomator:schema-review` | `SCHEMA_REVIEW_FIELD_MISSING` |
| `seomator:schema-type` | `SCHEMA_TYPE_MISSING` |
| `seomator:schema-valid` | `SCHEMA_JSON_INVALID` |
| `seomator:schema-video` | `SCHEMA_VIDEO_FIELD_MISSING` |
| `seomator:schema-website-search` | `SCHEMA_WEBSITE_SEARCH_MISSING` |
| `seomator:security-cookie-flags` | `SECURITY_COOKIE_FLAGS` |
| `seomator:security-cookie-lifetime` | `SECURITY_COOKIE_LIFETIME` |
| `seomator:security-coop` | `SECURITY_COOP` |
| `seomator:security-csp` | `SECURITY_CSP_MISSING` |
| `seomator:security-csp-xss` | `SECURITY_CSP_WEAK` |
| `seomator:security-external-links` | `SECURITY_EXTERNAL_BLANK_NOREL` |
| `seomator:security-form-https` | `SECURITY_FORM_HTTP` |
| `seomator:security-hsts` | `SECURITY_HSTS` |
| `seomator:security-https` | `SECURITY_HTTPS` |
| `seomator:security-https-redirect` | `SECURITY_HTTP_NO_REDIRECT` |
| `seomator:security-info-disclosure` | `SECURITY_VERSION_DISCLOSURE` |
| `seomator:security-leaked-secrets` | `SECURITY_LEAKED_SECRETS` |
| `seomator:security-mixed-content` | `SECURITY_MIXED_CONTENT` |
| `seomator:security-obfuscated-script` | `INTEGRITY_OBFUSCATED_SCRIPT` |
| `seomator:security-password-http` | `SECURITY_PASSWORD_HTTP` |
| `seomator:security-paste-blocking` | `SECURITY_PASTE_BLOCKING` |
| `seomator:security-permissions-policy` | `SECURITY_PERMISSIONS_POLICY` |
| `seomator:security-protocol-relative` | `SECURITY_PROTOCOL_RELATIVE` |
| `seomator:security-referrer-policy` | `SECURITY_REFERRER_POLICY` |
| `seomator:security-sri` | `SECURITY_SRI` |
| `seomator:security-trusted-types` | `SECURITY_TRUSTED_TYPES` |
| `seomator:security-x-content-type-options` | `SECURITY_X_CONTENT_TYPE` |
| `seomator:security-x-frame-options` | `SECURITY_X_FRAME_OPTIONS` |
| `seomator:social-duplicate-og` | `SOCIAL_DUPLICATE_OG` |
| `seomator:social-meta-multiple` | `SOCIAL_META_MULTIPLE` |
| `seomator:social-og-description` | `SOCIAL_OG_DESCRIPTION` |
| `seomator:social-og-image` | `SOCIAL_OG_IMAGE` |
| `seomator:social-og-title` | `SOCIAL_OG_TITLE` |
| `seomator:social-og-url` | `SOCIAL_OG_URL` |
| `seomator:social-og-url-canonical` | `SOCIAL_OG_URL_MATCH` |
| `seomator:social-profiles` | `SOCIAL_PROFILES` |
| `seomator:social-share-buttons` | `SOCIAL_SHARE_BUTTONS` |
| `seomator:social-twitter-attribute` | `SOCIAL_TWITTER_ATTRIBUTE` |
| `seomator:social-twitter-card` | `SOCIAL_TWITTER_CARD` |
| `seomator:technical-bad-content-type` | `TECH_CONTENT_TYPE` |
| `seomator:technical-consent-mode` | `TECH_CONSENT_MODE` |
| `seomator:technical-duplicate-ga` | `TECH_DUPLICATE_GA` |
| `seomator:technical-duplicate-gtm` | `TECH_DUPLICATE_GTM` |
| `seomator:technical-empty-html` | `TECH_EMPTY_HTML` |
| `seomator:technical-form-get-method` | `TECH_FORM_GET_PASSWORD` |
| `seomator:technical-robots-txt-valid` | `TECH_ROBOTS_SYNTAX` |
| `seomator:technical-soft-404` | `TECH_SOFT_404` |
| `seomator:technical-trailing-slash` | `TECH_TRAILING_SLASH` |
| `seomator:technical-url-structure` | `TECH_URL_STRUCTURE` |
| `seomator:technical-www-redirect` | `TECH_WWW_REDIRECT` |
| `seomator:url-double-slash` | `URL_DOUBLE_SLASH` |
| `seomator:url-http-https-duplicate` | `URL_HTTP_DUPLICATE` |
| `seomator:url-internal-search` | `URL_INTERNAL_SEARCH` |
| `seomator:url-length` | `URL_LENGTH` |
| `seomator:url-non-ascii` | `URL_NON_ASCII` |
| `seomator:url-parameters` | `URL_PARAMETERS_EXCESSIVE` |
| `seomator:url-repetitive-path` | `URL_REPETITIVE_PATH` |
| `seomator:url-session-ids` | `URL_SESSION_ID` |
| `seomator:url-slug-keywords` | `URL_SLUG_NUMERIC_ID` |
| `seomator:url-spaces` | `URL_SPACES` |
| `seomator:url-stop-words` | `URL_STOP_WORDS` |
| `seomator:url-tracking-params` | `URL_TRACKING_PARAM` |
| `seomator:url-underscores` | `URL_UNDERSCORES` |
| `seomator:url-uppercase` | `URL_UPPERCASE` |
| `squirrelscan:accessibility/accesskeys` | `A11Y_SQ_ACCESSKEYS` |
| `squirrelscan:accessibility/aria-allowed-attr` | `A11Y_SQ_ARIA_ALLOWED_ATTR`, `A11Y_SQ_ARIA_ALLOWED_ATTR_IMG` |
| `squirrelscan:accessibility/aria-command-name` | `A11Y_SQ_ARIA_COMMAND_NAME` |
| `squirrelscan:accessibility/aria-deprecated-role` | `A11Y_SQ_ARIA_DEPRECATED_ROLE` |
| `squirrelscan:accessibility/aria-dialog-name` | `A11Y_SQ_ARIA_DIALOG_NAME` |
| `squirrelscan:accessibility/aria-hidden-body` | `A11Y_SQ_ARIA_HIDDEN_BODY` |
| `squirrelscan:accessibility/aria-hidden-focus` | `A11Y_SQ_ARIA_HIDDEN_FOCUS` |
| `squirrelscan:accessibility/aria-input-field-name` | `A11Y_SQ_ARIA_INPUT_FIELD_NAME` |
| `squirrelscan:accessibility/aria-labels` | `A11Y_SQ_ARIA_LABELS` |
| `squirrelscan:accessibility/aria-meter-name` | `A11Y_SQ_ARIA_METER_NAME` |
| `squirrelscan:accessibility/aria-progressbar-name` | `A11Y_SQ_ARIA_PROGRESSBAR_NAME` |
| `squirrelscan:accessibility/aria-required-attr` | `A11Y_SQ_ARIA_REQUIRED_ATTR` |
| `squirrelscan:accessibility/aria-required-children` | `A11Y_SQ_ARIA_REQUIRED_CHILDREN` |
| `squirrelscan:accessibility/aria-required-parent` | `A11Y_SQ_ARIA_REQUIRED_PARENT` |
| `squirrelscan:accessibility/aria-roles` | `A11Y_SQ_ARIA_ROLES` |
| `squirrelscan:accessibility/aria-text` | `A11Y_SQ_ARIA_TEXT` |
| `squirrelscan:accessibility/aria-toggle-field-name` | `A11Y_SQ_ARIA_TOGGLE_FIELD_NAME` |
| `squirrelscan:accessibility/aria-tooltip-name` | `A11Y_SQ_ARIA_TOOLTIP_NAME` |
| `squirrelscan:accessibility/aria-treeitem-name` | `A11Y_SQ_ARIA_TREEITEM_NAME` |
| `squirrelscan:accessibility/aria-valid-attr` | `A11Y_SQ_ARIA_VALID_ATTR` |
| `squirrelscan:accessibility/aria-valid-attr-value` | `A11Y_SQ_ARIA_VALID_ATTR_VALUE` |
| `squirrelscan:accessibility/button-name` | `A11Y_SQ_BUTTON_NAME` |
| `squirrelscan:accessibility/definition-list` | `A11Y_SQ_DEFINITION_LIST` |
| `squirrelscan:accessibility/dlitem` | `A11Y_SQ_DLITEM` |
| `squirrelscan:accessibility/duplicate-id-active` | `A11Y_SQ_DUPLICATE_ID_ACTIVE` |
| `squirrelscan:accessibility/duplicate-id-aria` | `A11Y_SQ_DUPLICATE_ID_ARIA` |
| `squirrelscan:accessibility/empty-heading` | `A11Y_SQ_EMPTY_HEADING` |
| `squirrelscan:accessibility/form-field-multiple-labels` | `A11Y_SQ_FORM_FIELD_MULTIPLE_LABELS` |
| `squirrelscan:accessibility/form-labels` | `A11Y_SQ_FORM_LABELS` |
| `squirrelscan:accessibility/frame-title` | `A11Y_SQ_FRAME_TITLE` |
| `squirrelscan:accessibility/heading-order` | `A11Y_SQ_HEADING_ORDER` |
| `squirrelscan:accessibility/html-lang-valid` | `A11Y_SQ_HTML_LANG_VALID` |
| `squirrelscan:accessibility/html-xml-lang-mismatch` | `A11Y_SQ_HTML_XML_LANG_MISMATCH` |
| `squirrelscan:accessibility/identical-links-same-purpose` | `A11Y_SQ_IDENTICAL_LINKS_SAME_PURPOSE` |
| `squirrelscan:accessibility/image-redundant-alt` | `A11Y_SQ_IMAGE_REDUNDANT_ALT` |
| `squirrelscan:accessibility/input-image-alt` | `A11Y_SQ_INPUT_IMAGE_ALT` |
| `squirrelscan:accessibility/input-types` | `A11Y_SQ_INPUT_TYPES` |
| `squirrelscan:accessibility/label-content-name-mismatch` | `A11Y_SQ_LABEL_CONTENT_NAME_MISMATCH` |
| `squirrelscan:accessibility/landmark-one-main` | `A11Y_SQ_LANDMARK_ONE_MAIN` |
| `squirrelscan:accessibility/landmark-regions` | `A11Y_SQ_LANDMARK_REGIONS` |
| `squirrelscan:accessibility/link-text` | `A11Y_SQ_LINK_TEXT` |
| `squirrelscan:accessibility/list-structure` | `A11Y_SQ_LIST_STRUCTURE` |
| `squirrelscan:accessibility/listitem` | `A11Y_SQ_LISTITEM` |
| `squirrelscan:accessibility/meta-refresh` | `A11Y_SQ_META_REFRESH` |
| `squirrelscan:accessibility/object-alt` | `A11Y_SQ_OBJECT_ALT` |
| `squirrelscan:accessibility/paste-inputs` | `A11Y_SQ_PASTE_INPUTS` |
| `squirrelscan:accessibility/select-name` | `A11Y_SQ_SELECT_NAME` |
| `squirrelscan:accessibility/skip-link` | `A11Y_SQ_SKIP_LINK` |
| `squirrelscan:accessibility/svg-img-alt` | `A11Y_SQ_SVG_IMG_ALT` |
| `squirrelscan:accessibility/tabindex` | `A11Y_SQ_TABINDEX` |
| `squirrelscan:accessibility/table-duplicate-name` | `A11Y_SQ_TABLE_DUPLICATE_NAME` |
| `squirrelscan:accessibility/table-headers` | `A11Y_SQ_TABLE_HEADERS` |
| `squirrelscan:accessibility/td-headers-attr` | `A11Y_SQ_TD_HEADERS_ATTR` |
| `squirrelscan:accessibility/th-has-data-cells` | `A11Y_SQ_TH_HAS_DATA_CELLS` |
| `squirrelscan:accessibility/valid-lang` | `A11Y_SQ_VALID_LANG` |
| `squirrelscan:accessibility/video-captions` | `A11Y_SQ_VIDEO_CAPTIONS` |
| `squirrelscan:accessibility/zoom-disabled` | `A11Y_SQ_ZOOM_DISABLED` |
| `squirrelscan:agent-experience/agents-md` | `GEO_AGENTS_MD` |
| `squirrelscan:agent-experience/ai-crawlers` | `AGENT_AI_CRAWLER_CLASS_BLOCKED`, `AI_CRAWLER_BLOCKED` |
| `squirrelscan:agent-experience/answer-blocks` | `AGENT_ANSWER_BLOCK_WEAK`, `AGENT_TABLE_SOURCE_MISSING` |
| `squirrelscan:agent-experience/commerce-readiness` | `AGENT_COMMERCE_OFFER_INCOMPLETE` |
| `squirrelscan:agent-experience/content-signals` | `AGENT_CONTENT_SIGNAL_CONFLICT`, `AGENT_CONTENT_SIGNAL_INVALID` |
| `squirrelscan:agent-experience/llms-txt` | `GEO_LLMS_TXT_FORMAT`, `GEO_LLMS_TXT_HTML_FALLBACK` |
| `squirrelscan:agent-experience/markdown-response` | `GEO_MARKDOWN_NEGOTIATION_ERROR`, `GEO_MARKDOWN_UNAVAILABLE` |
| `squirrelscan:agent-experience/noai-signals` | `GEO_NOAI_DECLARED` |
| `squirrelscan:agent-experience/token-weight` | `AGENT_TEXT_RATIO_LOW`, `AGENT_TOKEN_BUDGET` |
| `squirrelscan:agent-experience/webmcp` | `AGENT_WEBMCP_INVALID` |
| `squirrelscan:analytics/consent-mode` | `ANALYTICS_CONSENT_MODE` |
| `squirrelscan:analytics/duplicate-tags` | `ANALYTICS_DUPLICATE_TAGS` |
| `squirrelscan:content/article-links` | `CONTENT_ARTICLE_LINKS` |
| `squirrelscan:content/author-info` | `CONTENT_AUTHOR_INFO` |
| `squirrelscan:content/broken-html` | `CONTENT_BROKEN_HTML` |
| `squirrelscan:content/common-misspellings` | `CONTENT_COMMON_MISSPELLING` |
| `squirrelscan:content/conversion-path` | `CONTENT_CONVERSION_PATH` |
| `squirrelscan:content/date-agreement` | `CONTENT_DATE_AGREEMENT` |
| `squirrelscan:content/dev-leakage` | `CONTENT_DEV_LEAKAGE` |
| `squirrelscan:content/duplicate-content` | `CONTENT_DUPLICATE_EXACT` |
| `squirrelscan:content/duplicate-description` | `CONTENT_DUPLICATE_DESCRIPTION` |
| `squirrelscan:content/duplicate-title` | `CORE_TITLE_UNIQUE` |
| `squirrelscan:content/font-consistency` | `CONTENT_FONT_SPRAWL` |
| `squirrelscan:content/freshness` | `CONTENT_FRESHNESS` |
| `squirrelscan:content/h1-title-alignment` | `CONTENT_H1_TITLE_ALIGNMENT` |
| `squirrelscan:content/heading-hierarchy` | `CONTENT_HEADING_EMPTY`, `CONTENT_HEADING_HIERARCHY` |
| `squirrelscan:content/keyword-stuffing` | `CONTENT_KEYWORD_STUFFING` |
| `squirrelscan:content/meta-in-body` | `CONTENT_META_IN_BODY` |
| `squirrelscan:content/mime-type` | `CONTENT_MIME_TYPE` |
| `squirrelscan:content/mojibake` | `CONTENT_MOJIBAKE` |
| `squirrelscan:content/near-duplicate` | `CONTENT_DUPLICATE_NEAR` |
| `squirrelscan:content/placeholder-contact` | `CONTENT_PLACEHOLDER_CONTACT` |
| `squirrelscan:content/placeholder-media` | `CONTENT_PLACEHOLDER_MEDIA` |
| `squirrelscan:content/placeholder-text` | `CONTENT_PLACEHOLDER_TEXT`, `CONTENT_PLACEHOLDER_TITLE` |
| `squirrelscan:content/stale-copyright` | `CONTENT_STALE_COPYRIGHT` |
| `squirrelscan:content/stale-dated-copy` | `CONTENT_STALE_DATED_COPY` |
| `squirrelscan:content/terminology-consistency` | `CONTENT_TERMINOLOGY` |
| `squirrelscan:content/thin-vs-site-norm` | `CONTENT_THIN_VS_SITE` |
| `squirrelscan:content/title-pattern-outlier` | `CONTENT_TITLE_PATTERN` |
| `squirrelscan:content/truncation-artifacts` | `CONTENT_TRUNCATION` |
| `squirrelscan:content/typography` | `CONTENT_TYPOGRAPHY` |
| `squirrelscan:content/unrendered-markup` | `CONTENT_UNRENDERED_MARKUP` |
| `squirrelscan:content/voice-consistency` | `CONTENT_VOICE_CONSISTENCY` |
| `squirrelscan:content/word-count` | `CONTENT_WORD_COUNT` |
| `squirrelscan:core/canonical` | `CORE_CANONICAL_PRESENT`, `CORE_CANONICAL_VALID` |
| `squirrelscan:core/canonical-form-drift` | `CORE_CANONICAL_FORM_DRIFT` |
| `squirrelscan:core/canonical-header` | `CORE_CANONICAL_HEADER` |
| `squirrelscan:core/charset` | `HTMLVAL_CHARSET` |
| `squirrelscan:core/doctype` | `HTMLVAL_DOCTYPE` |
| `squirrelscan:core/favicon` | `CORE_FAVICON_PRESENT` |
| `squirrelscan:core/h1` | `CORE_H1_PRESENT`, `CORE_H1_SINGLE` |
| `squirrelscan:core/meta-description` | `CORE_DESCRIPTION_LENGTH`, `CORE_DESCRIPTION_PRESENT` |
| `squirrelscan:core/meta-title` | `CORE_TITLE_LENGTH`, `CORE_TITLE_PRESENT` |
| `squirrelscan:core/nosnippet` | `CORE_NOSNIPPET` |
| `squirrelscan:core/og-tags` | `SOCIAL_OG_DESCRIPTION`, `SOCIAL_OG_IMAGE`, `SOCIAL_OG_TITLE` |
| `squirrelscan:core/robots-meta` | `CORE_ROBOTS_META` |
| `squirrelscan:core/title-unique` | `CORE_TITLE_UNIQUE` |
| `squirrelscan:core/twitter-cards` | `SOCIAL_TWITTER_CARD` |
| `squirrelscan:crawl/all-noindex-pages` | `CRAWL_NOINDEX_PAGES_SITE` |
| `squirrelscan:crawl/canonical-chain` | `CRAWL_CANONICAL_PROTOCOL`, `CRAWL_CANONICAL_REDIRECT_LIKE` |
| `squirrelscan:crawl/conflicting-index-signals` | `CRAWL_CONFLICTING_INDEX_SIGNALS` |
| `squirrelscan:crawl/custom-404` | `CRAWL_CUSTOM_404` |
| `squirrelscan:crawl/html-size` | `CRAWL_HTML_SIZE` |
| `squirrelscan:crawl/indexability` | `CRAWL_HEADER_NOINDEX` |
| `squirrelscan:crawl/indexability-conflicts` | `CRAWL_ROBOTS_BLOCKED_INDEXABLE` |
| `squirrelscan:crawl/indexable-search-results` | `CRAWL_SEARCH_RESULTS_INDEXABLE` |
| `squirrelscan:crawl/single-page-site` | `CRAWL_SINGLE_PAGE_SITE` |
| `squirrelscan:eeat/about-page` | `EEAT_ABOUT_MISSING`, `EEAT_ABOUT_THIN` |
| `squirrelscan:eeat/affiliate-disclosure` | `EEAT_AFFILIATE_UNDISCLOSED` |
| `squirrelscan:eeat/author-byline` | `EEAT_AUTHOR_MISSING` |
| `squirrelscan:eeat/author-expertise` | `EEAT_AUTHOR_EXPERTISE_MISSING` |
| `squirrelscan:eeat/byline-consistency` | `EEAT_BYLINE_INCONSISTENT` |
| `squirrelscan:eeat/citations` | `EEAT_CITATIONS_MISSING` |
| `squirrelscan:eeat/contact-page` | `EEAT_CONTACT_METHODS`, `EEAT_CONTACT_MISSING` |
| `squirrelscan:eeat/content-dates` | `EEAT_DATE_MISSING`, `EEAT_DATE_MODIFIED_MISSING` |
| `squirrelscan:eeat/disclaimers` | `EEAT_DISCLAIMER_MISSING` |
| `squirrelscan:eeat/editorial-policy` | `EEAT_EDITORIAL_MISSING` |
| `squirrelscan:eeat/physical-address` | `EEAT_ADDRESS_MISSING` |
| `squirrelscan:eeat/privacy-policy` | `EEAT_PRIVACY_MISSING`, `EEAT_PRIVACY_UNLINKED` |
| `squirrelscan:eeat/terms-of-service` | `EEAT_TERMS_MISSING` |
| `squirrelscan:eeat/trust-signals` | `EEAT_TRUST_SIGNALS_MISSING` |
| `squirrelscan:eeat/ymyl-detection` | `EEAT_YMYL_DETECTED` |
| `squirrelscan:i18n/hreflang-targets` | `I18N_HREFLANG_NO_RETURN`, `I18N_HREFLANG_TO_BROKEN`, `I18N_HREFLANG_TO_NOINDEX` |
| `squirrelscan:i18n/lang-attribute` | `I18N_LANG_FORMAT` |
| `squirrelscan:i18n/locale-mixing` | `I18N_LOCALE_MIXING` |
| `squirrelscan:images/alt-text` | `IMG_ALT_MISSING` |
| `squirrelscan:images/aspect-mismatch` | `IMG_ASPECT_MISMATCH` |
| `squirrelscan:images/broken-images` | `IMG_BROKEN` |
| `squirrelscan:images/dimensions` | `IMG_DIMENSIONS_MISSING` |
| `squirrelscan:images/figure-figcaption` | `IMG_FIGURE_NO_CAPTION` |
| `squirrelscan:images/filename-quality` | `IMG_FILENAME_QUALITY` |
| `squirrelscan:images/hotlinked` | `IMG_HOTLINKED` |
| `squirrelscan:images/image-file-size` | `IMG_FILE_SIZE_LARGE` |
| `squirrelscan:images/lazy-loading` | `IMG_LAZY_MISSING` |
| `squirrelscan:images/modern-format` | `IMG_LEGACY_FORMAT` |
| `squirrelscan:images/offscreen-lazy` | `IMG_LAZY_MISSING` |
| `squirrelscan:images/optimized` | `IMG_LEGACY_FORMAT` |
| `squirrelscan:images/picture-element` | `IMG_PICTURE_NO_FALLBACK` |
| `squirrelscan:images/srcset` | `IMG_NOT_RESPONSIVE` |
| `squirrelscan:images/svg-inline` | `IMG_INLINE_SVG_LARGE` |
| `squirrelscan:legal/cookie-consent` | `LEGAL_COOKIE_CONSENT` |
| `squirrelscan:legal/privacy-policy` | `LEGAL_PRIVACY_POLICY` |
| `squirrelscan:legal/terms-of-service` | `LEGAL_TERMS_OF_SERVICE` |
| `squirrelscan:links/anchor-mismatch` | `LINK_ANCHOR_MISMATCH` |
| `squirrelscan:links/anchor-target-conflict` | `LINK_ANCHOR_TARGET_CONFLICT` |
| `squirrelscan:links/anchor-text` | `LINK_ANCHOR_EMPTY`, `LINK_ANCHOR_GENERIC` |
| `squirrelscan:links/click-depth` | `LINK_CLICK_DEPTH` |
| `squirrelscan:links/dead-end-pages` | `LINK_DEAD_END` |
| `squirrelscan:links/generic-anchor-density` | `LINK_GENERIC_ANCHOR_DENSITY` |
| `squirrelscan:links/https-downgrade` | `LINK_HTTPS_DOWNGRADE` |
| `squirrelscan:links/internal-links` | `LINK_DEAD_END`, `LINK_EXCESSIVE_LINKS` |
| `squirrelscan:links/invalid-links` | `LINK_INVALID_HREF` |
| `squirrelscan:links/nav-set-divergence` | `LINK_NAV_DIVERGENT` |
| `squirrelscan:links/no-contextual-inbound` | `LINK_CHROME_ONLY_INBOUND` |
| `squirrelscan:links/nofollow-internal` | `LINK_NOFOLLOW_INTERNAL` |
| `squirrelscan:links/orphan-pages` | `LINK_ORPHAN_PAGE`, `LINK_WEAK_INBOUND` |
| `squirrelscan:links/tel-mailto` | `LINK_TEL_MAILTO_FORMAT` |
| `squirrelscan:links/weak-internal-links` | `LINK_WEAK_INBOUND` |
| `squirrelscan:local/geo-meta` | `LOCAL_GEO_META_MISSING` |
| `squirrelscan:local/nap-consistency` | `LOCAL_NAP_ADDRESS_MISMATCH`, `LOCAL_NAP_FORMAT_DRIFT`, `LOCAL_NAP_PHONE_MISMATCH` |
| `squirrelscan:local/service-area` | `LOCAL_SERVICE_AREA_MISSING` |
| `squirrelscan:mobile/font-size` | `MOBILE_FONT_SIZE_SMALL` |
| `squirrelscan:mobile/horizontal-scroll` | `MOBILE_HORIZONTAL_SCROLL` |
| `squirrelscan:mobile/input-zoom` | `MOBILE_INPUT_ZOOM` |
| `squirrelscan:mobile/interstitials` | `MOBILE_INTERSTITIAL` |
| `squirrelscan:mobile/tap-targets` | `MOBILE_TAP_TARGET_SMALL` |
| `squirrelscan:mobile/viewport` | `MOBILE_VIEWPORT_CONTENT`, `MOBILE_VIEWPORT_FIXED_WIDTH`, `MOBILE_VIEWPORT_MISSING` |
| `squirrelscan:mobile/viewport-zoom` | `MOBILE_VIEWPORT_ZOOM_DISABLED` |
| `squirrelscan:performance/carousel-hidden-eager` | `PERF_CAROUSEL_HIDDEN_EAGER` |
| `squirrelscan:performance/cls-hints` | `PERF_IFRAME_NO_DIMENSIONS`, `PERF_IMAGE_NO_DIMENSIONS` |
| `squirrelscan:performance/critical-request-chains` | `PERF_CSS_IMPORT_CHAIN` |
| `squirrelscan:performance/css-file-size` | `PERF_CSS_FILE_LARGE` |
| `squirrelscan:performance/dom-size` | `PERF_DOM_DEEP`, `PERF_DOM_WIDE` |
| `squirrelscan:performance/font-delivery` | `PERF_FONT_RENDER_BLOCKING` |
| `squirrelscan:performance/font-loading` | `PERF_GOOGLE_FONTS_NO_PRECONNECT` |
| `squirrelscan:performance/framework-data-payload` | `PERF_FRAMEWORK_PAYLOAD` |
| `squirrelscan:performance/inp-hints` | `PERF_INP_BLOCKING_SCRIPTS`, `PERF_INP_THIRD_PARTY_SCRIPTS` |
| `squirrelscan:performance/js-file-size` | `PERF_JS_FILE_LARGE` |
| `squirrelscan:performance/lcp-fetchpriority` | `PERF_LCP_NOT_PRIORITIZED` |
| `squirrelscan:performance/legacy-js` | `PERF_LEGACY_ES5_CODE` |
| `squirrelscan:performance/preconnect` | `PERF_PRECONNECT_MISSING` |
| `squirrelscan:performance/render-blocking` | `PERF_RENDER_BLOCKING_HEAD` |
| `squirrelscan:performance/total-byte-weight` | `PERF_ASSET_TOTAL_WEIGHT` |
| `squirrelscan:reliability/broken-resources` | `IMG_BROKEN`, `LINK_BROKEN_RESOURCE` |
| `squirrelscan:security/cookie-flags` | `SECURITY_COOKIE_FLAGS` |
| `squirrelscan:security/csp` | `SECURITY_CSP_MISSING`, `SECURITY_CSP_WEAK` |
| `squirrelscan:security/csp-blocks-own-resources` | `SECURITY_CSP_BLOCKS_RESOURCES` |
| `squirrelscan:security/exposed-files` | `SECURITY_EXPOSED_FILES` |
| `squirrelscan:security/form-captcha` | `SECURITY_FORM_CAPTCHA` |
| `squirrelscan:security/form-https` | `SECURITY_FORM_HTTP` |
| `squirrelscan:security/hsts` | `SECURITY_HSTS` |
| `squirrelscan:security/http-to-https` | `SECURITY_HTTP_NO_REDIRECT` |
| `squirrelscan:security/https` | `SECURITY_HTTPS` |
| `squirrelscan:security/leaked-secrets` | `SECURITY_LEAKED_SECRETS` |
| `squirrelscan:security/mixed-content` | `SECURITY_MIXED_CONTENT` |
| `squirrelscan:security/new-tab` | `SECURITY_NEW_TAB_OPENER` |
| `squirrelscan:security/password-form-get` | `SECURITY_PASSWORD_FORM_GET` |
| `squirrelscan:security/permissions-policy` | `SECURITY_PERMISSIONS_POLICY` |
| `squirrelscan:security/referrer-policy` | `SECURITY_REFERRER_POLICY` |
| `squirrelscan:security/security-txt` | `SECURITY_TXT` |
| `squirrelscan:security/sri` | `SECURITY_SRI` |
| `squirrelscan:security/third-party-cookies` | `SECURITY_THIRD_PARTY_TRACKERS` |
| `squirrelscan:security/token-storage` | `SECURITY_TOKEN_STORAGE` |
| `squirrelscan:security/version-disclosure` | `SECURITY_VERSION_DISCLOSURE` |
| `squirrelscan:security/x-content-type` | `SECURITY_X_CONTENT_TYPE` |
| `squirrelscan:security/x-frame-options` | `SECURITY_X_FRAME_OPTIONS` |
| `squirrelscan:site-integrity/orphan-page` | `INTEGRITY_ORPHAN_PAGE` |
| `squirrelscan:social/asset-divergence` | `SOCIAL_ASSET_DIVERGENCE` |
| `squirrelscan:social/og-image-size` | `SOCIAL_OG_IMAGE_SIZE` |
| `squirrelscan:social/og-url-match` | `SOCIAL_OG_URL_MATCH` |
| `squirrelscan:social/share-buttons` | `SOCIAL_SHARE_BUTTONS` |
| `squirrelscan:social/social-profiles` | `SOCIAL_PROFILES` |
| `squirrelscan:structured-data/article` | `SCHEMA_ARTICLE_DATE_NOT_ISO` |
| `squirrelscan:structured-data/breadcrumb` | `SCHEMA_BREADCRUMB_INVALID` |
| `squirrelscan:structured-data/coverage-outlier` | `SCHEMA_COVERAGE_OUTLIER` |
| `squirrelscan:structured-data/entity-authors` | `SCHEMA_AUTHOR_NOT_ENTITY` |
| `squirrelscan:structured-data/entity-conflicts` | `SCHEMA_ENTITY_NAME_CONFLICT` |
| `squirrelscan:structured-data/entity-dangling` | `SCHEMA_ENTITY_REF_UNDECLARED` |
| `squirrelscan:structured-data/entity-id-format` | `SCHEMA_ENTITY_ID_RELATIVE` |
| `squirrelscan:structured-data/entity-identity` | `SCHEMA_ENTITY_UNIDENTIFIED` |
| `squirrelscan:structured-data/entity-local-business-per-page` | `SCHEMA_LOCAL_BUSINESS_REPEATED` |
| `squirrelscan:structured-data/entity-organization-missing` | `SCHEMA_ORGANIZATION_MISSING` |
| `squirrelscan:structured-data/entity-orphan` | `SCHEMA_ENTITY_ORPHAN` |
| `squirrelscan:structured-data/entity-publisher-mismatch` | `SCHEMA_PUBLISHER_MISMATCH` |
| `squirrelscan:structured-data/entity-sameas-missing` | `SCHEMA_ORGANIZATION_SAMEAS_MISSING` |
| `squirrelscan:structured-data/entity-split-identity` | `SCHEMA_PERSON_SPLIT` |
| `squirrelscan:structured-data/entity-type-drift` | `SCHEMA_ENTITY_FAMILY_DRIFT` |
| `squirrelscan:structured-data/entity-website-missing` | `SCHEMA_WEBSITE_MISSING` |
| `squirrelscan:structured-data/expected-type` | `SCHEMA_EXPECTED_TYPE_MISSING` |
| `squirrelscan:structured-data/faq` | `SCHEMA_FAQ_FIELD_MISSING` |
| `squirrelscan:structured-data/json-ld-valid` | `SCHEMA_JSON_LD_STRUCTURE` |
| `squirrelscan:structured-data/local-business` | `SCHEMA_LOCAL_BUSINESS_LOCATION_MISSING` |
| `squirrelscan:structured-data/organization` | `SCHEMA_ORGANIZATION_LOGO_MISSING`, `SCHEMA_ORGANIZATION_SAMEAS_SOCIAL_MISSING` |
| `squirrelscan:structured-data/product` | `SCHEMA_PRODUCT_RATING_MISSING` |
| `squirrelscan:structured-data/rating-scope` | `SCHEMA_RATING_SITEWIDE` |
| `squirrelscan:structured-data/review` | `SCHEMA_AGGREGATE_RATING_MISSING` |
| `squirrelscan:structured-data/video` | `SCHEMA_VIDEO_DURATION_INVALID` |
| `squirrelscan:structured-data/website-search` | `SCHEMA_WEBSITE_SEARCH_INCOMPLETE` |
| `squirrelscan:url/hyphens` | `URL_UNDERSCORES` |
| `squirrelscan:url/length` | `URL_LENGTH_LONG` |
| `squirrelscan:url/lowercase` | `URL_UPPERCASE` |
| `squirrelscan:url/parameters` | `URL_PARAMETERS_EXCESSIVE` |
| `squirrelscan:url/session-ids` | `URL_SESSION_ID` |
| `squirrelscan:url/slug-convention` | `URL_SLUG_CONVENTION` |
| `squirrelscan:url/slug-keywords` | `URL_SLUG_NUMERIC_ID` |
| `squirrelscan:url/special-chars` | `URL_SPECIAL_CHARS` |
| `squirrelscan:url/stop-words` | `URL_STOP_WORDS` |
| `squirrelscan:url/trailing-slash` | `URL_TRAILING_SLASH`, `URL_TRAILING_SLASH_DUPLICATE` |
| `squirrelscan:video/video-accessible` | `SCHEMA_VIDEO_CAPTIONS_MISSING` |
| `squirrelscan:video/video-schema` | `SCHEMA_VIDEO_MARKUP_MISSING` |
| `squirrelscan:video/video-thumbnail` | `SCHEMA_VIDEO_POSTER_MISSING` |

## Not mapped

### a11y (9)

- `seomator:a11y-color-contrast`
- `seomator:a11y-focus-visible`
- `seomator:a11y-touch-targets`
- `squirrelscan:accessibility/autocomplete-tokens`
- `squirrelscan:accessibility/color-contrast`
- `squirrelscan:accessibility/focus-visible`
- `squirrelscan:accessibility/link-in-text-block`
- `squirrelscan:accessibility/reduced-motion`
- `squirrelscan:accessibility/touch-targets`

### content (9)

- `seomator:content-description-pixel-width`
- `seomator:content-reading-level`
- `seomator:content-title-pixel-width`
- `seomator:social-og-image-reachable`
- `seomator:social-og-image-size`
- `squirrelscan:content/color-sprawl`
- `squirrelscan:content/hidden-text`
- `squirrelscan:content/quality`
- `squirrelscan:content/reading-level`

### crawl (45)

- `seomator:crawl-canonical-to-noindex`
- `seomator:crawl-isolated-url`
- `seomator:crawl-pagination-isolated`
- `seomator:crawl-pagination-orphaned`
- `seomator:crawl-sitemap-cross-duplicates`
- `seomator:crawl-sitemap-date-drift`
- `seomator:crawl-sitemap-in-robotstxt`
- `seomator:crawl-sitemap-lastmod`
- `seomator:crawl-sitemap-non-200`
- `seomator:crawl-sitemap-orphan-urls`
- `seomator:crawl-sitemap-size-limit`
- `seomator:crawl-sitemap-url-limit`
- `seomator:redirect-broken`
- `seomator:redirect-case-normalization`
- `seomator:redirect-loop`
- `seomator:redirect-resource`
- `seomator:redirect-resource-broken`
- `seomator:redirect-resource-chain`
- `seomator:redirect-resource-loop`
- `seomator:technical-404-page`
- `seomator:technical-4xx-non-404`
- `seomator:technical-amp-pairing`
- `seomator:technical-robots-txt-exists`
- `seomator:technical-server-error`
- `seomator:technical-sitemap-exists`
- `seomator:technical-sitemap-valid`
- `seomator:technical-timeout`
- `squirrelscan:crawl/home-page-unreachable`
- `squirrelscan:crawl/noindex-in-sitemap`
- `squirrelscan:crawl/pagination`
- `squirrelscan:crawl/pdf-size`
- `squirrelscan:crawl/redirect-chain`
- `squirrelscan:crawl/rendered-signal-mismatch`
- `squirrelscan:crawl/robots-meta-conflict`
- `squirrelscan:crawl/robots-txt`
- `squirrelscan:crawl/schema-noindex-conflict`
- `squirrelscan:crawl/server-errors`
- `squirrelscan:crawl/sitemap-4xx`
- `squirrelscan:crawl/sitemap-coverage`
- `squirrelscan:crawl/sitemap-domain`
- `squirrelscan:crawl/sitemap-exists`
- `squirrelscan:crawl/sitemap-lastmod-churn`
- `squirrelscan:crawl/sitemap-lastmod-drift`
- `squirrelscan:crawl/sitemap-valid`
- `squirrelscan:crawl/soft-404`

### geo (13)

- `seomator:geo-pay-per-crawl`
- `seomator:geo-rsl-license`
- `seomator:geo-well-known`
- `squirrelscan:agent-experience/agent-blocking`
- `squirrelscan:agent-experience/api-discovery`
- `squirrelscan:agent-experience/archive-indexing`
- `squirrelscan:agent-experience/content-without-js`
- `squirrelscan:agent-experience/pay-per-crawl`
- `squirrelscan:agent-experience/rsl-license`
- `squirrelscan:agent-experience/well-known-agent`
- `squirrelscan:ai/llm-parsability`
- `squirrelscan:ai/page-type-match`
- `squirrelscan:eeat/authority-signals`

### links (29)

- `seomator:i18n-hreflang-conflicting`
- `seomator:i18n-hreflang-relative-url`
- `seomator:i18n-hreflang-to-redirect`
- `seomator:i18n-hreflang-x-default`
- `seomator:images-background-seo`
- `seomator:images-oversized-delivery`
- `seomator:links-broken-internal`
- `seomator:links-external-valid`
- `seomator:links-redirect-chains`
- `seomator:mobile-font-size`
- `seomator:mobile-horizontal-scroll`
- `seomator:mobile-interstitials`
- `seomator:mobile-parity-canonical`
- `seomator:mobile-parity-content`
- `seomator:mobile-parity-links`
- `seomator:mobile-parity-structured-data`
- `seomator:mobile-parity-title`
- `seomator:mobile-separate-urls`
- `squirrelscan:i18n/hreflang`
- `squirrelscan:images/responsive-size`
- `squirrelscan:links/dead-links`
- `squirrelscan:links/external-links`
- `squirrelscan:links/redirect-chains`
- `squirrelscan:mobile/web-app-manifest`
- `squirrelscan:reliability/broken-anchors`
- `squirrelscan:reliability/broken-external-links`
- `squirrelscan:reliability/broken-forms`
- `squirrelscan:reliability/broken-links`
- `squirrelscan:reliability/js-errors`

### perf (41)

- `seomator:cwv-cls`
- `seomator:cwv-fcp`
- `seomator:cwv-inp`
- `seomator:cwv-lcp`
- `seomator:js-canonical-mismatch`
- `seomator:js-console-errors`
- `seomator:js-description-modified`
- `seomator:js-h1-modified`
- `seomator:js-noindex-mismatch`
- `seomator:js-rendered-canonical`
- `seomator:js-rendered-content`
- `seomator:js-rendered-description`
- `seomator:js-rendered-h1`
- `seomator:js-rendered-links`
- `seomator:js-rendered-title`
- `seomator:js-title-modified`
- `seomator:perf-asset-compression`
- `seomator:perf-brotli`
- `seomator:perf-css-file-size`
- `seomator:perf-http2`
- `seomator:perf-preconnect`
- `seomator:perf-text-compression`
- `seomator:perf-unused-css`
- `seomator:perf-unused-js`
- `squirrelscan:performance/animated-content`
- `squirrelscan:performance/asset-compression`
- `squirrelscan:performance/bad-caching`
- `squirrelscan:performance/browser-required`
- `squirrelscan:performance/cache-headers`
- `squirrelscan:performance/compression`
- `squirrelscan:performance/content-in-js-bundle`
- `squirrelscan:performance/duplicate-js`
- `squirrelscan:performance/http2`
- `squirrelscan:performance/js-libraries`
- `squirrelscan:performance/js-redirects`
- `squirrelscan:performance/lazy-above-fold`
- `squirrelscan:performance/lcp-hints`
- `squirrelscan:performance/source-maps`
- `squirrelscan:performance/ttfb`
- `squirrelscan:performance/unminified-css`
- `squirrelscan:performance/unminified-js`

### security (24)

- `seomator:security-brand-impersonation`
- `seomator:security-ssl-expiry`
- `seomator:security-ssl-protocol`
- `squirrelscan:analytics/gtm-present`
- `squirrelscan:legal/subprocessor-disclosure`
- `squirrelscan:security/auth-endpoint-disclosure`
- `squirrelscan:security/client-side-authz`
- `squirrelscan:security/exposed-actuator`
- `squirrelscan:security/graphql-get-mutations`
- `squirrelscan:security/graphql-introspection`
- `squirrelscan:security/json-sensitive-fields`
- `squirrelscan:security/open-redirect`
- `squirrelscan:security/supabase-rls`
- `squirrelscan:security/tls-certificate`
- `squirrelscan:security/unauthenticated-api`
- `squirrelscan:site-integrity/brand-impersonation`
- `squirrelscan:site-integrity/chrome-outlier`
- `squirrelscan:site-integrity/cloaking`
- `squirrelscan:site-integrity/fake-auth-overlay`
- `squirrelscan:site-integrity/kit-signature`
- `squirrelscan:site-integrity/known-malicious-url`
- `squirrelscan:site-integrity/obfuscated-script`
- `squirrelscan:site-integrity/seo-doorway`
- `squirrelscan:site-integrity/template-discontinuity`

