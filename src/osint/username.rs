//! Account-existence checks: does a username have a profile page on a site?
//!
//! The site database is the community format used by Maigret (MIT) and similar tools: per site a
//! profile URL template, a check type, and strings that appear on a found or missing profile.
//! webfold does not bundle that database; the operator supplies it (`--db`), so its accuracy and
//! licence are the supplier's. A site entry is evidence about a page, not about a person: a
//! `Found` means "a page that looks like a profile exists at this URL", and name collisions are
//! normal. Use only where you have a lawful basis to look the username up.
//!
//! Scope kept deliberately small: one username, plain GET probes through webfold's fetcher (so
//! its destination guard and politeness apply), no bot-evasion. Sites that declare a bot
//! protection are reported `unknown`, not bypassed.

use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckType {
    StatusCode,
    Message,
    ResponseUrl,
}

#[derive(Debug, Clone)]
pub struct Site {
    pub name: String,
    pub url: String,
    pub probe_url: Option<String>,
    pub check: CheckType,
    pub presence: Vec<String>,
    pub absence: Vec<String>,
    pub errors: Vec<(String, String)>,
    pub regex: Option<String>,
    pub tags: Vec<String>,
    pub disabled: bool,
    pub protection: Vec<String>,
    pub ignore403: bool,
    /// `GET` is the only method this module issues.
    pub method_supported: bool,
    pub claimed: Option<String>,
    pub unclaimed: Option<String>,
}

/// What one probe returned.
#[derive(Debug, Clone)]
pub struct Probe {
    pub status: u16,
    pub final_url: Option<String>,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Found,
    NotFound,
    /// The site could not answer this question (blocked, rate-limited, unsupported, error text).
    Unknown(String),
}

fn strings(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Parse a Maigret-format `data.json`. Engine templates (`engines.<name>.site`) supply defaults
/// that a site's own fields override; `{urlMain}` and `{urlSubpath}` are substituted in `url`.
pub fn parse_db(json: &str) -> Result<Vec<Site>, String> {
    let root: Value =
        serde_json::from_str(json).map_err(|e| format!("site database is not JSON: {e}"))?;
    let sites = root
        .get("sites")
        .and_then(Value::as_object)
        .ok_or("site database has no \"sites\" object")?;
    let engines = root.get("engines").and_then(Value::as_object);
    let mut out = Vec::with_capacity(sites.len());
    for (name, site) in sites {
        let mut merged: BTreeMap<String, Value> = BTreeMap::new();
        if let Some(engine) = site.get("engine").and_then(Value::as_str) {
            if let Some(tpl) = engines
                .and_then(|e| e.get(engine))
                .and_then(|e| e.get("site"))
                .and_then(Value::as_object)
            {
                merged.extend(tpl.iter().map(|(k, v)| (k.clone(), v.clone())));
            }
        }
        if let Some(obj) = site.as_object() {
            merged.extend(obj.iter().map(|(k, v)| (k.clone(), v.clone())));
        }
        let merged = Value::Object(merged.into_iter().collect());
        let subst = |t: &str| {
            t.replace(
                "{urlMain}",
                merged.get("urlMain").and_then(Value::as_str).unwrap_or(""),
            )
            .replace(
                "{urlSubpath}",
                merged
                    .get("urlSubpath")
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            )
        };
        let Some(url) = merged.get("url").and_then(Value::as_str).map(subst) else {
            continue;
        };
        if !url.contains("{username}") {
            continue;
        }
        let check = match merged.get("checkType").and_then(Value::as_str) {
            Some("status_code") => CheckType::StatusCode,
            Some("response_url") => CheckType::ResponseUrl,
            _ => CheckType::Message,
        };
        let errors = merged
            .get("errors")
            .and_then(Value::as_object)
            .map(|o| {
                o.iter()
                    .filter_map(|(k, v)| v.as_str().map(|r| (k.clone(), r.to_string())))
                    .collect()
            })
            .unwrap_or_default();
        out.push(Site {
            name: name.clone(),
            url,
            probe_url: merged.get("urlProbe").and_then(Value::as_str).map(subst),
            check,
            presence: strings(&merged, "presenseStrs"),
            absence: strings(&merged, "absenceStrs"),
            errors,
            regex: merged
                .get("regexCheck")
                .and_then(Value::as_str)
                .map(str::to_string),
            tags: strings(&merged, "tags"),
            disabled: merged
                .get("disabled")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            protection: strings(&merged, "protection"),
            ignore403: merged
                .get("ignore403")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            method_supported: merged
                .get("requestMethod")
                .and_then(Value::as_str)
                .map_or(true, |m| m.eq_ignore_ascii_case("GET")),
            claimed: merged
                .get("usernameClaimed")
                .and_then(Value::as_str)
                .map(str::to_string),
            unclaimed: merged
                .get("usernameUnclaimed")
                .and_then(Value::as_str)
                .map(str::to_string),
        });
    }
    Ok(out)
}

/// Unreserved characters only (RFC 3986); everything else is percent-encoded, so a username can
/// never add path segments, query parameters or a new host to the template.
pub fn encode_username(u: &str) -> String {
    let mut s = String::with_capacity(u.len());
    for b in u.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            s.push(b as char);
        } else {
            s.push_str(&format!("%{b:02X}"));
        }
    }
    s
}

/// Why this site is not probed at all, or `None` when it is.
pub fn skip_reason(site: &Site, username: &str, include_disabled: bool) -> Option<String> {
    if site.disabled && !include_disabled {
        return Some("disabled in the database".into());
    }
    if !site.method_supported {
        return Some("needs a non-GET request".into());
    }
    if !site.protection.is_empty() {
        return Some(format!(
            "bot protection ({}); not bypassed",
            site.protection.join(", ")
        ));
    }
    if let Some(re) = &site.regex {
        match regex::Regex::new(re) {
            Ok(r) if !r.is_match(username) => {
                return Some("username is not valid for this site".into())
            }
            Err(_) => return Some("site's username pattern is not supported".into()),
            _ => {}
        }
    }
    None
}

pub fn probe_url(site: &Site, username: &str) -> String {
    site.probe_url
        .as_deref()
        .unwrap_or(&site.url)
        .replace("{username}", &encode_username(username))
}

fn trim_url(u: &str) -> &str {
    u.split('#').next().unwrap_or(u).trim_end_matches('/')
}

/// Decide from one probe. Stricter than the database's own convention in one place: a `message`
/// check also needs a non-error status (2xx, or 403 when `ignore403`), so an error page whose text
/// lacks the site's "not found" string is not reported as a profile.
pub fn decide(site: &Site, requested: &str, p: &Probe) -> Outcome {
    for (needle, reason) in &site.errors {
        if p.body.contains(needle.as_str()) {
            return Outcome::Unknown(reason.clone());
        }
    }
    if p.status == 429 {
        return Outcome::Unknown("rate limited".into());
    }
    let ok_status = (200..300).contains(&p.status) || (p.status == 403 && site.ignore403);
    match site.check {
        CheckType::StatusCode => {
            if ok_status {
                Outcome::Found
            } else if p.status >= 500 {
                Outcome::Unknown(format!("server error {}", p.status))
            } else {
                Outcome::NotFound
            }
        }
        CheckType::Message => {
            if p.status >= 500 {
                return Outcome::Unknown(format!("server error {}", p.status));
            }
            if site.absence.iter().any(|a| p.body.contains(a.as_str())) {
                return Outcome::NotFound;
            }
            let present = site.presence.is_empty()
                || site.presence.iter().any(|s| p.body.contains(s.as_str()));
            if ok_status && present {
                Outcome::Found
            } else {
                Outcome::NotFound
            }
        }
        CheckType::ResponseUrl => {
            if !ok_status {
                return Outcome::NotFound;
            }
            match &p.final_url {
                Some(f) if trim_url(f) == trim_url(requested) => Outcome::Found,
                Some(_) => Outcome::NotFound,
                None => Outcome::Unknown("the transport did not report the final URL".into()),
            }
        }
    }
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Finding {
    pub site: String,
    pub url: String,
    pub outcome: &'static str,
    pub reason: Option<String>,
    pub tags: Vec<String>,
    /// Public metadata read from the profile page, when asked for and the page was found.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile: Option<ProfileData>,
}

fn finding(site: &Site, url: String, o: Outcome) -> Finding {
    let (outcome, reason) = match o {
        Outcome::Found => ("found", None),
        Outcome::NotFound => ("not_found", None),
        Outcome::Unknown(r) => ("unknown", Some(r)),
    };
    Finding {
        site: site.name.clone(),
        url,
        outcome,
        reason,
        tags: site.tags.clone(),
        profile: None,
    }
}

/// Route for the probes: direct, or through an HTTP/HTTPS/SOCKS5 proxy such as a local Tor
/// (`socks5h://127.0.0.1:9050`). The proxy route cannot follow redirects or report the final URL,
/// so `response_url` entries and redirecting profiles come back `unknown` rather than guessed.
pub fn validate_proxy(p: &str) -> Result<(), String> {
    let scheme = p.split("://").next().unwrap_or("");
    if p.contains("://")
        && matches!(scheme, "http" | "https" | "socks5" | "socks5h")
        && p.len() > scheme.len() + 3
    {
        Ok(())
    } else {
        Err(format!("proxy must look like http://host:port, socks5://host:port or socks5h://host:port, got {p:?}"))
    }
}

/// Public metadata read from a profile page. Nothing here is fetched beyond the one page.
#[derive(Debug, Clone, Default, serde::Serialize, PartialEq, Eq)]
pub struct ProfileData {
    pub title: Option<String>,
    pub name: Option<String>,
    pub description: Option<String>,
    pub image: Option<String>,
    /// Links the profile itself declares for the same person (`rel="me"`, JSON-LD `sameAs`).
    /// Only these are followed by recursive search.
    pub declared_links: Vec<String>,
    /// Every other outbound link on the page (site footers, ads, the user's posts), capped. Shown
    /// in reports; never followed, because a site's own social links say nothing about the user.
    pub links: Vec<String>,
}

fn decode_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .trim()
        .to_string()
}

fn clip(s: String, n: usize) -> String {
    s.chars().take(n).collect()
}

fn host_of(url: &str) -> String {
    url.split("://")
        .nth(1)
        .unwrap_or("")
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .to_lowercase()
}

fn resolve_link(base: &str, href: &str) -> String {
    if href.starts_with("http://") || href.starts_with("https://") {
        href.to_string()
    } else if let Some(rest) = href.strip_prefix("//") {
        format!("https://{rest}")
    } else if href.starts_with('/') {
        match base.split_once("://") {
            Some((scheme, rest)) => format!(
                "{scheme}://{}{href}",
                rest.split(['/', '?', '#']).next().unwrap_or("")
            ),
            None => href.to_string(),
        }
    } else {
        href.to_string()
    }
}

/// Read public profile metadata from `html` (only the first 512 KiB is looked at).
pub fn extract_profile(html: &str, base: &str) -> ProfileData {
    use regex::Regex;
    let end = html
        .char_indices()
        .nth(512 * 1024)
        .map_or(html.len(), |(i, _)| i);
    let html = &html[..end];
    let meta = Regex::new(r#"(?is)<meta\s[^>]*>"#).expect("static regex");
    let attr = |tag: &str, name: &str| -> Option<String> {
        Regex::new(&format!(r#"(?is)\b{name}\s*=\s*("([^"]*)"|'([^']*)')"#))
            .ok()?
            .captures(tag)
            .map(|c| decode_entities(c.get(2).or_else(|| c.get(3)).map_or("", |m| m.as_str())))
    };
    let mut p = ProfileData::default();
    for m in meta.find_iter(html) {
        let tag = m.as_str();
        let key = attr(tag, "property")
            .or_else(|| attr(tag, "name"))
            .unwrap_or_default()
            .to_lowercase();
        let content = attr(tag, "content").filter(|c| !c.is_empty());
        match (key.as_str(), content) {
            ("og:title" | "twitter:title", Some(c)) if p.name.is_none() => {
                p.name = Some(clip(c, 200))
            }
            ("og:description" | "description" | "twitter:description", Some(c))
                if p.description.is_none() =>
            {
                p.description = Some(clip(c, 500))
            }
            ("og:image" | "twitter:image", Some(c)) if p.image.is_none() => {
                p.image = Some(resolve_link(base, &c))
            }
            _ => {}
        }
    }
    if let Some(c) = Regex::new(r"(?is)<title[^>]*>(.*?)</title>")
        .expect("static regex")
        .captures(html)
    {
        let t = decode_entities(&c[1]);
        if !t.is_empty() {
            p.title = Some(clip(t, 200));
        }
    }
    let mut links: Vec<String> = Vec::new();
    let ld = Regex::new(
        r#"(?is)<script[^>]*type\s*=\s*["']application/ld\+json["'][^>]*>(.*?)</script>"#,
    )
    .expect("static regex");
    for c in ld.captures_iter(html) {
        if let Ok(v) = serde_json::from_str::<Value>(c[1].trim()) {
            let nodes: Vec<&Value> = match v.get("@graph").and_then(Value::as_array) {
                Some(g) => g.iter().collect(),
                None => vec![&v],
            };
            for n in nodes {
                let n = n.get("mainEntity").unwrap_or(n);
                if let Some(name) = n.get("name").and_then(Value::as_str) {
                    p.name.get_or_insert_with(|| clip(name.to_string(), 200));
                }
                if let Some(d) = n.get("description").and_then(Value::as_str) {
                    p.description
                        .get_or_insert_with(|| clip(d.to_string(), 500));
                }
                match n.get("sameAs") {
                    Some(Value::Array(a)) => {
                        links.extend(a.iter().filter_map(|x| x.as_str()).map(str::to_string))
                    }
                    Some(Value::String(s)) => links.push(s.clone()),
                    _ => {}
                }
            }
        }
    }
    let anchor = Regex::new(r#"(?is)<a\s[^>]*>"#).expect("static regex");
    let host = host_of(base);
    let (mut rel_me, mut other) = (Vec::new(), Vec::new());
    for m in anchor.find_iter(html) {
        let tag = m.as_str();
        let Some(href) = attr(tag, "href") else {
            continue;
        };
        let url = resolve_link(base, &href);
        if !url.starts_with("http") {
            continue;
        }
        if attr(tag, "rel")
            .is_some_and(|r| r.split_whitespace().any(|x| x.eq_ignore_ascii_case("me")))
        {
            rel_me.push(url);
        } else if host_of(&url) != host {
            other.push(url);
        }
    }
    links.extend(rel_me);
    let mut seen = std::collections::BTreeSet::new();
    p.declared_links = links
        .into_iter()
        .filter(|l| l.starts_with("http") && seen.insert(l.trim_end_matches('/').to_string()))
        .take(100)
        .collect();
    p.links = other
        .into_iter()
        .filter(|l| seen.insert(l.trim_end_matches('/').to_string()))
        .take(100)
        .collect();
    p
}

/// A site's profile URL template as a matcher: given a link, which username does it name there?
pub struct SiteMatcher {
    pub site: String,
    re: regex::Regex,
}

/// Path segments that are pages of a site, not usernames.
const RESERVED: &[&str] = &[
    "login", "signin", "signup", "register", "about", "share", "intent", "home", "explore",
    "search", "settings", "help", "terms", "privacy", "tag", "tags", "hashtag", "static", "assets",
    "api", "user", "users", "profile", "i", "p", "u",
];

pub fn matchers(sites: &[Site]) -> Vec<SiteMatcher> {
    sites
        .iter()
        .filter(|s| s.url.matches("{username}").count() == 1)
        .filter_map(|s| {
            let (pre, post) = s.url.split_once("{username}")?;
            let pat = format!(
                "(?i)^{}([A-Za-z0-9._~-]{{2,40}}){}/?$",
                regex::escape(pre),
                regex::escape(post)
            );
            Some(SiteMatcher {
                site: s.name.clone(),
                re: regex::Regex::new(&pat).ok()?,
            })
        })
        .collect()
}

/// Usernames that `links` name on other sites: `(site, username)` pairs, de-duplicated.
pub fn discover(links: &[String], ms: &[SiteMatcher]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for l in links {
        let l = l.split(['#', '?']).next().unwrap_or(l);
        for m in ms {
            if let Some(c) = m.re.captures(l) {
                let name = c[1].to_string();
                if !RESERVED.contains(&name.to_lowercase().as_str())
                    && !out.contains(&(m.site.clone(), name.clone()))
                {
                    out.push((m.site.clone(), name));
                }
            }
        }
    }
    out
}

/// One edge of the discovery graph: `from` named `to` (a username on `site`).
#[derive(Debug, Clone, serde::Serialize, PartialEq, Eq)]
pub struct Edge {
    pub from_user: String,
    pub from_site: String,
    pub to_user: String,
    pub to_site: String,
}

fn csv_cell(s: &str) -> String {
    let guarded = if s.starts_with(['=', '+', '-', '@']) {
        format!("'{s}")
    } else {
        s.to_string()
    };
    format!("\"{}\"", guarded.replace('"', "\"\""))
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// `json`, `csv` or `html` report of a run. The HTML is self-contained and escapes every value;
/// CSV cells that start with a formula character are prefixed so a spreadsheet will not run them.
pub fn render_report(
    format: &str,
    username: &str,
    findings: &[Finding],
    edges: &[Edge],
) -> Result<String, String> {
    let found: Vec<&Finding> = findings.iter().filter(|f| f.outcome == "found").collect();
    match format {
        "json" => Ok(
            serde_json::json!({ "username": username, "findings": findings, "edges": edges })
                .to_string(),
        ),
        "csv" => {
            let mut out = String::from("site,url,outcome,reason,name,description,tags\n");
            for f in findings {
                let p = f.profile.clone().unwrap_or_default();
                out.push_str(
                    &[
                        csv_cell(&f.site),
                        csv_cell(&f.url),
                        csv_cell(f.outcome),
                        csv_cell(f.reason.as_deref().unwrap_or("")),
                        csv_cell(p.name.as_deref().unwrap_or("")),
                        csv_cell(p.description.as_deref().unwrap_or("")),
                        csv_cell(&f.tags.join(";")),
                    ]
                    .join(","),
                );
                out.push('\n');
            }
            Ok(out)
        }
        "html" => {
            let mut h = format!(
                "<!doctype html><meta charset=utf-8><title>webfold username report</title><style>body{{font:15px system-ui;margin:2rem auto;max-width:60rem;padding:0 1rem}}table{{border-collapse:collapse;width:100%}}td,th{{border-bottom:1px solid #ccc;padding:.4rem;text-align:left;vertical-align:top}}.note{{color:#555}}</style><h1>Accounts for <code>{}</code></h1><p class=note>{} sites checked, {} with a profile-like page. A hit means a page that looks like a profile exists at that URL, not that it belongs to a particular person.</p><table><tr><th>Site<th>Profile<th>Details",
                html_escape(username),
                findings.len(),
                found.len()
            );
            for f in &found {
                let p = f.profile.clone().unwrap_or_default();
                let detail = [p.name, p.description]
                    .into_iter()
                    .flatten()
                    .map(|x| html_escape(&x))
                    .collect::<Vec<_>>()
                    .join(" &middot; ");
                h.push_str(&format!(
                    "<tr><td>{}<td><a href=\"{}\" rel=\"noopener noreferrer\">{}</a><td>{}",
                    html_escape(&f.site),
                    html_escape(&f.url),
                    html_escape(&f.url),
                    detail
                ));
            }
            h.push_str("</table>");
            if !edges.is_empty() {
                h.push_str("<h2>Discovered links</h2><ul>");
                for e in edges {
                    h.push_str(&format!(
                        "<li>{} on {} named {} on {}",
                        html_escape(&e.from_user),
                        html_escape(&e.from_site),
                        html_escape(&e.to_user),
                        html_escape(&e.to_site)
                    ));
                }
                h.push_str("</ul>");
            }
            Ok(h)
        }
        other => Err(format!(
            "unknown report format {other:?}; use .json, .csv or .html"
        )),
    }
}

async fn fetch_probe(
    f: &crate::fetch::native::NativeFetcher,
    url: &str,
    timeout_ms: u64,
    proxy: Option<&str>,
) -> Result<Probe, String> {
    use crate::fetch::{FetchBackend, FetchOptions};
    let opts = FetchOptions {
        follow_redirects: true,
        max_redirects: 5,
        timeout_ms,
        proxy: proxy.map(str::to_string),
        ..Default::default()
    };
    let r = f.fetch_with_metadata(url, &opts).await?;
    Ok(Probe {
        status: r.response.status,
        final_url: r.effective_url,
        body: String::from_utf8_lossy(&r.response.body).into_owned(),
    })
}

/// A name no one should hold: the entry's own unclaimed username when it has one, otherwise a
/// long fixed-prefix token. Used only to catch entries that report a profile for any name.
pub fn control_username(site: &Site, username: &str) -> String {
    match &site.unclaimed {
        Some(u) if u != username => u.clone(),
        _ => "wfcontrol0zq9xk4vd7".to_string(),
    }
}

/// How a run probes.
#[derive(Debug, Clone)]
pub struct RunOptions {
    pub include_disabled: bool,
    /// Re-probe each hit with a control username and demote sites that report it too.
    pub control: bool,
    pub concurrency: usize,
    pub timeout_ms: u64,
    pub proxy: Option<String>,
    /// Read public profile metadata from each found page.
    pub extract: bool,
}

impl Default for RunOptions {
    fn default() -> Self {
        Self {
            include_disabled: false,
            control: true,
            concurrency: 20,
            timeout_ms: 10_000,
            proxy: None,
            extract: false,
        }
    }
}

/// Check `username` on every site, at most `opts.concurrency` at a time. With `opts.control`, a
/// site that reports `Found` is probed once more with a control username and demoted to `Unknown`
/// if it reports a profile there too: such an entry cannot tell present from absent today.
pub async fn run(sites: Vec<Site>, username: &str, opts: &RunOptions) -> Vec<Finding> {
    use crate::fetch::native::NativeFetcher;
    use std::sync::Arc;
    let fetcher = Arc::new(NativeFetcher::new());
    let gate = Arc::new(tokio::sync::Semaphore::new(opts.concurrency.max(1)));
    let mut tasks = Vec::new();
    let mut out = Vec::new();
    for site in sites {
        let url = probe_url(&site, username);
        if let Some(reason) = skip_reason(&site, username, opts.include_disabled) {
            out.push(finding(&site, url, Outcome::Unknown(reason)));
            continue;
        }
        let (fetcher, gate, opts) = (fetcher.clone(), gate.clone(), opts.clone());
        let uname = username.to_string();
        tasks.push(tokio::spawn(async move {
            let _permit = gate.acquire_owned().await.ok();
            let proxy = opts.proxy.as_deref();
            let mut profile = None;
            let mut o = match fetch_probe(&fetcher, &url, opts.timeout_ms, proxy).await {
                Ok(p) => {
                    let o = decide(&site, &url, &p);
                    if opts.extract && o == Outcome::Found {
                        profile = Some(extract_profile(
                            &p.body,
                            p.final_url.as_deref().unwrap_or(&url),
                        ));
                    }
                    o
                }
                Err(e) => Outcome::Unknown(format!("fetch failed: {e}")),
            };
            if opts.control && o == Outcome::Found {
                let name = control_username(&site, &uname);
                if skip_reason(&site, &name, true).is_none() {
                    let curl = probe_url(&site, &name);
                    if let Ok(p) = fetch_probe(&fetcher, &curl, opts.timeout_ms, proxy).await {
                        if decide(&site, &curl, &p) == Outcome::Found {
                            o = Outcome::Unknown(
                                "control username is also reported as found".into(),
                            );
                            profile = None;
                        }
                    }
                }
            }
            let mut f = finding(&site, url, o);
            f.profile = profile;
            f
        }));
    }
    for t in tasks {
        if let Ok(f) = t.await {
            out.push(f);
        }
    }
    out
}

/// Breadth-first search from `seed`: every found profile's declared links are matched against the
/// other sites' URL templates, and any username they name is checked in turn, up to `depth` hops
/// and `max_names` usernames in total. Returns the findings per username and the discovery edges.
/// Usernames come only from links a profile itself publishes, never from guessing, and are
/// matched case-insensitively so a name is checked once.
pub async fn explore(
    sites: Vec<Site>,
    seed: &str,
    opts: &RunOptions,
    depth: usize,
    max_names: usize,
) -> (Vec<(String, Vec<Finding>)>, Vec<Edge>) {
    let ms = matchers(&sites);
    let mut opts = opts.clone();
    opts.extract = true;
    let mut queue = vec![(seed.to_string(), 0usize)];
    let mut seen = std::collections::BTreeSet::from([seed.to_lowercase()]);
    let mut results = Vec::new();
    let mut edges = Vec::new();
    while let Some((name, d)) = (!queue.is_empty()).then(|| queue.remove(0)) {
        let findings = run(sites.clone(), &name, &opts).await;
        if d < depth {
            for f in findings.iter().filter(|f| f.outcome == "found") {
                let Some(p) = &f.profile else { continue };
                for (to_site, to_user) in discover(&p.declared_links, &ms) {
                    if to_site == f.site && to_user.eq_ignore_ascii_case(&name) {
                        continue;
                    }
                    edges.push(Edge {
                        from_user: name.clone(),
                        from_site: f.site.clone(),
                        to_user: to_user.clone(),
                        to_site: to_site.clone(),
                    });
                    if seen.len() < max_names && seen.insert(to_user.to_lowercase()) {
                        queue.push((to_user, d + 1));
                    }
                }
            }
        }
        results.push((name, findings));
    }
    (results, edges)
}

/// Names listed as `unreliable` in a saved self-check summary (`username-selfcheck-*.json`, kept in webfold-ai/webfold-marketing under `data/`):
/// entries that failed to tell their claimed from their unclaimed username. Excluding them trades
/// coverage for fewer false negatives and positives.
pub fn parse_quarantine(json: &str) -> Result<std::collections::BTreeSet<String>, String> {
    let v: Value =
        serde_json::from_str(json).map_err(|e| format!("quarantine file is not JSON: {e}"))?;
    let list = v
        .get("unreliable")
        .and_then(Value::as_array)
        .ok_or("quarantine file has no \"unreliable\" array")?;
    Ok(list
        .iter()
        .filter_map(|x| x.as_str().map(str::to_string))
        .collect())
}

/// What probing a site's own claimed and unclaimed usernames showed.
#[derive(Debug, Clone, serde::Serialize, PartialEq, Eq)]
pub struct SelfCheck {
    /// Outcome for the username known to exist: anything but `found` is a false negative.
    pub claimed: String,
    /// Outcome for the username known not to exist: `found` is a false positive.
    pub unclaimed: String,
    /// Both answers are right: the entry tells present from absent today.
    pub reliable: bool,
}

fn label(o: &Outcome) -> String {
    match o {
        Outcome::Found => "found".into(),
        Outcome::NotFound => "not_found".into(),
        Outcome::Unknown(r) => format!("unknown: {r}"),
    }
}

/// Probe a site's own claimed (must be found) and unclaimed (must be missing) usernames.
pub async fn self_check(
    site: &Site,
    timeout_ms: u64,
    proxy: Option<&str>,
) -> Result<SelfCheck, String> {
    use crate::fetch::native::NativeFetcher;
    let (Some(c), Some(u)) = (&site.claimed, &site.unclaimed) else {
        return Err("entry has no claimed/unclaimed pair".into());
    };
    if let Some(r) = skip_reason(site, c, false) {
        return Err(r);
    }
    let f = NativeFetcher::new();
    let (cu, uu) = (probe_url(site, c), probe_url(site, u));
    let co = match fetch_probe(&f, &cu, timeout_ms, proxy).await {
        Ok(p) => decide(site, &cu, &p),
        Err(e) => Outcome::Unknown(format!("fetch failed: {e}")),
    };
    let uo = match fetch_probe(&f, &uu, timeout_ms, proxy).await {
        Ok(p) => decide(site, &uu, &p),
        Err(e) => Outcome::Unknown(format!("fetch failed: {e}")),
    };
    Ok(SelfCheck {
        reliable: co == Outcome::Found && uo == Outcome::NotFound,
        claimed: label(&co),
        unclaimed: label(&uo),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DB: &str = r#"{
      "engines": {"Forum": {"name":"Forum","site":{"checkType":"message","absenceStrs":["No such member"],"url":"{urlMain}{urlSubpath}/members/?username={username}"}}},
      "sites": {
        "Plain": {"url":"https://plain.test/{username}","urlMain":"https://plain.test","checkType":"status_code","tags":["coding"],"usernameClaimed":"alex","usernameUnclaimed":"zzzz"},
        "Msg": {"url":"https://msg.test/u/{username}","checkType":"message","presenseStrs":["profile-card"],"absenceStrs":["not found"],"errors":{"captcha":"Captcha"}},
        "Redir": {"url":"https://r.test/{username}","checkType":"response_url"},
        "Boards": {"engine":"Forum","urlMain":"https://boards.test","urlSubpath":"/forum"},
        "Prot": {"url":"https://p.test/{username}","protection":["cf_js_challenge"]},
        "Post": {"url":"https://q.test/{username}","requestMethod":"POST"},
        "Digits": {"url":"https://d.test/{username}","regexCheck":"^[0-9]+$"},
        "NoTemplate": {"url":"https://nt.test/fixed"}
      }}"#;

    fn site(name: &str) -> Site {
        parse_db(DB)
            .unwrap()
            .into_iter()
            .find(|s| s.name == name)
            .unwrap()
    }
    fn probe(status: u16, final_url: Option<&str>, body: &str) -> Probe {
        Probe {
            status,
            final_url: final_url.map(str::to_string),
            body: body.into(),
        }
    }

    #[test]
    fn parse_merges_engine_templates_and_drops_entries_without_a_username_slot() {
        let all = parse_db(DB).unwrap();
        assert!(all.iter().all(|s| s.name != "NoTemplate"));
        let b = site("Boards");
        assert_eq!(
            b.url,
            "https://boards.test/forum/members/?username={username}"
        );
        assert_eq!(b.check, CheckType::Message);
        assert_eq!(b.absence, vec!["No such member".to_string()]);
        assert!(parse_db("not json").is_err());
        assert!(parse_db("{}").is_err());
    }

    #[test]
    fn username_cannot_escape_its_slot() {
        assert_eq!(encode_username("a.b-c_d~e"), "a.b-c_d~e");
        assert_eq!(
            encode_username("x/../y?z=1#w@h"),
            "x%2F..%2Fy%3Fz%3D1%23w%40h"
        );
        assert_eq!(
            probe_url(&site("Plain"), "bad name/"),
            "https://plain.test/bad%20name%2F"
        );
    }

    #[test]
    fn status_code_check() {
        let s = site("Plain");
        assert_eq!(decide(&s, "u", &probe(200, None, "")), Outcome::Found);
        assert_eq!(decide(&s, "u", &probe(404, None, "")), Outcome::NotFound);
        assert!(matches!(
            decide(&s, "u", &probe(503, None, "")),
            Outcome::Unknown(_)
        ));
        assert!(matches!(
            decide(&s, "u", &probe(429, None, "")),
            Outcome::Unknown(_)
        ));
    }

    #[test]
    fn message_check_needs_presence_no_absence_and_a_good_status() {
        let s = site("Msg");
        assert_eq!(
            decide(&s, "u", &probe(200, None, "<div class=profile-card>")),
            Outcome::Found
        );
        assert_eq!(
            decide(&s, "u", &probe(200, None, "profile-card ... not found")),
            Outcome::NotFound,
            "absence wins"
        );
        assert_eq!(
            decide(&s, "u", &probe(200, None, "nothing")),
            Outcome::NotFound,
            "presence string required"
        );
        assert_eq!(
            decide(&s, "u", &probe(404, None, "profile-card")),
            Outcome::NotFound,
            "an error status is not a profile"
        );
        assert_eq!(
            decide(&s, "u", &probe(200, None, "captcha profile-card")),
            Outcome::Unknown("Captcha".into())
        );
    }

    #[test]
    fn response_url_check_needs_no_redirect() {
        let s = site("Redir");
        assert_eq!(
            decide(
                &s,
                "https://r.test/al",
                &probe(200, Some("https://r.test/al/"), "")
            ),
            Outcome::Found
        );
        assert_eq!(
            decide(
                &s,
                "https://r.test/al",
                &probe(200, Some("https://r.test/login"), "")
            ),
            Outcome::NotFound
        );
        assert!(matches!(
            decide(&s, "https://r.test/al", &probe(200, None, "")),
            Outcome::Unknown(_)
        ));
    }

    #[test]
    fn control_username_is_never_the_one_being_checked() {
        let s = site("Plain"); // unclaimed = zzzz
        assert_eq!(control_username(&s, "alex"), "zzzz");
        assert_ne!(control_username(&s, "zzzz"), "zzzz");
        assert!(control_username(&site("Msg"), "alex").starts_with("wfcontrol"));
    }

    #[test]
    fn protected_unsupported_disabled_and_invalid_names_are_skipped_not_probed() {
        assert!(skip_reason(&site("Prot"), "al", false)
            .unwrap()
            .contains("not bypassed"));
        assert!(skip_reason(&site("Post"), "al", false).is_some());
        assert!(skip_reason(&site("Digits"), "alex", false).is_some());
        assert!(skip_reason(&site("Digits"), "123", false).is_none());
        let mut d = site("Plain");
        d.disabled = true;
        assert!(skip_reason(&d, "al", false).is_some());
        assert!(skip_reason(&d, "al", true).is_none());
    }

    const PAGE: &str = r#"<html><head><title>Alex Example (@alex) &amp; friends</title>
      <meta property="og:title" content="Alex Example">
      <meta name="description" content="Writes about &quot;compilers&quot;">
      <meta property="og:image" content="/img/alex.png">
      <script type="application/ld+json">{"@type":"Person","name":"Alex E.","sameAs":["https://github.com/alexex","https://example.org/blog"]}</script></head>
      <body><a rel="me noopener" href="https://mastodon.example/@alexm">fedi</a>
      <a href="/local/page">local</a> <a href="https://other.test/x">other</a> <a href="javascript:void(0)">js</a></body></html>"#;

    #[test]
    fn profile_metadata_and_declared_links_are_extracted() {
        let p = extract_profile(PAGE, "https://site.test/u/alex");
        assert_eq!(p.name.as_deref(), Some("Alex Example"));
        assert_eq!(p.description.as_deref(), Some("Writes about \"compilers\""));
        assert_eq!(p.image.as_deref(), Some("https://site.test/img/alex.png"));
        assert!(p.title.as_deref().unwrap().contains("& friends"));
        // declared: JSON-LD sameAs first, then rel=me; other outbound links are kept apart
        assert_eq!(p.declared_links[0], "https://github.com/alexex");
        assert!(p
            .declared_links
            .contains(&"https://mastodon.example/@alexm".to_string()));
        assert!(!p
            .declared_links
            .contains(&"https://other.test/x".to_string()));
        assert_eq!(p.links, vec!["https://other.test/x".to_string()]);
        assert!(p
            .declared_links
            .iter()
            .chain(&p.links)
            .all(|l| l.starts_with("http") && !l.contains("site.test")));
    }

    #[test]
    fn discovery_names_users_on_other_sites_and_skips_site_pages() {
        let db = r#"{"sites":{
          "GitHub":{"url":"https://github.com/{username}","checkType":"status_code"},
          "Mastodon Example":{"url":"https://mastodon.example/@{username}","checkType":"status_code"},
          "Q":{"url":"https://q.test/search?u={username}","checkType":"status_code"}}}"#;
        let ms = matchers(&parse_db(db).unwrap());
        let links = vec![
            "https://github.com/alexex".to_string(),
            "https://github.com/login".to_string(),
            "https://mastodon.example/@alexm?ref=x".to_string(),
            "https://github.com/alexex/repo".to_string(),
            "https://elsewhere.test/alexex".to_string(),
        ];
        let d = discover(&links, &ms);
        assert_eq!(
            d,
            vec![
                ("GitHub".to_string(), "alexex".to_string()),
                ("Mastodon Example".to_string(), "alexm".to_string())
            ]
        );
    }

    #[test]
    fn reports_escape_html_and_defuse_spreadsheet_formulas() {
        let f = Finding {
            site: "<b>x</b>".into(),
            url: "https://a.test/\"><script>".into(),
            outcome: "found",
            reason: None,
            tags: vec!["t".into()],
            profile: Some(ProfileData {
                name: Some("=HYPERLINK(\"http://evil\")".into()),
                ..Default::default()
            }),
        };
        let html = render_report("html", "u<s>", &[f.clone()], &[]).unwrap();
        assert!(
            !html.contains("<script>") && !html.contains("<b>x") && html.contains("&lt;b&gt;x")
        );
        let csv = render_report("csv", "u", &[f.clone()], &[]).unwrap();
        assert!(csv.contains("\"'=HYPERLINK"), "{csv}");
        let json: Value =
            serde_json::from_str(&render_report("json", "u", &[f], &[]).unwrap()).unwrap();
        assert_eq!(json["findings"][0]["outcome"], "found");
        assert!(render_report("pdf", "u", &[], &[]).is_err());
    }

    #[test]
    fn quarantine_lists_are_read_and_bad_files_refused() {
        let q = parse_quarantine(r#"{"checked":"x","unreliable":["A","B"]}"#).unwrap();
        assert!(q.contains("A") && q.contains("B") && q.len() == 2);
        assert!(parse_quarantine("{}").is_err() && parse_quarantine("nope").is_err());
    }

    #[test]
    fn proxy_schemes_are_checked() {
        for ok in [
            "socks5h://127.0.0.1:9050",
            "socks5://h:1",
            "http://p:8080",
            "https://p:8443",
        ] {
            assert!(validate_proxy(ok).is_ok(), "{ok}");
        }
        for bad in [
            "127.0.0.1:9050",
            "ftp://h:1",
            "socks5://",
            "file:///etc/passwd",
        ] {
            assert!(validate_proxy(bad).is_err(), "{bad}");
        }
    }
}
