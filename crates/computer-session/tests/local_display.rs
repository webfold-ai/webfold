#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Settings against a real Xvfb through the local backend: the screen really changes, the
//! resolution reaches the X resources and the environment of workloads started afterwards, and a
//! cgroup-less host says so instead of pretending.

use computer_display::FrameSource;
use computer_session::*;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::ConnectionExt as _;

fn setup() -> (ComputerManager, tempfile::TempDir) {
    let base = tempfile::tempdir().unwrap();
    let backend = LocalXvfbBackend::new(LocalConfig::new(base.path().join("sessions"))).unwrap();
    (
        ComputerManager::new(Arc::new(backend), ManagerLimits::default()),
        base,
    )
}

fn tenant() -> TenantId {
    TenantId::new("acme").unwrap()
}

fn patch(v: Value) -> SettingsPatch {
    SettingsPatch::from_json(&v).unwrap()
}

fn token(c: &Computer, scope: Scope) -> Verified {
    let t = c.mint_token(scope, Duration::from_secs(600)).unwrap();
    c.authenticate(&t.token, &[scope]).unwrap()
}

fn geometry(c: &Computer) -> (u16, u16) {
    let mut f = c.frame_source().unwrap();
    f.size().unwrap()
}

fn spec() -> ComputerSpec {
    ComputerSpec {
        width: 640,
        height: 480,
        settings: patch(json!({"display": {"max_width": 1920, "max_height": 1920}})),
        hardening: Hardening {
            landlock: LandlockMode::Off,
            ..Hardening::default()
        },
        ..ComputerSpec::default()
    }
}

#[test]
fn the_screen_really_changes_and_viewers_see_the_new_geometry() {
    let (mgr, _base) = setup();
    let c = mgr.create(&tenant(), &spec(), None).unwrap();
    assert_eq!(geometry(&c), (640, 480));
    let op = token(&c, Scope::Operator);
    for (preset, want) in [
        ("phone-portrait", (390, 844)),
        ("phone-landscape", (844, 390)),
        ("tablet", (1180, 820)),
        ("desktop-1080p", (1920, 1080)),
    ] {
        // The rate limit is generous by default (6 in a burst); wait for tokens between rounds.
        c.apply_settings(&op, &patch(json!({"display": {"preset": preset}})))
            .unwrap();
        assert_eq!(geometry(&c), want, "{preset}");
        assert_eq!(c.size(), want);
        assert_eq!(c.status().size, want);
    }
    // Rotation turns the sides.
    c.apply_settings(&op, &patch(json!({"display": {"rotation": 90}})))
        .unwrap();
    assert_eq!(geometry(&c), (1080, 1920));
    c.apply_settings(&op, &patch(json!({"display": {"rotation": 0}})))
        .unwrap();
    assert_eq!(geometry(&c), (1920, 1080));
    // The allocation is the ceiling, and the display backend is not asked beyond it.
    let e = c
        .apply_settings(&op, &patch(json!({"display": {"width": 2000}})))
        .unwrap_err();
    assert!(matches!(e, ApplyError::Settings(s) if s.field == "display.width"));
    assert_eq!(geometry(&c), (1920, 1080));
}

#[test]
fn the_resolution_reaches_the_x_resources_and_new_workloads_but_not_running_ones() {
    let (mgr, base) = setup();
    let c = mgr.create(&tenant(), &spec(), None).unwrap();
    let dump = |c: &Computer, name: &str| -> HashMap<String, String> {
        c.exec(&WorkloadSpec::new(
            "/bin/sh",
            &[
                "-c",
                &format!("env > $HOME/{name}.txt; echo done >> $HOME/{name}.txt"),
            ],
        ))
        .unwrap();
        let dir: PathBuf = std::fs::read_dir(base.path().join("sessions"))
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let path = dir.join(format!("home/{name}.txt"));
        let end = Instant::now() + Duration::from_secs(10);
        while !std::fs::read_to_string(&path).is_ok_and(|s| s.lines().any(|l| l == "done")) {
            assert!(Instant::now() < end, "workload did not finish");
            std::thread::sleep(Duration::from_millis(20));
        }
        std::fs::read_to_string(&path)
            .unwrap()
            .lines()
            .filter_map(|l| {
                l.split_once('=')
                    .map(|(k, v)| (k.to_string(), v.to_string()))
            })
            .collect()
    };
    // At the standard resolution the environment is left alone.
    let before = dump(&c, "before");
    assert!(!before.contains_key("GDK_SCALE") && !before.contains_key("QT_SCALE_FACTOR"));
    let op = token(&c, Scope::Operator);
    c.apply_settings(&op, &patch(json!({"display": {"scale_percent": 200}})))
        .unwrap();
    assert_eq!(c.settings().display.dpi, 192);
    // X: Xft.dpi on the root window and the physical size RandR reports.
    let (conn, sn) = c.x11_addr().unwrap().connect().unwrap();
    let screen = &conn.setup().roots[sn];
    let root = screen.root;
    let atom = conn
        .intern_atom(false, b"RESOURCE_MANAGER")
        .unwrap()
        .reply()
        .unwrap()
        .atom;
    let p = conn
        .get_property(
            false,
            root,
            atom,
            x11rb::protocol::xproto::AtomEnum::STRING,
            0,
            4096,
        )
        .unwrap()
        .reply()
        .unwrap();
    let rm = String::from_utf8(p.value).unwrap();
    assert!(rm.contains("Xft.dpi:\t192"), "{rm:?}");
    // Whole millimetres: within a couple of dpi.
    let got = computer_display::x11::dpi_for(640, u32::from(screen.width_in_millimeters));
    assert!(got.abs_diff(192) <= 2, "{got} dpi");
    // A workload started now gets the scale; the one that ran before keeps what it had.
    let after = dump(&c, "after");
    assert_eq!(after.get("GDK_SCALE").map(String::as_str), Some("2"));
    assert_eq!(
        after.get("GDK_DPI_SCALE").map(String::as_str),
        Some("1.000")
    );
    assert_eq!(
        after.get("QT_SCALE_FACTOR").map(String::as_str),
        Some("2.000")
    );
    assert_eq!(after.get("QT_FONT_DPI").map(String::as_str), Some("192"));
    assert!(!before.contains_key("GDK_SCALE"));
    // 144 dpi is 1.5x: GTK rounds to 2 and compensates with a fractional text scale.
    c.apply_settings(&op, &patch(json!({"display": {"dpi": 144}})))
        .unwrap();
    let mid = dump(&c, "mid");
    assert_eq!(mid.get("GDK_SCALE").map(String::as_str), Some("2"));
    assert_eq!(mid.get("GDK_DPI_SCALE").map(String::as_str), Some("0.750"));
    assert_eq!(
        mid.get("QT_SCALE_FACTOR").map(String::as_str),
        Some("1.500")
    );
    // Back to 96 removes the variables again.
    c.apply_settings(&op, &patch(json!({"display": {"dpi": 96}})))
        .unwrap();
    assert!(!dump(&c, "last").contains_key("GDK_SCALE"));
}

#[test]
fn a_host_without_a_delegated_cgroup_refuses_a_new_limit_by_name() {
    // This sandbox has no delegated cgroup for the gateway user; the limit cannot be honoured, and
    // saying so is the point. (On a host that delegates one the call succeeds, so both are right.)
    let (mgr, _base) = setup();
    let c = mgr.create(&tenant(), &spec(), None).unwrap();
    let op = token(&c, Scope::Operator);
    let r = c.apply_settings(&op, &patch(json!({"limits": {"pids_max": 100}})));
    match r {
        Ok(_) => assert_eq!(c.settings().limits.pids_max, Some(100)),
        Err(ApplyError::Settings(e)) => {
            assert_eq!(
                (e.field.as_str(), e.code),
                ("limits.pids_max", SettingsCode::Unsupported)
            );
            assert_eq!(c.settings().limits.pids_max, Some(2048));
        }
        Err(other) => panic!("{other:?}"),
    }
}

#[test]
fn a_computer_created_with_a_bad_settings_patch_is_not_started() {
    let (mgr, base) = setup();
    for bad in [
        json!({"display": {"max_pixels": 30_000}}),
        json!({"limits": {"takeover_idle_timeout_secs": 3000}}),
    ] {
        let mut s = spec();
        s.settings = patch(bad.clone());
        let e = mgr.create(&tenant(), &s, None).unwrap_err();
        assert!(e.to_string().contains("settings"), "{bad}: {e}");
    }
    assert_eq!(mgr.live(), 0);
    let left = std::fs::read_dir(base.path().join("sessions"))
        .unwrap()
        .count();
    assert_eq!(left, 0, "no session directory left behind");
}
