//! Which crawled pages a site run audits: include and exclude globs on the path, then sampling of
//! dynamic routes.
//!
//! A segment looks dynamic when it is all digits (an id, a year, a date part), a hex or UUID-like
//! token with a digit in it, or a hyphenated slug or date such as `my-first-post` or `2024-01-05`.
//! Pages whose paths differ only in their dynamic segments form one group, and `sample` pages are
//! kept per group, in crawl order. A page with no dynamic segment is never sampled.

use crate::seo_audit::CrawledPage;

/// Selection options for a site run.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Filter {
    /// Pages kept per dynamic-route group; `None` turns sampling off.
    pub sample: Option<usize>,
    /// Path globs. Empty means every page is included.
    pub include: Vec<String>,
    /// Path globs. A page matching any of them is dropped.
    pub exclude: Vec<String>,
}

/// The path of an absolute URL, or the whole string when it does not parse.
pub fn url_path(url: &str) -> String {
    url::Url::parse(url)
        .map(|u| u.path().to_string())
        .unwrap_or_else(|_| url.to_string())
}

/// Match a path against a glob: `*` matches within one segment, `**` matches across segments and
/// `?` one character other than `/`.
pub fn glob_match(pattern: &str, path: &str) -> bool {
    matches(pattern.as_bytes(), path.as_bytes())
}

fn matches(p: &[u8], s: &[u8]) -> bool {
    match p.split_first() {
        None => s.is_empty(),
        Some((b'*', rest)) if rest.first() == Some(&b'*') => {
            let rest = &rest[1..];
            (0..=s.len()).any(|i| matches(rest, &s[i..]))
        }
        Some((b'*', rest)) => {
            let mut i = 0;
            loop {
                if matches(rest, &s[i..]) {
                    return true;
                }
                if i >= s.len() || s[i] == b'/' {
                    return false;
                }
                i += 1;
            }
        }
        Some((b'?', rest)) => !s.is_empty() && s[0] != b'/' && matches(rest, &s[1..]),
        Some((c, rest)) => !s.is_empty() && s[0] == *c && matches(rest, &s[1..]),
    }
}

/// True when a path segment looks like an id, a slug, a date or a hash.
pub fn looks_dynamic(segment: &str) -> bool {
    if segment.is_empty() {
        return false;
    }
    if segment.bytes().all(|b| b.is_ascii_digit()) {
        return true;
    }
    let lower = segment.to_ascii_lowercase();
    let hex_like = lower.len() >= 8
        && lower.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
        && lower.bytes().any(|b| b.is_ascii_digit());
    if hex_like {
        return true;
    }
    lower.contains('-')
        && lower
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && lower.bytes().any(|b| b.is_ascii_lowercase())
}

/// The group key of a path: its dynamic segments replaced by `*`. `None` when the path has no
/// dynamic segment.
pub fn group_key(path: &str) -> Option<String> {
    let mut any = false;
    let key: Vec<&str> = path
        .split('/')
        .map(|seg| {
            if looks_dynamic(seg) {
                any = true;
                "*"
            } else {
                seg
            }
        })
        .collect();
    any.then(|| key.join("/"))
}

/// Indices into `pages` of the pages a run audits, in crawl order.
pub fn select(pages: &[CrawledPage], filter: &Filter) -> Vec<usize> {
    let kept: Vec<usize> = (0..pages.len())
        .filter(|&i| {
            let path = url_path(&pages[i].url);
            let included = filter.include.is_empty()
                || filter.include.iter().any(|g| glob_match(g, &path));
            let excluded = filter.exclude.iter().any(|g| glob_match(g, &path));
            included && !excluded
        })
        .collect();
    let Some(per_group) = filter.sample else {
        return kept;
    };
    let mut taken: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    kept.into_iter()
        .filter(|&i| match group_key(&url_path(&pages[i].url)) {
            None => true,
            Some(key) => {
                let n = taken.entry(key).or_insert(0);
                *n += 1;
                *n <= per_group
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(url: &str) -> CrawledPage {
        CrawledPage {
            url: url.into(),
            status: 200,
            ..Default::default()
        }
    }

    #[test]
    fn globs_match_segments_and_across_segments() {
        assert!(glob_match("/product/*", "/product/1"));
        assert!(!glob_match("/product/*", "/product/1/reviews"));
        assert!(glob_match("/product/**", "/product/1/reviews"));
        assert!(glob_match("/p?/x", "/pa/x"));
        assert!(!glob_match("/p?/x", "/p/x"));
        assert!(glob_match("/", "/"));
        assert!(!glob_match("/a", "/ab"));
    }

    #[test]
    fn dynamic_segments_are_ids_slugs_dates_and_hashes() {
        for seg in ["42", "2024", "my-first-post", "2024-01-05", "3f2a9c1b8e7d"] {
            assert!(looks_dynamic(seg), "{seg}");
        }
        for seg in ["about", "Contact", "product", "a"] {
            assert!(!looks_dynamic(seg), "{seg}");
        }
    }

    #[test]
    fn group_keys_replace_every_dynamic_segment() {
        assert_eq!(group_key("/product/7").as_deref(), Some("/product/*"));
        assert_eq!(group_key("/blog/2024/a-post").as_deref(), Some("/blog/*/*"));
        assert_eq!(group_key("/about"), None);
    }

    #[test]
    fn sampling_keeps_n_per_group_and_leaves_static_pages_alone() {
        let mut pages = vec![page("https://s.test/"), page("https://s.test/about")];
        for i in 1..=20 {
            pages.push(page(&format!("https://s.test/product/{i}")));
        }
        let filter = Filter {
            sample: Some(5),
            ..Filter::default()
        };
        let kept = select(&pages, &filter);
        let products = kept
            .iter()
            .filter(|&&i| pages[i].url.contains("/product/"))
            .count();
        assert_eq!(products, 5);
        assert!(kept.contains(&0) && kept.contains(&1));
        // Crawl order: the first five products are the ones kept.
        assert!(kept.contains(&2) && !kept.contains(&7));
    }

    #[test]
    fn include_and_exclude_apply_before_sampling() {
        let mut pages = vec![page("https://s.test/")];
        for i in 1..=20 {
            pages.push(page(&format!("https://s.test/product/{i}")));
        }
        pages.push(page("https://s.test/blog/x"));
        let include = Filter {
            sample: None,
            include: vec!["/product/*".into()],
            exclude: vec!["/product/1*".into()],
        };
        let kept = select(&pages, &include);
        // "/product/1*" excludes 1 and 10 to 19; 2 to 9 and 20 are kept, and "/" and "/blog/x"
        // fall outside the include glob.
        assert!(kept.iter().all(|&i| pages[i].url.contains("/product/")));
        assert!(!kept.iter().any(|&i| pages[i].url.ends_with("/product/10")));
        assert!(kept.iter().any(|&i| pages[i].url.ends_with("/product/2")));
        assert!(kept.iter().any(|&i| pages[i].url.ends_with("/product/20")));
        assert_eq!(kept.len(), 9);
        // With sampling on top, five products remain.
        let sampled = Filter {
            sample: Some(5),
            include: vec!["/product/*".into()],
            exclude: vec![],
        };
        assert_eq!(select(&pages, &sampled).len(), 5);
    }
}
