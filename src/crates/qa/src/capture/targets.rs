//! Expands configured targets (URL, local file, static-site directory, Storybook build) into
//! concrete pages to capture.

use super::config::{TargetConfig, TargetKind};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum TargetError {
    #[error("target '{0}': {1}")]
    Invalid(String, String),
    #[error("target '{0}': io error: {1}")]
    Io(String, std::io::Error),
    #[error("target '{0}': {1} pages exceed max_pages = {2}")]
    TooManyPages(String, usize, usize),
}

/// Where a page lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    /// A URL reachable by the capture backend as is.
    Url(String),
    /// A file under a local root. `rel` is a URL-style relative path (it may carry a query
    /// string, as Storybook's `iframe.html?id=...` does).
    Local { root: PathBuf, rel: String },
}

/// One page to capture, before the viewport/theme/locale matrix is applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// Unique, stable name used in baseline keys and reports.
    pub name: String,
    pub location: Location,
    /// Index of the originating target in the config.
    pub target: usize,
    /// True for Storybook stories, which need a JavaScript-capable backend.
    pub needs_javascript: bool,
}

fn encode_query_value(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn encode_path(rel: &str) -> String {
    rel.split('/')
        .map(|seg| {
            let mut out = String::new();
            for b in seg.bytes() {
                if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                    out.push(b as char);
                } else {
                    out.push_str(&format!("%{b:02X}"));
                }
            }
            out
        })
        .collect::<Vec<_>>()
        .join("/")
}

/// Builds the URL for a [`Location::Local`] under `base` (e.g. `http://127.0.0.1:4000`).
pub fn local_url(base: &str, rel: &str) -> String {
    let (path, query) = match rel.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (rel, None),
    };
    let mut u = format!("{}/{}", base.trim_end_matches('/'), encode_path(path));
    if let Some(q) = query {
        u.push('?');
        u.push_str(q);
    }
    u
}

/// Expands every target of a config, in config order, with deterministic page order.
pub fn expand_all(targets: &[TargetConfig]) -> Result<Vec<Page>, TargetError> {
    let mut pages = Vec::new();
    for (i, t) in targets.iter().enumerate() {
        pages.extend(expand(i, t)?);
    }
    Ok(pages)
}

pub fn expand(index: usize, t: &TargetConfig) -> Result<Vec<Page>, TargetError> {
    let inv = |m: &str| TargetError::Invalid(t.name.clone(), m.to_string());
    match t.kind {
        TargetKind::Url => Ok(vec![Page {
            name: t.name.clone(),
            location: Location::Url(t.url.clone().ok_or_else(|| inv("missing url"))?),
            target: index,
            needs_javascript: false,
        }]),
        TargetKind::File => {
            let path = t.path.clone().ok_or_else(|| inv("missing path"))?;
            if !path.is_file() {
                return Err(inv(&format!("{} is not a file", path.display())));
            }
            let root = path.parent().map(Path::to_path_buf).unwrap_or_default();
            let rel = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .ok_or_else(|| inv("path has no file name"))?;
            Ok(vec![Page {
                name: t.name.clone(),
                location: Location::Local { root, rel },
                target: index,
                needs_javascript: false,
            }])
        }
        TargetKind::Dir => {
            let root = t.path.clone().ok_or_else(|| inv("missing path"))?;
            if !root.is_dir() {
                return Err(inv(&format!("{} is not a directory", root.display())));
            }
            let mut rels = Vec::new();
            for entry in walkdir::WalkDir::new(&root)
                .follow_links(false)
                .sort_by_file_name()
            {
                let entry = entry.map_err(|e| TargetError::Io(t.name.clone(), e.into()))?;
                if !entry.file_type().is_file() {
                    continue;
                }
                let is_html = entry
                    .path()
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| {
                        e.eq_ignore_ascii_case("html") || e.eq_ignore_ascii_case("htm")
                    });
                if !is_html {
                    continue;
                }
                let rel = entry
                    .path()
                    .strip_prefix(&root)
                    .map_err(|_| inv("walked outside the root"))?
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/");
                if t.exclude
                    .iter()
                    .any(|ex| !ex.is_empty() && rel.contains(ex.as_str()))
                {
                    continue;
                }
                rels.push(rel);
            }
            if rels.len() > t.max_pages {
                return Err(TargetError::TooManyPages(
                    t.name.clone(),
                    rels.len(),
                    t.max_pages,
                ));
            }
            Ok(rels
                .into_iter()
                .map(|rel| {
                    let stem = rel
                        .rsplit_once('.')
                        .map_or(rel.as_str(), |(s, _)| s)
                        .to_string();
                    Page {
                        name: format!("{}/{}", t.name, stem),
                        location: Location::Local {
                            root: root.clone(),
                            rel,
                        },
                        target: index,
                        needs_javascript: false,
                    }
                })
                .collect())
        }
        TargetKind::Storybook => expand_storybook(index, t),
    }
}

/// Story ids from a Storybook `index.json` (v4+, `entries`) or `stories.json` (v3, `stories`).
/// Docs entries are skipped.
pub fn parse_storybook_listing(json: &Value) -> Result<Vec<String>, String> {
    let map = json
        .get("entries")
        .or_else(|| json.get("stories"))
        .and_then(Value::as_object)
        .ok_or("listing has neither an `entries` nor a `stories` object")?;
    let mut ids: Vec<String> = map
        .iter()
        .filter(|(_, v)| {
            v.get("type")
                .and_then(Value::as_str)
                .is_none_or(|t| t == "story")
        })
        .map(|(k, v)| v.get("id").and_then(Value::as_str).unwrap_or(k).to_string())
        .collect();
    ids.sort();
    ids.dedup();
    Ok(ids)
}

fn expand_storybook(index: usize, t: &TargetConfig) -> Result<Vec<Page>, TargetError> {
    let inv = |m: String| TargetError::Invalid(t.name.clone(), m);
    // The listing: from the static build when `path` is given.
    let (root, listing_path): (Option<PathBuf>, Option<PathBuf>) = match &t.path {
        Some(p) if p.is_file() => (p.parent().map(Path::to_path_buf), Some(p.clone())),
        Some(p) if p.is_dir() => {
            let found = ["index.json", "stories.json"]
                .iter()
                .map(|f| p.join(f))
                .find(|f| f.is_file())
                .ok_or_else(|| inv(format!("no index.json or stories.json in {}", p.display())))?;
            (Some(p.clone()), Some(found))
        }
        Some(p) => return Err(inv(format!("{} does not exist", p.display()))),
        None => (None, None),
    };
    let Some(listing_path) = listing_path else {
        return Err(inv(
            "a deployed Storybook (`url` only) needs a local `path` to its index.json or stories.json to list stories"
                .into(),
        ));
    };
    let text =
        std::fs::read_to_string(&listing_path).map_err(|e| TargetError::Io(t.name.clone(), e))?;
    let json: Value = serde_json::from_str(&text)
        .map_err(|e| inv(format!("{} is not valid JSON: {e}", listing_path.display())))?;
    let ids = parse_storybook_listing(&json)
        .map_err(|e| inv(format!("{}: {e}", listing_path.display())))?;
    if ids.len() > t.max_pages {
        return Err(TargetError::TooManyPages(
            t.name.clone(),
            ids.len(),
            t.max_pages,
        ));
    }
    Ok(ids
        .into_iter()
        .map(|id| {
            let rel = format!("iframe.html?id={}&viewMode=story", encode_query_value(&id));
            let location = match (&t.url, &root) {
                (Some(base), _) => Location::Url(local_url(base, &rel)),
                (None, Some(root)) => Location::Local {
                    root: root.clone(),
                    rel,
                },
                (None, None) => unreachable!("listing_path implies a root"),
            };
            Page {
                name: format!("{}/{}", t.name, id),
                location,
                target: index,
                needs_javascript: true,
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::config::TargetConfig;

    fn target(kind: TargetKind, name: &str) -> TargetConfig {
        TargetConfig {
            kind,
            name: name.into(),
            url: None,
            path: None,
            exclude: vec![],
            max_pages: 500,
            threshold: None,
            max_diff_percentage: None,
            ignore: vec![],
            ignore_mask: None,
            viewports: vec![],
            themes: vec![],
            locales: vec![],
            full_page: None,
        }
    }

    #[test]
    fn local_urls_encode_paths_but_keep_the_query() {
        assert_eq!(
            local_url("http://h:1/", "a b/c.html"),
            "http://h:1/a%20b/c.html"
        );
        assert_eq!(
            local_url("http://h:1", "iframe.html?id=a--b&viewMode=story"),
            "http://h:1/iframe.html?id=a--b&viewMode=story"
        );
    }

    #[test]
    fn dir_crawl_finds_html_sorted_and_honours_exclude_and_max_pages() {
        let dir = tempfile::tempdir().unwrap();
        for f in [
            "index.html",
            "about/index.html",
            "blog/post-1.htm",
            "draft/x.html",
            "app.js",
            "style.css",
        ] {
            let p = dir.path().join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "<p>x</p>").unwrap();
        }
        let mut t = target(TargetKind::Dir, "site");
        t.path = Some(dir.path().to_path_buf());
        t.exclude = vec!["draft/".into()];
        let pages = expand(0, &t).unwrap();
        let names: Vec<_> = pages.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["site/about/index", "site/blog/post-1", "site/index"]
        );
        assert!(pages.iter().all(|p| !p.needs_javascript));

        t.max_pages = 2;
        assert!(matches!(
            expand(0, &t),
            Err(TargetError::TooManyPages(_, 3, 2))
        ));

        t.path = Some(dir.path().join("nope"));
        assert!(matches!(expand(0, &t), Err(TargetError::Invalid(..))));
    }

    #[test]
    fn file_target_splits_root_and_name() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("p.html");
        std::fs::write(&f, "x").unwrap();
        let mut t = target(TargetKind::File, "page");
        t.path = Some(f);
        let pages = expand(3, &t).unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].target, 3);
        assert_eq!(
            pages[0].location,
            Location::Local {
                root: dir.path().to_path_buf(),
                rel: "p.html".into()
            }
        );
        t.path = Some(dir.path().join("missing.html"));
        assert!(expand(0, &t).is_err());
    }

    #[test]
    fn storybook_v7_index_skips_docs_and_v3_stories_json_works() {
        let v7 = serde_json::json!({"v":4,"entries":{
            "button--primary":{"id":"button--primary","type":"story"},
            "button--docs":{"id":"button--docs","type":"docs"},
            "card--default":{"id":"card--default","type":"story"}}});
        assert_eq!(
            parse_storybook_listing(&v7).unwrap(),
            vec!["button--primary", "card--default"]
        );
        let v3 = serde_json::json!({"v":3,"stories":{"a--b":{"id":"a--b","kind":"A"},"c--d":{"id":"c--d"}}});
        assert_eq!(parse_storybook_listing(&v3).unwrap(), vec!["a--b", "c--d"]);
        assert!(parse_storybook_listing(&serde_json::json!({"v":3})).is_err());
    }

    #[test]
    fn storybook_target_builds_iframe_locations_from_a_static_build() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("index.json"),
            r#"{"v":4,"entries":{"a b--c":{"id":"a b--c","type":"story"}}}"#,
        )
        .unwrap();
        let mut t = target(TargetKind::Storybook, "sb");
        t.path = Some(dir.path().to_path_buf());
        let pages = expand(0, &t).unwrap();
        assert_eq!(pages.len(), 1);
        assert!(pages[0].needs_javascript);
        assert_eq!(pages[0].name, "sb/a b--c");
        assert_eq!(
            pages[0].location,
            Location::Local {
                root: dir.path().to_path_buf(),
                rel: "iframe.html?id=a%20b--c&viewMode=story".into()
            }
        );
        // Directory without a listing, or url-only, is an error rather than an empty run.
        t.path = Some(tempfile::tempdir().unwrap().keep());
        assert!(matches!(expand(0, &t), Err(TargetError::Invalid(..))));
        t.path = None;
        t.url = Some("https://sb.example".into());
        assert!(matches!(expand(0, &t), Err(TargetError::Invalid(..))));
    }
}
