//! Explicit native one-shot initial-DOM Markdown. The legacy static command
//! remains unchanged; this path has no script network context or action loop.

use webfold::fetch::{native::NativeFetcher, AcquisitionLimits, FetchOptions, FetchResponse};

const MAX_HTML_BYTES: usize = 4 * 1024 * 1024;
const ACQUIRE_MS: u64 = 20_000;
const INLINE_ENTRY_MS: u64 = 1_000;

/// Run the explicit renderer through the same guarded acquisition envelope
/// used by fetch. No auth, proxy, browser session or script-origin requests
/// are introduced. The existing operator destination policy applies.
pub(crate) fn run(url: &str, flags: &[String]) -> Result<String, String> {
    validate_args(url, flags)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("native renderer runtime: {e}"))?;
    runtime.block_on(async {
        let result = NativeFetcher::new()
            .acquire(
                url,
                &FetchOptions {
                    follow_redirects: true,
                    max_redirects: 5,
                    timeout_ms: ACQUIRE_MS,
                    ..Default::default()
                },
                &AcquisitionLimits {
                    max_body_bytes: MAX_HTML_BYTES,
                    deadline_ms: ACQUIRE_MS,
                    stream_body: true,
                },
            )
            .await?;
        render_initial_response(&result.final_url, result.response).await
    })
}

fn validate_args(url: &str, flags: &[String]) -> Result<(), String> {
    // Do not silently ignore an old static-route option. The caller must
    // deliberately choose the direct, initial-render mode without credentials.
    if flags.iter().filter(|f| f.as_str() == "--render").count() != 1
        || flags
            .iter()
            .any(|f| !matches!(f.as_str(), "--render" | "--allow-loopback"))
    {
        return Err("native --render accepts only --render and the existing global --allow-loopback; use the separate static mode for other options".into());
    }
    let parsed = url::Url::parse(url).map_err(|_| "native --render requires an HTTP(S) URL")?;
    if !matches!(parsed.scheme(), "http" | "https")
        || parsed.host_str().is_none()
        || !parsed.username().is_empty()
        || parsed.password().is_some()
    {
        return Err("native --render requires an HTTP(S) URL without embedded credentials".into());
    }
    Ok(())
}

/// Admit a complete HTML response, then use the actual native view engine.
/// Keep the terminal URL and response headers (including CSP). A non-HTML,
/// partial or unsuccessful response is never given to page-script execution.
async fn render_initial_response(url: &str, response: FetchResponse) -> Result<String, String> {
    if response.status != 200 {
        return Err(format!(
            "native --render requires a complete HTTP 200 response (got {})",
            response.status
        ));
    }
    if response.body.len() > MAX_HTML_BYTES {
        return Err("native --render HTML exceeds the bounded response size".into());
    }
    let mut kinds = response
        .headers
        .iter()
        .filter(|(key, _)| key.eq_ignore_ascii_case("content-type"));
    let html = kinds.next().is_some_and(|(_, value)| {
        value
            .split(';')
            .next()
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("text/html"))
    });
    if !html
        || kinds.next().is_some()
        || response.headers.iter().any(|(key, _)| {
            key.eq_ignore_ascii_case("content-range")
                || key.eq_ignore_ascii_case("content-disposition")
        })
    {
        return Err("native --render requires an unambiguous inline HTML document".into());
    }
    let (html, _) = webfold::headless::decode_document(&response.headers, &response.body);
    let mut engine = webfold::engine::Engine::new();
    // No CDP or PageNet context: the existing interpreter's script requests
    // remain disconnected. No profile, cookies from a caller, timers awaited,
    // action dispatch, navigation loop, or external-resource retrieval.
    engine.set_js_budget_ms(INLINE_ENTRY_MS);
    let page = engine.new_page(url);
    let markdown = engine
        .commit_document(page, url, &html, response.status, response.headers)
        .await?;
    if engine.take_nav_request(page).is_some() {
        return Err("native --render stopped at a document-requested navigation; no navigation was followed".into());
    }
    Ok(markdown)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn response(body: &str) -> FetchResponse {
        FetchResponse {
            status: 200,
            headers: vec![("Content-Type".into(), "text/html; charset=utf-8".into())],
            body: body.as_bytes().to_vec(),
        }
    }
    fn run_response(body: &str) -> String {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(render_initial_response(
            "https://fixture.invalid/",
            response(body),
        ))
        .unwrap()
    }
    #[test]
    fn exact_static_and_mutated_document_markdown() {
        let article = run_response("<main><h1>Field notes</h1><p>Local orchard harvest</p></main>");
        assert!(article.contains("Local orchard harvest"));
        let mutation = run_response("<h1>Score</h1><p id='probe'>Old</p><script>document.getElementById('probe').textContent='Ready';</script>");
        assert!(mutation.contains("Ready"));
        assert!(!mutation.contains("Old"));
        let append = run_response("<main><h1>Task list</h1><ul id='items'></ul></main><script>var item=document.createElement('li');item.textContent='Harvest';document.getElementById('items').appendChild(item);</script>");
        assert!(append.contains("Harvest"));
    }
    #[test]
    fn response_admission_and_flags_are_fail_closed() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut denied = response("<p>Not a document to execute</p>");
        denied.status = 403;
        assert!(rt
            .block_on(render_initial_response("https://fixture.invalid/", denied))
            .is_err());
        let mut partial = response("<p>partial</p>");
        partial
            .headers
            .push(("Content-Range".into(), "bytes 0-2/9".into()));
        assert!(rt
            .block_on(render_initial_response("https://fixture.invalid/", partial))
            .is_err());
        let mut ambiguous = response("<p>ambiguous</p>");
        ambiguous
            .headers
            .push(("Content-Type".into(), "application/pdf".into()));
        assert!(rt
            .block_on(render_initial_response(
                "https://fixture.invalid/",
                ambiguous
            ))
            .is_err());
        assert!(validate_args("https://fixture.invalid/", &["--render".into()]).is_ok());
        for flags in [
            vec![
                "--render".into(),
                "--proxy".into(),
                "example.invalid:1".into(),
            ],
            vec!["--render".into(), "--stealth".into()],
            vec!["--render".into(), "--render".into()],
        ] {
            assert!(validate_args("https://fixture.invalid/", &flags).is_err());
        }
        assert!(validate_args("file:///fixture.html", &["--render".into()]).is_err());
    }
    #[test]
    fn response_csp_is_preserved() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let mut input = response("<p id='probe'>Old</p><script>document.getElementById('probe').textContent='Ready';</script>");
        input
            .headers
            .push(("Content-Security-Policy".into(), "script-src 'none'".into()));
        let output = rt
            .block_on(render_initial_response("https://fixture.invalid/", input))
            .unwrap();
        assert!(output.contains("Old"));
        assert!(!output.contains("Ready"));
    }
}
