//! `computer-audit-receiver`: the reference audit receiver (see `receiver.rs` for the rules).
//!
//! ```text
//! computer-audit-receiver serve --config FILE.json
//! computer-audit-receiver print-default-config
//! ```

#![forbid(unsafe_code)]

use computer_audit::{
    tls_server_config, HttpServer, Receiver, ReceiverConfig, ServerLimits, TrustSet, VerifierKey,
    WebhookSecret,
};
use serde::Deserialize;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;
use zeroize::Zeroizing;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    listen: std::net::SocketAddr,
    root: PathBuf,
    /// A trust list (`computer-audit trust`), and/or bare public keys.
    trust_list: Option<PathBuf>,
    #[serde(default)]
    pubkeys: Vec<String>,
    bearer_file: Option<PathBuf>,
    webhook_secret_file: Option<PathBuf>,
    tls: Option<TlsFiles>,
    #[serde(default)]
    allow_anonymous: bool,
    max_body: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TlsFiles {
    cert_chain: PathBuf,
    key: PathBuf,
}

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("computer-audit-receiver: {msg}");
    ExitCode::from(1)
}

fn secret_text(path: &PathBuf) -> Result<Zeroizing<String>, String> {
    use std::os::unix::fs::PermissionsExt;
    let md = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if md.permissions().mode() & 0o077 != 0 {
        return Err(format!(
            "{}: must not be accessible to group or others",
            path.display()
        ));
    }
    let t = Zeroizing::new(
        std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?,
    );
    Ok(Zeroizing::new(t.trim().to_string()))
}

fn serve(path: &str) -> ExitCode {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => return fail(format!("{path}: {e}")),
    };
    let cfg: Config = match serde_json::from_str(&text) {
        Ok(c) => c,
        Err(e) => return fail(format!("{path}: {e}")),
    };
    let mut trust = match &cfg.trust_list {
        Some(p) => match std::fs::read_to_string(p)
            .map_err(|e| e.to_string())
            .and_then(|t| TrustSet::from_json(&t).map_err(|e| e.to_string()))
        {
            Ok(t) => t,
            Err(e) => return fail(format!("trust_list: {e}")),
        },
        None => TrustSet::new(),
    };
    for k in &cfg.pubkeys {
        match VerifierKey::parse(k) {
            Ok(v) => trust.pin_forever(&v),
            Err(e) => return fail(format!("pubkeys: {e}")),
        }
    }
    if trust.keys().is_empty() {
        return fail("no trusted keys: give trust_list and/or pubkeys");
    }
    let mut rc = ReceiverConfig::new(cfg.root.clone(), trust);
    rc.allow_anonymous = cfg.allow_anonymous;
    if let Some(n) = cfg.max_body {
        rc.max_body = n;
    }
    if let Some(p) = &cfg.bearer_file {
        match secret_text(p) {
            Ok(t) => rc.bearer = Some(t),
            Err(e) => return fail(e),
        }
    }
    if let Some(p) = &cfg.webhook_secret_file {
        match secret_text(p).and_then(|t| WebhookSecret::parse(&t).map_err(|e| e.to_string())) {
            Ok(s) => rc.webhook_secret = Some(s),
            Err(e) => return fail(e),
        }
    }
    let receiver = match Receiver::new(rc) {
        Ok(r) => Arc::new(r),
        Err(e) => return fail(e),
    };
    let handler = receiver.handler();
    let started = match &cfg.tls {
        Some(t) => tls_server_config(&t.cert_chain, &t.key)
            .and_then(|c| HttpServer::bind_tls(cfg.listen, ServerLimits::default(), handler, c)),
        None => HttpServer::bind(cfg.listen, ServerLimits::default(), handler),
    };
    let server = match started {
        Ok(s) => s,
        Err(e) => return fail(e),
    };
    println!(
        "computer-audit-receiver ready listen={} tls={}",
        server.local_addr(),
        cfg.tls.is_some()
    );
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("serve") => match (args.get(1).map(String::as_str), args.get(2)) {
            (Some("--config"), Some(p)) if args.len() == 3 => serve(p),
            _ => {
                eprintln!("usage: computer-audit-receiver serve --config FILE.json");
                ExitCode::from(2)
            }
        },
        Some("print-default-config") => {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "listen": "127.0.0.1:9000",
                    "root": "/var/lib/computer-audit-receiver",
                    "trust_list": "/etc/computer-audit-receiver/trust.json",
                    "bearer_file": "/etc/computer-audit-receiver/bearer",
                    "webhook_secret_file": "/etc/computer-audit-receiver/webhook-secret",
                    "tls": { "cert_chain": "/etc/computer-audit-receiver/tls.crt", "key": "/etc/computer-audit-receiver/tls.key" }
                }))
                .unwrap_or_default()
            );
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!(
                "usage: computer-audit-receiver (serve --config FILE.json | print-default-config)"
            );
            ExitCode::from(2)
        }
    }
}
