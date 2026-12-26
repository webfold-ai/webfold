//! geo rules: E-E-A-T trust pages and attribution, local-business markup, and AI-agent readiness
//! (robots policy for agents, llms.txt, AGENTS.md, Markdown, text weight, WebMCP, commerce
//! markup). Submodules: `scan` (shared reads), `eeat`, `trust` (the trust-signal score of a page
//! that sells), `local`, `agent`. Heuristics are labelled as such where they are judged. See
//! `seo_rules/mod.rs` for the contract.

mod agent;
mod ansvisor;
mod discovery;
mod eeat;
mod local;
pub(crate) mod scan;
mod structure;
mod trust;

use crate::seo_audit::{CrawledPage, Finding, SiteInputs};
use crate::seo_rules::is_ok;
use scan::PageFacts;

/// Pairs of (incumbent rule id, our finding code) this family covers. An incumbent may map to
/// more than one code, and a code may cover more than one incumbent. `AI_CRAWLER_BLOCKED` is
/// emitted by `seo_audit` for the six training crawlers and is listed where it covers an id.
pub const COVERAGE: &[(&str, &str)] = &[
    ("seomator:eeat-about-page", "EEAT_ABOUT_MISSING"),
    ("seomator:eeat-about-page", "EEAT_ABOUT_THIN"),
    (
        "seomator:eeat-affiliate-disclosure",
        "EEAT_AFFILIATE_UNDISCLOSED",
    ),
    ("seomator:eeat-author-byline", "EEAT_AUTHOR_MISSING"),
    (
        "seomator:eeat-author-expertise",
        "EEAT_AUTHOR_EXPERTISE_MISSING",
    ),
    ("seomator:eeat-citations", "EEAT_CITATIONS_MISSING"),
    ("seomator:eeat-contact-page", "EEAT_CONTACT_MISSING"),
    ("seomator:eeat-contact-page", "EEAT_CONTACT_METHODS"),
    ("seomator:eeat-content-dates", "EEAT_DATE_MISSING"),
    ("seomator:eeat-content-dates", "EEAT_DATE_MODIFIED_MISSING"),
    ("seomator:eeat-disclaimers", "EEAT_DISCLAIMER_MISSING"),
    ("seomator:eeat-editorial-policy", "EEAT_EDITORIAL_MISSING"),
    ("seomator:eeat-physical-address", "EEAT_ADDRESS_MISSING"),
    ("seomator:eeat-privacy-policy", "EEAT_PRIVACY_MISSING"),
    ("seomator:eeat-privacy-policy", "EEAT_PRIVACY_UNLINKED"),
    ("seomator:eeat-terms-of-service", "EEAT_TERMS_MISSING"),
    ("seomator:eeat-trust-signals", "EEAT_TRUST_SIGNALS_MISSING"),
    ("seomator:eeat-ymyl-detection", "EEAT_YMYL_DETECTED"),
    ("seomator:eeat-geo-meta", "LOCAL_GEO_META_MISSING"),
    ("seomator:eeat-nap-consistency", "LOCAL_NAP_PHONE_MISMATCH"),
    ("seomator:eeat-nap-consistency", "LOCAL_NAP_FORMAT_DRIFT"),
    (
        "seomator:eeat-nap-consistency",
        "LOCAL_NAP_ADDRESS_MISMATCH",
    ),
    ("seomator:geo-semantic-html", "GEO_SEMANTIC_HTML_MISSING"),
    ("seomator:geo-content-structure", "GEO_CONTENT_STRUCTURE"),
    ("seomator:geo-ai-bot-access", "AI_CRAWLER_BLOCKED"),
    (
        "seomator:geo-ai-bot-access",
        "AGENT_AI_CRAWLER_CLASS_BLOCKED",
    ),
    ("seomator:geo-llms-txt", "GEO_LLMS_TXT_HTML_FALLBACK"),
    ("seomator:geo-llms-txt", "GEO_LLMS_TXT_FORMAT"),
    ("seomator:geo-schema-drift", "GEO_SCHEMA_DRIFT"),
    (
        "seomator:geo-content-signals",
        "AGENT_CONTENT_SIGNAL_INVALID",
    ),
    (
        "seomator:geo-content-signals",
        "AGENT_CONTENT_SIGNAL_CONFLICT",
    ),
    ("seomator:geo-noai-signals", "GEO_NOAI_DECLARED"),
    ("seomator:geo-agents-md", "GEO_AGENTS_MD"),
    ("seomator:geo-markdown-response", "GEO_MARKDOWN_UNAVAILABLE"),
    (
        "seomator:geo-markdown-response",
        "GEO_MARKDOWN_NEGOTIATION_ERROR",
    ),
    (
        "seomator:geo-markdown-page",
        "GEO_MARKDOWN_PAGE_NOT_ADVERTISED",
    ),
    ("squirrelscan:eeat/author-byline", "EEAT_AUTHOR_MISSING"),
    ("squirrelscan:eeat/content-dates", "EEAT_DATE_MISSING"),
    (
        "squirrelscan:eeat/content-dates",
        "EEAT_DATE_MODIFIED_MISSING",
    ),
    (
        "squirrelscan:eeat/byline-consistency",
        "EEAT_BYLINE_INCONSISTENT",
    ),
    (
        "squirrelscan:eeat/author-expertise",
        "EEAT_AUTHOR_EXPERTISE_MISSING",
    ),
    ("squirrelscan:eeat/citations", "EEAT_CITATIONS_MISSING"),
    ("squirrelscan:eeat/about-page", "EEAT_ABOUT_MISSING"),
    ("squirrelscan:eeat/about-page", "EEAT_ABOUT_THIN"),
    (
        "squirrelscan:eeat/editorial-policy",
        "EEAT_EDITORIAL_MISSING",
    ),
    ("squirrelscan:eeat/contact-page", "EEAT_CONTACT_MISSING"),
    ("squirrelscan:eeat/contact-page", "EEAT_CONTACT_METHODS"),
    ("squirrelscan:eeat/physical-address", "EEAT_ADDRESS_MISSING"),
    ("squirrelscan:eeat/privacy-policy", "EEAT_PRIVACY_MISSING"),
    ("squirrelscan:eeat/privacy-policy", "EEAT_PRIVACY_UNLINKED"),
    ("squirrelscan:eeat/terms-of-service", "EEAT_TERMS_MISSING"),
    (
        "squirrelscan:eeat/trust-signals",
        "EEAT_TRUST_SIGNALS_MISSING",
    ),
    ("squirrelscan:eeat/ymyl-detection", "EEAT_YMYL_DETECTED"),
    ("squirrelscan:eeat/disclaimers", "EEAT_DISCLAIMER_MISSING"),
    (
        "squirrelscan:eeat/affiliate-disclosure",
        "EEAT_AFFILIATE_UNDISCLOSED",
    ),
    (
        "squirrelscan:local/nap-consistency",
        "LOCAL_NAP_PHONE_MISMATCH",
    ),
    (
        "squirrelscan:local/nap-consistency",
        "LOCAL_NAP_FORMAT_DRIFT",
    ),
    (
        "squirrelscan:local/nap-consistency",
        "LOCAL_NAP_ADDRESS_MISMATCH",
    ),
    ("squirrelscan:local/geo-meta", "LOCAL_GEO_META_MISSING"),
    (
        "squirrelscan:local/service-area",
        "LOCAL_SERVICE_AREA_MISSING",
    ),
    (
        "squirrelscan:agent-experience/token-weight",
        "AGENT_TEXT_RATIO_LOW",
    ),
    (
        "squirrelscan:agent-experience/token-weight",
        "AGENT_TOKEN_BUDGET",
    ),
    (
        "squirrelscan:agent-experience/answer-blocks",
        "AGENT_ANSWER_BLOCK_WEAK",
    ),
    (
        "squirrelscan:agent-experience/answer-blocks",
        "AGENT_TABLE_SOURCE_MISSING",
    ),
    (
        "squirrelscan:agent-experience/markdown-response",
        "GEO_MARKDOWN_UNAVAILABLE",
    ),
    (
        "squirrelscan:agent-experience/markdown-response",
        "GEO_MARKDOWN_NEGOTIATION_ERROR",
    ),
    (
        "squirrelscan:agent-experience/ai-crawlers",
        "AI_CRAWLER_BLOCKED",
    ),
    (
        "squirrelscan:agent-experience/ai-crawlers",
        "AGENT_AI_CRAWLER_CLASS_BLOCKED",
    ),
    (
        "squirrelscan:agent-experience/llms-txt",
        "GEO_LLMS_TXT_HTML_FALLBACK",
    ),
    (
        "squirrelscan:agent-experience/llms-txt",
        "GEO_LLMS_TXT_FORMAT",
    ),
    ("squirrelscan:agent-experience/agents-md", "GEO_AGENTS_MD"),
    (
        "squirrelscan:agent-experience/content-signals",
        "AGENT_CONTENT_SIGNAL_INVALID",
    ),
    (
        "squirrelscan:agent-experience/content-signals",
        "AGENT_CONTENT_SIGNAL_CONFLICT",
    ),
    (
        "squirrelscan:agent-experience/noai-signals",
        "GEO_NOAI_DECLARED",
    ),
    (
        "squirrelscan:agent-experience/webmcp",
        "AGENT_WEBMCP_INVALID",
    ),
    (
        "squirrelscan:agent-experience/commerce-readiness",
        "AGENT_COMMERCE_OFFER_INCOMPLETE",
    ),
    ("seomator:geo-well-known", "AGENT_WELL_KNOWN_INVALID"),
    (
        "squirrelscan:agent-experience/well-known-agent",
        "AGENT_WELL_KNOWN_INVALID",
    ),
    (
        "squirrelscan:agent-experience/api-discovery",
        "AGENT_API_DESCRIPTOR_INVALID",
    ),
    (
        "squirrelscan:agent-experience/api-discovery",
        "AGENT_API_UNDESCRIBED",
    ),
    ("seomator:geo-rsl-license", "AGENT_RSL_LICENCE_INVALID"),
    (
        "squirrelscan:agent-experience/rsl-license",
        "AGENT_RSL_LICENCE_INVALID",
    ),
    ("seomator:geo-pay-per-crawl", "AGENT_PAY_PER_CRAWL"),
    (
        "squirrelscan:agent-experience/pay-per-crawl",
        "AGENT_PAY_PER_CRAWL",
    ),
    (
        "squirrelscan:agent-experience/agent-blocking",
        "AGENT_UA_BLOCKED",
    ),
    (
        "squirrelscan:agent-experience/content-without-js",
        "JS_CONTENT_ONLY_RENDERED",
    ),
    (
        "squirrelscan:agent-experience/archive-indexing",
        "AGENT_ARCHIVE_NOT_INDEXED",
    ),
    (
        "squirrelscan:ai/llm-parsability",
        "GEO_SEMANTIC_HTML_MISSING",
    ),
    ("squirrelscan:ai/llm-parsability", "GEO_CONTENT_STRUCTURE"),
    ("squirrelscan:ai/llm-parsability", "AGENT_TEXT_RATIO_LOW"),
    ("squirrelscan:ai/llm-parsability", "AGENT_ANSWER_BLOCK_WEAK"),
    (
        "squirrelscan:ai/llm-parsability",
        "GEO_PARSABILITY_STRUCTURE",
    ),
    ("squirrelscan:ai/page-type-match", "GEO_PAGE_TYPE_MISMATCH"),
    (
        "squirrelscan:eeat/authority-signals",
        "EEAT_AUTHORITY_SIGNALS_MISSING",
    ),
    (
        "squirrelscan:eeat/authority-signals",
        "EEAT_CITATIONS_MISSING",
    ),
    // Ansvisor bands and the seosmith nosnippet check (see the module docs of each rule). The
    // answer-crawler reading of the same directives is the AEO snippet signal (Orca item 898).
    ("ansvisor:author-byline", "EEAT_BYLINE_MISSING"),
    ("seosmith:nosnippet", "AEO_SNIPPET_RESTRICTED"),
    ("ansvisor:citation-density", "GEO_CITATION_DENSITY"),
    ("ansvisor:contact-info", "GEO_CONTACT_INFO_MISSING"),
    ("ansvisor:first-person", "GEO_FIRST_PERSON_LOW"),
    ("ansvisor:freshness", "GEO_FRESHNESS_AGE"),
    ("ansvisor:llms-txt-presence", "GEO_LLMS_TXT_PRESENCE"),
    ("ansvisor:outbound-authority-links", "GEO_AUTHORITY_LINKS"),
    ("ansvisor:privacy-terms", "GEO_PRIVACY_TERMS_LINKS"),
    ("ansvisor:quotations", "GEO_QUOTATIONS_MISSING"),
    ("ansvisor:statistic-density", "GEO_STATISTIC_DENSITY"),
];

/// Page-level geo checks: local-business geo meta, semantic structure, schema drift, opt-out tags,
/// text weight, answer blocks, tables, WebMCP declarations and commerce offers.
pub fn page_checks(inputs: &SiteInputs, page: &CrawledPage, _is_start: bool) -> Vec<Finding> {
    if !is_ok(page) {
        return Vec::new();
    }
    let facts = PageFacts::new(page);
    let mut out = Vec::new();
    local::page(&facts, &mut out);
    agent::page(inputs, &facts, &mut out);
    structure::page(&facts, &mut out);
    ansvisor::page(&facts, &mut out);
    trust::page(&facts, &mut out);
    out
}

/// Site-wide geo checks over the OK pages: trust pages, NAP, robots policy for agents, llms.txt,
/// AGENTS.md and Markdown.
pub fn site_checks(inputs: &SiteInputs) -> Vec<Finding> {
    let facts: Vec<PageFacts> = inputs
        .pages
        .iter()
        .filter(|p| is_ok(p))
        .map(PageFacts::new)
        .collect();
    if facts.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    eeat::site(inputs, &facts, &mut out);
    ansvisor::site(inputs, &mut out);
    local::site(inputs, &facts, &mut out);
    agent::site(inputs, &facts, &mut out);
    discovery::site(inputs, &mut out);
    structure::site(&facts, &mut out);
    out
}

#[cfg(test)]
mod defect_tests;

#[cfg(test)]
pub(crate) mod testutil {
    use super::{page_checks, site_checks};
    use crate::seo_audit::{CrawledPage, SiteInputs};

    /// A 200 page whose analysis is read from `html`.
    pub fn page(url: &str, html: &str) -> CrawledPage {
        CrawledPage {
            final_url: None,
            url: url.to_string(),
            status: 200,
            analysis: crate::seo::analyze(url, url, "", html),
            html: html.to_string(),
            headers: Vec::new(),
            fetch_ms: 0,
            ..Default::default()
        }
    }

    /// A crawl of `pages`, the first being the start page, with an allow-all robots.txt.
    pub fn site(pages: Vec<CrawledPage>) -> SiteInputs {
        SiteInputs {
            start_url: pages.first().map(|p| p.url.clone()).unwrap_or_default(),
            pages,
            robots_txt: Some("User-agent: *\nAllow: /\n".to_string()),
            ..Default::default()
        }
    }

    /// The codes of every geo finding, site-level and page-level, over the inputs.
    pub fn codes(inputs: &SiteInputs) -> Vec<&'static str> {
        let mut out: Vec<&'static str> = site_checks(inputs).iter().map(|f| f.code).collect();
        for p in &inputs.pages {
            out.extend(page_checks(inputs, p, false).iter().map(|f| f.code));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::{
        testutil::{codes, page, site},
        COVERAGE,
    };
    use crate::seo_rules::CORE_CODES;

    #[test]
    fn coverage_codes_use_the_family_prefixes() {
        for (id, code) in COVERAGE {
            assert!(
                ["EEAT_", "GEO_", "LOCAL_", "AGENT_", "AEO_", "AI_CRAWLER_"]
                    .iter()
                    .any(|p| code.starts_with(p))
                    || CORE_CODES.contains(code),
                "{id} maps to {code}"
            );
            assert!(["seomator:", "squirrelscan:", "ansvisor:", "seosmith:"]
                .iter()
                .any(|p| id.starts_with(p)));
        }
    }

    #[test]
    fn a_plain_page_on_a_plain_site_is_quiet_on_scored_rules() {
        let inputs = site(vec![page(
            "https://x.test/",
            "<html><head><title>Home</title></head><body><main><h2>Hello</h2><p>Short page.</p></main></body></html>",
        )]);
        let c = codes(&inputs);
        assert!(!c.contains(&"GEO_SEMANTIC_HTML_MISSING"));
        assert!(!c.contains(&"EEAT_YMYL_DETECTED"));
        assert!(!c.contains(&"LOCAL_NAP_PHONE_MISMATCH"));
    }
}
