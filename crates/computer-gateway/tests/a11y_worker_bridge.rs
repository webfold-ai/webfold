#![cfg(feature = "a11y")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Real gateway -> private D-Bus/AT-SPI registry, using the production backend wrapper.
mod support;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::time::Duration;
use support::{Fixture, ORIGIN, TENANT};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{client::IntoClientRequest, Message},
};

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn connect(
    f: &Fixture,
    id: &str,
    token: &str,
    tenant: &str,
) -> Result<Socket, tokio_tungstenite::tungstenite::Error> {
    let mut req = format!("ws://{}/v1/computers/{id}/a11y", f.addr)
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("x-ptyktos-tenant", tenant.parse().unwrap());
    req.headers_mut().insert("origin", ORIGIN.parse().unwrap());
    req.headers_mut()
        .insert("authorization", format!("Bearer {token}").parse().unwrap());
    connect_async(req).await.map(|(socket, _)| socket)
}

async fn call(socket: &mut Socket, message: Value) -> Value {
    socket
        .send(Message::Text(message.to_string()))
        .await
        .unwrap();
    let reply = tokio::time::timeout(Duration::from_secs(15), socket.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    serde_json::from_str(reply.to_text().unwrap()).unwrap()
}

async fn create(f: &Fixture) -> String {
    let (status, value) = f
        .create(json!({"a11y": true, "width": 640, "height": 480}))
        .await;
    assert_eq!(status, 201, "{value}");
    let id = value["id"].as_str().unwrap().to_string();
    assert!(f.computer(&id).a11y_address().is_some());
    id
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn private_bus_round_trip_and_view_token_cannot_act() {
    let f = Fixture::start().await;
    let id = create(&f).await;
    let token = f.mint(&id, "view", 60).await;
    let mut socket = connect(&f, &id, &token, TENANT).await.unwrap();
    let tree = call(
        &mut socket,
        json!({"jsonrpc":"2.0","id":1,"method":"tools/call",
        "params":{"name":"get_ui_tree","arguments":{"max_depth":2}}}),
    )
    .await;
    assert_eq!(tree["result"]["isError"], false, "{tree}");
    let action = call(
        &mut socket,
        json!({"jsonrpc":"2.0","id":2,"method":"tools/call",
        "params":{"name":"act_on_desktop","arguments":{
            "session_id":"untrusted","revision":0,"handle":"untrusted","kind":"click"}}}),
    )
    .await;
    assert_eq!(action["result"]["isError"], true, "{action}");
    assert!(action.to_string().contains("read-only"), "{action}");
    socket.close(None).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn wrong_computer_wrong_tenant_and_revocation_are_refused() {
    let f = Fixture::start_with(|cfg| cfg.reauth_interval_ms = 50).await;
    let first = create(&f).await;
    let second = create(&f).await;
    let token = f.mint(&first, "view", 60).await;
    assert!(connect(&f, &second, &token, TENANT).await.is_err());
    assert!(connect(&f, &first, &token, "other").await.is_err());
    let mut socket = connect(&f, &first, &token, TENANT).await.unwrap();
    let pong = call(&mut socket, json!({"jsonrpc":"2.0","id":1,"method":"ping"})).await;
    assert_eq!(pong["result"], json!({}));
    let operator = f.mint(&first, "operator", 60).await;
    let token_id = token.split('.').nth(1).unwrap();
    let revoked = support::http(
        f.addr,
        "DELETE",
        &format!("/v1/computers/{first}/tokens/{token_id}"),
        &[
            ("x-ptyktos-tenant", TENANT),
            ("authorization", &format!("Bearer {operator}")),
        ],
        None,
    )
    .await;
    assert_eq!(
        revoked.status,
        200,
        "{}",
        String::from_utf8_lossy(&revoked.body)
    );
    let message = tokio::time::timeout(Duration::from_secs(2), socket.next())
        .await
        .unwrap();
    assert!(matches!(
        message,
        None | Some(Ok(Message::Close(_))) | Some(Err(_))
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires integrations/workers npm ci and worker-build --release"]
async fn actual_workers_wasm_reaches_private_bus_through_service_binding() {
    let f = Fixture::start().await;
    let id = create(&f).await;
    let token = f.mint(&id, "view", 60).await;
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../integrations/workers/bridge-smoke.mjs");
    let mut command = tokio::process::Command::new("node");
    command
        .arg(script)
        .env("WEBFOLD_GATEWAY_ADDR", f.addr.to_string())
        .env("WEBFOLD_COMPUTER_ID", id)
        .env("WEBFOLD_VIEW_TOKEN", token)
        .kill_on_drop(true);
    let output = tokio::time::timeout(Duration::from_secs(30), command.output())
        .await
        .unwrap()
        .unwrap();
    assert!(
        output.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    println!("{}", String::from_utf8_lossy(&output.stdout));
}
