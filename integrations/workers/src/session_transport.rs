//! WebSocket-owned execution, not isolate-global sessions or a durable recording store.
use crate::session::{Command, Session};
use futures_util::{
    future::{select, Either},
    pin_mut, StreamExt,
};
use serde_json::{json, Value};
use std::time::Duration;
use worker::*;

pub fn upgrade(env: Env) -> Result<Response> {
    let pair = WebSocketPair::new()?;
    pair.server.accept()?;
    wasm_bindgen_futures::spawn_local(async move {
        if run(&pair.server, env).await.is_err() {
            let _ = pair.server.close(Some(1011), Some("session failed"));
        }
    });
    Response::from_websocket(pair.client)
}

fn clock(previous: u64) -> u64 {
    // Date advances with Workers I/O. Clamp backward wall-clock corrections.
    previous.max(js_sys::Date::now() as u64)
}

struct Output {
    remaining: usize,
    session_id: String,
}

fn emit(socket: &WebSocket, output: &mut Output, value: &Value) -> Result<()> {
    let mut value = value.clone();
    value["session"] = json!(output.session_id);
    let text = serde_json::to_string(&value)?;
    output.remaining = output
        .remaining
        .checked_sub(text.len())
        .ok_or_else(|| Error::RustError("session output exceeds 4 MiB".into()))?;
    socket.send_with_str(text)
}

async fn run(socket: &WebSocket, env: Env) -> Result<()> {
    let mut output_budget = Output {
        remaining: 4 * 1024 * 1024,
        session_id: uuid::Uuid::new_v4().to_string(),
    };
    let mut session = Session::new();
    let mut events = socket.events()?;
    let started = clock(0);
    let expires = started.saturating_add(60_000);
    let mut now = started;
    let mut last_input = started;
    let mut messages = 0;
    emit(
        socket,
        &mut output_budget,
        &json!({"event":"session.open", "protocol":"webfold.session.v1",
        "max_lifetime_ms":60000, "idle_timeout_ms":15000, "timer_limit":32}),
    )?;
    while session.is_open() {
        now = clock(now);
        if !webfold::acquisition::session::session_alive(
            session.is_open(),
            now,
            expires,
            last_input.saturating_add(15_000),
        ) {
            session.close();
            emit(
                socket,
                &mut output_budget,
                &json!({"event":"session.closed", "reason":"deadline"}),
            )?;
            break;
        }
        for recording in session.fire(now).map_err(Error::RustError)? {
            emit(socket, &mut output_budget, &recording)?;
        }
        let deadline = session
            .next_due()
            .unwrap_or(expires)
            .min(expires)
            .min(last_input.saturating_add(15_000));
        let delay = Delay::from(Duration::from_millis(deadline.saturating_sub(now).max(1)));
        let incoming = events.next();
        pin_mut!(delay, incoming);
        let event = match select(incoming, delay).await {
            Either::Right(_) => continue,
            Either::Left((Some(Ok(WebsocketEvent::Message(message))), _)) => message,
            _ => break,
        };
        now = clock(now);
        if !webfold::acquisition::session::session_alive(
            session.is_open(),
            now,
            expires,
            last_input.saturating_add(15_000),
        ) {
            break;
        }
        last_input = now;
        messages += 1;
        if messages > 1024 {
            break;
        }
        let Some(text) = event.text() else {
            break;
        };
        if text.len() > 128 * 1024 {
            break;
        }
        let value: Value = match serde_json::from_str(&text) {
            Ok(value) => value,
            Err(_) => break,
        };
        let id = value.get("id").cloned().unwrap_or(Value::Null);
        // Durability: caller-named snapshots in an operator-provisioned KV namespace.
        // Unconfigured binding is a named refusal, never silent data loss.
        if value.get("command").is_none() {
            let op = value.get("op").and_then(|v| v.as_str()).unwrap_or("");
            match op {
                "checkpoint" => {
                    let key = value.get("key").and_then(|v| v.as_str()).unwrap_or("");
                    let epoch = value.get("epoch").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                    if key.is_empty() || key.len() > 256 {
                        emit(
                            socket,
                            &mut output_budget,
                            &json!({"id":id,"error":"checkpoint key required (<=256 chars)"}),
                        )?;
                        continue;
                    }
                    let store = match env.kv("STORE") {
                        Ok(store) => store,
                        Err(_) => {
                            emit(
                                socket,
                                &mut output_budget,
                                &json!({"id":id,"error":"STORE KV binding is not configured"}),
                            )?;
                            continue;
                        }
                    };
                    match session.checkpoint(epoch) {
                        Ok(snapshot) => {
                            let stored = snapshot.clone();
                            let put = store.put(
                                key,
                                serde_json::to_string(&stored)
                                    .map_err(|e| Error::RustError(e.to_string()))?,
                            )?;
                            match put.execute().await {
                                Ok(()) => emit(
                                    socket,
                                    &mut output_budget,
                                    &json!({"id":id,"result":{"checkpoint":key,"epoch":snapshot["epoch"]}}),
                                )?,
                                Err(e) => emit(
                                    socket,
                                    &mut output_budget,
                                    &json!({"id":id,"error":format!("kv put: {e}")}),
                                )?,
                            }
                        }
                        Err(e) => emit(socket, &mut output_budget, &json!({"id":id,"error":e}))?,
                    }
                    continue;
                }
                "restore" => {
                    let key = value.get("key").and_then(|v| v.as_str()).unwrap_or("");
                    let store = match env.kv("STORE") {
                        Ok(store) => store,
                        Err(_) => {
                            emit(
                                socket,
                                &mut output_budget,
                                &json!({"id":id,"error":"STORE KV binding is not configured"}),
                            )?;
                            continue;
                        }
                    };
                    match store.get(key).text().await {
                        Ok(Some(text)) => match serde_json::from_str::<Value>(&text) {
                            Ok(checkpoint) => {
                                now = clock(now);
                                match session.restore(&checkpoint, now) {
                                    Ok(outcome) => {
                                        emit(
                                            socket,
                                            &mut output_budget,
                                            &json!({"id":id,"result":outcome.result}),
                                        )?;
                                        if let Some(recording) = outcome.recording {
                                            emit(socket, &mut output_budget, &recording)?;
                                        }
                                    }
                                    Err(e) => emit(
                                        socket,
                                        &mut output_budget,
                                        &json!({"id":id,"error":e}),
                                    )?,
                                }
                            }
                            Err(_) => emit(
                                socket,
                                &mut output_budget,
                                &json!({"id":id,"error":"checkpoint is corrupt"}),
                            )?,
                        },
                        Ok(None) => emit(
                            socket,
                            &mut output_budget,
                            &json!({"id":id,"error":"no such checkpoint"}),
                        )?,
                        Err(e) => emit(
                            socket,
                            &mut output_budget,
                            &json!({"id":id,"error":format!("kv get: {e}")}),
                        )?,
                    }
                    continue;
                }
                _ => {}
            }
        }
        let command: Command =
            match serde_json::from_value(value.get("command").cloned().unwrap_or(Value::Null)) {
                Ok(command) => command,
                Err(_) => {
                    emit(
                        socket,
                        &mut output_budget,
                        &json!({"id":id,"error":"invalid session command"}),
                    )?;
                    continue;
                }
            };
        match session.command(command, now) {
            Ok(outcome) => {
                emit(
                    socket,
                    &mut output_budget,
                    &json!({"id":id,"result":outcome.result}),
                )?;
                if let Some(recording) = outcome.recording {
                    emit(socket, &mut output_budget, &recording)?;
                }
            }
            Err(error) => emit(socket, &mut output_budget, &json!({"id":id,"error":error}))?,
        }
    }
    session.close();
    // Dropping the select future cancels worker::Delay via its SDK Drop implementation.
    // Dropping the event stream unregisters listeners; no callback owns the document separately.
    socket.close(Some(1000), Some("session ended"))
}
