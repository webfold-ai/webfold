//! JSON-RPC over WebSocket to one Computer's existing private AT-SPI bus.
//! No bus address is accepted from a request and no desktop-global fallback exists.
use crate::app::{bearer, err, fetch, prelude, unauthorized, AppState, Peer};
use crate::limits::TokenBucket;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Extension, Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use computer_session::a11y::{authorize, A11yAccess};
use computer_session::Computer;
use futures_util::SinkExt;
use mcp_server::{
    protocol::Server,
    tools::{BusBinding, Toolbox},
};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Serve the authorized Computer's AT-SPI tools; the operator scope alone can act.
pub async fn handler(
    State(state): State<Arc<AppState>>,
    Extension(peer): Extension<Peer>,
    Path(id): Path<String>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let ctx = match prelude(&state, peer, &headers, true) {
        Ok(ctx) => ctx,
        Err(response) => return response,
    };
    match headers.get(header::ORIGIN).map(|v| v.to_str()) {
        Some(Ok(origin))
            if state
                .cfg
                .allowed_origins
                .iter()
                .any(|value| value == origin) => {}
        None if state.cfg.allow_missing_origin => {}
        _ => return err(StatusCode::FORBIDDEN, "origin_not_allowed"),
    }
    let computer = match fetch(&state, &ctx, &id) {
        Ok(computer) => computer,
        Err(response) => return response,
    };
    let Some(token) = bearer(&headers) else {
        return unauthorized(&state);
    };
    let access = match access(&computer, token) {
        Ok(access) => access,
        Err(_) => return unauthorized(&state),
    };
    let guard = match state.streams.acquire_limited(
        &ctx.tenant,
        computer.id(),
        usize::from(computer.settings().limits.max_streams),
    ) {
        Ok(guard) => guard,
        Err(_) => return err(StatusCode::TOO_MANY_REQUESTS, "stream_limit"),
    };
    let token = token.to_owned();
    ws.max_frame_size(state.cfg.max_ws_frame_bytes)
        .max_message_size(state.cfg.max_ws_message_bytes)
        .on_upgrade(move |socket| async move {
            // AT-SPI futures are deliberately !Send. Keep the whole session on one
            // bounded connection-owned thread, while retaining the gateway's multithread
            // Tokio runtime (required by the existing takeover gate). No unsafe Send shim.
            let _ = tokio::task::spawn_blocking(move || {
                let runtime = tokio::runtime::Handle::current();
                let local = tokio::task::LocalSet::new();
                runtime.block_on(local.run_until(bridge(socket, state, computer, token, access)));
                drop(guard);
            })
            .await;
        })
}

fn access(
    computer: &Computer,
    token: &str,
) -> Result<A11yAccess, computer_session::a11y::AccessError> {
    authorize(computer, token, computer.agent_handle().ok())
}

async fn bridge(
    mut socket: WebSocket,
    state: Arc<AppState>,
    computer: Computer,
    token: String,
    binding: A11yAccess,
) {
    let toolbox = match Toolbox::for_bus(BusBinding {
        label: binding.computer_id().into(),
        address: binding.address().into(),
        method_timeout: Duration::from_secs(5),
        gate: binding.gate(),
        actuator: None,
    })
    .await
    {
        Ok(toolbox) => toolbox,
        Err(_) => {
            let _ = tokio::time::timeout(Duration::from_secs(1), socket.close()).await;
            return;
        }
    };
    let mut server = Server::new(toolbox);
    let mut reauth = tokio::time::interval(Duration::from_millis(state.cfg.reauth_interval_ms));
    let mut revoked = state.revocations.subscribe(computer.id().as_str());
    let mut bucket = TokenBucket::new(state.cfg.rate_input, Instant::now());
    let idle = Duration::from_millis(state.cfg.stream_idle_timeout_ms);
    let mut last_message = Instant::now();
    loop {
        tokio::select! {
            _ = reauth.tick() => {
                if access(&computer, &token).is_err() || last_message.elapsed() > idle { break; }
            }
            change = revoked.changed() => {
                if change.is_err() || access(&computer, &token).is_err() { break; }
            }
            message = socket.recv() => {
                let Some(Ok(message)) = message else { break; };
                match message {
                    Message::Text(text) => {
                        if access(&computer, &token).is_err() || !bucket.allow(Instant::now()) { break; }
                        last_message = Instant::now();
                        let value = match serde_json::from_str(&text) {
                            Ok(value) => value,
                            Err(_) => break,
                        };
                        if !bounded_tool_depth(&value) { break; }
                        let result = guarded_call(&mut server, value, &state, &computer,
                            &token, &mut revoked).await;
                        match result {
                            Ok(Some(value)) => {
                                let payload = match serde_json::to_string(&value) { Ok(v) => v, Err(_) => break };
                                if payload.len() > state.cfg.max_ws_message_bytes { break; }
                                if !matches!(tokio::time::timeout(Duration::from_secs(5),
                                    socket.send(Message::Text(payload.into()))).await, Ok(Ok(()))) { break; }
                            },
                            Ok(None) => {},
                            _ => break,
                        }
                    },
                    Message::Ping(data) => {
                        if !matches!(tokio::time::timeout(Duration::from_secs(5),
                            socket.send(Message::Pong(data))).await, Ok(Ok(()))) { break; }
                    },
                    Message::Pong(_) => {},
                    _ => break,
                }
            }
        }
    }
    let _ = tokio::time::timeout(Duration::from_secs(1), socket.close()).await;
}

fn bounded_tool_depth(value: &serde_json::Value) -> bool {
    let args = &value["params"]["arguments"];
    ["depth", "max_depth"]
        .iter()
        .all(|key| match args.get(key) {
            None => true,
            Some(value) => value.as_u64().is_some_and(|depth| depth <= 32),
        })
}

async fn guarded_call(
    server: &mut Server,
    value: serde_json::Value,
    state: &AppState,
    computer: &Computer,
    token: &str,
    revoked: &mut tokio::sync::watch::Receiver<u64>,
) -> Result<Option<serde_json::Value>, ()> {
    let request = tokio::time::timeout(Duration::from_secs(10), server.handle_json(value));
    tokio::pin!(request);
    let mut reauth = tokio::time::interval(Duration::from_millis(state.cfg.reauth_interval_ms));
    loop {
        tokio::select! {
            result = &mut request => return result.map_err(|_| ())?.map_err(|_| ()),
            _ = reauth.tick() => { access(computer, token).map_err(|_| ())?; },
            changed = revoked.changed() => {
                changed.map_err(|_| ())?;
                access(computer, token).map_err(|_| ())?;
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::bounded_tool_depth;
    use serde_json::json;
    #[test]
    fn transport_refuses_unbounded_or_malformed_tree_depth() {
        assert!(bounded_tool_depth(
            &json!({"params":{"arguments":{"max_depth":32}}})
        ));
        for depth in [json!(33), json!(u64::MAX), json!(-1), json!("32")] {
            assert!(!bounded_tool_depth(
                &json!({"params":{"arguments":{"depth":depth}}})
            ));
        }
    }
}
