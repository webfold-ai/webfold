//! The fix plan for an orphan page: where to link it from, and with which anchor text.
//!
//! A behavioral port of the source suite's `orphan_fix.py` (everyinfra/seo-skills; see
//! ATTRIBUTION.md): candidates are the crawled pages of the orphan's own directory (the same
//! first path segment, so the same topic cluster) that already link out, most inlinks first,
//! at most three. A directory with no such page gets the advice to give the orphan a
//! navigation-level entry or a hub page instead of cross-topic links. The suggested anchor is
//! the part of the orphan's title before the first brand separator, else the humanised last
//! path segment, else the host; never empty.
//!
//! A URL that redirects is not an orphan (the source's bug card B28: a `www.` root that 301s
//! to the home page must not be told to earn links): the callers skip those.

use std::collections::{HashMap, HashSet};

use super::{internal_edges, Site};

/// Candidate source pages per orphan. Same directory means the same topic cluster, and a
/// cluster's strongest pages are the natural places to add a link.
const MAX_CANDIDATES: usize = 3;
/// The suggested anchor text is cut at this length.
const ANCHOR_MAX_CHARS: usize = 60;
/// Brand separators: the suggested anchor is the part of the title before the first one.
const TITLE_SEPARATORS: [&str; 6] = [" | ", " · ", " – ", " — ", " - ", " :: "];

/// Distinct crawled pages that link to each crawled page, keyed by the target's normalised URL.
pub(super) fn inlink_counts(site: &Site) -> HashMap<String, usize> {
    let mut sources: HashMap<String, HashSet<String>> = HashMap::new();
    for p in &site.pages {
        let Some(own) = p.key() else { continue };
        for e in internal_edges(p) {
            if e.to != own && site.index.contains_key(&e.to) {
                sources.entry(e.to).or_default().insert(own.clone());
            }
        }
    }
    sources
        .into_iter()
        .map(|(target, pages)| (target, pages.len()))
        .collect()
}

/// The plan for one orphan: the sentence to append to its finding, with a leading space.
///
/// `orphan_keys` holds every orphan of the audit, so no orphan is proposed as a source page.
pub(super) fn plan(
    site: &Site,
    inlinks: &HashMap<String, usize>,
    orphan_keys: &HashSet<String>,
    orphan_key: &str,
    title: Option<&str>,
) -> String {
    let topic = first_segment(orphan_key);
    let mut candidates: Vec<(usize, usize, &str)> = Vec::new();
    for p in &site.pages {
        let Some(key) = p.key() else { continue };
        if orphan_keys.contains(&key) || first_segment(&key) != topic {
            continue;
        }
        let out_internal = internal_edges(p).len();
        if out_internal == 0 {
            continue;
        }
        candidates.push((
            inlinks.get(&key).copied().unwrap_or(0),
            out_internal,
            p.page.url.as_str(),
        ));
    }
    candidates.sort_by(|a: &(usize, usize, &str), b: &(usize, usize, &str)| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    let anchor = suggest_anchor(title, orphan_key);
    if candidates.is_empty() {
        return format!(
            " No crawled page in the same directory ({}) links out; give it a navigation-level entry or a hub page instead of cross-topic links. Suggested anchor: \"{anchor}\"",
            directory_label(&topic)
        );
    }
    let listed: Vec<String> = candidates
        .iter()
        .take(MAX_CANDIDATES)
        .map(|(inlinks, _, url)| format!("{url} ({inlinks} inlink(s))"))
        .collect();
    format!(
        " Link it from {}; suggested anchor: \"{anchor}\"",
        listed.join(" or ")
    )
}

/// The first path segment of a normalised URL: the directory cluster key. The site root is
/// its own cluster.
pub(super) fn first_segment(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let path = match rest.find(['/', '?', '#']) {
        Some(i) if rest[i..].starts_with('/') => {
            &rest[i..i + rest[i..].find(['?', '#']).unwrap_or(rest[i..].len())]
        }
        _ => "/",
    };
    path.trim_matches('/')
        .split('/')
        .next()
        .unwrap_or("")
        .to_string()
}

/// The directory name shown in the advice: the segment, or "the site root".
fn directory_label(topic: &str) -> String {
    if topic.is_empty() {
        "the site root".to_string()
    } else {
        format!("/{topic}/")
    }
}

/// The suggested anchor text: the part of the title before the first brand separator, with
/// whitespace collapsed and cut at 60 characters. Without a title the last path segment,
/// humanised; without that, the host. Never empty.
fn suggest_anchor(title: Option<&str>, url: &str) -> String {
    let mut text = title.unwrap_or("").trim().to_string();
    if !text.is_empty() {
        for sep in TITLE_SEPARATORS {
            if let Some((head, _)) = text.split_once(sep) {
                text = head.to_string();
                break;
            }
        }
        text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    if text.is_empty() {
        text = humanize(&last_segment(url));
    }
    if text.is_empty() {
        text = host_of(url);
    }
    let cut: String = text.chars().take(ANCHOR_MAX_CHARS).collect();
    match cut.trim_end() {
        "" => "(unnamed page)".to_string(),
        text => text.to_string(),
    }
}

/// The last path segment of a URL.
fn last_segment(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let path = match rest.find(['/', '?', '#']) {
        Some(i) if rest[i..].starts_with('/') => &rest[i..],
        _ => "/",
    };
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_string()
}

/// `coffee-grinders_2026` → `coffee grinders 2026`.
fn humanize(segment: &str) -> String {
    segment
        .replace('_', "-")
        .split('-')
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.find(['/', '?', '#'])
        .map_or(rest, |i| &rest[..i])
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crawl_plan::normalize;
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

    fn site(pages: Vec<CrawledPage>) -> Site<'static> {
        let inputs: &'static SiteInputs = Box::leak(Box::new(SiteInputs {
            start_url: "https://ex.test/".into(),
            pages,
            ..Default::default()
        }));
        Site::new(inputs)
    }

    fn orphan(url: &str) -> HashSet<String> {
        normalize(url).into_iter().collect()
    }

    // ── Candidates: same directory, linking out, most inlinks first, at most three ───────
    // (the source's `build_plan` rule and its `test_orphan_fix_skips_redirected_even_in_old_crawl_json`)

    #[test]
    fn plan_names_same_directory_candidates_strongest_first() {
        // b has three inlinks (home, a, d), a has two (home, c); both link out.
        let home = page(
            "https://ex.test/",
            r#"<a href="/blog/a">a</a><a href="/blog/b">b</a>"#,
        );
        let a = page(
            "https://ex.test/blog/a",
            r#"<p>a body text here</p><a href="/">home</a><a href="/blog/b">b</a>"#,
        );
        let b = page("https://ex.test/blog/b", r#"<a href="/">home</a>"#);
        let c = page("https://ex.test/blog/c", r#"<a href="/blog/a">a</a>"#);
        let d = page("https://ex.test/blog/d", r#"<a href="/blog/b">b</a>"#);
        let s = site(vec![home, a, b, c, d]);
        let inlinks = inlink_counts(&s);
        assert_eq!(inlinks.get("https://ex.test/blog/b"), Some(&3));
        assert_eq!(inlinks.get("https://ex.test/blog/a"), Some(&2));
        let p = plan(
            &s,
            &inlinks,
            &orphan("https://ex.test/blog/deep-dive"),
            "https://ex.test/blog/deep-dive",
            None,
        );
        assert_eq!(
            p,
            " Link it from https://ex.test/blog/b (3 inlink(s)) or https://ex.test/blog/a (2 inlink(s)) or https://ex.test/blog/c (0 inlink(s)); suggested anchor: \"deep dive\""
        );
    }

    #[test]
    fn a_page_of_another_directory_is_not_a_candidate_and_the_hub_advice_follows() {
        // only /docs/a exists and links out; the orphan is in /blog/, which has no crawled
        // pages, so there is no same-directory candidate
        let start = page("https://ex.test/", r#"<a href="/docs/a">docs</a>"#);
        let docs = page("https://ex.test/docs/a", r#"<a href="/">home</a>"#);
        let s = site(vec![start, docs]);
        let p = plan(
            &s,
            &inlink_counts(&s),
            &orphan("https://ex.test/blog/lonely"),
            "https://ex.test/blog/lonely",
            None,
        );
        assert_eq!(
            p,
            " No crawled page in the same directory (/blog/) links out; give it a navigation-level entry or a hub page instead of cross-topic links. Suggested anchor: \"lonely\""
        );
        // a root-level orphan clusters under its own segment
        let p = plan(
            &s,
            &inlink_counts(&s),
            &orphan("https://ex.test/isolated"),
            "https://ex.test/isolated",
            None,
        );
        assert!(p.contains("(/isolated/)"));
    }

    #[test]
    fn an_orphan_is_never_its_own_candidate_and_a_page_without_outlinks_is_not_one() {
        // the orphan's own directory holds it alone: the cluster is built from the other pages
        let start = page("https://ex.test/", r#"<a href="/blog/a">a</a>"#);
        let a = page(
            "https://ex.test/blog/a",
            r#"<p>a body text here</p><a href="/">home</a>"#,
        );
        let silent = page("https://ex.test/blog/silent", "<p>no links at all</p>");
        let s = site(vec![start, a, silent]);
        let keys = orphan("https://ex.test/blog/a");
        let p = plan(
            &s,
            &inlink_counts(&s),
            &keys,
            "https://ex.test/blog/lost",
            None,
        );
        // a is itself an orphan in this set, and silent has no outlinks: no candidate
        assert!(p.contains("No crawled page in the same directory (/blog/) links out"));
    }

    // ── Anchor text ──────────────────────────────────────────────────────────────────────

    #[test]
    fn anchor_prefers_the_title_before_the_brand_separator() {
        let s = site(vec![page("https://ex.test/", "<a href='/x'>x</a>")]);
        let keys = orphan("https://ex.test/x");
        let p = plan(
            &s,
            &inlink_counts(&s),
            &keys,
            "https://ex.test/blog/grounded",
            Some("Grounding pages: the full guide | Example News"),
        );
        assert!(
            p.ends_with("Suggested anchor: \"Grounding pages: the full guide\""),
            "{p}"
        );
    }

    #[test]
    fn suggest_anchor_shapes() {
        assert_eq!(
            suggest_anchor(Some("Title · Brand"), "https://ex.test/x"),
            "Title"
        );
        assert_eq!(
            suggest_anchor(Some("  Spaced   out  "), "https://ex.test/x"),
            "Spaced out"
        );
        assert_eq!(
            suggest_anchor(None, "https://ex.test/coffee-grinders_2026"),
            "coffee grinders 2026"
        );
        assert_eq!(suggest_anchor(None, "https://ex.test/"), "ex.test");
        assert_eq!(suggest_anchor(None, "https://ex.test"), "ex.test");
        assert_eq!(
            suggest_anchor(Some("   "), "https://ex.test/only-page"),
            "only page"
        );
        let long = "a".repeat(80);
        assert_eq!(
            suggest_anchor(Some(&long), "https://ex.test/x"),
            "a".repeat(60)
        );
        assert_eq!(suggest_anchor(Some("-"), "https://ex.test/x"), "-");
    }

    #[test]
    fn first_segment_keys_the_directory() {
        assert_eq!(first_segment("https://ex.test/blog/deep/a"), "blog");
        assert_eq!(first_segment("https://ex.test/"), "");
        assert_eq!(first_segment("https://ex.test/page"), "page");
        assert_eq!(first_segment("https://ex.test/blog?q=1"), "blog");
        assert_eq!(first_segment("https://ex.test/deep/dive/"), "deep");
    }
}
