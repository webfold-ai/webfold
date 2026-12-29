//! Projection of existing source-only SEO and markup accessibility analyses.
//! No crawler, browser engine, network probe, remote origins or external assets.
use crate::{html, rules, seo};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct StaticAudit {
    pub profile: String,
    pub seo_signals: Vec<SeoSignal>,
    pub rendered_word_count: usize,
    pub rendered_heading_count: usize,
    pub rendered_internal_links: usize,
    pub rendered_external_links: usize,
    pub detected_json_ld_blocks: usize,
    pub canonical_declared: bool,
    pub robots_meta_declared: bool,
    pub accessibility_markup: Vec<MarkupCheck>,
    pub not_executed: Vec<String>,
}
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SeoSignal {
    pub code: String,
    pub severity: String,
}
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MarkupCheck {
    pub concept: String,
    pub observed_issue_count: usize,
}

pub const AUDIT_PROFILE: &str = "homepage-passive-seo-markup-v1";

// Bounded subset of actual upstream concepts; no layout/CSS/browser evidence.
// A count of zero means no issue was observed by this heuristic, not compliance.
const CHECKS: &[(&str, rules::Concept)] = &[
    ("image_alt", rules::Concept::AxeImageAlt),
    ("button_name", rules::Concept::ButtonName),
    ("link_name", rules::Concept::LinkEmpty),
    ("form_label", rules::Concept::FormLabel),
    ("heading_order", rules::Concept::HeadingOrder),
    ("empty_heading", rules::Concept::EmptyHeading),
    ("main_landmark", rules::Concept::MainLandmark),
    ("table_headers", rules::Concept::TableHeaders),
    ("html_lang", rules::Concept::HtmlLang),
    ("frame_title", rules::Concept::FrameTitle),
    ("duplicate_id", rules::Concept::DuplicateIdAll),
    ("aria_id_reference", rules::Concept::AriaIdRef),
];
const MISSING: &[&str] = &[
    "browser_render",
    "javascript",
    "computed_style",
    "layout_contrast",
    "keyboard_focus_interaction",
    "screen_reader",
    "wcag_conformance",
    "lighthouse",
    "core_web_vitals",
    "robots_txt_sitemap",
    "linked_page_status",
    "search_index_rank",
    "ai_answer_citation_rank",
    "active_security_scan",
];

pub fn analyze(target: &str, markdown: &str, source: &str) -> StaticAudit {
    let a = seo::analyze(target, target, markdown, source);
    let doc = html::parse(source);
    StaticAudit {
        profile: AUDIT_PROFILE.into(),
        seo_signals: a
            .signals
            .into_iter()
            .map(|s| SeoSignal {
                code: s.code.into(),
                severity: match s.severity {
                    seo::SignalSeverity::Pass => "pass",
                    seo::SignalSeverity::Warn => "warn",
                    seo::SignalSeverity::Fail => "fail",
                }
                .into(),
            })
            .collect(),
        rendered_word_count: a.word_count,
        rendered_heading_count: a.headings.len(),
        rendered_internal_links: a.internal_links,
        rendered_external_links: a.external_links,
        detected_json_ld_blocks: a.json_ld.len(),
        canonical_declared: a.canonical.is_some(),
        robots_meta_declared: a.robots.is_some(),
        accessibility_markup: CHECKS
            .iter()
            .map(|(name, c)| MarkupCheck {
                concept: (*name).into(),
                observed_issue_count: c.hits(&doc).len(),
            })
            .collect(),
        not_executed: MISSING.iter().map(|s| (*s).into()).collect(),
    }
}
impl StaticAudit {
    pub fn verify(&self) -> bool {
        self.profile == AUDIT_PROFILE
            && self.seo_signals.len() <= 64
            && self.seo_signals.iter().all(|s| {
                !s.code.is_empty()
                    && s.code.len() <= 64
                    && s.code
                        .bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
                    && matches!(s.severity.as_str(), "pass" | "warn" | "fail")
            })
            && self.accessibility_markup.len() == CHECKS.len()
            && self
                .accessibility_markup
                .iter()
                .zip(CHECKS)
                .all(|(c, (name, _))| {
                    c.concept == *name && c.observed_issue_count <= crate::BODY_CAP
                })
            && self
                .not_executed
                .iter()
                .map(String::as_str)
                .eq(MISSING.iter().copied())
            && [
                self.rendered_word_count,
                self.rendered_heading_count,
                self.rendered_internal_links,
                self.rendered_external_links,
                self.detected_json_ld_blocks,
            ]
            .into_iter()
            .all(|n| n <= crate::BODY_CAP)
    }
}
