//! Mobile web rules that read other facts than the page's own markup: a separate mobile URL that
//! does not point back, desktop and mobile parity from the start page's user-agent variants, and
//! the web app manifest the pages link.

use super::{flag, rel_has, Parsed};
use crate::crawl_plan::{normalize, resolve};
use crate::seo_audit::{Finding, SiteInputs};

/// Words the desktop render must have before a shorter mobile render counts as missing content.
const PARITY_MIN_WORDS: usize = 50;
/// A mobile render under this share of the desktop word count lacks content.
const PARITY_WORD_SHARE: f64 = 0.8;
/// Link counts this many or more on the desktop render are compared with mobile.
const PARITY_MIN_LINKS: usize = 10;

/// A `<link rel="alternate" media="...">` names a separate mobile URL when its media query is about
/// the width of the screen. Such a URL is judged only when the crawl fetched it: the link scan
/// does not trace these targets, so an unfetched one is not reported.
pub(super) fn page_checks(inputs: &SiteInputs, p: &Parsed, out: &mut Vec<Finding>) {
    let url = p.page.url.as_str();
    for link in p.named("link") {
        if !rel_has(link, "alternate") {
            continue;
        }
        let Some(media) = link.attr("media") else {
            continue;
        };
        let media = media.to_ascii_lowercase();
        if !media.contains("width") {
            continue;
        }
        let Some(href) = link.attr("href").map(str::trim) else {
            continue;
        };
        let Some(abs) = resolve(url, href) else {
            continue;
        };
        let Some(target_key) = normalize(&abs) else {
            continue;
        };
        let Some(target) = inputs
            .pages
            .iter()
            .find(|q| normalize(&q.url).as_deref() == Some(target_key.as_str()))
        else {
            continue;
        };
        let own = normalize(url);
        if !(200..300).contains(&target.status) {
            let message = format!(
                "Separate mobile URL {target_key} answers HTTP {}",
                target.status
            );
            out.push(flag(
                "mobile",
                "MOBILE_SEPARATE_URL",
                message,
                Some(url),
                true,
            ));
            continue;
        }
        let canonical = target
            .analysis
            .canonical
            .as_deref()
            .and_then(|c| resolve(&target.url, c))
            .and_then(|c| normalize(&c));
        if canonical.is_some() && canonical != own {
            let message = format!(
                "Separate mobile URL {target_key} does not point back: its canonical is {}",
                canonical.unwrap_or_default()
            );
            out.push(flag(
                "mobile",
                "MOBILE_SEPARATE_URL",
                message,
                Some(url),
                true,
            ));
        }
    }
}

/// Parity of the start page as a desktop browser and as mobile Safari received it.
pub(super) fn site_checks(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    parity(inputs, out);
    manifest(inputs, out);
}

fn parity(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    let variants = &inputs.probes.net.ua_variants;
    let usable = |agent: &str| {
        variants
            .iter()
            .find(|v| v.agent == agent && v.status == 200 && v.error.is_none())
    };
    let (Some(desktop), Some(mobile)) = (usable("Desktop Chrome"), usable("Mobile Safari")) else {
        return;
    };
    let url = inputs.start_url.as_str();
    if desktop.title.trim() != mobile.title.trim() {
        let message = format!(
            "Mobile title \"{}\" differs from desktop title \"{}\"",
            mobile.title.trim(),
            desktop.title.trim()
        );
        out.push(flag(
            "mobile",
            "MOBILE_PARITY_TITLE",
            message,
            Some(url),
            true,
        ));
    }
    let (dc, mc) = (desktop.canonical.as_deref(), mobile.canonical.as_deref());
    if dc != mc {
        let message = format!(
            "Mobile canonical {} differs from desktop canonical {}",
            mc.unwrap_or("(none)"),
            dc.unwrap_or("(none)")
        );
        out.push(flag(
            "mobile",
            "MOBILE_PARITY_CANONICAL",
            message,
            Some(url),
            true,
        ));
    }
    // The same set of JSON-LD types on both renders (order is not a difference).
    let sorted = |types: &[String]| {
        let mut v = types.to_vec();
        v.sort();
        v
    };
    if sorted(&desktop.jsonld_types) != sorted(&mobile.jsonld_types) {
        let message = format!(
            "Mobile structured data types [{}] differ from desktop [{}]",
            mobile.jsonld_types.join(", "),
            desktop.jsonld_types.join(", ")
        );
        out.push(flag(
            "mobile",
            "MOBILE_PARITY_STRUCTURED_DATA",
            message,
            Some(url),
            true,
        ));
    }
    if desktop.word_count >= PARITY_MIN_WORDS
        && (mobile.word_count as f64) < PARITY_WORD_SHARE * desktop.word_count as f64
    {
        let message = format!(
            "Mobile render has {} words against {} on desktop",
            mobile.word_count, desktop.word_count
        );
        out.push(flag(
            "mobile",
            "MOBILE_PARITY_CONTENT",
            message,
            Some(url),
            true,
        ));
    }
    let (dl, ml) = (desktop.link_count, mobile.link_count);
    if dl >= PARITY_MIN_LINKS && ml.abs_diff(dl) * 5 > dl {
        let message = format!("Mobile render has {ml} links against {dl} on desktop");
        out.push(flag(
            "mobile",
            "MOBILE_PARITY_LINKS",
            message,
            Some(url),
            false,
        ));
    }
}

/// The web app manifest: broken when it does not answer or carries no readable fields, incomplete
/// when the name, start URL, display mode or icons are missing. Icon sizes and the served content
/// type are not collected, so those are not checked.
fn manifest(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    let Some(m) = inputs.probes.net.manifest.as_ref() else {
        return;
    };
    let url = inputs.start_url.as_str();
    if m.status == 0 || m.status >= 400 {
        let message = format!("Web app manifest {} answers HTTP {}", m.url, m.status);
        out.push(flag(
            "mobile",
            "MOBILE_MANIFEST_BROKEN",
            message,
            Some(url),
            false,
        ));
        return;
    }
    let readable = m.name.is_some()
        || m.short_name.is_some()
        || m.start_url.is_some()
        || m.display.is_some()
        || m.icons > 0;
    if !readable {
        let message = format!(
            "Web app manifest {} answers HTTP {} but no manifest fields could be read from it",
            m.url, m.status
        );
        out.push(flag(
            "mobile",
            "MOBILE_MANIFEST_BROKEN",
            message,
            Some(url),
            false,
        ));
        return;
    }
    let mut missing: Vec<&str> = Vec::new();
    if m.name.is_none() && m.short_name.is_none() {
        missing.push("name or short_name");
    }
    if m.start_url.is_none() {
        missing.push("start_url");
    }
    if m.display.is_none() {
        missing.push("display");
    }
    if m.icons == 0 {
        missing.push("icons");
    }
    if !missing.is_empty() {
        let message = format!(
            "Web app manifest {} is missing: {}",
            m.url,
            missing.join(", ")
        );
        out.push(flag(
            "mobile",
            "MOBILE_MANIFEST_INCOMPLETE",
            message,
            Some(url),
            false,
        ));
    }
}
