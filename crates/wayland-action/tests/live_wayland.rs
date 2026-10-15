//! Live check that keys synthesized through the Wayland virtual keyboard reach the focused entry
//! of the fixture window, through the same `DesktopSession::act` path the MCP faces use.
//!
//! Requires a running fixture window (see `crates/atspi-perception/tests/live_desktop.rs`) on a
//! Wayland session with the virtual keyboard attached: `docker/wayland/setup.sh` sets that up.
//! Gated on `ATSPI_LIVE_FIXTURE=1`, the same switch as the AT-SPI live suite.

use std::time::Duration;

use atspi_perception::agent::{ActRequest, Action, ActionKind, ActionOffer, Observation, Verify};
use atspi_perception::DesktopSession;
use serde_json::json;
use wayland_action::WaylandBridge;

const ALLOWLIST: &str = "fixture_window.py";

fn live_enabled() -> bool {
    std::env::var("ATSPI_LIVE_FIXTURE").is_ok_and(|v| v == "1")
}

fn request(
    observation: &Observation,
    handle: &str,
    kind: ActionKind,
    data: Option<serde_json::Value>,
) -> ActRequest {
    ActRequest {
        session_id: observation.session_id.clone(),
        revision: observation.revision,
        handle: handle.to_string(),
        action: Action::new(kind, data),
    }
}

/// The first supported offer of `kind` on an editable text entry.
fn entry_offer(observation: &Observation, kind: ActionKind) -> Option<&ActionOffer> {
    observation
        .actions
        .iter()
        .find(|a| a.kind == kind && a.role == "text" && a.supported)
}

async fn observe_until_entry(session: &mut DesktopSession) -> Observation {
    for _ in 0..40 {
        let observation = session.observe().await.expect("observe");
        if entry_offer(&observation, ActionKind::Fill).is_some() {
            return observation;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    panic!("no editable text entry is offered on the fixture window");
}

#[tokio::test]
async fn keys_typed_through_the_wayland_actuator_reach_the_focused_entry() {
    if !live_enabled() {
        eprintln!("SKIPPED: set ATSPI_LIVE_FIXTURE=1 to run the Wayland live check");
        return;
    }
    let mut bridge = WaylandBridge::connect()
        .expect("a Wayland session with virtual input (see docker/wayland/setup.sh)");
    let mut session = DesktopSession::connect(vec![ALLOWLIST.to_string()], 8, true)
        .await
        .expect("connect to org.a11y.Bus");

    // Baseline: Fill sets the entry to a known value, so the typed suffix is unambiguous.
    let observation = observe_until_entry(&mut session).await;
    let fill = entry_offer(&observation, ActionKind::Fill).expect("entry offers Fill");
    let baseline = session
        .act(
            &request(
                &observation,
                &fill.handle,
                ActionKind::Fill,
                Some(json!({ "text": "wl-" })),
            ),
            None,
        )
        .await
        .expect("fill the baseline text");
    assert_eq!(baseline.effect.evidence["text_now"], json!("wl-"));

    // The text entry offers no Focus action, so focus starts on the button before it. Focus on
    // the button is an accessibility call and must read back strictly. Then Tab moves keyboard
    // focus to the entry through the Wayland actuator, which is the path a person would use.
    let observation = session.observe().await.expect("observe");
    let press = observation
        .actions
        .iter()
        .find(|a| a.kind == ActionKind::Focus && a.label == "Press Me" && a.supported)
        .expect("the Press Me button offers Focus");
    let focus_request = ActRequest {
        session_id: observation.session_id.clone(),
        revision: observation.revision,
        handle: press.handle.clone(),
        action: Action {
            kind: ActionKind::Focus,
            data: None,
            verify: Verify::Strict,
        },
    };
    let focused = session
        .act(&focus_request, None)
        .await
        .expect("focus the button");
    assert_eq!(
        focused.effect.verification.passed,
        Some(true),
        "the button must report focus before Tab is sent: {:?}",
        focused.effect.verification
    );

    let observation = session.observe().await.expect("observe");
    let on_button = observation
        .actions
        .iter()
        .find(|a| a.kind == ActionKind::Key && a.label == "Press Me" && a.supported)
        .expect("the focused button offers Key");
    session
        .act(
            &request(
                &observation,
                &on_button.handle,
                ActionKind::Key,
                Some(json!({ "keys": ["tab"] })),
            ),
            Some(&mut bridge),
        )
        .await
        .expect("Tab moves focus to the entry");

    // Type through the compositor, one key at a time, each through the full session path.
    for key in ["o", "k"] {
        let observation = session.observe().await.expect("observe");
        let offer = observation
            .actions
            .iter()
            .find(|a| a.kind == ActionKind::Key && a.role == "text" && a.supported)
            .expect("the entry offers Key");
        assert!(
            offer.states.iter().any(|s| s == "focused"),
            "Tab must have moved focus to the entry before {key:?} is typed; states: {:?}",
            offer.states
        );
        let response = session
            .act(
                &request(
                    &observation,
                    &offer.handle,
                    ActionKind::Key,
                    Some(json!({ "keys": [key] })),
                ),
                Some(&mut bridge),
            )
            .await
            .expect("the Wayland actuator carries the key");
        assert!(
            response.effect.mechanism.starts_with("wayland:key-chord"),
            "the key must be carried out by the Wayland actuator, got {}",
            response.effect.mechanism
        );
    }

    // Read the entry back from a fresh observation: the typed text must be there.
    tokio::time::sleep(Duration::from_millis(300)).await;
    let observation = session.observe().await.expect("observe");
    let texts: Vec<_> = observation
        .actions
        .iter()
        .filter(|a| a.role == "text")
        .map(|a| (a.kind.as_str(), a.value.clone(), a.states.clone()))
        .collect();
    assert!(
        texts
            .iter()
            .any(|(_, value, _)| value.as_deref() == Some("wl-ok")),
        "the typed text must be on the entry; text offers: {texts:?}"
    );
}
