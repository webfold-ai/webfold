#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A live gateway on a loopback port in front of the container backend, with the same tiny HTTP
//! client and WebSocket-to-RFB adapter the gateway's own end-to-end tests use. The gateway does not
//! know which backend it has: `Fixture::start` is the only place the backend is chosen.

use computer_gateway::config::WorkloadPreset;
use computer_gateway::{server, AppState, GatewayConfig};
use computer_oci::*;
use computer_session::{ComputerManager, ManagerLimits};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

use crate::support;

pub const TENANT: &str = "acme";
pub const ORIGIN: &str = "https://app.test";

pub struct Fixture {
    pub addr: SocketAddr,
    pub mgr: Arc<ComputerManager>,
    pub state: Arc<AppState>,
    pub base: tempfile::TempDir,
    pub backend: OciBackend,
    stop: Option<oneshot::Sender<()>>,
}

impl Fixture {
    pub async fn start() -> Fixture {
        let base = tempfile::Builder::new()
            .prefix("tcg")
            .tempdir_in("/tmp")
            .unwrap();
        let mut cfg = GatewayConfig {
            listen: "127.0.0.1:0".parse().unwrap(),
            session_dir: base.path().join("s"),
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
                program: PathBuf::from("/usr/libexec/computer-probe"),
                args: vec![],
                env: Default::default(),
            },
        );
        cfg.validate().unwrap();
        let mut oci = support::config_with_x11_probe(&cfg.session_dir);
        oci.limits.memory_bytes = 512 << 20;
        let backend = OciBackend::new(oci).unwrap();
        let mgr = Arc::new(ComputerManager::new(
            Arc::new(backend.clone()),
            ManagerLimits {
                max_total: cfg.max_computers,
                max_per_tenant: cfg.max_computers_per_tenant,
            },
        ));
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
            backend,
            stop: Some(stop),
        }
    }

    pub fn session_dir(&self, id: &str) -> PathBuf {
        self.base.path().join("s").join(id)
    }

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
            assert!(
                Instant::now() < end,
                "the probe window never appeared; status: {:?}",
                self.computer(&id).status()
            );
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
    }
}

// The helpers below the fixture are shared with `computer-gateway`'s own end-to-end tests.
#[path = "../../../computer-gateway/tests/support/http.rs"]
mod http;
pub use http::*;
