//! Standalone HTTP data-plane contract; one operator-selected scope per instance.
//! Tenant routing/authentication belongs to the embedding caller, never to a body field.
use super::host::HostService;
use crate::http_header::header_value;
use crate::{
    fetch::FetchBackend,
    router::{Request, Response, Router, StatusCode},
};
use std::sync::Arc;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SearchReq {
    q: String,
    n: Option<usize>,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CrawlReq {
    url: String,
    max_pages: Option<usize>,
    max_depth: Option<usize>,
}
fn json(status: StatusCode, value: serde_json::Value) -> Response {
    Response::new(status, value.to_string())
        .with_header("content-type", header_value("application/json"))
}
fn authorized(req: &Request, token: &str) -> bool {
    let expected = format!("Bearer {token}");
    let supplied = req
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if supplied.len() != expected.len() {
        return false;
    }
    supplied
        .bytes()
        .zip(expected.bytes())
        .fold(0u8, |a, (x, y)| a | (x ^ y))
        == 0
}
pub fn router<F: FetchBackend + 'static>(
    service: Arc<HostService<F>>,
    token: String,
) -> Result<Router, String> {
    if token.len() < 32 {
        return Err("WEBFOLD_API_TOKEN must be at least 32 bytes".into());
    }
    let token = Arc::new(token);
    let search = service.clone();
    let search_token = token.clone();
    let ready = service.clone();
    Ok(Router::new()
        .get("/health", |_| async {
            json(StatusCode::OK, serde_json::json!({"status":"ok"}))
        })
        .get("/ready", move |_| {
            let s = ready.clone();
            async move {
                match s.ready().await {
                    Ok(()) => json(StatusCode::OK, serde_json::json!({"status":"ready"})),
                    Err(_) => json(
                        StatusCode::SERVICE_UNAVAILABLE,
                        serde_json::json!({"error":"iotadb unavailable"}),
                    ),
                }
            }
        })
        .post("/v1/search", move |req| {
            let s = search.clone();
            let t = search_token.clone();
            async move {
                if !authorized(&req, &t) {
                    return json(
                        StatusCode::UNAUTHORIZED,
                        serde_json::json!({"error":"unauthorized"}),
                    );
                }
                let input: SearchReq = match serde_json::from_slice(req.body()) {
                    Ok(v) => v,
                    Err(_) => {
                        return json(
                            StatusCode::BAD_REQUEST,
                            serde_json::json!({"error":"invalid search request"}),
                        )
                    }
                };
                if input.q.trim().is_empty() || input.q.len() > 512 {
                    return json(
                        StatusCode::BAD_REQUEST,
                        serde_json::json!({"error":"q must be 1 to 512 bytes"}),
                    );
                }
                match s.search(&input.q, input.n.unwrap_or(10)).await {
                    Ok(out) => json(
                        StatusCode::OK,
                        serde_json::to_value(out).expect("serializable search answer"),
                    ),
                    Err(_) => json(
                        StatusCode::SERVICE_UNAVAILABLE,
                        serde_json::json!({"error":"durable index unavailable"}),
                    ),
                }
            }
        })
        .post("/v1/crawl", move |req| {
            let s = service.clone();
            let t = token.clone();
            async move {
                if !authorized(&req, &t) {
                    return json(
                        StatusCode::UNAUTHORIZED,
                        serde_json::json!({"error":"unauthorized"}),
                    );
                }
                let input: CrawlReq = match serde_json::from_slice(req.body()) {
                    Ok(v) => v,
                    Err(_) => {
                        return json(
                            StatusCode::BAD_REQUEST,
                            serde_json::json!({"error":"invalid crawl request"}),
                        )
                    }
                };
                match s
                    .crawl(
                        &input.url,
                        input.max_pages.unwrap_or(10),
                        input.max_depth.unwrap_or(2),
                    )
                    .await
                {
                    Ok(out) => json(StatusCode::OK, out),
                    Err(e) => json(StatusCode::BAD_GATEWAY, serde_json::json!({"error":e})),
                }
            }
        }))
}
