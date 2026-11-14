//! Workers host adapter. Native browser/AT-SPI operations retain their host-side gates.
mod fetch;
mod js;
mod page;
mod session;
mod session_transport;

use futures_util::StreamExt;
use serde_json::json;
use subtle::ConstantTimeEq;
use webfold::fetch::{FetchBackend, FetchOptions};
use worker::*;

const MAX_BODY: usize = 512 * 1024;
const MAX_SCRIPT: usize = 16 * 1024;

fn authorized(presented: Option<&str>, expected: &str) -> bool {
    !expected.is_empty()
        && presented.is_some_and(|value| bool::from(value.as_bytes().ct_eq(expected.as_bytes())))
}

async fn bounded_body(req: &mut Request) -> Result<Vec<u8>> {
    let mut stream = req.stream()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        if bytes.len().saturating_add(chunk.len()) > MAX_BODY {
            return Err(Error::RustError("body exceeds 512 KiB".into()));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

fn convert(html: &str, base: &str) -> serde_json::Value {
    let blocks = webfold::to_blocks(html, base);
    let (markdown, kept, dropped) = webfold::render(&blocks, None, 1);
    json!({"markdown": markdown, "kept": kept, "dropped": dropped})
}

/// Standalone lifted expressions; deliberately not advertised as browser DOM execution.
fn evaluate(script: &str) -> std::result::Result<String, String> {
    if script.len() > MAX_SCRIPT {
        return Err("script exceeds 16 KiB".into());
    }
    let term = webfold::lift::lift_js(script)?;
    let mut system = webfold::substrate::System::new(65536, "https://worker.invalid");
    system
        .eval_bounded(&term, 256)
        .map(|value| format!("{value:?}"))
}

#[event(fetch)]
pub async fn fetch(mut req: Request, env: Env, _ctx: Context) -> Result<Response> {
    let secret = match env.secret("WORKER_KEY") {
        Ok(value) => value.to_string(),
        Err(_) => return Response::error("WORKER_KEY is not configured", 503),
    };
    if !authorized(req.headers().get("x-webfold-key")?.as_deref(), &secret) {
        return Response::error("unauthorized", 401);
    }
    let path = req.path();
    if req.method() == Method::Get && path == "/session" {
        if !req
            .headers()
            .get("upgrade")?
            .is_some_and(|value| value.eq_ignore_ascii_case("websocket"))
        {
            return Response::error("WebSocket upgrade required", 426);
        }
        return session_transport::upgrade(env);
    }
    if req.method() == Method::Get && path == "/health" {
        return Response::from_json(&json!({
            "runtime": "workers-rs", "local": ["html_conversion", "lifted_expression", "dom", "css_screenshots"],
            "host_binding_required": ["cdp", "atspi2"],
            "session_protocol": "webfold.session.v1",
            "session_effects": ["load", "set_text", "schedule_set_text", "cancel", "record_snapshots"],
            "arbitrary_page_javascript": false,
            "full_browser_inside_worker": false
        }));
    }
    if req.method() == Method::Post
        && matches!(
            path.as_str(),
            "/convert" | "/evaluate" | "/fetch" | "/dom" | "/screenshot"
        )
    {
        let body = match bounded_body(&mut req).await {
            Ok(bytes) => bytes,
            Err(_) => return Response::error("invalid or oversized body", 413),
        };
        let text = match std::str::from_utf8(&body) {
            Ok(text) => text,
            Err(_) => return Response::error("UTF-8 body required", 400),
        };
        if path == "/dom" {
            return Response::from_json(&page::dom(text));
        }
        if path == "/screenshot" {
            return match page::screenshot(text) {
                Ok(bytes) => {
                    let headers = Headers::new();
                    headers.set("Content-Type", "image/png")?;
                    headers.set("Cache-Control", "no-store")?;
                    Response::from_bytes(bytes).map(|response| response.with_headers(headers))
                }
                Err(message) => {
                    Response::from_json(&json!({"error": message})).map(|r| r.with_status(422))
                }
            };
        }
        if path == "/fetch" {
            let origin = match env.var("FETCH_ORIGIN") {
                Ok(origin) => origin.to_string(),
                Err(_) => return Response::error("FETCH_ORIGIN is not configured", 503),
            };
            let backend = match fetch::WorkersFetch::new(&origin) {
                Ok(backend) => backend,
                Err(_) => return Response::error("FETCH_ORIGIN is invalid", 503),
            };
            let options = FetchOptions {
                follow_redirects: true,
                max_redirects: 5,
                timeout_ms: 20_000,
                ..Default::default()
            };
            return match backend.fetch(text.trim(), &options).await {
                Ok(response) => match String::from_utf8(response.body) {
                    Ok(html) => Response::from_json(&json!({"upstream_status": response.status,
                        "conversion": convert(&html, text.trim())})),
                    Err(_) => Response::error("upstream is not UTF-8", 422),
                },
                Err(message) => {
                    Response::from_json(&json!({"error": message})).map(|r| r.with_status(502))
                }
            };
        }
        return if path == "/convert" {
            Response::from_json(&convert(text, "https://worker.invalid/"))
        } else {
            match evaluate(text) {
                Ok(value) => Response::from_json(&json!({"value_debug": value})),
                Err(message) => {
                    Response::from_json(&json!({"error": message})).map(|r| r.with_status(422))
                }
            }
        };
    }
    // Binding-only, no caller-chosen proxy URL and no fallback to an unguarded local desktop.
    // Fetcher preserves streaming bodies and WebSocket upgrades. Host retains capability checks.
    if path == "/cdp"
        || path == "/mcp"
        || path == "/v1/computers"
        || path.starts_with("/v1/computers/")
    {
        let host = match env.service("WEBFOLD_HOST") {
            Ok(host) => host,
            Err(_) => return Response::error("WEBFOLD_HOST binding is not configured", 503),
        };
        let tenant = match env.var("HOST_TENANT") {
            Ok(value) if !value.to_string().is_empty() => value.to_string(),
            _ => return Response::error("HOST_TENANT is not configured", 503),
        };
        let mut outbound = req.clone_mut()?;
        outbound.headers_mut()?.delete("x-webfold-key")?;
        // Do not let callers choose the gateway's trusted-proxy rate-limit identity.
        outbound.headers_mut()?.delete("x-forwarded-for")?;
        outbound.headers_mut()?.set("X-Ptyktos-Tenant", &tenant)?;
        return host.fetch_request(outbound).await;
    }
    Response::error("not found", 404)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_is_required_and_wrong_keys_fail() {
        assert!(!authorized(None, "secret"));
        assert!(!authorized(Some(""), ""));
        assert!(!authorized(Some("wrong!"), "secret"));
        assert!(authorized(Some("secret"), "secret"));
    }

    #[test]
    fn conversion_executes_webfold() {
        let result = convert(
            "<h1>Workers</h1><p>Real extraction.</p>",
            "https://fixture.invalid",
        );
        assert!(result["markdown"].as_str().unwrap().contains("# Workers"));
        assert!(result["markdown"]
            .as_str()
            .unwrap()
            .contains("Real extraction."));
        assert!(result["kept"].as_u64().unwrap() > 0);
    }

    #[test]
    fn expression_uses_real_lifter_and_vm() {
        assert_eq!(evaluate("1 + 2").unwrap(), "Num(3)");
        assert!(evaluate(&"1".repeat(MAX_SCRIPT + 1)).is_err());
    }
}
