//! Engines that answer with JSON or Atom instead of an HTML results page.
//!
//! These have documented, stable response shapes, so they need no CSS selectors and no bot
//! evasion, but each has its own rate limits (Wikimedia and OpenAlex need a descriptive user
//! agent and a contact address; a shared network address can exhaust a free budget). Every
//! parser here returns the same engine-neutral [`SerpResponse`] as the HTML engines, so a
//! refused request is `blocked`, not `empty`.
//!
//! The descriptive agent Wikimedia asks for is sent (`webfold/<version> (+repo; mailto:$WEBFOLD_CONTACT)`), now that
//! the direct transport sends a caller's `User-Agent`; `WEBFOLD_CONTACT=you@example.org` also adds a `mailto` to the
//! OpenAlex and Crossref requests (their polite pool).
//!
//! Verified against live responses saved under `tests/fixtures/serp/`: arXiv, Hacker News
//! (Algolia), Crossref and Wikipedia. OpenAlex is written against its documented schema and tested
//! with a fixture built from those docs; its live responses were rate-limited (shared daily budget)
//! from the network this was developed on, so it is not live-verified.

use crate::serp::{SerpResponse, SerpRow};
use serde_json::Value;

/// Engines this module serves.
pub const API_ENGINES: &[&str] = &["wikipedia", "openalex", "arxiv", "hn", "crossref"];

pub fn is_api(engine: &str) -> bool {
    API_ENGINES.contains(&engine.to_ascii_lowercase().as_str())
}

/// Request URL for `engine`; `q` is already percent-encoded.
pub fn api_url(engine: &str, q: &str, count: usize) -> Option<String> {
    let n = count.clamp(1, 50);
    let contact = std::env::var("WEBFOLD_CONTACT")
        .ok()
        .filter(|c| c.contains('@'));
    let mailto = contact.map(|c| format!("&mailto={c}")).unwrap_or_default();
    Some(match engine.to_ascii_lowercase().as_str() {
        "wikipedia" => format!("https://en.wikipedia.org/w/api.php?action=query&list=search&srsearch={q}&format=json&srlimit={n}"),
        "openalex" => format!("https://api.openalex.org/works?search={q}&per-page={n}{mailto}"),
        "arxiv" => format!("https://export.arxiv.org/api/query?search_query=all:{q}&max_results={n}"),
        "hn" => format!("https://hn.algolia.com/api/v1/search?query={q}&hitsPerPage={n}&tags=story"),
        "crossref" => format!("https://api.crossref.org/works?query={q}&rows={n}{mailto}"),
        _ => return None,
    })
}

fn response(
    engine: &str,
    classification: &str,
    error: Option<String>,
    rows: Vec<(String, String, String)>,
) -> SerpResponse {
    let results = rows
        .into_iter()
        .enumerate()
        .map(|(i, (url, title, snippet))| SerpRow {
            rank: i + 1,
            absolute_rank: i + 1,
            url,
            title,
            snippet,
            ad: false,
        })
        .collect();
    SerpResponse {
        engine: engine.to_ascii_lowercase(),
        classification: classification.into(),
        error,
        results,
    }
}

fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&quot;", "\"")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&#39;", "'")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn first<'a>(v: &'a Value, path: &str) -> Option<&'a str> {
    v.pointer(path).and_then(Value::as_str)
}

/// Parse one API response. `status` is the HTTP status; 4xx/5xx is `blocked`, not `empty`.
pub fn normalize_api(engine: &str, status: u16, body: &str) -> SerpResponse {
    let name = engine.to_ascii_lowercase();
    if matches!(status, 401 | 403 | 429 | 503) || status >= 500 {
        return response(&name, "blocked", Some(format!("HTTP {status}")), vec![]);
    }
    let rows = match name.as_str() {
        "arxiv" => parse_arxiv(body),
        _ => match serde_json::from_str::<Value>(body) {
            Ok(v) => match name.as_str() {
                "wikipedia" => parse_wikipedia(&v),
                "openalex" => parse_openalex(&v),
                "hn" => parse_hn(&v),
                "crossref" => parse_crossref(&v),
                _ => {
                    return response(
                        &name,
                        "empty",
                        Some(format!("unsupported API engine: {name}")),
                        vec![],
                    )
                }
            },
            Err(e) => {
                return response(
                    &name,
                    "blocked",
                    Some(format!("response is not JSON: {e}")),
                    vec![],
                )
            }
        },
    };
    let classification = if rows.is_empty() { "empty" } else { "results" };
    response(&name, classification, None, rows)
}

fn parse_wikipedia(v: &Value) -> Vec<(String, String, String)> {
    v.pointer("/query/search")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|h| {
                    let title = h.get("title")?.as_str()?;
                    let url = format!("https://en.wikipedia.org/wiki/{}", title.replace(' ', "_"));
                    Some((
                        url,
                        title.to_string(),
                        strip_tags(h.get("snippet").and_then(Value::as_str).unwrap_or("")),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_openalex(v: &Value) -> Vec<(String, String, String)> {
    v.get("results")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|w| {
                    let title = w
                        .get("display_name")
                        .and_then(Value::as_str)
                        .or_else(|| w.get("title").and_then(Value::as_str))?;
                    let url = w
                        .get("doi")
                        .and_then(Value::as_str)
                        .or_else(|| first(w, "/primary_location/landing_page_url"))
                        .or_else(|| w.get("id").and_then(Value::as_str))?;
                    let year = w
                        .get("publication_year")
                        .and_then(Value::as_i64)
                        .map(|y| y.to_string())
                        .unwrap_or_default();
                    let venue = first(w, "/primary_location/source/display_name").unwrap_or("");
                    Some((
                        url.to_string(),
                        title.to_string(),
                        format!("{year} {venue}").trim().to_string(),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_hn(v: &Value) -> Vec<(String, String, String)> {
    v.get("hits")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|h| {
                    let title = h.get("title").and_then(Value::as_str)?;
                    let id = h.get("objectID").and_then(Value::as_str)?;
                    let url = h
                        .get("url")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .unwrap_or_else(|| format!("https://news.ycombinator.com/item?id={id}"));
                    let points = h.get("points").and_then(Value::as_i64).unwrap_or(0);
                    let comments = h.get("num_comments").and_then(Value::as_i64).unwrap_or(0);
                    Some((
                        url,
                        title.to_string(),
                        format!("{points} points, {comments} comments on Hacker News"),
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn parse_crossref(v: &Value) -> Vec<(String, String, String)> {
    v.pointer("/message/items")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|w| {
                    let title = w.pointer("/title/0").and_then(Value::as_str)?;
                    let url = w.get("URL").and_then(Value::as_str)?;
                    let venue = w
                        .pointer("/container-title/0")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let abs = strip_tags(w.get("abstract").and_then(Value::as_str).unwrap_or(""));
                    Some((
                        url.to_string(),
                        strip_tags(title),
                        if abs.is_empty() {
                            venue.to_string()
                        } else {
                            abs
                        },
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// arXiv's Atom feed. Entries are flat and its tags are not nested in ways that need a full XML
/// parser: split on `<entry>` and read the first `<id>`, `<title>` and `<summary>` of each.
fn parse_arxiv(body: &str) -> Vec<(String, String, String)> {
    fn tag<'a>(s: &'a str, name: &str) -> Option<&'a str> {
        let open = format!("<{name}>");
        let close = format!("</{name}>");
        let a = s.find(&open)? + open.len();
        let b = s[a..].find(&close)? + a;
        Some(&s[a..b])
    }
    body.split("<entry>")
        .skip(1)
        .filter_map(|e| {
            let id = tag(e, "id")?.trim();
            let title = strip_tags(tag(e, "title")?);
            let summary = strip_tags(tag(e, "summary").unwrap_or(""));
            Some((
                id.replace("http://arxiv.org/", "https://arxiv.org/"),
                title,
                summary,
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(format!(
            "{}/tests/fixtures/serp/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap()
    }

    #[test]
    fn arxiv_live_fixture_parses_ten_papers() {
        let r = normalize_api("arxiv", 200, &fixture("arxiv.xml"));
        assert_eq!(r.classification, "results");
        assert_eq!(r.results.len(), 10);
        assert!(r.results[0].url.starts_with("https://arxiv.org/abs/"));
        assert!(!r.results[0].title.is_empty() && r.results[0].snippet.len() > 40);
    }

    #[test]
    fn hacker_news_live_fixture_parses_with_a_fallback_url() {
        let r = normalize_api("hn", 200, &fixture("hn.json"));
        assert_eq!(r.classification, "results");
        assert!(r.results.len() >= 5);
        let v: Value = serde_json::from_str(
            r#"{"hits":[{"title":"Ask HN: x","objectID":"42","points":3,"num_comments":1}]}"#,
        )
        .unwrap();
        assert_eq!(parse_hn(&v)[0].0, "https://news.ycombinator.com/item?id=42");
    }

    #[test]
    fn crossref_live_fixture_parses() {
        let r = normalize_api("crossref", 200, &fixture("crossref.json"));
        assert_eq!(r.classification, "results");
        assert!(r.results.iter().all(|x| x.url.starts_with("http")));
    }

    #[test]
    fn wikipedia_live_fixture_parses() {
        let r = normalize_api("wikipedia", 200, &fixture("wikipedia.json"));
        assert_eq!(r.classification, "results");
        assert!(r.results.iter().all(
            |x| x.url.starts_with("https://en.wikipedia.org/wiki/") && !x.snippet.contains('<')
        ));
    }

    #[test]
    fn wikipedia_and_openalex_follow_their_documented_schemas() {
        let w = r#"{"query":{"search":[{"title":"Ownership (computer science)","snippet":"the <span class=\"searchmatch\">ownership</span> model &quot;x&quot;"}]}}"#;
        let r = normalize_api("wikipedia", 200, w);
        assert_eq!(
            r.results[0].url,
            "https://en.wikipedia.org/wiki/Ownership_(computer_science)"
        );
        assert_eq!(r.results[0].snippet, "the ownership model \"x\"");
        let o = r#"{"results":[{"display_name":"Paper","doi":"https://doi.org/10.1/x","publication_year":2020,"primary_location":{"source":{"display_name":"Journal"}}}]}"#;
        let r = normalize_api("openalex", 200, o);
        assert_eq!(
            (r.results[0].url.as_str(), r.results[0].snippet.as_str()),
            ("https://doi.org/10.1/x", "2020 Journal")
        );
    }

    #[test]
    fn refusals_are_blocked_not_empty_and_bad_bodies_are_not_results() {
        assert_eq!(
            normalize_api("wikipedia", 429, "slow down").classification,
            "blocked"
        );
        assert_eq!(
            normalize_api("openalex", 429, "{}").classification,
            "blocked"
        );
        assert_eq!(normalize_api("hn", 200, "<html>").classification, "blocked");
        assert_eq!(
            normalize_api("hn", 200, r#"{"hits":[]}"#).classification,
            "empty"
        );
        assert_eq!(normalize_api("nope", 200, "{}").classification, "empty");
    }

    #[test]
    fn urls_are_built_for_every_api_engine_and_only_those() {
        for e in API_ENGINES {
            assert!(api_url(e, "rust", 5).unwrap().contains("rust"), "{e}");
            assert!(is_api(e));
        }
        assert!(api_url("bing", "rust", 5).is_none() && !is_api("bing"));
    }
}
