//! `atspi-ego-lite` — a minimal, network-addressable AI-agent endpoint for the AT-SPI2 desktop.
//!
//! This is the ego-lite (small shell) the BRIEF §3 + §4 ask for: a loopback Unix-socket service that
//! speaks line-delimited JSON, holds the allowlist, applies per-call wallclock and rate budgets,
//! and refuses anything that crosses them. There is no implicit whole-desktop mode, no persistence
//! between sessions, no escalation, and no replacement of a refused request by an autonomous one.
//!
//! ```text
//! atspi-ego-lite \
//!     --socket /run/user/1000/atspi-cua-ego.sock \
//!     --token $(openssl rand -hex 32) \
//!     --allow gedit \
//!     --allow xterm \
//!     --max-acts-per-sec 8 \
//!     --max-acts 64 \
//!     --max-wallclock-ms 2500 \
//!     --uinput
//! ```
//!
//! One JSON request per line, one JSON response per line:
//!
//! ```text
//! {"auth":"…","id":1,"method":"capabilities"}
//! {"auth":"…","id":2,"method":"observe"}
//! {"auth":"…","id":3,"method":"act","request":{...ActRequest...}}
//! {"auth":"…","id":4,"method":"burst","request":{...burst...}}
//! {"auth":"…","id":5,"method":"session_log"}
//! ```
//!
//! The auth token must equal the daemon's `--token` exactly; the line is rejected before any bus
//! round-trip if it doesn't. A burst is charged against the rate and lifetime budgets once per
//! step, so batching cannot be used to get around them.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use atspi_perception::agent::ActRequest;
use atspi_perception::{burst_requests_from_json, ActError, DesktopSession, UinputActuator};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{Mutex, MutexGuard};
use atspi_perception::uinput::UinputBridge;
use atspi_perception::wayland::WaylandBridge;
use atspi_perception::x11::X11Bridge;

#[derive(Debug, Clone)]
struct Config {
    socket: PathBuf,
    token: String,
    allowlist: Vec<String>,
    deny: Vec<String>,
    depth: usize,
    uinput: bool,
    wayland: bool,
    xtest: bool,
    max_acts_per_sec: u32,
    max_acts: u32,
    max_wallclock: Duration,
}

const USAGE: &str = "\
atspi-ego-lite — the AI-agent endpoint over the AT-SPI2 desktop.

required:
  --socket <path>           Unix-domain socket to listen on (loopback only)
  --token <hex>             auth token, must match the daemon's token

optional:
  --allow <fragment>        application-name fragment, may be repeated
                            (default: empty = observe nothing, fail closed)
  --deny <fragment>         element-name fragment offered no action, may be repeated
  --depth <n>               traversal depth for observe (default 6)
  --uinput                  wire the /dev/uinput actuator for key, scroll and drag
  --wayland                 wire a Wayland virtual keyboard and pointer instead (replaces --uinput)
  --xtest                   wire the X11 XTEST extension instead (no /dev/uinput needed)
  --max-acts-per-sec <n>    rate cap per second (default 4)
  --max-acts <n>            lifetime cap on acts; a burst counts once per step (default 32)
  --max-wallclock-ms <n>    per-act wallclock cap (default 2500)
";

impl Config {
    fn parse() -> Result<Self> {
        let mut socket: Option<PathBuf> = None;
        let mut token: Option<String> = None;
        let mut allowlist = Vec::new();
        let mut deny = Vec::new();
        let mut depth = 6usize;
        let mut uinput = false;
        let mut wayland = false;
        let mut xtest = false;
        let mut max_acts_per_sec = 4u32;
        let mut max_acts = 32u32;
        let mut max_wallclock_ms = 2500u64;
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--socket" => {
                    socket = Some(PathBuf::from(args.next().context("--socket needs a path")?))
                }
                "--token" => {
                    token = Some(args.next().context("--token needs a value")?.to_string())
                }
                "--allow" => allowlist.push(
                    args.next()
                        .context("--allow needs an application-name fragment")?
                        .to_string(),
                ),
                "--deny" => deny.push(
                    args.next()
                        .context("--deny needs an element-name fragment")?
                        .to_string(),
                ),
                "--depth" => {
                    depth = args
                        .next()
                        .context("--depth needs an integer")?
                        .parse()
                        .context("not an integer")?
                }
                "--uinput" => uinput = true,
                "--wayland" => wayland = true,
                "--xtest" => xtest = true,
                "--max-acts-per-sec" => {
                    max_acts_per_sec = args
                        .next()
                        .context("--max-acts-per-sec needs an integer")?
                        .parse()
                        .context("not an integer")?
                }
                "--max-acts" => {
                    max_acts = args
                        .next()
                        .context("--max-acts needs an integer")?
                        .parse()
                        .context("not an integer")?
                }
                "--max-wallclock-ms" => {
                    max_wallclock_ms = args
                        .next()
                        .context("--max-wallclock-ms needs an integer")?
                        .parse()
                        .context("not an integer")?
                }
                "--help" | "-h" => {
                    println!("{USAGE}");
                    std::process::exit(0);
                }
                other => anyhow::bail!("unknown flag: {other}\n\n{USAGE}"),
            }
        }
        Ok(Self {
            socket: socket.context("--socket is required")?,
            token: token.context("--token is required")?,
            // Empty allowlist means "act on nothing" — fail-closed default, not whole-desktop.
            allowlist,
            deny,
            depth: depth.max(1),
            uinput,
            wayland,
            xtest,
            max_acts_per_sec,
            max_acts,
            max_wallclock: Duration::from_millis(max_wallclock_ms),
        })
    }
}

#[derive(Debug, Deserialize)]
struct Request {
    auth: String,
    #[serde(default)]
    id: Value,
    method: String,
    #[serde(default)]
    request: Option<Value>,
}

#[derive(Debug)]
struct Counter {
    // `_started` is the lifetime origin used by `Instant::now()`-equivalent relative durations,
    // not a value that has to be inspected after construction. Held for that purpose so the field
    // is explicit at the type level (a Counter has a beginning).
    _started: Instant,
    per_second_window_start: Instant,
    per_second_count: u32,
    total: u32,
}

impl Counter {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            _started: now,
            per_second_window_start: now,
            per_second_count: 0,
            total: 0,
        }
    }

    fn check(&mut self, cfg: &Config) -> Result<(), ActError> {
        self.check_n(cfg, 1)
    }

    /// Whether `n` more acts fit both budgets. A burst asks for its whole length at once, so a
    /// burst that would overrun either budget is refused whole, not partly performed.
    fn check_n(&mut self, cfg: &Config, n: u32) -> Result<(), ActError> {
        if self.total.saturating_add(n) > cfg.max_acts {
            return Err(ActError::actuation_failed(
                "rate",
                format!(
                    "lifetime budget exhausted ({} used of {}, {n} requested)",
                    self.total, cfg.max_acts
                ),
            ));
        }
        let now = Instant::now();
        if now.duration_since(self.per_second_window_start) >= Duration::from_secs(1) {
            self.per_second_window_start = now;
            self.per_second_count = 0;
        }
        if self.per_second_count.saturating_add(n) > cfg.max_acts_per_sec {
            return Err(ActError::actuation_failed(
                "rate",
                format!(
                    "rate cap exceeded ({} this second of {}, {n} requested)",
                    self.per_second_count, cfg.max_acts_per_sec
                ),
            ));
        }
        Ok(())
    }

    fn record(&mut self) {
        self.record_n(1);
    }

    fn record_n(&mut self, n: u32) {
        self.per_second_count = self.per_second_count.saturating_add(n);
        self.total = self.total.saturating_add(n);
    }
}

struct ServerState {
    session: Mutex<Option<DesktopSession>>,
    /// Opened at startup when `--uinput` is given. Locked only after the session, never before.
    uinput: Mutex<Option<Box<dyn UinputActuator + Send>>>,
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn nix_geteuid() -> u32 {
    // SAFETY: geteuid() is async-signal-safe and always-successful.
    unsafe { libc::geteuid() }
}

fn ok_frame(id: Option<Value>, payload: Value) -> String {
    match id {
        Some(id) => {
            serde_json::to_string(&json!({ "id": id, "result": payload })).unwrap_or_default()
        }
        None => serde_json::to_string(&json!({ "result": payload })).unwrap_or_default(),
    }
}

fn error_frame(id: Option<Value>, code: &str, message: String) -> String {
    let body = json!({ "code": code, "message": message });
    match id {
        Some(id) => serde_json::to_string(&json!({ "id": id, "error": body })).unwrap_or_default(),
        None => serde_json::to_string(&json!({ "error": body })).unwrap_or_default(),
    }
}

fn error_msg(e: &ActError) -> String {
    format!("{}: {}", e.code.as_str(), e.message)
}

fn req_id(raw: &str) -> Option<Value> {
    serde_json::from_str::<Value>(raw)
        .ok()
        .and_then(|v| v.get("id").cloned())
}

fn map_err(e: atspi_perception::Error) -> anyhow::Error {
    anyhow::anyhow!("observe: {}", e)
}

async fn ensure_session<'a>(
    cfg: &Config,
    slot: &'a mut MutexGuard<'_, Option<DesktopSession>>,
) -> Result<&'a mut DesktopSession> {
    if slot.is_none() {
        if cfg.allowlist.is_empty() {
            anyhow::bail!("the daemon was started without an --allow argument; nothing to observe");
        }
        let session = DesktopSession::connect(
            cfg.allowlist.clone(),
            cfg.depth,
            cfg.uinput || cfg.wayland || cfg.xtest,
        )
        .await
        .context("opening a desktop session on org.a11y.Bus")?
        .with_deny(cfg.deny.clone());
        **slot = Some(session);
    }
    Ok(slot.as_mut().expect("just inserted"))
}

async fn handle_request(
    cfg: &Config,
    counter: &Mutex<Counter>,
    state: &Arc<ServerState>,
    raw: &str,
) -> Result<String> {
    let req: Request = match serde_json::from_str(raw) {
        Ok(r) => r,
        Err(e) => {
            let id = req_id(raw);
            return Ok(error_frame(
                id,
                "malformed",
                format!("could not parse JSON: {e}"),
            ));
        }
    };

    if !constant_time_eq(req.auth.as_bytes(), cfg.token.as_bytes()) {
        return Ok(error_frame(
            Some(req.id.clone()),
            "auth",
            "auth token does not match".to_string(),
        ));
    }

    match req.method.as_str() {
        "capabilities" => Ok(ok_frame(
            Some(req.id.clone()),
            json!({
                "backend": {
                    "identity": "atspi2-cua-ego-lite",
                    "protocol": "at-spi2",
                    "uinput_available": cfg.uinput || cfg.wayland || cfg.xtest,
                },
                "allowlist": cfg.allowlist,
                "deny": cfg.deny,
                "depth": cfg.depth,
                "budgets": {
                    "max_acts": cfg.max_acts,
                    "max_acts_per_sec": cfg.max_acts_per_sec,
                    "max_wallclock_ms": cfg.max_wallclock.as_millis(),
                },
                "methods": ["capabilities", "observe", "act", "burst", "session_log"],
            }),
        )),
        "observe" => {
            let mut guard = state.session.lock().await;
            let session = ensure_session(cfg, &mut guard).await?;
            let obs = session.observe().await.map_err(map_err)?;
            Ok(ok_frame(Some(req.id.clone()), serde_json::to_value(obs)?))
        }
        "act" => {
            let act_request: ActRequest = match req
                .request
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("act requires a request body"))
            {
                Ok(v) => match serde_json::from_value(v.clone()) {
                    Ok(parsed) => parsed,
                    Err(e) => {
                        return Ok(error_frame(
                            Some(req.id.clone()),
                            "bad_request",
                            format!("act request malformed: {e}"),
                        ));
                    }
                },
                Err(e) => {
                    return Ok(error_frame(
                        Some(req.id.clone()),
                        "bad_request",
                        format!("act: {e}"),
                    ));
                }
            };

            // Rate cap BEFORE the bus is consulted, so a rate-capped request never holds the lock.
            {
                let mut counter_guard = counter.lock().await;
                if let Err(e) = counter_guard.check(cfg) {
                    return Ok(error_frame(
                        Some(req.id.clone()),
                        "rate",
                        format!("act: {}", error_msg(&e)),
                    ));
                }
                counter_guard.record();
            }

            let mut guard = state.session.lock().await;
            let session = ensure_session(cfg, &mut guard).await?;
            let mut uinput = state.uinput.lock().await;
            let actuator = uinput
                .as_mut()
                .map(|b| b.as_mut() as &mut dyn UinputActuator);
            let result = session
                .act_with_wallclock(&act_request, actuator, cfg.max_wallclock)
                .await;
            match result {
                Ok(response) => Ok(ok_frame(
                    Some(req.id.clone()),
                    serde_json::to_value(response)?,
                )),
                Err(e) => Ok(error_frame(
                    Some(req.id.clone()),
                    "act",
                    format!("act: {}", error_msg(&e)),
                )),
            }
        }
        "burst" => {
            let (requests, stop_on_failure) = match req
                .request
                .as_ref()
                .ok_or_else(|| ActError::unsupported_action("burst", "no request object supplied"))
                .and_then(burst_requests_from_json)
            {
                Ok(parsed) => parsed,
                Err(e) => {
                    return Ok(error_frame(
                        Some(req.id.clone()),
                        "bad_request",
                        format!("burst: {}", error_msg(&e)),
                    ));
                }
            };

            // Each step is one act for the budgets, so a burst cannot outrun a per-act cap.
            let steps = u32::try_from(requests.len()).unwrap_or(u32::MAX);
            {
                let mut counter_guard = counter.lock().await;
                if let Err(e) = counter_guard.check_n(cfg, steps) {
                    return Ok(error_frame(
                        Some(req.id.clone()),
                        "rate",
                        format!("burst: {}", error_msg(&e)),
                    ));
                }
                counter_guard.record_n(steps);
            }

            let mut guard = state.session.lock().await;
            let session = ensure_session(cfg, &mut guard).await?;
            let mut uinput = state.uinput.lock().await;
            let actuator = uinput
                .as_mut()
                .map(|b| b.as_mut() as &mut dyn UinputActuator);
            match session
                .act_burst_with_wallclock(&requests, actuator, stop_on_failure, cfg.max_wallclock)
                .await
            {
                Ok(response) => Ok(ok_frame(
                    Some(req.id.clone()),
                    serde_json::to_value(response)?,
                )),
                Err(e) => Ok(error_frame(
                    Some(req.id.clone()),
                    "burst",
                    format!("burst: {}", error_msg(&e)),
                )),
            }
        }
        "session_log" => {
            let guard = state.session.lock().await;
            let Some(session) = guard.as_ref() else {
                return Ok(error_frame(
                    Some(req.id.clone()),
                    "no_session",
                    "no desktop session exists; call observe first".to_string(),
                ));
            };
            let log = session.audit();
            let entries: Vec<_> = log.entries().collect();
            Ok(ok_frame(
                Some(req.id.clone()),
                json!({
                    "revision": session.guard().revision(),
                    "entries": entries,
                    "open_incidents": log.open_incidents(),
                }),
            ))
        }
        other => Ok(error_frame(
            Some(req.id.clone()),
            "unknown_method",
            format!("unknown method: {other}"),
        )),
    }
}

async fn handle_client(
    cfg: Arc<Config>,
    counter: Arc<Mutex<Counter>>,
    state: Arc<ServerState>,
    stream: UnixStream,
) -> Result<()> {
    let (read_half, mut write_half) = stream.into_split();
    let mut lines = BufReader::new(read_half).lines();
    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let response = handle_request(cfg.as_ref(), counter.as_ref(), &state, &line).await?;
        write_half.write_all(response.as_bytes()).await?;
        write_half.write_all(b"\n").await?;
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    let cfg = Config::parse().context("parsing atspi-ego-lite command line")?;

    // Refuse to use an unsafe socket path. The brief is loopback+SSH-tunnel, never an open bind;
    // the simplest manifestation is "the socket path must be under XDG_RUNTIME_DIR".
    let runtime_dir =
        std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| format!("/run/user/{}", nix_geteuid()));
    let canonical_socket_parent = std::path::Path::new(&runtime_dir)
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from(&runtime_dir));
    if !cfg.socket.starts_with(&canonical_socket_parent) {
        anyhow::bail!(
            "refusing to listen on {}: sockets must live under XDG_RUNTIME_DIR={}",
            cfg.socket.display(),
            canonical_socket_parent.display()
        );
    }
    let chosen = [cfg.uinput, cfg.wayland, cfg.xtest]
        .iter()
        .filter(|on| **on)
        .count();
    anyhow::ensure!(
        chosen <= 1,
        "--uinput, --wayland and --xtest are mutually exclusive"
    );
    let uinput: Option<Box<dyn UinputActuator + Send>> = if cfg.wayland {
        Some(Box::new(
            WaylandBridge::connect().map_err(|e| anyhow::anyhow!("--wayland: {e}"))?,
        ))
    } else if cfg.xtest {
        Some(Box::new(
            X11Bridge::connect().map_err(|e| anyhow::anyhow!("--xtest: {e}"))?,
        ))
    } else if cfg.uinput {
        Some(Box::new(
            UinputBridge::open().context("opening /dev/uinput for --uinput")?,
        ))
    } else {
        None
    };
    let _ = std::fs::remove_file(&cfg.socket);
    let listener = UnixListener::bind(&cfg.socket)
        .with_context(|| format!("binding to {}", cfg.socket.display()))?;
    std::fs::set_permissions(
        &cfg.socket,
        std::os::unix::fs::PermissionsExt::from_mode(0o600),
    )
    .context("could not chmod the socket to 0o600")?;

    let counter = Arc::new(Mutex::new(Counter::new()));
    let state = Arc::new(ServerState {
        session: Mutex::new(None),
        uinput: Mutex::new(uinput),
    });
    let cfg = Arc::new(cfg);

    tracing::info!(
        socket = %cfg.socket.display(),
        allowlist = ?cfg.allowlist,
        deny = ?cfg.deny,
        uinput = cfg.uinput,
        wayland = cfg.wayland,
        xtest = cfg.xtest,
        max_acts = cfg.max_acts,
        max_acts_per_sec = cfg.max_acts_per_sec,
        max_wallclock_ms = cfg.max_wallclock.as_millis(),
        "atspi-ego-lite: ready"
    );

    loop {
        let (stream, _) = listener.accept().await?;
        let cfg = cfg.clone();
        let counter = counter.clone();
        let state = state.clone();
        // `atspi_perception::DesktopSession` is !Send (its bus connection is bound to the
        // current task), so we cannot `tokio::spawn` a client handler: process every accepted
        // connection inline on this single task. The Unix-listener accepts one connection at a
        // time, the handler yields only at bus round-trips, and rate/wallcaps cap per-call cost, so
        // a slow client is bounded by the per-act wallclock, not by being starved by another.
        if let Err(e) = handle_client(cfg, counter, state, stream).await {
            tracing::warn!("client terminated: {e:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn small_cfg(max_acts: u32, max_acts_per_sec: u32) -> Config {
        Config {
            socket: PathBuf::from("/tmp/socket"),
            token: "deadbeef".to_string(),
            allowlist: vec![],
            deny: vec![],
            depth: 6,
            uinput: false,
            wayland: false,
            xtest: false,
            max_acts_per_sec,
            max_acts,
            max_wallclock: Duration::from_millis(1000),
        }
    }

    #[test]
    fn rate_cap_refuses_after_max_acts_per_sec() {
        let cfg = small_cfg(100, 2);
        let mut c = Counter::new();
        assert!(c.check(&cfg).is_ok());
        c.record();
        assert!(c.check(&cfg).is_ok());
        c.record();
        // Third within one second: refused.
        assert!(c.check(&cfg).is_err());
        // Lifetime cap not yet hit: 2 used, 100 budget.
        assert_eq!(c.total, 2);
    }

    #[test]
    fn lifetime_cap_refuses_at_max_acts() {
        let cfg = small_cfg(2, 100);
        let mut c = Counter::new();
        c.record();
        c.record();
        assert!(c.check(&cfg).is_err());
    }

    #[test]
    fn a_burst_is_refused_whole_when_it_would_overrun_either_budget() {
        let cfg = small_cfg(5, 3);
        let mut c = Counter::new();
        // Four steps against a per-second cap of three: refused, and nothing is charged.
        assert!(c.check_n(&cfg, 4).is_err());
        assert_eq!(c.total, 0);
        // Three fit the second, and then the lifetime budget of five leaves room for two more.
        assert!(c.check_n(&cfg, 3).is_ok());
        c.record_n(3);
        assert!(c.check_n(&cfg, 3).is_err(), "only two lifetime acts remain");
        assert!(
            c.check_n(&cfg, 2).is_err(),
            "and the second is already spent"
        );
    }

    #[test]
    fn constant_time_eq_rejects_different_lengths_and_different_bytes() {
        assert!(constant_time_eq(b"abcd", b"abcd"));
        assert!(!constant_time_eq(b"abcd", b"abcde"));
        assert!(!constant_time_eq(b"abcd", b"abce"));
    }

    #[test]
    fn ok_frame_carries_id_and_payload() {
        let id = json!(1);
        let payload = json!({"a": 1});
        let s = ok_frame(Some(id.clone()), payload.clone());
        let parsed: Value = serde_json::from_str(&s).unwrap();
        assert_eq!(parsed["id"], id);
        assert_eq!(parsed["result"], payload);
    }

    #[test]
    fn ok_frame_omits_id_when_absent() {
        let payload = json!({"a": 1});
        let s = ok_frame(None, payload.clone());
        let parsed: Value = serde_json::from_str(&s).unwrap();
        assert!(parsed.get("id").is_none());
        assert_eq!(parsed["result"], payload);
    }

    #[test]
    fn error_frame_carries_id_code_and_message() {
        let id = json!(2);
        let s = error_frame(Some(id.clone()), "act", "act: refused".to_string());
        let parsed: Value = serde_json::from_str(&s).unwrap();
        assert_eq!(parsed["id"], id);
        assert_eq!(parsed["error"]["code"], "act");
        assert_eq!(parsed["error"]["message"], "act: refused");
    }

    #[test]
    fn req_id_extracts_id_field() {
        let v = req_id("{\"id\":7,\"method\":\"observe\"}");
        assert_eq!(v, Some(json!(7)));
        let v = req_id("not json");
        assert_eq!(v, None);
        let v = req_id("{\"method\":\"observe\"}");
        assert_eq!(v, None);
    }
}
