#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The MCP tool layer pointed at one Computer: computer id plus a scope token decide what an agent
//! may do, and every act is still fenced by the takeover arbiter.

mod common;
use common::*;
use computer_session::a11y::{authorize, AccessError};
use computer_session::{Computer, Scope};
use mcp_server::tools::{BusBinding, Toolbox};
use serde_json::{json, Value};
use std::time::Duration;

async fn toolbox(c: &Computer, token: &str, agent: bool) -> Toolbox {
    let access = authorize(c, token, agent.then(|| c.agent_handle().unwrap())).unwrap();
    Toolbox::for_bus(BusBinding {
        label: access.computer_id().to_string(),
        address: access.address().to_string(),
        method_timeout: METHOD_TIMEOUT,
        gate: access.gate(),
        actuator: None,
    })
    .await
    .unwrap()
}

/// Calls a tool; returns `(is_error, parsed result text)`.
async fn call(tb: &Toolbox, name: &str, args: Value) -> (bool, Value) {
    let out = tb
        .call(json!({ "name": name, "arguments": args }))
        .await
        .unwrap();
    let text = out["content"][0]["text"].as_str().unwrap();
    (
        out["isError"].as_bool().unwrap(),
        serde_json::from_str(text).unwrap(),
    )
}

fn token(c: &Computer, scope: Scope) -> String {
    c.mint_token(scope, Duration::from_secs(600)).unwrap().token
}

async fn observe(tb: &Toolbox, app: &str) -> Value {
    let end = std::time::Instant::now() + Duration::from_secs(20);
    loop {
        let (err, v) = call(tb, "observe_desktop", json!({ "allowlist": [app] })).await;
        assert!(!err, "{v}");
        if v["text"].as_str().unwrap().contains("Volume") {
            return v;
        }
        assert!(
            std::time::Instant::now() < end,
            "the application never appeared: {v}"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

async fn act_press(tb: &Toolbox, obs: &Value) -> (bool, Value) {
    let (session_id, revision, handle) = press_me(obs);
    call(
        tb,
        "act_on_desktop",
        json!({ "session_id": session_id, "revision": revision, "handle": handle, "kind": "perform" }),
    )
    .await
}

fn press_me(obs: &Value) -> (String, u64, String) {
    let handle = obs["actions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["kind"] == "perform" && a["label"] == "Press Me")
        .unwrap()["handle"]
        .as_str()
        .unwrap()
        .to_string();
    (
        obs["session_id"].as_str().unwrap().to_string(),
        obs["revision"].as_u64().unwrap(),
        handle,
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_operator_token_with_the_agent_handle_observes_and_acts_through_mcp() {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let app = stack.start_app(&c, "mcpapp", 0);
    let tb = toolbox(&c, &token(&c, Scope::Operator), true).await;

    let (err, tree) = call(&tb, "get_ui_tree", json!({ "max_depth": 2 })).await;
    assert!(!err);
    assert!(tree.to_string().contains("mcpapp"), "{tree}");

    let obs = observe(&tb, "mcpapp").await;
    let (session_id, revision, handle) = press_me(&obs);
    let (err, resp) = call(
        &tb,
        "act_on_desktop",
        json!({ "session_id": session_id, "revision": revision, "handle": handle, "kind": "perform" }),
    )
    .await;
    assert!(!err, "{resp}");
    assert!(
        app.wait_state(Duration::from_secs(5), |v| v["clicks"] == 1),
        "{:?}",
        app.state()
    );
    assert!(resp["observation"]["text"]
        .as_str()
        .unwrap()
        .contains("clicks: 1"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn view_and_control_tokens_and_an_operator_without_the_agent_can_only_read() {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let app = stack.start_app(&c, "readonly", 0);
    for (scope, agent) in [
        (Scope::View, true),
        (Scope::Control, true),
        (Scope::Operator, false),
    ] {
        let tb = toolbox(&c, &token(&c, scope), agent).await;
        let obs = observe(&tb, "readonly").await;
        let (session_id, revision, handle) = press_me(&obs);
        let (err, v) = call(
            &tb,
            "act_on_desktop",
            json!({ "session_id": session_id, "revision": revision, "handle": handle, "kind": "perform" }),
        )
        .await;
        assert!(err, "{scope:?}: {v}");
        assert_eq!(v["error_code"], "safety_gate");
        assert!(v["message"].as_str().unwrap().contains("read-only"), "{v}");
        let (err, v) = call(
            &tb,
            "act_burst",
            json!({ "session_id": session_id, "revision": revision, "steps": [{"handle": handle, "kind": "perform"}] }),
        )
        .await;
        assert!(err, "{v}");
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        app.state()["clicks"],
        0,
        "a read-only session changed the application"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_token_that_is_not_for_this_computer_or_not_valid_gets_nothing() {
    require_stack!();
    let stack = Stack::new();
    let a = stack.computer("acme");
    let b = stack.computer("globex");
    let good = token(&a, Scope::Operator);
    // Another Computer's token, a made-up one, and one that was revoked.
    for t in [token(&b, Scope::Operator), "not-a-token".to_string()] {
        assert!(
            matches!(authorize(&a, &t, None), Err(AccessError::Token(_))),
            "{t}"
        );
    }
    assert!(authorize(&a, &good, None).is_ok());
    let id = a.authenticate(&good, &[Scope::Operator]).unwrap().id;
    a.revoke_token(&id);
    assert!(matches!(
        authorize(&a, &good, None),
        Err(AccessError::Token(_))
    ));
    // A Computer without the option has no bus to give.
    let plain = stack
        .mgr
        .create(&tenant("acme"), &stack.spec(false), None)
        .unwrap();
    let t = token(&plain, Scope::View);
    assert!(matches!(
        authorize(&plain, &t, None),
        Err(AccessError::NoBus)
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_takeover_fences_mcp_acts_and_pending_resync_holds_until_the_agent_looks_again() {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let app = stack.start_app(&c, "mcpfence", 0);
    let agent = c.agent_handle().unwrap();
    let access = authorize(&c, &token(&c, Scope::Operator), Some(agent.clone())).unwrap();
    let tb = Toolbox::for_bus(BusBinding {
        label: access.computer_id().to_string(),
        address: access.address().to_string(),
        method_timeout: METHOD_TIMEOUT,
        gate: access.gate(),
        actuator: None,
    })
    .await
    .unwrap();
    let act = act_press;
    let obs = observe(&tb, "mcpfence").await;
    let ctl = c
        .authenticate(&token(&c, Scope::Control), &[Scope::Control])
        .unwrap();
    c.takeover(&ctl, "human").unwrap();
    let (err, v) = act(&tb, &obs).await;
    assert!(err && v["error_code"] == "safety_gate", "{v}");
    assert!(
        v["message"].as_str().unwrap().contains("human_holds"),
        "{v}"
    );

    c.handback(&ctl).unwrap();
    let obs = observe(&tb, "mcpfence").await;
    let (err, v) = act(&tb, &obs).await;
    assert!(
        err && v["message"].as_str().unwrap().contains("pending_resync"),
        "{v}"
    );

    agent.resume().unwrap();
    // The refusal discarded the observation: the old one is refused even though the arbiter would allow.
    let (err, v) = act(&tb, &obs).await;
    assert!(err && v["error_code"] == "revision_mismatch", "{v}");
    let obs = observe(&tb, "mcpfence").await;
    let (err, v) = act(&tb, &obs).await;
    assert!(!err, "{v}");
    assert!(app.wait_state(Duration::from_secs(5), |v| v["clicks"] == 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_stdio_binary_serves_one_computer_read_only() {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let app = stack.start_app(&c, "stdioapp", 0);
    // The test executable is <target>/debug/deps/mcp-*; the binary is <target>/debug/atspi-kbm-mcp.
    let exe = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("atspi-kbm-mcp");
    if !exe.is_file() {
        eprintln!(
            "SKIPPED: {} is not built (cargo build -p mcp-server)",
            exe.display()
        );
        return;
    }
    use std::io::{BufRead, BufReader, Write};
    let mut child = std::process::Command::new(exe)
        .env("ATSPI_COMPUTER_A11Y_ADDRESS", c.a11y_address().unwrap())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut rpc = |id: u32, method: &str, params: Value| -> Value {
        writeln!(
            stdin,
            "{}",
            json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
        )
        .unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap()
    };
    let _ = rpc(
        1,
        "initialize",
        json!({"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"t","version":"0"}}),
    );
    let end = std::time::Instant::now() + Duration::from_secs(20);
    let obs = loop {
        let r = rpc(
            2,
            "tools/call",
            json!({"name":"observe_desktop","arguments":{"allowlist":["stdioapp"]}}),
        );
        let v: Value =
            serde_json::from_str(r["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        if v["text"].as_str().is_some_and(|t| t.contains("Volume")) {
            break v;
        }
        assert!(std::time::Instant::now() < end);
        std::thread::sleep(Duration::from_millis(100));
    };
    let (session_id, revision, handle) = press_me(&obs);
    let r = rpc(
        3,
        "tools/call",
        json!({"name":"act_on_desktop","arguments":{"session_id":session_id,"revision":revision,"handle":handle,"kind":"perform"}}),
    );
    assert_eq!(r["result"]["isError"], true, "{r}");
    assert!(
        r["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("read-only"),
        "{r}"
    );
    assert_eq!(app.state()["clicks"], 0);
    child.kill().unwrap();
    child.wait().unwrap();
}
