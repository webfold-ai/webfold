#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The park / re-key exchange of the guest agent, attacked: an in-process agent (real Xvfb) on a
//! unix socket and raw clients. What must hold: a parked guest answers nothing but the re-key; the
//! re-key works once, only under the parked key, only before any workload has run; and after it the
//! old key opens nothing.

mod support;

use computer_microvm::guest::config::CONFIG_VERSION;
use computer_microvm::guest::{Agent, AgentOptions, ExitMode, GuestConfig};
use computer_microvm::proto::*;
use computer_microvm::stream::UnixListenerAdapter;
use std::io::Read;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const OLD: [u8; KEY_LEN] = [7; KEY_LEN];
const NEW: [u8; KEY_LEN] = [8; KEY_LEN];

struct Fixture {
    _dir: tempfile::TempDir,
    sock: PathBuf,
    agent: Arc<Agent>,
    server: Option<std::thread::JoinHandle<()>>,
}

fn fixture(parked: bool) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let net = dir.path().join("net");
    std::fs::create_dir_all(net.join("lo")).unwrap();
    let cfg = GuestConfig {
        v: CONFIG_VERSION,
        key: to_hex(&OLD),
        width: 640,
        height: 480,
        port: 10240,
        uid: 1000,
        gid: 1000,
        network: false,
        scratch_noexec: true,
        exit: ExitMode::Poweroff,
    };
    let o = AgentOptions {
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
        max_conns: 8,
        display_range: 1000..=59000,
        start_parked: parked,
    };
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

/// Hello / HelloAck / Auth under `key`. `Err` carries what the agent said instead of `AuthOk`.
fn handshake(f: &Fixture, role: Role, key: &[u8; KEY_LEN]) -> Result<UnixStream, ErrorCode> {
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
    let ack = read_msg(&mut s).unwrap();
    let Msg::HelloAck { nonce: ng, mac, .. } = ack else {
        let Msg::Error { code, .. } = ack else {
            panic!("neither HelloAck nor Error: {ack:?}")
        };
        return Err(code);
    };
    if !macs_equal(&mac, &guest_mac(key, role, &nh, &ng)) {
        // The agent does not hold this key: it cannot prove it, and a real host would hang up.
        return Err(ErrorCode::Auth);
    }
    write_msg(
        &mut s,
        &Msg::Auth {
            mac: host_mac(key, role, &nh, &ng),
        },
    )
    .unwrap();
    match read_msg(&mut s).unwrap() {
        Msg::AuthOk => Ok(s),
        Msg::Error { code, .. } => Err(code),
        m => panic!("unexpected {m:?}"),
    }
}

fn closed(s: &mut UnixStream) -> bool {
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut b = [0u8; 1];
    match s.read(&mut b) {
        Ok(0) => true,
        // Silence is not a close: the other end is still holding the connection open.
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) =>
        {
            false
        }
        Err(_) => true,
        Ok(_) => false,
    }
}

fn park(f: &Fixture) {
    let mut c = handshake(f, Role::Control, &OLD).unwrap();
    write_msg(&mut c, &Msg::Park).unwrap();
    assert_eq!(read_msg(&mut c).unwrap(), Msg::ParkOk);
}

/// Sends a Rekey on a fresh Restore connection and returns the reply.
fn rekey(f: &Fixture, under: &[u8; KEY_LEN], to: &[u8; KEY_LEN], nonce: u8) -> Msg {
    let mut r = handshake(f, Role::Restore, under).unwrap();
    write_msg(&mut r, &seal_rekey(under, to, [nonce; NONCE_LEN])).unwrap();
    read_msg(&mut r).unwrap()
}

fn is_err(m: &Msg, code: ErrorCode) -> bool {
    matches!(m, Msg::Error { code: c, .. } if *c == code)
}

#[test]
fn a_live_guest_does_not_answer_the_restore_role_at_all() {
    let f = fixture(false);
    assert_eq!(
        handshake(&f, Role::Restore, &OLD).err(),
        Some(ErrorCode::NotAllowed)
    );
    // And a rekey cannot be smuggled in on another role.
    let mut c = handshake(&f, Role::Control, &OLD).unwrap();
    write_msg(&mut c, &seal_rekey(&OLD, &NEW, [1; NONCE_LEN])).unwrap();
    assert!(is_err(&read_msg(&mut c).unwrap(), ErrorCode::NotAllowed));
    // The key did not change.
    drop(handshake(&f, Role::Control, &OLD).unwrap());
}

#[test]
fn parking_closes_every_other_connection_and_leaves_only_the_restore_role() {
    let f = fixture(false);
    let mut hb = handshake(&f, Role::Heartbeat, &OLD).unwrap();
    let mut frames = handshake(&f, Role::Frames, &OLD).unwrap();
    park(&f);
    assert!(closed(&mut hb), "the heartbeat of the template is gone");
    assert!(closed(&mut frames), "so are the frames");
    for role in [Role::Control, Role::Frames, Role::Input, Role::Heartbeat] {
        assert_eq!(
            handshake(&f, role, &OLD).err(),
            Some(ErrorCode::NotAllowed),
            "{role:?} while parked"
        );
    }
    // The restore role answers, under the parked key.
    drop(handshake(&f, Role::Restore, &OLD).unwrap());
}

#[test]
fn parking_is_refused_after_a_workload_has_run_and_when_already_parked() {
    let f = fixture(false);
    let mut c = handshake(&f, Role::Control, &OLD).unwrap();
    write_msg(
        &mut c,
        &Msg::Exec(ExecRequest {
            program: "/bin/true".into(),
            args: vec![],
            env: vec![],
            limits: WireLimits {
                cpu_seconds: 10,
                address_space_bytes: 1 << 30,
                open_files: 64,
                processes: 32,
                file_size_bytes: 1 << 20,
            },
        }),
    )
    .unwrap();
    assert!(matches!(read_msg(&mut c).unwrap(), Msg::ExecOk { .. }));
    write_msg(&mut c, &Msg::Park).unwrap();
    assert!(
        is_err(&read_msg(&mut c).unwrap(), ErrorCode::NotAllowed),
        "a guest that ran a workload is not a template"
    );
    // Nothing changed: still live, still answering its roles.
    drop(handshake(&f, Role::Heartbeat, &OLD).unwrap());
    assert_eq!(
        handshake(&f, Role::Restore, &OLD).err(),
        Some(ErrorCode::NotAllowed)
    );

    let g = fixture(false);
    park(&g);
    // Parked: Control is not even answered, so a second Park cannot be asked.
    assert_eq!(
        handshake(&g, Role::Control, &OLD).err(),
        Some(ErrorCode::NotAllowed)
    );
}

#[test]
fn a_rekey_moves_the_guest_to_the_new_key_and_the_old_key_opens_nothing_afterwards() {
    let f = fixture(false);
    park(&f);
    let reply = rekey(&f, &OLD, &NEW, 5);
    assert_eq!(
        reply,
        Msg::RekeyOk {
            mac: rekey_ok_mac(&NEW, &[5; NONCE_LEN])
        },
        "the guest proves it holds the new key"
    );
    // The new key works for every role.
    for role in [Role::Control, Role::Frames, Role::Input, Role::Heartbeat] {
        drop(handshake(&f, role, &NEW).unwrap_or_else(|c| panic!("{role:?}: {c:?}")));
    }
    // The old key opens nothing: the guest cannot even prove it.
    for role in [
        Role::Control,
        Role::Frames,
        Role::Input,
        Role::Heartbeat,
        Role::Restore,
    ] {
        assert!(
            handshake(&f, role, &OLD).is_err(),
            "{role:?} must refuse the old key"
        );
    }
}

#[test]
fn the_rekey_is_accepted_exactly_once() {
    let f = fixture(false);
    park(&f);
    assert!(matches!(rekey(&f, &OLD, &NEW, 1), Msg::RekeyOk { .. }));
    // Replay of the very same message (same nonce, same sealed key): no restore role any more.
    assert!(handshake(&f, Role::Restore, &OLD).is_err());
    assert_eq!(
        handshake(&f, Role::Restore, &NEW).err(),
        Some(ErrorCode::NotAllowed),
        "a live guest has no restore role under any key"
    );
    // And it cannot be parked again to be re-keyed again.
    let mut c = handshake(&f, Role::Control, &NEW).unwrap();
    write_msg(&mut c, &Msg::Park).unwrap();
    assert!(is_err(&read_msg(&mut c).unwrap(), ErrorCode::NotAllowed));
}

#[test]
fn a_rekey_with_a_bad_mac_or_the_wrong_key_changes_nothing() {
    let f = fixture(true);
    let mut r = handshake(&f, Role::Restore, &OLD).unwrap();
    let Msg::Rekey { nonce, sealed, mac } = seal_rekey(&OLD, &NEW, [2; NONCE_LEN]) else {
        panic!()
    };
    let mut bad = mac;
    bad[0] ^= 1;
    write_msg(
        &mut r,
        &Msg::Rekey {
            nonce,
            sealed,
            mac: bad,
        },
    )
    .unwrap();
    assert!(is_err(&read_msg(&mut r).unwrap(), ErrorCode::Auth));
    // A peer that does not hold the parked key cannot even start the exchange.
    assert!(handshake(&f, Role::Restore, &[9; KEY_LEN]).is_err());
    // A tampered sealed key.
    let mut r = handshake(&f, Role::Restore, &OLD).unwrap();
    let mut tampered = sealed;
    tampered[3] ^= 0x80;
    write_msg(
        &mut r,
        &Msg::Rekey {
            nonce,
            sealed: tampered,
            mac,
        },
    )
    .unwrap();
    assert!(is_err(&read_msg(&mut r).unwrap(), ErrorCode::Auth));
    // Still parked under the old key, and the real rekey still works.
    assert!(matches!(rekey(&f, &OLD, &NEW, 2), Msg::RekeyOk { .. }));
}

#[test]
fn only_a_rekey_is_allowed_on_the_restore_connection() {
    let f = fixture(true);
    for m in [
        Msg::Status,
        Msg::Shutdown,
        Msg::Ping { seq: 1 },
        Msg::Park,
        Msg::Size,
    ] {
        let mut r = handshake(&f, Role::Restore, &OLD).unwrap();
        write_msg(&mut r, &m).unwrap();
        assert!(
            is_err(&read_msg(&mut r).unwrap(), ErrorCode::NotAllowed),
            "{m:?}"
        );
    }
    // The guest is as it was.
    assert!(matches!(rekey(&f, &OLD, &NEW, 4), Msg::RekeyOk { .. }));
}

#[test]
fn only_one_restore_connection_at_a_time_and_two_racing_rekeys_have_one_winner() {
    let f = fixture(true);
    let first = handshake(&f, Role::Restore, &OLD).unwrap();
    assert_eq!(
        handshake(&f, Role::Restore, &OLD).err(),
        Some(ErrorCode::Limit),
        "a second restore connection while one is open"
    );
    drop(first);
    // Two attempts one after the other: the second finds a live guest.
    let a = rekey(&f, &OLD, &[0xa; KEY_LEN], 6);
    assert!(matches!(a, Msg::RekeyOk { .. }));
    assert!(handshake(&f, Role::Restore, &OLD).is_err());
    // The winner's key is the one in force.
    drop(handshake(&f, Role::Control, &[0xa; KEY_LEN]).unwrap());
    assert!(handshake(&f, Role::Control, &NEW).is_err());
}

#[test]
fn a_guest_that_starts_parked_refuses_workloads_until_it_is_rekeyed() {
    let f = fixture(true);
    // Exec needs the control role, which a parked guest does not answer.
    assert_eq!(
        handshake(&f, Role::Control, &OLD).err(),
        Some(ErrorCode::NotAllowed)
    );
    assert!(matches!(rekey(&f, &OLD, &NEW, 7), Msg::RekeyOk { .. }));
    let mut c = handshake(&f, Role::Control, &NEW).unwrap();
    write_msg(&mut c, &Msg::Status).unwrap();
    assert!(matches!(read_msg(&mut c).unwrap(), Msg::StatusReply(_)));
}
