//! Crawl planning: which URLs a crawl should fetch, in what order, and which it should not.
//!
//! A crawl that follows every `<a href>` depth-first, with exact-string de-duplication, finds a fraction of a real site and spends its
//! budget in the first trap it meets (calendars, session-id URLs, faceted sorts). This module is the pure part of a better one:
//!
//! * [`normalize`] gives every URL one identity: fragment dropped, tracking and session parameters dropped, session ids in paths and
//!   `;jsessionid` suffixes dropped, query parameters sorted, trailing slash and default port removed, host lowercased.
//! * [`shape`] groups URLs that differ only in numbers (`/cal/2026/11/5` -> `/cal/#/#/#`) so that a shape can be given a budget.
//! * [`Robots`] reads robots.txt (longest-match Allow/Disallow for `webfold` and `*`, `Sitemap:` lines).
//! * [`sitemap_locs`] reads a sitemap or sitemap index (`<loc>`), [`urls_in_text`] finds links in non-HTML bodies (RSS, JSON, plain text).
//! * [`Frontier`] is a breadth-first queue with the above applied, a per-shape budget and a global cap.

use std::collections::{HashMap, HashSet, VecDeque};

/// Query parameters that carry tracking or session state, never content.
const NOISE_PARAMS: &[&str] = &[
    "utm_source",
    "utm_medium",
    "utm_campaign",
    "utm_term",
    "utm_content",
    "utm_id",
    "gclid",
    "fbclid",
    "msclkid",
    "mc_cid",
    "mc_eid",
    "ref",
    "ref_src",
    "sessionid",
    "session_id",
    "sid",
    "phpsessid",
    "jsessionid",
    "sessid",
    "aspsessionid",
    "cfid",
    "cftoken",
];

fn is_session_like_segment(seg: &str) -> bool {
    let lower = seg.to_ascii_lowercase();
    // `sid000123`, `sess9f8a7c`, `session12ab34`: a session-ish prefix and an opaque tail with digits
    for prefix in ["session", "sess", "sid"] {
        if let Some(tail) = lower.strip_prefix(prefix) {
            if tail.len() >= 4
                && tail.chars().all(|c| c.is_ascii_alphanumeric())
                && tail.chars().filter(|c| c.is_ascii_digit()).count() >= 2
            {
                return true;
            }
        }
    }
    // a long hex string (md5, uuid without dashes) or a long alphanumeric token mixing letters and digits
    (seg.len() >= 16 && seg.chars().all(|c| c.is_ascii_hexdigit()))
        || (seg.len() >= 20
            && seg.chars().all(|c| c.is_ascii_alphanumeric())
            && seg.chars().any(|c| c.is_ascii_digit())
            && seg.chars().any(|c| c.is_ascii_alphabetic()))
}

/// One identity per page. Returns `None` for a URL that is not http(s).
pub fn normalize(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let rest = rest.split('#').next().unwrap_or("");
    let (authority, path_q) = match rest.find(|c| c == '/' || c == '?') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let mut host = authority.to_ascii_lowercase();
    if let Some(stripped) = host.strip_suffix(":80").filter(|_| scheme == "http") {
        host = stripped.to_string();
    }
    if let Some(stripped) = host.strip_suffix(":443").filter(|_| scheme == "https") {
        host = stripped.to_string();
    }
    let (path, query) = match path_q.split_once('?') {
        Some((p, q)) => (p, q),
        None => (path_q, ""),
    };
    let path = if path.is_empty() { "/" } else { path };
    // ;jsessionid=...
    let path = path.split(';').next().unwrap_or(path);
    let mut segs: Vec<&str> = path.split('/').collect();
    for s in segs.iter_mut() {
        if is_session_like_segment(s) {
            *s = "*";
        }
    }
    let mut path = segs.join("/");
    if path.len() > 1 && path.ends_with('/') {
        path.pop();
    }
    let mut params: Vec<&str> = query
        .split('&')
        .filter(|p| !p.is_empty())
        .filter(|p| {
            let k = p.split('=').next().unwrap_or("").to_ascii_lowercase();
            !NOISE_PARAMS.contains(&k.as_str())
        })
        .collect();
    params.sort_unstable();
    let q = if params.is_empty() {
        String::new()
    } else {
        format!("?{}", params.join("&"))
    };
    Some(format!("{scheme}://{host}{path}{q}"))
}

/// The URL with every run of digits in the path replaced by `#` and the query reduced to its sorted parameter names.
pub fn shape(url: &str) -> String {
    let n = normalize(url).unwrap_or_else(|| url.to_string());
    let (before_q, query) = n.split_once('?').map_or((n.as_str(), ""), |(a, b)| (a, b));
    let mut out = String::with_capacity(before_q.len());
    let mut in_digits = false;
    for c in before_q.chars() {
        if c.is_ascii_digit() {
            if !in_digits {
                out.push('#');
            }
            in_digits = true;
        } else {
            in_digits = false;
            out.push(c);
        }
    }
    if !query.is_empty() {
        let mut names: Vec<&str> = query
            .split('&')
            .map(|p| p.split('=').next().unwrap_or(""))
            .collect();
        names.sort_unstable();
        names.dedup();
        out.push('?');
        out.push_str(&names.join("&"));
    }
    out
}

/// The host (with port) of an http(s) URL, lowercase.
pub fn host_of(url: &str) -> String {
    url.split_once("://")
        .map(|(_, r)| {
            r.split(|c| c == '/' || c == '?' || c == '#')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
        })
        .unwrap_or_default()
}

/// Resolve `href` against `base` (absolute, root-relative, relative and protocol-relative forms).
pub fn resolve(base: &str, href: &str) -> Option<String> {
    let href = href.trim();
    if href.is_empty()
        || href.starts_with('#')
        || href.starts_with("javascript:")
        || href.starts_with("mailto:")
        || href.starts_with("tel:")
        || href.starts_with("data:")
    {
        return None;
    }
    if href.contains("://") {
        return Some(href.to_string());
    }
    let (scheme, rest) = base.split_once("://")?;
    if let Some(h) = href.strip_prefix("//") {
        return Some(format!("{scheme}://{h}"));
    }
    let host_end = rest
        .find(|c| c == '/' || c == '?' || c == '#')
        .unwrap_or(rest.len());
    let origin = format!("{scheme}://{}", &rest[..host_end]);
    if href.starts_with('/') {
        return Some(format!("{origin}{href}"));
    }
    let path_part = &rest[host_end..];
    let path_only = path_part
        .split(|c| c == '?' || c == '#')
        .next()
        .unwrap_or("");
    if href.starts_with('?') {
        return Some(format!(
            "{origin}{}{href}",
            if path_only.is_empty() { "/" } else { path_only }
        ));
    }
    let dir = match path_only.rfind('/') {
        Some(i) => &path_only[..=i],
        None => "/",
    };
    // collapse ./ and ../
    let mut stack: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    let (rel_path, rel_q) = href.split_once('?').map_or((href, ""), |(a, b)| (a, b));
    let mut tail: Vec<&str> = Vec::new();
    for s in rel_path.split('/') {
        match s {
            "." | "" => {}
            ".." => {
                stack.pop();
            }
            x => tail.push(x),
        }
    }
    stack.extend(tail);
    let mut p = format!("/{}", stack.join("/"));
    if rel_path.ends_with('/') && !p.ends_with('/') {
        p.push('/');
    }
    Some(if rel_q.is_empty() {
        format!("{origin}{p}")
    } else {
        format!("{origin}{p}?{rel_q}")
    })
}

/// What robots.txt says to the agent `webfold` (falling back to `*`), and the sitemaps it names.
#[derive(Debug, Default, Clone)]
pub struct Robots {
    rules: Vec<(bool, String)>, // (allow, path prefix)
    pub sitemaps: Vec<String>,
}

impl Robots {
    /// Rules that apply to the `webfold` crawler (falling back to `*`).
    pub fn parse(text: &str) -> Robots {
        Robots::parse_for(text, "webfold")
    }

    /// Rules that apply to `agent` (falling back to `*`), and the sitemaps the file names.
    pub fn parse_for(text: &str, agent: &str) -> Robots {
        let agent = agent.to_ascii_lowercase();
        let mut groups: Vec<(Vec<String>, Vec<(bool, String)>)> = Vec::new();
        let mut cur: Option<usize> = None;
        let mut last_was_agent = false;
        let mut sitemaps = Vec::new();
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            let Some((k, v)) = line.split_once(':') else {
                continue;
            };
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            match k.as_str() {
                "user-agent" => {
                    if !last_was_agent || cur.is_none() {
                        groups.push((Vec::new(), Vec::new()));
                        cur = Some(groups.len() - 1);
                    }
                    groups[cur.unwrap()].0.push(v.to_ascii_lowercase());
                    last_was_agent = true;
                }
                "allow" | "disallow" => {
                    last_was_agent = false;
                    if let Some(i) = cur {
                        if !(k == "disallow" && v.is_empty()) {
                            groups[i].1.push((k == "allow", v.to_string()));
                        }
                    }
                }
                "sitemap" => {
                    if !v.is_empty() {
                        sitemaps.push(v.to_string());
                    }
                }
                _ => last_was_agent = false,
            }
        }
        let pick = |name: &str| groups.iter().find(|g| g.0.iter().any(|a| a == name));
        let rules = pick(&agent)
            .or_else(|| pick("*"))
            .map(|g| g.1.clone())
            .unwrap_or_default();
        Robots { rules, sitemaps }
    }

    /// Longest matching rule wins; Allow wins a tie; no rule allows. `*` and a trailing `$` are honoured.
    pub fn allows(&self, path_and_query: &str) -> bool {
        let mut best: Option<(usize, bool)> = None;
        for (allow, pat) in &self.rules {
            if pattern_matches(pat, path_and_query) {
                let len = pat.len();
                best = match best {
                    Some((l, a)) if l > len || (l == len && a) => Some((l, a)),
                    _ => Some((len, *allow)),
                };
            }
        }
        best.map_or(true, |(_, a)| a)
    }
}

fn pattern_matches(pat: &str, s: &str) -> bool {
    let (pat, anchored) = pat.strip_suffix('$').map_or((pat, false), |p| (p, true));
    let parts: Vec<&str> = pat.split('*').collect();
    let mut pos = 0usize;
    for (i, part) in parts.iter().enumerate() {
        if i == 0 {
            if !s.starts_with(part) {
                return false;
            }
            pos = part.len();
        } else if let Some(found) = s[pos..].find(part) {
            pos += found + part.len();
        } else {
            return false;
        }
    }
    !anchored || pos == s.len() || parts.last().is_some_and(|l| l.is_empty())
}

fn tag_values(xml: &str, tag: &str) -> Vec<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find(&open) {
        let after = &rest[i + open.len()..];
        let Some(j) = after.find(&close) else { break };
        let v = after[..j].trim();
        let v = v
            .strip_prefix("<![CDATA[")
            .and_then(|x| x.strip_suffix("]]>"))
            .unwrap_or(v);
        out.push(xml_unescape(v.trim()));
        rest = &after[j + close.len()..];
    }
    out
}

fn xml_unescape(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

/// `(page urls, child sitemap urls)` of a sitemap or sitemap index document.
pub fn sitemap_locs(xml: &str) -> (Vec<String>, Vec<String>) {
    if xml.contains("<sitemapindex") {
        // every <loc> of an index is a child sitemap
        (Vec::new(), tag_values(xml, "loc"))
    } else {
        (tag_values(xml, "loc"), Vec::new())
    }
}

/// URLs found in a non-HTML body (RSS/Atom, JSON, plain text): absolute URLs, and root-relative paths inside quotes or `url=`/`href=` attributes.
pub fn urls_in_text(body: &str, base: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let bytes = body.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let rest = &body[i..];
        let starts_abs = rest.starts_with("http://") || rest.starts_with("https://");
        let starts_rel = (bytes[i] == b'"' || bytes[i] == b'\'')
            && bytes.get(i + 1) == Some(&b'/')
            && bytes.get(i + 2) != Some(&b'/');
        if starts_abs || starts_rel {
            let s = if starts_rel { i + 1 } else { i };
            let e = body[s..]
                .find(|c: char| {
                    c.is_whitespace()
                        || matches!(c, '"' | '\'' | '<' | '>' | ')' | '(' | '\\' | ',')
                })
                .map_or(body.len(), |x| s + x);
            let cand = &body[s..e];
            if cand.len() > 1 {
                if let Some(u) = resolve(base, &xml_unescape(cand)) {
                    found.push(u);
                }
            }
            i = e.max(i + 1);
        } else {
            i += 1;
        }
    }
    found
}

/// Breadth-first frontier with identity, shape budget and cap.
pub struct Frontier {
    queue: VecDeque<String>,
    seen: HashSet<String>,
    per_shape: HashMap<String, usize>,
    shape_cap: usize,
    pub refused_by_shape: usize,
}

impl Frontier {
    pub fn new(shape_cap: usize) -> Self {
        Frontier {
            queue: VecDeque::new(),
            seen: HashSet::new(),
            per_shape: HashMap::new(),
            shape_cap,
            refused_by_shape: 0,
        }
    }
    /// Queue `url` (as found, fragment removed) unless its identity was seen or its shape is out of budget. Returns true when queued.
    pub fn push(&mut self, url: &str) -> bool {
        let Some(id) = normalize(url) else {
            return false;
        };
        if self.seen.contains(&id) {
            return false;
        }
        let sh = shape(&id);
        let n = self.per_shape.entry(sh).or_insert(0);
        if *n >= self.shape_cap {
            self.refused_by_shape += 1;
            self.seen.insert(id);
            return false;
        }
        *n += 1;
        self.seen.insert(id);
        // the URL as found (fragment removed) is what gets fetched: the identity is only for de-duplication and budgets
        self.queue
            .push_back(url.split('#').next().unwrap_or(url).to_string());
        true
    }
    /// Mark an identity as already covered (a canonical URL a page declared for itself).
    pub fn mark_seen(&mut self, url: &str) {
        if let Some(id) = normalize(url) {
            self.seen.insert(id);
        }
    }
    pub fn is_seen(&self, url: &str) -> bool {
        normalize(url).is_some_and(|id| self.seen.contains(&id))
    }
    pub fn pop(&mut self) -> Option<String> {
        self.queue.pop_front()
    }
    pub fn len(&self) -> usize {
        self.queue.len()
    }
}

/// The `href` of `<link rel="canonical">` in `html`, if any.
pub fn canonical_link(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(p) = lower[from..].find("<link") {
        let start = from + p;
        let end = lower[start..].find('>').map_or(lower.len(), |e| start + e);
        let tag = &html[start..end];
        let tl = &lower[start..end];
        if tl.contains("rel=\"canonical\"")
            || tl.contains("rel='canonical'")
            || tl.contains("rel=canonical")
        {
            if let Some(h) = tl.find("href=") {
                let rest = &tag[h + 5..];
                let q = rest.chars().next()?;
                if q == '"' || q == '\'' {
                    return rest[1..].split(q).next().map(str::to_string);
                }
                return rest
                    .split(|c: char| c.is_whitespace() || c == '>')
                    .next()
                    .map(str::to_string);
            }
        }
        from = end;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_gives_aliases_one_identity() {
        let a = normalize("http://H.example:80/item/5/?utm_source=news#top").unwrap();
        assert_eq!(a, "http://h.example/item/5");
        assert_eq!(normalize("http://h.example/item/5").unwrap(), a);
        assert_eq!(
            normalize("http://h.example/list?sort=name&page=2").unwrap(),
            normalize("http://h.example/list?page=2&sort=name").unwrap()
        );
        assert_eq!(
            normalize("http://h.example/s/sid000123/home").unwrap(),
            normalize("http://h.example/s/sid000999/home").unwrap()
        );
        assert_eq!(
            normalize("http://h.example/a;jsessionid=ABC123").unwrap(),
            "http://h.example/a"
        );
        assert_eq!(
            normalize("http://h.example/a?PHPSESSID=abc&x=1").unwrap(),
            "http://h.example/a?x=1"
        );
        assert!(normalize("mailto:a@b").is_none());
        // real content segments are kept
        assert_eq!(
            normalize("http://h.example/archive/12").unwrap(),
            "http://h.example/archive/12"
        );
        assert_eq!(
            normalize("http://h.example/en/legislation/act-2019").unwrap(),
            "http://h.example/en/legislation/act-2019"
        );
    }

    #[test]
    fn shapes_group_numbers() {
        assert_eq!(shape("http://h/cal/2026/11/5"), "http://h/cal/#/#/#");
        assert_eq!(
            shape("http://h/list?page=3&sort=name"),
            "http://h/list?page&sort"
        );
    }

    #[test]
    fn resolve_forms() {
        assert_eq!(resolve("http://h/a/b/c", "../d").unwrap(), "http://h/a/d");
        assert_eq!(resolve("http://h/a/b/c", "/x").unwrap(), "http://h/x");
        assert_eq!(
            resolve("http://h/a/b/c?q=1", "?p=2").unwrap(),
            "http://h/a/b/c?p=2"
        );
        assert_eq!(resolve("https://h/a", "//o/x").unwrap(), "https://o/x");
        assert_eq!(
            resolve("http://h/a/b", "c?z=1").unwrap(),
            "http://h/a/c?z=1"
        );
        assert!(resolve("http://h/", "javascript:void(0)").is_none());
    }

    #[test]
    fn robots_longest_match_and_sitemaps() {
        let r = Robots::parse("User-agent: *\nDisallow: /private/\nAllow: /private/open\nSitemap: http://h/sitemap_index.xml\n\nUser-agent: other\nDisallow: /\n");
        assert!(!r.allows("/private/secret-1"));
        assert!(r.allows("/private/open/x"));
        assert!(r.allows("/item/1"));
        assert_eq!(r.sitemaps, vec!["http://h/sitemap_index.xml"]);
        let r = Robots::parse("User-agent: webfold\nDisallow: /w\nUser-agent: *\nDisallow: /\n");
        assert!(!r.allows("/w/x") && r.allows("/other"));
        let r = Robots::parse("User-agent: *\nDisallow: /*.pdf$\n");
        assert!(!r.allows("/a/b.pdf"));
        assert!(r.allows("/a/b.pdf?x=1"));
    }

    #[test]
    fn sitemaps_index_and_urlset() {
        let (u, c) = sitemap_locs("<sitemapindex><sitemap><loc>http://h/s1.xml</loc></sitemap><sitemap><loc>http://h/s2.xml.gz</loc></sitemap></sitemapindex>");
        assert!(u.is_empty());
        assert_eq!(c, vec!["http://h/s1.xml", "http://h/s2.xml.gz"]);
        let (u, c) = sitemap_locs("<urlset><url><loc>http://h/a?x=1&amp;y=2</loc></url><url><loc><![CDATA[http://h/b]]></loc></url></urlset>");
        assert!(c.is_empty());
        assert_eq!(u, vec!["http://h/a?x=1&y=2", "http://h/b"]);
    }

    #[test]
    fn links_in_non_html() {
        let json = r#"{"files":[{"title":"R","url":"/files/orphan-1.pdf"},{"url":"http://h/files/orphan-2.pdf"}]}"#;
        let u = urls_in_text(json, "http://h/data/manifest.json");
        assert!(
            u.contains(&"http://h/files/orphan-1.pdf".to_string())
                && u.contains(&"http://h/files/orphan-2.pdf".to_string()),
            "{u:?}"
        );
        let rss =
            r#"<item><enclosure url="http://h/files/orphan-6.pdf" type="application/pdf"/></item>"#;
        assert!(urls_in_text(rss, "http://h/feed.xml")
            .contains(&"http://h/files/orphan-6.pdf".to_string()));
    }

    #[test]
    fn frontier_is_breadth_first_deduplicated_and_budgeted() {
        let mut f = Frontier::new(3);
        assert!(f.push("http://h/a"));
        assert!(!f.push("http://h/a/?utm_source=x"));
        assert!(f.push("http://h/b"));
        assert_eq!(f.pop().unwrap(), "http://h/a");
        for d in 1..10 {
            f.push(&format!("http://h/cal/2026/11/{d}"));
        }
        assert_eq!(f.refused_by_shape, 6);
        assert_eq!(f.pop().unwrap(), "http://h/b");
        assert!(f.push("http://h/s/sid000001/home"));
        assert!(!f.push("http://h/s/sid000002/home"));
    }

    #[test]
    fn canonical_link_is_found() {
        assert_eq!(
            canonical_link(r#"<head><link rel="canonical" href="/item/5"></head>"#).unwrap(),
            "/item/5"
        );
        assert!(canonical_link("<head><link rel=\"stylesheet\" href=\"x.css\"></head>").is_none());
    }
}
