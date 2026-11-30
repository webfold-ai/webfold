#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Key rotation in the middle of a Computer's life, and revocation of a compromised key, through
//! the real pipeline and the real verifier.

mod common;

use common::*;
use computer_audit::{
    verify_files, DurableAudit, FileAnchorSink, FileAuditSink, KeyProvider, KeyRejection,
    KeyWindow, RotationNote, SoftKey, SwitchableKeyProvider, TrustSet, VerifierKey, VerifyError,
    VerifyOptions,
};
use computer_takeover::{AuditHook, Flush, Principal};
use std::sync::Arc;

const T0: u64 = 1_700_000_000_000;

fn key(n: u8) -> Arc<SoftKey> {
    Arc::new(SoftKey::from_seed(&format!("anchor-key-{n}"), [n; 32]).unwrap())
}

fn v(k: &Arc<SoftKey>) -> VerifierKey {
    k.verifier().unwrap()
}

/// A Computer that runs `cycles_before` cycles under `k1`, switches to `k2` (and then `k3`),
/// and finishes sealed. Every transition is one anchor, one second of wall time apart.
/// Returns (world, wall time of each anchor's signing key index).
struct Run {
    w: World,
    switched_at: Vec<u64>,
}

fn run(keys: &[Arc<SoftKey>], cycles_per_key: usize) -> Run {
    let w = World::new("c-rot");
    w.wall.advance(0);
    let provider = Arc::new(SwitchableKeyProvider::new(keys[0].clone()));
    let sink = FileAuditSink::open(&w.log(), &w.computer).unwrap();
    let anchors = FileAnchorSink::open(&w.anchors()).unwrap();
    let mut a = DurableAudit::create(
        &w.computer,
        Box::new(sink),
        Box::new(anchors),
        provider.clone() as Arc<dyn KeyProvider>,
        w.cfg(),
        Arc::new(w.wall.clone()),
    )
    .unwrap();
    let mut m = machine(&w.computer);
    a.flush(&mut m, Flush::Transition).unwrap();
    let alice = Principal::new("alice").unwrap();
    let mut t = 10;
    let mut switched_at = Vec::new();
    for (i, k) in keys.iter().enumerate() {
        if i > 0 {
            // Rotate mid-life: the same DurableAudit keeps going with the next key.
            w.wall.advance(1_000);
            switched_at.push(w.wall.now());
            provider.switch(k.clone());
        }
        for _ in 0..cycles_per_key {
            m.request_takeover(t, &alice, "x").unwrap();
            a.flush(&mut m, Flush::Transition).unwrap();
            t += 10;
            m.release(t, &alice).unwrap();
            a.flush(&mut m, Flush::Transition).unwrap();
            t += 10;
            m.agent_request_resume(t).unwrap();
            a.flush(&mut m, Flush::Transition).unwrap();
            t += 10;
            w.wall.advance(1_000);
        }
    }
    m.close(t, "deleted").unwrap();
    a.flush(&mut m, Flush::Seal).unwrap();
    drop(a);
    Run { w, switched_at }
}

trait WallNow {
    fn now(&self) -> u64;
}
impl WallNow for computer_audit::ManualWallClock {
    fn now(&self) -> u64 {
        use computer_audit::WallClock;
        self.now_ms()
    }
}

fn verify(r: &Run, trust: TrustSet) -> Result<computer_audit::VerifyReport, VerifyError> {
    let mut o = VerifyOptions::with_trust(trust);
    o.require_sealed = true;
    match verify_files(&r.w.log(), &r.w.anchors(), &o) {
        Ok(rep) => Ok(rep),
        Err(computer_audit::FileVerifyError::Failed(e)) => Err(e),
        Err(other) => panic!("{other:?}"),
    }
}

fn anchors_signed_by(r: &Run, k: &Arc<SoftKey>) -> usize {
    let id = v(k).id();
    std::fs::read_to_string(r.w.anchors())
        .unwrap()
        .lines()
        .filter(|l| {
            let raw = computer_audit::SignedAnchor::parse(&base64_decode(l)).unwrap();
            raw.sigs.iter().any(|s| s.id == id)
        })
        .count()
}

fn base64_decode(s: &str) -> Vec<u8> {
    // Standard base64, small and local to the test (the crate's own decoder is private).
    let val = |c: u8| -> u32 {
        match c {
            b'A'..=b'Z' => u32::from(c - b'A'),
            b'a'..=b'z' => u32::from(c - b'a') + 26,
            b'0'..=b'9' => u32::from(c - b'0') + 52,
            b'+' => 62,
            b'/' => 63,
            _ => 0,
        }
    };
    let b = s.as_bytes();
    let mut out = Vec::new();
    for q in b.chunks(4) {
        let pad = q.iter().filter(|c| **c == b'=').count();
        let n = q.iter().fold(0u32, |a, c| (a << 6) | val(*c));
        out.push((n >> 16) as u8);
        if pad < 2 {
            out.push((n >> 8) as u8);
        }
        if pad < 1 {
            out.push(n as u8);
        }
    }
    out
}

#[test]
fn a_computer_that_rotates_its_key_mid_life_verifies_with_the_rotation_note() {
    let (k1, k2) = (key(1), key(2));
    let r = run(&[k1.clone(), k2.clone()], 3);
    let (n1, n2) = (anchors_signed_by(&r, &k1), anchors_signed_by(&r, &k2));
    assert!(n1 >= 9 && n2 >= 9, "both keys signed anchors: {n1} {n2}");
    let t = r.switched_at[0];
    let note = RotationNote::sign(0, &v(&k2), t, 0, k1.as_ref()).unwrap();

    // The verifier knows only the OLDEST key and is handed the rotation note: accepted.
    let mut trust = TrustSet::new();
    trust.pin(v(&k1), KeyWindow::FOREVER);
    trust.add_rotation(note.clone()).unwrap();
    let rep = verify(&r, trust).unwrap();
    assert!(rep.sealed);

    // The oldest key alone (no note) is not enough: the first anchor of the new key is refused.
    let mut only_old = TrustSet::new();
    only_old.pin(v(&k1), KeyWindow::FOREVER);
    let e = verify(&r, only_old).unwrap_err();
    assert!(
        matches!(e, VerifyError::AnchorSignature { index } if index >= n1),
        "{e:?}"
    );

    // The newest key alone does not vouch for the history before it.
    let mut only_new = TrustSet::new();
    only_new.pin(v(&k2), KeyWindow::FOREVER);
    assert!(matches!(
        verify(&r, only_new),
        Err(VerifyError::AnchorSignature { index: 0 })
    ));

    // Pinning both with windows works without a note, too (an externally pinned trust list).
    let mut pinned = TrustSet::new();
    pinned.pin(
        v(&k1),
        KeyWindow {
            valid_from_ms: 0,
            valid_until_ms: Some(t),
            revoked_at_ms: None,
        },
    );
    pinned.pin(
        v(&k2),
        KeyWindow {
            valid_from_ms: t,
            valid_until_ms: None,
            revoked_at_ms: None,
        },
    );
    verify(&r, pinned).unwrap();

    // Windows are enforced: if the old key's window ends before its last anchor, it is refused
    // with the specific reason; so is a new key that "starts" too late.
    let mut early_end = TrustSet::new();
    early_end.pin(
        v(&k1),
        KeyWindow {
            valid_from_ms: 0,
            valid_until_ms: Some(T0 + 1_000),
            revoked_at_ms: None,
        },
    );
    early_end.pin(v(&k2), KeyWindow::FOREVER);
    assert!(matches!(
        verify(&r, early_end),
        Err(VerifyError::AnchorKeyRejected {
            reason: KeyRejection::Expired { .. },
            ..
        })
    ));
    let mut late_start = TrustSet::new();
    late_start.pin(v(&k1), KeyWindow::FOREVER);
    late_start.pin(
        v(&k2),
        KeyWindow {
            valid_from_ms: t + 1_000_000,
            valid_until_ms: None,
            revoked_at_ms: None,
        },
    );
    assert!(matches!(
        verify(&r, late_start),
        Err(VerifyError::AnchorKeyRejected {
            reason: KeyRejection::NotYetValid { .. },
            ..
        })
    ));
}

#[test]
fn a_chain_of_three_keys_verifies_from_the_oldest_key_and_a_forged_link_does_not_extend_trust() {
    let (k1, k2, k3) = (key(1), key(2), key(3));
    let r = run(&[k1.clone(), k2.clone(), k3.clone()], 2);
    let (t2, t3) = (r.switched_at[0], r.switched_at[1]);
    let n12 = RotationNote::sign(0, &v(&k2), t2, 0, k1.as_ref()).unwrap();
    let n23 = RotationNote::sign(1, &v(&k3), t3, 0, k2.as_ref()).unwrap();
    let mut trust = TrustSet::new();
    trust.pin(v(&k1), KeyWindow::FOREVER);
    trust.add_rotation(n23).unwrap(); // out of order on purpose
    trust.add_rotation(n12.clone()).unwrap();
    verify(&r, trust).unwrap();

    // Without the second link the third key's anchors are refused.
    let mut short = TrustSet::new();
    short.pin(v(&k1), KeyWindow::FOREVER);
    short.add_rotation(n12.clone()).unwrap();
    assert!(matches!(
        verify(&r, short),
        Err(VerifyError::AnchorSignature { .. })
    ));

    // A rotation note an attacker signed with their own key introduces nothing.
    let evil = key(99);
    let forged = RotationNote::sign(1, &v(&k3), t3, 0, evil.as_ref()).unwrap();
    let mut with_forged = TrustSet::new();
    with_forged.pin(v(&k1), KeyWindow::FOREVER);
    with_forged.add_rotation(n12).unwrap();
    with_forged.add_rotation(forged).unwrap();
    assert_eq!(with_forged.rejected_notes().len(), 1);
    assert!(verify(&r, with_forged).is_err());
}

#[test]
fn anchors_after_a_revocation_time_signed_by_the_revoked_key_are_rejected() {
    let k1 = key(1);
    // One key throughout: the compromise is discovered after some anchors.
    let r = run(std::slice::from_ref(&k1), 6);
    let times: Vec<u64> = std::fs::read_to_string(r.w.anchors())
        .unwrap()
        .lines()
        .map(|l| {
            computer_audit::SignedAnchor::parse(&base64_decode(l))
                .unwrap()
                .anchor
                .time_ms
        })
        .collect();
    let cut = times[times.len() / 2];
    let first_after = times.iter().position(|t| *t >= cut).unwrap();
    assert!(first_after > 0);
    // Not revoked: fine. Revoked at `cut`: the first anchor at or after it is refused, with the reason.
    let mut ok = TrustSet::new();
    ok.pin(v(&k1), KeyWindow::FOREVER);
    verify(&r, ok.clone()).unwrap();
    ok.revoke(&v(&k1), cut);
    match verify(&r, ok) {
        Err(VerifyError::AnchorKeyRejected {
            index,
            reason: KeyRejection::Revoked { revoked_at_ms },
        }) => assert_eq!((index, revoked_at_ms), (first_after, cut)),
        other => panic!("{other:?}"),
    }
    // Revoked after the last anchor: everything before it still verifies.
    let mut late = TrustSet::new();
    late.pin(v(&k1), KeyWindow::FOREVER);
    late.revoke(&v(&k1), times[times.len() - 1] + 1);
    verify(&r, late).unwrap();
    // The error is a distinct, stable code in the anchor-invalid class (exit 12).
    let e = VerifyError::AnchorKeyRejected {
        index: 0,
        reason: KeyRejection::Revoked { revoked_at_ms: 1 },
    };
    assert_eq!(e.code(), "anchor_key_revoked");
    assert_eq!(e.class(), computer_audit::FailureClass::AnchorInvalid);
}

#[test]
fn a_revoked_old_key_cannot_be_used_to_vouch_for_a_new_one_after_its_revocation() {
    // The thief's play: with the stolen old key, sign a rotation to a key of their own.
    let (k1, thief) = (key(1), key(77));
    let r = run(std::slice::from_ref(&thief), 2); // a series the thief made, signed by their key
    let mut trust = TrustSet::new();
    trust.pin(v(&k1), KeyWindow::FOREVER);
    trust.revoke(&v(&k1), T0);
    let note = RotationNote::sign(0, &v(&thief), T0 + 5_000, 0, k1.as_ref()).unwrap();
    trust.add_rotation(note).unwrap();
    assert_eq!(trust.rejected_notes().len(), 1);
    assert!(matches!(
        verify(&r, trust),
        Err(VerifyError::AnchorSignature { index: 0 })
    ));
}

#[test]
fn bare_trusted_keys_and_a_trust_set_combine_and_the_explicit_window_wins() {
    let k1 = key(1);
    let r = run(std::slice::from_ref(&k1), 2);
    // `trusted` (forever) alone.
    let mut o = VerifyOptions::new(vec![v(&k1)]);
    o.require_sealed = true;
    verify_files(&r.w.log(), &r.w.anchors(), &o).unwrap();
    // `trusted` plus a trust set that revokes it: the explicit revocation wins over the bare pin.
    let mut t = TrustSet::new();
    t.pin(
        v(&k1),
        KeyWindow {
            valid_from_ms: 0,
            valid_until_ms: None,
            revoked_at_ms: Some(T0),
        },
    );
    let mut o = VerifyOptions::new(vec![v(&k1)]);
    o.trust = Some(t);
    o.require_sealed = true;
    assert!(matches!(
        verify_files(&r.w.log(), &r.w.anchors(), &o),
        Err(computer_audit::FileVerifyError::Failed(
            VerifyError::AnchorKeyRejected { .. }
        ))
    ));
}
