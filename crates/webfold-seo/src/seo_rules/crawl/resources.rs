//! Subresources of the crawled pages (images, scripts, stylesheets, fonts and so on), judged from
//! the link scan: redirects on resources, broken resources, redirect loops, and the Content-Type a
//! resource is served with. Each asset gets at most one redirect or error finding, the worst one
//! that applies, so a single broken redirect is not also reported as a plain redirect.

use std::collections::HashMap;

use crate::crawl_plan::normalize;
use crate::seo::SignalSeverity;
use crate::seo_audit::{Finding, SiteInputs};
use crate::seo_probe::linkscan::{AssetFact, RedirectChain};

use super::{path_only, push};

/// Extensions and the Content-Type fragment a resource with that extension must carry.
const MEDIA_TYPES: [(&str, &str); 7] = [
    ("css", "text/css"),
    ("js", "javascript"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("png", "image/png"),
    ("webp", "image/webp"),
    ("svg", "image/svg+xml"),
];

pub(super) fn site_checks(inputs: &SiteInputs) -> Vec<Finding> {
    let facts = &inputs.probes.linkscan;
    let mut out = Vec::new();
    let chains: HashMap<String, &RedirectChain> = facts
        .chains
        .iter()
        .filter_map(|c| normalize(&c.start).map(|k| (k, c)))
        .collect();
    for asset in &facts.assets {
        let key = normalize(&asset.url).unwrap_or_else(|| asset.url.clone());
        let looped = chains.get(&key).is_some_and(|c| c.loop_detected);
        if let Some((code, severity, penalized, message)) =
            verdict(asset, looped, facts.budget_exhausted)
        {
            push(
                &mut out,
                code,
                severity,
                penalized,
                Some(&asset.url),
                message,
            );
        }
        media_type(asset, &mut out);
    }
    out
}

/// The single redirect or error finding for one asset, worst first. `None` when the asset is fine
/// or when its status is unknown because the request budget ran out.
fn verdict(
    asset: &AssetFact,
    looped: bool,
    budget_spent: bool,
) -> Option<(&'static str, SignalSeverity, bool, String)> {
    let status = asset.status;
    if status == 0 && budget_spent {
        return None;
    }
    let kind = asset.kind;
    let url = asset.url.as_str();
    if looped {
        return Some((
            "REDIRECT_RESOURCE_LOOP",
            SignalSeverity::Fail,
            true,
            format!("{kind} {url} is caught in a redirect loop and never loads"),
        ));
    }
    let redirected = asset.hops > 0 || (300..400).contains(&status);
    let failed = status == 0 || status >= 400;
    let answer = if status == 0 {
        "could not be reached".to_string()
    } else {
        format!("answers HTTP {status}")
    };
    if redirected && failed {
        return Some((
            "REDIRECT_RESOURCE_BROKEN",
            SignalSeverity::Warn,
            true,
            format!(
                "{kind} {url} redirects {} time(s) to {}, which {answer}",
                asset.hops, asset.final_url
            ),
        ));
    }
    if failed {
        return Some((
            "CRAWL_RESOURCE_HTTP_ERROR",
            SignalSeverity::Warn,
            true,
            format!("{kind} {url} {answer}"),
        ));
    }
    if asset.hops >= 2 {
        return Some((
            "REDIRECT_RESOURCE_CHAIN",
            SignalSeverity::Warn,
            false,
            format!(
                "{kind} {url} goes through {} redirects before reaching {}",
                asset.hops, asset.final_url
            ),
        ));
    }
    if redirected {
        return Some((
            "REDIRECT_RESOURCE",
            SignalSeverity::Warn,
            false,
            format!(
                "{kind} {url} redirects to {}; reference the final address",
                asset.final_url
            ),
        ));
    }
    None
}

/// A successful resource whose Content-Type does not match its extension.
fn media_type(asset: &AssetFact, out: &mut Vec<Finding>) {
    if !(200..300).contains(&asset.status) {
        return;
    }
    let path = path_only(&asset.url);
    let file = path.rsplit('/').next().unwrap_or("");
    let Some((_, ext)) = file.rsplit_once('.') else {
        return;
    };
    let ext = ext.to_ascii_lowercase();
    let Some((_, expected)) = MEDIA_TYPES.iter().find(|(e, _)| *e == ext) else {
        return;
    };
    let served = asset
        .content_type
        .as_deref()
        .map(|ct| {
            ct.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        })
        .unwrap_or_default();
    if served.contains(expected) {
        return;
    }
    let served = if served.is_empty() {
        "no Content-Type".to_string()
    } else {
        served
    };
    push(
        out,
        "TECH_RESOURCE_MEDIA_TYPE",
        SignalSeverity::Warn,
        false,
        Some(&asset.url),
        format!(
            "{} is served as {served} but its extension .{ext} expects {expected}",
            asset.url
        ),
    );
}
