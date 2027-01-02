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

/// Separate opt-in listener for one trusted operator. Never mount on the shared
/// search server. Possession of the token grants access to the operator profile.
#[cfg(feature = "view")]
pub async fn serve_browser(port: u16) -> Result<(), String> {
    use serde_json::{json, Value};
    use tokio::sync::{mpsc, oneshot};
    let token = std::env::var("WEBFOLD_BROWSER_TOKEN")
        .ok()
        .filter(|v| v.len() >= 32 && v.bytes().all(|c| c.is_ascii_graphic()))
        .ok_or("WEBFOLD_BROWSER_TOKEN requires at least 32 printable non-space ASCII bytes")?;
    let eval_token = token.clone();
    type Call = (Value, oneshot::Sender<Result<Value, String>>);
    let (tx, mut rx) = mpsc::channel::<Call>(1);
    std::thread::Builder::new()
        .name("view-operator".into())
        .spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            let mut browser = crate::cdp::LocalBrowser::default();
            runtime.block_on(async move {
                while let Some((args, reply)) = rx.recv().await {
                    if !reply.is_closed() {
                        let _ = reply.send(browser.execute(args).await);
                    }
                }
            });
        })
        .map_err(|e| e.to_string())?;
    let routes = Router::new()
        .post("/v1/browser", move |req| {
            let tx = tx.clone();
            let allowed = authorized(&req, &token);
            async move {
                if !allowed {
                    return json(StatusCode::UNAUTHORIZED, json!({"error":"unauthorized"}));
                }
                let Ok(args) = serde_json::from_slice::<Value>(req.body()) else {
                    return json(StatusCode::BAD_REQUEST, json!({"error":"invalid JSON"}));
                };
                let (reply, recv) = oneshot::channel();
                if req.body().len() > 8192 {
                    return json(
                        StatusCode::BAD_REQUEST,
                        json!({"error":"operation too large"}),
                    );
                }
                if tx.try_send((args, reply)).is_err() {
                    return json(
                        StatusCode::SERVICE_UNAVAILABLE,
                        json!({"error":"browser busy or unavailable"}),
                    );
                }
                match recv.await {
                    Ok(Ok(v)) => json(StatusCode::OK, v),
                    Ok(Err(e)) => json(StatusCode::BAD_REQUEST, json!({"error":e})),
                    Err(_) => json(
                        StatusCode::SERVICE_UNAVAILABLE,
                        json!({"error":"browser stopped, outcome unknown"}),
                    ),
                }
            }
        })
        .post("/v1/eval", move |req| {
            let allowed = authorized(&req, &eval_token);
            async move {
                if !allowed {
                    return json(StatusCode::UNAUTHORIZED, json!({"error":"unauthorized"}));
                }
                if req.body().len() > 1048576 {
                    return json(
                        StatusCode::BAD_REQUEST,
                        json!({"error":"evaluation too large"}),
                    );
                }
                match serde_json::from_slice::<Value>(req.body())
                    .map_err(|_| "invalid JSON".to_owned())
                    .and_then(|v| crate::evaluation::inline(&v))
                {
                    Ok(v) => json(StatusCode::OK, v),
                    Err(e) => json(StatusCode::BAD_REQUEST, json!({"error":e})),
                }
            }
        });
    crate::router::serve((std::net::Ipv4Addr::LOCALHOST, port), routes).await
}
