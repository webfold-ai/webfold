//! Known-malicious URL check (`squirrelscan:site-integrity/known-malicious-url`). The threat list
//! is a file the operator supplies with `--threat-list FILE`: plain hosts or URLs, one per line.
//! The URLhaus text format and the hosts-file format (`0.0.0.0 host`, `127.0.0.1 host`) are read
//! too. Comments (`#`) and blank lines are skipped. Nothing here makes a network request.
//!
//! A page's outbound links, scripts, iframes and form actions are matched by host or by exact URL.
//! Without a list the rule stays silent and one site-level info finding says the check did not run.

use std::collections::HashSet;

use super::markup::{forms, resources, Doc, Kind};
use super::*;

/// Lines read from a threat list. A longer file is cut here, and the cut is reported.
pub const MAX_LINES: usize = 2_000_000;

/// Hosts and URLs a threat list names.
#[derive(Debug, Clone, Default)]
pub struct ThreatList {
    pub hosts: HashSet<String>,
    pub urls: HashSet<String>,
    /// Lines read, and whether the file was longer than `MAX_LINES`.
    pub lines_read: usize,
    pub truncated: bool,
}

/// One entry of a list line, as a host or a URL.
enum Entry<'a> {
    Host(&'a str),
    Url(&'a str),
}

/// Reads one list line. The hosts-file form takes the second field; the URLhaus and plain forms
/// take the whole line. Returns `None` for comments and blank lines.
fn entry_of(line: &str) -> Option<Entry<'_>> {
    let line = line.split('#').next().unwrap_or("").trim();
    if line.is_empty() {
        return None;
    }
    let mut fields = line.split_ascii_whitespace();
    let first = fields.next()?;
    let token = match first {
        "0.0.0.0" | "127.0.0.1" | "::1" | "::" => fields.next()?,
        _ => first,
    };
    if token.contains("://") {
        Some(Entry::Url(token.trim_end_matches('/')))
    } else {
        Some(Entry::Host(token.trim_end_matches('.')))
    }
}

/// Parses list text. At most `MAX_LINES` lines are read.
pub fn parse(text: &str) -> ThreatList {
    let mut list = ThreatList::default();
    for (i, line) in text.lines().enumerate() {
        if i >= MAX_LINES {
            list.truncated = true;
            break;
        }
        list.lines_read += 1;
        match entry_of(line) {
            Some(Entry::Host(h)) => {
                list.hosts.insert(h.to_ascii_lowercase());
            }
            Some(Entry::Url(u)) => {
                list.urls.insert(u.to_string());
            }
            None => {}
        }
    }
    list
}

/// Reads and parses a threat list file.
pub fn load(path: &str) -> Result<ThreatList, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("threat list {path:?} could not be read: {e}"))?;
    Ok(parse(&text))
}

/// Every outbound reference of the page that the list is matched against, absolute.
fn outbound(page: &CrawledPage) -> Vec<String> {
    let mut refs: Vec<String> = Vec::new();
    for link in page.analysis.links.iter().filter(|l| !l.internal) {
        refs.extend(crate::crawl_plan::resolve(&page.url, &link.href));
    }
    let doc = Doc::parse(&page.html);
    for r in resources(&doc) {
        if matches!(r.tag, "script" | "iframe") && r.kind != Kind::Style {
            refs.extend(crate::crawl_plan::resolve(&page.url, &r.url));
        }
    }
    for form in forms(&doc) {
        if let Some(action) = super::markup::attr(&form.attrs, "action").filter(|v| !v.is_empty()) {
            refs.extend(crate::crawl_plan::resolve(&page.url, action));
        }
    }
    refs
}

/// Findings for one page: one `INTEGRITY_KNOWN_MALICIOUS_URL` per listed reference.
pub(super) fn page_findings(list: &ThreatList, page: &CrawledPage) -> Vec<Finding> {
    let mut out = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for target in outbound(page) {
        let bare = target.trim_end_matches('/').to_string();
        let host = crate::crawl_plan::host_of(&target).to_ascii_lowercase();
        let listed = list.urls.contains(&bare) || list.hosts.contains(&host);
        if !listed || !seen.insert(bare.clone()) {
            continue;
        }
        out.push(finding(
            "security",
            "INTEGRITY_KNOWN_MALICIOUS_URL",
            SignalSeverity::Fail,
            format!(
                "The page references {} (host {host}), which the supplied threat list names",
                short(&bare, 120)
            ),
            Some(&page.url),
            true,
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A page whose analysis carries the anchors in `markdown` (the crawl derives them from the
    /// rendered Markdown) and whose HTML carries the scripts, iframes and forms.
    fn page_md(html: &str, markdown: &str) -> CrawledPage {
        CrawledPage {
            url: "https://ex.test/".into(),
            status: 200,
            html: html.into(),
            analysis: crate::seo::analyze("https://ex.test/", "https://ex.test/", markdown, html),
            ..Default::default()
        }
    }

    fn page(html: &str) -> CrawledPage {
        page_md(html, "")
    }

    #[test]
    fn hosts_file_urlhaus_and_comments_parse() {
        let list = parse(
            "# comment\n\n0.0.0.0 bad.example\n127.0.0.1 localhost\nhttps://evil.example/payload.exe\nplain-bad.example # note\n",
        );
        assert!(list.hosts.contains("bad.example"));
        assert!(list.hosts.contains("plain-bad.example"));
        assert!(list.urls.contains("https://evil.example/payload.exe"));
        assert!(!list.hosts.contains("#"));
        assert!(!list.truncated);
    }

    #[test]
    fn listed_host_in_script_and_link_fires() {
        let list = parse("bad.example\n");
        let p = page_md(
            r#"<a href="https://bad.example/x">x</a><script src="https://bad.example/a.js"></script>"#,
            "[x](https://bad.example/x)",
        );
        let f = page_findings(&list, &p);
        // The anchor and the script are two references, one finding each.
        assert_eq!(f.len(), 2);
        assert!(f
            .iter()
            .all(|x| x.code == "INTEGRITY_KNOWN_MALICIOUS_URL" && x.penalized));
    }

    #[test]
    fn listed_url_and_form_action_fire() {
        let list = parse("https://evil.example/collect\n");
        let p = page(r#"<form action="https://evil.example/collect"><input name=q></form>"#);
        assert_eq!(page_findings(&list, &p).len(), 1);
    }

    #[test]
    fn clean_references_do_not_fire() {
        let list = parse("bad.example\n");
        let p = page_md(
            r#"<a href="https://good.example/">g</a><iframe src="https://good.example/f"></iframe>"#,
            "[g](https://good.example/)",
        );
        assert!(page_findings(&list, &p).is_empty());
    }

    #[test]
    fn load_reports_a_missing_file() {
        assert!(load("/nonexistent/threat-list.txt").is_err());
    }
}
