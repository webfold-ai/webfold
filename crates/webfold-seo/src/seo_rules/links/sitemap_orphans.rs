//! Sitemap URLs that no crawled page links to (`seomator:links-orphan-pages`,
//! `squirrelscan:links/orphan-pages`). The crawl only reaches pages through links, so a page that
//! is listed in the sitemap and linked from nowhere is never fetched; the core `SITEMAP_ORPHANS`
//! finding names the site, not the URL. This pass reports each such URL as `LINK_ORPHAN_PAGE`,
//! with the URL in the finding. Same host only, at most 200 URLs, and not judged when the crawl
//! was capped (a missing link could then be missing data).

use std::collections::{HashMap, HashSet};

use super::{Inbound, Site};
use crate::crawl_plan::{host_of, normalize};
use crate::seo_audit::Finding;

/// Most sitemap URLs reported in one audit.
const MAX_REPORTED: usize = 200;

pub(super) fn unlinked_sitemap_urls(
    site: &Site,
    inbound: &HashMap<String, Vec<Inbound>>,
    capped: bool,
    out: &mut Vec<Finding>,
) {
    if capped || site.pages.len() < 2 {
        return;
    }
    let Some(sitemap) = site.inputs.sitemap.as_ref() else {
        return;
    };
    let host = host_of(&site.inputs.start_url);
    let crawled: HashSet<String> = site.pages.iter().filter_map(|p| p.key()).collect();
    let mut seen: HashSet<String> = HashSet::new();
    let mut reported = 0usize;
    for url in sitemap {
        if reported >= MAX_REPORTED {
            break;
        }
        let Some(key) = normalize(url) else {
            continue;
        };
        if host_of(url) != host || !seen.insert(key.clone()) {
            continue;
        }
        if crawled.contains(&key) || inbound.contains_key(&key) {
            continue;
        }
        reported += 1;
        out.push(super::flag(
            "links",
            "LINK_ORPHAN_PAGE",
            format!("{url} is listed in the sitemap, but no crawled page links to it"),
            Some(url),
            true,
        ));
    }
}

#[cfg(test)]
mod tests {
    use crate::seo_audit::{CrawledPage, SiteInputs};

    fn page(url: &str, html: &str) -> CrawledPage {
        CrawledPage {
            url: url.into(),
            status: 200,
            html: html.into(),
            analysis: crate::seo::analyze(url, url, "", html),
            ..Default::default()
        }
    }

    fn run(sitemap: Vec<&str>) -> Vec<String> {
        let start = page("https://ex.test/", r#"<a href="/a">a</a>"#);
        let a = page("https://ex.test/a", "<p>a body text here</p>");
        let inputs = SiteInputs {
            start_url: start.url.clone(),
            pages: vec![start, a],
            sitemap: Some(sitemap.into_iter().map(str::to_string).collect()),
            ..Default::default()
        };
        crate::seo_rules::links::site_checks(&inputs)
            .into_iter()
            .filter(|f| f.code == "LINK_ORPHAN_PAGE")
            .filter_map(|f| f.url)
            .collect()
    }

    #[test]
    fn unlinked_sitemap_url_is_reported_with_its_url() {
        let urls = run(vec![
            "https://ex.test/",
            "https://ex.test/a",
            "https://ex.test/orphan.html",
        ]);
        assert_eq!(urls, vec!["https://ex.test/orphan.html".to_string()]);
    }

    #[test]
    fn linked_or_other_host_urls_are_not_reported() {
        let urls = run(vec!["https://ex.test/a", "https://other.test/x"]);
        assert!(urls.is_empty());
    }
}
