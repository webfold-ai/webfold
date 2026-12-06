//! `computer-gateway`: `computer-gateway [--config FILE.json]` or `--print-default-config`; offline journal
//! commands (gateway stopped): `--config FILE.json --list-unsettled` and `--config FILE.json --release-record ID --reason TEXT [--force]`.

use computer_gateway::audit::GatewayAudit;
use computer_gateway::config::TamperPolicy;
use computer_gateway::{server, AppState, GatewayConfig};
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
    let mut list_unsettled = false;
    let mut release: Option<String> = None;
    let mut reason: Option<String> = None;
    let mut force = false;
    while let Some(a) = args.next() {
        match a.as_str() {
            "--list-unsettled" => list_unsettled = true,
            "--release-record" => {
                release = Some(args.next().ok_or("--release-record needs a computer id")?);
            }
            "--reason" => reason = Some(args.next().ok_or("--reason needs text")?),
            "--force" => force = true,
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
    if list_unsettled || release.is_some() {
        return operator_journal(&cfg, list_unsettled, release, reason, force);
    }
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
    let manager = computer_gateway::backends::stage2::build_manager(&cfg, backend, audit.as_ref())?;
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

/// The operator's offline journal commands (run with the gateway stopped; they need no backend).
///
/// `--list-unsettled` prints every record that is not `Closed`. `--release-record ID --reason TEXT`
/// marks an `unverified`, `down` or `quarantined` record `Closed` so it stops counting against
/// `max_unsettled`. A release proves nothing: it records that the operator asserts nothing of the
/// session is alive.
fn operator_journal(
    cfg: &GatewayConfig,
    list: bool,
    release: Option<String>,
    reason: Option<String>,
    force: bool,
) -> Result<(), String> {
    let s = cfg
        .stage2
        .as_ref()
        .ok_or("this configuration has no stage2 section")?;
    if let Some(id) = release {
        let why = reason.ok_or("--release-record needs --reason TEXT")?;
        let r = computer_session::release_record(&s.journal_dir, &id, &why, force)
            .map_err(|e| format!("{id}: {e}"))?;
        println!("released {} (was {})", r.id, r.from.as_str());
    }
    if list {
        for r in computer_session::list_unsettled(&s.journal_dir).map_err(|e| e.to_string())? {
            println!(
                "{}\t{}\ttenant={}\tpool={}\t{}",
                r.id,
                r.state.as_str(),
                r.tenant.as_deref().unwrap_or("-"),
                r.pool.as_deref().unwrap_or("-"),
                r.reason.as_deref().unwrap_or("")
            );
        }
    }
    Ok(())
}
