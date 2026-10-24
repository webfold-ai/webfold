//! The live stream: RFB carried in binary WebSocket frames, which is what noVNC speaks.
//!
//! The bridge owns three promises:
//!
//! * **Scope is enforced here, on the server.** A `view` token's input never reaches the desktop:
//!   every key and pointer event goes through [`GatedSink`], which asks the Computer, and the
//!   Computer drops and audits it for any token that is not a `control` token currently holding the
//!   takeover.
//! * **A stream does not outlive its authority.** Once per `reauth_interval_ms` the bridge
//!   re-checks the token (expiry, revocation) and that the Computer is still open; a failed check
//!   closes the socket (code 1008) within that interval.
//! * **Everything is bounded:** frame and message sizes, the number of streams, input events per
//!   second, silence from the client, and every write to a slow client.

use crate::app::{err, fetch, prelude, unauthorized, AppState, Peer, StreamQuery};
use crate::config::Bucket;
use crate::limits::{Denied, TokenBucket};
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Extension, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use computer_rfb::trace::{mark, Hop};
use computer_rfb::{serve, InputSink, RfbConfig, SinkError};
use computer_session::{Computer, InputError, Scope, Verified};
use futures_util::{SinkExt, StreamExt};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{duplex, AsyncReadExt, AsyncWriteExt};

/// WebSocket close code: policy violation (token revoked or expired).
const CLOSE_POLICY: u16 = 1008;
/// WebSocket close code: unsupported data (text frame on a binary protocol).
const CLOSE_UNSUPPORTED: u16 = 1003;
/// WebSocket close code: going away (idle).
const CLOSE_AWAY: u16 = 1001;

/// The entry point for `GET /v1/computers/{id}/stream`.
pub async fn handler(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<StreamQuery>,
    ws: WebSocketUpgrade,
) -> Response {
    let ctx = match prelude(&state, peer, &headers, true) {
        Ok(c) => c,
        Err(r) => return r,
    };
    // Origin: browsers always send it on a WebSocket handshake, and a page on another site can
    // open a WebSocket to us with the viewer's cookies; the token is what really authorises, but
    // the allow-list stops casual cross-site use of a leaked URL from a browser.
    match headers.get(header::ORIGIN).map(|v| v.to_str()) {
        Some(Ok(o)) if state.cfg.allowed_origins.iter().any(|a| a == o) => {}
        None if state.cfg.allow_missing_origin => {}
        _ => {
            state
                .metrics
                .streams_rejected_origin
                .fetch_add(1, Ordering::Relaxed);
            return err(StatusCode::FORBIDDEN, "origin_not_allowed");
        }
    }
    let computer = match fetch(&state, &ctx, &id) {
        Ok(c) => c,
        Err(r) => return r,
    };
    let verified = match computer.authenticate(&q.token, &[Scope::View, Scope::Control]) {
        Ok(v) => v,
        Err(_) => {
            state
                .metrics
                .streams_rejected_auth
                .fetch_add(1, Ordering::Relaxed);
            return unauthorized(&state);
        }
    };
    let guard = match state.streams.acquire(&ctx.tenant, computer.id()) {
        Ok(g) => g,
        Err(d) => {
            state
                .metrics
                .streams_rejected_limit
                .fetch_add(1, Ordering::Relaxed);
            let code = match d {
                Denied::Total => "stream_limit_total",
                Denied::Tenant => "stream_limit_tenant",
                Denied::Computer => "stream_limit_computer",
            };
            return err(StatusCode::TOO_MANY_REQUESTS, code);
        }
    };
    state.metrics.streams_opened.fetch_add(1, Ordering::Relaxed);
    // Subscribed after authentication and marked changed: the stream re-validates at once, so a
    // revocation that landed in between cannot be missed.
    let revoked = state.revocations.subscribe(computer.id().as_str());
    let st = state.clone();
    // `binary` is the pixel stream (RFB); `touch.v1` is the multi-touch channel of a mobile
    // Computer (see `crate::mobile`). Both are admitted by everything above.
    ws.protocols(["binary", "touch.v1"])
        .max_frame_size(state.cfg.max_ws_frame_bytes)
        .max_message_size(state.cfg.max_ws_message_bytes)
        .on_upgrade(move |socket| async move {
            if socket
                .protocol()
                .is_some_and(|p| p.as_bytes() == b"touch.v1")
            {
                crate::mobile::touch_bridge(socket, st, computer, verified, revoked).await;
            } else {
                bridge(socket, st, computer, verified, revoked).await;
            }
            drop(guard);
        })
}

/// Input from one stream, gated by the Computer.
pub struct GatedSink {
    computer: Computer,
    token: Verified,
    bucket: TokenBucket,
    state: Arc<AppState>,
}

impl GatedSink {
    /// A sink for `token` on `computer`, limited to `rate` events per second.
    pub fn new(computer: Computer, token: Verified, rate: Bucket, state: Arc<AppState>) -> Self {
        Self {
            computer,
            token,
            bucket: TokenBucket::new(rate, Instant::now()),
            state,
        }
    }

    fn gate(
        &mut self,
        f: impl FnOnce(&mut dyn InputSink) -> Result<(), SinkError>,
    ) -> Result<(), SinkError> {
        if !self.bucket.allow(Instant::now()) {
            self.state
                .metrics
                .input_rate_dropped
                .fetch_add(1, Ordering::Relaxed);
            return Err(SinkError::Refused);
        }
        match self.computer.human_input(&self.token, f) {
            Ok(()) => Ok(()),
            Err(InputError::Sink(e)) => Err(e),
            Err(InputError::Token(_) | InputError::Closed) => {
                Err(SinkError::Fatal("authority ended".into()))
            }
            Err(InputError::ViewOnly | InputError::Refused(_)) => Err(SinkError::Refused),
        }
    }
}

impl InputSink for GatedSink {
    fn key(&mut self, down: bool, keysym: u32) -> Result<(), SinkError> {
        self.gate(|s| s.key(down, keysym))
    }

    fn pointer(&mut self, buttons: u8, x: u16, y: u16) -> Result<(), SinkError> {
        self.gate(|s| s.pointer(buttons, x, y))
    }

    fn release_all(&mut self) {
        // Held keys belong to the Computer's single injector, which releases them when control
        // changes hands or the Computer closes; a viewer disconnecting must not release the
        // keys of a holder who is still typing through another connection.
    }
}

fn close(code: u16, reason: &'static str) -> Message {
    Message::Close(Some(CloseFrame {
        code,
        reason: reason.into(),
    }))
}

/// Why the inbound pump stopped.
enum Inbound {
    /// The peer closed or the socket failed.
    Ended,
    /// The peer sent a text frame (this is a binary protocol).
    TextFrame,
    /// Writing to the RFB side stalled.
    Stalled,
}

async fn bridge(
    socket: WebSocket,
    state: Arc<AppState>,
    computer: Computer,
    token: Verified,
    mut revoked: tokio::sync::watch::Receiver<u64>,
) {
    let cfg = &state.cfg;
    let write_timeout = Duration::from_secs(10);
    let c2 = computer.clone();
    let frames = match tokio::task::spawn_blocking(move || c2.frame_source()).await {
        Ok(Ok(f)) => f,
        _ => return,
    };
    let (rfb_end, bridge_end) = duplex(256 * 1024);
    let sink = GatedSink::new(
        computer.clone(),
        token.clone(),
        cfg.rate_input,
        state.clone(),
    );
    let rfb_cfg = RfbConfig {
        name: "Computer".into(),
        // Liveness is judged by this bridge from WebSocket traffic (pongs count). A viewer of a
        // static desktop sends no RFB bytes at all, and must not be dropped for that.
        idle_timeout: Duration::from_secs(24 * 3600),
        max_fps: cfg.max_fps,
        max_cut_text: 64 * 1024,
        ..RfbConfig::default()
    };
    let mut rfb = tokio::spawn(serve(rfb_end, frames, sink, rfb_cfg));
    let (mut ws_tx, mut ws_rx) = socket.split();
    let (mut from_rfb, mut to_rfb) = tokio::io::split(bridge_end);

    // Inbound (WebSocket -> RFB) runs in its own task. If it shared a loop with the outbound
    // direction, a client flooding input while the RFB side was busy writing a large update could
    // leave each side waiting for the other to read.
    let epoch = Instant::now();
    let last_rx_ms = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let (ev_tx, mut ev_rx) = tokio::sync::mpsc::channel::<Inbound>(1);
    let inbound = {
        let last_rx_ms = last_rx_ms.clone();
        tokio::spawn(async move {
            let touch = || {
                last_rx_ms.store(
                    u64::try_from(epoch.elapsed().as_millis()).unwrap_or(u64::MAX),
                    Ordering::Relaxed,
                );
            };
            let why = loop {
                match ws_rx.next().await {
                    None | Some(Err(_) | Ok(Message::Close(_))) => break Inbound::Ended,
                    Some(Ok(Message::Binary(data))) => {
                        mark(Hop::WsIn);
                        touch();
                        if !matches!(
                            tokio::time::timeout(write_timeout, to_rfb.write_all(&data)).await,
                            Ok(Ok(()))
                        ) {
                            break Inbound::Stalled;
                        }
                    }
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => touch(),
                    Some(Ok(Message::Text(_))) => break Inbound::TextFrame,
                }
            };
            let _ = ev_tx.send(why).await;
        })
    };

    let mut buf = vec![0u8; 128 * 1024];
    let mut tick = tokio::time::interval(Duration::from_millis(cfg.reauth_interval_ms));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let idle = Duration::from_millis(cfg.stream_idle_timeout_ms);
    let ping_every = Duration::from_millis(cfg.ping_interval_ms);
    let mut last_ping = Instant::now();
    let max_chunk = cfg.max_ws_frame_bytes;
    let mut watching = true;

    loop {
        tokio::select! {
            ev = ev_rx.recv() => {
                if let Some(Inbound::TextFrame) = ev {
                    state.metrics.ws_protocol_violations.fetch_add(1, Ordering::Relaxed);
                    let _ = tokio::time::timeout(write_timeout, ws_tx.send(close(CLOSE_UNSUPPORTED, "binary frames only"))).await;
                }
                break;
            }
            n = from_rfb.read(&mut buf) => {
                match n {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        for chunk in buf[..n].chunks(max_chunk) {
                            let send = ws_tx.send(Message::Binary(chunk.to_vec().into()));
                            if !matches!(tokio::time::timeout(write_timeout, send).await, Ok(Ok(()))) {
                                inbound.abort();
                                rfb.abort();
                                return;
                            }
                            mark(Hop::WsOut);
                        }
                    }
                }
            }
            woken = revoked.changed(), if watching => {
                if woken.is_err() {
                    // The notifier is gone; the timer below remains the backstop.
                    watching = false;
                    continue;
                }
                if computer.revalidate(&token).is_err() {
                    state.metrics.streams_closed_revoked.fetch_add(1, Ordering::Relaxed);
                    state.metrics.streams_closed_pushed.fetch_add(1, Ordering::Relaxed);
                    let _ = tokio::time::timeout(write_timeout, ws_tx.send(close(CLOSE_POLICY, "authorisation ended"))).await;
                    break;
                }
            }
            _ = tick.tick() => {
                if computer.revalidate(&token).is_err() {
                    state.metrics.streams_closed_revoked.fetch_add(1, Ordering::Relaxed);
                    let _ = tokio::time::timeout(write_timeout, ws_tx.send(close(CLOSE_POLICY, "authorisation ended"))).await;
                    break;
                }
                let quiet_ms = u64::try_from(epoch.elapsed().as_millis())
                    .unwrap_or(u64::MAX)
                    .saturating_sub(last_rx_ms.load(Ordering::Relaxed));
                if Duration::from_millis(quiet_ms) > idle {
                    state.metrics.streams_closed_idle.fetch_add(1, Ordering::Relaxed);
                    let _ = tokio::time::timeout(write_timeout, ws_tx.send(close(CLOSE_AWAY, "idle"))).await;
                    break;
                }
                if last_ping.elapsed() >= ping_every {
                    last_ping = Instant::now();
                    let _ = tokio::time::timeout(write_timeout, ws_tx.send(Message::Ping(Vec::new().into()))).await;
                }
            }
            _ = &mut rfb => break,
        }
    }
    inbound.abort();
    rfb.abort();
    let _ = tokio::time::timeout(Duration::from_secs(1), ws_tx.close()).await;
}
