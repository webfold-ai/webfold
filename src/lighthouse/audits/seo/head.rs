//! Head link audits: `canonical` (one valid canonical URL, and no common mistakes) and `hreflang`
//! (valid language codes and fully qualified URLs on alternate links).
//!
//! `hreflang` checks the primary language subtag against ISO 639-1 only. The source checks against
//! the axe language table, which also lists the three-letter codes; a three-letter code is flagged
//! here until that table is exposed to this module.

use serde_json::{json, Value};
use url::Url;

use crate::lighthouse::artifacts::LinkElement;
use crate::lighthouse::audits::best_practices::common::{
    base, error, list_gap, not_applicable, scored, table,
};
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

/// ISO 639-1 two-letter language codes.
const ISO_639_1: &[&str] = &[
    "aa", "ab", "ae", "af", "ak", "am", "an", "ar", "as", "av", "ay", "az", "ba", "be", "bg", "bh",
    "bi", "bm", "bn", "bo", "br", "bs", "ca", "ce", "ch", "co", "cr", "cs", "cu", "cv", "cy", "da",
    "de", "dv", "dz", "ee", "el", "en", "eo", "es", "et", "eu", "fa", "ff", "fi", "fj", "fo", "fr",
    "fy", "ga", "gd", "gl", "gn", "gu", "gv", "ha", "he", "hi", "ho", "hr", "ht", "hu", "hy", "hz",
    "ia", "id", "ie", "ig", "ii", "ik", "io", "is", "it", "iu", "ja", "jv", "ka", "kg", "ki", "kj",
    "kk", "kl", "km", "kn", "ko", "kr", "ks", "ku", "kv", "kw", "ky", "la", "lb", "lg", "li", "ln",
    "lo", "lt", "lu", "lv", "mg", "mh", "mi", "mk", "ml", "mn", "mr", "ms", "mt", "my", "na", "nb",
    "nd", "ne", "ng", "nl", "nn", "no", "nr", "nv", "ny", "oc", "oj", "om", "or", "os", "pa", "pi",
    "pl", "ps", "pt", "qu", "rm", "rn", "ro", "ru", "rw", "sa", "sc", "sd", "se", "sg", "si", "sk",
    "sl", "sm", "sn", "so", "sq", "sr", "ss", "st", "su", "sv", "sw", "ta", "te", "tg", "th", "ti",
    "tk", "tl", "tn", "to", "tr", "ts", "tt", "tw", "ty", "ug", "uk", "ur", "uz", "ve", "vi", "vo",
    "wa", "wo", "xh", "yi", "yo", "za", "zh", "zu",
];

/// The base URL the source parses a canonical href against, to tell absolute from relative.
const PROBE_BASE: &str = "https://example.com";

pub fn canonical(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "canonical",
        ScoreDisplayMode::Binary,
        "Page has a valid canonical link",
        "The page names one absolute canonical URL, and that URL is a sensible target for this page.",
    );
    let links = &cx.artifacts.link_elements;
    if let Some(reason) = list_gap(cx.artifacts, links, "LinkElements") {
        return error(out, reason);
    }
    let Ok(page) = Url::parse(&cx.artifacts.url.main_document_url) else {
        return error(
            out,
            "not gathered: the main document URL is absent or invalid".to_string(),
        );
    };
    let collected = collect_canonicals(links);
    if let Some(raw) = &collected.invalid {
        out.display_value = Some(format!("Invalid URL ({raw})"));
        return scored(out, 0.0);
    }
    if let Some(raw) = &collected.relative {
        out.display_value = Some(format!("Is not an absolute URL ({raw})"));
        return scored(out, 0.0);
    }
    match collected.unique.len() {
        0 => not_applicable(out),
        1 => {
            let Ok(target) = Url::parse(&collected.unique[0]) else {
                return error(out, "the canonical URL does not parse".to_string());
            };
            if let Some(message) = common_mistake(&collected.hreflang, &target, &page) {
                out.display_value = Some(message);
                return scored(out, 0.0);
            }
            scored(out, 1.0)
        }
        _ => {
            out.display_value = Some(format!(
                "Multiple conflicting URLs ({})",
                collected.unique.join(", ")
            ));
            scored(out, 0.0)
        }
    }
}

/// What the canonical links of the page say.
#[derive(Debug, Default)]
struct Canonicals {
    /// Absolute canonical URLs, each once, in document order.
    unique: Vec<String>,
    /// Alternate `hreflang` URLs.
    hreflang: Vec<String>,
    /// The raw href of a canonical link that cannot be parsed at all.
    invalid: Option<String>,
    /// The raw href of a canonical link that is only valid relative to a base.
    relative: Option<String>,
}

/// Sorts the head's canonical and alternate links, as the source's `collectCanonicalURLs` does.
/// Body links are not canonical references; a canonical link with no href is ignored.
fn collect_canonicals(links: &[LinkElement]) -> Canonicals {
    let mut found = Canonicals::default();
    for link in links {
        if link.source == "body" {
            continue;
        }
        if link.rel == "canonical" {
            let raw = link.href_raw.as_deref().unwrap_or("");
            if raw.is_empty() {
                continue;
            }
            let resolved = link.href.as_deref().unwrap_or("");
            if resolved.is_empty() {
                found.invalid = Some(raw.to_string());
                continue;
            }
            let probe = Url::parse(PROBE_BASE).ok();
            if super::links::parse_against(raw, probe.as_ref()).is_none() {
                found.invalid = Some(raw.to_string());
            } else if Url::parse(raw).is_err() {
                found.relative = Some(raw.to_string());
            } else if !found.unique.iter().any(|u| u == resolved) {
                found.unique.push(resolved.to_string());
            }
        } else if link.rel == "alternate" {
            let href = link.href.as_deref().unwrap_or("");
            if !href.is_empty() && link.hreflang.as_deref().is_some_and(|h| !h.is_empty()) {
                found.hreflang.push(href.to_string());
            }
        }
    }
    found
}

/// The two mistakes the source names for a single valid canonical: pointing across languages to
/// another alternate, and pointing every page at the site root.
fn common_mistake(hreflang: &[String], target: &Url, page: &Url) -> Option<String> {
    let page_href = page.as_str();
    let target_href = target.as_str();
    let in_hreflang = |href: &str| hreflang.iter().any(|h| h == href);
    if in_hreflang(page_href) && in_hreflang(target_href) && page_href != target_href {
        return Some(format!("Points to another hreflang location ({page_href})"));
    }
    if target.origin() == page.origin() && target.path() == "/" && page.path() != "/" {
        return Some("Points to the domain's root URL (the homepage), instead of an equivalent page of content".to_string());
    }
    None
}

pub fn hreflang(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "hreflang",
        ScoreDisplayMode::Binary,
        "Page has a valid hreflang",
        "Each alternate language link uses a valid language code and a fully qualified URL.",
    );
    let links = &cx.artifacts.link_elements;
    if let Some(reason) = list_gap(cx.artifacts, links, "LinkElements") {
        return error(out, reason);
    }
    let mut items: Vec<Value> = Vec::new();
    for link in links {
        let Some(lang) = link.hreflang.as_deref().filter(|h| !h.is_empty()) else {
            continue;
        };
        if link.rel != "alternate" || link.source == "body" {
            continue;
        }
        let raw_href = link.href_raw.as_deref().unwrap_or("");
        let mut reasons = Vec::new();
        if !is_expected_language(lang) {
            reasons.push("Unexpected language code");
        }
        let lowered = raw_href.to_lowercase();
        if !(lowered.starts_with("http:") || lowered.starts_with("https:")) {
            reasons.push("Relative href value");
        }
        let source = match link.source {
            "head" => json!({
                "type": "node",
                "snippet": format!("<link rel=\"alternate\" hreflang=\"{lang}\" href=\"{raw_href}\" />"),
                "selector": link.selector,
            }),
            "headers" => json!(format!(
                "Link: <{raw_href}>; rel=\"alternate\"; hreflang=\"{lang}\""
            )),
            _ => continue,
        };
        if reasons.is_empty() {
            continue;
        }
        let sub: Vec<Value> = reasons.iter().map(|r| json!({"reason": r})).collect();
        items.push(json!({"source": source, "subItems": {"type": "subitems", "items": sub}}));
    }
    let passes = items.is_empty();
    out.details = Some(table(&[("source", "code", "")], items));
    scored(out, if passes { 1.0 } else { 0.0 })
}

/// `x-default`, or a language whose primary subtag is an ISO 639-1 code.
fn is_expected_language(hreflang: &str) -> bool {
    if hreflang.eq_ignore_ascii_case("x-default") {
        return true;
    }
    let primary = hreflang.split('-').next().unwrap_or("").to_lowercase();
    ISO_639_1.contains(&primary.as_str())
}
