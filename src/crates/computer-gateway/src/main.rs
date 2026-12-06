//! `computer-gateway`: `computer-gateway [--config FILE.json]` or `--print-default-config`.

use computer_gateway::audit::GatewayAudit;
use computer_gateway::config::TamperPolicy;
use computer_gateway::{server, AppState, GatewayConfig};
use computer_session::{ComputerManager, ManagerLimits};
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
    let backend = computer_gateway::backends::build(&cfg)?;
    let audit = match &cfg.audit {
        Some(a) => {
            let ga = GatewayAudit::open(a)?;
            let rec = ga.recover();
            tracing::info!(
                sealed = rec.sealed.len(),
                already_sealed = rec.already_sealed.len(),
                suspect = rec.suspect.len(),
                errors = rec.errors.len(),
                verify_with = %ga.verifier_key(),
                "audit recovery finished"
            );
            for (id, e) in &rec.errors {
                tracing::error!(computer = %id, error = %e, "audit record could not be examined");
            }
            for (id, e) in &rec.suspect {
                tracing::error!(computer = %id, error = %e, "audit record is suspected tampered with and was quarantined");
            }
            if rec.has_suspects() && a.on_tamper == TamperPolicy::Refuse {
                return Err(format!(
                    "{} audit record(s) are suspected tampered with (see the log); investigate, then remove their .quarantined markers, or set audit.on_tamper to \"quarantine\"",
                    rec.suspect.len()
                ));
            }
            Some(ga)
        }
        None => {
            tracing::warn!("audit is in memory only: a restart loses it and nothing is anchored");
            None
        }
    };
    let mut manager = ComputerManager::new(
        backend,
        ManagerLimits {
            max_total: cfg.max_computers,
            max_per_tenant: cfg.max_computers_per_tenant,
        },
    );
    if let Some(ga) = &audit {
        manager = manager.with_audit(ga.factory());
    }
    if let Some(s) = &cfg.stage2 {
        manager = computer_gateway::stage2::apply(manager, s)?;
    }
    if let Some(w) = &cfg.warm_pool {
        let class = computer_gateway::app::default_spec(&cfg).map_err(|e| e.to_string())?;
        manager = manager
            .with_pool(
                computer_session::PoolConfig::new(Duration::from_secs(w.max_idle_secs))
                    .class(class, w.size),
            )
            .map_err(|e| e.to_string())?;
        tracing::info!(
            size = w.size,
            max_idle_secs = w.max_idle_secs,
            "warm pool enabled"
        );
    }
    let mgr = Arc::new(manager);
    let state = AppState::new(cfg.clone(), mgr.clone());
    if let Some(ec) = cfg.exec.as_ref().filter(|e| e.enabled) {
        let svc = computer_gateway::exec::ExecService::build(ec)?;
        let _ = state.exec.set(std::sync::Arc::new(svc));
        tracing::info!("headless exec enabled");
    }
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
    if let Some(ga) = audit {
        let _ = tokio::task::spawn_blocking(move || ga.drain(Duration::from_secs(10))).await;
    }
    Ok(())
}
