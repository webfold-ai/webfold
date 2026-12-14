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
    Group {
        id: "metrics",
        title: "Core metrics",
    },
    Group {
        id: "insights",
        title: "Insights",
    },
    Group {
        id: "diagnostics",
        title: "Diagnostics",
    },
    Group {
        id: "a11y-best-practices",
        title: "Accessibility best practices",
    },
    Group {
        id: "a11y-color-contrast",
        title: "Color contrast",
    },
    Group {
        id: "a11y-names-labels",
        title: "Names and labels",
    },
    Group {
        id: "a11y-navigation",
        title: "Navigation",
    },
    Group {
        id: "a11y-aria",
        title: "ARIA",
    },
    Group {
        id: "a11y-language",
        title: "Language",
    },
    Group {
        id: "a11y-audio-video",
        title: "Audio and video",
    },
    Group {
        id: "a11y-tables-lists",
        title: "Tables and lists",
    },
    Group {
        id: "seo-mobile",
        title: "Mobile friendliness",
    },
    Group {
        id: "seo-content",
        title: "Content",
    },
    Group {
        id: "seo-crawl",
        title: "Crawling and indexing",
    },
    Group {
        id: "best-practices-trust-safety",
        title: "Trust and safety",
    },
    Group {
        id: "best-practices-ux",
        title: "User experience",
    },
    Group {
        id: "best-practices-browser-compat",
        title: "Browser compatibility",
    },
    Group {
        id: "best-practices-general",
        title: "General",
    },
    Group {
        id: "webmcp",
        title: "WebMCP",
    },
    Group {
        id: "agent-accessibility",
        title: "Agent accessibility",
    },
    Group {
        id: "agent-discoverability",
        title: "Agent discoverability",
    },
    Group {
        id: "hidden",
        title: "",
    },
];

/// The display groups, including `hidden`.
pub fn groups() -> &'static [Group] {
    GROUPS
}

const PERFORMANCE_REFS: &[AuditRef] = &[
    aref("first-contentful-paint", 10.0, Some("metrics"), Some("FCP")),
    aref(
        "largest-contentful-paint",
        25.0,
        Some("metrics"),
        Some("LCP"),
    ),
    aref("total-blocking-time", 30.0, Some("metrics"), Some("TBT")),
    aref(
        "cumulative-layout-shift",
        25.0,
        Some("metrics"),
        Some("CLS"),
    ),
    aref("speed-index", 10.0, Some("metrics"), Some("SI")),
    aref(
        "interaction-to-next-paint",
        0.0,
        Some("metrics"),
        Some("INP"),
    ),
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
    aref(
        "network-dependency-tree-insight",
        0.0,
        Some("insights"),
        None,
    ),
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
    aref(
        "form-field-multiple-labels",
        3.0,
        Some("a11y-names-labels"),
        None,
    ),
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
    aref(
        "presentation-role-conflict",
        1.0,
        Some("a11y-best-practices"),
        None,
    ),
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
    aref(
        "table-duplicate-name",
        0.0,
        Some("a11y-best-practices"),
        None,
    ),
    aref("empty-heading", 0.0, Some("a11y-best-practices"), None),
    aref("aria-allowed-role", 0.0, Some("a11y-best-practices"), None),
    aref("image-redundant-alt", 0.0, Some("a11y-names-labels"), None),
    aref(
        "identical-links-same-purpose",
        0.0,
        Some("a11y-best-practices"),
        None,
    ),
    aref("label-content-name-mismatch", 0.0, Some("hidden"), None),
    aref("table-fake-caption", 0.0, Some("hidden"), None),
    aref("td-has-header", 0.0, Some("hidden"), None),
];

const BEST_PRACTICES_REFS: &[AuditRef] = &[
    aref(
        "is-on-https",
        5.0,
        Some("best-practices-trust-safety"),
        None,
    ),
    aref(
        "redirects-http",
        1.0,
        Some("best-practices-trust-safety"),
        None,
    ),
    aref(
        "geolocation-on-start",
        1.0,
        Some("best-practices-trust-safety"),
        None,
    ),
    aref(
        "notification-on-start",
        1.0,
        Some("best-practices-trust-safety"),
        None,
    ),
    aref("csp-xss", 0.0, Some("best-practices-trust-safety"), None),
    aref("has-hsts", 0.0, Some("best-practices-trust-safety"), None),
    aref(
        "origin-isolation",
        0.0,
        Some("best-practices-trust-safety"),
        None,
    ),
    aref(
        "clickjacking-mitigation",
        0.0,
        Some("best-practices-trust-safety"),
        None,
    ),
    aref(
        "trusted-types-xss",
        0.0,
        Some("best-practices-trust-safety"),
        None,
    ),
    aref(
        "paste-preventing-inputs",
        3.0,
        Some("best-practices-ux"),
        None,
    ),
    aref("image-aspect-ratio", 1.0, Some("best-practices-ux"), None),
    aref(
        "image-size-responsive",
        1.0,
        Some("best-practices-ux"),
        None,
    ),
    aref("doctype", 1.0, Some("best-practices-browser-compat"), None),
    aref("charset", 1.0, Some("best-practices-browser-compat"), None),
    aref("baseline", 0.0, Some("best-practices-browser-compat"), None),
    aref("js-libraries", 0.0, Some("best-practices-general"), None),
    aref("deprecations", 5.0, Some("best-practices-general"), None),
    aref(
        "third-party-cookies",
        5.0,
        Some("best-practices-general"),
        None,
    ),
    aref(
        "errors-in-console",
        1.0,
        Some("best-practices-general"),
        None,
    ),
    aref(
        "valid-source-maps",
        0.0,
        Some("best-practices-general"),
        None,
    ),
    aref(
        "inspector-issues",
        1.0,
        Some("best-practices-general"),
        None,
    ),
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
    aref(
        "agent-accessibility-tree",
        1.0,
        Some("agent-accessibility"),
        None,
    ),
    aref("webmcp-form-coverage", 1.0, Some("webmcp"), None),
    aref("webmcp-registered-tools", 1.0, Some("webmcp"), None),
    aref("webmcp-schema-validity", 1.0, Some("webmcp"), None),
    aref("cumulative-layout-shift", 1.0, None, Some("CLS")),
    aref("llms-txt", 1.0, Some("agent-discoverability"), None),
    aref("ard-schema", 1.0, Some("agent-discoverability"), None),
];

const CATEGORIES: &[Category] = &[
    Category {
        id: "performance",
        title: "Performance",
        audit_refs: PERFORMANCE_REFS,
    },
    Category {
        id: "accessibility",
        title: "Accessibility",
        audit_refs: ACCESSIBILITY_REFS,
    },
    Category {
        id: "best-practices",
        title: "Best Practices",
        audit_refs: BEST_PRACTICES_REFS,
    },
    Category {
        id: "seo",
        title: "SEO",
        audit_refs: SEO_REFS,
    },
    Category {
        id: "agentic-browsing",
        title: "Agentic Browsing",
        audit_refs: AGENTIC_BROWSING_REFS,
    },
];

/// The default config's categories, in report order.
pub fn categories() -> &'static [Category] {
    CATEGORIES
}

/// The DevTools adjustment applied to Lantern's request latency (`Constants.js`).
pub const DEVTOOLS_RTT_ADJUSTMENT_FACTOR: f64 = 3.75;
/// The DevTools adjustment applied to Lantern's download and upload throughput.
pub const DEVTOOLS_THROUGHPUT_ADJUSTMENT_FACTOR: f64 = 0.9;

/// Network and CPU conditions of one throttling profile, in Lighthouse's units (ms, Kbps).
/// A zero `request_latency_ms`, `download_throughput_kbps` or `upload_throughput_kbps` means
/// unset, as in the source.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThrottlingSettings {
    pub rtt_ms: f64,
    pub throughput_kbps: f64,
    pub request_latency_ms: f64,
    pub download_throughput_kbps: f64,
    pub upload_throughput_kbps: f64,
    pub cpu_slowdown_multiplier: f64,
}

/// `mobileSlow4G`: the mobile profile, a Fast 3G-like link with a 4x CPU slowdown.
pub const MOBILE_SLOW_4G: ThrottlingSettings = ThrottlingSettings {
    rtt_ms: 150.0,
    throughput_kbps: 1.6 * 1024.0,
    request_latency_ms: 150.0 * DEVTOOLS_RTT_ADJUSTMENT_FACTOR,
    download_throughput_kbps: 1.6 * 1024.0 * DEVTOOLS_THROUGHPUT_ADJUSTMENT_FACTOR,
    upload_throughput_kbps: 750.0 * DEVTOOLS_THROUGHPUT_ADJUSTMENT_FACTOR,
    cpu_slowdown_multiplier: 4.0,
};

/// `desktopDense4G`: the desktop profile, a broadband link with no CPU slowdown.
pub const DESKTOP_DENSE_4G: ThrottlingSettings = ThrottlingSettings {
    rtt_ms: 40.0,
    throughput_kbps: 10.0 * 1024.0,
    request_latency_ms: 0.0,
    download_throughput_kbps: 0.0,
    upload_throughput_kbps: 0.0,
    cpu_slowdown_multiplier: 1.0,
};

/// The throttling profile for a form factor (`mobile` uses `mobileSlow4G`, `desktop` uses
/// `desktopDense4G`).
pub fn throttling(form_factor: FormFactor) -> ThrottlingSettings {
    match form_factor {
        FormFactor::Mobile => MOBILE_SLOW_4G,
        FormFactor::Desktop => DESKTOP_DENSE_4G,
    }
}

/// The screen emulation for a form factor (`screenEmulationMetrics`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenEmulation {
    pub mobile: bool,
    pub width: u32,
    pub height: u32,
    pub device_scale_factor: f64,
    pub disabled: bool,
}

/// The emulated mobile screen (a Moto G Power sized viewport).
pub const MOBILE_EMULATION: ScreenEmulation = ScreenEmulation {
    mobile: true,
    width: 412,
    height: 823,
    device_scale_factor: 1.75,
    disabled: false,
};

/// The emulated desktop screen.
pub const DESKTOP_EMULATION: ScreenEmulation = ScreenEmulation {
    mobile: false,
    width: 1350,
    height: 940,
    device_scale_factor: 1.0,
    disabled: false,
};

/// The screen emulation for a form factor.
pub fn screen_emulation(form_factor: FormFactor) -> ScreenEmulation {
    match form_factor {
        FormFactor::Mobile => MOBILE_EMULATION,
        FormFactor::Desktop => DESKTOP_EMULATION,
    }
}

/// The user agent sent for a form factor.
pub fn user_agent(form_factor: FormFactor) -> &'static str {
    match form_factor {
        FormFactor::Mobile => "Mozilla/5.0 (Linux; Android 11; moto g power (2022)) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/136.0.0.0 Mobile Safari/537.36",
        FormFactor::Desktop => "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/136.0.0.0 Safari/537.36",
    }
}

/// Run timing defaults (`defaultSettings` in `core/config/constants.js`), in milliseconds.
pub const MAX_WAIT_FOR_FCP_MS: u64 = 30_000;
pub const MAX_WAIT_FOR_LOAD_MS: u64 = 45_000;
pub const PAUSE_AFTER_FCP_MS: u64 = 1_000;
pub const PAUSE_AFTER_LOAD_MS: u64 = 1_000;
pub const NETWORK_QUIET_THRESHOLD_MS: u64 = 1_000;
pub const CPU_QUIET_THRESHOLD_MS: u64 = 1_000;

/// The `p10` and `median` control points of a numeric audit for a form factor (`(p10, median)`);
/// `None` for an audit that is not scored on a curve. Values are Lighthouse's `defaultOptions`.
///
/// Not included: the byte-efficiency wasted-time curve (`WASTED_MS_P10`, `WASTED_MS_MEDIAN`),
/// which Lighthouse 13.6.0 defines but never calls, and `dom-size`, which has no curve.
pub fn score_curve(audit_id: &str, form_factor: FormFactor) -> Option<(f64, f64)> {
    // (mobile, desktop) control points.
    let (mobile, desktop) = match audit_id {
        "first-contentful-paint" => ((1800.0, 3000.0), (934.0, 1600.0)),
        "largest-contentful-paint" => ((2500.0, 4000.0), (1200.0, 2400.0)),
        "interactive" => ((3785.0, 7300.0), (2468.0, 4500.0)),
        "speed-index" => ((3387.0, 5800.0), (1311.0, 2300.0)),
        "total-blocking-time" => ((200.0, 600.0), (150.0, 350.0)),
        "cumulative-layout-shift" => ((0.1, 0.25), (0.1, 0.25)),
        "max-potential-fid" => ((130.0, 250.0), (130.0, 250.0)),
        "interaction-to-next-paint" => ((200.0, 500.0), (200.0, 500.0)),
        "total-byte-weight" => (
            (2667.0 * 1024.0, 4000.0 * 1024.0),
            (2667.0 * 1024.0, 4000.0 * 1024.0),
        ),
        "bootup-time" => ((1282.0, 3500.0), (1282.0, 3500.0)),
        "mainthread-work-breakdown" => ((2017.0, 4000.0), (2017.0, 4000.0)),
        "predictive-perf" => ((3651.0, 10000.0), (3651.0, 10000.0)),
        _ => return None,
    };
    Some(match form_factor {
        FormFactor::Mobile => mobile,
        FormFactor::Desktop => desktop,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audit_refs(id: &str) -> &'static [AuditRef] {
        categories()
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.audit_refs)
            .unwrap_or(&[])
    }

    #[test]
    fn five_categories_in_report_order() {
        let ids: Vec<&str> = categories().iter().map(|c| c.id).collect();
        assert_eq!(
            ids,
            [
                "performance",
                "accessibility",
                "best-practices",
                "seo",
                "agentic-browsing"
            ]
        );
    }

    #[test]
    fn ref_counts_match_the_engine_doc() {
        // webfold-marketing docs/competitors/seo-incumbents/lighthouse-engine.md and default-config.js agree on these counts.
        assert_eq!(audit_refs("performance").len(), 50);
        assert_eq!(audit_refs("accessibility").len(), 76);
        assert_eq!(audit_refs("best-practices").len(), 21);
        assert_eq!(audit_refs("seo").len(), 11);
        assert_eq!(audit_refs("agentic-browsing").len(), 7);
    }

    #[test]
    fn performance_weights_sum_to_100_and_metrics_carry_acronyms() {
        let refs = audit_refs("performance");
        let total: f64 = refs.iter().map(|r| r.weight).sum();
        assert_eq!(total, 100.0);
        let acronyms: Vec<&str> = refs.iter().filter_map(|r| r.acronym).collect();
        assert_eq!(acronyms, ["FCP", "LCP", "TBT", "CLS", "SI", "INP", "TTI"]);
    }

    #[test]
    fn duplicated_ids_keep_their_per_category_weight() {
        let weight = |cat: &str, id: &str| {
            audit_refs(cat)
                .iter()
                .find(|r| r.id == id)
                .map(|r| r.weight)
        };
        assert_eq!(weight("performance", "cumulative-layout-shift"), Some(25.0));
        assert_eq!(
            weight("agentic-browsing", "cumulative-layout-shift"),
            Some(1.0)
        );
        assert_eq!(weight("accessibility", "document-title"), Some(7.0));
        assert_eq!(weight("seo", "document-title"), Some(1.0));
        assert_eq!(weight("accessibility", "image-alt"), Some(10.0));
        assert_eq!(weight("seo", "image-alt"), Some(1.0));
        let crawl = weight("seo", "is-crawlable").unwrap_or(0.0);
        assert!((crawl - 93.0 / 23.0).abs() < 1e-12);
    }

    #[test]
    fn every_group_named_by_a_ref_is_in_the_table() {
        for cat in categories() {
            for r in cat.audit_refs {
                if let Some(g) = r.group {
                    assert!(
                        groups().iter().any(|grp| grp.id == g),
                        "{} names unknown group {g}",
                        r.id
                    );
                }
            }
        }
        assert!(groups()
            .iter()
            .any(|g| g.id == "hidden" && g.title.is_empty()));
    }

    #[test]
    fn throttling_matches_lighthouse_constants() {
        let m = throttling(FormFactor::Mobile);
        assert_eq!(m.rtt_ms, 150.0);
        assert_eq!(m.request_latency_ms, 562.5);
        assert_eq!(m.cpu_slowdown_multiplier, 4.0);
        assert!((m.download_throughput_kbps - 1474.56).abs() < 1e-9);
        assert_eq!(m.upload_throughput_kbps, 675.0);
        let d = throttling(FormFactor::Desktop);
        assert_eq!(d.rtt_ms, 40.0);
        assert_eq!(d.throughput_kbps, 10240.0);
        assert_eq!(d.cpu_slowdown_multiplier, 1.0);
        assert_eq!(screen_emulation(FormFactor::Mobile).width, 412);
        assert_eq!(screen_emulation(FormFactor::Desktop).width, 1350);
    }

    #[test]
    fn score_curves_by_form_factor() {
        assert_eq!(
            score_curve("first-contentful-paint", FormFactor::Mobile),
            Some((1800.0, 3000.0))
        );
        assert_eq!(
            score_curve("first-contentful-paint", FormFactor::Desktop),
            Some((934.0, 1600.0))
        );
        assert_eq!(
            score_curve("cumulative-layout-shift", FormFactor::Desktop),
            Some((0.1, 0.25))
        );
        assert_eq!(score_curve("dom-size", FormFactor::Mobile), None);
        assert_eq!(score_curve("color-contrast", FormFactor::Mobile), None);
    }
}
