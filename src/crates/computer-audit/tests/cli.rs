#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The `computer-audit` binary: exit codes are the interface.

mod common;

use common::*;
use computer_audit::KeyProvider;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_computer-audit"))
        .args(args)
        .output()
        .unwrap()
}

fn code(o: &Output) -> i32 {
    o.status.code().unwrap()
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).to_string()
}

fn verify(w: &World, extra: &[&str]) -> Output {
    let key = w.key.verifier().unwrap().encode();
    let (log, anchors) = (w.log(), w.anchors());
    let mut args = vec![
        "verify",
        log.to_str().unwrap(),
        anchors.to_str().unwrap(),
        "--pubkey",
        &key,
    ];
    args.extend_from_slice(extra);
    run(&args)
}

#[test]
fn a_good_record_exits_zero_and_says_what_it_checked() {
    let w = World::new("c-cli");
    lifetime(&w, 2, true);
    let o = verify(&w, &["--require-sealed"]);
    assert_eq!(code(&o), 0, "{}", text(&o.stderr));
    let out = text(&o.stdout);
    assert!(out.starts_with("OK computer=c-cli events=8 "), "{out}");
    assert!(out.contains("sealed=true") && out.contains("unanchored_tail=0"));
    let j = verify(&w, &["--json"]);
    let v: serde_json::Value = serde_json::from_slice(&j.stdout).unwrap();
    assert_eq!(
        (v["ok"].as_bool(), v["report"]["events"].as_u64()),
        (Some(true), Some(8))
    );
}

#[test]
fn every_failure_class_has_its_own_exit_code() {
    // 10: chain.
    let w = World::new("c-cli10");
    lifetime(&w, 2, true);
    let mut l = lines(&w.log());
    l.swap(3, 4);
    write_lines(&w.log(), &l);
    let o = verify(&w, &[]);
    assert_eq!(code(&o), 10);
    assert!(text(&o.stderr).starts_with("FAIL log_chain_broken"));

    // 10 too: a flipped bit that makes a record unreadable.
    let w = World::new("c-cli10b");
    lifetime(&w, 2, true);
    let mut b = std::fs::read(w.log()).unwrap();
    let nl = b
        .iter()
        .enumerate()
        .filter(|(_, c)| **c == b'\n')
        .nth(2)
        .unwrap()
        .0;
    b[nl - 30] = b'{';
    std::fs::write(w.log(), b).unwrap();
    assert_eq!(code(&verify(&w, &[])), 10);

    // 11: truncation.
    let w = World::new("c-cli11");
    lifetime(&w, 2, true);
    let mut l = lines(&w.log());
    l.pop();
    write_lines(&w.log(), &l);
    let o = verify(&w, &[]);
    assert_eq!(code(&o), 11);
    assert!(text(&o.stderr).contains("log_shorter_than_anchor"));

    // 12: forged (the key given is not the one that signed).
    let w = World::new("c-cli12");
    lifetime(&w, 1, true);
    let other =
        computer_audit::SoftKey::from_seed(computer_audit::DEFAULT_KEY_NAME, [1; 32]).unwrap();
    let o = run(&[
        "verify",
        w.log().to_str().unwrap(),
        w.anchors().to_str().unwrap(),
        "--pubkey",
        &other.verifier().unwrap().encode(),
    ]);
    assert_eq!(code(&o), 12);

    // 13: no anchors / a gap.
    let w = World::new("c-cli13");
    lifetime(&w, 2, true);
    let mut l = lines(&w.anchors());
    l.remove(2);
    write_lines(&w.anchors(), &l);
    assert_eq!(code(&verify(&w, &[])), 13);
    std::fs::write(w.anchors(), b"").unwrap();
    assert_eq!(code(&verify(&w, &[])), 13);

    // 14: a rewritten history behind a valid anchor.
    let w = World::new("c-cli14");
    lifetime(&w, 2, true);
    let mut b = ChainBuilder::new(&w.computer);
    b.extend(30, "x");
    let mut l = vec![lines(&w.log())[0].clone()];
    for e in &b.events {
        l.push(format!("{}\n", serde_json::to_string(e).unwrap()));
    }
    write_lines(&w.log(), &l);
    assert_eq!(code(&verify(&w, &[])), 14);

    // 15: consistent, not sealed.
    let w = World::new("c-cli15");
    lifetime(&w, 1, false);
    assert_eq!(code(&verify(&w, &[])), 0);
    let o = verify(&w, &["--require-sealed"]);
    assert_eq!(code(&o), 15);
}

#[test]
fn usage_and_input_errors_are_not_confused_with_tampering() {
    let w = World::new("c-cli2");
    lifetime(&w, 1, true);
    let (log, anchors) = (w.log(), w.anchors());
    let key = w.key.verifier().unwrap().encode();
    // 2: usage.
    assert_eq!(code(&run(&[])), 2);
    assert_eq!(code(&run(&["frobnicate"])), 2);
    assert_eq!(code(&run(&["verify", log.to_str().unwrap()])), 2);
    assert_eq!(
        code(&run(&[
            "verify",
            log.to_str().unwrap(),
            anchors.to_str().unwrap()
        ])),
        2,
        "no key, no verdict"
    );
    assert_eq!(
        code(&run(&[
            "verify",
            log.to_str().unwrap(),
            anchors.to_str().unwrap(),
            "--pubkey",
            &key,
            "--bogus"
        ])),
        2
    );
    // 3: unreadable inputs and bad keys.
    assert_eq!(
        code(&run(&[
            "verify",
            "/nonexistent/log",
            anchors.to_str().unwrap(),
            "--pubkey",
            &key
        ])),
        3
    );
    assert_eq!(
        code(&run(&[
            "verify",
            log.to_str().unwrap(),
            anchors.to_str().unwrap(),
            "--pubkey",
            "not a key"
        ])),
        3
    );
    assert_eq!(
        code(&run(&[
            "verify",
            log.to_str().unwrap(),
            anchors.to_str().unwrap(),
            "--pubkey",
            "@/nonexistent"
        ])),
        3
    );
    // A missing anchor file is "no anchors" (13), not an input error: that is the attack.
    std::fs::remove_file(&anchors).unwrap();
    assert_eq!(code(&verify(&w, &[])), 13);
}

#[test]
fn keys_can_be_given_inline_from_a_file_or_as_the_private_key_file() {
    let dir = tempfile::tempdir().unwrap();
    let keyfile = dir.path().join("anchor.key");
    let g = run(&[
        "keygen",
        keyfile.to_str().unwrap(),
        "--name",
        "computer-audit-anchor",
    ]);
    assert_eq!(code(&g), 0, "{}", text(&g.stderr));
    let vkey = text(&g.stdout).trim().to_string();
    assert_eq!(
        std::fs::metadata(&keyfile).unwrap().permissions().mode() & 0o777,
        0o600
    );
    // It refuses to overwrite a key.
    assert_eq!(code(&run(&["keygen", keyfile.to_str().unwrap()])), 3);
    // pubkey derives the same public key.
    let p = run(&["pubkey", keyfile.to_str().unwrap()]);
    assert_eq!(text(&p.stdout).trim(), vkey);
    // A World signed by that very key verifies with each spelling of the key.
    let soft = computer_audit::FileKeyProvider::load(&keyfile, &[]).unwrap();
    let pubfile = dir.path().join("anchor.pub");
    std::fs::write(&pubfile, format!("{vkey}\n")).unwrap();
    let mut w = World::new("c-keys");
    w.key = std::sync::Arc::new(
        computer_audit::SoftKey::parse_private(&std::fs::read_to_string(&keyfile).unwrap())
            .unwrap(),
    );
    assert_eq!(w.key.public_key(), soft.public_key());
    lifetime(&w, 1, true);
    let (l, a) = (w.log(), w.anchors());
    for spelling in [
        vkey.clone(),
        format!("@{}", pubfile.display()),
        pubfile.display().to_string(),
        keyfile.display().to_string(),
    ] {
        let o = run(&[
            "verify",
            l.to_str().unwrap(),
            a.to_str().unwrap(),
            "--pubkey",
            &spelling,
        ]);
        assert_eq!(code(&o), 0, "{spelling}: {}", text(&o.stderr));
    }
    // Two keys are accepted (rotation); the one that signed is enough.
    let other = computer_audit::SoftKey::from_seed("other", [3; 32])
        .unwrap()
        .verifier()
        .unwrap()
        .encode();
    let o = run(&[
        "verify",
        l.to_str().unwrap(),
        a.to_str().unwrap(),
        "--pubkey",
        &other,
        "--pubkey",
        &vkey,
    ]);
    assert_eq!(code(&o), 0);
}

#[test]
fn the_witness_file_turns_a_consistent_rollback_into_exit_13() {
    let w = World::new("c-cliw");
    lifetime(&w, 3, true);
    let witness = w.dir.path().join("witness.json");
    let wp = witness.to_str().unwrap();
    // First run records what it saw.
    assert_eq!(code(&verify(&w, &["--witness", wp])), 0);
    let first: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&witness).unwrap()).unwrap();
    assert_eq!(first["computer"], "c-cliw");
    // Same record again: fine, and the witness is unchanged.
    assert_eq!(code(&verify(&w, &["--witness", wp])), 0);
    // Roll back anchors and log together to an earlier consistent state.
    let anchors = lines(&w.anchors());
    write_lines(&w.anchors(), &anchors[..3]);
    let size3: usize = {
        let raw = String::from_utf8(b64(anchors[2].trim())).unwrap();
        raw.split('\n').nth(1).unwrap().parse().unwrap()
    };
    let l = lines(&w.log());
    write_lines(&w.log(), &l[..=size3]);
    assert_eq!(
        code(&verify(&w, &[])),
        0,
        "without a witness this is a valid, shorter history"
    );
    let o = verify(&w, &["--witness", wp]);
    assert_eq!(code(&o), 13, "{}", text(&o.stderr));
    assert!(text(&o.stderr).contains("anchor_rollback"));
    // A failed run must not move the witness.
    let after: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&witness).unwrap()).unwrap();
    assert_eq!(after, first);
    // A witness for another Computer is refused rather than overwritten.
    let other = World::new("c-other");
    lifetime(&other, 1, true);
    let o = verify(&other, &["--witness", wp]);
    assert_eq!(code(&o), 2);
}

fn b64(s: &str) -> Vec<u8> {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut out, mut acc, mut bits) = (Vec::new(), 0u32, 0);
    for c in s.bytes().filter(|c| *c != b'=') {
        acc = (acc << 6) | A.iter().position(|x| *x == c).unwrap() as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    out
}

#[test]
fn a_torn_tail_is_a_warning_not_a_failure() {
    let w = World::new("c-clit");
    lifetime(&w, 2, false);
    let mut b = std::fs::read(w.log()).unwrap();
    b.extend_from_slice(b"{\"seq\":99");
    std::fs::write(w.log(), b).unwrap();
    let o = verify(&w, &[]);
    assert_eq!(code(&o), 0);
    assert!(text(&o.stderr).contains("unterminated fragment of 9 bytes"));
    let _ = Path::new("");
}

// ---- rotation and trust lists ------------------------------------------------------------------

#[test]
fn rotate_and_trust_lists_drive_the_verifier_from_the_oldest_key() {
    use computer_audit::{DurableAudit, FileAnchorSink, FileAuditSink, SwitchableKeyProvider};
    use computer_takeover::{AuditHook, Flush};
    let dir = tempfile::tempdir().unwrap();
    let key_file = |name: &str| dir.path().join(name);
    let out = run(&[
        "keygen",
        key_file("k1.key").to_str().unwrap(),
        "--name",
        "key-one",
    ]);
    assert_eq!(code(&out), 0);
    let k1_pub = text(&out.stdout).trim().to_string();
    let out = run(&[
        "keygen",
        key_file("k2.key").to_str().unwrap(),
        "--name",
        "key-two",
    ]);
    let k2_pub = text(&out.stdout).trim().to_string();

    // A Computer whose signer is switched mid-life from key one to key two.
    let w = World::new("c-rotcli");
    let k1 = std::sync::Arc::new(
        computer_audit::FileKeyProvider::load(&key_file("k1.key"), &[]).unwrap(),
    );
    let k2 = std::sync::Arc::new(
        computer_audit::FileKeyProvider::load(&key_file("k2.key"), &[]).unwrap(),
    );
    let sw = std::sync::Arc::new(SwitchableKeyProvider::new(k1));
    let mut a = DurableAudit::create(
        &w.computer,
        Box::new(FileAuditSink::open(&w.log(), &w.computer).unwrap()),
        Box::new(FileAnchorSink::open(&w.anchors()).unwrap()),
        sw.clone(),
        w.cfg(),
        std::sync::Arc::new(w.wall.clone()),
    )
    .unwrap();
    let mut m = machine(&w.computer);
    a.flush(&mut m, Flush::Transition).unwrap();
    let alice = computer_takeover::Principal::new("alice").unwrap();
    m.request_takeover(10, &alice, "x").unwrap();
    a.flush(&mut m, Flush::Transition).unwrap();
    w.wall.advance(60_000);
    let switch_at = 1_700_000_000_000u64 + 60_000;
    sw.switch(k2);
    m.release(20, &alice).unwrap();
    a.flush(&mut m, Flush::Transition).unwrap();
    m.close(30, "deleted").unwrap();
    a.flush(&mut m, Flush::Seal).unwrap();
    drop(a);
    let (log, anchors) = (w.log(), w.anchors());
    let (log, anchors) = (log.to_str().unwrap(), anchors.to_str().unwrap());

    // The oldest key alone fails (12: anchors signed by a key nobody trusts).
    assert_eq!(
        code(&run(&[
            "verify",
            log,
            anchors,
            "--pubkey",
            &k1_pub,
            "--require-sealed"
        ])),
        12
    );
    // Produce the rotation note with the old key, into a trust list that pins only that key.
    let trust = dir.path().join("trust.json");
    let o = run(&[
        "rotate",
        key_file("k1.key").to_str().unwrap(),
        "--new",
        &k2_pub,
        "--effective",
        &switch_at.to_string(),
        "--grace",
        "1000",
        "--trust",
        trust.to_str().unwrap(),
    ]);
    assert_eq!(code(&o), 0, "{}", text(&o.stderr));
    let o = run(&["trust", trust.to_str().unwrap()]);
    assert_eq!(code(&o), 0, "{}", text(&o.stderr));
    assert!(
        text(&o.stdout).contains("via=rotation 0 by key-one"),
        "{}",
        text(&o.stdout)
    );
    let o = run(&[
        "verify",
        log,
        anchors,
        "--trust",
        trust.to_str().unwrap(),
        "--require-sealed",
    ]);
    assert_eq!(code(&o), 0, "{}", text(&o.stderr));

    // Revoke key two before its anchors: the specific reason and exit 12.
    let mut t =
        computer_audit::TrustSet::from_json(&std::fs::read_to_string(&trust).unwrap()).unwrap();
    let v2 = computer_audit::VerifierKey::parse(&k2_pub).unwrap();
    t.pin(
        v2.clone(),
        computer_audit::KeyWindow {
            valid_from_ms: switch_at,
            valid_until_ms: None,
            revoked_at_ms: Some(switch_at),
        },
    );
    let revoked = dir.path().join("revoked.json");
    std::fs::write(&revoked, t.to_json()).unwrap();
    let o = run(&[
        "verify",
        log,
        anchors,
        "--trust",
        revoked.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code(&o), 12);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["error"]["code"], "anchor_key_revoked");

    // A note a stranger signed is refused by `rotate --trust` and shown as untrusted by `trust`.
    let stranger = key_file("stranger.key");
    assert_eq!(code(&run(&["keygen", stranger.to_str().unwrap()])), 0);
    let o = run(&[
        "rotate",
        stranger.to_str().unwrap(),
        "--new",
        &k2_pub,
        "--effective",
        "5",
        "--trust",
        trust.to_str().unwrap(),
    ]);
    assert_eq!(code(&o), 3, "{}", text(&o.stderr));
    // Usage errors.
    assert_eq!(code(&run(&["rotate", "x"])), 2);
    assert_eq!(code(&run(&["verify", log, anchors])), 2);
    assert_eq!(code(&run(&["trust", "/nonexistent"])), 3);
}
