//! Chrome DevTools Protocol capture backend over WebSocket.
//!
//! Attaches to any CDP endpoint: a webfold CDP server, a webfold-fleet pool address, or a real
//! Chromium (`ws://host:9222/devtools/browser/<id>` or a `/devtools/page/<id>` page endpoint).
//!
//! Per capture it opens a fresh target (browser endpoints), emulates the viewport
//! (`Emulation.setDeviceMetricsOverride`), colour scheme and locale, navigates
//! (`Page.navigate`), waits for load, and calls `Page.captureScreenshot`. Emulation commands
//! are best-effort: an endpoint that rejects or ignores them yields a warning, and the
//! screenshot size is checked against the request so a silently ignored viewport is reported.

use super::{
    validate_request, CaptureBackend, CaptureError, CaptureFuture, CaptureOutput, CaptureRequest,
    ConsoleEntry, NetworkEntry,
};
use base64::Engine as _;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;
use tokio::net::TcpStream;
use tokio::time::{timeout, Instant};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

/// How long to wait for a load signal before capturing anyway (with a warning).
const MAX_LOAD_WAIT_MS: u64 = 10_000;

/// Capture backend speaking CDP to a `ws://` endpoint.
#[derive(Debug, Clone)]
pub struct CdpBackend {
    pub endpoint: String,
}

impl CdpBackend {
    pub fn new(endpoint: impl Into<String>) -> Self {
        Self {
            endpoint: endpoint.into(),
        }
    }
}

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

#[derive(Default)]
struct PageState {
    loaded: bool,
    console: Vec<ConsoleEntry>,
    network: Vec<NetworkEntry>,
    by_request: HashMap<String, usize>,
}

impl PageState {
    fn absorb(&mut self, ev: &Value) {
        let Some(method) = ev["method"].as_str() else {
            return;
        };
        let p = &ev["params"];
        match method {
            "Page.loadEventFired" | "Page.frameStoppedLoading" => self.loaded = true,
            "Page.lifecycleEvent" if p["name"] == "load" => self.loaded = true,
            "Runtime.consoleAPICalled" => {
                let text = p["args"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|v| {
                                v["value"]
                                    .as_str()
                                    .map(str::to_string)
                                    .or_else(|| v["description"].as_str().map(str::to_string))
                                    .unwrap_or_else(|| v["value"].to_string())
                            })
                            .collect::<Vec<_>>()
                            .join(" ")
                    })
                    .unwrap_or_default();
                self.console.push(ConsoleEntry {
                    level: p["type"].as_str().unwrap_or("log").to_string(),
                    text,
                });
            }
            "Log.entryAdded" => self.console.push(ConsoleEntry {
                level: p["entry"]["level"].as_str().unwrap_or("info").to_string(),
                text: p["entry"]["text"].as_str().unwrap_or("").to_string(),
            }),
            "Network.requestWillBeSent" => {
                if let Some(id) = p["requestId"].as_str() {
                    self.by_request.insert(id.to_string(), self.network.len());
                    self.network.push(NetworkEntry {
                        url: p["request"]["url"].as_str().unwrap_or("").to_string(),
                        method: p["request"]["method"].as_str().unwrap_or("GET").to_string(),
                        status: None,
                        mime_type: None,
                        failed: false,
                        error: None,
                    });
                }
            }
            "Network.responseReceived" => {
                if let Some(i) = p["requestId"]
                    .as_str()
                    .and_then(|id| self.by_request.get(id))
                {
                    let e = &mut self.network[*i];
                    e.status = p["response"]["status"]
                        .as_u64()
                        .and_then(|s| u16::try_from(s).ok());
                    e.mime_type = p["response"]["mimeType"].as_str().map(str::to_string);
                }
            }
            "Network.loadingFailed" => {
                if let Some(i) = p["requestId"]
                    .as_str()
                    .and_then(|id| self.by_request.get(id))
                {
                    let e = &mut self.network[*i];
                    e.failed = true;
                    e.error = p["errorText"].as_str().map(str::to_string);
                }
            }
            _ => {}
        }
    }
}

struct Conn {
    ws: Ws,
    next_id: u64,
    session: Option<String>,
    state: PageState,
}

impl Conn {
    async fn read_one(&mut self) -> Result<Value, CaptureError> {
        loop {
            match self.ws.next().await {
                Some(Ok(Message::Text(t))) => {
                    return serde_json::from_str(&t)
                        .map_err(|e| CaptureError::Cdp(format!("invalid JSON from endpoint: {e}")))
                }
                Some(Ok(Message::Close(_))) | None => {
                    return Err(CaptureError::Cdp("endpoint closed the connection".into()))
                }
                Some(Ok(_)) => continue,
                Some(Err(e)) => return Err(CaptureError::Cdp(format!("websocket error: {e}"))),
            }
        }
    }

    /// Sends one command and waits for its response, recording any events that arrive first.
    async fn call(&mut self, method: &str, params: Value) -> Result<Value, CaptureError> {
        self.call_in(self.session.clone(), method, params).await
    }

    async fn call_in(
        &mut self,
        session: Option<String>,
        method: &str,
        params: Value,
    ) -> Result<Value, CaptureError> {
        self.next_id += 1;
        let id = self.next_id;
        let mut msg = json!({"id": id, "method": method, "params": params});
        if let Some(s) = &session {
            msg["sessionId"] = json!(s);
        }
        self.ws
            .send(Message::text(msg.to_string()))
            .await
            .map_err(|e| CaptureError::Cdp(format!("send {method}: {e}")))?;
        loop {
            let v = self.read_one().await?;
            if v["id"].as_u64() == Some(id) {
                if let Some(err) = v.get("error") {
                    return Err(CaptureError::Cdp(format!(
                        "{method}: {}",
                        err["message"].as_str().unwrap_or(&err.to_string())
                    )));
                }
                return Ok(v["result"].clone());
            }
            self.state.absorb(&v);
        }
    }

    /// Like `call` but a failure becomes a warning.
    async fn call_soft(&mut self, method: &str, params: Value, warnings: &mut Vec<String>) {
        if let Err(e) = self.call(method, params).await {
            warnings.push(format!("{method} not honoured by endpoint: {e}"));
        }
    }

    async fn wait_for_load(&mut self, max_ms: u64) -> bool {
        let deadline = Instant::now() + Duration::from_millis(max_ms);
        while !self.state.loaded {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            match timeout(left, self.read_one()).await {
                Ok(Ok(v)) => self.state.absorb(&v),
                Ok(Err(_)) | Err(_) => return false,
            }
        }
        true
    }

    /// Reads and records events for `ms` milliseconds (post-load settle).
    async fn settle(&mut self, ms: u64) {
        let deadline = Instant::now() + Duration::from_millis(ms);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            match timeout(left, self.read_one()).await {
                Ok(Ok(v)) => self.state.absorb(&v),
                _ => return,
            }
        }
    }
}

fn is_page_endpoint(endpoint: &str) -> bool {
    endpoint.contains("/devtools/page/")
}

async fn run(endpoint: &str, req: &CaptureRequest) -> Result<CaptureOutput, CaptureError> {
    let (ws, _) = tokio_tungstenite::connect_async(endpoint)
        .await
        .map_err(|e| CaptureError::Cdp(format!("connect {endpoint}: {e}")))?;
    let mut c = Conn {
        ws,
        next_id: 0,
        session: None,
        state: PageState::default(),
    };
    let mut warnings = Vec::new();
    let mut target_id = None;

    if !is_page_endpoint(endpoint) {
        let created = c
            .call("Target.createTarget", json!({"url": "about:blank"}))
            .await?;
        let tid = created["targetId"]
            .as_str()
            .ok_or_else(|| CaptureError::Cdp("Target.createTarget returned no targetId".into()))?
            .to_string();
        let attached = c
            .call(
                "Target.attachToTarget",
                json!({"targetId": tid, "flatten": true}),
            )
            .await?;
        c.session = attached["sessionId"].as_str().map(str::to_string);
        target_id = Some(tid);
    }

    let result = capture_on_target(&mut c, req, &mut warnings).await;

    if let Some(tid) = target_id {
        c.session = None;
        let _ = c.call("Target.closeTarget", json!({"targetId": tid})).await;
    }
    let _ = c.ws.close(None).await;

    let (image, html) = result?;
    Ok(CaptureOutput {
        image,
        html,
        console: std::mem::take(&mut c.state.console),
        network: std::mem::take(&mut c.state.network),
        warnings,
        backend: "cdp".to_string(),
    })
}

async fn capture_on_target(
    c: &mut Conn,
    req: &CaptureRequest,
    warnings: &mut Vec<String>,
) -> Result<(image::RgbaImage, Option<String>), CaptureError> {
    for domain in [
        "Page.enable",
        "Runtime.enable",
        "Network.enable",
        "Log.enable",
    ] {
        // Domain enables are best-effort; their events are a bonus.
        let _ = c.call(domain, json!({})).await;
    }

    let (vw, vh) = (req.viewport.width, req.viewport.height);
    c.call_soft(
        "Emulation.setDeviceMetricsOverride",
        json!({"width": vw, "height": vh, "deviceScaleFactor": req.scale, "mobile": false}),
        warnings,
    )
    .await;
    if matches!(req.theme.as_str(), "light" | "dark") {
        c.call_soft(
            "Emulation.setEmulatedMedia",
            json!({"features": [{"name": "prefers-color-scheme", "value": req.theme}]}),
            warnings,
        )
        .await;
    } else {
        warnings.push(format!(
            "theme '{}' is not light/dark; prefers-color-scheme not emulated",
            req.theme
        ));
    }
    c.call_soft(
        "Emulation.setLocaleOverride",
        json!({"locale": req.locale}),
        warnings,
    )
    .await;
    c.call_soft(
        "Network.setExtraHTTPHeaders",
        json!({"headers": {"Accept-Language": req.locale}}),
        warnings,
    )
    .await;

    let nav = c.call("Page.navigate", json!({"url": req.url})).await?;
    if let Some(err) = nav["errorText"].as_str().filter(|e| !e.is_empty()) {
        return Err(CaptureError::Cdp(format!(
            "navigation to {} failed: {err}",
            req.url
        )));
    }
    let wait = req.timeout_ms.min(MAX_LOAD_WAIT_MS);
    if !c.wait_for_load(wait).await {
        warnings.push(format!(
            "no load event within {wait} ms; captured the page as it was"
        ));
    }
    if req.wait_ms > 0 {
        c.settle(req.wait_ms).await;
    }

    let mut shot = json!({"format": "png", "fromSurface": true});
    if req.full_page {
        let m = c.call("Page.getLayoutMetrics", json!({})).await?;
        let size = if m["cssContentSize"].is_object() {
            &m["cssContentSize"]
        } else {
            &m["contentSize"]
        };
        let cw = size["width"].as_f64().unwrap_or(f64::from(vw)).max(1.0);
        let ch = size["height"]
            .as_f64()
            .unwrap_or(f64::from(vh))
            .max(1.0)
            .min(f64::from(req.max_full_page_height.max(vh)));
        shot["captureBeyondViewport"] = json!(true);
        shot["clip"] = json!({"x": 0, "y": 0, "width": cw, "height": ch, "scale": 1});
    }
    let reply = c.call("Page.captureScreenshot", shot).await?;
    let data = reply["data"]
        .as_str()
        .ok_or_else(|| CaptureError::Cdp("Page.captureScreenshot returned no data".into()))?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .map_err(|e| CaptureError::Cdp(format!("screenshot is not valid base64: {e}")))?;
    let image = image::load_from_memory(&bytes)?.to_rgba8();

    if !req.full_page {
        let want = (
            (f64::from(vw) * req.scale).round() as u32,
            (f64::from(vh) * req.scale).round() as u32,
        );
        if image.dimensions() != want {
            warnings.push(format!(
                "endpoint returned a {}x{} screenshot for a requested {}x{} viewport \
                 (Emulation.setDeviceMetricsOverride was ignored)",
                image.width(),
                image.height(),
                want.0,
                want.1
            ));
        }
    }

    let html = if req.collect_html {
        collect_html(c, warnings).await
    } else {
        None
    };
    // Pick up any late console/network events that arrived with the last responses.
    c.settle(20).await;
    Ok((image, html))
}

/// Page HTML: `document.documentElement.outerHTML` first (real browsers), then
/// `DOM.getDocument` + `DOM.getOuterHTML` for endpoints without a JavaScript runtime
/// (webfold's CDP server answers the former with an empty string).
async fn collect_html(c: &mut Conn, warnings: &mut Vec<String>) -> Option<String> {
    let via_js = c
        .call(
            "Runtime.evaluate",
            json!({"expression": "document.documentElement.outerHTML", "returnByValue": true}),
        )
        .await
        .ok()
        .and_then(|v| v["result"]["value"].as_str().map(str::to_string))
        .filter(|s| !s.trim().is_empty());
    if via_js.is_some() {
        return via_js;
    }
    let via_dom: Result<String, CaptureError> = async {
        let doc = c.call("DOM.getDocument", json!({"depth": 0})).await?;
        let node = doc["root"]["nodeId"]
            .as_i64()
            .ok_or_else(|| CaptureError::Cdp("DOM.getDocument returned no root nodeId".into()))?;
        let html = c.call("DOM.getOuterHTML", json!({"nodeId": node})).await?;
        html["outerHTML"]
            .as_str()
            .map(str::to_string)
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| CaptureError::Cdp("DOM.getOuterHTML returned no markup".into()))
    }
    .await;
    match via_dom {
        Ok(h) => Some(h),
        Err(e) => {
            warnings.push(format!(
                "page HTML unavailable from the endpoint ({e}); accessibility audit skipped"
            ));
            None
        }
    }
}

impl CaptureBackend for CdpBackend {
    fn name(&self) -> &str {
        "cdp"
    }

    fn capture<'a>(&'a self, req: &'a CaptureRequest) -> CaptureFuture<'a> {
        Box::pin(async move {
            validate_request(req)?;
            if !(self.endpoint.starts_with("ws://") || self.endpoint.starts_with("wss://")) {
                return Err(CaptureError::InvalidRequest(format!(
                    "CDP endpoint must be a ws:// or wss:// URL, got '{}'",
                    self.endpoint
                )));
            }
            timeout(
                Duration::from_millis(req.timeout_ms),
                run(&self.endpoint, req),
            )
            .await
            .map_err(|_| CaptureError::Timeout(req.timeout_ms))?
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_tracks_load_console_and_network_events() {
        let mut s = PageState::default();
        s.absorb(&json!({"method":"Runtime.consoleAPICalled","params":{"type":"error","args":[{"value":"boom"},{"description":"Error: x"}]}}));
        s.absorb(&json!({"method":"Log.entryAdded","params":{"entry":{"level":"warning","text":"deprecated"}}}));
        s.absorb(&json!({"method":"Network.requestWillBeSent","params":{"requestId":"1","request":{"url":"http://a/","method":"GET"}}}));
        s.absorb(&json!({"method":"Network.responseReceived","params":{"requestId":"1","response":{"status":404,"mimeType":"text/html"}}}));
        s.absorb(&json!({"method":"Network.requestWillBeSent","params":{"requestId":"2","request":{"url":"http://a/x.js","method":"GET"}}}));
        s.absorb(&json!({"method":"Network.loadingFailed","params":{"requestId":"2","errorText":"net::ERR_FAILED"}}));
        assert!(!s.loaded);
        s.absorb(&json!({"method":"Page.loadEventFired","params":{}}));
        assert!(s.loaded);
        assert_eq!(
            s.console[0],
            ConsoleEntry {
                level: "error".into(),
                text: "boom Error: x".into()
            }
        );
        assert_eq!(s.console[1].level, "warning");
        assert_eq!(s.network[0].status, Some(404));
        assert!(s.network[1].failed && s.network[1].error.as_deref() == Some("net::ERR_FAILED"));
    }

    #[test]
    fn page_endpoints_are_detected() {
        assert!(is_page_endpoint("ws://h:9222/devtools/page/ABC"));
        assert!(!is_page_endpoint("ws://h:9222/devtools/browser/ABC"));
        assert!(!is_page_endpoint("ws://h:9222"));
    }
}
