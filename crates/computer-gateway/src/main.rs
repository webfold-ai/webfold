//! `computer-gateway`: `computer-gateway [--config FILE.json]` or `--print-default-config`.

use computer_gateway::{server, AppState, GatewayConfig};
use computer_session::{ComputerManager, LocalConfig, LocalXvfbBackend, ManagerLimits};
use std::sync::Arc;
use std::time::Duration;

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    if let Err(e) = run().await {
        eprintln!("computer-gateway: {e}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let mut cfg = GatewayConfig::default();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--print-default-config" => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "listen": "127.0.0.1:8099",
                        "session_dir": "/var/lib/computer-gateway/sessions",
                        "allowed_origins": ["https://app.example.com"],
                        "workloads": {}
                    }))
                    .map_err(|e| e.to_string())?
                );
                return Ok(());
            }
            "--config" => {
                let path = args.next().ok_or("--config needs a file")?;
                let text = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
                cfg = GatewayConfig::from_json(&text)?;
            }
            other => return Err(format!("unknown argument {other:?}")),
        }
    }
    cfg.validate()?;
    let mut local = LocalConfig::new(cfg.session_dir.clone());
    local.xvfb = cfg.xvfb.clone();
    let backend = LocalXvfbBackend::new(local).map_err(|e| e.to_string())?;
    let reaped = backend.reap_stale();
    if reaped > 0 {
        tracing::warn!(reaped, "removed sessions left by a previous gateway");
    }
    let mgr = Arc::new(ComputerManager::new(
        Arc::new(backend),
        ManagerLimits {
            max_total: cfg.max_computers,
            max_per_tenant: cfg.max_computers_per_tenant,
        },
    ));
    let state = AppState::new(cfg.clone(), mgr.clone());
    let listener = server::bind(cfg.listen)
        .await
        .map_err(|e| format!("{}: {e}", cfg.listen))?;
    tracing::info!(listen = %cfg.listen, "computer-gateway ready");

    let reaper = {
        let mgr = mgr.clone();
        tokio::spawn(async move {
            let mut t = tokio::time::interval(Duration::from_millis(250));
            loop {
                t.tick().await;
                let mgr = mgr.clone();
                let _ = tokio::task::spawn_blocking(move || mgr.tick()).await;
            }
        })
    };
    let stop = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    server::serve(state, listener, stop).await;
    reaper.abort();
    tracing::info!("shutting down; closing every Computer");
    let m = mgr.clone();
    let _ = tokio::task::spawn_blocking(move || m.close_all("gateway_shutdown")).await;
    Ok(())
}
