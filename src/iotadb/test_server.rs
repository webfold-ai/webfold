//! A REAL `iotadb-server` process for the tests that must prove state survives a restart.
//!
//! Needs the binary: `IOTADB_SERVER_BIN=/path/to/iotadb-server cargo test -- --ignored`. The server is killed with
//! SIGKILL so no shutdown path runs: only what iotadb had already journaled survives. `Server::start(None)` is the
//! RAM-only mode (`IOTADB_EPHEMERAL=1`), the negative control that shows the same test fails without a data dir.

use std::time::Duration;

use crate::iotadb::IotadbClient;

pub struct Server {
    child: std::process::Child,
    pub addr: String,
    /// `host:port` of the HTTP face (the posting tables).
    pub http_addr: String,
    /// (http, resp, pg): a restart on the same addresses reuses these.
    pub ports: (u16, u16, u16),
}

impl Server {
    /// `data_dir`: a durable server; `None`: the RAM-only mode (the negative control).
    pub async fn start(data_dir: Option<&std::path::Path>) -> Server {
        Self::start_on(data_dir, None).await
    }

    pub async fn start_on(
        data_dir: Option<&std::path::Path>,
        ports: Option<(u16, u16, u16)>,
    ) -> Server {
        let bin = std::env::var("IOTADB_SERVER_BIN").expect("IOTADB_SERVER_BIN");
        // Pick three free ports, then release them for the server to take.
        let free = || {
            std::net::TcpListener::bind("127.0.0.1:0")
                .unwrap()
                .local_addr()
                .unwrap()
                .port()
        };
        let (http, resp, pg) = ports.unwrap_or_else(|| (free(), free(), free()));
        let mut cmd = std::process::Command::new(bin);
        // A server that authenticates every face (iotaDB#79) refuses to start without a credential store. These tests
        // are about durability, not authentication (`auth_tests` covers that): opt in to the open mode, which an older
        // server simply ignores.
        cmd.env(
            "IOTADB_ALLOW_UNAUTHENTICATED",
            "i-understand-every-face-is-open",
        );
        cmd.args([http.to_string(), resp.to_string(), pg.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        match data_dir {
            Some(d) => cmd.env("IOTADB_DATA_DIR", d),
            None => cmd
                .env("IOTADB_EPHEMERAL", "1")
                .env_remove("IOTADB_DATA_DIR"),
        };
        // Held in a `Server` from the start so a panic below still kills the child (Drop).
        let addr = format!("127.0.0.1:{resp}");
        let server = Server {
            child: cmd.spawn().expect("start iotadb-server"),
            addr: addr.clone(),
            http_addr: format!("127.0.0.1:{http}"),
            ports: (http, resp, pg),
        };
        for _ in 0..100 {
            if IotadbClient::new(addr.clone()).ping().await.is_ok() {
                return server;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("iotadb-server did not come up on {addr}");
    }

    /// Wrap an already spawned server process (the authentication tests start it with their own environment).
    pub fn from_child(child: std::process::Child, ports: (u16, u16, u16)) -> Server {
        Server {
            child,
            addr: format!("127.0.0.1:{}", ports.1),
            http_addr: format!("127.0.0.1:{}", ports.0),
            ports,
        }
    }

    /// SIGKILL: no shutdown path runs, so only what was already on disk survives.
    pub fn crash(mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn live_dir(tag: &str) -> std::path::PathBuf {
    let d = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(".test-data")
        .join(format!("iotadb-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}
