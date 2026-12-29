//! Separate stateless native homepage read service; no active audit, browser or paid backend.
#![forbid(unsafe_code)]
use serde::{Deserialize, Serialize};
use servelet_core::{HeaderName, HeaderValue, Request, Response, StatusCode};
use servelet_router::Router;
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    io::AsyncReadExt,
    process::Command,
    sync::{Mutex, Semaphore},
};
use webfold_core::{
    fetch::{native::NativeFetcher, AcquisitionLimits, FetchOptions},
    render, to_blocks,
};

// Compile the existing public owner sources directly rather than linking the full
// search/scanner/browser stack or copying a second rules implementation.
#[path = "../../../../crates/webfold-seo/src/seo_rules/a11y/aria.rs"]
#[allow(dead_code)]
mod aria;
#[allow(dead_code)]
mod dataset;
#[path = "../../../../crates/webfold-seo/src/seo_rules/a11y/html.rs"]
#[allow(dead_code)]
mod html;
#[path = "../../../../crates/webfold-seo/src/seo_rules/a11y/names.rs"]
#[allow(dead_code)]
mod names;
pub mod passive;
#[path = "../../../../crates/webfold-seo/src/seo_rules/a11y/rules.rs"]
#[allow(dead_code)]
mod rules;
#[path = "../../../../crates/webfold-seo/src/seo.rs"]
#[allow(dead_code)]
mod seo;

pub const PROFILE: &str = "homepage-native-read-v1";
pub const BODY_CAP: usize = 512 * 1024;
pub const MARKDOWN_CAP: usize = 256 * 1024;
pub const RESPONSE_CAP: usize = 512 * 1024;
pub const REQUEST_CAP: usize = 2048;
const TIMEOUT: Duration = Duration::from_secs(16);
const ACQUIRE_MS: u64 = 12_000;
const PATH: &str = "/v1/web/scrape";
const AUDIT_PATH: &str = "/v1/web/audit";

type Error = &'static str;
type ReadResult = Result<Receipt, Error>;

/// Canonical DNS homepage only, no paths/query/userinfo/IP literals/custom ports.
/// Network admission is independently enforced by the actual native fetcher at dial time.
pub fn canonical_homepage(s: &str) -> Result<String, Error> {
    if s.len() > 253
        || s.is_empty()
        || s.bytes().any(|b| {
            !b.is_ascii()
                || b.is_ascii_whitespace()
                || b.is_ascii_control()
                || b"@?#\\%".contains(&b)
        })
    {
        return Err("invalid_url");
    }
    let raw = s.strip_prefix("https://").ok_or("invalid_url")?;
    let authority = raw.strip_suffix('/').unwrap_or(raw);
    if authority.contains('/') || authority.contains(':') || authority.ends_with('.') {
        return Err("invalid_url");
    }
    let u = url::Url::parse(s).map_err(|_| "invalid_url")?;
    let Some(url::Host::Domain(host)) = u.host() else {
        return Err("invalid_url");
    };
    if u.scheme() != "https"
        || u.path() != "/"
        || u.port().is_some()
        || !u.username().is_empty()
        || u.password().is_some()
    {
        return Err("invalid_url");
    }
    let labels = host.split('.').collect::<Vec<_>>();
    if labels.len() < 2
        || labels.iter().any(|l| {
            l.is_empty()
                || l.len() > 63
                || l.starts_with('-')
                || l.ends_with('-')
                || !l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    {
        return Err("invalid_url");
    }
    let tld = labels.last().ok_or("invalid_url")?;
    if tld.len() < 2
        || !tld.bytes().all(|b| b.is_ascii_alphabetic())
        || [
            "local",
            "localhost",
            "internal",
            "test",
            "invalid",
            "example",
            "home",
            "lan",
            "arpa",
            "onion",
        ]
        .contains(tld)
    {
        return Err("invalid_url");
    }
    Ok(format!("https://{host}/"))
}
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub status: String,
    pub profile: String,
    pub url: String,
    pub source: String,
    pub http_status: u16,
    pub media_type: String,
    pub source_bytes: usize,
    pub source_sha256: String,
    pub markdown: String,
    pub markdown_bytes: usize,
    pub blocks: usize,
    pub request_attempts: usize,
    pub redirects_followed: usize,
    pub streamed: bool,
    pub content_observed: bool,
    pub browser_render: String,
    pub full_audit: String,
    pub billing_status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub static_audit: Option<passive::StaticAudit>,
}
impl Receipt {
    fn verify(&self, target: &str, audit: bool) -> bool {
        self.status == "complete"
            && self.profile == PROFILE
            && self.url == target
            && self.source == "webfold-core"
            && (200..=299).contains(&self.http_status)
            && self.media_type == "text/html"
            && (1..=BODY_CAP).contains(&self.source_bytes)
            && self.source_sha256.len() == 64
            && self
                .source_sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            && self.markdown_bytes == self.markdown.len()
            && self.markdown_bytes <= MARKDOWN_CAP
            && self.blocks <= BODY_CAP
            && self.request_attempts == 1
            && self.redirects_followed == 0
            && self.streamed
            && self.content_observed == !self.markdown.trim().is_empty()
            && self.browser_render == "not_executed"
            && self.full_audit == "not_executed"
            && self.billing_status == "not_committed"
            && match (&self.static_audit, audit) {
                (Some(a), true) => a.verify(),
                (None, false) => true,
                _ => false,
            }
    }
}
fn hex(b: &[u8]) -> String {
    b.iter().map(|v| format!("{v:02x}")).collect()
}
/// Only the private child entrypoint invokes this with a caller URL; it re-validates syntax,
/// disables every redirect/proxy/credential and uses the existing strict destination policy.
pub async fn read_public(target: &str, audit: bool) -> ReadResult {
    // Independently reject an accidentally widened embedding policy. The private
    // production child never changes it; fixture-only reads use the internal seam.
    if webfold_core::hop_guard::destination_policy()
        != webfold_core::hop_guard::DestinationPolicy::default()
    {
        return Err("destination_policy_refused");
    }
    if canonical_homepage(target)? != target {
        return Err("invalid_url");
    }
    read_exact(target, audit).await
}
async fn read_exact(target: &str, audit: bool) -> ReadResult {
    let options = FetchOptions {
        follow_redirects: false,
        max_redirects: 0,
        proxy: None,
        timeout_ms: ACQUIRE_MS,
        user_agent: Some("WebfoldNativeRead/0.1".into()),
        ..Default::default()
    };
    let limits = AcquisitionLimits {
        max_body_bytes: BODY_CAP,
        deadline_ms: ACQUIRE_MS,
        stream_body: true,
    };
    let env = NativeFetcher::new()
        .with_keep_alive(false)
        .acquire(target, &options, &limits)
        .await
        .map_err(|_| "acquisition_refused")?;
    if env.requested_url != target
        || env.final_url != target
        || env.hops.len() != 1
        || env.hops[0].url != target
        || !env.withheld_credentials.is_empty()
        || env.hops[0].credential_origin.is_some()
        || !env.streamed
        || env.body_bytes != env.response.body.len()
        || env.body_bytes == 0
        || env.body_bytes > BODY_CAP
        || !(200..=299).contains(&env.response.status)
    {
        return Err("acquisition_refused");
    }
    let types = env
        .response
        .headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("content-type"))
        .map(|(_, v)| v.as_str())
        .collect::<Vec<_>>();
    if types.len() != 1 {
        return Err("content_type_refused");
    }
    let mut parts = types[0].split(';').map(str::trim);
    if !parts
        .next()
        .is_some_and(|x| x.eq_ignore_ascii_case("text/html"))
    {
        return Err("content_type_refused");
    }
    for p in parts {
        if let Some((k, v)) = p.split_once('=') {
            if k.trim().eq_ignore_ascii_case("charset")
                && !v.trim().trim_matches('"').eq_ignore_ascii_case("utf-8")
            {
                return Err("charset_refused");
            }
        } else if !p.is_empty() {
            return Err("content_type_refused");
        }
    }
    let html = std::str::from_utf8(&env.response.body).map_err(|_| "charset_refused")?;
    let blocks = to_blocks(html, target);
    let (markdown, kept, _) = render(&blocks, None, 1);
    if markdown.len() > MARKDOWN_CAP {
        return Err("output_refused");
    }
    let static_audit = audit.then(|| passive::analyze(target, &markdown, html));
    let r = Receipt {
        status: "complete".into(),
        profile: PROFILE.into(),
        url: target.into(),
        source: "webfold-core".into(),
        http_status: env.response.status,
        media_type: "text/html".into(),
        source_bytes: env.body_bytes,
        source_sha256: hex(&Sha256::digest(&env.response.body)),
        markdown_bytes: markdown.len(),
        content_observed: !markdown.trim().is_empty(),
        markdown,
        blocks: kept,
        request_attempts: 1,
        redirects_followed: 0,
        streamed: env.streamed,
        browser_render: "not_executed".into(),
        full_audit: "not_executed".into(),
        billing_status: "not_committed".into(),
        static_audit,
    };
    if !r.verify(target, audit)
        || serde_json::to_vec(&r).map_err(|_| "output_refused")?.len() > RESPONSE_CAP
    {
        return Err("output_refused");
    }
    Ok(r)
}
/// Outer process deadline also bounds a synchronous resolver that doesn't honor an async timeout.
/// The child gets no API secret, arbitrary environment or caller headers.
async fn run_child(target: String, audit: bool) -> ReadResult {
    let mut child = Command::new(std::env::current_exe().map_err(|_| "runner_unavailable")?)
        .arg(if audit {
            "--child-audit"
        } else {
            "--child-read"
        })
        .arg(&target)
        .env_clear()
        .env("LANG", "C.UTF-8")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| "runner_unavailable")?;
    let result = tokio::time::timeout(TIMEOUT, async {
        let stdout = child.stdout.take().ok_or("runner_unavailable")?;
        let mut bytes = Vec::new();
        stdout
            .take(RESPONSE_CAP as u64 + 1)
            .read_to_end(&mut bytes)
            .await
            .map_err(|_| "runner_unavailable")?;
        if bytes.len() > RESPONSE_CAP {
            return Err("output_refused");
        }
        if !child
            .wait()
            .await
            .map_err(|_| "runner_unavailable")?
            .success()
        {
            return Err("acquisition_refused");
        }
        let r: Receipt = serde_json::from_slice(&bytes).map_err(|_| "receipt_refused")?;
        if !r.verify(&target, audit) {
            return Err("receipt_refused");
        }
        Ok(r)
    })
    .await;
    match result {
        Ok(Ok(r)) => Ok(r),
        Ok(Err(e)) => {
            let _ = child.kill().await;
            Err(e)
        }
        Err(_) => {
            let _ = child.kill().await;
            Err("deadline_exceeded")
        }
    }
}
#[derive(Clone)]
pub struct Config {
    token_hash: [u8; 32],
    targets: Vec<String>,
}
impl Config {
    pub fn new(secret: &str, targets: Vec<String>) -> Result<Self, Error> {
        if !(32..=256).contains(&secret.len())
            || !secret.bytes().all(|b| (33..=126).contains(&b))
            || targets.is_empty()
            || targets.len() > 16
        {
            return Err("invalid_config");
        }
        let mut valid = Vec::new();
        for v in targets {
            let c = canonical_homepage(&v)?;
            if c != v || valid.contains(&c) {
                return Err("invalid_config");
            }
            valid.push(c)
        }
        Ok(Self {
            token_hash: Sha256::digest(format!("Bearer {secret}")).into(),
            targets: valid,
        })
    }
    fn authorized(&self, req: &Request) -> bool {
        if ["cookie", "x-api-key", "proxy-authorization"]
            .iter()
            .any(|h| req.headers().get(*h).is_some())
        {
            return false;
        }
        let Some(v) = req
            .headers()
            .get("authorization")
            .and_then(|v| v.to_str().ok())
        else {
            return false;
        };
        if v.len() > 263 {
            return false;
        }
        Sha256::digest(v.as_bytes())
            .iter()
            .zip(self.token_hash)
            .fold(0u8, |a, (x, y)| a | (x ^ y))
            == 0
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    url: String,
}
fn json(status: u16, value: serde_json::Value) -> Response {
    Response::new(
        StatusCode::from_u16(status).expect("fixed HTTP status"),
        value.to_string(),
    )
    .with_header(
        HeaderName::from_static("content-type"),
        HeaderValue::from_static("application/json"),
    )
    .with_header(
        HeaderName::from_static("cache-control"),
        HeaderValue::from_static("no-store"),
    )
    .with_header(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    )
    .with_header(
        HeaderName::from_static("connection"),
        HeaderValue::from_static("close"),
    )
}
fn fail(status: u16, code: &str) -> Response {
    json(status, serde_json::json!({"status":"error","error":code}))
}
type Runner =
    Arc<dyn Fn(String, bool) -> Pin<Box<dyn Future<Output = ReadResult> + Send>> + Send + Sync>;
fn router(config: Config, runner: Runner, parse: fn(&str) -> Result<String, Error>) -> Router {
    let config = Arc::new(config);
    let ready = config.clone();
    let permits = Arc::new(Semaphore::new(1));
    let history = Arc::new(Mutex::new(VecDeque::<Instant>::new()));
    let handler = move |req: Request| {
        let c = config.clone();
        let run = runner.clone();
        let permits = permits.clone();
        let history = history.clone();
        async move {
            let audit = match req.uri().path_and_query() {
                PATH => false,
                AUDIT_PATH => true,
                _ => return fail(404, "not_found"),
            };
            if !c.authorized(&req) {
                return fail(401, "unauthorized");
            }
            if !req
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| {
                    v.split(';')
                        .next()
                        .is_some_and(|s| s.trim().eq_ignore_ascii_case("application/json"))
                })
            {
                return fail(400, "invalid_request");
            }
            if req.body().len() > REQUEST_CAP {
                return fail(413, "request_too_large");
            }
            let Ok(input) = serde_json::from_slice::<Input>(req.body()) else {
                return fail(400, "invalid_request");
            };
            let Ok(target) = parse(&input.url) else {
                return fail(400, "invalid_url");
            };
            if !c.targets.contains(&target) {
                return fail(403, "target_not_enabled");
            }
            let Ok(_permit) = permits.try_acquire_owned() else {
                return fail(429, "rate_limited");
            };
            {
                let Ok(mut h) = history.try_lock() else {
                    return fail(429, "rate_limited");
                };
                let now = Instant::now();
                while h
                    .front()
                    .is_some_and(|t| now.duration_since(*t) >= Duration::from_secs(3600))
                {
                    h.pop_front();
                }
                if h.len() >= 40
                    || h.iter()
                        .filter(|t| now.duration_since(**t) < Duration::from_secs(60))
                        .count()
                        >= 6
                {
                    return fail(429, "rate_limited");
                }
                h.push_back(now);
            }
            match run(target.clone(), audit).await {
                Ok(r) if r.verify(&target, audit) => match serde_json::to_value(r) {
                    Ok(v) => json(200, v),
                    Err(_) => fail(502, "receipt_refused"),
                },
                _ => fail(502, "acquisition_refused"),
            }
        }
    };
    Router::new().get("/ready",move|req|{let c=ready.clone();async move{if req.uri().path_and_query()!="/ready"{return fail(404,"not_found")}if !c.authorized(&req){return fail(401,"unauthorized")}json(200,serde_json::json!({"status":"configured","profile":PROFILE,"mode":"operator-exact-homepage","network_live_verified":false}))}}).post(PATH,handler.clone()).post(AUDIT_PATH,handler)
}
pub fn production_router(config: Config) -> Router {
    router(
        config,
        Arc::new(|target, audit| Box::pin(run_child(target, audit))),
        canonical_homepage,
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use webfold_core::hop_guard::{set_destination_policy, DestinationPolicy};
    fn fixture(response: Vec<u8>, hits: Arc<AtomicUsize>) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            hits.fetch_add(1, Ordering::SeqCst);
            let mut request = Vec::new();
            let mut next = [0; 1024];
            while !request.windows(4).any(|x| x == b"\r\n\r\n") {
                let n = s.read(&mut next).unwrap();
                assert!(n > 0);
                request.extend_from_slice(&next[..n]);
                assert!(request.len() <= 8192);
            }
            assert!(request.starts_with(b"GET / HTTP/1.1\r\n"));
            assert!(!String::from_utf8_lossy(&request)
                .to_ascii_lowercase()
                .contains("authorization:"));
            assert!(!String::from_utf8_lossy(&request)
                .to_ascii_lowercase()
                .contains("cookie:"));
            s.write_all(&response).unwrap();
            let _ = s.shutdown(std::net::Shutdown::Write);
        });
        format!("http://{addr}/")
    }
    fn http(status: &str, body: &[u8]) -> Vec<u8> {
        let mut b=format!("HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",body.len()).into_bytes();
        b.extend(body);
        b
    }
    fn fixture_parse(s: &str) -> Result<String, Error> {
        let u = url::Url::parse(s).map_err(|_| "invalid_url")?;
        if u.scheme() != "http"
            || u.host_str() != Some("127.0.0.1")
            || u.path() != "/"
            || u.port().is_none()
            || u.query().is_some()
        {
            return Err("invalid_url");
        }
        Ok(s.into())
    }
    async fn request(r: Router, method: &str, path: &str, auth: bool, body: &str) -> (u16, String) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (mut a, b) = tokio::io::duplex(64 * 1024);
        tokio::spawn(servelet_h1::serve_connection_with_limits(
            b,
            r,
            None,
            servelet_h1::RequestLimits {
                max_body_bytes: REQUEST_CAP,
                ..Default::default()
            },
        ));
        let h=format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n{}\r\n{body}",body.len(),if auth{"Authorization: Bearer synthetic-private-token-32-bytes-only\r\n"}else{""});
        a.write_all(h.as_bytes()).await.unwrap();
        let mut bytes = Vec::new();
        tokio::time::timeout(Duration::from_secs(5), a.read_to_end(&mut bytes))
            .await
            .unwrap()
            .unwrap();
        let head = String::from_utf8(bytes).unwrap();
        let status = head.split_whitespace().nth(1).unwrap().parse().unwrap();
        (status, head)
    }
    #[test]
    fn url_admission() {
        for s in [
            "http://webfold.ai/",
            "https://127.0.0.1/",
            "https://[::1]/",
            "https://example.com:443/",
            "https://example.com@evil.com/",
            "https://x.internal/",
            "https://example.com/a",
            "https://example.com/?q=1",
            "https://example.com/#x",
            "https://%65xample.com/",
        ] {
            assert!(canonical_homepage(s).is_err(), "{s}")
        }
        assert_eq!(
            canonical_homepage("https://Webfold.ai").unwrap(),
            "https://webfold.ai/"
        );
    }
    #[test]
    fn dns_authority_mixed_and_rebinding_controls() {
        use webfold_core::net_policy::{authorize_with, connect_to};
        let p = DestinationPolicy::default();
        let public = "8.8.8.8:443".parse().unwrap();
        let other = "1.1.1.1:443".parse().unwrap();
        let private = "10.0.0.1:443".parse().unwrap();
        // Resolver injection only: no actual external DNS or socket contact.
        assert!(
            authorize_with("https://example.com/", None, p, |_, _| Ok(vec![
                public, private
            ]))
            .is_err()
        );
        let h = authorize_with("https://example.com/", None, p, |_, _| Ok(vec![public])).unwrap();
        assert_eq!(h.pin, public);
        assert!(connect_to(&h, &[private]).is_err());
        assert!(connect_to(&h, &[other]).is_err());
        assert_eq!(connect_to(&h, &[public]).unwrap(), public);
    }
    #[tokio::test]
    async fn actual_fixture_and_wire_boundary() {
        set_destination_policy(DestinationPolicy::default());
        assert!(read_exact("http://127.0.0.1:1/", false).await.is_err());
        let hits = Arc::new(AtomicUsize::new(0));
        let target=fixture(http("200 OK",b"<html><head><title>Fixture</title></head><body><main><h1>Actual homepage</h1><p>Read this text.</p><script>do_not_run()</script></main></body></html>"),hits.clone());
        // Real test-only HTTP fixture admitted by operator Rust setup; production canonical URL rejects it.
        assert!(read_public(&target, false).await.is_err());
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        set_destination_policy(DestinationPolicy { loopback: true });
        assert_eq!(
            read_public("https://example.com/", false)
                .await
                .unwrap_err(),
            "destination_policy_refused"
        ); // no DNS or socket with widened policy
        let conf = Config {
            token_hash: Sha256::digest(b"Bearer synthetic-private-token-32-bytes-only").into(),
            targets: vec![target.clone()],
        };
        let r = router(
            conf,
            Arc::new(|u, audit| Box::pin(async move { read_exact(&u, audit).await })),
            fixture_parse,
        );
        let body = serde_json::json!({"url":target}).to_string();
        assert_eq!(request(r.clone(), "POST", PATH, false, &body).await.0, 401);
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        assert_eq!(
            request(
                r.clone(),
                "POST",
                PATH,
                true,
                "{\"url\":\"http://127.0.0.1:1/\"}"
            )
            .await
            .0,
            403
        );
        assert_eq!(
            request(
                r.clone(),
                "POST",
                PATH,
                true,
                "{\"url\":\"http://127.0.0.1:1/\",\"html\":\"fake\"}"
            )
            .await
            .0,
            400
        );
        let (status, out) = request(r, "POST", PATH, true, &body).await;
        assert_eq!(status, 200, "{out}");
        assert!(
            out.contains("Actual homepage")
                && out.contains("Read this text")
                && !out.contains("do_not_run")
        );
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        let audit_hits = Arc::new(AtomicUsize::new(0));
        let page=b"<!doctype html><html lang='en'><head><title>Homepage audit fixture</title><meta name='robots' content='noindex'><script type='application/ld+json'>{\"@type\":\"Organization\"}</script></head><body><main><h1>Readable source</h1><img src='/secret.png'><button></button><input type='text'><a href='/linked'></a><h3>Skipped heading</h3></main></body></html>";
        let audit_target = fixture(http("200 OK", page), audit_hits.clone());
        let audit_router = router(
            Config {
                token_hash: Sha256::digest(b"Bearer synthetic-private-token-32-bytes-only").into(),
                targets: vec![audit_target.clone()],
            },
            Arc::new(|u, audit| Box::pin(async move { read_exact(&u, audit).await })),
            fixture_parse,
        );
        let audit_body = serde_json::json!({"url":audit_target}).to_string();
        assert_eq!(
            request(audit_router.clone(), "POST", AUDIT_PATH, false, &audit_body)
                .await
                .0,
            401
        );
        assert_eq!(audit_hits.load(Ordering::SeqCst), 0);
        assert_eq!(
            request(
                audit_router.clone(),
                "POST",
                "/v1/web/audit?q=bad",
                true,
                &audit_body
            )
            .await
            .0,
            404
        );
        let (status, out) = request(audit_router, "POST", AUDIT_PATH, true, &audit_body).await;
        assert_eq!(status, 200, "{out}");
        let receipt: Receipt = serde_json::from_str(out.split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(receipt.source_sha256, hex(&Sha256::digest(page)));
        assert!(receipt.verify(&audit_target, true));
        assert!(!receipt.verify(&audit_target, false));
        let a = receipt.static_audit.unwrap();
        assert_eq!(a.detected_json_ld_blocks, 1);
        assert!(a
            .seo_signals
            .iter()
            .any(|s| s.code == "NOINDEX" && s.severity == "fail"));
        assert!(a.seo_signals.iter().any(|s| s.code == "MISSING_DESC"));
        for name in ["image_alt", "button_name", "form_label", "heading_order"] {
            assert!(
                a.accessibility_markup
                    .iter()
                    .any(|c| c.concept == name && c.observed_issue_count > 0),
                "{name}: {a:?}"
            );
        }
        assert!(a.not_executed.contains(&"wcag_conformance".into()));
        assert_eq!(audit_hits.load(Ordering::SeqCst), 1);
        // Same-origin redirect and overlong declared response both refused without second-hop requests.
        let skipped = Arc::new(AtomicUsize::new(0));
        let next = fixture(http("200 OK", b"never fetched"), skipped.clone());
        let redirected=fixture(format!("HTTP/1.1 302 Found\r\nLocation: {next}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes(),hits.clone());
        assert!(read_exact(&redirected, false).await.is_err());
        assert_eq!(skipped.load(Ordering::SeqCst), 0);
        let too_big=fixture(format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",BODY_CAP+1).into_bytes(),hits.clone());
        assert!(read_exact(&too_big, false).await.is_err());
        assert!(read_exact("http://169.254.169.254/", false).await.is_err()); // policy rejection before any connection
        set_destination_policy(DestinationPolicy::default());
    }
}
