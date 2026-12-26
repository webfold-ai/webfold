//! Sitemap URLs that no crawled page links to (`seomator:links-orphan-pages`,
//! `squirrelscan:links/orphan-pages`). The crawl only reaches pages through links, so a page that
//! is listed in the sitemap and linked from nowhere is never fetched; the core `SITEMAP_ORPHANS`
//! finding names the site, not the URL. This pass reports each such URL as `LINK_ORPHAN_PAGE`,
//! with the URL in the finding. Same host only, at most 200 URLs, and not judged when the crawl
//! was capped (a missing link could then be missing data).
//!
//! Each finding carries the fix plan the source suite's `orphan_fix.py` produces (a behavioral
//! port in `orphan_fix.rs`): up to three candidate source pages from the orphan's own directory,
//! with the suggested anchor text, or the hub-page advice when the directory has none. A URL
//! that redirects is not an orphan and is skipped (the source's bug card B28): the link belongs
//! to its final address.

use std::collections::{HashMap, HashSet};

use super::orphan_fix;
use super::{Inbound, Site};
use crate::crawl_plan::{host_of, normalize};
use crate::seo_audit::Finding;
use crate::seo_probe::sitemap::SitemapUrlStatus;

/// Most sitemap URLs reported in one audit.
const MAX_REPORTED: usize = 200;

pub(super) fn unlinked_sitemap_urls(
    site: &Site,
    inbound: &HashMap<String, Vec<Inbound>>,
    inlinks: &HashMap<String, usize>,
    orphan_keys: &mut HashSet<String>,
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
    let statuses: HashMap<Option<String>, &SitemapUrlStatus> = site
        .inputs
        .probes
        .sitemaps
        .url_status
        .iter()
        .map(|st| (normalize(&st.url), st))
        .collect();
    let crawled: HashSet<String> = site.pages.iter().filter_map(|p| p.key()).collect();
    let mut seen: HashSet<String> = HashSet::new();
    let mut orphans: Vec<(&String, String, Option<&str>)> = Vec::new();
    for url in sitemap {
        if orphans.len() >= MAX_REPORTED {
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
        let status = statuses.get(&Some(key.clone())).copied();
        let redirects =
            status.is_some_and(|st| (300..400).contains(&st.status) || st.location.is_some());
        if redirects {
            continue;
        }
        orphan_keys.insert(key.clone());
        orphans.push((url, key, status.and_then(|st| st.title.as_deref())));
    }
    for (url, key, title) in orphans {
        let plan = orphan_fix::plan(site, inlinks, orphan_keys, &key, title);
        out.push(super::flag(
            "links",
            "LINK_ORPHAN_PAGE",
            format!("{url} is listed in the sitemap, but no crawled page links to it.{plan}"),
            Some(url),
            true,
        ));
    }
}

#[cfg(test)]
mod tests {
    use crate::seo_audit::{CrawledPage, SiteInputs};
    use crate::seo_probe::sitemap::SitemapUrlStatus;

    fn page(url: &str, html: &str) -> CrawledPage {
        CrawledPage {
            url: url.into(),
            status: 200,
            html: html.into(),
            analysis: crate::seo::analyze(url, url, "", html),
            ..Default::default()
        }
    }

    /// A site with a home page linking to `/blog/a`, and `/blog/a` linking back out.
    fn blog_site() -> SiteInputs {
        let start = page("https://ex.test/", r#"<a href="/blog/a">blog</a>"#);
        let a = page(
            "https://ex.test/blog/a",
            r#"<p>a body text here</p><a href="/">home</a>"#,
        );
        SiteInputs {
            start_url: "https://ex.test/".into(),
            pages: vec![start, a],
            sitemap: Some(vec![
                "https://ex.test/".to_string(),
                "https://ex.test/blog/a".to_string(),
            ]),
            ..Default::default()
        }
    }

    fn orphans(inputs: &SiteInputs) -> Vec<crate::seo_audit::Finding> {
        crate::seo_rules::links::site_checks(inputs)
            .into_iter()
            .filter(|f| f.code == "LINK_ORPHAN_PAGE")
            .collect()
    }

    fn listed(inputs: &mut SiteInputs, url: &str) {
        inputs
            .sitemap
            .as_mut()
            .expect("sitemap")
            .push(url.to_string());
    }

    fn probed(inputs: &mut SiteInputs, status: SitemapUrlStatus) {
        inputs.probes.sitemaps.url_status.push(status);
    }

    #[test]
    fn unlinked_sitemap_url_is_reported_with_its_url_and_a_plan() {
        let mut inputs = blog_site();
        listed(&mut inputs, "https://ex.test/blog/lost-guide");
        let findings = orphans(&inputs);
        assert_eq!(
            findings
                .iter()
                .filter_map(|f| f.url.as_deref())
                .collect::<Vec<_>>(),
            vec!["https://ex.test/blog/lost-guide"]
        );
        // /blog/a is the one crawled page of the directory and it links out
        assert!(
            findings[0].message.ends_with(
                " Link it from https://ex.test/blog/a (1 inlink(s)); suggested anchor: \"lost guide\""
            ),
            "{}",
            findings[0].message
        );
    }

    #[test]
    fn a_root_level_orphan_gets_the_hub_advice() {
        let mut inputs = blog_site();
        listed(&mut inputs, "https://ex.test/orphan.html");
        let findings = orphans(&inputs);
        assert_eq!(
            findings
                .iter()
                .filter_map(|f| f.url.as_deref())
                .collect::<Vec<_>>(),
            vec!["https://ex.test/orphan.html"]
        );
        assert!(
            findings[0].message.contains(
                "No crawled page in the same directory (/orphan.html/) links out; give it a navigation-level entry or a hub page"
            ),
            "{}",
            findings[0].message
        );
    }

    #[test]
    fn linked_or_other_host_urls_are_not_reported() {
        let mut inputs = blog_site();
        listed(&mut inputs, "https://other.test/x");
        assert!(orphans(&inputs).is_empty());
    }

    /// The source's B28: a sitemap URL that redirects (a `www.` root answering 301) is not an
    /// orphan and gets no plan to earn links.
    #[test]
    fn a_redirecting_sitemap_url_is_not_an_orphan() {
        let mut inputs = blog_site();
        listed(&mut inputs, "https://ex.test/old-home");
        probed(
            &mut inputs,
            SitemapUrlStatus {
                url: "https://ex.test/old-home".into(),
                status: 301,
                location: Some("https://ex.test/".into()),
                ..Default::default()
            },
        );
        assert!(orphans(&inputs).is_empty());
        // a 200 answer is still an orphan, and its title becomes the anchor
        listed(&mut inputs, "https://ex.test/about-us");
        probed(
            &mut inputs,
            SitemapUrlStatus {
                url: "https://ex.test/about-us".into(),
                status: 200,
                title: Some("About us | Example".into()),
                ..Default::default()
            },
        );
        let findings = orphans(&inputs);
        assert_eq!(findings.len(), 1);
        assert!(
            findings[0]
                .message
                .ends_with("Suggested anchor: \"About us\""),
            "{}",
            findings[0].message
        );
    }

    /// A crawled page that was redirected is not an orphan either.
    #[test]
    fn a_redirecting_crawled_page_is_not_an_orphan() {
        let start = page("https://ex.test/", r#"<a href="/a">a</a>"#);
        let a = page("https://ex.test/a", "<p>a body text here</p>");
        let moved = page("https://ex.test/old-a", "");
        let moved = CrawledPage {
            final_url: Some("https://ex.test/a".into()),
            ..moved
        };
        let inputs = SiteInputs {
            start_url: "https://ex.test/".into(),
            pages: vec![start, a, moved],
            ..Default::default()
        };
        let findings = orphans(&inputs);
        assert!(
            findings.is_empty(),
            "{:?}",
            findings
                .iter()
                .map(|f| f.url.as_deref())
                .collect::<Vec<_>>()
        );
    }
}
