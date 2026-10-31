//! Music-resource discovery over source-authorized search surfaces.
//!
//! Webfold returns source pages and rights/access notes; it does not download or republish tabs.
use serde_json::{json, Value};
use std::collections::HashSet;
use url::Url;
use webfold::fetch::{native::NativeFetcher, FetchBackend, FetchOptions};

const MAX_QUERY_CHARS: usize = 200;
const MAX_RESULT_LIMIT: usize = 10;
const MAX_RESPONSE_BYTES: usize = 1_000_000;

/// Search existing sheet-music and guitar-tab sources and return source-linked results as JSON.
pub fn search(
    query: &str,
    kind: &str,
    source: &str,
    limit: usize,
    timeout_seconds: u64,
) -> Result<String, String> {
    let query = query.trim();
    if query.is_empty()
        || query.chars().count() > MAX_QUERY_CHARS
        || query.chars().any(char::is_control)
    {
        return Err("query must contain 1–200 printable characters".into());
    }
    if !matches!(kind, "any" | "tab" | "sheet") {
        return Err("kind must be any, tab, or sheet".into());
    }
    if !matches!(
        source,
        "all" | "songsterr" | "ultimate-guitar" | "musescore" | "imslp"
    ) {
        return Err("source must be all, songsterr, ultimate-guitar, musescore, or imslp".into());
    }
    if limit == 0 || limit > MAX_RESULT_LIMIT {
        return Err(format!("limit must be between 1 and {MAX_RESULT_LIMIT}"));
    }
    let timeout_seconds = timeout_seconds.clamp(1, 30);
    if source == "imslp" && kind == "tab" {
        return Err("IMSLP is a sheet-score source; use kind=sheet or source=all".into());
    }
    if matches!(source, "songsterr" | "ultimate-guitar") && kind == "sheet" {
        return Err(format!(
            "{source} is a guitar-tab source; use kind=tab or source=all"
        ));
    }
    if source == "musescore" && kind == "tab" {
        return Err("MuseScore search is exposed here as sheet-score discovery; use kind=sheet or source=all".into());
    }

    let want_tabs = kind != "sheet" && matches!(source, "all" | "songsterr" | "ultimate-guitar");
    let want_sheets = kind != "tab" && matches!(source, "all" | "musescore" | "imslp");
    let mut results = Vec::new();
    let mut providers = Vec::new();

    if want_tabs && matches!(source, "all" | "songsterr") {
        let search_url = songsterr_search_url(query)?;
        let page = fetch_text(&search_url, timeout_seconds, 1000);
        match page {
            Ok(html) => {
                let found = songsterr_results(&html, limit);
                providers.push(json!({"provider":"Songsterr","status":if found.is_empty(){"empty"}else{"ok"},"count":found.len(),"search_url":search_url,"note":"Only public search-result metadata and canonical tab links are returned. Songsterr's AI policy permits viewing tabs on a user's behalf; Webfold does not download or unlock Plus-only exports."}));
                results.extend(found);
            }
            Err(error) => providers.push(json!({"provider":"Songsterr","status":"error","count":0,"search_url":search_url,"error":error})),
        }
    }

    if want_tabs && matches!(source, "all" | "ultimate-guitar") {
        providers.push(search_link_only("Ultimate Guitar", query, "tab"));
    }

    if want_sheets && matches!(source, "all" | "musescore") {
        providers.push(search_link_only("MuseScore", query, "sheet"));
    }

    if want_sheets && matches!(source, "all" | "imslp") {
        let search_url = imslp_api_url(query, limit);
        match fetch_text(&search_url, timeout_seconds, 2000).and_then(|body| imslp_results(&body, limit)) {
            Ok(found) => {
                providers.push(json!({"provider":"IMSLP","status":if found.is_empty(){"empty"}else{"ok"},"count":found.len(),"search_url":search_url,"platform_search_url":platform_search_url("IMSLP", query),"note":"IMSLP page rights vary by edition and jurisdiction; verify the score page's license before reuse. Webfold returns links, not score files."}));
                results.extend(found);
            }
            Err(error) => providers.push(json!({"provider":"IMSLP","status":"error","count":0,"search_url":search_url,"platform_search_url":platform_search_url("IMSLP", query),"error":error}))
        }
    }

    let mut seen = HashSet::new();
    results.retain(|r| {
        r.get("url")
            .and_then(Value::as_str)
            .is_some_and(|u| seen.insert(u.to_string()))
    });
    results.truncate(limit.saturating_mul(if source == "all" { 4 } else { 1 }));
    let response = json!({
        "query": query,
        "kind": kind,
        "source": source,
        "results": results,
        "providers": providers,
        "rights": "Results link to the originating platform. Access, licensing, and reuse rights belong to that platform/score; Webfold does not bypass authentication, paywalls, robots rules, or export restrictions."
    });
    serde_json::to_string_pretty(&response)
        .map_err(|e| format!("serialize music search results: {e}"))
}

fn search_url(query: &str, base: &str) -> String {
    let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    format!("{base}{encoded}")
}

fn songsterr_search_url(query: &str) -> Result<String, String> {
    // Songsterr robots.txt disallows /api/ and /a/wa/song. Its public root search page and
    // canonical /a/wsa/ tab pages are allowed; ai.txt permits opening/viewing tabs for a user.
    if query
        .chars()
        .any(|c| matches!(c, '【' | '】' | '《' | '》'))
    {
        return Err(
            "Songsterr robots policy disallows these bracket characters in pattern searches".into(),
        );
    }
    Ok(search_url(query, "https://www.songsterr.com/?pattern="))
}

fn imslp_api_url(query: &str, limit: usize) -> String {
    let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    format!("https://imslp.org/api.php?action=query&list=search&format=json&utf8=1&srlimit={limit}&srsearch={encoded}")
}

fn fetch_text(url: &str, timeout_seconds: u64, rate_limit_ms: u64) -> Result<String, String> {
    let options = FetchOptions {
        follow_redirects: true,
        max_redirects: 4,
        timeout_ms: timeout_seconds.saturating_mul(1000),
        rate_limit_ms,
        ..Default::default()
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("build music-search runtime: {e}"))?;
    let response = runtime.block_on(async { NativeFetcher::new().fetch(url, &options).await })?;
    if response.status < 200 {
        return Err(format!(
            "source returned informational HTTP {} without a representation",
            response.status
        ));
    }
    if response.status >= 400 {
        return Err(format!(
            "HTTP {} from {}",
            response.status,
            Url::parse(url).map_or_else(
                |_| "source".to_string(),
                |u| u.host_str().unwrap_or("source").to_string(),
            )
        ));
    }
    if response.body.len() > MAX_RESPONSE_BYTES {
        return Err(format!("response exceeded {MAX_RESPONSE_BYTES} bytes"));
    }
    String::from_utf8(response.body).map_err(|_| "source response was not valid UTF-8".into())
}

fn platform_search_url(provider: &str, query: &str) -> String {
    let encoded = url::form_urlencoded::byte_serialize(query.as_bytes()).collect::<String>();
    match provider {
        "Ultimate Guitar" => {
            format!("https://www.ultimate-guitar.com/search.php?search_type=title&value={encoded}")
        }
        "MuseScore" => format!("https://musescore.com/sheetmusic?text={encoded}"),
        "IMSLP" => format!("https://imslp.org/wiki/Special:Search?search={encoded}"),
        _ => String::new(),
    }
}

fn search_link_only(provider: &str, query: &str, kind: &str) -> Value {
    json!({
        "provider": provider,
        "kind": kind,
        "status": "link_only",
        "count": 0,
        "platform_search_url": platform_search_url(provider, query),
        "note": "Webfold does not crawl this platform's search pages because its robots policy disallows automated search access. Open the source's own search results to view entries under that platform's access terms."
    })
}

fn in_search_panel(doc: &webfold::dom::Document, start: usize) -> bool {
    // Result tabs live inside <main id="panel-search">; /a/wsa/ links elsewhere on the page are
    // navigation chrome (menu-search, sidebar-overlay) pointing at unrelated popular tabs.
    let mut cur = doc.elements.get(start).and_then(|el| el.node.parent);
    for _ in 0..64 {
        let Some(i) = cur else {
            return false;
        };
        let Some(el) = doc.elements.get(i) else {
            return false;
        };
        if el.attr("id") == Some("panel-search") {
            return true;
        }
        cur = el.node.parent;
    }
    false
}

fn songsterr_results(html: &str, limit: usize) -> Vec<Value> {
    let doc = webfold::headless::build_dom_tree(html, "https://www.songsterr.com/");
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    for (idx, element) in doc.elements.iter().enumerate() {
        if element.tag_name != "a" || !in_search_panel(&doc, idx) {
            continue;
        }
        let Some(href) = element.attr("href") else {
            continue;
        };
        let Ok(url) = Url::parse(href)
            .or_else(|_| Url::parse("https://www.songsterr.com/").and_then(|base| base.join(href)))
        else {
            continue;
        };
        if url.host_str() != Some("www.songsterr.com")
            || !url.path().starts_with("/a/wsa/")
            || url.query().is_some()
            || !seen.insert(url.to_string())
        {
            continue;
        }
        let title = element_text(&doc, idx).trim().to_string();
        let title = if title.is_empty() {
            title_from_slug(url.path())
        } else {
            title.chars().take(256).collect()
        };
        if title.is_empty() {
            continue;
        }
        found.push(json!({
            "provider":"Songsterr",
            "kind":"tab",
            "title":title,
            "url":url.as_str(),
            "snippet":"Open the interactive tab on Songsterr; tuning/instrument details are displayed on the source page.",
            "access":"public tab view; downloads and Plus-only controls may be gated",
            "rights_note":"Songsterr's published AI policy allows viewing a tab on a user's behalf. Downloads/exports and Plus-only controls are not copied or unlocked."
        }));
        if found.len() >= limit {
            break;
        }
    }
    found
}

fn element_text(doc: &webfold::dom::Document, root: usize) -> String {
    fn walk(
        doc: &webfold::dom::Document,
        element: usize,
        depth: usize,
        visits: &mut usize,
        out: &mut String,
    ) {
        if depth > 64 || *visits >= 10_000 {
            return;
        }
        *visits += 1;
        let Some(el) = doc.elements.get(element) else {
            return;
        };
        for child in &el.node.children {
            match child {
                webfold::dom::ChildRef::Element(i) => walk(doc, *i, depth + 1, visits, out),
                webfold::dom::ChildRef::Text(i) => {
                    if let Some(node) = doc.nodes.get(*i) {
                        out.push_str(&node.node_value);
                        out.push(' ');
                    }
                }
            }
        }
    }
    let mut out = String::new();
    let mut visits = 0;
    walk(doc, root, 0, &mut visits, &mut out);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn title_from_slug(path: &str) -> String {
    let Some(last) = path.rsplit('/').next() else {
        return String::new();
    };
    let slug = last.split("-tab-s").next().unwrap_or(last);
    slug.replace('-', " ")
}

fn imslp_results(body: &str, limit: usize) -> Result<Vec<Value>, String> {
    let payload: Value =
        serde_json::from_str(body).map_err(|e| format!("parse IMSLP API JSON: {e}"))?;
    let Some(rows) = payload.pointer("/query/search").and_then(Value::as_array) else {
        return Err("IMSLP API response had no query.search array".into());
    };
    let mut found = Vec::new();
    for row in rows.iter().take(limit) {
        let Some(title) = row.get("title").and_then(Value::as_str) else {
            continue;
        };
        let mut page = Url::parse("https://imslp.org/").expect("static valid base URL");
        page.path_segments_mut()
            .map_err(|()| "IMSLP URL cannot accept a page title")?
            .pop_if_empty()
            .push("wiki")
            .push(&title.replace(' ', "_"));
        let snippet = strip_tags(row.get("snippet").and_then(Value::as_str).unwrap_or(""));
        found.push(json!({
            "provider":"IMSLP",
            "kind":"sheet",
            "title":title,
            "url":page.as_str(),
            "snippet":snippet,
            "access":"public work listing; file access and reuse terms vary by edition",
            "rights_note":"Verify the displayed score/edition license and jurisdiction on IMSLP before reuse; this result is a work page, not a license grant."
        }));
    }
    Ok(found)
}

fn strip_tags(input: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in input.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn imslp_results_preserve_page_citation_and_flag_rights_review() {
        let body = r#"{"query":{"search":[{"title":"Ode to Joy, Op. 125","snippet":"<span>Public domain</span> score"}]}}"#;
        let rows = imslp_results(body, 5).unwrap();
        assert_eq!(rows[0]["provider"], "IMSLP");
        assert_eq!(rows[0]["url"], "https://imslp.org/wiki/Ode_to_Joy,_Op._125");
        assert!(rows[0]["rights_note"].as_str().unwrap().contains("Verify"));
    }

    #[test]
    fn songsterr_parser_returns_only_canonical_public_tab_pages() {
        let html = r#"<a id="menu-search" href="/a/wsa/led-zeppelin-stairway-to-heaven-tab-s27">Search</a><main id="panel-search"><a href="/a/wsa/example-song-tab-s123">Example Song</a><a href="/a/wa/song?id=123">legacy</a><a href="https://evil.example/a/wsa/song-tab-s9">evil</a><a href="/api/tabs/123">api</a></main>"#;
        let rows = songsterr_results(html, 10);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["title"], "Example Song");
        assert_eq!(
            rows[0]["url"],
            "https://www.songsterr.com/a/wsa/example-song-tab-s123"
        );
    }

    #[test]
    fn unsupported_source_is_negative_control() {
        assert!(search("Ode to Joy", "any", "unrestricted", 5, 10).is_err());
    }

    #[test]
    fn direct_search_link_is_labeled_not_crawled() {
        let link = search_link_only("MuseScore", "Ode to Joy", "sheet");
        assert_eq!(link["status"], "link_only");
        assert!(link["platform_search_url"]
            .as_str()
            .unwrap()
            .contains("musescore.com/sheetmusic"));
        assert!(link["note"].as_str().unwrap().contains("does not crawl"));
    }

    #[test]
    fn mcp_advertises_and_dispatches_the_music_search_tool() {
        let defs = super::super::tools();
        assert!(defs
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "webfold_music_search"));
        let err = super::super::call_tool(
            "webfold_music_search",
            &json!({"query":"Ode to Joy","source":"not-a-source"}),
        )
        .unwrap_err();
        assert!(err.contains("source must be"));
    }
}
