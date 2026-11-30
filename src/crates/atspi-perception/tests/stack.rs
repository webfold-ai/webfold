#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Perception and actions against a live Computer: a real Xvfb, a private accessibility bus, and a
//! real GTK 3 application inside it.

mod common;
use atspi_perception::ActionKind;
use common::*;
use serde_json::json;
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_button_is_found_by_role_and_name_and_its_default_action_changes_the_app() {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let app = stack.start_app(&c, "buttonapp", 0);
    let mut s = session_for(&c, "buttonapp").await;
    let obs = observe_until(&mut s, Duration::from_secs(20), "Volume").await;
    assert_eq!(app.state()["clicks"], 0);

    let req = request(&obs, ActionKind::Perform, "button", "Press Me", None);
    let resp = s.act(&req, None).await.unwrap();
    assert!(
        resp.effect.mechanism.contains("do_action"),
        "{}",
        resp.effect.mechanism
    );
    // The application itself says it happened (its own state file), and so does the tree.
    assert!(
        app.wait_state(Duration::from_secs(5), |v| v["clicks"] == 1),
        "{:?}",
        app.state()
    );
    assert!(
        resp.observation.text.contains("clicks: 1"),
        "{}",
        resp.observation.text
    );
}

fn xtest_bridge(c: &computer_session::Computer) -> atspi_perception::x11::X11Bridge {
    let (conn, sn) = c.x11_addr().unwrap().connect().unwrap();
    atspi_perception::x11::X11Bridge::from_connection(conn, sn).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn text_typed_through_at_spi_and_through_xtest_agree_with_the_application() {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let app = stack.start_app(&c, "textapp", 0);
    let mut s = session_with(&c, "textapp", true).await;
    let mut bridge = xtest_bridge(&c);
    let obs = observe_until(&mut s, Duration::from_secs(20), "Volume").await;

    // 1. AT-SPI EditableText.
    let resp = s
        .act(
            &request(
                &obs,
                ActionKind::Fill,
                "text",
                "Name field",
                Some(json!({"text": "hello"})),
            ),
            None,
        )
        .await
        .unwrap();
    assert!(
        resp.effect.mechanism.contains("EditableText"),
        "{}",
        resp.effect.mechanism
    );
    assert_eq!(
        resp.effect.verification.passed,
        Some(true),
        "{:?}",
        resp.effect.verification
    );
    assert!(
        app.wait_state(Duration::from_secs(5), |v| v["entry"] == "hello"),
        "{:?}",
        app.state()
    );

    // 2. XTEST: give the entry the keyboard focus through the accessibility tree, then type.
    let obs = resp.observation;
    let resp = s
        .act(
            &request(&obs, ActionKind::Focus, "text", "Name field", None),
            Some(&mut bridge),
        )
        .await
        .unwrap();
    let mut obs = resp.observation;
    for k in ["w", "o", "r", "l", "d"] {
        let resp = s
            .act(
                &request(
                    &obs,
                    ActionKind::Key,
                    "text",
                    "Name field",
                    Some(json!({"keys": [k]})),
                ),
                Some(&mut bridge),
            )
            .await
            .unwrap();
        assert!(
            resp.effect.mechanism.starts_with("xtest:key-chord"),
            "{}",
            resp.effect.mechanism
        );
        obs = resp.observation;
    }
    assert!(
        app.wait_state(Duration::from_secs(5), |v| v["entry"] == "helloworld"),
        "the application saw {:?}",
        app.state()["entry"]
    );

    // 3. Both channels agree: the tree reports what the application holds.
    let after = s.observe().await.unwrap();
    let field = offer(&after, ActionKind::Fill, "text", "Name field");
    assert_eq!(field.value.as_deref(), Some("helloworld"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn menus_check_boxes_and_sliders_are_driven_through_their_own_interfaces() {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let app = stack.start_app(&c, "widgets", 0);
    let mut s = session_for(&c, "widgets").await;
    let obs = observe_until(&mut s, Duration::from_secs(20), "Volume").await;

    // A check box: Action "toggle"/"click".
    let resp = s
        .act(
            &request(
                &obs,
                ActionKind::Perform,
                "check box",
                "Enable feature",
                None,
            ),
            None,
        )
        .await
        .unwrap();
    assert!(
        app.wait_state(Duration::from_secs(5), |v| v["check"] == true),
        "{:?}",
        app.state()
    );

    // A slider: Value interface.
    let resp = s
        .act(
            &request(
                &resp.observation,
                ActionKind::Select,
                "slider",
                "Volume",
                Some(json!({"value": 42.0})),
            ),
            None,
        )
        .await
        .unwrap();
    assert!(
        resp.effect.mechanism.contains("Value"),
        "{}",
        resp.effect.mechanism
    );
    assert!(
        app.wait_state(Duration::from_secs(5), |v| v["slider"] == 42.0),
        "{:?}",
        app.state()
    );

    // A menu: opening it makes its items real on screen; then an item is activated.
    let resp = s
        .act(
            &request(&resp.observation, ActionKind::Perform, "menu", "File", None),
            None,
        )
        .await
        .unwrap();
    let opened = resp.observation;
    let resp = s
        .act(
            &request(&opened, ActionKind::Perform, "menu item", "Open", None),
            None,
        )
        .await
        .unwrap();
    assert!(
        app.wait_state(Duration::from_secs(5), |v| v["menu"] == "Open"),
        "{:?}",
        app.state()
    );
    drop(resp);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_keyboard_focus_is_real_and_a_key_reaches_the_focused_element() {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let app = stack.start_app(&c, "focusapp", 0);
    let mut s = session_with(&c, "focusapp", true).await;
    let mut bridge = xtest_bridge(&c);
    let obs = observe_until(&mut s, Duration::from_secs(20), "Volume").await;

    let resp = s
        .act(
            &request(&obs, ActionKind::Focus, "check box", "Enable feature", None),
            Some(&mut bridge),
        )
        .await
        .unwrap();
    // The focused element reports the `focused` state in the next observation.
    let focused = offer(
        &resp.observation,
        ActionKind::Key,
        "check box",
        "Enable feature",
    );
    assert!(
        focused.states.iter().any(|st| st == "focused"),
        "{:?}",
        focused.states
    );
    let resp = s
        .act(
            &request(
                &resp.observation,
                ActionKind::Key,
                "check box",
                "Enable feature",
                Some(json!({"keys": ["space"]})),
            ),
            Some(&mut bridge),
        )
        .await
        .unwrap();
    assert!(
        app.wait_state(Duration::from_secs(5), |v| v["check"] == true),
        "{:?}",
        app.state()
    );
    drop(resp);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn elements_keep_their_address_across_updates_and_a_renamed_one_goes_stale() {
    require_stack!();
    let stack = Stack::new();
    let c = stack.computer("acme");
    let app = stack.start_app(&c, "stable", 0);
    let p =
        atspi_perception::Perception::connect_address(&c.a11y_address().unwrap(), METHOD_TIMEOUT)
            .await
            .unwrap();
    // Wait for the application, then take two snapshots of it.
    let end = std::time::Instant::now() + Duration::from_secs(20);
    let entry = loop {
        if let Some(a) = p
            .applications()
            .await
            .unwrap()
            .into_iter()
            .find(|a| a.name == "stable")
        {
            break a;
        }
        assert!(std::time::Instant::now() < end);
        tokio::time::sleep(Duration::from_millis(100)).await;
    };
    fn flatten(n: &atspi_perception::UiNode, out: &mut Vec<atspi_perception::UiNode>) {
        out.push(n.clone());
        for c in &n.children {
            flatten(c, out);
        }
    }
    let mut first = Vec::new();
    flatten(&p.expand(&entry.handle, 8).await.unwrap(), &mut first);
    let find = |v: &[atspi_perception::UiNode], role: &str, name: &str| {
        v.iter()
            .find(|n| n.role == role && n.name == name)
            .cloned()
            .unwrap()
    };
    let button1 = find(&first, "button", "Press Me");
    let label1 = find(&first, "label", "clicks: 0");

    // The application changes: the label's text changes, the button does not.
    let entry2 = p
        .applications()
        .await
        .unwrap()
        .into_iter()
        .find(|a| a.name == "stable")
        .unwrap();
    // Click through the tree itself, as an agent would.
    let mut s = session_for(&c, "stable").await;
    let obs = observe_until(&mut s, Duration::from_secs(20), "Volume").await;
    s.act(
        &request(&obs, ActionKind::Perform, "button", "Press Me", None),
        None,
    )
    .await
    .unwrap();
    assert!(app.wait_state(Duration::from_secs(5), |v| v["clicks"] == 1));

    let mut second = Vec::new();
    flatten(&p.expand(&entry2.handle, 8).await.unwrap(), &mut second);
    // The same element has the same bus address in every snapshot (that is what lets a handle be
    // re-resolved at all).
    let button2 = find(&second, "button", "Press Me");
    assert_eq!(
        (&button1.r#ref.bus_name, &button1.r#ref.object_path),
        (&button2.r#ref.bus_name, &button2.r#ref.object_path)
    );
    assert_eq!(
        first.len(),
        second.len(),
        "the tree changed shape without a reason"
    );
    // The unchanged button's old handle still resolves; the label whose text changed no longer
    // matches what the handle saw, and is refused as stale instead of resolving to new content.
    assert!(p.resolve_for_action(&button1.handle).await.is_ok());
    assert!(matches!(
        p.resolve_for_action(&label1.handle).await,
        Err(atspi_perception::Error::StaleRef { .. })
    ));
}
