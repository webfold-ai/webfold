//! webfold-agent — the runnable transport for the native agent browser (`webfold::agent`).
//!
//! Two modes, one schema (`webfold::agent::protocol`), both line-delimited JSON — one JSON
//! request per line, one JSON response per line, correlated by the request's `id` (never by
//! arrival order):
//!
//! ```text
//! # stdio (default): a driver process speaks JSONL on stdin/stdout
//! webfold-agent < requests.jsonl
//!
//! # loopback TCP: a viewer or integration worker connects to it
//! webfold-agent --listen 127.0.0.1:8787
//!
//! # replay a script and print the transcript (used by the gate + demos)
//! webfold-agent --replay ~/projects/.agent-work/scratch/jev/agent-demo.jsonl
//! ```
//!
//! Security default: `--listen` **refuses** any non-loopback bind address. Exposing this backend
//! on `0.0.0.0` would hand a remote caller this process's HTTP client and page state, so it is an
//! error, not a warning. Remote viewing belongs behind an SSH tunnel to the loopback port.
//!
//! There is no `Runtime.evaluate`, no injected script and no snapshot.js anywhere in this binary:
//! it drives `webfold::agent::AgentBrowser`, whose observations come from the real
//! `webfold::dom::Document` the native parser built.

use std::io::{self, BufRead, BufReader, Write};
use std::net::TcpListener;

use serde_json::json;
use webfold::agent::protocol::{ActError, ActRequest, Op, Request, Response};
use webfold::agent::AgentBrowser;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut listen: Option<String> = None;
    let mut replay: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--listen" => {
                i += 1;
                listen = args.get(i).cloned();
            }
            "--replay" => {
                i += 1;
                replay = args.get(i).cloned();
            }
            "--help" | "-h" => {
                eprintln!(
                    "webfold-agent [--listen 127.0.0.1:PORT] [--replay FILE]\n\
                     Line-delimited JSON agent-browser transport over the native webfold backend.\n\
                     Requests: open, load_html, observe, act, close, capabilities."
                );
                return;
            }
            other => {
                eprintln!("webfold-agent: unknown argument {other:?}");
                std::process::exit(2);
            }
        }
        i += 1;
    }

    let mut browser = AgentBrowser::new();
    match (listen, replay) {
        (Some(addr), _) => serve_tcp(&mut browser, &addr),
        (None, Some(path)) => replay_file(&mut browser, &path),
        (None, None) => serve_stdio(&mut browser),
    }
}

fn serve_stdio(browser: &mut AgentBrowser) {
    let stdin = io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let response = handle_line(browser, &line);
        let mut out = io::stdout().lock();
        let _ = writeln!(out, "{response}");
        let _ = out.flush();
    }
}

fn replay_file(browser: &mut AgentBrowser, path: &str) {
    let file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("webfold-agent: cannot open {path}: {e}");
            std::process::exit(2);
        }
    };
    let mut out = io::stdout().lock();
    for line in BufReader::new(file).lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let response = handle_line(browser, &line);
        let _ = writeln!(out, "{response}");
        let _ = out.flush();
    }
}

fn serve_tcp(browser: &mut AgentBrowser, addr: &str) {
    let bind = normalize_loopback(addr);
    let listener = match TcpListener::bind(&bind) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("webfold-agent: bind {bind} failed: {e}");
            std::process::exit(2);
        }
    };
    eprintln!(
        "webfold-agent: listening on {bind} (line-delimited JSON; replies carry the request id)"
    );
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let reader = BufReader::new(match stream.try_clone() {
            Ok(s) => s,
            Err(_) => continue,
        });
        let mut writer = stream;
        for line in reader.lines() {
            let Ok(line) = line else { break };
            if line.trim().is_empty() {
                continue;
            }
            let response = handle_line(browser, &line);
            if writeln!(writer, "{response}").is_err() || writer.flush().is_err() {
                break;
            }
        }
    }
}

/// Refuse anything that is not loopback. An unrestricted bind would publish this process's page
/// state and HTTP client to the network; that is a decision for an operator behind a tunnel, not
/// a default.
fn normalize_loopback(addr: &str) -> String {
    let host_port = if addr.contains(':') && !addr.starts_with('[') {
        addr.to_string()
    } else {
        format!("127.0.0.1:{addr}")
    };
    let host = host_port
        .rsplit_once(':')
        .map(|(h, _)| h)
        .unwrap_or("127.0.0.1")
        .trim_matches(|c| c == '[' || c == ']');
    let is_loopback = matches!(host, "127.0.0.1" | "localhost" | "::1" | "0:0:0:0:0:0:0:1");
    if !is_loopback {
        eprintln!(
            "webfold-agent: refusing non-loopback bind {host_port:?}; \
             use an SSH tunnel to a 127.0.0.1 port instead"
        );
        std::process::exit(2);
    }
    host_port
}

/// Handle one request line, and **never let a backend panic take the session with it**.
///
/// A panic anywhere under the parser used to abort the process, so the caller saw a closed pipe
/// and no reply at all: the worst possible failure for a driver, because it cannot distinguish
/// "this page broke the backend" from "the backend is gone". It is not theoretical — a
/// non-char-boundary slice in `decode_entities` killed the whole transport on python.org,
/// gitlab.com and reddit.com.
///
/// The panic is caught, the message is reported as an `ActError` on the request's own id, and the
/// loop continues with the next line. The session survives; the caller learns exactly which
/// request failed and why.
fn handle_line(browser: &mut AgentBrowser, line: &str) -> String {
    let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| handle_line_inner(browser, line)));
    match caught {
        Ok(response) => response,
        Err(payload) => {
            let detail = panic_message(&payload);
            // Keep the driver informed on stderr too: this is a defect in the backend, not
            // something the caller can be expected to handle, and silence would hide it.
            eprintln!("webfold-agent: recovered from a backend panic: {detail}");
            let id = serde_json::from_str::<Request>(line)
                .ok()
                .and_then(|r| r.id.clone());
            serde_json::to_string(&Response::err(
                id,
                ActError::NavigationFailed { url: line.chars().take(200).collect(), reason: detail },
            ))
            .unwrap_or_else(|_| "{}".to_string())
        }
    }
}

/// The panic message, or a marker when the payload was not the expected shape.
fn panic_message(payload: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(msg) = payload.downcast_ref::<&str>() {
        (*msg).to_string()
    } else if let Some(msg) = payload.downcast_ref::<String>() {
        msg.clone()
    } else {
        "the backend panicked on this request".to_string()
    }
}

fn handle_line_inner(browser: &mut AgentBrowser, line: &str) -> String {
    let request: Request = match serde_json::from_str(line) {
        Ok(r) => r,
        Err(e) => {
            return serde_json::to_string(&Response::err(
                None,
                ActError::InvalidPayload {
                    reason: format!("request is not valid JSON for the agent schema: {e}"),
                },
            ))
            .unwrap_or_else(|_| "{}".to_string());
        }
    };
    let id = request.id.clone();
    let response = match request.op {
        Op::Capabilities => Response::ok_note(
            id,
            browser.backend(),
            "native webfold agent browser: real DOM, no JavaScript runtime".to_string(),
        ),
        Op::Open { session_id, url } => match browser.open(&session_id, &url) {
            Ok(obs) => Response::ok_observation(id, obs),
            Err(e) => Response::err(id, e),
        },
        Op::LoadHtml {
            session_id,
            url,
            html,
        } => match browser.load_html(&session_id, &url, &html) {
            Ok(obs) => Response::ok_observation(id, obs),
            Err(e) => Response::err(id, e),
        },
        Op::Observe { session_id } => match browser.observe(&session_id) {
            Ok(obs) => Response::ok_observation(id, obs),
            Err(e) => Response::err(id, e),
        },
        Op::Act { request } => match browser.act(&request) {
            Ok(act) => Response::ok_act(id, act),
            Err(e) => Response::err(id, e),
        },
        Op::Close { session_id } => match browser.close(&session_id) {
            Ok(()) => Response::ok_note(
                id,
                browser.backend(),
                json!({"closed": session_id}).to_string(),
            ),
            Err(e) => Response::err(id, e),
        },
    };
    serde_json::to_string(&response).unwrap_or_else(|e| {
        format!("{{\"ok\":false,\"error\":{{\"code\":\"serialize\",\"reason\":\"{e}\"}}}}")
    })
}

/// Re-export so a driver can build requests without depending on the crate's test helpers.
pub fn act_request(
    session_id: &str,
    revision: u64,
    handle: &str,
    action: webfold::agent::protocol::ActionKind,
) -> ActRequest {
    ActRequest {
        session_id: session_id.to_string(),
        revision,
        handle: handle.to_string(),
        action,
        payload: Default::default(),
    }
}
