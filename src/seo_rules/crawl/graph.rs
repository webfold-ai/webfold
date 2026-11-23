//! Cross-page checks over links between crawled pages: canonicals, hreflang and pagination.
//! Each compares one page with another, so these run once per site rather than per page.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::crawl_plan::{normalize, resolve};
use crate::seo::{attr_in, SignalSeverity};
use crate::seo_audit::{CrawledPage, Finding};
use crate::seo_rules::is_ok;

use super::{canonical_url, is_noindex, push, sample, tags, Index};

/// A URL that is one page of a list: its base URL, its page number when the URL carries one, and
/// whether it is the first page (which holds the same items as the unpaginated URL).
pub(super) struct Pagination {
    pub base: String,
    pub number: Option<u64>,
    pub first: bool,
}

fn is_number(s: &str) -> bool {
    !s.is_empty() && s.len() <= 9 && s.bytes().all(|b| b.is_ascii_digit())
}

/// Parse `/page/N` and `?page=N` (also `pg`, `offset` and `start`). `p` is left out on purpose:
/// it is often a product or record id, so it would mark ordinary pages as paginated.
pub(super) fn pagination(url: &str) -> Option<Pagination> {
    let url = url.split('#').next().unwrap_or(url);
    let (before_query, query) = match url.split_once('?') {
        Some((a, b)) => (a, Some(b)),
        None => (url, None),
    };
    let (path_base, segment) = match before_query.rsplit_once("/page/") {
        Some((base, n)) if is_number(n) => (base, Some(n)),
        _ => (before_query, None),
    };
    let mut paginated = segment.is_some();
    let mut number: Option<u64> = segment.and_then(|n| n.parse().ok());
    let mut first = number.is_some_and(|n| n <= 1);
    let mut kept: Vec<&str> = Vec::new();
    for param in query.unwrap_or("").split('&').filter(|p| !p.is_empty()) {
        let (key, value) = param.split_once('=').unwrap_or((param, ""));
        if !is_number(value) {
            kept.push(param);
            continue;
        }
        let n: u64 = value.parse().unwrap_or(0);
        match key.to_ascii_lowercase().as_str() {
            "page" | "pg" => {
                paginated = true;
                number = Some(n);
                first = n <= 1;
            }
            "offset" | "start" => {
                paginated = true;
                number = None;
                first = n == 0;
            }
            _ => kept.push(param),
        }
    }
    if !paginated {
        return None;
    }
    let mut base = path_base.to_string();
    if !kept.is_empty() {
        base.push('?');
        base.push_str(&kept.join("&"));
    }
    Some(Pagination {
        base: normalize(&base).unwrap_or(base),
        number,
        first,
    })
}

pub(super) fn site_checks(index: &Index) -> Vec<Finding> {
    let ok: Vec<&CrawledPage> = index.pages.iter().filter(|p| is_ok(p)).collect();
    let mut out = Vec::new();
    canonicals(index, &ok, &mut out);
    hreflang(index, &ok, &mut out);
    pagination_sites(index, &ok, &mut out);
    out
}

/// Whether following `step` from `start` returns to `start` within `limit` steps. A repeat that
/// does not return to `start` ends the walk, so a loop elsewhere does not count.
fn walks_back(start: &str, step: &dyn Fn(&str) -> Option<String>, limit: usize) -> bool {
    let mut seen: HashSet<String> = HashSet::new();
    let mut cur = start.to_string();
    for _ in 0..limit {
        let Some(next) = step(&cur) else {
            return false;
        };
        if next == start {
            return true;
        }
        if next == cur || !seen.insert(next.clone()) {
            return false;
        }
        cur = next;
    }
    false
}

/// Canonical targets that are crawled and ok, keyed by the page's own key.
fn canonical_map(ok: &[&CrawledPage]) -> HashMap<String, String> {
    ok.iter()
        .filter_map(|p| {
            let own = normalize(&p.url)?;
            let canon = normalize(&canonical_url(p)?)?;
            Some((own, canon))
        })
        .collect()
}

fn canonicals(index: &Index, ok: &[&CrawledPage], out: &mut Vec<Finding>) {
    let canon = canonical_map(ok);
    let redirected = &index.redirects;
    let step = |key: &str| canon.get(key).cloned();
    let limit = index.pages.len() + 1;
    for page in ok {
        let (Some(own), Some(canon_url)) = (normalize(&page.url), canonical_url(page)) else {
            continue;
        };
        let Some(target) = normalize(&canon_url) else {
            continue;
        };
        if target == own {
            continue;
        }
        if index.blocked(&canon_url) {
            push(
                out,
                "CRAWL_CANONICAL_TO_DISALLOWED",
                SignalSeverity::Warn,
                true,
                Some(&page.url),
                format!("Canonical {canon_url} is blocked by robots.txt"),
            );
        }
        if let Some(next) = canon.get(&target) {
            if *next != target && *next != own {
                push(
                    out,
                    "CRAWL_CANONICAL_CHAIN",
                    SignalSeverity::Warn,
                    true,
                    Some(&page.url),
                    format!("Canonical {canon_url} canonicalizes again, to {next}"),
                );
            }
        }
        if redirected.contains(&target) {
            push(
                out,
                "CRAWL_CANONICAL_REDIRECT",
                SignalSeverity::Warn,
                true,
                Some(&page.url),
                format!("Canonical {canon_url} is reached through a redirect"),
            );
        }
        // The canonical target's own answer: a crawled page, else the link scan's trace of it.
        let status = index
            .by_key
            .get(&target)
            .map(|p| p.status)
            .or_else(|| index.traced_status.get(&target).copied());
        if let Some(status) = status {
            if status == 404 || status == 410 {
                push(
                    out,
                    "CRAWL_CANONICAL_NOT_FOUND",
                    SignalSeverity::Warn,
                    true,
                    Some(&page.url),
                    format!("Canonical {canon_url} answers HTTP {status}"),
                );
            }
            if status == 0 || status >= 400 {
                push(
                    out,
                    "CRAWL_CANONICAL_ERROR",
                    SignalSeverity::Warn,
                    true,
                    Some(&page.url),
                    format!("Canonical {canon_url} answers with an error (HTTP {status})"),
                );
            }
        }
        if walks_back(&own, &step, limit) {
            push(
                out,
                "CRAWL_CANONICAL_LOOP",
                SignalSeverity::Warn,
                true,
                Some(&page.url),
                "Canonical links form a loop that returns to this page".to_string(),
            );
        }
    }
}

struct Alt {
    lang: String,
    href: String,
    key: String,
}

fn alternates(page: &CrawledPage) -> Vec<Alt> {
    page.analysis
        .hreflang
        .iter()
        .filter_map(|(lang, href)| {
            let href = resolve(&page.url, href)?;
            let key = normalize(&href)?;
            Some(Alt {
                lang: lang.trim().to_ascii_lowercase(),
                href,
                key,
            })
        })
        .collect()
}

fn hreflang(index: &Index, ok: &[&CrawledPage], out: &mut Vec<Finding>) {
    // Target key -> the language codes that other pages give it.
    let mut incoming: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for page in ok {
        let alts = alternates(page);
        if alts.is_empty() {
            continue;
        }
        let own = normalize(&page.url);
        if index.blocked(&page.url) {
            push(
                out,
                "CRAWL_HREFLANG_DISALLOWED_TARGET",
                SignalSeverity::Warn,
                true,
                Some(&page.url),
                "Page is blocked by robots.txt but carries hreflang annotations".to_string(),
            );
        }
        for alt in &alts {
            if index.blocked(&alt.href) {
                push(
                    out,
                    "CRAWL_HREFLANG_TO_DISALLOWED",
                    SignalSeverity::Warn,
                    true,
                    Some(&page.url),
                    format!(
                        "hreflang {} points to {}, which robots.txt blocks",
                        alt.lang, alt.href
                    ),
                );
            }
            if own.as_ref() == Some(&alt.key) {
                continue;
            }
            incoming
                .entry(alt.key.clone())
                .or_default()
                .insert(alt.lang.clone());
            let Some(target) = index.by_key.get(&alt.key).copied().filter(|t| is_ok(t)) else {
                continue;
            };
            if is_noindex(target) {
                push(
                    out,
                    "CRAWL_HREFLANG_TO_NOINDEX",
                    SignalSeverity::Warn,
                    true,
                    Some(&page.url),
                    format!(
                        "hreflang {} points to {}, which is noindex",
                        alt.lang, alt.href
                    ),
                );
            }
            let links_back = alternates(target)
                .iter()
                .any(|back| own.as_ref() == Some(&back.key));
            if !links_back {
                push(
                    out,
                    "CRAWL_HREFLANG_RECIPROCITY",
                    SignalSeverity::Warn,
                    true,
                    Some(&page.url),
                    format!(
                        "{} does not annotate this page with hreflang in return",
                        alt.href
                    ),
                );
            }
        }
    }
    for (key, langs) in &incoming {
        if langs.len() > 1 {
            let codes: Vec<&str> = langs.iter().map(String::as_str).collect();
            push(
                out,
                "CRAWL_HREFLANG_INCOMING_CONFLICT",
                SignalSeverity::Warn,
                true,
                Some(key.as_str()),
                format!(
                    "Pages give {key} conflicting hreflang codes: {}",
                    codes.join(", ")
                ),
            );
        }
    }
}

/// The rel=next target key of each crawled, ok page, keyed by the page's own key.
fn next_map(ok: &[&CrawledPage]) -> HashMap<String, String> {
    ok.iter()
        .filter_map(|p| {
            let own = normalize(&p.url)?;
            let href = tags(&p.html, "link").into_iter().find(|tag| {
                attr_in(tag, "rel")
                    .is_some_and(|r| r.split_whitespace().any(|t| t.eq_ignore_ascii_case("next")))
            })?;
            let next = resolve(&p.url, &attr_in(href, "href")?)?;
            Some((own, normalize(&next)?))
        })
        .collect()
}

fn pagination_sites(index: &Index, ok: &[&CrawledPage], out: &mut Vec<Finding>) {
    for t in index
        .link_targets
        .iter()
        .filter(|t| t.status == 0 || t.status >= 400)
    {
        if pagination(&t.url).is_some() {
            let state = if t.status == 0 {
                "could not be reached".to_string()
            } else {
                format!("returns HTTP {}", t.status)
            };
            push(
                out,
                "CRAWL_PAGINATION_BROKEN",
                SignalSeverity::Warn,
                true,
                Some(t.url.as_str()),
                format!("Paginated link {} {state}", t.url),
            );
        }
    }

    let next = next_map(ok);
    let step = |key: &str| next.get(key).cloned();
    let limit = index.pages.len() + 1;
    for page in ok {
        let Some(own) = normalize(&page.url) else {
            continue;
        };
        if next.contains_key(&own) && walks_back(&own, &step, limit) {
            push(
                out,
                "CRAWL_PAGINATION_LOOP",
                SignalSeverity::Warn,
                true,
                Some(&page.url),
                "rel=next links form a loop that returns to this page".to_string(),
            );
        }
    }

    // Gaps in numbered lists, among crawled pages that answer 2xx.
    let mut groups: BTreeMap<String, BTreeSet<u64>> = BTreeMap::new();
    for page in ok {
        if let Some(p) = pagination(&page.url) {
            if let Some(n) = p.number {
                groups.entry(p.base).or_default().insert(n);
            }
        }
    }
    for (base, numbers) in &groups {
        let (Some(&lo), Some(&hi)) = (numbers.iter().next(), numbers.iter().next_back()) else {
            continue;
        };
        if hi - lo > 500 {
            continue;
        }
        let missing: Vec<String> = (lo..=hi)
            .filter(|n| !numbers.contains(n))
            .map(|n| n.to_string())
            .collect();
        if !missing.is_empty() {
            push(
                out,
                "CRAWL_PAGINATION_SEQUENCE",
                SignalSeverity::Warn,
                true,
                None,
                format!(
                    "Paginated list {base} has no ok page for number(s) {}",
                    sample(&missing)
                ),
            );
        }
    }
}
