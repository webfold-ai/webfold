//! `cua-adapter` — the AT-SPI2-cua desktop backend as a runnable, line-delimited JSON service.
//!
//! This is the exact callable contract the BRIEF asks every backend to publish, in the simplest
//! transport that carries it: one JSON request per line on stdin, one JSON response per line on
//! stdout, correlated by the request's own `id`. No injected JavaScript is involved anywhere —
//! observation reads the accessibility bus, actuation calls accessibility interfaces
//! (`Action`, `EditableText`, `Selection`, `Value`) and, only when `--uinput` is given and
//! `/dev/uinput` is writable, synthesized HID events for `key`, `scroll` and `drag`.
//!
//! ```text
//! {"id":1,"method":"capabilities"}
//! {"id":2,"method":"observe"}
//! {"id":3,"method":"act","request":{"session_id":"…","revision":1,"handle":"e7","action":{"kind":"click"}}}
//! {"id":4,"method":"burst","request":{"session_id":"…","revision":1,"actions":[{"handle":"e7","kind":"click"}]}}
//! {"id":5,"method":"session_log"}
//! {"id":6,"method":"shutdown"}
//! ```
//!
//! Configuration is explicit and command-line only — an allowlist of application-name fragments,
//! an optional deny list, a traversal depth, and whether the uinput actuator is wired. There is no
//! implicit "act on whatever is focused" mode and no fallback backend: if the allowlist matches
//! nothing, `observe` says so with an empty, honest action list.

use anyhow::{Context, Result};
use atspi_perception::agent::ActRequest;
#[cfg(test)]
use atspi_perception::agent::{Action, ActionKind};
use atspi_perception::{
    burst_requests_from_json, ActError, ActErrorCode, DesktopSession, UinputActuator,
};
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::AsyncBufReadExt;
use atspi_perception::uinput::UinputBridge;
use atspi_perception::wayland::WaylandBridge;
use atspi_perception::x11::X11Bridge;

#[derive(Debug, Deserialize)]
struct Request {
    #[serde(default)]
    id: Value,
    method: String,
    #[serde(default)]
    request: Option<Value>,
}

#[derive(Debug, Clone)]
struct Config {
    allowlist: Vec<String>,
    deny: Vec<String>,
    depth: usize,
    uinput: bool,
    wayland: bool,
    xtest: bool,
}

impl Config {
    fn parse() -> Result<Self> {
        let mut allowlist = Vec::new();
        let mut deny = Vec::new();
        let mut depth = 6usize;
        let mut uinput = false;
        let mut wayland = false;
        let mut xtest = false;
        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                // An allowlist fragment is REQUIRED. There is deliberately no default: a desktop
                // backend with no allowlist would be a backend that could drive every window the
                // user has open, which is exactly what this backend must never be.
                "--allow" => {
                    let value = args
                        .next()
                        .context("--allow needs an application-name fragment")?;
                    allowlist.push(value);
                }
                "--deny" => {
                    let value = args
                        .next()
                        .context("--deny needs an element-name fragment")?;
                    deny.push(value);
                }
                "--depth" => {
                    depth = args
                        .next()
                        .context("--depth needs a number")?
                        .parse()
                        .context("--depth must be a number")?;
                }
                "--uinput" => uinput = true,
                "--wayland" => wayland = true,
                "--xtest" => xtest = true,
                "--help" | "-h" => {
                    println!(
                        "cua-adapter --allow <app-name-fragment> [--allow …] [--deny <name-fragment>]… [--depth N] [--uinput | --wayland | --xtest]\n\
                         \n\
                         Reads newline-delimited JSON requests on stdin, writes one JSON response\n\
                         per line on stdout. Methods: capabilities, observe, act, burst, session_log, shutdown.\n\
                         \n\
                         --allow is required and may be repeated. Only applications whose name\n\
                         contains a fragment are observed or acted on.\n\
                         --deny may be repeated. Elements whose name contains a fragment are offered no action.\n\
                         --uinput wires the /dev/uinput actuator for key, scroll and drag. Without it those\n\
                         acts are offered as unsupported and, if requested anyway, fail closed with actuation_failed.\n\
                         --wayland wires a Wayland virtual keyboard and pointer instead (sway, labwc, hyprland).\n\
                         It replaces --uinput; the two are mutually exclusive.\n\
                         --xtest wires the X11 XTEST extension instead (a real input path on an X display,\n\
                         no /dev/uinput needed). Also mutually exclusive with the other two."
                    );
                    std::process::exit(0);
                }
                other => anyhow::bail!("unknown argument: {other}"),
            }
        }
        if allowlist.is_empty() {
            anyhow::bail!(
                "--allow is required: this backend will not observe or drive an unscoped desktop"
            );
        }
        Ok(Self {
            allowlist,
            deny,
            depth,
            uinput,
            wayland,
            xtest,
        })
    }
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let config = Config::parse()?;
    let chosen = [config.uinput, config.wayland, config.xtest]
        .iter()
        .filter(|on| **on)
        .count();
    anyhow::ensure!(
        chosen <= 1,
        "--uinput, --wayland and --xtest are mutually exclusive"
    );
    let hid = chosen == 1;
    let mut bridge: Option<Box<dyn UinputActuator + Send>> = if config.wayland {
        Some(Box::new(
            WaylandBridge::connect().map_err(|e| anyhow::anyhow!("--wayland: {e}"))?,
        ))
    } else if config.xtest {
        Some(Box::new(
            X11Bridge::connect().map_err(|e| anyhow::anyhow!("--xtest: {e}"))?,
        ))
    } else if config.uinput {
        Some(Box::new(
            UinputBridge::open().context("opening /dev/uinput for --uinput")?,
        ))
    } else {
        None
    };
    let mut session = DesktopSession::connect(config.allowlist.clone(), config.depth, hid)
        .await
        .context("connecting to org.a11y.Bus")?
        .with_deny(config.deny.clone());

    let stdin = tokio::io::stdin();
    let mut lines = tokio::io::BufReader::new(stdin).lines();
    let mut out = std::io::stdout();

    while let Some(line) = lines.next_line().await? {
        if line.trim().is_empty() {
            continue;
        }
        let parsed: Request = match serde_json::from_str(&line) {
            Ok(r) => r,
            Err(e) => {
                write_response(
                    &mut out,
                    json!({
                        "id": Value::Null,
                        "ok": false,
                        "error": { "code": "malformed_request", "message": e.to_string(), "hint": "one JSON object per line" },
                    }),
                )?;
                continue;
            }
        };

        let response = match parsed.method.as_str() {
            "capabilities" => Ok(json!({
                "backend": {
                    "identity": "atspi2-cua",
                    "protocol": "at-spi2",
                    "actuation": atspi_perception::BackendIdentity::default().actuation,
                    "uinput_available": hid,
                },
                "session_id": session.session_id(),
                "allowlist": config.allowlist,
                "deny": config.deny,
                "depth": config.depth,
                "methods": ["capabilities", "observe", "act", "burst", "session_log", "shutdown"],
                "error_codes": [
                    "stale_handle", "unknown_handle", "revision_mismatch", "cross_session",
                    "unsupported_action", "disabled_element", "out_of_scope", "safety_gate",
                    "actuation_failed", "journal_unavailable",
                ],
            })),
            "observe" => session
                .observe()
                .await
                .map(|observation| json!({ "observation": observation }))
                .map_err(|e| ActError::actuation_failed("observe", e.to_string())),
            "act" => match parsed.request {
                None => Err(ActError::unsupported_action(
                    "act",
                    "no request object supplied",
                )),
                // A malformed request is a refusal the caller can read, not a reason to exit: the
                // adapter must keep serving the next line.
                Some(raw) => match serde_json::from_value::<ActRequest>(raw) {
                    Err(e) => Err(ActError::unsupported_action(
                        "act",
                        format!("malformed act request: {e}"),
                    )),
                    Ok(act) => {
                        let actuator = bridge
                            .as_mut()
                            .map(|b| b.as_mut() as &mut dyn UinputActuator);
                        session
                            .act(&act, actuator)
                            .await
                            .map(|response| json!({ "act": response }))
                    }
                },
            },
            "burst" => match parsed
                .request
                .as_ref()
                .map(burst_requests_from_json)
                .unwrap_or_else(|| {
                    Err(ActError::unsupported_action(
                        "burst",
                        "no request object supplied",
                    ))
                }) {
                Err(e) => Err(e),
                Ok((requests, stop_on_failure)) => {
                    let actuator = bridge
                        .as_mut()
                        .map(|b| b.as_mut() as &mut dyn UinputActuator);
                    session
                        .act_burst(&requests, actuator, stop_on_failure)
                        .await
                        .map(|response| json!({ "burst": response }))
                }
            },
            "session_log" => {
                let log = session.audit();
                let entries: Vec<_> = log.entries().collect();
                Ok(json!({
                    "revision": session.guard().revision(),
                    "entries": entries,
                    "open_incidents": log.open_incidents(),
                }))
            }
            "shutdown" => {
                write_response(
                    &mut out,
                    json!({ "id": parsed.id, "ok": true, "stopped": true }),
                )?;
                break;
            }
            other => Err(ActError::unsupported_action(other, "unknown method")),
        };

        let payload = match response {
            Ok(mut body) => {
                // Merged rather than spread: `json!` has no `..spread` form, and the id has to be
                // correlated onto whatever the method produced.
                if let Some(map) = body.as_object_mut() {
                    map.insert("id".to_string(), parsed.id.clone());
                    map.insert("ok".to_string(), Value::Bool(true));
                }
                body
            }
            Err(e) => {
                tracing::info!(code = e.code.as_str(), message = %e.message, "act refused");
                json!({
                    "id": parsed.id,
                    "ok": false,
                    "error": { "code": e.code.as_str(), "message": e.message, "hint": e.hint },
                })
            }
        };
        write_response(&mut out, payload)?;
    }

    Ok(())
}

fn write_response(out: &mut impl std::io::Write, payload: Value) -> Result<()> {
    let mut bytes = serde_json::to_vec(&payload)?;
    bytes.push(b'\n');
    out.write_all(&bytes)?;
    out.flush()?;
    Ok(())
}

/// Keeps the unused-import surface honest: `ActErrorCode` is re-exported for callers embedding
/// this adapter and must match the codes the adapter emits.
#[allow(dead_code)]
const EMITTED_CODES: [ActErrorCode; 10] = [
    ActErrorCode::StaleHandle,
    ActErrorCode::UnknownHandle,
    ActErrorCode::RevisionMismatch,
    ActErrorCode::CrossSession,
    ActErrorCode::UnsupportedAction,
    ActErrorCode::DisabledElement,
    ActErrorCode::OutOfScope,
    ActErrorCode::SafetyGate,
    ActErrorCode::ActuationFailed,
    ActErrorCode::JournalUnavailable,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_and_request_types_are_the_ones_the_contract_publishes() {
        // Compile-time evidence that the adapter speaks the published types rather than
        // re-describing them: a change to the schema breaks this test, not a caller at runtime.
        let req = ActRequest {
            session_id: "s".into(),
            revision: 0,
            handle: "e0".into(),
            action: Action::new(ActionKind::Click, None),
        };
        let json = serde_json::to_value(&req).unwrap();
        assert_eq!(json["action"]["kind"], "click");
        assert_eq!(json["action"]["verify"], "final");
        assert!(json.get("revision").is_some());
    }

    #[test]
    fn every_emitted_code_has_a_wire_spelling() {
        for code in EMITTED_CODES {
            assert!(!code.as_str().is_empty());
            assert_eq!(ActErrorCode::from_str(code.as_str()), Some(code));
        }
    }
}
