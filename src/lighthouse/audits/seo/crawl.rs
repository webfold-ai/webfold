//! Crawl and indexing audits: `is-crawlable`, `robots-txt` and `http-status-code`.
//!
//! `is-crawlable` follows the source's bot loop: the page is blocked for a bot when a robots meta
//! tag (the bot's own name, else `robots`), an `X-Robots-Tag` header or robots.txt blocks it. The
//! page fails only when every bot in the list is blocked, as in `is-crawlable.js`.

use serde_json::{json, Value};

use super::robots::{validate, Rules};
use crate::lighthouse::artifacts::{Artifacts, FetchedText, MetaElement};
use crate::lighthouse::artifacts::facts;
use crate::lighthouse::audits::best_practices::common::{
    base, error, fact_gap, header_values, not_applicable, scored, table,
};
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

/// The user agents a page must be blocked for, in source order. `None` is the generic agent.
const BOT_AGENTS: [Option<&str>; 5] = [
    None,
    Some("Googlebot"),
    Some("bingbot"),
    Some("DuckDuckBot"),
    Some("archive.org_bot"),
];

/// The robots meta and header values that block indexing.
const BLOCKLIST: &[&str] = &["noindex", "none"];

/// One directive that blocks a bot, with where it was found.
#[derive(Debug, Clone, PartialEq)]
enum Blocker {
    Meta {
        selector: String,
        snippet: String,
    },
    Header(String),
    /// The robots.txt file and the 1-based line of the rule that blocks.
    Robots {
        url: String,
        line: usize,
    },
}

pub fn is_crawlable(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "is-crawlable",
        ScoreDisplayMode::Binary,
        "Page is not blocked from indexing",
        "Search engines can include the page in results: a robots meta tag, an X-Robots-Tag header or robots.txt does not block every known crawler.",
    );
    if let Some(reason) = fact_gap(cx.artifacts, &[facts::ROBOTS_REQUEST]) {
        return error(out, reason);
    }
    if robots_not_requested(&cx.artifacts.robots_txt) {
        return error(out, "robots.txt was not requested".to_string());
    }
    if let Some(reason) = fact_gap(cx.artifacts, &[]) {
        return error(out, reason);
    }
    let Some(page) = page_url(cx.artifacts) else {
        return error(
            out,
            "not gathered: the main document URL is absent or invalid".to_string(),
        );
    };
    let Ok(robots_url) = page.join("/robots.txt") else {
        return error(
            out,
            "the robots.txt URL cannot be formed from the page URL".to_string(),
        );
    };
    let robots_url = robots_url.to_string();
    let rules = cx
        .artifacts
        .robots_txt
        .content
        .as_deref()
        .filter(|c| !c.is_empty())
        .map(Rules::parse);
    let path = path_and_query(&page);
    let mut blocked = Vec::new();
    let mut generic = Vec::new();
    for agent in BOT_AGENTS {
        let blockers = blocking_directives(cx.artifacts, agent, &path, rules.as_ref(), &robots_url);
        if !blockers.is_empty() {
            blocked.push(agent);
        }
        if agent.is_none() {
            generic.extend(blockers);
        }
    }
    let all_blocked = blocked.len() == BOT_AGENTS.len();
    if !all_blocked && !blocked.is_empty() {
        let names: Vec<&str> = blocked.iter().flatten().copied().collect();
        out.warnings.push(format!(
            "These bot user agents are blocked from crawling: {}. The audit still passes because at least one bot is allowed.",
            names.join(", ")
        ));
    }
    // The generic directives are listed only when the page fails, as the source does.
    let items: Vec<Value> = if all_blocked {
        generic.iter().map(blocker_item).collect()
    } else {
        Vec::new()
    };
    out.details = Some(table(
        &[("source", "code", "Blocking directive source")],
        items,
    ));
    scored(out, if all_blocked { 0.0 } else { 1.0 })
}

/// The directives that block `agent` (`None` for the generic agent), in the source's order:
/// the meta tag, the headers, then robots.txt.
fn blocking_directives(
    artifacts: &Artifacts,
    agent: Option<&str>,
    path: &str,
    rules: Option<&Rules>,
    robots_url: &str,
) -> Vec<Blocker> {
    let mut found = Vec::new();
    if let Some(meta) = meta_for(&artifacts.meta_elements, agent) {
        let content = meta.content.as_deref().unwrap_or("");
        if has_blocking_directive(content) {
            found.push(Blocker::Meta {
                selector: meta.selector.clone(),
                snippet: format!(
                    "<meta name=\"{}\" content=\"{content}\" />",
                    meta.name.as_deref().unwrap_or("")
                ),
            });
        }
    }
    for value in header_values(&artifacts.main_document_headers, "x-robots-tag") {
        // A header prefixed with another agent's name applies to that agent only.
        if let Some(directive_agent) = agent_from_directives(value) {
            if agent != Some(directive_agent.as_str()) {
                continue;
            }
        }
        let mut without_prefix = value.trim().to_string();
        if let Some(name) = agent {
            let prefix = format!("{name}:");
            if value.starts_with(&prefix) {
                without_prefix = value.replacen(&prefix, "", 1);
            }
        }
        if has_blocking_directive(&without_prefix) {
            found.push(Blocker::Header(format!("X-Robots-Tag: {value}")));
        }
    }
    if let Some(rules) = rules {
        let (allowed, line) = rules.decide(path, agent);
        if !allowed {
            found.push(Blocker::Robots {
                url: robots_url.to_string(),
                line: line.unwrap_or(1),
            });
        }
    }
    found
}

/// The meta tag that applies to `agent`: one named for the agent, else the generic `robots` tag.
fn meta_for<'a>(metas: &'a [MetaElement], agent: Option<&str>) -> Option<&'a MetaElement> {
    let named = agent.and_then(|name| {
        let lower = name.to_lowercase();
        metas
            .iter()
            .find(|m| m.name.as_deref() == Some(lower.as_str()))
    });
    named.or_else(|| metas.iter().find(|m| m.name.as_deref() == Some("robots")))
}

/// The agent a header value names before its first colon, when there is one and no comma comes
/// first. `unavailable_after:` is a directive, not an agent.
fn agent_from_directives(value: &str) -> Option<String> {
    let colon = value.find(':')?;
    let name = &value[..colon];
    if name.is_empty() || name.contains(',') || name.to_lowercase() == "unavailable_after" {
        return None;
    }
    Some(name.to_string())
}

/// Whether a comma-separated robots directive list blocks indexing.
fn has_blocking_directive(directives: &str) -> bool {
    directives
        .split(',')
        .map(|d| d.trim().to_lowercase())
        .any(|d| BLOCKLIST.contains(&d.as_str()) || is_unavailable(&d))
}

/// `unavailable_after: <date>` in the past. An unreadable date does not block.
fn is_unavailable(directive: &str) -> bool {
    let parts: Vec<&str> = directive.split(':').collect();
    if parts.len() <= 1 || parts[0] != "unavailable_after" {
        return false;
    }
    match parse_date_millis(&parts[1..].join(":")) {
        Some(when) => when < chrono::Utc::now().timestamp_millis(),
        None => false,
    }
}

/// A date in one of the forms a robots header uses (RFC 2822, RFC 3339 or `YYYY-MM-DD`), as
/// milliseconds since the epoch. Other forms that `Date.parse` accepts are not read here.
fn parse_date_millis(text: &str) -> Option<i64> {
    let text = text.trim();
    if let Ok(dt) = chrono::DateTime::parse_from_rfc2822(text) {
        return Some(dt.timestamp_millis());
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(text) {
        return Some(dt.timestamp_millis());
    }
    let day = chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()?;
    Some(day.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis())
}

fn blocker_item(blocker: &Blocker) -> Value {
    match blocker {
        Blocker::Meta { selector, snippet } => {
            json!({"source": {"type": "node", "selector": selector, "snippet": snippet}})
        }
        Blocker::Header(text) => json!({"source": text}),
        Blocker::Robots { url, line } => json!({"source": {
            "type": "source-location",
            "url": url,
            "urlProvider": "network",
            "line": line.saturating_sub(1),
            "column": 0,
        }}),
    }
}

/// The page URL the robots rules apply to.
fn page_url(artifacts: &Artifacts) -> Option<url::Url> {
    let raw = artifacts.url.main_document_url.as_str();
    if raw.is_empty() {
        return None;
    }
    url::Url::parse(raw).ok()
}

/// The path and query of `url`, as robots rules are matched against them.
fn path_and_query(url: &url::Url) -> String {
    match url.query() {
        Some(q) => format!("{}?{q}", url.path()),
        None => url.path().to_string(),
    }
}

/// robots.txt that no step fetched: no status, no error and no content.
fn robots_not_requested(robots: &FetchedText) -> bool {
    robots.status == 0 && robots.error.is_none() && robots.content.is_none()
}

pub fn robots_txt(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "robots-txt",
        ScoreDisplayMode::Binary,
        "robots.txt is valid",
        "The robots.txt file is served and every line follows the rules a crawler reads, so crawlers can tell what the site allows.",
    );
    if let Some(reason) = fact_gap(cx.artifacts, &[facts::ROBOTS_REQUEST]) {
        return error(out, reason);
    }
    let robots = &cx.artifacts.robots_txt;
    if robots_not_requested(robots) {
        return error(out, "robots.txt was not requested".to_string());
    }
    if robots.status >= 500 || robots.status == 429 {
        out.display_value = Some(format!(
            "Request for robots.txt returned HTTP status: {}",
            robots.status
        ));
        return scored(out, 0.0);
    }
    if robots.status >= 400 || robots.content.as_deref() == Some("") {
        return not_applicable(out);
    }
    if let Some(err) = &robots.error {
        out.display_value = Some(format!("Fetch of robots.txt failed: {err}"));
        return scored(out, 0.0);
    }
    // A status of 0 with no content is a request that did not answer.
    let content = match (robots.status, robots.content.as_deref()) {
        (0, _) | (_, None) => {
            out.display_value = Some("Fetch of robots.txt failed".to_string());
            return scored(out, 0.0);
        }
        (_, Some(content)) => content,
    };
    let problems = validate(content);
    if !problems.is_empty() {
        let count = problems.len();
        out.display_value = Some(if count == 1 {
            "1 error found".to_string()
        } else {
            format!("{count} errors found")
        });
        let items: Vec<Value> = problems
            .iter()
            .map(|p| {
                json!({
                    "index": p.line_no.to_string(),
                    "line": p.line,
                    "message": p.message,
                })
            })
            .collect();
        out.details = Some(table(
            &[
                ("index", "text", "Line #"),
                ("line", "code", "Content"),
                ("message", "code", "Error"),
            ],
            items,
        ));
    }
    scored(out, if problems.is_empty() { 1.0 } else { 0.0 })
}

pub fn http_status_code(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "http-status-code",
        ScoreDisplayMode::Binary,
        "Page has a successful HTTP status code",
        "The page answers with a status outside the 4xx and 5xx range, so search engines can index it.",
    );
    let status = cx.artifacts.main_document_status;
    if status == 0 {
        return error(
            out,
            "not gathered: the main document has no HTTP status".to_string(),
        );
    }
    if (400..=599).contains(&status) {
        out.display_value = Some(status.to_string());
        return scored(out, 0.0);
    }
    scored(out, 1.0)
}
