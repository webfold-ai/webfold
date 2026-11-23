//! Site-level checks over robots.txt, the sitemap, index signals, search results and the probes
//! the crawl already made (www variant, trailing slash, the unknown-path 404, the root redirects).

use std::collections::{BTreeSet, HashMap};

use crate::crawl_plan::{host_of, normalize, resolve};
use crate::seo::{attr_in, SignalSeverity};
use crate::seo_audit::{CrawledPage, Finding, SiteInputs};
use crate::seo_rules::{is_ok, AssetKind, Probe};

use super::{
    canonical_url, header_noindex, is_html, is_noindex, meta_noindex, path_only, push, query_of,
    sample, tags, Index, STOCK_404_MARKERS,
};

/// Robots.txt directives the syntax check accepts. Anything else is reported as unknown.
const ROBOTS_DIRECTIVES: [&str; 9] = [
    "user-agent",
    "allow",
    "disallow",
    "sitemap",
    "crawl-delay",
    "clean-param",
    "host",
    "noindex",
    "request-rate",
];
/// Crawl-delay at or above this many seconds slows indexing (the incumbent's own threshold).
const CRAWL_DELAY_SLOW_SECS: f64 = 10.0;

pub(super) fn site_checks(inputs: &SiteInputs, index: &Index) -> Vec<Finding> {
    let mut out = Vec::new();
    robots_syntax(inputs, &mut out);
    crawl_delay(inputs, &mut out);
    blocked_assets(inputs, index, &mut out);
    sitemap_checks(index, inputs, &mut out);
    index_signals(index, &mut out);
    search_results(index, &mut out);
    single_page(inputs, index, &mut out);
    probes(inputs, &mut out);
    start_unreachable(inputs, &mut out);
    out
}

/// The start page could not be fetched at all (status 0: no answer, a refused address, too many
/// redirects) or answered with a server error. Any 4xx counts as up, as the incumbent reads it.
fn start_unreachable(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    if super::refused::start_refused(inputs, out) {
        return;
    }
    let Some(start) = inputs.pages.first() else {
        return;
    };
    if start.status == 0 || start.status >= 500 {
        let what = if start.status == 0 {
            "could not be fetched".to_string()
        } else {
            format!("answers HTTP {}", start.status)
        };
        push(
            out,
            "CRAWL_SITE_UNREACHABLE",
            SignalSeverity::Fail,
            true,
            Some(&start.url),
            format!("The start page {what}, so the site cannot be audited from its root"),
        );
    }
}

/// robots.txt lines that are not a directive, directives outside a group, and unknown names.
fn robots_syntax(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    let Some(text) = inputs.robots_txt.as_deref() else {
        return;
    };
    let mut problems = 0usize;
    let mut first: Option<String> = None;
    let mut seen_agent = false;
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let problem = match line.split_once(':') {
            None => Some(format!("no directive in \"{line}\"")),
            Some((key, _)) => {
                let key = key.trim().to_ascii_lowercase();
                if key == "user-agent" {
                    seen_agent = true;
                    None
                } else if (key == "allow" || key == "disallow") && !seen_agent {
                    Some(format!("{key} before any User-agent line"))
                } else if ROBOTS_DIRECTIVES.contains(&key.as_str()) {
                    None
                } else {
                    Some(format!("unknown directive {key}"))
                }
            }
        };
        if let Some(problem) = problem {
            problems += 1;
            if first.is_none() {
                first = Some(problem);
            }
        }
    }
    if let Some(example) = first {
        push(
            out,
            "TECH_ROBOTS_SYNTAX",
            SignalSeverity::Warn,
            true,
            None,
            format!("robots.txt has {problems} syntax problem(s), e.g. {example}"),
        );
    }
}

/// Crawl-delay of 10 seconds or more in the `*` or `bingbot` group.
fn crawl_delay(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    let Some(text) = inputs.robots_txt.as_deref() else {
        return;
    };
    let mut agent = String::new();
    for raw in text.lines() {
        let line = raw.split('#').next().unwrap_or("");
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "user-agent" => agent = value.to_ascii_lowercase(),
            "crawl-delay" if agent == "*" || agent == "bingbot" => {
                if let Ok(secs) = value.parse::<f64>() {
                    if secs >= CRAWL_DELAY_SLOW_SECS {
                        push(
                            out,
                            "CRAWL_CRAWL_DELAY",
                            SignalSeverity::Warn,
                            true,
                            None,
                            format!("Crawl-delay of {secs} seconds for {agent} slows indexing"),
                        );
                        return;
                    }
                }
            }
            _ => {}
        }
    }
}

/// Scripts and stylesheets the start page needs, and images, that robots.txt keeps Googlebot
/// from. Only the start page's assets are probed, and only same-host ones are judged.
fn blocked_assets(inputs: &SiteInputs, index: &Index, out: &mut Vec<Finding>) {
    let mut images: Vec<String> = Vec::new();
    let mut resources: Vec<String> = Vec::new();
    for asset in &inputs.probes.assets {
        let url = asset.probe.url.as_str();
        if host_of(url) != index.start_host || !index.blocked(url) {
            continue;
        }
        match asset.kind {
            AssetKind::Image => images.push(url.to_string()),
            AssetKind::Script | AssetKind::Stylesheet => resources.push(url.to_string()),
            AssetKind::Icon | AssetKind::Other => {}
        }
    }
    if !resources.is_empty() {
        push(
            out,
            "CRAWL_BLOCKED_RESOURCES",
            SignalSeverity::Warn,
            true,
            None,
            format!(
                "robots.txt blocks {} script or stylesheet(s) the page needs: {}",
                resources.len(),
                sample(&resources)
            ),
        );
    }
    if !images.is_empty() {
        push(
            out,
            "CRAWL_BLOCKED_IMAGES",
            SignalSeverity::Warn,
            true,
            None,
            format!(
                "robots.txt blocks {} image(s): {}",
                images.len(),
                sample(&images)
            ),
        );
    }
}

/// The do-not-index signals a page sends. Meta and header noindex count separately, as the
/// incumbent does; a canonical elsewhere and a robots.txt block each count once.
fn do_not_index_signals(index: &Index, page: &CrawledPage) -> Vec<&'static str> {
    let mut signals = Vec::new();
    if meta_noindex(page) {
        signals.push("meta noindex");
    }
    if header_noindex(page) {
        signals.push("header noindex");
    }
    let own = normalize(&page.url);
    let elsewhere = canonical_url(page)
        .and_then(|c| normalize(&c))
        .is_some_and(|c| Some(&c) != own.as_ref());
    if elsewhere {
        signals.push("canonical elsewhere");
    }
    if index.blocked(&page.url) {
        signals.push("robots.txt block");
    }
    signals
}

/// Sitemap checks. A sitemap that was not found judges nothing here (SITEMAP_MISSING covers it).
fn sitemap_checks(index: &Index, inputs: &SiteInputs, out: &mut Vec<Finding>) {
    let (Some(urls), Some(listed)) = (inputs.sitemap.as_ref(), index.sitemap.as_ref()) else {
        return;
    };
    let foreign: Vec<String> = urls
        .iter()
        .filter(|u| {
            let host = host_of(u);
            let bare = |h: &str| h.strip_prefix("www.").unwrap_or(h).to_string();
            !host.is_empty() && bare(&host) != bare(&index.start_host)
        })
        .cloned()
        .collect();
    if !foreign.is_empty() {
        push(
            out,
            "CRAWL_SITEMAP_DOMAIN",
            SignalSeverity::Fail,
            true,
            None,
            format!(
                "{} sitemap URL(s) point to another host: {}",
                foreign.len(),
                sample(&foreign)
            ),
        );
    }

    // With the sitemap documents read, repeats inside one file come from the collector, and URLs
    // shared by two files are reported by `sitemap_docs` instead. The flat count is the fallback.
    let repeats: usize = if inputs.probes.sitemaps.documents.is_empty() {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for url in urls {
            if let Some(key) = normalize(url) {
                *counts.entry(key).or_insert(0) += 1;
            }
        }
        counts.values().filter(|&&c| c > 1).map(|c| c - 1).sum()
    } else {
        inputs.probes.sitemaps.duplicate_locs.len()
    };
    if repeats > 0 {
        push(
            out,
            "CRAWL_SITEMAP_DUPLICATES",
            SignalSeverity::Warn,
            true,
            None,
            format!("{repeats} sitemap entr(ies) repeat a URL already listed (across all sitemap files)"),
        );
    }

    let sorted: BTreeSet<&str> = listed.iter().map(String::as_str).collect();
    let disallowed: Vec<String> = sorted
        .iter()
        .filter(|key| host_of(key) == index.start_host && index.blocked(key))
        .map(|key| key.to_string())
        .collect();
    if !disallowed.is_empty() {
        push(
            out,
            "CRAWL_SITEMAP_DISALLOWED",
            SignalSeverity::Warn,
            true,
            None,
            format!(
                "{} sitemap URL(s) are disallowed by robots.txt: {}",
                disallowed.len(),
                sample(&disallowed)
            ),
        );
    }

    for key in &sorted {
        let Some(page) = index.by_key.get(*key).copied().filter(|p| is_ok(p)) else {
            // A listed URL the crawl never reached: the sitemap probe's one GET read its noindex.
            if !index.by_key.contains_key(*key) {
                if let Some(url) = probed_noindex(inputs, key) {
                    push(
                        out,
                        "CRAWL_NOINDEX_IN_SITEMAP",
                        SignalSeverity::Warn,
                        true,
                        Some(&url),
                        "Sitemap lists a page that is noindex".to_string(),
                    );
                }
            }
            continue;
        };
        if is_noindex(page) {
            push(
                out,
                "CRAWL_NOINDEX_IN_SITEMAP",
                SignalSeverity::Warn,
                true,
                Some(&page.url),
                "Sitemap lists a page that is noindex".to_string(),
            );
        }
        if let Some(canon) = canonical_url(page).and_then(|c| normalize(&c)) {
            if canon != *key {
                push(
                    out,
                    "CRAWL_SITEMAP_NON_CANONICAL",
                    SignalSeverity::Warn,
                    true,
                    Some(&page.url),
                    format!("Sitemap lists a page whose canonical is {canon}"),
                );
            }
        }
    }

    // Conflicting signals on a listed page: two or more "do not index" signals at once.
    for page in index.pages.iter().filter(|p| is_ok(p)) {
        let listed_here = normalize(&page.url).is_some_and(|k| listed_under_alias(listed, &k));
        if !listed_here {
            continue;
        }
        let signals = do_not_index_signals(index, page);
        if signals.len() >= 2 {
            push(
                out,
                "CRAWL_CONFLICTING_INDEX_SIGNALS",
                SignalSeverity::Warn,
                true,
                Some(&page.url),
                format!(
                    "Listed in the sitemap while also saying do not index: {}",
                    signals.join(", ")
                ),
            );
        }
    }

    // Advisory: indexable pages the sitemap does not list.
    if !urls.is_empty() {
        let missing: Vec<String> = index
            .pages
            .iter()
            .filter(|p| is_ok(p) && is_html(p) && !is_noindex(p) && !index.blocked(&p.url))
            .filter(|p| normalize(&p.url).is_some_and(|k| !listed_under_alias(listed, &k)))
            .map(|p| p.url.clone())
            .collect();
        if !missing.is_empty() {
            push(
                out,
                "CRAWL_INDEXABLE_NOT_IN_SITEMAP",
                SignalSeverity::Warn,
                false,
                None,
                format!(
                    "{} indexable page(s) are not in the sitemap: {}",
                    missing.len(),
                    sample(&missing)
                ),
            );
        }
    }
}

/// robots.txt blocks against index directives, and the site-wide noindex roll-up.
/// Whether the sitemap lists the page's document under its other spelling: `/` is `/index.html`.
fn listed_under_alias(listed: &std::collections::HashSet<String>, key: &str) -> bool {
    if listed.contains(key) {
        return true;
    }
    let dir = if key.ends_with('/') {
        key.to_string()
    } else {
        format!("{key}/")
    };
    ["index.html", "index.htm"]
        .iter()
        .any(|file| listed.contains(&format!("{dir}{file}")))
}

/// The URL of a listed sitemap entry that the crawl did not reach, when the sitemap probe answered
/// 2xx and its robots meta or X-Robots-Tag keeps the page out of the index.
fn probed_noindex(inputs: &SiteInputs, key: &str) -> Option<String> {
    inputs
        .probes
        .sitemaps
        .url_status
        .iter()
        .find(|s| normalize(&s.url).as_deref() == Some(key))
        .filter(|s| is_ok_status(s.status))
        .filter(|s| {
            let meta = s.robots_meta.as_deref().is_some_and(|r| {
                r.split(',')
                    .any(|d| matches!(d.trim().to_ascii_lowercase().as_str(), "noindex" | "none"))
            });
            let header = s.x_robots_tag.as_deref().is_some_and(|v| {
                v.split(',').any(|d| {
                    let d = d.trim().to_ascii_lowercase();
                    let directive = d.rsplit(':').next().unwrap_or("").trim();
                    matches!(directive, "noindex" | "none")
                })
            });
            meta || header
        })
        .map(|s| s.url.clone())
}

fn is_ok_status(status: u16) -> bool {
    (200..300).contains(&status)
}

fn index_signals(index: &Index, out: &mut Vec<Finding>) {
    let ok: Vec<&CrawledPage> = index.pages.iter().filter(|p| is_ok(p)).collect();
    let mut blocked_indexable: Vec<String> = Vec::new();
    let mut noindexed = 0usize;
    let mut noindexed_urls: Vec<String> = Vec::new();
    for page in &ok {
        let blocked = index.blocked(&page.url);
        if blocked && is_noindex(page) {
            push(
                out,
                "CRAWL_ROBOTS_NOINDEX_CONFLICT",
                SignalSeverity::Warn,
                true,
                Some(&page.url),
                "robots.txt blocks this page, so its noindex is never read".to_string(),
            );
        } else if blocked {
            blocked_indexable.push(page.url.clone());
        }
        if is_html(page) && is_noindex(page) {
            noindexed += 1;
            noindexed_urls.push(page.url.clone());
        }
    }
    if !blocked_indexable.is_empty() {
        push(
            out,
            "CRAWL_ROBOTS_BLOCKED_INDEXABLE",
            SignalSeverity::Warn,
            false,
            None,
            format!(
                "{} page(s) are blocked by robots.txt without noindex, so search can list them without content: {}",
                blocked_indexable.len(),
                sample(&blocked_indexable)
            ),
        );
    }
    if noindexed > 0 {
        push(
            out,
            "CRAWL_NOINDEX_PAGES_SITE",
            SignalSeverity::Warn,
            false,
            None,
            format!(
                "{noindexed} crawled page(s) are kept out of the index: {}",
                sample(&noindexed_urls)
            ),
        );
    }
}

/// `/search?q=...` (and `s`, `query`, `search`, `keyword`) with a value, not noindex, and a
/// canonical that is not some other page.
fn search_results(index: &Index, out: &mut Vec<Finding>) {
    let mut found: Vec<String> = Vec::new();
    for page in index.pages.iter().filter(|p| is_ok(p) && is_html(p)) {
        if !is_search_url(&page.url) || is_noindex(page) {
            continue;
        }
        let own = normalize(&page.url);
        let other_canonical = canonical_url(page)
            .and_then(|c| normalize(&c))
            .is_some_and(|c| Some(&c) != own.as_ref() && !is_search_url(&c));
        if !other_canonical {
            found.push(page.url.clone());
        }
    }
    if !found.is_empty() {
        push(
            out,
            "CRAWL_SEARCH_RESULTS_INDEXABLE",
            SignalSeverity::Warn,
            true,
            None,
            format!(
                "{} internal search result page(s) are indexable: {}",
                found.len(),
                sample(&found)
            ),
        );
    }
}

fn is_search_url(url: &str) -> bool {
    let last = path_only(url)
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if last != "search" {
        return false;
    }
    query_of(url).split('&').any(|p| {
        let (key, value) = p.split_once('=').unwrap_or((p, ""));
        matches!(
            key.to_ascii_lowercase().as_str(),
            "s" | "q" | "query" | "search" | "keyword"
        ) && !value.is_empty()
    })
}

/// One crawled page with no internal links to any other page, and several in-page sections.
fn single_page(inputs: &SiteInputs, index: &Index, out: &mut Vec<Finding>) {
    let [page] = index.pages else {
        return;
    };
    if !is_ok(page) || !is_html(page) {
        return;
    }
    if inputs.sitemap.as_ref().is_some_and(|urls| urls.len() > 1) {
        return;
    }
    // Read the anchors from the HTML: the analysis links come from the markdown, not the markup.
    let own = normalize(&page.url);
    let hrefs: Vec<String> = tags(&page.html, "a")
        .into_iter()
        .filter_map(|tag| attr_in(tag, "href"))
        .collect();
    let links_elsewhere = hrefs.iter().any(|href| {
        let href = href.trim();
        if href.starts_with('#') {
            return false;
        }
        resolve(&page.url, href)
            .filter(|u| host_of(u) == index.start_host)
            .and_then(|u| normalize(&u))
            .is_some_and(|k| Some(&k) != own.as_ref())
    });
    if links_elsewhere {
        return;
    }
    let mut sections: BTreeSet<String> = BTreeSet::new();
    for href in &hrefs {
        let Some(frag) = href.trim().strip_prefix('#') else {
            continue;
        };
        if frag.is_empty() {
            continue;
        }
        let in_page = page.html.contains(&format!("id=\"{frag}\""))
            || page.html.contains(&format!("id='{frag}'"));
        if in_page {
            sections.insert(frag.to_string());
        }
    }
    if sections.len() >= 3 {
        let names: Vec<String> = sections.iter().map(|s| format!("#{s}")).collect();
        push(
            out,
            "CRAWL_SINGLE_PAGE_SITE",
            SignalSeverity::Warn,
            false,
            None,
            format!(
                "Single-page site with {} sections: {}",
                names.len(),
                sample(&names)
            ),
        );
    }
}

/// Checks on the probes the crawl already made: the www variant, the trailing-slash variant, the
/// root redirects, and an unknown path.
fn probes(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    let probes = &inputs.probes;
    let start_path = inputs
        .pages
        .first()
        .map(|p| path_only(&p.url))
        .unwrap_or_default();
    let start_ok = inputs.pages.first().is_some_and(is_ok);

    if let Some(p) = &probes.www_variant {
        if (200..300).contains(&p.status) {
            push(
                out,
                "TECH_WWW_REDIRECT",
                SignalSeverity::Warn,
                true,
                None,
                format!(
                    "{} answers HTTP {} without redirecting, so the site has two copies",
                    p.url, p.status
                ),
            );
        }
    }

    if let Some(p) = &probes.trailing_slash {
        if start_path != "/" && start_ok && (200..300).contains(&p.status) {
            push(
                out,
                "TECH_TRAILING_SLASH",
                SignalSeverity::Warn,
                true,
                None,
                format!(
                    "{} answers HTTP {} too, so each page has two addresses",
                    p.url, p.status
                ),
            );
        }
    }

    let temporary: [(&str, Option<&Probe>); 3] = [
        ("http", probes.http_root.as_ref()),
        ("www", probes.www_variant.as_ref()),
        ("trailing-slash", probes.trailing_slash.as_ref()),
    ];
    for (label, probe) in temporary {
        if let Some(p) = probe {
            if matches!(p.status, 302 | 307) {
                push(
                    out,
                    "REDIRECT_TYPE",
                    SignalSeverity::Warn,
                    true,
                    None,
                    format!("The {label} redirect answers HTTP {}, a temporary redirect; use 301 for a permanent move", p.status),
                );
            }
        }
    }

    if let Some(p) = &probes.not_found {
        match p.status {
            200..=299 => push(
                out,
                "TECH_SOFT_404",
                SignalSeverity::Fail,
                true,
                None,
                format!("Unknown URLs answer HTTP {} instead of 404", p.status),
            ),
            404 | 410 => {
                let lower = p.body.to_ascii_lowercase();
                let stock = STOCK_404_MARKERS.iter().any(|m| lower.contains(m));
                if stock || tags(&p.body, "a").is_empty() {
                    push(
                        out,
                        "CRAWL_CUSTOM_404",
                        SignalSeverity::Warn,
                        true,
                        None,
                        "The 404 page is a stock server page or has no links back to the site"
                            .to_string(),
                    );
                }
            }
            _ => {}
        }
    }
}
