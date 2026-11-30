//! `computer-audit-signer`: the reference signer daemon. Holds the audit anchor key in a process
//! (and, in a real deployment, a uid) that the gateway is not, and signs anchors on request.
//!
//! ```text
//! computer-audit-signer serve --config FILE.json
//! computer-audit-signer reset-state --state-dir DIR --computer ID     (daemon stopped)
//! computer-audit-signer print-default-config
//! ```
//!
//! See `src/crates/computer-audit/src/signer.rs` for the protocol and what it refuses to sign, and
//! `docs/desktop/computers/audit.md` for the deployment.

#![forbid(unsafe_code)]

use computer_audit::{
    read_signer_secret, reset_state, serve_unix, signer_http_handler, tls_server_config, AutoHttp,
    FileKeyProvider, HttpServer, KeyProvider, KleisLocation, PlainHttp, ServerLimits, SignerCore,
    SignerPolicy, SignerState, TlsHttp, TlsOptions,
};
use serde::Deserialize;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    /// Unix socket to listen on.
    socket: Option<PathBuf>,
    /// Octal mode of the socket, as a string (`"0660"`).
    #[serde(default = "d_mode")]
    socket_mode: String,
    /// Peer uids answered on the socket (empty: only this process's uid).
    #[serde(default)]
    allowed_uids: Vec<u32>,
    /// Optional HTTP listener (`127.0.0.1:8201`); put TLS on it with `http_tls`.
    http_listen: Option<std::net::SocketAddr>,
    http_tls: Option<TlsFiles>,
    /// File holding the shared secret (`0600`, 32+ printable characters).
    secret_file: PathBuf,
    /// Where the signer remembers what it signed.
    state_dir: PathBuf,
    key: KeySource,
    #[serde(default = "d_skew")]
    max_skew_secs: u64,
    #[serde(default)]
    allow_reissue_latest: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TlsFiles {
    cert_chain: PathBuf,
    key: PathBuf,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
enum KeySource {
    File(PathBuf),
    Kleis {
        url: String,
        token_file: PathBuf,
        path: String,
        ca_bundle: Option<PathBuf>,
    },
}

fn d_mode() -> String {
    "0660".into()
}
fn d_skew() -> u64 {
    120
}

fn usage() -> ExitCode {
    eprintln!(
        "usage:\n  computer-audit-signer serve --config FILE.json\n  computer-audit-signer reset-state --state-dir DIR --computer ID\n  computer-audit-signer print-default-config"
    );
    ExitCode::from(2)
}

fn fail(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("computer-audit-signer: {msg}");
    ExitCode::from(1)
}

fn load_key(src: &KeySource) -> Result<Arc<dyn KeyProvider>, String> {
    match src {
        KeySource::File(p) => FileKeyProvider::load(p, &[])
            .map(|k| Arc::new(k) as Arc<dyn KeyProvider>)
            .map_err(|e| format!("key file: {e}")),
        KeySource::Kleis {
            url,
            token_file,
            path,
            ca_bundle,
        } => {
            let tls = if url.starts_with("https://") {
                Some(
                    TlsHttp::new(TlsOptions {
                        ca_bundle: ca_bundle.clone(),
                        ..TlsOptions::default()
                    })
                    .map_err(|e| e.to_string())?,
                )
            } else {
                None
            };
            let loc = KleisLocation {
                url: url.clone(),
                token_file: token_file.clone(),
                path: path.clone(),
            };
            loc.load(Box::new(AutoHttp::new(PlainHttp::default(), tls)))
                .map(|k| Arc::new(k) as Arc<dyn KeyProvider>)
                .map_err(|e| format!("kleis key: {e}"))
        }
    }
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
    if cfg.socket.is_none() && cfg.http_listen.is_none() {
        return fail("configure a socket or http_listen");
    }
    let mode = match u32::from_str_radix(cfg.socket_mode.trim_start_matches("0o"), 8) {
        Ok(m) if m <= 0o777 && m & 0o007 == 0 => m,
        _ => return fail("socket_mode must be octal and give nothing to others (e.g. \"0660\")"),
    };
    let key = match load_key(&cfg.key) {
        Ok(k) => k,
        Err(e) => return fail(e),
    };
    let secret = match read_signer_secret(&cfg.secret_file) {
        Ok(s) => s,
        Err(e) => return fail(format!("secret: {e}")),
    };
    let state = match SignerState::open(&cfg.state_dir) {
        Ok(s) => s,
        Err(e) => return fail(format!("state: {e}")),
    };
    let verifier = key.verifier().map(|v| v.encode()).unwrap_or_default();
    let core = Arc::new(SignerCore::new(
        key,
        secret,
        state,
        SignerPolicy {
            max_skew: Duration::from_secs(cfg.max_skew_secs),
            allow_reissue_latest: cfg.allow_reissue_latest,
            ..SignerPolicy::default()
        },
    ));
    let _unix = match &cfg.socket {
        Some(p) => match serve_unix(core.clone(), p, mode, &cfg.allowed_uids) {
            Ok(s) => Some(s),
            Err(e) => return fail(format!("socket: {e}")),
        },
        None => None,
    };
    let _http = match cfg.http_listen {
        Some(addr) => {
            let handler = signer_http_handler(core.clone());
            let r = match &cfg.http_tls {
                Some(t) => tls_server_config(&t.cert_chain, &t.key)
                    .and_then(|c| HttpServer::bind_tls(addr, ServerLimits::default(), handler, c)),
                None => HttpServer::bind(addr, ServerLimits::default(), handler),
            };
            match r {
                Ok(s) => Some(s),
                Err(e) => return fail(format!("http: {e}")),
            }
        }
        None => None,
    };
    // Stable, parseable, and never a secret: the verifier key is public.
    println!("computer-audit-signer ready verify_with={verifier}");
    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("serve") => match (args.get(1).map(String::as_str), args.get(2)) {
            (Some("--config"), Some(p)) if args.len() == 3 => serve(p),
            _ => usage(),
        },
        Some("reset-state") => {
            let (mut dir, mut computer) = (None, None);
            let mut it = args[1..].iter();
            while let Some(a) = it.next() {
                match a.as_str() {
                    "--state-dir" => dir = it.next().cloned(),
                    "--computer" => computer = it.next().cloned(),
                    _ => return usage(),
                }
            }
            let (Some(dir), Some(computer)) = (dir, computer) else {
                return usage();
            };
            match reset_state(std::path::Path::new(&dir), &computer) {
                Ok(true) => {
                    println!("forgot {computer}");
                    ExitCode::SUCCESS
                }
                Ok(false) => {
                    println!("{computer} was not tracked");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(e),
            }
        }
        Some("print-default-config") => {
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "socket": "/run/computer-audit-signer/sign.sock",
                    "socket_mode": "0660",
                    "allowed_uids": [],
                    "secret_file": "/etc/computer-audit-signer/secret",
                    "state_dir": "/var/lib/computer-audit-signer",
                    "key": { "file": "/etc/computer-audit-signer/anchor.key" },
                    "max_skew_secs": 120
                }))
                .unwrap_or_default()
            );
            ExitCode::SUCCESS
        }
        _ => usage(),
    }
}
