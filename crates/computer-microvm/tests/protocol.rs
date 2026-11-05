#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The guest agent as a hostile peer sees it: an in-process agent (real Xvfb) on a unix socket and
//! raw protocol clients that break every rule they can.

mod support;

use computer_display::Rect;
use computer_microvm::guest::config::CONFIG_VERSION;
use computer_microvm::guest::{Agent, AgentOptions, ExitMode, GuestConfig};
use computer_microvm::proto::*;
use computer_microvm::stream::UnixListenerAdapter;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

const KEY: [u8; KEY_LEN] = [7; KEY_LEN];

struct Fixture {
    _dir: tempfile::TempDir,
    sock: PathBuf,
    agent: Arc<Agent>,
    server: Option<std::thread::JoinHandle<()>>,
}

fn fixture_with(tweak: impl FnOnce(&mut AgentOptions)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let net = dir.path().join("net");
    std::fs::create_dir_all(net.join("lo")).unwrap();
    let cfg = GuestConfig {
        v: CONFIG_VERSION,
        key: to_hex(&KEY),
        width: 640,
        height: 480,
        port: 10240,
        uid: 1000,
        gid: 1000,
        network: false,
        scratch_noexec: true,
        exit: ExitMode::Poweroff,
    };
    let mut o = AgentOptions {
        run_dir: dir.path().join("run"),
        socket_dir: PathBuf::from("/tmp/.X11-unix"),
        xvfb: PathBuf::from("Xvfb"),
        home: dir.path().join("home"),
        tmp: dir.path().join("tmp"),
        drop_to: None,
        require_host_cid: false,
        net_dir: net,
        shim_exe: PathBuf::from(support::AGENT),
        reap_orphans: false,
        can_power_off: true,
        max_conns: 6,
        display_range: 1000..=59000,
        start_parked: false,
    };
    tweak(&mut o);
    let agent = Agent::start(cfg, o).unwrap();
    let sock = dir.path().join("agent.sock");
    let listener = UnixListenerAdapter::bind(&sock).unwrap();
    let a = agent.clone();
    let server = std::thread::spawn(move || a.serve(&listener));
    Fixture {
        _dir: dir,
        sock,
        agent,
        server: Some(server),
    }
}

fn fixture() -> Fixture {
    fixture_with(|_| {})
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.agent.request_shutdown();
        if let Some(s) = self.server.take() {
            let _ = s.join();
        }
    }
}

fn connect(f: &Fixture) -> UnixStream {
    let s = UnixStream::connect(&f.sock).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.set_write_timeout(Some(Duration::from_secs(10))).unwrap();
    s
}

/// A fully authenticated connection in `role`.
fn open(f: &Fixture, role: Role) -> UnixStream {
    let mut s = connect(f);
    let nh = [1u8; NONCE_LEN];
    write_msg(
        &mut s,
        &Msg::Hello {
            version: VERSION,
            role,
            nonce: nh,
        },
    )
    .unwrap();
    let Msg::HelloAck {
        nonce: ng,
        mac,
        caps,
        width,
        height,
        ..
    } = read_msg(&mut s).unwrap()
    else {
        panic!("no HelloAck")
    };
    assert_eq!((width, height), (640, 480));
    assert!(caps.has(Caps::DISPLAY | Caps::INPUT | Caps::EXEC | Caps::NO_NETWORK | Caps::SHUTDOWN));
    assert!(
        !caps.has(Caps::WORKLOAD_UNPRIVILEGED),
        "no user switch was configured, and the agent says so"
    );
    assert!(
        macs_equal(&mac, &guest_mac(&KEY, role, &nh, &ng)),
        "the agent proves the key"
    );
    write_msg(
        &mut s,
        &Msg::Auth {
            mac: host_mac(&KEY, role, &nh, &ng),
        },
    )
    .unwrap();
    assert_eq!(read_msg(&mut s).unwrap(), Msg::AuthOk);
    s
}

fn expect_error(s: &mut UnixStream, code: ErrorCode) {
    match read_msg(s) {
        Ok(Msg::Error { code: c, .. }) => assert_eq!(c, code),
        other => panic!("expected {code:?}, got {other:?}"),
    }
}

fn is_closed(s: &mut UnixStream) -> bool {
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut b = [0u8; 1];
    matches!(s.read(&mut b), Ok(0) | Err(_))
}

#[test]
fn a_wrong_key_is_refused_and_the_connection_ends() {
    let f = fixture();
    let mut s = connect(&f);
    let nh = [2u8; NONCE_LEN];
    write_msg(
        &mut s,
        &Msg::Hello {
            version: VERSION,
            role: Role::Control,
            nonce: nh,
        },
    )
    .unwrap();
    let Msg::HelloAck { nonce: ng, .. } = read_msg(&mut s).unwrap() else {
        panic!()
    };
    write_msg(
        &mut s,
        &Msg::Auth {
            mac: host_mac(&[9; KEY_LEN], Role::Control, &nh, &ng),
        },
    )
    .unwrap();
    expect_error(&mut s, ErrorCode::Auth);
    assert!(is_closed(&mut s));
    // The agent is unaffected.
    drop(open(&f, Role::Control));
}

#[test]
fn a_mac_for_another_role_or_the_guests_own_mac_does_not_authenticate() {
    let f = fixture();
    for reflect in [false, true] {
        let mut s = connect(&f);
        let nh = [3u8; NONCE_LEN];
        write_msg(
            &mut s,
            &Msg::Hello {
                version: VERSION,
                role: Role::Control,
                nonce: nh,
            },
        )
        .unwrap();
        let Msg::HelloAck { nonce: ng, mac, .. } = read_msg(&mut s).unwrap() else {
            panic!()
        };
        let forged = if reflect {
            mac
        } else {
            host_mac(&KEY, Role::Input, &nh, &ng)
        };
        write_msg(&mut s, &Msg::Auth { mac: forged }).unwrap();
        expect_error(&mut s, ErrorCode::Auth);
    }
}

#[test]
fn the_handshake_is_strict() {
    let f = fixture();
    let mut s = connect(&f);
    write_msg(&mut s, &Msg::Status).unwrap();
    expect_error(&mut s, ErrorCode::NotAllowed);
    let mut s = connect(&f);
    write_msg(
        &mut s,
        &Msg::Hello {
            version: 99,
            role: Role::Control,
            nonce: [0; NONCE_LEN],
        },
    )
    .unwrap();
    expect_error(&mut s, ErrorCode::Invalid);
    let mut s = connect(&f);
    let nh = [4u8; NONCE_LEN];
    write_msg(
        &mut s,
        &Msg::Hello {
            version: VERSION,
            role: Role::Control,
            nonce: nh,
        },
    )
    .unwrap();
    let _ = read_msg(&mut s).unwrap();
    write_msg(&mut s, &Msg::Status).unwrap(); // not an Auth
    expect_error(&mut s, ErrorCode::NotAllowed);
}

#[test]
fn every_role_accepts_only_its_own_messages() {
    let f = fixture();
    let rect = Msg::Grab(Rect {
        x: 0,
        y: 0,
        w: 4,
        h: 4,
    });
    let exec = Msg::Exec(ExecRequest {
        program: "/bin/true".into(),
        args: vec![],
        env: vec![],
        limits: WireLimits {
            cpu_seconds: 5,
            address_space_bytes: 1 << 30,
            open_files: 64,
            processes: 64,
            file_size_bytes: 1 << 20,
        },
    });
    let cases: Vec<(Role, Msg)> = vec![
        (Role::Frames, exec.clone()),
        (
            Role::Frames,
            Msg::Key {
                down: true,
                keysym: 0x61,
            },
        ),
        (Role::Frames, Msg::Shutdown),
        (Role::Input, rect.clone()),
        (Role::Input, exec.clone()),
        (Role::Input, Msg::Status),
        (Role::Control, rect.clone()),
        (
            Role::Control,
            Msg::Key {
                down: true,
                keysym: 1,
            },
        ),
        (Role::Heartbeat, Msg::Status),
        (Role::Heartbeat, exec),
        (Role::Heartbeat, Msg::Shutdown),
        (Role::Control, Msg::Ping { seq: 1 }),
        (
            Role::Control,
            Msg::Pong {
                seq: 1,
                display_up: true,
            },
        ),
        (Role::Control, Msg::AuthOk),
    ];
    for (role, msg) in cases {
        let mut s = open(&f, role);
        write_msg(&mut s, &msg).unwrap();
        expect_error(&mut s, ErrorCode::NotAllowed);
        assert!(is_closed(&mut s), "{role:?} {msg:?}");
    }
    assert!(
        !f.agent.is_stopping(),
        "no role could shut the agent down except Control"
    );
}

#[test]
fn grabs_are_bounded_by_the_screen_and_by_the_message_size() {
    let f = fixture();
    let mut s = open(&f, Role::Frames);
    write_msg(&mut s, &Msg::Size).unwrap();
    assert_eq!(
        read_msg(&mut s).unwrap(),
        Msg::SizeReply {
            width: 640,
            height: 480
        }
    );
    for bad in [
        Rect {
            x: 0,
            y: 0,
            w: 0,
            h: 5,
        },
        Rect {
            x: 600,
            y: 0,
            w: 100,
            h: 10,
        },
        Rect {
            x: 0,
            y: 470,
            w: 10,
            h: 20,
        },
        Rect {
            x: 65535,
            y: 65535,
            w: 65535,
            h: 65535,
        },
        Rect {
            x: 0,
            y: 0,
            w: 640,
            h: 480,
        }, // 1.2 MB > one message
    ] {
        write_msg(&mut s, &Msg::Grab(bad)).unwrap();
        expect_error_keep(&mut s, ErrorCode::Invalid);
    }
    // The connection survives refusals and still serves a good request.
    let good = Rect {
        x: 0,
        y: 0,
        w: 64,
        h: 64,
    };
    write_msg(&mut s, &Msg::Grab(good)).unwrap();
    match read_msg(&mut s).unwrap() {
        Msg::Pixels { rect, data } => {
            assert_eq!(rect, good);
            assert_eq!(data.len(), 64 * 64 * 4);
        }
        m => panic!("{m:?}"),
    }
    write_msg(&mut s, &Msg::Damage).unwrap();
    assert!(matches!(read_msg(&mut s).unwrap(), Msg::DamageReply(_)));
}

fn expect_error_keep(s: &mut UnixStream, code: ErrorCode) {
    expect_error(s, code);
}

#[test]
fn garbage_and_oversized_frames_end_the_connection_not_the_agent() {
    let f = fixture();
    for payload in [
        vec![0xffu8; 64],
        (u32::MAX).to_be_bytes().to_vec(),
        ((MAX_FRAME as u32) + 1).to_be_bytes().to_vec(),
        0u32.to_be_bytes().to_vec(),
        vec![0, 0, 0, 5, 250, 1, 2, 3, 4], // unknown type
    ] {
        let mut s = connect(&f);
        let _ = s.write_all(&payload);
        assert!(is_closed(&mut s) || matches!(read_msg(&mut s), Ok(Msg::Error { .. }) | Err(_)));
    }
    let mut s = open(&f, Role::Control);
    write_msg(&mut s, &Msg::Status).unwrap();
    assert!(
        matches!(read_msg(&mut s).unwrap(), Msg::StatusReply(_)),
        "still serving"
    );
}

#[test]
fn a_flood_of_connections_is_capped_and_recovers() {
    let f = fixture(); // max 6
    let silent: Vec<UnixStream> = (0..20).map(|_| connect(&f)).collect();
    std::thread::sleep(Duration::from_millis(300));
    // Count how many of them are still open: at most the cap.
    let mut open_count = 0;
    for mut s in silent {
        s.set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let mut b = [0u8; 1];
        match s.read(&mut b) {
            Ok(0) => {}
            _ => open_count += 1,
        }
    }
    assert!(open_count <= 6, "{open_count} stayed open");
    // After they are gone a legitimate client is served again.
    let t = Instant::now();
    loop {
        let mut s = connect(&f);
        let nh = [5u8; NONCE_LEN];
        write_msg(
            &mut s,
            &Msg::Hello {
                version: VERSION,
                role: Role::Control,
                nonce: nh,
            },
        )
        .unwrap();
        if matches!(read_msg(&mut s), Ok(Msg::HelloAck { .. })) {
            break;
        }
        assert!(
            t.elapsed() < Duration::from_secs(10),
            "the agent never recovered"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn role_connection_limits_are_enforced_after_authentication() {
    let f = fixture_with(|o| o.max_conns = 32);
    let a = open(&f, Role::Control);
    let b = open(&f, Role::Control);
    // Third control connection: authenticates, then is refused with Limit.
    let mut s = connect(&f);
    let nh = [6u8; NONCE_LEN];
    write_msg(
        &mut s,
        &Msg::Hello {
            version: VERSION,
            role: Role::Control,
            nonce: nh,
        },
    )
    .unwrap();
    let Msg::HelloAck { nonce: ng, .. } = read_msg(&mut s).unwrap() else {
        panic!()
    };
    write_msg(
        &mut s,
        &Msg::Auth {
            mac: host_mac(&KEY, Role::Control, &nh, &ng),
        },
    )
    .unwrap();
    expect_error(&mut s, ErrorCode::Limit);
    drop((a, b));
}

#[test]
fn a_silent_client_is_dropped_after_the_handshake_deadline() {
    let f = fixture();
    let mut s = connect(&f);
    let t = Instant::now();
    s.set_read_timeout(Some(Duration::from_secs(15))).unwrap();
    let mut b = [0u8; 1];
    assert!(matches!(s.read(&mut b), Ok(0) | Err(_)));
    assert!(t.elapsed() < Duration::from_secs(10), "{:?}", t.elapsed());
    assert!(
        t.elapsed() >= Duration::from_secs(4),
        "not dropped early: {:?}",
        t.elapsed()
    );
}

#[test]
fn the_agent_validates_exec_again_and_reports_workload_exits() {
    let f = fixture();
    let mut s = open(&f, Role::Control);
    let limits = WireLimits {
        cpu_seconds: 5,
        address_space_bytes: 1 << 30,
        open_files: 64,
        processes: 64,
        file_size_bytes: 1 << 20,
    };
    for (program, env) in [
        ("relative", vec![]),
        (
            "/bin/true",
            vec![("LD_PRELOAD".to_string(), "/tmp/x".to_string())],
        ),
        ("/bin/true", vec![("DISPLAY".to_string(), ":0".to_string())]),
    ] {
        write_msg(
            &mut s,
            &Msg::Exec(ExecRequest {
                program: program.into(),
                args: vec![],
                env,
                limits,
            }),
        )
        .unwrap();
        expect_error(&mut s, ErrorCode::Invalid);
    }
    let run = |s: &mut UnixStream, program: &str, args: &[&str]| -> u32 {
        write_msg(
            s,
            &Msg::Exec(ExecRequest {
                program: program.into(),
                args: args.iter().map(ToString::to_string).collect(),
                env: vec![],
                limits,
            }),
        )
        .unwrap();
        match read_msg(s).unwrap() {
            Msg::ExecOk { id } => id,
            m => panic!("{m:?}"),
        }
    };
    let ok = run(&mut s, "/bin/sh", &["-c", "exit 3"]);
    let missing = run(&mut s, "/nonexistent/program", &[]);
    let killed = run(&mut s, "/bin/sh", &["-c", "kill -9 $$"]);
    let t = Instant::now();
    loop {
        write_msg(&mut s, &Msg::Status).unwrap();
        let Msg::StatusReply(st) = read_msg(&mut s).unwrap() else {
            panic!()
        };
        assert!(st.display_up);
        let code = |id: u32| {
            st.workloads
                .iter()
                .find(|w| w.id == id)
                .and_then(|w| w.exit_code)
        };
        if code(ok).is_some() && code(missing).is_some() && code(killed).is_some() {
            assert_eq!(code(ok), Some(3));
            assert_eq!(
                code(missing),
                Some(127),
                "the shim could not exec the program"
            );
            assert_eq!(code(killed), Some(128 + 9));
            break;
        }
        assert!(t.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn shutdown_stops_workloads_connections_and_the_display() {
    let mut f = fixture();
    let mut ctl = open(&f, Role::Control);
    let mut idle = open(&f, Role::Input);
    let limits = WireLimits {
        cpu_seconds: 100,
        address_space_bytes: 1 << 30,
        open_files: 64,
        processes: 64,
        file_size_bytes: 1 << 20,
    };
    write_msg(
        &mut ctl,
        &Msg::Exec(ExecRequest {
            program: "/bin/sleep".into(),
            args: vec!["307".into()],
            env: vec![],
            limits,
        }),
    )
    .unwrap();
    assert!(matches!(read_msg(&mut ctl).unwrap(), Msg::ExecOk { .. }));
    write_msg(&mut ctl, &Msg::Shutdown).unwrap();
    assert_eq!(read_msg(&mut ctl).unwrap(), Msg::ShutdownAck);
    f.server.take().unwrap().join().unwrap();
    assert!(f.agent.is_stopping());
    assert!(
        is_closed(&mut idle),
        "other connections are closed on shutdown"
    );
    assert!(
        UnixStream::connect(&f.sock).is_err() || {
            let mut s = connect(&f);
            is_closed(&mut s)
        }
    );
    let sleepers = support::pids_with("sleep 307");
    assert!(sleepers.is_empty(), "{sleepers:?}");
}

#[test]
fn a_peer_that_is_not_the_host_is_refused_when_the_context_id_is_checked() {
    // Over a unix socket the peer has no context id; with the check on, it must not be served.
    let f = fixture_with(|o| o.require_host_cid = true);
    let mut s = connect(&f);
    let _ = write_msg(
        &mut s,
        &Msg::Hello {
            version: VERSION,
            role: Role::Control,
            nonce: [0; NONCE_LEN],
        },
    );
    assert!(is_closed(&mut s));
}

#[test]
fn the_agent_refuses_to_start_when_the_guest_has_a_network_device_it_was_told_not_to_have() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("net/eth0")).unwrap();
    std::fs::create_dir_all(dir.path().join("net/lo")).unwrap();
    let cfg = GuestConfig {
        v: CONFIG_VERSION,
        key: to_hex(&KEY),
        width: 640,
        height: 480,
        port: 1024,
        uid: 1000,
        gid: 1000,
        network: false,
        scratch_noexec: true,
        exit: ExitMode::Reset,
    };
    let o = AgentOptions {
        run_dir: dir.path().join("run"),
        socket_dir: PathBuf::from("/tmp/.X11-unix"),
        xvfb: PathBuf::from("Xvfb"),
        home: dir.path().join("home"),
        tmp: dir.path().join("tmp"),
        drop_to: None,
        require_host_cid: false,
        net_dir: dir.path().join("net"),
        shim_exe: PathBuf::from(support::AGENT),
        reap_orphans: false,
        can_power_off: true,
        max_conns: 4,
        display_range: 1000..=59000,
        start_parked: false,
    };
    let e = Agent::start(cfg.clone(), o.clone()).err().unwrap();
    assert!(e.to_string().contains("promised no network device"), "{e}");
    // Opt-in network mode: allowed, and the capability is then not claimed.
    let mut with_net = cfg;
    with_net.network = true;
    let agent = Agent::start(with_net, o).unwrap();
    assert!(!agent.caps().has(Caps::NO_NETWORK));
    agent.terminate();
    // A missing directory cannot be checked, which is not a pass.
    assert!(!computer_microvm::guest::only_loopback(
        &dir.path().join("does-not-exist")
    ));
}
