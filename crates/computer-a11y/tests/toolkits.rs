#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! One scenario, six toolkits: a real application of each (GTK 3, GTK 4, Qt 5, Qt 6, Chromium,
//! Electron) runs inside a hardened Computer on the private accessibility bus, and the same agent
//! operations are driven through it: tree snapshot, find by role and name, default action, text
//! entry through EditableText and through XTEST, keyboard focus, stability across updates.
//!
//! Every step is recorded, not only the first failure, so one run shows what each toolkit does.
//! A toolkit that is not installed skips with a printed reason.

mod common;
use atspi_perception::{ActionKind, Perception};
use common::toolkit::{Toolkit, ALL};
use common::*;
use serde_json::json;
use std::time::Duration;

fn xtest_bridge(c: &computer_session::Computer) -> x11_action::X11Bridge {
    let (conn, sn) = c.x11_addr().unwrap().connect().unwrap();
    x11_action::X11Bridge::from_connection(conn, sn).unwrap()
}

fn count(n: &atspi_perception::UiNode) -> usize {
    1 + n.children.iter().map(count).sum::<usize>()
}

fn flatten(n: &atspi_perception::UiNode, out: &mut Vec<atspi_perception::UiNode>) {
    out.push(n.clone());
    for c in &n.children {
        flatten(c, out);
    }
}

/// The application name the tree reports for the fixture started as `name`.
fn app_name(tk: Toolkit, name: &str) -> String {
    match tk {
        Toolkit::Chromium => "Chromium".into(),
        Toolkit::Electron => "electron".into(),
        _ => name.into(),
    }
}

struct Report {
    rows: Vec<(String, Result<String, String>)>,
}

impl Report {
    fn new() -> Self {
        Report { rows: Vec::new() }
    }
    fn ok(&mut self, step: &str, detail: impl Into<String>) {
        self.rows.push((step.into(), Ok(detail.into())));
    }
    fn fail(&mut self, step: &str, why: impl Into<String>) {
        self.rows.push((step.into(), Err(why.into())));
    }
    fn check(&mut self, step: &str, cond: bool, detail: impl Into<String>) {
        if cond {
            self.ok(step, detail);
        } else {
            self.fail(step, detail);
        }
    }
    fn print(&self, label: &str) {
        eprintln!("\n== {label} ==");
        for (step, r) in &self.rows {
            match r {
                Ok(d) => eprintln!("  ok    {step}: {d}"),
                Err(d) => eprintln!("  FAIL  {step}: {d}"),
            }
        }
    }
    fn failures(&self) -> Vec<String> {
        self.rows
            .iter()
            .filter_map(|(s, r)| r.as_ref().err().map(|e| format!("{s}: {e}")))
            .collect()
    }
}

/// Real GUI applications, a browser among them, start slowly when a dozen run at once on a small
/// host (observed: a Qt application missing its 60 s start-up bound), so the scenarios take turns.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Qt 5 on Wayland finds the accessibility bus by an asynchronous question to the session bus, once,
/// at start-up (on X11 it reads a property from the display synchronously). Measured on this host: it
/// misses the bus in roughly half of the starts, and then never registers. The scenario therefore
/// starts a fresh Computer, up to twelve times, until the application is on the bus, and says so.
async fn exercise(tk: Toolkit, make_stack: fn() -> Stack) -> Report {
    let attempts = if tk == Toolkit::Qt5 && make_stack().wm == computer_session::WindowManager::Sway
    {
        12
    } else {
        1
    };
    for attempt in 1..=attempts {
        if let Some(mut rep) = exercise_once(tk, make_stack()).await {
            if attempt > 1 {
                rep.ok(
                    "start-up",
                    format!("registered with the bus on attempt {attempt} (Qt 5 on Wayland misses it at start about half of the time)"),
                );
            }
            return rep;
        }
    }
    let mut rep = Report::new();
    rep.fail(
        "start-up",
        format!("the application never registered with the bus in {attempts} attempts"),
    );
    rep
}

/// `None` when the application did not appear on the bus within a short bound (a start-up race of
/// the toolkit, see [`exercise`]).
async fn exercise_once(tk: Toolkit, stack: Stack) -> Option<Report> {
    let _turn = ONE_AT_A_TIME.lock().await;
    let mut rep = Report::new();
    let c = stack.computer_for(tk, "acme");
    let app = stack.start_toolkit(&c, tk, "tkapp", 0);
    let name = app_name(tk, "tkapp");
    if tk == Toolkit::Qt5 {
        let p = Perception::connect_address(&c.a11y_address().unwrap(), Duration::from_secs(5))
            .await
            .unwrap();
        let end = std::time::Instant::now() + Duration::from_secs(10);
        loop {
            if p.applications()
                .await
                .unwrap()
                .iter()
                .any(|a| a.name == name)
            {
                break;
            }
            if std::time::Instant::now() >= end {
                c.close("test: application did not register");
                return None;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
    let roles = tk.roles();
    let depth = if matches!(tk, Toolkit::Chromium | Toolkit::Electron) {
        30
    } else {
        8
    };
    let mut s = session_depth(&c, &name, true, METHOD_TIMEOUT, depth)
        .await
        .with_active_window(if stack.wm == computer_session::WindowManager::Sway {
            std::sync::Arc::new(computer_session::a11y::SwayActiveWindow::new(
                computer_session::wm::wayland_runtime_dir(&stack.root, c.id()),
            )) as std::sync::Arc<dyn atspi_perception::ActiveWindow>
        } else {
            std::sync::Arc::new(computer_session::a11y::X11ActiveWindow::new(
                c.x11_addr().unwrap(),
            ))
        });
    let mut bridge: Box<dyn atspi_perception::UinputActuator + Send> =
        if stack.wm == computer_session::WindowManager::Sway {
            let socket = computer_session::wm::wayland_runtime_dir(&stack.root, c.id())
                .join(computer_session::wm::WAYLAND_SOCKET);
            Box::new(wayland_action::WaylandBridge::connect_socket(&socket).unwrap())
        } else {
            Box::new(xtest_bridge(&c))
        };

    // 1. Tree snapshot.
    let p = Perception::connect_address(&c.a11y_address().unwrap(), Duration::from_secs(5))
        .await
        .unwrap();
    let obs = observe_until(&mut s, Duration::from_secs(60), "Volume").await;
    let entry = p
        .applications()
        .await
        .unwrap()
        .into_iter()
        .find(|a| a.name == name)
        .unwrap();
    let t = std::time::Instant::now();
    let tree = p.expand(&entry.handle, 14).await.unwrap();
    let took = t.elapsed();
    let mut all = Vec::new();
    flatten(&tree, &mut all);
    let has = |role: &str, nm: &str| all.iter().any(|n| n.role == role && n.name == nm);
    let missing: Vec<String> = [
        (roles.button, "Press Me"),
        (roles.entry, "Name field"),
        (roles.check, "Enable feature"),
        (roles.slider, "Volume"),
    ]
    .iter()
    .filter(|(r, n)| !has(r, n))
    .map(|(r, n)| format!("{r} {n:?}"))
    .collect();
    rep.check(
        "tree snapshot",
        missing.is_empty(),
        format!(
            "{} nodes in {took:?}; missing: {missing:?}; offers {}",
            count(&tree),
            obs.actions.len()
        ),
    );

    // 2. Find by role and name.
    let found = p
        .find_by_name("Press Me", Some(roles.button))
        .await
        .unwrap();
    rep.check(
        "find by role and name",
        found.len() == 1,
        format!("{} match(es)", found.len()),
    );

    // 3. Default action on the button.
    let r = s
        .act(
            &request(&obs, ActionKind::Perform, roles.button, "Press Me", None),
            None,
        )
        .await;
    let obs = match r {
        Ok(resp) => {
            let ok = app.wait_state(Duration::from_secs(5), |v| v["clicks"] == 1);
            rep.check(
                "default action (click)",
                ok,
                format!(
                    "{}; app state {:?}",
                    resp.effect.mechanism,
                    app.state()["clicks"]
                ),
            );
            resp.observation
        }
        Err(e) => {
            rep.fail("default action (click)", format!("{e:?}"));
            s.observe().await.unwrap()
        }
    };

    // 4. Check box and slider through their own interfaces. GTK 4 gives a check button an Action
    //    interface with no actions, so there the keyboard is the way: focus it and press space.
    let gtk4 = tk == Toolkit::Gtk4;
    let has_perform = obs.actions.iter().any(|a| {
        a.kind == ActionKind::Perform && a.role == roles.check && a.label == "Enable feature"
    });
    let obs = if has_perform {
        match s
            .act(
                &request(
                    &obs,
                    ActionKind::Perform,
                    roles.check,
                    "Enable feature",
                    None,
                ),
                None,
            )
            .await
        {
            Ok(resp) => {
                rep.check(
                    "check box (Action)",
                    app.wait_state(Duration::from_secs(5), |v| v["check"] == true),
                    format!("{:?}", app.state()["check"]),
                );
                resp.observation
            }
            Err(e) => {
                rep.fail("check box (Action)", format!("{e:?}"));
                s.observe().await.unwrap()
            }
        }
    } else if gtk4 {
        // GTK 4 gives the check button no actions and reports no widget positions, so neither the
        // accessibility tree nor a pointer can reach it: Focus must be refused, saying why.
        match s
            .act(
                &request(&obs, ActionKind::Focus, roles.check, "Enable feature", None),
                Some(&mut *bridge),
            )
            .await
        {
            Err(e) if format!("{e:?}").contains("no usable geometry") => rep.ok(
                "check box (GTK 4 limit)",
                "no Action and no widget geometry: Focus is refused with that reason",
            ),
            other => rep.fail("check box (GTK 4 limit)", format!("{other:?}")),
        }
        obs
    } else {
        let mut o = obs;
        let mut failed = None;
        for (kind, data) in [
            (ActionKind::Focus, None),
            (ActionKind::Key, Some(json!({"keys": ["space"]}))),
        ] {
            match s
                .act(
                    &request(&o, kind, roles.check, "Enable feature", data),
                    Some(&mut *bridge),
                )
                .await
            {
                Ok(resp) => o = resp.observation,
                Err(e) => {
                    failed = Some(format!("{kind:?}: {e:?}"));
                    o = s.observe().await.unwrap();
                    break;
                }
            }
        }
        match failed {
            None => rep.check(
                "check box (no Action: focus + space)",
                app.wait_state(Duration::from_secs(5), |v| v["check"] == true),
                format!("{:?}", app.state()["check"]),
            ),
            Some(e) => rep.fail("check box (no Action: focus + space)", e),
        }
        o
    };
    let obs = match s
        .act(
            &request(
                &obs,
                ActionKind::Select,
                roles.slider,
                "Volume",
                Some(json!({"value": 42.0})),
            ),
            None,
        )
        .await
    {
        Ok(resp) => {
            rep.check(
                "slider (Value)",
                app.wait_state(Duration::from_secs(5), |v| v["slider"] == 42.0),
                format!("{:?}", app.state()["slider"]),
            );
            resp.observation
        }
        Err(e) => {
            rep.fail("slider (Value)", format!("{e:?}"));
            s.observe().await.unwrap()
        }
    };

    // 5. Keyboard focus, then text typed through XTEST.
    let obs = match s
        .act(
            &request(&obs, ActionKind::Focus, roles.entry, "Name field", None),
            Some(&mut *bridge),
        )
        .await
    {
        Ok(resp) => {
            let focused = resp
                .observation
                .actions
                .iter()
                .any(|a| a.label == "Name field" && a.states.iter().any(|st| st == "focused"));
            rep.check("focus", focused, "the entry reports `focused` after Focus");
            resp.observation
        }
        Err(e) if gtk4 && format!("{e:?}").contains("no usable geometry") => {
            rep.ok(
                "focus (GTK 4 limit)",
                "grab_focus is NotSupported and widgets report no position: refused with that reason",
            );
            s.observe().await.unwrap()
        }
        Err(e) => {
            rep.fail("focus", format!("{e:?}"));
            s.observe().await.unwrap()
        }
    };
    let mut obs = obs;
    let mut typed_ok = !gtk4;
    for k in ["a", "b", "c"] {
        if gtk4 {
            break;
        }
        match s
            .act(
                &request(
                    &obs,
                    ActionKind::Key,
                    roles.entry,
                    "Name field",
                    Some(json!({"keys": [k]})),
                ),
                Some(&mut *bridge),
            )
            .await
        {
            Ok(resp) => obs = resp.observation,
            Err(e) => {
                rep.fail("text via XTEST", format!("key {k}: {e:?}"));
                typed_ok = false;
                break;
            }
        }
    }
    if typed_ok {
        rep.check(
            "text via XTEST",
            app.wait_state(Duration::from_secs(5), |v| v["entry"] == "abc"),
            format!("the application holds {:?}", app.state()["entry"]),
        );
    }

    // 6. Text through EditableText; the tree reports what the application holds. A toolkit whose
    //    entry has no EditableText (Chromium and Electron expose a Text-only entry) is typed
    //    into through XTEST above, which is the supported path there.
    let obs = s.observe().await.unwrap();
    let has_fill = obs
        .actions
        .iter()
        .any(|a| a.kind == ActionKind::Fill && a.label == "Name field" && a.supported);
    if !has_fill {
        rep.check(
            "text via EditableText",
            matches!(tk, Toolkit::Chromium | Toolkit::Electron),
            "no EditableText on this toolkit's entry; XTEST typing above is the path",
        );
    } else {
        match s
            .act(
                &request(
                    &obs,
                    ActionKind::Fill,
                    roles.entry,
                    "Name field",
                    Some(json!({"text": "hello"})),
                ),
                None,
            )
            .await
        {
            Ok(resp) => {
                let held = app.wait_state(Duration::from_secs(5), |v| v["entry"] == "hello");
                let after = s.observe().await.unwrap();
                let seen = after
                    .actions
                    .iter()
                    .find(|a| a.kind == ActionKind::Fill && a.label == "Name field")
                    .and_then(|a| a.value.clone());
                rep.check(
                    "text via EditableText",
                    held && seen.as_deref() == Some("hello"),
                    format!(
                        "{}; application {:?}; tree {:?}",
                        resp.effect.mechanism,
                        app.state()["entry"],
                        seen
                    ),
                );
            }
            Err(e) => rep.fail("text via EditableText", format!("{e:?}")),
        }
    }

    // 7. Stability: the button keeps its address and its old handle re-resolves after the
    //    application changed; the status label whose text changed is refused as stale.
    let first = {
        let mut v = Vec::new();
        flatten(&p.expand(&entry.handle, 14).await.unwrap(), &mut v);
        v
    };
    let button = first
        .iter()
        .find(|n| n.role == roles.button && n.name == "Press Me")
        .cloned();
    let status = first.iter().find(|n| n.name == "clicks: 1").cloned();
    let fresh = s.observe().await.unwrap();
    let _ = s
        .act(
            &request(&fresh, ActionKind::Perform, roles.button, "Press Me", None),
            None,
        )
        .await;
    app.wait_state(Duration::from_secs(5), |v| v["clicks"] == 2);
    let second = {
        let mut v = Vec::new();
        flatten(&p.expand(&entry.handle, 14).await.unwrap(), &mut v);
        v
    };
    match (button, status) {
        (Some(b1), Some(l1)) => {
            let b2 = second
                .iter()
                .find(|n| n.role == roles.button && n.name == "Press Me");
            let same_addr = b2.is_some_and(|b2| {
                (&b1.r#ref.bus_name, &b1.r#ref.object_path)
                    == (&b2.r#ref.bus_name, &b2.r#ref.object_path)
            });
            let button_ok = p.resolve_for_action(&b1.handle).await.is_ok();
            let label_refused = p.resolve_for_action(&l1.handle).await.is_err();
            rep.check(
                "stability across updates",
                same_addr && button_ok && label_refused && first.len() == second.len(),
                format!(
                    "same address {same_addr}; old button handle resolves {button_ok}; changed label refused {label_refused}; nodes {} -> {}",
                    first.len(),
                    second.len()
                ),
            );
        }
        _ => rep.fail(
            "stability across updates",
            "the button or the status label was not in the tree",
        ),
    }

    c.close("test");
    Some(rep)
}

macro_rules! toolkit_test {
    ($fn_name:ident, $tk:expr) => {
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn $fn_name() {
            if let Err(why) = $tk.available() {
                eprintln!("SKIPPED: {why}");
                return;
            }
            let rep = exercise($tk, Stack::with_wm).await;
            rep.print(&format!("{} on X11 + Openbox", $tk.name()));
            let failures = rep.failures();
            assert!(failures.is_empty(), "{}: {failures:#?}", $tk.name());
        }
    };
}

macro_rules! wayland_test {
    ($fn_name:ident, $tk:expr) => {
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn $fn_name() {
            if let Err(why) = $tk.available() {
                eprintln!("SKIPPED: {why}");
                return;
            }
            if !std::path::Path::new("/usr/bin/sway").is_file() {
                eprintln!("SKIPPED: sway is not installed");
                return;
            }
            let rep = exercise($tk, Stack::with_sway).await;
            rep.print(&format!("{} on Wayland + Sway", $tk.name()));
            let failures = rep.failures();
            assert!(failures.is_empty(), "{}: {failures:#?}", $tk.name());
        }
    };
}

toolkit_test!(gtk3_full_scenario, Toolkit::Gtk3);
toolkit_test!(gtk4_full_scenario, Toolkit::Gtk4);
toolkit_test!(qt5_full_scenario, Toolkit::Qt5);
toolkit_test!(qt6_full_scenario, Toolkit::Qt6);
toolkit_test!(chromium_full_scenario, Toolkit::Chromium);
toolkit_test!(electron_full_scenario, Toolkit::Electron);

wayland_test!(gtk3_wayland_scenario, Toolkit::Gtk3);
wayland_test!(gtk4_wayland_scenario, Toolkit::Gtk4);
wayland_test!(qt5_wayland_scenario, Toolkit::Qt5);
wayland_test!(qt6_wayland_scenario, Toolkit::Qt6);
wayland_test!(chromium_wayland_scenario, Toolkit::Chromium);
wayland_test!(electron_wayland_scenario, Toolkit::Electron);

#[test]
fn every_toolkit_has_a_distinct_name() {
    let names: std::collections::HashSet<_> = ALL.iter().map(|t| t.name()).collect();
    assert_eq!(names.len(), ALL.len());
}
