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
//! GTK_MODULES=atk-bridge python3 src/crates/atspi-perception/tests/fixture/fixture_window.py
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

use atspi_perception::agent::{ActRequest, Action, ActionKind, Observation, Verify};
use atspi_perception::{ActErrorCode, AuditJournal, DesktopSession};
use serde_json::json;

const ALLOWLIST: &str = "fixture_window.py";

/// Serialises the live tests against each other, in-process and for real.
///
/// The suite observes one desktop window and every assertion it makes — including the negative
/// ones — reads that whole window. So the tests are not independent: one test resizing the window
/// moves every widget's geometry, and another test that observed a moment earlier is suddenly
/// holding stale handles for elements that never went anywhere.
///
/// `--test-threads=1` papers over this, but a flag on a command line is not a property of the
/// suite: it is one forgotten argument away from three red tests that look like adapter bugs. Two
/// `flock` handles on separate open file descriptions conflict even within a single process, so
/// taking one exclusively here serialises the test threads directly — and the failure appears on
/// the test that caused it, not on whichever unlucky neighbour happened to be running.
fn desktop_gate() -> Option<std::fs::File> {
    // Without the live environment there is no desktop to serialise against, and no lock file to
    // open: the test that called this will skip, and must not fail on a missing lock.
    if !live_enabled() {
        return None;
    }
    use std::os::unix::io::AsRawFd;
    let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/run/user/1000".to_string());
    let path = std::path::PathBuf::from(runtime).join("atspi-cua-live-suite.lock");
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .unwrap_or_else(|e| panic!("cannot open the live-suite lock {}: {e}", path.display()));
    // SAFETY: a plain blocking `flock` on a valid, open fd. The lock is released by the kernel
    // when the returned File is dropped, including on panic, so a failing test cannot wedge the
    // suite for the next run.
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
    assert_eq!(rc, 0, "could not take the live-suite lock");
    Some(file)
}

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
         GTK_MODULES=atk-bridge python3 src/crates/atspi-perception/tests/fixture/fixture_window.py"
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
        action: Action::new(kind, data),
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
    let _gate = desktop_gate();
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

/// A click written through an attached journal leaves an `attempted` line, then an outcome line
/// with the same `seq`, in that order in the file, and both name the session that acted.
#[tokio::test]
async fn a_journalled_click_is_attempted_on_disk_before_its_outcome_under_the_same_seq() {
    let _gate = desktop_gate();
    let Some((session, observation)) = world().await else {
        return;
    };
    let path = std::env::temp_dir().join(format!(
        "atspi-live-journal-{}-click.jsonl",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let journal = atspi_perception::AuditJournal::open(&path).expect("open journal");
    let mut session = session.with_journal(journal);
    let session_id = session.session_id().to_string();
    let handle = offer(&observation, ActionKind::Click, "Press Me")
        .handle
        .clone();
    session
        .act(
            &act_request(
                &observation.session_id,
                observation.revision,
                &handle,
                ActionKind::Click,
                None,
            ),
            None,
        )
        .await
        .expect("click acts");

    let text = std::fs::read_to_string(&path).expect("read journal");
    let _ = std::fs::remove_file(&path);
    let lines: Vec<serde_json::Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).expect("each journal line is JSON"))
        .collect();

    let attempt_at = lines
        .iter()
        .position(|v| v["handle"] == handle.as_str() && v["outcome"] == "attempted")
        .unwrap_or_else(|| panic!("no attempted line for {handle} in journal:\n{text}"));
    let attempt = &lines[attempt_at];
    let outcome = lines[attempt_at + 1..]
        .iter()
        .find(|v| v["seq"] == attempt["seq"] && v["outcome"] != "attempted")
        .unwrap_or_else(|| {
            panic!(
                "no outcome line after the attempt with seq {} in journal:\n{text}",
                attempt["seq"]
            )
        });

    assert_eq!(outcome["outcome"], "performed", "journal:\n{text}");
    assert_eq!(outcome["handle"], handle.as_str());
    assert_eq!(attempt["session"], session_id.as_str(), "journal:\n{text}");
    assert_eq!(outcome["session"], session_id.as_str(), "journal:\n{text}");
}

#[tokio::test]
async fn fill_sets_editable_text_through_at_spi() {
    let _gate = desktop_gate();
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

/// Closes the combo box popup when an earlier test left it open. The fixture window is shared by a
/// whole run, and an open popup holds a pointer grab that stops keyboard focus from moving, so every
/// test that opens the popup must leave it the way it found it, and every test that depends on it
/// being closed must close it first.
async fn with_popup_closed(session: &mut DesktopSession, observation: Observation) -> Observation {
    let open = observation.actions.iter().any(|a| {
        a.kind == ActionKind::Select && a.role == "menu" && a.states.iter().any(|s| s == "showing")
    });
    if !open {
        return observation;
    }
    let combo = observation
        .actions
        .iter()
        .find(|a| a.kind == ActionKind::Click && a.supported && a.role == "combo box")
        .expect("the combo box is offered Click")
        .handle
        .clone();
    session
        .act(
            &act_request(
                &observation.session_id,
                observation.revision,
                &combo,
                ActionKind::Click,
                None,
            ),
            None,
        )
        .await
        .expect("closing the combo box popup")
        .observation
}

#[tokio::test]
async fn select_changes_the_combo_box_selection() {
    let _gate = desktop_gate();
    let Some((mut session, observation)) = world().await else {
        return;
    };
    let observation = with_popup_closed(&mut session, observation).await;
    // The options live in the combo box's popup menu, which is closed. A closed popup is not
    // showing, and it is the container a select acts on, so the safety gate holds the selection
    // until the popup is open. Opening the combo box is the ordinary way to make the options real.
    let combo = observation
        .actions
        .iter()
        .find(|a| a.kind == ActionKind::Click && a.supported && a.role == "combo box")
        .expect("the combo box is offered Click")
        .handle
        .clone();
    let opened = session
        .act(
            &act_request(
                &observation.session_id,
                observation.revision,
                &combo,
                ActionKind::Click,
                None,
            ),
            None,
        )
        .await
        .expect("opening the combo box");
    let option = opened
        .observation
        .actions
        .iter()
        .find(|a| {
            a.kind == ActionKind::Select
                && a.value.as_deref() == Some("gamma")
                && a.states.iter().any(|s| s == "showing")
        })
        .expect("with the popup open, its third option is showing and offered Select");
    let response = session
        .act(
            &act_request(
                &opened.observation.session_id,
                opened.observation.revision,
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
    with_popup_closed(&mut session, response.observation).await;
}

/// The closed popup's options are real Select offers, but the safety gate holds them: the popup
/// container is not showing, and a select acts on that container.
#[tokio::test]
async fn a_closed_popups_options_are_held_by_the_safety_gate() {
    let _gate = desktop_gate();
    let Some((mut session, observation)) = world().await else {
        return;
    };
    let observation = with_popup_closed(&mut session, observation).await;
    let option = observation
        .actions
        .iter()
        .find(|a| a.kind == ActionKind::Select && a.value.as_deref() == Some("gamma"))
        .expect("the closed popup's third option is offered Select");
    let err = session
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
        .expect_err("a select on a closed popup must be refused");
    assert_eq!(err.code, ActErrorCode::SafetyGate, "{err}");
}

#[tokio::test]
async fn acting_on_a_superseded_observation_is_refused_with_no_effect() {
    let _gate = desktop_gate();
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
    let _gate = desktop_gate();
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
    let _gate = desktop_gate();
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
    let _gate = desktop_gate();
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
    fn act(&mut self, request: &atspi_perception::HidRequest) -> Result<String, String> {
        self.calls
            .lock()
            .expect("actuator lock")
            .push((request.kind, request.data.clone()));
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
    let _gate = desktop_gate();
    let Some((mut session, _)) = world_with_uinput().await else {
        return;
    };
    let observation = session.observe().await.expect("observe");
    // An open popup holds a pointer grab that would stop the focus this test moves.
    let observation = with_popup_closed(&mut session, observation).await;

    // Keys reach only the focused element, so the agent first focuses one. Focus is an
    // accessibility call, so no actuator is involved yet, and its effect is checked strictly: the
    // focused state must have appeared on the target.
    let focus_offer = observation
        .actions
        .iter()
        .find(|a| a.kind == ActionKind::Focus && a.supported)
        .expect("a focusable element is offered Focus");
    let focus_request = ActRequest {
        session_id: observation.session_id.clone(),
        revision: observation.revision,
        handle: focus_offer.handle.clone(),
        action: Action {
            kind: ActionKind::Focus,
            data: None,
            verify: Verify::Strict,
        },
    };
    let focused = session
        .act(&focus_request, None)
        .await
        .expect("focus is an accessibility call and must not need an actuator");
    assert_eq!(
        focused.effect.mechanism, "org.a11y.atspi.Component#grab_focus",
        "focus must be carried out by Component.grab_focus"
    );
    assert_eq!(
        focused.effect.verification.passed,
        Some(true),
        "a strict focus must show the focused state appear on the target: {:?}",
        focused.effect.verification
    );

    // The focused element's Key offer, from the observation the focus act returned.
    let after_focus = &focused.observation;
    let key_offer = after_focus
        .actions
        .iter()
        .find(|a| {
            a.kind == ActionKind::Key && a.supported && a.states.iter().any(|s| s == "focused")
        })
        .expect("after focusing, the element is offered Key");
    let before = after_focus.text.clone();

    // `shift` alone types nothing and changes no widget, so the "nothing else moved" assertion
    // below still means something; a letter would legitimately alter the focused entry's text.
    let chord = json!({ "keys": ["shift"] });
    let mut actuator = RecordingActuator::new();
    let response = session
        .act(
            &act_request(
                &after_focus.session_id,
                after_focus.revision,
                &key_offer.handle,
                ActionKind::Key,
                Some(chord.clone()),
            ),
            Some(&mut actuator),
        )
        .await
        .expect(
            "the actuator is present and the target is focused, so the key must be carried out",
        );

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
        vec![(ActionKind::Key, Some(chord))],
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

/// The safety gate's live negative: a key aimed at an element that does not have focus must be
/// refused before the actuator is touched, because the keystroke would reach whatever does.
#[tokio::test]
async fn a_key_on_an_unfocused_element_is_refused_before_the_actuator_is_touched() {
    let _gate = desktop_gate();
    let Some((mut session, _)) = world_with_uinput().await else {
        return;
    };
    let observation = session.observe().await.expect("observe");
    let unfocused = observation
        .actions
        .iter()
        .find(|a| {
            a.kind == ActionKind::Key && a.supported && !a.states.iter().any(|s| s == "focused")
        })
        .expect("the fixture has a focusable element that is not focused");

    let mut actuator = RecordingActuator::new();
    let err = session
        .act(
            &act_request(
                &observation.session_id,
                observation.revision,
                &unfocused.handle,
                ActionKind::Key,
                Some(json!({ "keys": ["shift"] })),
            ),
            Some(&mut actuator),
        )
        .await
        .expect_err("a key on an unfocused element must be refused");
    assert_eq!(err.code, ActErrorCode::SafetyGate, "{err}");
    assert!(
        actuator.calls().is_empty(),
        "a refused key must never reach the actuator"
    );
}

/// A deny fragment keeps the element visible but offers it no action, and says why.
#[tokio::test]
async fn a_denied_element_is_offered_no_action_and_says_why() {
    let _gate = desktop_gate();
    if !live_enabled() {
        return;
    }
    let mut session = DesktopSession::connect(vec![ALLOWLIST.to_string()], 8, false)
        .await
        .expect("connect to org.a11y.Bus")
        .with_deny(vec!["PRESS ME".to_string()]);
    let observation = session.observe().await.expect("observe");

    let denied: Vec<_> = observation
        .actions
        .iter()
        .filter(|a| a.label == "Press Me")
        .collect();
    assert!(
        !denied.is_empty(),
        "the fixture's Press Me button should be observed"
    );
    for offer in &denied {
        assert!(
            !offer.supported,
            "a denied offer must not be supported: {offer:?}"
        );
        assert!(
            offer
                .unsupported_reason
                .as_deref()
                .is_some_and(|r| r.contains("denied by this session's policy")),
            "the refusal must name the policy, not a host limitation: {offer:?}"
        );
    }

    let handle = denied
        .iter()
        .find(|a| a.kind == ActionKind::Click)
        .expect("Press Me is offered Click")
        .handle
        .clone();
    let err = session
        .act(
            &act_request(
                &observation.session_id,
                observation.revision,
                &handle,
                ActionKind::Click,
                None,
            ),
            None,
        )
        .await
        .expect_err("a denied element must not be acted on");
    assert_eq!(err.code, ActErrorCode::UnsupportedAction, "{err}");
}

/// A journal sink whose every write fails, as a full disk would. `make_durable` is never reached
/// because the write fails first.
struct FailingSink;

impl std::io::Write for FailingSink {
    fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("injected"))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl atspi_perception::journal::JournalSink for FailingSink {
    fn make_durable(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// With the journal unable to record the write-ahead attempt, a burst refuses its first step
/// before any side effect, stops there, and the fixture's status label does not change.
#[tokio::test]
async fn a_burst_under_a_failing_journal_performs_nothing() {
    let _gate = desktop_gate();
    let Some((session, observation)) = world().await else {
        return;
    };
    let mut session = session.with_journal(AuditJournal::with_sink(Box::new(FailingSink)));
    let press = observation
        .actions
        .iter()
        .find(|a| a.kind == ActionKind::Click && a.supported && a.label == "Press Me")
        .expect("Press Me is a supported click")
        .handle
        .clone();
    let before = observation.text.clone();

    let step = |handle: &str| {
        act_request(
            &observation.session_id,
            observation.revision,
            handle,
            ActionKind::Click,
            None,
        )
    };
    let burst = session
        .act_burst(&[step(&press), step(&press)], None, true)
        .await
        .expect("a burst of valid shape must run");

    assert_eq!(burst.performed, 0, "the journal refused the first step");
    assert_eq!(burst.stopped_at, Some(0));
    assert_eq!(burst.steps[0].status, "refused");
    assert_eq!(
        burst.steps[0].error.as_ref().map(|e| e.code.as_str()),
        Some("journal_unavailable")
    );
    assert_eq!(
        burst.steps[1].status, "skipped",
        "a step after a stop is never attempted"
    );
    assert_eq!(
        session.audit().entries().count(),
        0,
        "a refused write-ahead records nothing in memory"
    );

    let after = session.observe().await.expect("observe after the burst");
    assert_eq!(
        after.text, before,
        "Press Me must not have fired: the desktop is unchanged"
    );
}

/// A burst runs its steps on one observation, stops at the first refusal, reports the rest as
/// skipped, and the audit trail records the refusal as an incident until a later act closes it.
#[tokio::test]
async fn a_burst_stops_at_its_first_refusal_and_the_audit_trail_tracks_the_incident() {
    let _gate = desktop_gate();
    let Some((mut session, observation)) = world().await else {
        return;
    };
    let disabled = observation
        .actions
        .iter()
        .find(|a| a.kind == ActionKind::Click && a.label == "Disabled Me")
        .expect("the disabled button is offered")
        .handle
        .clone();
    let press = observation
        .actions
        .iter()
        .find(|a| a.kind == ActionKind::Click && a.supported && a.label == "Press Me")
        .expect("Press Me is a supported click")
        .handle
        .clone();

    let step = |handle: &str| {
        act_request(
            &observation.session_id,
            observation.revision,
            handle,
            ActionKind::Click,
            None,
        )
    };
    let burst = session
        .act_burst(&[step(&disabled), step(&press)], None, true)
        .await
        .expect("a burst of valid shape must run");

    assert_eq!(burst.performed, 0, "the first step is refused");
    assert_eq!(burst.stopped_at, Some(0));
    assert_eq!(burst.steps[0].status, "refused");
    assert_eq!(
        burst.steps[0].error.as_ref().map(|e| e.code.as_str()),
        Some("disabled_element")
    );
    assert_eq!(
        burst.steps[1].status, "skipped",
        "a step after a stop is never attempted"
    );

    let open = session.audit().open_incidents();
    assert_eq!(open.len(), 1, "the refusal is an open incident: {open:?}");
    let incident_seq = open[0].seq;

    // A later performed act closes the incident and names itself as the closer.
    let press_now = burst
        .observation
        .actions
        .iter()
        .find(|a| a.kind == ActionKind::Click && a.supported && a.label == "Press Me")
        .expect("Press Me is still a supported click after the burst")
        .handle
        .clone();
    session
        .act(
            &act_request(
                &burst.observation.session_id,
                burst.observation.revision,
                &press_now,
                ActionKind::Click,
                None,
            ),
            None,
        )
        .await
        .expect("the supported click must be performed");

    assert!(
        session.audit().open_incidents().is_empty(),
        "the performed act closes the incident"
    );
    let closed = session
        .audit()
        .entries()
        .find(|e| e.seq == incident_seq)
        .expect("the incident's entry is still in the log");
    assert!(
        closed.resolved_by.is_some(),
        "the closed incident names its closer"
    );
}

#[tokio::test]
async fn a_disabled_element_is_refused_by_name_rather_than_by_accident() {
    let _gate = desktop_gate();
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
async fn a_handle_whose_element_drifted_is_refused_rather_than_reused() {
    let _gate = desktop_gate();
    let Some((mut session, observation)) = world().await else {
        return;
    };
    // Prefix, not equality: the fixture keeps its rename counter for the life of the process, and
    // the mutation control reuses a running fixture rather than restarting it. Matching exactly
    // would make this test pass once and then fail forever — a test whose result depends on how
    // many times it ran before is not a test.
    let offer = observation
        .actions
        .iter()
        .find(|a| a.kind == ActionKind::Click && a.label.starts_with("Rename Me"))
        .expect("the self-renaming button is offered");

    let (handle, revision) = (offer.handle.clone(), observation.revision);

    // Ask the fixture — the only other actor on this allowlist — to change this button's accessible
    // name, which is one of the three fields (role, name, geometry) its handle recorded. We deliberately do NOT observe afterwards: observing would record the drift
    // as the new normal, and this is the state the guard exists for, a caller holding a handle and
    // a revision that were both current a moment ago and no longer describe the element they name.
    //
    // The trigger cannot be our own click, by the way: `act` re-observes on its way out, so a
    // change the adapter itself caused is absorbed into the new observation and the very next act
    // is consistent again. That is not a subtlety — it is the reason a first attempt at this test
    // passed with the identity check deleted, and the mutation control is what caught it.
    std::fs::write(rename_trigger_path(), b"").expect("ask the fixture to rename its button");
    // The fixture polls the sentinel at 50 ms and renames on the main loop; 750 ms is a wide
    // margin, and the assertion below is what fails if the rename had not landed.
    tokio::time::sleep(Duration::from_millis(750)).await;

    let err = session
        .act(
            &act_request(
                &observation.session_id,
                revision,
                &handle,
                ActionKind::Click,
                None,
            ),
            None,
        )
        .await
        .expect_err("a handle whose element changed underneath it must be refused");

    // Stale handle, not stale revision: the revision the caller holds is still the session's
    // current one, because nothing has been observed since. The element is what moved on. Those
    // are different facts and the agent's next move differs — re-observe and pick again, rather
    // than assume its view is simply old.
    assert_eq!(
        err.code,
        ActErrorCode::StaleHandle,
        "an element that drifted must be reported stale, not acted on: {err}"
    );

    // And the element itself is fine — re-observe and it is found again. The refusal is about the
    // handle that named the old state, not about the element having gone anywhere, which is the
    // difference between "pick again" and "give up on this one".
    let refreshed = session.observe().await.expect("observe");
    assert!(
        refreshed
            .actions
            .iter()
            .any(|a| a.kind == ActionKind::Click && a.label.starts_with("Rename Me")),
        "the element is still there; only the handle naming the old state is stale"
    );
}

/// Where the fixture watches for a request to rename itself. Mirrors the fixture's own
/// `RENAME_TRIGGER`; written as a literal rather than read from the environment so a test cannot
/// quietly end up watching a path nobody writes to.
fn rename_trigger_path() -> std::path::PathBuf {
    let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/run/user/1000".to_string());
    std::path::PathBuf::from(runtime).join("atspi-cua-fixture-rename.request")
}

#[tokio::test]
async fn a_handle_from_another_session_is_refused() {
    let _gate = desktop_gate();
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
    let _gate = desktop_gate();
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
