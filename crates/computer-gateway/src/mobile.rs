//! The mobile surface of the gateway: the UI tree, the display, and the `touch.v1` WebSocket
//! sub-protocol.
//!
//! Everything here sits behind the same prelude as the rest of the gateway (trusted peer, rate
//! limit, tenant, token, Origin, stream limits). Nothing takes a program, a command line or a path:
//! the display takes an integer `0..=3`, and a touch frame is a fixed-size binary record.
//!
//! ## `touch.v1`
//!
//! `GET /v1/computers/{id}/stream?token=…` with `Sec-WebSocket-Protocol: touch.v1` (the same
//! endpoint, token, Origin check, limits and re-authentication as the pixel stream, which keeps
//! speaking `binary`). Client to server, binary frames only:
//!
//! ```text
//! 'T' | version u8 = 1 | seq u32 BE | count u8 (1..=5) | count x ( id u8 | phase u8 | x u16 BE | y u16 BE | pressure u16 BE )
//! phase: 0 down, 1 move, 2 up, 3 cancel;   x, y, pressure: 0..65535 map to 0.0..=1.0 of the display
//! ```
//!
//! Server to client, only when something is not delivered: `'R' | seq u32 BE | code u8`, code 1
//! refused (not the holder, stale epoch), 2 view-only (dropped and audited), 3 no gesture, 4 invalid,
//! 5 channel down, 6 not booted, 7 failed, 8 unsupported, 10 no touch device.
//! Frames are decided under the Computer's lock exactly like pointer events on the pixel stream; a
//! `view` token's frames never reach the device.

use crate::app::{authn, err, fetch, prelude, read_json, respond, unauthorized, AppState, Peer};
use crate::config::Bucket;
use crate::limits::TokenBucket;
use axum::body::Body;
use axum::extract::ws::{CloseFrame, Message, WebSocket};
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderMap, Request, StatusCode};
use axum::response::Response;
use computer_mobile_core::{DeviceError, DeviceOp, Rotation, TreeError};
use computer_session::{Computer, DeviceOpError, Scope, TouchError, Verified};
use futures_util::{SinkExt, StreamExt};
use computer_takeover::input::{InputOutcome, Phase, Pointer, SinkError, TouchFrame};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// WebSocket close code: policy violation (token revoked or expired).
const CLOSE_POLICY: u16 = 1008;
/// WebSocket close code: unsupported data.
const CLOSE_UNSUPPORTED: u16 = 1003;
/// WebSocket close code: going away.
const CLOSE_AWAY: u16 = 1001;
/// Longest a UI dump may take before the request gives up.
const TREE_TIMEOUT: Duration = Duration::from_secs(20);

// ---- the UI tree ---------------------------------------------------------------------------

/// Computers with a dump in flight. One at a time per Computer: dumps are serialised on the device
/// anyway, and a flood of requests must not park the blocking pool behind one slow screen.
fn in_flight() -> &'static Mutex<HashSet<String>> {
    static S: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashSet::new()))
}

struct DumpSlot(String);

impl DumpSlot {
    fn take(id: &str) -> Option<DumpSlot> {
        let mut set = in_flight().lock().unwrap_or_else(|p| p.into_inner());
        set.insert(id.to_string()).then(|| DumpSlot(id.to_string()))
    }
}

impl Drop for DumpSlot {
    fn drop(&mut self) {
        in_flight()
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.0);
    }
}

fn tree_err(e: &TreeError) -> Response {
    match e {
        TreeError::Unsupported => err(StatusCode::NOT_FOUND, "no_tree"),
        TreeError::NotBooted => err(StatusCode::SERVICE_UNAVAILABLE, "not_booted"),
        TreeError::Unavailable(_) => err(StatusCode::BAD_GATEWAY, "device_unavailable"),
        TreeError::NotAHierarchy(_) | TreeError::Parse(_) | TreeError::NoUsableBounds => {
            err(StatusCode::BAD_GATEWAY, "tree_unreadable")
        }
    }
}

/// `GET /v1/computers/{id}/tree`: the screen as a UI tree. `view`, `control` and `agent` tokens may
/// read it (it is what the stream shows, in text). Never an empty tree in place of an error.
pub(crate) async fn tree(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    Path(id): Path<String>,
) -> Response {
    let ctx = match prelude(&state, peer, &headers, false) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let c = match fetch(&state, &ctx, &id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    if let Err(r) = authn(
        &state,
        &c,
        &headers,
        &[Scope::View, Scope::Control, Scope::Agent],
    ) {
        return r;
    }
    let Some(slot) = DumpSlot::take(c.id().as_str()) else {
        return err(StatusCode::TOO_MANY_REQUESTS, "tree_busy");
    };
    let c2 = c.clone();
    let job = tokio::task::spawn_blocking(move || {
        let r = c2.ui_tree();
        drop(slot);
        r
    });
    match tokio::time::timeout(TREE_TIMEOUT, job).await {
        Ok(Ok(Ok(t))) => match serde_json::to_value(&t) {
            Ok(v) => respond(StatusCode::OK, &v),
            Err(_) => err(StatusCode::INTERNAL_SERVER_ERROR, "tree_unreadable"),
        },
        Ok(Ok(Err(e))) => tree_err(&e),
        Ok(Err(_)) => err(StatusCode::INTERNAL_SERVER_ERROR, "tree_unreadable"),
        Err(_) => err(StatusCode::GATEWAY_TIMEOUT, "tree_timeout"),
    }
}

// ---- the display ---------------------------------------------------------------------------------

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct DisplayBody {
    /// Quarter turns, `0..=3`.
    rotation: Option<u8>,
    /// The fencing epoch, required for an `agent` token.
    epoch: Option<u64>,
}

fn device_op_err(state: &AppState, e: DeviceOpError) -> Response {
    match e {
        DeviceOpError::ViewOnly => err(StatusCode::FORBIDDEN, "view_only"),
        DeviceOpError::Refused(r) => respond(
            StatusCode::CONFLICT,
            &json!({ "error": "refused", "reason": r.code() }),
        ),
        DeviceOpError::Token(_) => unauthorized(state),
        DeviceOpError::Closed => err(StatusCode::GONE, "closed"),
        DeviceOpError::NoDevice => err(StatusCode::NOT_FOUND, "no_device"),
        DeviceOpError::Device(d) => match d {
            DeviceError::Unsupported => err(StatusCode::NOT_IMPLEMENTED, "unsupported"),
            DeviceError::NotBooted => err(StatusCode::SERVICE_UNAVAILABLE, "not_booted"),
            DeviceError::UnknownApk => err(StatusCode::NOT_FOUND, "unknown_apk"),
            DeviceError::Unconfirmed => err(StatusCode::BAD_GATEWAY, "unconfirmed"),
            DeviceError::Unavailable(_) => err(StatusCode::BAD_GATEWAY, "device_unavailable"),
            DeviceError::Failed(_) => err(StatusCode::BAD_GATEWAY, "device_error"),
        },
    }
}

/// `PATCH /v1/computers/{id}/display` with `{"rotation": 0..3}`: locks the display to a rotation.
/// Gated (the `control` token must hold the takeover, or an `agent` token must present its epoch),
/// audited (`device_rotated`), read back from the device, and any finger that is down is cancelled
/// first. The stream then announces the new size by itself (RFB DesktopSize).
pub(crate) async fn display(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    Path(id): Path<String>,
    req: Request<Body>,
) -> Response {
    let ctx = match prelude(&state, peer, &headers, false) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let c = match fetch(&state, &ctx, &id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let v = match authn(&state, &c, &headers, &[Scope::Control, Scope::Agent]) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let body: DisplayBody = match read_json(&state, req.into_body()).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let Some(rot) = body.rotation.and_then(Rotation::new) else {
        return err(StatusCode::BAD_REQUEST, "bad_rotation");
    };
    let op = DeviceOp::Rotate(rot);
    let c2 = c.clone();
    let epoch = body.epoch;
    let done = tokio::task::spawn_blocking(move || match v.scope {
        Scope::Agent => match epoch {
            Some(e) => c2.agent_device_op(&v, e, &op),
            None => Err(DeviceOpError::Refused(
                computer_takeover::Refusal::InvalidInput("epoch required"),
            )),
        },
        _ => c2.human_device_op(&v, &op),
    })
    .await;
    match done {
        Ok(Ok(computer_mobile_core::DeviceReceipt::Display(d))) => respond(
            StatusCode::OK,
            &json!({ "rotation": d.rotation.quarter_turns(), "width": d.width, "height": d.height }),
        ),
        Ok(Ok(_)) => err(StatusCode::INTERNAL_SERVER_ERROR, "device_error"),
        Ok(Err(e)) => device_op_err(&state, e),
        Err(_) => err(StatusCode::INTERNAL_SERVER_ERROR, "device_error"),
    }
}

// ---- touch.v1 ------------------------------------------------------------------------------------

/// Bytes of a frame with `n` pointers.
pub const fn frame_len(n: usize) -> usize {
    7 + 8 * n
}

/// Decodes one `touch.v1` client frame.
pub fn decode_touch(b: &[u8]) -> Result<TouchFrame, &'static str> {
    if b.len() < frame_len(1) || b[0] != b'T' || b[1] != 1 {
        return Err("not a touch.v1 frame");
    }
    let n = usize::from(b[6]);
    if !(1..=computer_takeover::input::MAX_POINTERS).contains(&n) || b.len() != frame_len(n) {
        return Err("bad pointer count or length");
    }
    let seq = u32::from_be_bytes([b[2], b[3], b[4], b[5]]);
    let unit = |hi: u8, lo: u8| f32::from(u16::from_be_bytes([hi, lo])) / 65535.0;
    let mut pointers = Vec::with_capacity(n);
    for rec in b[7..].chunks_exact(8) {
        let phase = match rec[1] {
            0 => Phase::Down,
            1 => Phase::Move,
            2 => Phase::Up,
            3 => Phase::Cancel,
            _ => return Err("bad phase"),
        };
        pointers.push(Pointer {
            id: rec[0],
            x: unit(rec[2], rec[3]),
            y: unit(rec[4], rec[5]),
            pressure: unit(rec[6], rec[7]),
            phase,
        });
    }
    Ok(TouchFrame::new(seq, pointers))
}

/// Encodes a frame as a `touch.v1` client frame (for clients and tests).
pub fn encode_touch(f: &TouchFrame) -> Vec<u8> {
    let mut out = vec![b'T', 1];
    out.extend_from_slice(&f.seq.to_be_bytes());
    out.push(f.pointers.len() as u8);
    let q = |v: f32| ((v.clamp(0.0, 1.0) * 65535.0).round() as u16).to_be_bytes();
    for p in &f.pointers {
        out.push(p.id);
        out.push(match p.phase {
            Phase::Down => 0,
            Phase::Move => 1,
            Phase::Up => 2,
            Phase::Cancel => 3,
        });
        out.extend_from_slice(&q(p.x));
        out.extend_from_slice(&q(p.y));
        out.extend_from_slice(&q(p.pressure));
    }
    out
}

fn ack(seq: u32, code: u8) -> Message {
    let mut b = vec![b'R'];
    b.extend_from_slice(&seq.to_be_bytes());
    b.push(code);
    Message::Binary(b.into())
}

fn close(code: u16, reason: &'static str) -> Message {
    Message::Close(Some(CloseFrame {
        code,
        reason: reason.into(),
    }))
}

/// Result of one frame: an ack code to send, or the end of the connection.
enum Verdict {
    Nothing,
    Ack(u8),
    End(u16, &'static str),
}

fn judge(r: Result<InputOutcome, TouchError>) -> Verdict {
    match r {
        Ok(InputOutcome::Delivered) => Verdict::Nothing,
        Ok(InputOutcome::NoGesture) => Verdict::Ack(3),
        Ok(InputOutcome::ChannelDown) => Verdict::Ack(5),
        Ok(InputOutcome::NotBooted) => Verdict::Ack(6),
        Ok(InputOutcome::Failed) => Verdict::Ack(7),
        Ok(InputOutcome::Unsupported) => Verdict::Ack(8),
        Err(TouchError::Refused(_)) => Verdict::Ack(1),
        Err(TouchError::ViewOnly) => Verdict::Ack(2),
        Err(TouchError::Sink(SinkError::Refused)) => Verdict::Ack(1),
        Err(TouchError::Sink(SinkError::Invalid(_))) => Verdict::Ack(4),
        Err(TouchError::Sink(SinkError::Fatal(_))) => Verdict::End(1011, "touch device failed"),
        Err(TouchError::NoTouchDevice) => Verdict::End(CLOSE_UNSUPPORTED, "no touch device"),
        Err(TouchError::Token(_) | TouchError::Closed) => {
            Verdict::End(CLOSE_POLICY, "authorisation ended")
        }
    }
}

/// Serves one `touch.v1` connection (already authenticated and admitted by the stream handler).
pub(crate) async fn touch_bridge(
    socket: WebSocket,
    state: Arc<AppState>,
    computer: Computer,
    token: Verified,
    mut revoked: tokio::sync::watch::Receiver<u64>,
) {
    let cfg = &state.cfg;
    let write_timeout = Duration::from_secs(10);
    let (mut tx, mut rx) = socket.split();
    let mut bucket = TokenBucket::new(Bucket { ..cfg.rate_input }, Instant::now());
    let mut tick = tokio::time::interval(Duration::from_millis(cfg.reauth_interval_ms));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let idle = Duration::from_millis(cfg.stream_idle_timeout_ms);
    let ping_every = Duration::from_millis(cfg.ping_interval_ms);
    let mut last_rx = Instant::now();
    let mut last_ping = Instant::now();
    let mut watching = true;
    loop {
        tokio::select! {
            m = rx.next() => {
                last_rx = Instant::now();
                match m {
                    None | Some(Err(_) | Ok(Message::Close(_))) => break,
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                    Some(Ok(Message::Text(_))) => {
                        state.metrics.ws_protocol_violations.fetch_add(1, Ordering::Relaxed);
                        let _ = tokio::time::timeout(write_timeout, tx.send(close(CLOSE_UNSUPPORTED, "binary frames only"))).await;
                        break;
                    }
                    Some(Ok(Message::Binary(data))) => {
                        let frame = match decode_touch(&data) {
                            Ok(f) => f,
                            Err(_) => {
                                state.metrics.ws_protocol_violations.fetch_add(1, Ordering::Relaxed);
                                let _ = tokio::time::timeout(write_timeout, tx.send(close(CLOSE_UNSUPPORTED, "bad touch frame"))).await;
                                break;
                            }
                        };
                        if !bucket.allow(Instant::now()) {
                            state.metrics.input_rate_dropped.fetch_add(1, Ordering::Relaxed);
                            continue;
                        }
                        let (c, t, f) = (computer.clone(), token.clone(), frame.clone());
                        let r = tokio::task::spawn_blocking(move || c.human_touch(&t, &f)).await;
                        let verdict = match r {
                            Ok(r) => judge(r),
                            Err(_) => Verdict::End(1011, "touch device failed"),
                        };
                        match verdict {
                            Verdict::Nothing => {}
                            Verdict::Ack(code) => {
                                if !matches!(tokio::time::timeout(write_timeout, tx.send(ack(frame.seq, code))).await, Ok(Ok(()))) {
                                    break;
                                }
                            }
                            Verdict::End(code, why) => {
                                let _ = tokio::time::timeout(write_timeout, tx.send(close(code, why))).await;
                                break;
                            }
                        }
                    }
                }
            }
            woken = revoked.changed(), if watching => {
                if woken.is_err() {
                    watching = false;
                    continue;
                }
                if computer.revalidate(&token).is_err() {
                    state.metrics.streams_closed_revoked.fetch_add(1, Ordering::Relaxed);
                    state.metrics.streams_closed_pushed.fetch_add(1, Ordering::Relaxed);
                    let _ = tokio::time::timeout(write_timeout, tx.send(close(CLOSE_POLICY, "authorisation ended"))).await;
                    break;
                }
            }
            _ = tick.tick() => {
                if computer.revalidate(&token).is_err() {
                    state.metrics.streams_closed_revoked.fetch_add(1, Ordering::Relaxed);
                    let _ = tokio::time::timeout(write_timeout, tx.send(close(CLOSE_POLICY, "authorisation ended"))).await;
                    break;
                }
                if last_rx.elapsed() > idle {
                    state.metrics.streams_closed_idle.fetch_add(1, Ordering::Relaxed);
                    let _ = tokio::time::timeout(write_timeout, tx.send(close(CLOSE_AWAY, "idle"))).await;
                    break;
                }
                if last_ping.elapsed() >= ping_every {
                    last_ping = Instant::now();
                    let _ = tokio::time::timeout(write_timeout, tx.send(Message::Ping(Vec::new().into()))).await;
                }
            }
        }
    }
    let _ = tokio::time::timeout(Duration::from_secs(1), tx.close()).await;
}

/// Applies the `kind` and `profile` of a create request to `spec`. A mobile kind needs a known
/// preset, which sets the screen; a desktop takes no preset; `ios` is not built. The error is the
/// stable code the API answers `400` with.
pub(crate) fn apply_kind(
    spec: &mut computer_session::ComputerSpec,
    kind: Option<&str>,
    profile: Option<&str>,
) -> Result<(), &'static str> {
    use computer_mobile_core::DeviceKind;
    let kind = match kind {
        None => DeviceKind::Desktop,
        Some(k) => DeviceKind::parse(k).ok_or("invalid_kind")?,
    };
    match kind {
        DeviceKind::Desktop => {
            if profile.is_some() {
                return Err("invalid_profile");
            }
        }
        DeviceKind::Android => {
            let p = profile
                .and_then(computer_mobile_core::profile)
                .ok_or("invalid_profile")?;
            spec.kind = kind;
            spec.profile = Some(p.name.to_string());
            spec.width = p.width;
            spec.height = p.height;
        }
        DeviceKind::Ios => return Err("invalid_kind"),
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip_within_quantisation() {
        let f = TouchFrame::new(
            77,
            vec![
                Pointer::new(0, 0.25, 0.75, Phase::Down),
                Pointer {
                    id: 4,
                    x: 1.0,
                    y: 0.0,
                    pressure: 0.5,
                    phase: Phase::Move,
                },
            ],
        );
        let b = encode_touch(&f);
        assert_eq!(b.len(), frame_len(2));
        let g = decode_touch(&b).unwrap();
        assert_eq!(g.seq, 77);
        for (a, c) in f.pointers.iter().zip(&g.pointers) {
            assert_eq!((a.id, a.phase), (c.id, c.phase));
            assert!(
                (a.x - c.x).abs() < 1e-4
                    && (a.y - c.y).abs() < 1e-4
                    && (a.pressure - c.pressure).abs() < 1e-4
            );
        }
        g.validate().unwrap();
    }

    #[test]
    fn malformed_frames_are_refused() {
        let ok = encode_touch(&TouchFrame::new(
            1,
            vec![Pointer::new(0, 0.5, 0.5, Phase::Down)],
        ));
        assert!(decode_touch(&ok).is_ok());
        let mut bad = ok.clone();
        bad[0] = b'X';
        assert!(decode_touch(&bad).is_err());
        let mut bad = ok.clone();
        bad[1] = 2;
        assert!(decode_touch(&bad).is_err());
        let mut bad = ok.clone();
        bad[6] = 0;
        assert!(decode_touch(&bad).is_err());
        let mut bad = ok.clone();
        bad[6] = 6;
        assert!(decode_touch(&bad).is_err());
        let mut bad = ok.clone();
        bad[8] = 9;
        assert!(decode_touch(&bad).is_err());
        let mut long = ok.clone();
        long.push(0);
        assert!(decode_touch(&long).is_err());
        assert!(decode_touch(&ok[..ok.len() - 1]).is_err());
        assert!(decode_touch(&[]).is_err());
        // Six pointers cannot be expressed even with a matching length.
        let mut six = vec![b'T', 1, 0, 0, 0, 1, 6];
        six.extend(std::iter::repeat_n(0u8, 48));
        assert!(decode_touch(&six).is_err());
    }

    #[test]
    fn the_dump_slot_is_exclusive_per_computer() {
        let a = DumpSlot::take("c-test-1").unwrap();
        assert!(DumpSlot::take("c-test-1").is_none());
        assert!(DumpSlot::take("c-test-2").is_some());
        drop(a);
        assert!(DumpSlot::take("c-test-1").is_some());
    }
}
