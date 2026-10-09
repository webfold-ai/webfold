//! Dynamic workflow contract for browserless Webfold automation.
//!
//! The contract accepts both a compact Webfold form (`steps`) and Maxun's
//! `where`/`what` form.  Navigation, selector clicks, waits, JavaScript evaluation and
//! structured extraction all operate on the same `Engine` page substrate. It is deliberately a
//! small contract: unsupported action shapes fail rather than silently claiming Maxun parity.

use crate::engine::Engine;
use regex::Regex;
use serde_json::{json, Map, Value as JsonValue};
use std::thread;
use std::time::{Duration, Instant};

/// Run a workflow document. `start_url`/`url` are preferred; Maxun-style callers may supply
/// `params.targetUrl` and a `goto` action instead.
pub fn run(spec: &JsonValue) -> Result<JsonValue, String> {
    let params = spec.get("params").cloned().unwrap_or_else(|| json!({}));
    let initial = spec
        .get("start_url")
        .or_else(|| spec.get("url"))
        .and_then(JsonValue::as_str)
        .map(str::to_string)
        .or_else(|| resolve_param(&params, "targetUrl"))
        .ok_or_else(|| "workflow requires start_url, url, or params.targetUrl".to_string())?;

    let mut engine = Engine::new();
    let page_id = engine.new_page(&initial);
    engine.goto(page_id, &initial)?;

    let actions = spec
        .get("steps")
        .or_else(|| spec.get("workflow"))
        .and_then(JsonValue::as_array)
        .ok_or_else(|| "workflow requires steps or workflow array".to_string())?;
    let mut captures = Vec::new();

    for (entry_index, entry) in actions.iter().enumerate() {
        if !where_matches(&engine, page_id, entry.get("where"))? {
            return Err(format!(
                "workflow condition did not match at entry {entry_index}"
            ));
        }
        let action_values: Vec<JsonValue> =
            if let Some(what) = entry.get("what").and_then(JsonValue::as_array) {
                what.clone()
            } else {
                vec![entry.clone()]
            };
        for action_value in action_values {
            let action = action_value
                .get("action")
                .and_then(JsonValue::as_str)
                .ok_or_else(|| "workflow action missing action".to_string())?;
            match action {
                "goto" | "navigate" => {
                    let target = action_value
                        .get("url")
                        .and_then(JsonValue::as_str)
                        .map(str::to_string)
                        .or_else(|| {
                            action_value
                                .get("target")
                                .and_then(JsonValue::as_str)
                                .map(str::to_string)
                        })
                        .or_else(|| {
                            action_value
                                .get("args")
                                .and_then(JsonValue::as_array)
                                .and_then(|a| a.first())
                                .and_then(|v| resolve_arg(v, &params))
                        })
                        .ok_or_else(|| "goto action requires url or args[0]".to_string())?;
                    // Navigation is observable even when the URL string is unchanged: it
                    // replaces the document and clears page-local dynamic mutations.
                    engine.goto(page_id, &target)?;
                }
                "click" => {
                    let selector = action_value
                        .get("selector")
                        .and_then(JsonValue::as_str)
                        .map(str::to_string)
                        .or_else(|| {
                            action_value
                                .get("args")
                                .and_then(JsonValue::as_array)
                                .and_then(|a| a.first())
                                .and_then(JsonValue::as_str)
                                .map(str::to_string)
                        })
                        .ok_or_else(|| "click action requires selector".to_string())?;
                    if !selector_matches(&engine, page_id, &selector) {
                        return Err(format!("click selector not found: {selector}"));
                    }
                    let js = format!("document.querySelector({}).click()", quote_js(&selector));
                    engine.evaluate(page_id, &js)?;
                }
                "wait" | "wait_for_selector" => {
                    let selector = action_value
                        .get("selector")
                        .and_then(JsonValue::as_str)
                        .or_else(|| {
                            action_value
                                .get("args")
                                .and_then(JsonValue::as_array)
                                .and_then(|a| a.first())
                                .and_then(JsonValue::as_str)
                        });
                    if let Some(selector) = selector {
                        wait_for_selector(&engine, page_id, selector, timeout_ms(&action_value)?)?;
                    } else if action == "wait" {
                        thread::sleep(Duration::from_millis(wait_duration_ms(&action_value)?));
                    } else {
                        return Err(
                            "wait_for_selector action requires selector or args[0]".to_string()
                        );
                    }
                }
                "evaluate" | "eval" => {
                    let js = action_value
                        .get("script")
                        .or_else(|| action_value.get("js"))
                        .and_then(JsonValue::as_str)
                        .or_else(|| {
                            action_value
                                .get("args")
                                .and_then(JsonValue::as_array)
                                .and_then(|a| a.first())
                                .and_then(JsonValue::as_str)
                        })
                        .ok_or_else(|| "evaluate action requires script".to_string())?;
                    engine.evaluate(page_id, js)?;
                }
                "extract" | "scrapeSchema" | "scrape_schema" => {
                    let schema = action_value
                        .get("fields")
                        .or_else(|| action_value.get("schema"))
                        .or_else(|| {
                            action_value
                                .get("args")
                                .and_then(JsonValue::as_array)
                                .and_then(|a| a.first())
                        })
                        .cloned()
                        .unwrap_or_else(|| json!({}));
                    let name = action_value
                        .get("name")
                        .and_then(JsonValue::as_str)
                        .unwrap_or("extract");
                    let result = extract_schema(&mut engine, page_id, &schema)?;
                    let capture = json!({name: result});
                    captures.push(capture);
                }
                "content" | "markdown" => {
                    let content = engine.page_text(page_id).ok_or_else(|| {
                        "content requested before a document was loaded".to_string()
                    })?;
                    captures.push(json!({"markdown": content}));
                }
                other => return Err(format!("unsupported workflow action: {other}")),
            }
        }
    }

    // `final` is the last explicitly requested capture. It never triggers an unrequested
    // post-action extraction, which would make a workflow appear to have scraped data it did
    // not ask to read.
    let final_result = captures.last().cloned().unwrap_or(JsonValue::Null);
    Ok(json!({
        "url": engine.page_url(page_id).unwrap_or(&initial),
        "captures": captures,
        "final": final_result,
        "status": "ok"
    }))
}

fn where_matches(
    engine: &Engine,
    page_id: u64,
    where_value: Option<&JsonValue>,
) -> Result<bool, String> {
    let Some(where_value) = where_value else {
        return Ok(true);
    };
    let where_object = where_value
        .as_object()
        .ok_or_else(|| "workflow where must be an object".to_string())?;
    if let Some(selectors) = where_object.get("selectors") {
        let selectors = selectors
            .as_array()
            .ok_or_else(|| "workflow where.selectors must be an array".to_string())?;
        for selector in selectors {
            let selector = selector
                .as_str()
                .ok_or_else(|| "workflow where.selectors entries must be strings".to_string())?;
            if !selector_matches(engine, page_id, selector) {
                return Ok(false);
            }
        }
    }
    if let Some(url_rule) = where_object.get("url") {
        let pattern = match url_rule {
            JsonValue::String(value) => value.as_str(),
            JsonValue::Object(rule) => rule
                .get("$regex")
                .and_then(JsonValue::as_str)
                .ok_or_else(|| "workflow where.url object requires string $regex".to_string())?,
            _ => return Err("workflow where.url must be a string or {$regex: string}".to_string()),
        };
        let regex = Regex::new(pattern)
            .map_err(|error| format!("invalid workflow where.url $regex {pattern:?}: {error}"))?;
        let current = engine.page_url(page_id).unwrap_or("");
        if !regex.is_match(current) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn selector_matches(engine: &Engine, page_id: u64, selector: &str) -> bool {
    engine
        .page_document(page_id)
        .and_then(|doc| crate::css::select_first(doc, selector))
        .is_some()
}

fn timeout_ms(action: &JsonValue) -> Result<u64, String> {
    optional_millis(action, &["timeout_ms", "timeout"]).map(|value| value.unwrap_or(5_000))
}

fn wait_duration_ms(action: &JsonValue) -> Result<u64, String> {
    optional_millis(
        action,
        &["duration_ms", "duration", "timeout_ms", "timeout"],
    )
    .map(|value| value.unwrap_or(0))
}

fn optional_millis(action: &JsonValue, keys: &[&str]) -> Result<Option<u64>, String> {
    for key in keys {
        if let Some(value) = action.get(*key) {
            return value
                .as_u64()
                .ok_or_else(|| format!("workflow {key} must be an unsigned millisecond value"))
                .map(Some);
        }
    }
    Ok(None)
}

fn wait_for_selector(
    engine: &Engine,
    page_id: u64,
    selector: &str,
    timeout: u64,
) -> Result<(), String> {
    let started = Instant::now();
    let limit = Duration::from_millis(timeout);
    loop {
        if selector_matches(engine, page_id, selector) {
            return Ok(());
        }
        if started.elapsed() >= limit {
            return Err(format!(
                "wait selector timed out after {timeout}ms: {selector}"
            ));
        }
        let remaining = limit.saturating_sub(started.elapsed());
        thread::sleep(remaining.min(Duration::from_millis(10)));
    }
}

fn extract_schema(
    engine: &mut Engine,
    page_id: u64,
    schema: &JsonValue,
) -> Result<JsonValue, String> {
    let mut out = Map::new();
    let Some(fields) = schema.as_object() else {
        return Ok(JsonValue::Object(out));
    };
    for (name, config) in fields {
        let cfg = config.as_object().cloned().unwrap_or_default();
        let selector = cfg
            .get("selector")
            .and_then(JsonValue::as_str)
            .unwrap_or("");
        if selector.is_empty() {
            out.insert(name.clone(), JsonValue::Null);
            continue;
        }
        let attr = cfg
            .get("attribute")
            .and_then(JsonValue::as_str)
            .unwrap_or("innerText");
        let all = cfg.get("all").and_then(JsonValue::as_bool).unwrap_or(false);
        if all {
            let values = read_all_fields(engine, page_id, selector, attr);
            out.insert(name.clone(), JsonValue::Array(values));
        } else {
            out.insert(name.clone(), read_field(engine, page_id, selector, attr));
        }
    }
    Ok(JsonValue::Object(out))
}

fn read_field(engine: &Engine, page_id: u64, selector: &str, attr: &str) -> JsonValue {
    if attr == "innerText" || attr == "textContent" {
        engine
            .query_all_text(page_id, selector)
            .into_iter()
            .next()
            .map(JsonValue::String)
            .unwrap_or(JsonValue::Null)
    } else {
        engine
            .query_all_attr(page_id, selector, attr)
            .into_iter()
            .next()
            .flatten()
            .map(JsonValue::String)
            .unwrap_or(JsonValue::Null)
    }
}

fn read_all_fields(engine: &Engine, page_id: u64, selector: &str, attr: &str) -> Vec<JsonValue> {
    if attr == "innerText" || attr == "textContent" {
        engine
            .query_all_text(page_id, selector)
            .into_iter()
            .map(JsonValue::String)
            .collect()
    } else {
        engine
            .query_all_attr(page_id, selector, attr)
            .into_iter()
            .map(|value| value.map(JsonValue::String).unwrap_or(JsonValue::Null))
            .collect()
    }
}

fn resolve_arg(value: &JsonValue, params: &JsonValue) -> Option<String> {
    if let Some(s) = value.as_str() {
        return Some(s.to_string());
    }
    value
        .get("$param")
        .and_then(JsonValue::as_str)
        .and_then(|p| resolve_param(params, p))
}

fn resolve_param(params: &JsonValue, name: &str) -> Option<String> {
    params
        .get(name)
        .and_then(JsonValue::as_str)
        .map(str::to_string)
}

fn quote_js(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn serve(html: &'static str, requests: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fixture server");
        let address = listener.local_addr().expect("fixture address");
        thread::spawn(move || {
            for _ in 0..requests {
                let (mut stream, _) = listener.accept().expect("fixture request");
                // Consume the complete request headers. Reading a fixed 1 KiB
                // prefix leaves client bytes unread; Linux then resets the
                // connection when the fixture drops the stream, which made
                // workflow assertions depend on header size.
                let mut request = Vec::with_capacity(4096);
                let mut chunk = [0_u8; 512];
                while request.len() < 16 * 1024 && !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => request.extend_from_slice(&chunk[..n]),
                    }
                }
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    html.len(), html
                );
                // A client may abandon a probe after receiving headers. That is
                // a fixture-side connection outcome, not a panic that should
                // poison the next workflow request.
                let _ = stream.write_all(response.as_bytes());
            }
        });
        format!("http://{address}/fixture.html")
    }

    // Fixture previously lived at
    // benchmarks/competitive/firecrawl_maxun/fixtures/t3_dynamic.html, moved to
    // https://github.com/Ptyktos/web-agents-marketing/tree/main/benchmarks/competitive
    // (firecrawl_maxun/fixtures/t3_dynamic.html). Inlined so the test does not
    // depend on the benchmark tree.
    const T3_DYNAMIC_HTML: &str = r#"<!doctype html>
<html lang="en">
<head><meta charset="utf-8"><title>Dynamic catalogue</title></head>
<body>
  <main>
    <h1>Dynamic catalogue</h1>
    <div id="status">Page 1</div>
    <section id="records">
      <article class="record" data-id="one"><h2>One</h2><time datetime="2026-09-15">2026-09-15</time><span class="price">19.95</span></article>
      <article class="record" data-id="two"><h2>Two</h2><time datetime="2026-09-16">2026-09-16</time><span class="price">29.50</span></article>
    </section>
    <button id="next" type="button">Next</button>
  </main>
  <script>
    document.getElementById('next').addEventListener('click', () => {
      document.getElementById('status').textContent = 'Page 2';
      document.getElementById('records').innerHTML =
        '<article class="record" data-id="three"><h2>Three</h2><time datetime="2026-09-17">2026-09-17</time><span class="price">39.00</span></article>' +
        '<article class="record" data-id="four"><h2>Four</h2><time datetime="2026-09-18">2026-09-18</time><span class="price">49.25</span></article>';
      document.getElementById('next').disabled = true;
    });
  </script>
</body>
</html>
"#;

    #[test]
    fn click_runs_each_braced_arrow_mutation_once() {
        let url = serve(T3_DYNAMIC_HTML, 1);
        let result = run(&json!({
            "url": url,
            "steps": [
                {"action": "click", "selector": "#next"},
                {"action": "wait_for_selector", "selector": ".record", "timeout_ms": 50},
                {"action": "extract", "name": "after", "fields": {
                    "status": {"selector": "#status", "attribute": "innerText"},
                    "ids": {"selector": ".record", "attribute": "data-id", "all": true}
                }},
                {"action": "content"}
            ]
        }))
        .expect("dynamic workflow succeeds");

        assert_eq!(result["captures"][0]["after"]["status"], "Page 2");
        assert_eq!(
            result["captures"][0]["after"]["ids"],
            json!(["three", "four"])
        );
        assert!(result["captures"][1]["markdown"]
            .as_str()
            .is_some_and(|content| content.contains("Page 2")
                && content.contains("Three")
                && content.contains("Four")));
    }

    #[test]
    fn missing_click_and_wait_are_errors_with_a_real_timeout() {
        // The native fetch path may make a retry/connection probe before the
        // document request. Keep the fixture alive for the whole test so an
        // assertion exercises workflow semantics rather than fixture teardown.
        let url = serve("<main><p id=present>ready</p></main>", 8);
        let click =
            run(&json!({"url": url, "steps": [{"action": "click", "selector": "#missing"}]}));
        assert!(click.unwrap_err().contains("click selector not found"));

        let started = Instant::now();
        let wait = run(&json!({
            "url": url,
            "steps": [{"action": "wait_for_selector", "selector": "#missing", "timeout_ms": 15}]
        }));
        assert!(wait.unwrap_err().contains("timed out"));
        assert!(started.elapsed() >= Duration::from_millis(10));
    }

    #[test]
    fn extraction_preserves_missing_attributes_order_and_navigation_reset() {
        let html = r#"<main><p class="row" data-id="first">A</p><p class="row">B</p><p class="row" data-id="third">C</p><button id="next">Next</button><script>document.getElementById('next').addEventListener('click', () => { document.querySelector('.row').textContent = 'Changed' });</script></main>"#;
        let url = serve(html, 8);
        let result = run(&json!({
            "url": url,
            "steps": [
                {"action": "extract", "name": "before", "fields": {
                    "ids": {"selector": ".row", "attribute": "data-id", "all": true}
                }},
                {"action": "click", "selector": "#next"},
                {"action": "goto", "url": url},
                {"action": "extract", "name": "after", "fields": {
                    "first": {"selector": ".row", "attribute": "innerText"}
                }}
            ]
        }))
        .expect("same URL navigation reloads the document");

        assert_eq!(
            result["captures"][0]["before"]["ids"],
            json!(["first", null, "third"])
        );
        assert_eq!(result["captures"][1]["after"]["first"], "A");
    }

    #[test]
    fn unmatched_where_is_not_a_successful_skip() {
        let url = serve("<main id=present>ready</main>", 8);
        let error = run(&json!({
            "url": url,
            "workflow": [{
                "where": {"selectors": ["#missing"]},
                "what": [{"action": "content"}]
            }]
        }))
        .unwrap_err();
        assert!(error.contains("condition did not match"));
    }
}
