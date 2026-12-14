//! URL rules: length, case, separators, special characters, parameters, session and tracking
//! parameters, internal search, the http/https and trailing-slash duplicates, and slug conventions.
//! Judged from the URL strings, the page's own internal links, and the start page's probes.

use super::{flag, internal_urls, noindex, path_of, Parsed, Site};
use crate::seo_audit::Finding;

const TRACKING_PARAMS: [&str; 6] = ["gclid", "fbclid", "msclkid", "mc_eid", "mc_cid", "igshid"];
const SEARCH_PARAMS: [&str; 4] = ["q", "s", "query", "search"];
/// Words that say nothing about a page's topic, for the stop-word count in a path.
const STOP_WORDS: [&str; 35] = [
    "a", "an", "and", "are", "as", "at", "be", "by", "for", "from", "has", "have", "how", "in",
    "is", "it", "its", "of", "on", "or", "that", "the", "this", "to", "was", "what", "when",
    "where", "which", "who", "why", "will", "with", "you", "your",
];
/// Characters a path should not carry once percent-decoded.
const SPECIAL: &str = "%&=#[]{}|\\^~`<>";

pub(super) fn page_checks(p: &Parsed, out: &mut Vec<Finding>) {
    let url = p.page.url.as_str();
    let path = path_of(url);
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let page_params = query_names(url);

    if url.len() > 2048 {
        let message = format!("URL is {} characters (limit 2048)", url.len());
        out.push(flag("url", "URL_LENGTH", message, Some(url), true));
    } else if url.len() > 100 {
        let message = format!("URL is {} characters (over 100)", url.len());
        out.push(flag("url", "URL_LENGTH_LONG", message, Some(url), false));
    }
    if !url.is_ascii() {
        let message = "URL contains non-ASCII characters".to_string();
        out.push(flag("url", "URL_NON_ASCII", message, Some(url), false));
    }
    if path.contains(' ') || path.to_ascii_lowercase().contains("%20") {
        let message = "URL path contains spaces".to_string();
        out.push(flag("url", "URL_SPACES", message, Some(url), true));
    }
    if path.chars().any(|c| c.is_ascii_uppercase()) {
        let message = format!("URL path has uppercase characters: {path}");
        out.push(flag("url", "URL_UPPERCASE", message, Some(url), true));
    }
    if path.contains('_') {
        let message = format!("URL path uses underscores; use hyphens: {path}");
        out.push(flag("url", "URL_UNDERSCORES", message, Some(url), true));
    }
    if path.contains("//") {
        let message = "URL path contains consecutive slashes".to_string();
        out.push(flag("url", "URL_DOUBLE_SLASH", message, Some(url), true));
    }
    if segments
        .windows(2)
        .any(|w| w[0].len() >= 2 && w[0].eq_ignore_ascii_case(w[1]))
    {
        let message = format!("URL path repeats a segment: {path}");
        out.push(flag("url", "URL_REPETITIVE_PATH", message, Some(url), true));
    }
    if page_params.len() > 3 {
        let message = format!("URL has {} query parameters (limit 3)", page_params.len());
        out.push(flag(
            "url",
            "URL_PARAMETERS_EXCESSIVE",
            message,
            Some(url),
            true,
        ));
    } else if url.contains(['?', '&', '=']) {
        let message =
            "URL carries a query string; a clean path is easier to share and index".to_string();
        out.push(flag("url", "URL_QUERY_STRING", message, Some(url), false));
    }
    if segments.len() > 5 {
        let message = format!(
            "URL is {} path segments deep (limit 5): {path}",
            segments.len()
        );
        out.push(flag("url", "URL_DEPTH_DEEP", message, Some(url), false));
    }

    // Session and tracking parameters, on the page URL and on the links it carries.
    let mut carried = vec![url.to_string()];
    carried.extend(internal_urls(p));
    let session = carried.iter().any(|u| {
        query_pairs(u).iter().any(|(n, v)| is_session_param(n, v))
            || path_of(u)
                .split_once(";jsessionid=")
                .is_some_and(|(_, v)| is_session_param("jsessionid", v))
    });
    if session {
        let message = "URL or internal links carry a session identifier".to_string();
        out.push(flag("url", "URL_SESSION_ID", message, Some(url), true));
    }
    let tracking = carried.iter().any(|u| {
        query_names(u)
            .iter()
            .any(|n| n.starts_with("utm_") || TRACKING_PARAMS.contains(&n.as_str()))
    });
    if tracking {
        let message =
            "URL or internal links carry tracking parameters; link the clean URL".to_string();
        out.push(flag("url", "URL_TRACKING_PARAM", message, Some(url), false));
    }

    let lower_path = path.to_ascii_lowercase();
    let search_path = segments
        .iter()
        .any(|s| s.eq_ignore_ascii_case("search") || s.to_ascii_lowercase().starts_with("search-"));
    let search_query = page_params
        .iter()
        .any(|n| SEARCH_PARAMS.contains(&n.as_str()));
    if (search_path || search_query) && !noindex(p.page) && !lower_path.is_empty() {
        let message = "Internal search results are indexable; add noindex".to_string();
        out.push(flag("url", "URL_INTERNAL_SEARCH", message, Some(url), true));
    }

    if path.ends_with('/') && file_like(path.trim_end_matches('/')) {
        let message = "File-like URL ends with a trailing slash".to_string();
        out.push(flag("url", "URL_TRAILING_SLASH", message, Some(url), false));
    }

    let decoded = super::scan::percent_decode(path);
    if decoded.chars().any(|c| SPECIAL.contains(c)) {
        let message = format!("URL path contains characters that need encoding: {path}");
        out.push(flag("url", "URL_SPECIAL_CHARS", message, Some(url), true));
    }

    if let Some(last) = segments.last() {
        let paginated = segments.len() >= 2
            && ["page", "pages", "p"]
                .contains(&segments[segments.len() - 2].to_ascii_lowercase().as_str())
            && last.chars().all(|c| c.is_ascii_digit());
        let numeric = last.chars().all(|c| c.is_ascii_digit())
            || (last.len() >= 8 && last.chars().all(|c| c.is_ascii_hexdigit()));
        if numeric && !paginated {
            let message =
                format!("URL ends in a numeric or hash ID, not a descriptive slug: {last}");
            out.push(flag("url", "URL_SLUG_NUMERIC_ID", message, Some(url), true));
        }
    }

    let stop: Vec<&str> = lower_path
        .split(|c: char| c == '-' || c == '_' || c == '/' || c == '.')
        .filter(|w| STOP_WORDS.contains(w))
        .collect();
    if stop.len() > 2 {
        let message = format!(
            "URL contains {} stop words: {}",
            stop.len(),
            stop.join(", ")
        );
        out.push(flag("url", "URL_STOP_WORDS", message, Some(url), false));
    }
}

/// Site-level URL checks: the http root, the trailing-slash variant, and mixed slug separators.
pub(super) fn site_checks(site: &Site, out: &mut Vec<Finding>) {
    let start = site.inputs.start_url.as_str();
    let probes = &site.inputs.probes;
    let start_ok = site.start_key().is_some_and(|k| site.by_key(&k).is_some());

    if let (true, Some(root)) = (start.starts_with("https://"), probes.http_root.as_ref()) {
        if (200..300).contains(&root.status) {
            let message = format!(
                "http:// serves the site with status {} instead of redirecting to https",
                root.status
            );
            out.push(flag(
                "url",
                "URL_HTTP_DUPLICATE",
                message,
                Some(start),
                true,
            ));
        }
    }

    if let (true, Some(toggled)) = (
        start_ok && path_of(start) != "/",
        probes.trailing_slash.as_ref(),
    ) {
        if (200..300).contains(&toggled.status) {
            let message = format!(
                "{start} and its trailing-slash variant both answer with status {}",
                toggled.status
            );
            out.push(flag(
                "url",
                "URL_TRAILING_SLASH_DUPLICATE",
                message,
                Some(start),
                true,
            ));
        }
    }

    let (mut hyphen, mut underscore) = (0usize, 0usize);
    for p in &site.pages {
        let last = path_of(&p.page.url)
            .rsplit('/')
            .find(|s| !s.is_empty())
            .unwrap_or("");
        match (last.contains('-'), last.contains('_')) {
            (true, false) => hyphen += 1,
            (false, true) => underscore += 1,
            _ => {}
        }
    }
    let voters = hyphen + underscore;
    // squirrelscan's floors: ten crawled pages, ten that vote, and a minority of at least a fifth.
    if site.pages.len() >= 10 && voters >= 10 && hyphen.min(underscore) * 5 >= voters {
        let message =
            format!("Slugs mix hyphens ({hyphen} pages) and underscores ({underscore} pages)");
        out.push(flag("url", "URL_SLUG_CONVENTION", message, None, false));
    }
}

/// The (name, value) pairs of a URL's query string; names lowercase, values as written.
fn query_pairs(url: &str) -> Vec<(String, String)> {
    let Some((_, query)) = url.split_once('?') else {
        return Vec::new();
    };
    let query = query.split('#').next().unwrap_or("");
    query
        .split('&')
        .filter(|s| !s.is_empty())
        .map(|s| {
            let (name, value) = s.split_once('=').unwrap_or((s, ""));
            (name.to_ascii_lowercase(), value.to_string())
        })
        .collect()
}

/// The parameter names of a URL's query string, lowercase.
fn query_names(url: &str) -> Vec<String> {
    query_pairs(url).into_iter().map(|(n, _)| n).collect()
}

/// Whether a query parameter names a session. Unambiguous names need a value of eight or more
/// characters that is neither all digits nor a plain lowercase phrase. Weak names (`sid`,
/// `sessionid`) are ordinary words elsewhere, so they need a generated-looking value of sixteen
/// or more letters and digits.
fn is_session_param(name: &str, value: &str) -> bool {
    let v = value.trim();
    if matches!(name, "phpsessid" | "jsessionid" | "session_id") || name.starts_with("aspsessionid")
    {
        let phrase = v
            .chars()
            .all(|c| c.is_ascii_lowercase() || c == '-' || c == '_');
        let digits = v.chars().all(|c| c.is_ascii_digit());
        v.len() >= 8 && !phrase && !digits
    } else if matches!(name, "sid" | "sessionid") {
        v.len() >= 16
            && v.chars().all(|c| c.is_ascii_alphanumeric())
            && v.chars().any(|c| c.is_ascii_digit())
            && v.chars().any(|c| c.is_ascii_alphabetic())
    } else {
        false
    }
}

/// Whether a path ends in a file extension: a dot and two to four letters or digits.
fn file_like(path: &str) -> bool {
    let last = path.rsplit('/').next().unwrap_or("");
    last.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty()
            && (2..=4).contains(&ext.len())
            && ext.chars().all(|c| c.is_ascii_alphanumeric())
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::support::{has, page, run, site};
    use crate::seo_audit::CrawledPage;
    use crate::seo_rules::Probe;

    fn check(url: &str, code: &str) -> bool {
        has(&run(&site(vec![page(url, "<p>x</p>")])), code)
    }

    #[test]
    fn long_urls_split_into_a_fail_tier_and_an_advisory_tier() {
        let long = format!("https://ex.test/{}", "a".repeat(120));
        assert!(check(&long, "URL_LENGTH_LONG"));
        assert!(!check(&long, "URL_LENGTH"));
        let huge = format!("https://ex.test/{}", "a".repeat(2100));
        assert!(check(&huge, "URL_LENGTH"));
        assert!(!check("https://ex.test/short", "URL_LENGTH_LONG"));
    }

    #[test]
    fn non_ascii_urls_are_advisory() {
        assert!(check("https://ex.test/café", "URL_NON_ASCII"));
        assert!(!check("https://ex.test/cafe", "URL_NON_ASCII"));
    }

    #[test]
    fn spaces_uppercase_underscores_and_double_slashes_are_flagged() {
        assert!(check("https://ex.test/a%20b", "URL_SPACES"));
        assert!(check("https://ex.test/About", "URL_UPPERCASE"));
        assert!(check("https://ex.test/a_b", "URL_UNDERSCORES"));
        assert!(check("https://ex.test/a//b", "URL_DOUBLE_SLASH"));
        assert!(!check("https://ex.test/about-us", "URL_UPPERCASE"));
        assert!(!check("https://ex.test/about-us", "URL_UNDERSCORES"));
    }

    #[test]
    fn repeated_segments_are_flagged() {
        assert!(check(
            "https://ex.test/blog/blog/post",
            "URL_REPETITIVE_PATH"
        ));
        assert!(!check("https://ex.test/blog/post", "URL_REPETITIVE_PATH"));
    }

    #[test]
    fn excessive_parameters_are_flagged() {
        assert!(check(
            "https://ex.test/x?a=1&b=2&c=3&d=4",
            "URL_PARAMETERS_EXCESSIVE"
        ));
        assert!(!check(
            "https://ex.test/x?a=1&b=2",
            "URL_PARAMETERS_EXCESSIVE"
        ));
    }

    #[test]
    fn session_ids_are_flagged_on_the_page_url_or_its_links() {
        assert!(check(
            "https://ex.test/x?PHPSESSID=abc123xyz9",
            "URL_SESSION_ID"
        ));
        assert!(check(
            "https://ex.test/x;jsessionid=a1b2c3d4e5f6",
            "URL_SESSION_ID"
        ));
        let linked = page(
            "https://ex.test/",
            r#"<a href="/x?sessionid=8f3a9c1d2b4e5f6a7">x</a>"#,
        );
        assert!(has(&run(&site(vec![linked])), "URL_SESSION_ID"));
        assert!(!check("https://ex.test/x?page=2", "URL_SESSION_ID"));
    }

    #[test]
    fn session_names_need_plausible_values() {
        assert!(
            !check("https://ex.test/x?sid=abc", "URL_SESSION_ID"),
            "weak name, short value"
        );
        assert!(
            !check("https://ex.test/x?PHPSESSID=12345678", "URL_SESSION_ID"),
            "all digits"
        );
        assert!(
            !check("https://ex.test/x?PHPSESSID=summer-sale", "URL_SESSION_ID"),
            "a phrase"
        );
    }

    #[test]
    fn tracking_parameters_are_advisory() {
        assert!(check(
            "https://ex.test/x?utm_source=mail",
            "URL_TRACKING_PARAM"
        ));
        assert!(check("https://ex.test/x?gclid=1", "URL_TRACKING_PARAM"));
        assert!(!check("https://ex.test/x?color=red", "URL_TRACKING_PARAM"));
    }

    #[test]
    fn indexable_search_pages_are_flagged() {
        assert!(check(
            "https://ex.test/search?q=shoes",
            "URL_INTERNAL_SEARCH"
        ));
        assert!(!check("https://ex.test/shoes", "URL_INTERNAL_SEARCH"));
        let mut search = page("https://ex.test/search?q=shoes", "<p>x</p>");
        search.analysis.robots = Some("noindex".into());
        assert!(!has(&run(&site(vec![search])), "URL_INTERNAL_SEARCH"));
    }

    #[test]
    fn file_like_paths_with_trailing_slashes_are_advisory() {
        assert!(check("https://ex.test/report.pdf/", "URL_TRAILING_SLASH"));
        assert!(!check("https://ex.test/report/", "URL_TRAILING_SLASH"));
    }

    #[test]
    fn special_characters_are_flagged() {
        assert!(check("https://ex.test/a%3Cb", "URL_SPECIAL_CHARS"));
        assert!(check("https://ex.test/a[1]", "URL_SPECIAL_CHARS"));
        assert!(!check("https://ex.test/a-b", "URL_SPECIAL_CHARS"));
    }

    #[test]
    fn numeric_and_hash_slugs_are_flagged_but_pagination_is_not() {
        assert!(check(
            "https://ex.test/products/10482",
            "URL_SLUG_NUMERIC_ID"
        ));
        assert!(check(
            "https://ex.test/p/0f3a9c1d2b4e5f60",
            "URL_SLUG_NUMERIC_ID"
        ));
        assert!(!check("https://ex.test/blog/page/3", "URL_SLUG_NUMERIC_ID"));
        assert!(!check(
            "https://ex.test/products/blue-shoes",
            "URL_SLUG_NUMERIC_ID"
        ));
    }

    #[test]
    fn stop_words_over_two_are_advisory() {
        assert!(check(
            "https://ex.test/the-guide-to-the-best-of-it",
            "URL_STOP_WORDS"
        ));
        assert!(!check("https://ex.test/guide-to-tea", "URL_STOP_WORDS"));
    }

    #[test]
    fn http_root_answering_directly_is_a_duplicate() {
        let mut inputs = site(vec![page("https://ex.test/", "<p>x</p>")]);
        inputs.probes.http_root = Some(Probe {
            url: "http://ex.test/".into(),
            status: 200,
            ..Default::default()
        });
        assert!(has(&run(&inputs), "URL_HTTP_DUPLICATE"));
        inputs.probes.http_root = Some(Probe {
            url: "http://ex.test/".into(),
            status: 301,
            ..Default::default()
        });
        assert!(!has(&run(&inputs), "URL_HTTP_DUPLICATE"));
    }

    #[test]
    fn trailing_slash_variants_that_both_answer_are_duplicates() {
        let mut inputs = site(vec![page("https://ex.test/about", "<p>x</p>")]);
        inputs.probes.trailing_slash = Some(Probe {
            url: "https://ex.test/about/".into(),
            status: 200,
            ..Default::default()
        });
        assert!(has(&run(&inputs), "URL_TRAILING_SLASH_DUPLICATE"));
        inputs.probes.trailing_slash = Some(Probe {
            url: "https://ex.test/about/".into(),
            status: 301,
            ..Default::default()
        });
        assert!(!has(&run(&inputs), "URL_TRAILING_SLASH_DUPLICATE"));
    }

    #[test]
    fn mixed_slug_separators_are_reported_across_the_site() {
        let slugs = |list: &[&str]| -> Vec<CrawledPage> {
            list.iter()
                .map(|s| page(&format!("https://ex.test/{s}"), "<p>x</p>"))
                .collect()
        };
        let mixed = [
            "a-1", "a-2", "a-3", "a-4", "a-5", "b_1", "b_2", "b_3", "b_4", "b_5",
        ];
        assert!(has(&run(&site(slugs(&mixed))), "URL_SLUG_CONVENTION"));
        let consistent = [
            "a-1", "a-2", "a-3", "a-4", "a-5", "a-6", "a-7", "a-8", "a-9", "b-1",
        ];
        assert!(!has(&run(&site(slugs(&consistent))), "URL_SLUG_CONVENTION"));
        assert!(
            !has(&run(&site(slugs(&mixed[..4]))), "URL_SLUG_CONVENTION"),
            "needs ten pages"
        );
    }

    #[test]
    fn helpers_read_query_names_and_file_extensions() {
        assert_eq!(
            super::query_names("https://x.test/a?B=1&c#f"),
            vec!["b", "c"]
        );
        assert!(super::file_like("report.pdf"));
        assert!(!super::file_like("v1.2.3.45678"));
        assert!(!super::file_like("about"));
    }

    #[test]
    fn plain_paths_do_not_trip_space_or_slash_rules() {
        assert!(!check("https://ex.test/a-b", "URL_SPACES"));
        assert!(!check("https://ex.test/a/b", "URL_DOUBLE_SLASH"));
    }
}
