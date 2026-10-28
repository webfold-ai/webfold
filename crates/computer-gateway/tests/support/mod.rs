#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A live gateway on a loopback port, a tiny HTTP client, and a WebSocket-to-RFB adapter.

use computer_gateway::audit::GatewayAudit;
use computer_gateway::config::{AuditConfig, ShipConfig, TamperPolicy, WorkloadPreset};
use computer_gateway::{server, AppState, GatewayConfig};
use computer_rfb::client::RfbClient;
use computer_session::{ComputerManager, ManagerLimits};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::net::TcpStream;
use tokio::sync::oneshot;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::WebSocketConfig;
use tokio_tungstenite::tungstenite::Message;

pub const TENANT: &str = "acme";
pub const ORIGIN: &str = "https://app.test";

pub struct Fixture {
    pub addr: SocketAddr,
    pub mgr: Arc<ComputerManager>,
    pub state: Arc<AppState>,
    pub base: tempfile::TempDir,
    pub audit: Option<Arc<GatewayAudit>>,
    stop: Option<oneshot::Sender<()>>,
}

/// What an audited fixture needs to know.
#[derive(Clone, Default)]
pub struct AuditOpts {
    pub ship: Option<ShipConfig>,
    pub fail_grace_secs: Option<u64>,
    /// Adjusts the audit section (key source, trust list, ...) given the fixture's directory.
    #[allow(clippy::type_complexity)]
    pub tweak: Option<Arc<dyn Fn(&mut AuditConfig, &std::path::Path) + Send + Sync>>,
}

impl Fixture {
    pub async fn start() -> Fixture {
        Self::start_with(|_| {}).await
    }

    pub async fn start_with(tweak: impl FnOnce(&mut GatewayConfig)) -> Fixture {
        Self::start_full(tweak, None).await
    }

    /// A gateway whose Computers have a durable, anchored audit under the fixture's directory.
    pub async fn start_audited(tweak: impl FnOnce(&mut GatewayConfig)) -> Fixture {
        Self::start_full(tweak, Some(AuditOpts::default())).await
    }

    pub fn audit_dir(&self) -> PathBuf {
        self.base.path().join("audit")
    }

    pub fn anchor_dir(&self) -> PathBuf {
        self.base.path().join("anchors")
    }

    pub async fn start_full(
        tweak: impl FnOnce(&mut GatewayConfig),
        audited: Option<AuditOpts>,
    ) -> Fixture {
        Self::start_built(tweak, audited, |c| {
            computer_gateway::backends::build(c).unwrap()
        })
        .await
    }

    /// Like [`Fixture::start_full`], with the backend built by the caller from the final config.
    pub async fn start_built(
        tweak: impl FnOnce(&mut GatewayConfig),
        audited: Option<AuditOpts>,
        make_backend: impl FnOnce(&GatewayConfig) -> Arc<dyn computer_session::ComputerBackend>,
    ) -> Fixture {
        let base = tempfile::tempdir().unwrap();
        let mut cfg = GatewayConfig {
            listen: "127.0.0.1:0".parse().unwrap(),
            session_dir: base.path().join("sessions"),
            allowed_origins: vec![ORIGIN.to_string()],
            rate_upgrades: computer_gateway::config::Bucket {
                per_second: 200.0,
                burst: 400.0,
            },
            rate_requests: computer_gateway::config::Bucket {
                per_second: 500.0,
                burst: 1000.0,
            },
            max_ws_frame_bytes: 64 * 1024,
            ..GatewayConfig::default()
        };
        cfg.workloads.insert(
            "probe".into(),
            WorkloadPreset {
                program: PathBuf::from(env!("CARGO_BIN_EXE_computer-probe")),
                args: vec![],
                env: Default::default(),
            },
        );
        cfg.workloads.insert(
            "sleeper".into(),
            WorkloadPreset {
                program: PathBuf::from("/bin/sleep"),
                args: vec!["300".into()],
                env: Default::default(),
            },
        );
        if let Some(opts) = &audited {
            let key = base.path().join("keys/anchor.key");
            std::fs::create_dir_all(key.parent().unwrap()).unwrap();
            computer_audit::FileKeyProvider::create(&key, computer_audit::DEFAULT_KEY_NAME)
                .unwrap();
            cfg.audit = Some(AuditConfig {
                dir: base.path().join("audit"),
                anchor_dir: base.path().join("anchors"),
                key_file: Some(key),
                key_kleis: None,
                key_signer: None,
                trust_list: None,
                anchor_every_events: 64,
                anchor_interval_secs: 30,
                anchor_on_transition: true,
                fail_grace_secs: opts.fail_grace_secs.unwrap_or(60),
                on_tamper: TamperPolicy::Refuse,
                ship: opts.ship.clone(),
            });
            if let (Some(t), Some(a)) = (&opts.tweak, cfg.audit.as_mut()) {
                t(a, base.path());
            }
        }
        tweak(&mut cfg);
        cfg.validate().unwrap();
        let backend = make_backend(&cfg);
        let audit = cfg.audit.as_ref().map(|a| GatewayAudit::open(a).unwrap());
        let mut manager = ComputerManager::new(
            backend,
            ManagerLimits {
                max_total: cfg.max_computers,
                max_per_tenant: cfg.max_computers_per_tenant,
            },
        );
        if let Some(a) = &audit {
            manager = manager.with_audit(a.factory());
        }
        if let Some(w) = &cfg.warm_pool {
            let class = computer_gateway::app::default_spec(&cfg).unwrap();
            manager = manager
                .with_pool(
                    computer_session::PoolConfig::new(Duration::from_secs(w.max_idle_secs))
                        .class(class, w.size),
                )
                .unwrap();
        }
        let mgr = Arc::new(manager);
        let state = AppState::new(cfg.clone(), mgr.clone());
        let listener = server::bind(cfg.listen).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (stop, rx) = oneshot::channel();
        let st = state.clone();
        tokio::spawn(async move {
            server::serve(st, listener, async {
                let _ = rx.await;
            })
            .await;
        });
        let m = mgr.clone();
        tokio::spawn(async move {
            let mut t = tokio::time::interval(Duration::from_millis(250));
            loop {
                t.tick().await;
                let m = m.clone();
                let _ = tokio::task::spawn_blocking(move || m.tick()).await;
            }
        });
        Fixture {
            addr,
            mgr,
            state,
            base,
            audit,
            stop: Some(stop),
        }
    }

    pub fn session_dir(&self, id: &str) -> PathBuf {
        self.base.path().join("sessions").join(id)
    }

    /// Creates a Computer running the probe (or `workload`) and returns its id.
    pub async fn create(&self, body: Value) -> (u16, Value) {
        let r = http(
            self.addr,
            "POST",
            "/v1/computers",
            &[("x-ptyktos-tenant", TENANT)],
            Some(body.to_string().as_bytes()),
        )
        .await;
        (r.status, r.json())
    }

    pub async fn create_probe(&self) -> String {
        let (status, v) = self
            .create(json!({ "width": 640, "height": 480, "workload": "probe" }))
            .await;
        assert_eq!(status, 201, "{v}");
        let id = v["id"].as_str().unwrap().to_string();
        let ready = self.session_dir(&id).join("home/ready");
        let end = Instant::now() + Duration::from_secs(20);
        while !ready.exists() {
            if Instant::now() > end {
                let h = self.session_dir(&id).join("home");
                let note = |n: &str| std::fs::read_to_string(h.join(n)).unwrap_or_default();
                panic!(
                    "the probe window never appeared; status: {:?}; panic: {:?}; error: {:?}",
                    self.computer(&id).status(),
                    note("panic.txt"),
                    note("error.txt")
                );
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        id
    }

    pub async fn mint(&self, id: &str, scope: &str, ttl: u64) -> String {
        let r = http(
            self.addr,
            "POST",
            &format!("/v1/computers/{id}/tokens"),
            &[("x-ptyktos-tenant", TENANT)],
            Some(
                json!({ "scope": scope, "ttl_secs": ttl })
                    .to_string()
                    .as_bytes(),
            ),
        )
        .await;
        assert_eq!(r.status, 201, "{}", String::from_utf8_lossy(&r.body));
        r.json()["token"].as_str().unwrap().to_string()
    }

    pub async fn post_bearer(&self, id: &str, action: &str, token: &str, body: Value) -> Resp {
        http(
            self.addr,
            "POST",
            &format!("/v1/computers/{id}/{action}"),
            &[
                ("x-ptyktos-tenant", TENANT),
                ("authorization", &format!("Bearer {token}")),
            ],
            Some(body.to_string().as_bytes()),
        )
        .await
    }

    pub fn events_log(&self, id: &str) -> String {
        std::fs::read_to_string(self.session_dir(id).join("home/events.log")).unwrap_or_default()
    }

    pub fn computer(&self, id: &str) -> computer_session::Computer {
        self.mgr
            .get(
                &computer_session::TenantId::new(TENANT).unwrap(),
                &computer_session::ComputerId::parse(id).unwrap(),
            )
            .unwrap()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
        self.mgr.close_all("test_over");
        if let Some(a) = &self.audit {
            a.shutdown();
        }
    }
}

pub async fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(15);
    while Instant::now() < end {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("timed out waiting for {what}");
}

// ---- HTTP ------------------------------------------------------------------------------------

pub struct Resp {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Resp {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|_| json!({ "raw": String::from_utf8_lossy(&self.body) }))
    }
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

pub async fn http(
    addr: SocketAddr,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> Resp {
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: gateway\r\nConnection: close\r\n");
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(b) = body {
        req.push_str(&format!("Content-Length: {}\r\n", b.len()));
    }
    req.push_str("\r\n");
    let mut bytes = req.into_bytes();
    if let Some(b) = body {
        bytes.extend_from_slice(b);
    }
    raw_http(addr, &bytes).await
}

pub async fn raw_http(addr: SocketAddr, request: &[u8]) -> Resp {
    let mut s = TcpStream::connect(addr).await.unwrap();
    let _ = s.write_all(request).await;
    let mut buf = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(10), s.read_to_end(&mut buf)).await;
    parse_response(&buf)
}

pub fn parse_response(buf: &[u8]) -> Resp {
    let split = buf.windows(4).position(|w| w == b"\r\n\r\n");
    let (head, body) = match split {
        Some(i) => (&buf[..i], buf[i + 4..].to_vec()),
        None => (buf, Vec::new()),
    };
    let head = String::from_utf8_lossy(head).into_owned();
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    Resp {
        status,
        headers,
        body,
    }
}

// ---- WebSocket / RFB -------------------------------------------------------------------------

pub type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<TcpStream>>;

pub fn stream_url(addr: SocketAddr, id: &str, token: &str) -> String {
    format!("ws://{addr}/v1/computers/{id}/stream?token={token}")
}

pub async fn ws_connect(
    addr: SocketAddr,
    id: &str,
    token: &str,
    tenant: Option<&str>,
    origin: Option<&str>,
) -> Result<Ws, tokio_tungstenite::tungstenite::Error> {
    let mut req = stream_url(addr, id, token).into_client_request().unwrap();
    let h = req.headers_mut();
    if let Some(t) = tenant {
        h.insert("x-ptyktos-tenant", t.parse().unwrap());
    }
    if let Some(o) = origin {
        h.insert("origin", o.parse().unwrap());
    }
    h.insert("sec-websocket-protocol", "binary".parse().unwrap());
    let cfg = WebSocketConfig::default();
    let (ws, _resp) = tokio_tungstenite::connect_async_with_config(req, Some(cfg), false).await?;
    Ok(ws)
}

pub async fn ws_ok(f: &Fixture, id: &str, token: &str) -> Ws {
    ws_connect(f.addr, id, token, Some(TENANT), Some(ORIGIN))
        .await
        .unwrap()
}

/// What the server said when it closed the socket.
pub type CloseInfo = Arc<Mutex<Option<(u16, String)>>>;

/// Turns a WebSocket into a plain byte stream for [`RfbClient`], remembering the close frame.
pub fn ws_to_stream(ws: Ws) -> (DuplexStream, CloseInfo) {
    let (a, b) = duplex(1 << 20);
    let (mut tx, mut rx) = ws.split();
    let (mut br, mut bw) = tokio::io::split(b);
    let close: CloseInfo = Arc::new(Mutex::new(None));
    let c2 = close.clone();
    tokio::spawn(async move {
        while let Some(Ok(m)) = rx.next().await {
            match m {
                Message::Binary(d) => {
                    if bw.write_all(&d).await.is_err() {
                        break;
                    }
                }
                Message::Close(f) => {
                    *c2.lock().unwrap() = Some(
                        f.map(|f| (u16::from(f.code), f.reason.to_string()))
                            .unwrap_or((1005, String::new())),
                    );
                    break;
                }
                _ => {}
            }
        }
        let _ = bw.shutdown().await;
    });
    tokio::spawn(async move {
        let mut buf = vec![0u8; 8192];
        loop {
            match br.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if tx.send(Message::Binary(buf[..n].to_vec())).await.is_err() {
                        break;
                    }
                }
            }
        }
        let _ = tx.close().await;
    });
    (a, close)
}

pub async fn rfb_client(ws: Ws) -> (RfbClient<DuplexStream>, CloseInfo) {
    let (s, close) = ws_to_stream(ws);
    let c = tokio::time::timeout(
        Duration::from_secs(10),
        RfbClient::connect(s, "RFB 003.008\n"),
    )
    .await
    .expect("RFB handshake timed out")
    .unwrap();
    (c, close)
}

/// Requests updates until `pred(client)` holds or the deadline passes.
pub async fn until_pixels(
    c: &mut RfbClient<DuplexStream>,
    what: &str,
    mut pred: impl FnMut(&RfbClient<DuplexStream>) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(15);
    let (w, h) = (c.width, c.height);
    c.request(false, computer_rfb::Rect::full(w, h))
        .await
        .unwrap();
    loop {
        if let Ok(r) = tokio::time::timeout(Duration::from_millis(400), c.read_update()).await {
            r.unwrap();
            if pred(c) {
                return;
            }
            c.request(true, computer_rfb::Rect::full(w, h))
                .await
                .unwrap();
        } else {
            c.request(true, computer_rfb::Rect::full(w, h))
                .await
                .unwrap();
        }
        assert!(Instant::now() < end, "timed out waiting for pixels: {what}");
    }
}

/// BGR of 0xRRGGBB.
pub fn bgr(rgb: u32) -> [u8; 3] {
    [
        (rgb & 0xff) as u8,
        ((rgb >> 8) & 0xff) as u8,
        ((rgb >> 16) & 0xff) as u8,
    ]
}

pub fn gone(pid: u32) -> bool {
    match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
        Err(_) => true,
        Ok(s) => s
            .rsplit_once(')')
            .is_some_and(|(_, r)| r.trim_start().starts_with('Z')),
    }
}
