//! Categories, audit references with weights and groups, score curves, and the throttling and
//! emulation constants, as in Lighthouse 13.6.0's default config (`core/config/default-config.js`,
//! `core/config/constants.js`, `core/audits/**` `defaultOptions`). This file owns everything here.
//!
//! The audit ids, weights, groups and acronyms are the source's. Titles and descriptions are
//! written here in plain words.

use super::FormFactor;

/// One audit's place in a category.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AuditRef {
    pub id: &'static str,
    pub weight: f64,
    pub group: Option<&'static str>,
    /// The metric acronym for the six performance metrics (`FCP`, `LCP`, ...).
    pub acronym: Option<&'static str>,
}

/// One category of the report.
#[derive(Debug, Clone, Copy)]
pub struct Category {
    /// `performance`, `accessibility`, `best-practices`, `seo` or `agentic-browsing`.
    pub id: &'static str,
    pub title: &'static str,
    pub audit_refs: &'static [AuditRef],
}

/// A display group of audits within a category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Group {
    pub id: &'static str,
    /// Empty for `hidden`, which is never displayed.
    pub title: &'static str,
}

const fn aref(
    id: &'static str,
    weight: f64,
    group: Option<&'static str>,
    acronym: Option<&'static str>,
) -> AuditRef {
    AuditRef {
        id,
        weight,
        group,
        acronym,
    }
}

/// Every group id that an audit reference may name, with its title, in report order.
const GROUPS: &[Group] = &[
    Group { id: "metrics", title: "Core metrics" },
    Group { id: "insights", title: "Insights" },
    Group { id: "diagnostics", title: "Diagnostics" },
    Group { id: "a11y-best-practices", title: "Accessibility best practices" },
    Group { id: "a11y-color-contrast", title: "Color contrast" },
    Group { id: "a11y-names-labels", title: "Names and labels" },
    Group { id: "a11y-navigation", title: "Navigation" },
    Group { id: "a11y-aria", title: "ARIA" },
    Group { id: "a11y-language", title: "Language" },
    Group { id: "a11y-audio-video", title: "Audio and video" },
    Group { id: "a11y-tables-lists", title: "Tables and lists" },
    Group { id: "seo-mobile", title: "Mobile friendliness" },
    Group { id: "seo-content", title: "Content" },
    Group { id: "seo-crawl", title: "Crawling and indexing" },
    Group { id: "best-practices-trust-safety", title: "Trust and safety" },
    Group { id: "best-practices-ux", title: "User experience" },
    Group { id: "best-practices-browser-compat", title: "Browser compatibility" },
    Group { id: "best-practices-general", title: "General" },
    Group { id: "webmcp", title: "WebMCP" },
    Group { id: "agent-accessibility", title: "Agent accessibility" },
    Group { id: "agent-discoverability", title: "Agent discoverability" },
    Group { id: "hidden", title: "" },
];

/// The display groups, including `hidden`.
pub fn groups() -> &'static [Group] {
    GROUPS
}

const PERFORMANCE_REFS: &[AuditRef] = &[
    aref("first-contentful-paint", 10.0, Some("metrics"), Some("FCP")),
    aref("largest-contentful-paint", 25.0, Some("metrics"), Some("LCP")),
    aref("total-blocking-time", 30.0, Some("metrics"), Some("TBT")),
    aref("cumulative-layout-shift", 25.0, Some("metrics"), Some("CLS")),
    aref("speed-index", 10.0, Some("metrics"), Some("SI")),
    aref("interaction-to-next-paint", 0.0, Some("metrics"), Some("INP")),
    aref("cache-insight", 0.0, Some("insights"), None),
    aref("cls-culprits-insight", 0.0, Some("insights"), None),
    aref("document-latency-insight", 0.0, Some("insights"), None),
    aref("dom-size-insight", 0.0, Some("insights"), None),
    aref("duplicated-javascript-insight", 0.0, Some("insights"), None),
    aref("font-display-insight", 0.0, Some("insights"), None),
    aref("forced-reflow-insight", 0.0, Some("insights"), None),
    aref("image-delivery-insight", 0.0, Some("insights"), None),
    aref("inp-breakdown-insight", 0.0, Some("insights"), None),
    aref("lcp-breakdown-insight", 0.0, Some("insights"), None),
    aref("lcp-discovery-insight", 0.0, Some("insights"), None),
    aref("legacy-javascript-insight", 0.0, Some("insights"), None),
    aref("modern-http-insight", 0.0, Some("insights"), None),
    aref("network-dependency-tree-insight", 0.0, Some("insights"), None),
    aref("render-blocking-insight", 0.0, Some("insights"), None),
    aref("third-parties-insight", 0.0, Some("insights"), None),
    aref("viewport-insight", 0.0, Some("insights"), None),
    aref("interactive", 0.0, Some("hidden"), Some("TTI")),
    aref("max-potential-fid", 0.0, Some("hidden"), None),
    aref("unminified-css", 0.0, Some("diagnostics"), None),
    aref("unminified-javascript", 0.0, Some("diagnostics"), None),
    aref("unused-css-rules", 0.0, Some("diagnostics"), None),
    aref("unused-javascript", 0.0, Some("diagnostics"), None),
    aref("total-byte-weight", 0.0, Some("diagnostics"), None),
    aref("user-timings", 0.0, Some("diagnostics"), None),
    aref("bootup-time", 0.0, Some("diagnostics"), None),
    aref("mainthread-work-breakdown", 0.0, Some("diagnostics"), None),
    aref("long-tasks", 0.0, Some("diagnostics"), None),
    aref("non-composited-animations", 0.0, Some("diagnostics"), None),
    aref("unsized-images", 0.0, Some("diagnostics"), None),
    aref("bf-cache", 0.0, Some("diagnostics"), None),
    aref("network-requests", 0.0, Some("hidden"), None),
    aref("network-rtt", 0.0, Some("hidden"), None),
    aref("network-server-latency", 0.0, Some("hidden"), None),
    aref("main-thread-tasks", 0.0, Some("hidden"), None),
    aref("diagnostics", 0.0, Some("hidden"), None),
    aref("metrics", 0.0, Some("hidden"), None),
    aref("screenshot-thumbnails", 0.0, Some("hidden"), None),
    aref("final-screenshot", 0.0, Some("hidden"), None),
    aref("script-treemap-data", 0.0, Some("hidden"), None),
    aref("resource-summary", 0.0, Some("hidden"), None),
    aref("redirects", 0.0, Some("hidden"), None),
    aref("server-response-time", 0.0, Some("hidden"), None),
    aref("layout-shifts", 0.0, Some("hidden"), None),
];

const ACCESSIBILITY_REFS: &[AuditRef] = &[
    aref("accesskeys", 7.0, Some("a11y-navigation"), None),
    aref("aria-allowed-attr", 10.0, Some("a11y-aria"), None),
    aref("aria-command-name", 7.0, Some("a11y-aria"), None),
    aref("aria-conditional-attr", 7.0, Some("a11y-aria"), None),
    aref("aria-deprecated-role", 1.0, Some("a11y-aria"), None),
    aref("aria-dialog-name", 7.0, Some("a11y-aria"), None),
    aref("aria-hidden-body", 10.0, Some("a11y-aria"), None),
    aref("aria-hidden-focus", 7.0, Some("a11y-aria"), None),
    aref("aria-input-field-name", 7.0, Some("a11y-aria"), None),
    aref("aria-meter-name", 7.0, Some("a11y-aria"), None),
    aref("aria-progressbar-name", 7.0, Some("a11y-aria"), None),
    aref("aria-prohibited-attr", 7.0, Some("a11y-aria"), None),
    aref("aria-required-attr", 10.0, Some("a11y-aria"), None),
    aref("aria-required-children", 10.0, Some("a11y-aria"), None),
    aref("aria-required-parent", 10.0, Some("a11y-aria"), None),
    aref("aria-roles", 10.0, Some("a11y-aria"), None),
    aref("aria-text", 7.0, Some("a11y-aria"), None),
    aref("aria-toggle-field-name", 7.0, Some("a11y-aria"), None),
    aref("aria-tooltip-name", 7.0, Some("a11y-aria"), None),
    aref("aria-treeitem-name", 7.0, Some("a11y-aria"), None),
    aref("aria-valid-attr-value", 10.0, Some("a11y-aria"), None),
    aref("aria-valid-attr", 10.0, Some("a11y-aria"), None),
    aref("button-name", 10.0, Some("a11y-names-labels"), None),
    aref("bypass", 7.0, Some("a11y-navigation"), None),
    aref("color-contrast", 7.0, Some("a11y-color-contrast"), None),
    aref("definition-list", 7.0, Some("a11y-tables-lists"), None),
    aref("dlitem", 7.0, Some("a11y-tables-lists"), None),
    aref("document-title", 7.0, Some("a11y-names-labels"), None),
    aref("duplicate-id-aria", 10.0, Some("a11y-aria"), None),
    aref("form-field-multiple-labels", 3.0, Some("a11y-names-labels"), None),
    aref("frame-title", 7.0, Some("a11y-names-labels"), None),
    aref("heading-order", 3.0, Some("a11y-navigation"), None),
    aref("html-has-lang", 7.0, Some("a11y-language"), None),
    aref("html-lang-valid", 7.0, Some("a11y-language"), None),
    aref("html-xml-lang-mismatch", 3.0, Some("a11y-language"), None),
    aref("image-alt", 10.0, Some("a11y-names-labels"), None),
    aref("input-button-name", 10.0, Some("a11y-names-labels"), None),
    aref("input-image-alt", 10.0, Some("a11y-names-labels"), None),
    aref("label", 10.0, Some("a11y-names-labels"), None),
    aref("link-in-text-block", 7.0, Some("a11y-color-contrast"), None),
    aref("link-name", 7.0, Some("a11y-names-labels"), None),
    aref("list", 7.0, Some("a11y-tables-lists"), None),
    aref("listitem", 7.0, Some("a11y-tables-lists"), None),
    aref("meta-refresh", 10.0, Some("a11y-best-practices"), None),
    aref("meta-viewport", 10.0, Some("a11y-best-practices"), None),
    aref("object-alt", 7.0, Some("a11y-names-labels"), None),
    aref("select-name", 10.0, Some("a11y-names-labels"), None),
    aref("skip-link", 3.0, Some("a11y-names-labels"), None),
    aref("tabindex", 7.0, Some("a11y-navigation"), None),
    aref("target-size", 7.0, Some("a11y-best-practices"), None),
    aref("td-headers-attr", 7.0, Some("a11y-tables-lists"), None),
    aref("th-has-data-cells", 7.0, Some("a11y-tables-lists"), None),
    aref("valid-lang", 7.0, Some("a11y-language"), None),
    aref("video-caption", 10.0, Some("a11y-audio-video"), None),
    aref("landmark-one-main", 3.0, Some("a11y-best-practices"), None),
    aref("autocomplete-valid", 1.0, Some("a11y-best-practices"), None),
    aref("presentation-role-conflict", 1.0, Some("a11y-best-practices"), None),
    aref("svg-img-alt", 1.0, Some("a11y-best-practices"), None),
    aref("focusable-controls", 0.0, None, None),
    aref("interactive-element-affordance", 0.0, None, None),
    aref("logical-tab-order", 0.0, None, None),
    aref("visual-order-follows-dom", 0.0, None, None),
    aref("focus-traps", 0.0, None, None),
    aref("managed-focus", 0.0, None, None),
    aref("use-landmarks", 0.0, None, None),
    aref("offscreen-content-hidden", 0.0, None, None),
    aref("custom-controls-labels", 0.0, None, None),
    aref("custom-controls-roles", 0.0, None, None),
    aref("table-duplicate-name", 0.0, Some("a11y-best-practices"), None),
    aref("empty-heading", 0.0, Some("a11y-best-practices"), None),
    aref("aria-allowed-role", 0.0, Some("a11y-best-practices"), None),
    aref("image-redundant-alt", 0.0, Some("a11y-names-labels"), None),
    aref("identical-links-same-purpose", 0.0, Some("a11y-best-practices"), None),
    aref("label-content-name-mismatch", 0.0, Some("hidden"), None),
    aref("table-fake-caption", 0.0, Some("hidden"), None),
    aref("td-has-header", 0.0, Some("hidden"), None),
];

const BEST_PRACTICES_REFS: &[AuditRef] = &[
    aref("is-on-https", 5.0, Some("best-practices-trust-safety"), None),
    aref("redirects-http", 1.0, Some("best-practices-trust-safety"), None),
    aref("geolocation-on-start", 1.0, Some("best-practices-trust-safety"), None),
    aref("notification-on-start", 1.0, Some("best-practices-trust-safety"), None),
    aref("csp-xss", 0.0, Some("best-practices-trust-safety"), None),
    aref("has-hsts", 0.0, Some("best-practices-trust-safety"), None),
    aref("origin-isolation", 0.0, Some("best-practices-trust-safety"), None),
    aref("clickjacking-mitigation", 0.0, Some("best-practices-trust-safety"), None),
    aref("trusted-types-xss", 0.0, Some("best-practices-trust-safety"), None),
    aref("paste-preventing-inputs", 3.0, Some("best-practices-ux"), None),
    aref("image-aspect-ratio", 1.0, Some("best-practices-ux"), None),
    aref("image-size-responsive", 1.0, Some("best-practices-ux"), None),
    aref("doctype", 1.0, Some("best-practices-browser-compat"), None),
    aref("charset", 1.0, Some("best-practices-browser-compat"), None),
    aref("baseline", 0.0, Some("best-practices-browser-compat"), None),
    aref("js-libraries", 0.0, Some("best-practices-general"), None),
    aref("deprecations", 5.0, Some("best-practices-general"), None),
    aref("third-party-cookies", 5.0, Some("best-practices-general"), None),
    aref("errors-in-console", 1.0, Some("best-practices-general"), None),
    aref("valid-source-maps", 0.0, Some("best-practices-general"), None),
    aref("inspector-issues", 1.0, Some("best-practices-general"), None),
];

const SEO_REFS: &[AuditRef] = &[
    aref("is-crawlable", 93.0 / 23.0, Some("seo-crawl"), None),
    aref("document-title", 1.0, Some("seo-content"), None),
    aref("meta-description", 1.0, Some("seo-content"), None),
    aref("http-status-code", 1.0, Some("seo-crawl"), None),
    aref("link-text", 1.0, Some("seo-content"), None),
    aref("crawlable-anchors", 1.0, Some("seo-crawl"), None),
    aref("robots-txt", 1.0, Some("seo-crawl"), None),
    aref("image-alt", 1.0, Some("seo-content"), None),
    aref("hreflang", 1.0, Some("seo-content"), None),
    aref("canonical", 1.0, Some("seo-content"), None),
    aref("structured-data", 0.0, None, None),
];

const AGENTIC_BROWSING_REFS: &[AuditRef] = &[
    aref("agent-accessibility-tree", 1.0, Some("agent-accessibility"), None),
    aref("webmcp-form-coverage", 1.0, Some("webmcp"), None),
    aref("webmcp-registered-tools", 1.0, Some("webmcp"), None),
    aref("webmcp-schema-validity", 1.0, Some("webmcp"), None),
    aref("cumulative-layout-shift", 1.0, None, Some("CLS")),
    aref("llms-txt", 1.0, Some("agent-discoverability"), None),
    aref("ard-schema", 1.0, Some("agent-discoverability"), None),
];

const CATEGORIES: &[Category] = &[
    Category { id: "performance", title: "Performance", audit_refs: PERFORMANCE_REFS },
    Category { id: "accessibility", title: "Accessibility", audit_refs: ACCESSIBILITY_REFS },
    Category { id: "best-practices", title: "Best Practices", audit_refs: BEST_PRACTICES_REFS },
    Category { id: "seo", title: "SEO", audit_refs: SEO_REFS },
    Category { id: "agentic-browsing", title: "Agentic Browsing", audit_refs: AGENTIC_BROWSING_REFS },
];

/// The default config's categories, in report order.
pub fn categories() -> &'static [Category] {
    CATEGORIES
}

