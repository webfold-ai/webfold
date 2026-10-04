//! Live end-to-end tests for the AT-SPI2-cua desktop backend.
//!
//! **These tests start nothing.** An earlier revision of this file spawned a GTK fixture window per
//! test — nine windows per run, appearing and vanishing repeatedly on a live desktop that also has
//! the user's own windows open. That was churn for no benefit, and it is removed: the suite
//! observes and actuates one fixture window that the operator starts once, by hand, and stops once,
//! by hand.
//!
//! ```sh
//! # once, in its own terminal; Ctrl-C or kill it when finished.
//! # A second invocation refuses to start rather than opening a second window — see below.
//! GTK_MODULES=atk-bridge python3 crates/atspi-perception/tests/fixture/fixture_window.py
//!
//! # the suite, which acts only on that window
//! ATSPI_LIVE_FIXTURE=1 cargo test -p atspi-perception --test live_desktop -- --test-threads=1
//! ```
//!
//! No user application is ever observed or acted on: each session is constructed with an
//! application-name allowlist, so every handle it mints comes from that one window, and the suite
//! asserts exactly one such window exists before it asserts anything else. A test that could reach
//! the real desktop is a test that should not exist, so the allowlist is a hard requirement of
//! `DesktopSession::connect`, not a convention.
//!
//! **Exactly one window, and the suite says so out loud.** The fixture takes an exclusive lock and
//! refuses to start a second instance, because two windows share one application name on the bus
//! and every negative assertion here is differential over the whole in-scope desktop: with two,
//! one test's legitimate click is indistinguishable from another test's refused act, and the
//! failure reads as a broken guard when the guard is fine. That happened here (three tests red with
//! "a refused act still changed the desktop") and cost a whole slice to diagnose. If two windows
//! are nevertheless up, the pre-flight below fails immediately and names the PIDs.
//!
//! Without `ATSPI_LIVE_FIXTURE=1` each test prints SKIPPED and returns: `cargo test` stays green on
//! a machine with no desktop, and a skip is reported as a skip rather than as a pass.

use std::time::Duration;

use atspi_perception::agent::{ActRequest, Action, ActionKind, Observation};
use atspi_perception::{ActErrorCode, DesktopSession};
use serde_json::json;

const ALLOWLIST: &str = "fixture_window.py";

fn live_enabled() -> bool {
    std::env::var("ATSPI_LIVE_FIXTURE").is_ok_and(|v| v == "1")
}

/// Every live `fixture_window.py` process currently running, as `(pid, argv)`.
///
/// This exists because of a failure that looked like a guard bug and was not: two fixture windows
/// share one application name on the bus, the suite's negative assertions read the whole in-scope
/// desktop, and one test's legitimate click therefore showed up inside another test's "a refused
/// act changed nothing". Reading `/proc` directly keeps the diagnosis dependency-free — no procfs
/// crate for what is three lines of `read_dir`.
fn fixture_processes() -> Vec<(u32, String)> {
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    let mut found: Vec<(u32, String)> = entries
        .flatten()
        .filter_map(|entry| {
            let pid: u32 = entry.file_name().to_str()?.parse().ok()?;
            let argv = std::fs::read(entry.path().join("cmdline")).ok()?;
            let argv = String::from_utf8_lossy(&argv).replace('\0', " ");
            // Only an interpreter process is a window. Matching on the raw cmdline also catches
            // the shell that merely mentions the script's path, and naming a shell as a culprit is
            // exactly the kind of wrong answer that sends the next person hunting the wrong
            // process.
            let is_window = argv
                .split_whitespace()
                .next()
                .and_then(|exe| exe.rsplit('/').next())
                .is_some_and(|exe| exe.starts_with("python"));
            (is_window && argv.contains("fixture_window.py"))
                .then_some((pid, argv.trim().to_string()))
        })
        .collect();
    found.sort_by_key(|(pid, _)| *pid);
    found
}

/// The pre-flight message for "more than one fixture window is up". It names the count, the
/// applications as they appear on the bus, and the owning PIDs — because the symptom this
/// prevents (`a refused act still changed the desktop`) points at the guard, and the cause is
/// somewhere else entirely.
fn collision_message(apps: &[atspi_perception::ApplicationIdentity]) -> String {
    let mut message = format!(
        "{} in-scope fixture windows are registered ({:?}), but the live suite needs exactly one.\n\
         Every negative assertion here reads the whole in-scope desktop, so with two windows one \
         test's legitimate act is indistinguishable from another test's refused act.\n\
         The fixture takes an exclusive lock and refuses to start a second window, so this means \
         two windows were started with ATSPI_FIXTURE_ALLOW_MULTI=1, or one was left behind by a \
         killed run. Processes:\n",
        apps.len(),
        apps.iter().map(|a| a.name.as_str()).collect::<Vec<_>>()
    );
    for (pid, argv) in fixture_processes() {
        message.push_str(&format!("    {pid}  {argv}\n"));
    }
    message
}

/// One live test's world: a session scoped to the already-running fixture window, and the first
/// observation. Returns `None` when the live suite is not enabled, which each test reports as a
/// skip before returning. Nothing is spawned here.
async fn world() -> Option<(DesktopSession, Observation)> {
    if !live_enabled() {
        eprintln!("SKIPPED: set ATSPI_LIVE_FIXTURE=1 to run the live desktop suite");
        return None;
    }
    let mut session = DesktopSession::connect(vec![ALLOWLIST.to_string()], 8, false)
        .await
        .expect("connect to org.a11y.Bus");
    // The fixture registers with at-spi2-registryd asynchronously after mapping, so readiness is
    // polled on a real observation rather than slept for a guessed interval — but only upwards.
    // Growing from zero to one is ordinary startup latency; growing to *two* is a collision, and
    // waiting cannot fix it, so the second window is reported immediately with its PIDs instead of
    // being allowed to surface 15 seconds later as a bogus "a refused act changed the desktop".
    let mut in_scope: Vec<atspi_perception::ApplicationIdentity> = Vec::new();
    for _ in 0..20 {
        let observation = session.observe().await.expect("observe");
        in_scope = observation.page.applications;
        if !in_scope.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(
        !in_scope.is_empty(),
        "no in-scope fixture window on the bus; start it once with \
         GTK_MODULES=atk-bridge python3 crates/atspi-perception/tests/fixture/fixture_window.py"
    );
    assert_eq!(in_scope.len(), 1, "{}", collision_message(&in_scope));
    let observation = session.observe().await.expect("observe");
    Some((session, observation))
}

fn offer<'a>(
    observation: &'a Observation,
    kind: ActionKind,
    label: &str,
) -> &'a atspi_perception::ActionOffer {
    observation
        .actions
        .iter()
        .find(|a| a.kind == kind && a.label == label && a.supported)
        .unwrap_or_else(|| {
            panic!(
                "no supported {kind:?} offer labelled {label:?}; offers were {:?}",
                observation
                    .actions
                    .iter()
                    .map(|a| (a.kind, a.label.clone(), a.supported))
                    .collect::<Vec<_>>()
            )
        })
}

fn act_request(
    session_id: &str,
    revision: u64,
    handle: &str,
    kind: ActionKind,
    data: Option<serde_json::Value>,
) -> ActRequest {
    ActRequest {
        session_id: session_id.to_string(),
        revision,
        handle: handle.to_string(),
        action: Action { kind, data },
    }
}

/// `world()`, for a session that believes an HID actuator is available.
///
/// Separate from [`world`] because `uinput_available` is a property the session is *constructed*
/// with, not something it discovers: it decides whether `key`/`scroll` are offered as supported or
/// explicitly unsupported, so a test that wants the supported path has to ask for it.
async fn world_with_uinput() -> Option<(DesktopSession, Observation)> {
    if !live_enabled() {
        eprintln!("SKIPPED: set ATSPI_LIVE_FIXTURE=1 to run the live desktop suite");
        return None;
    }
    let mut session = DesktopSession::connect(vec![ALLOWLIST.to_string()], 8, true)
        .await
        .expect("connect to org.a11y.Bus");
    let mut in_scope: Vec<atspi_perception::ApplicationIdentity> = Vec::new();
    for _ in 0..20 {
        let observation = session.observe().await.expect("observe");
        in_scope = observation.page.applications;
        if in_scope.len() == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert_eq!(in_scope.len(), 1, "{}", collision_message(&in_scope));
    let observation = session.observe().await.expect("observe");
    Some((session, observation))
}

#[tokio::test]
async fn click_is_observed_as_an_offer_and_its_effect_is_read_back() {
    let Some((mut session, observation)) = world().await else {
        return;
    };
    let offer = offer(&observation, ActionKind::Click, "Press Me");
    let response = session
        .act(
            &act_request(
                &observation.session_id,
                observation.revision,
                &offer.handle,
                ActionKind::Click,
                None,
            ),
            None,
        )
        .await
        .expect("click acts");

    // Effect evidence names the real interface call, not "the model said done".
    assert_eq!(response.effect.kind, ActionKind::Click);
    assert!(
        response
            .effect
            .mechanism
            .starts_with("org.a11y.atspi.Action#do_action"),
        "unexpected mechanism: {}",
        response.effect.mechanism
    );
    assert_eq!(response.effect.evidence["readable"], json!(true));

    // The effect is visible in a fresh observation: the fixture changes its status label when the
    // button is pressed, and that label is a different node than the one acted on.
    assert!(
        response.observation.text.contains("button pressed"),
        "status label did not change; observation text was:\n{}",
        response.observation.text
    );
    assert!(
        response.observation.revision > observation.revision,
        "an act must advance the revision"
    );
}

#[tokio::test]
async fn fill_sets_editable_text_through_at_spi() {
    let Some((mut session, observation)) = world().await else {
        return;
    };
    let offer = offer(&observation, ActionKind::Fill, "");
    let response = session
        .act(
            &act_request(
                &observation.session_id,
                observation.revision,
                &offer.handle,
                ActionKind::Fill,
                Some(json!({ "text": "hello agent" })),
            ),
            None,
        )
        .await
        .expect("fill acts");
    assert!(response
        .effect
        .mechanism
        .starts_with("org.a11y.atspi.EditableText"));
    assert_eq!(response.effect.evidence["text_now"], json!("hello agent"));
}

#[tokio::test]
async fn select_changes_the_combo_box_selection() {
    let Some((mut session, observation)) = world().await else {
        return;
    };
    // The menu exposes one Select offer per option, each carrying the child_index the `Selection`
    // interface itself indexes by.
    let option = observation
        .actions
        .iter()
        .find(|a| a.kind == ActionKind::Select && a.value.as_deref() == Some("gamma"))
        .expect("a Select offer for the third option");
    let response = session
        .act(
            &act_request(
                &observation.session_id,
                observation.revision,
                &option.handle,
                ActionKind::Select,
                Some(json!({ "child_index": 2 })),
            ),
            None,
        )
        .await
        .expect("select acts");
    assert!(response
        .effect
        .mechanism
        .starts_with("org.a11y.atspi.Selection#select_child(2)"));
    assert!(
        response.observation.text.contains("gamma"),
        "combo box selection did not change; text was:\n{}",
        response.observation.text
    );
}

#[tokio::test]
async fn acting_on_a_superseded_observation_is_refused_with_no_effect() {
    let Some((mut session, observation)) = world().await else {
        return;
    };
    let offer = offer(&observation, ActionKind::Click, "Press Me");
    let stale = act_request(
        &observation.session_id,
        observation.revision,
        &offer.handle,
        ActionKind::Click,
        None,
    );
    // A second observation supersedes the first: the revision the caller holds is no longer the
    // desktop as this session currently describes it.
    let refreshed = session.observe().await.expect("observe");
    assert!(refreshed.revision > observation.revision);

    let err = session.act(&stale, None).await.unwrap_err();
    assert_eq!(err.code, ActErrorCode::RevisionMismatch);

    // The refusal had no side effect. Asserted differentially, because the fixture window is
    // shared across the suite and an earlier test may legitimately have left the button pressed:
    // what matters is that THIS refused act changed nothing.
    let after = session.observe().await.expect("observe");
    assert_eq!(
        after.text, refreshed.text,
        "a refused act still changed the desktop"
    );
}

#[tokio::test]
async fn an_unknown_handle_is_refused_before_anything_is_touched() {
    let Some((mut session, observation)) = world().await else {
        return;
    };
    let err = session
        .act(
            &act_request(
                &observation.session_id,
                observation.revision,
                "e-does-not-exist",
                ActionKind::Click,
                None,
            ),
            None,
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, ActErrorCode::UnknownHandle);
}

#[tokio::test]
async fn an_action_kind_the_handle_was_never_offered_is_refused() {
    let Some((mut session, observation)) = world().await else {
        return;
    };
    let offer = offer(&observation, ActionKind::Click, "Press Me");
    let err = session
        .act(
            &act_request(
                &observation.session_id,
                observation.revision,
                &offer.handle,
                ActionKind::Select,
                Some(json!({ "child_index": 0 })),
            ),
            None,
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, ActErrorCode::UnsupportedAction);
}

#[tokio::test]
async fn an_unsupported_action_fails_closed_rather_than_substituting_another_one() {
    let Some((mut session, observation)) = world().await else {
        return;
    };
    // Every focusable element is offered a Key action; with no /dev/uinput there is no way to
    // perform it, so the offer is unsupported and the act is refused — never downgraded to a click
    // at the element's centre, which is a different act.
    let key_offer = observation
        .actions
        .iter()
        .find(|a| a.kind == ActionKind::Key)
        .expect("a Key offer exists for focusable elements");
    assert!(!key_offer.supported);
    assert!(
        key_offer.unsupported_reason.is_some(),
        "an unsupported offer must say why"
    );

    // Re-observing mints fresh handles, so the offer used for the act must come from the current
    // observation. Reusing the pre-refresh handle would (correctly) be refused as stale — that
    // path is covered by its own test.
    let before = session.observe().await.expect("observe");
    let current = before
        .actions
        .iter()
        .find(|a| a.kind == ActionKind::Key && !a.supported)
        .expect("an unsupported Key offer survives re-observation");
    let err = session
        .act(
            &act_request(
                &before.session_id,
                before.revision,
                &current.handle,
                ActionKind::Key,
                None,
            ),
            None,
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, ActErrorCode::UnsupportedAction);
    let after = session.observe().await.expect("observe");
    assert_eq!(
        after.text, before.text,
        "a refused act still changed the desktop"
    );
}

/// A stand-in for a real `/dev/uinput` actuator.
///
/// `UinputActuator` is a trait precisely so this crate never holds a pointer of its own and can
/// still be exercised on a host where HID synthesis is impossible. This one records what it was
/// asked to do and claims a mechanism name that no accessibility interface could produce, so a
/// test can tell "the actuator did it" apart from "something else did something" without needing
/// the device.
struct RecordingActuator {
    calls: std::sync::Mutex<Vec<(ActionKind, Option<serde_json::Value>)>>,
}

impl RecordingActuator {
    fn new() -> Self {
        Self {
            calls: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn calls(&self) -> Vec<(ActionKind, Option<serde_json::Value>)> {
        self.calls.lock().expect("actuator lock").clone()
    }
}

impl atspi_perception::UinputActuator for RecordingActuator {
    fn act(
        &mut self,
        kind: ActionKind,
        data: Option<&serde_json::Value>,
    ) -> Result<String, String> {
        self.calls
            .lock()
            .expect("actuator lock")
            .push((kind, data.cloned()));
        Ok("fake-uinput#synthesize".to_string())
    }
}

/// The one thing this must never do: answer a `key` or `scroll` with a different act.
///
/// There is an accessibility interface for click, fill and select, and none for synthesized
/// keystrokes or wheel events. So the tempting failure — and the one a "helpful" adapter is most
/// likely to ship — is to answer an unsatisfiable request by clicking the element's centre. That
/// is a *different act*: it submits a form the caller never asked to submit, and the agent reads
/// the resulting state change as its own effect. The refusal path is covered elsewhere; this
/// covers the branch where an actuator is present, where nothing stops the substitution from
/// happening.
#[tokio::test]
async fn an_action_needing_synthesized_input_is_carried_out_by_the_actuator_and_never_substituted()
{
    let Some((mut session, _)) = world_with_uinput().await else {
        return;
    };
    let observation = session.observe().await.expect("observe");

    // With an actuator present, a focusable element's Key offer is genuinely supported.
    let key_offer = observation
        .actions
        .iter()
        .find(|a| a.kind == ActionKind::Key && a.supported)
        .expect("a supported Key offer when an actuator is available");
    let before = observation.text.clone();

    let mut actuator = RecordingActuator::new();
    let response = session
        .act(
            &act_request(
                &observation.session_id,
                observation.revision,
                &key_offer.handle,
                ActionKind::Key,
                None,
            ),
            Some(&mut actuator),
        )
        .await
        .expect("the actuator is present, so the act must be carried out rather than refused");

    // The mechanism names the actuator. An accessibility interface could not produce this string,
    // so this single assertion is what distinguishes "the actuator did the requested thing" from
    // "something else did something else instead".
    assert_eq!(
        response.effect.mechanism, "fake-uinput#synthesize",
        "a key must be carried out by the HID actuator, not by an accessibility interface"
    );
    assert_eq!(response.effect.kind, ActionKind::Key);
    assert_eq!(
        actuator.calls(),
        vec![(ActionKind::Key, None)],
        "the actuator must be asked for exactly the action that was chosen"
    );

    // And nothing on the desktop moved: a synthesized keystroke at this layer has no observable
    // widget state to change, which is precisely why substituting a click here would have been so
    // easy to get away with.
    let after = session.observe().await.expect("observe");
    assert_eq!(
        after.text, before,
        "the requested action must be the only thing that happened"
    );
}

#[tokio::test]
async fn a_disabled_element_is_refused_by_name_rather_than_by_accident() {
    let Some((mut session, observation)) = world().await else {
        return;
    };
    // "Disabled Me" is insensitive but still implements org.a11y.atspi.Action, so it is *offered*
    // — visible and actionable-looking. That is the whole point: the guard that stops it is the
    // one that checks the element's live sensitivity, not one that notices the absence of an
    // interface.
    let offer = observation
        .actions
        .iter()
        .find(|a| a.kind == ActionKind::Click && a.label == "Disabled Me")
        .expect("the disabled button is still offered, since it implements Action");
    assert!(
        offer.supported,
        "an insensitive button still implements Action"
    );
    assert!(
        !offer.states.iter().any(|s| s == "sensitive"),
        "the fixture's disabled button should not report itself sensitive: {:?}",
        offer.states
    );
    let before = observation.text.clone();

    let err = session
        .act(
            &act_request(
                &observation.session_id,
                observation.revision,
                &offer.handle,
                ActionKind::Click,
                None,
            ),
            None,
        )
        .await
        .unwrap_err();

    // The code has to be *this* one. Every guard in the chain can produce a refusal; the agent's
    // next move differs for each. A disabled element means "come back later", an unknown handle
    // means "re-observe", a stale one means "that was a different element" — collapsing them into
    // an opaque failure is how an agent ends up retrying the same act forever.
    assert_eq!(
        err.code,
        ActErrorCode::DisabledElement,
        "a disabled element must be named as one: {err}"
    );

    let after = session.observe().await.expect("observe");
    assert_eq!(
        after.text, before,
        "a refused act still changed the desktop"
    );
}

#[tokio::test]
async fn a_handle_from_another_session_is_refused() {
    let Some((mut session, observation)) = world().await else {
        return;
    };
    let offer = offer(&observation, ActionKind::Click, "Press Me");
    let mut foreign = act_request(
        &observation.session_id,
        observation.revision,
        &offer.handle,
        ActionKind::Click,
        None,
    );
    foreign.session_id = "atspi2-cua-some-other-session".to_string();
    let before = session.observe().await.expect("observe");
    let err = session.act(&foreign, None).await.unwrap_err();
    assert_eq!(err.code, ActErrorCode::CrossSession);
    let after = session.observe().await.expect("observe");
    assert_eq!(
        after.text, before.text,
        "a refused act still changed the desktop"
    );
}

#[tokio::test]
async fn observation_reports_backend_and_page_identity_and_stays_in_scope() {
    let Some((_session, observation)) = world().await else {
        return;
    };
    assert_eq!(observation.backend.identity, "atspi2-cua");
    assert_eq!(observation.backend.protocol, "at-spi2");
    assert_eq!(observation.page.kind, "desktop-root");
    assert!(!observation.page.applications.is_empty());
    assert!(observation
        .page
        .applications
        .iter()
        .all(|a| a.name.contains("fixture")));
    // Nothing outside the allowlist is ever offered, even though other windows are open on this
    // desktop right now.
    assert!(
        observation
            .actions
            .iter()
            .all(|a| !a.label.contains("thunderbird")),
        "an out-of-allowlist application leaked into the observation"
    );
}
