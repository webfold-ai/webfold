#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Every way of tampering with the durable record that the external anchors are meant to expose,
//! run against the real pipeline's output. Each case names the evidence it must produce.

mod common;

use computer_takeover::{AuditHook, Flush};

use common::*;
use computer_audit::{
    verify_files, verify_with_anchor, AuditSink, FailureClass, FileAnchorSink, FileAuditSink,
    FileVerifyError, KeyProvider, SoftKey, VerifyError, VerifyOptions, VerifyReport,
};

fn opts(w: &World) -> VerifyOptions {
    VerifyOptions::new(w.trusted())
}

fn verify(w: &World) -> Result<VerifyReport, VerifyError> {
    match verify_files(&w.log(), &w.anchors(), &opts(w)) {
        Ok(r) => Ok(r),
        Err(FileVerifyError::Failed(e)) => Err(e),
        Err(FileVerifyError::Input(e)) => panic!("input error: {e}"),
    }
}

fn verify_with(w: &World, o: &VerifyOptions) -> Result<VerifyReport, VerifyError> {
    match verify_files(&w.log(), &w.anchors(), o) {
        Ok(r) => Ok(r),
        Err(FileVerifyError::Failed(e)) => Err(e),
        Err(FileVerifyError::Input(e)) => panic!("input error: {e}"),
    }
}

/// A sealed lifetime of `cycles` cycles: 1 + 3 * cycles + 1 events.
fn sealed(cycles: usize) -> World {
    let w = World::new("c-sealed");
    lifetime(&w, cycles, true);
    w
}

#[test]
fn an_untouched_sealed_record_verifies() {
    let w = sealed(3);
    let r = verify(&w).unwrap();
    assert!(r.sealed);
    assert_eq!(r.events, 1 + 3 * 3 + 1);
    assert_eq!(r.unanchored_tail, 0);
    assert!(
        r.anchors >= 5,
        "every transition was anchored, plus the first and the seal"
    );
    assert_eq!(r.newest_anchor_seq, Some(r.anchors - 1));
}

#[test]
fn an_unsealed_record_verifies_but_is_not_sealed() {
    let w = World::new("c-open");
    lifetime(&w, 2, false);
    let r = verify(&w).unwrap();
    assert!(!r.sealed);
    let mut o = opts(&w);
    o.require_sealed = true;
    assert_eq!(verify_with(&w, &o).unwrap_err(), VerifyError::NotSealed);
}

#[test]
fn cutting_the_tail_off_a_sealed_log_is_detected() {
    let w = sealed(2);
    let mut l = lines(&w.log());
    l.pop(); // the Close event
    write_lines(&w.log(), &l);
    let e = verify(&w).unwrap_err();
    assert!(
        matches!(
            e,
            VerifyError::LogShorterThanAnchor {
                anchors_beyond: 1,
                ..
            }
        ),
        "{e}"
    );
    assert_eq!(e.class(), FailureClass::Truncation);
}

#[test]
fn cutting_the_log_back_to_before_the_last_anchor_is_detected_at_every_length() {
    let w = sealed(3);
    let full = lines(&w.log());
    let n_events = full.len() - 1;
    let r = verify(&w).unwrap();
    // Cut back to k events for every k below what the newest anchor covers: always caught, never a
    // plain chain failure, and the evidence says how many anchors the log has fallen behind.
    for keep in 0..n_events {
        write_lines(&w.log(), &full[..=keep]);
        let e = verify(&w).unwrap_err();
        assert!(
            matches!(e, VerifyError::LogShorterThanAnchor { log_events, .. } if log_events == keep as u64),
            "keep={keep}: {e}"
        );
    }
    write_lines(&w.log(), &full);
    assert_eq!(verify(&w).unwrap(), r);
}

#[test]
fn a_tail_cut_in_the_middle_of_a_record_is_a_torn_tail_and_still_caught_by_the_anchors() {
    let w = sealed(2);
    let mut bytes = std::fs::read(w.log()).unwrap();
    bytes.truncate(bytes.len() - 20);
    std::fs::write(w.log(), &bytes).unwrap();
    let e = verify(&w).unwrap_err();
    assert!(matches!(e, VerifyError::LogShorterThanAnchor { .. }), "{e}");
}

#[test]
fn events_after_the_newest_anchor_are_not_protected_and_the_documentation_says_so() {
    // The honest limit: an unsealed record's unanchored tail can be cut without evidence, because
    // no anchor commits to it yet. This test pins that fact so nobody believes otherwise.
    let w = World::new("c-window");
    let mut m = machine(&w.computer);
    let mut a = w.audit();
    a.flush(&mut m, Flush::Transition).unwrap();
    for i in 0..5 {
        m.record_refusal(10 + i, "viewer:v1", "view_only");
    }
    a.flush(&mut m, Flush::Periodic).unwrap(); // persisted, but not anchored (no transition, below N)
    drop(a);
    let before = verify(&w).unwrap();
    assert_eq!(before.unanchored_tail, 5);
    let mut l = lines(&w.log());
    l.truncate(l.len() - 3);
    write_lines(&w.log(), &l);
    let after = verify(&w).unwrap();
    assert_eq!(
        after.unanchored_tail, 2,
        "cut without detection: this is the documented window"
    );
}

#[test]
fn reordering_events_is_detected() {
    let w = sealed(2);
    let mut l = lines(&w.log());
    l.swap(3, 4);
    write_lines(&w.log(), &l);
    let e = verify(&w).unwrap_err();
    assert!(matches!(e, VerifyError::LogChainBroken { .. }), "{e}");
    assert_eq!(e.class(), FailureClass::Chain);
}

#[test]
fn removing_an_event_from_the_middle_is_a_gap_in_the_sequence() {
    let w = sealed(2);
    let mut l = lines(&w.log());
    l.remove(4);
    write_lines(&w.log(), &l);
    let e = verify(&w).unwrap_err();
    assert!(
        matches!(&e, VerifyError::LogChainBroken { reason, .. } if reason.contains("previous-digest") || reason.contains("sequence")),
        "{e}"
    );
}

#[test]
fn duplicating_an_event_is_detected() {
    let w = sealed(2);
    let mut l = lines(&w.log());
    let dup = l[3].clone();
    l.insert(4, dup);
    write_lines(&w.log(), &l);
    assert!(matches!(
        verify(&w).unwrap_err(),
        VerifyError::LogChainBroken { .. }
    ));
}

#[test]
fn splicing_in_events_from_another_computer_is_detected() {
    let w = sealed(2);
    let other = World::new("c-other");
    lifetime(&other, 2, true);
    let theirs = lines(&other.log());
    let mut l = lines(&w.log());
    l[3] = theirs[3].clone();
    write_lines(&w.log(), &l);
    assert!(matches!(
        verify(&w).unwrap_err(),
        VerifyError::LogChainBroken { .. }
    ));
    // Splicing a whole foreign suffix after a valid prefix is no better.
    let mut l = lines(&w.log());
    l.truncate(3);
    l.extend(theirs[3..].iter().cloned());
    write_lines(&w.log(), &l);
    assert!(matches!(
        verify(&w).unwrap_err(),
        VerifyError::LogChainBroken { .. }
    ));
}

#[test]
fn a_log_moved_onto_another_computers_anchors_is_detected() {
    let a = sealed(1);
    let b = World::new("c-other");
    lifetime(&b, 1, true);
    // A's log with B's anchors, signed by the same trusted key.
    std::fs::copy(b.anchors(), a.anchors()).unwrap();
    let e = verify(&a).unwrap_err();
    assert!(matches!(e, VerifyError::AnchorWrongComputer { .. }), "{e}");
    assert_eq!(e.class(), FailureClass::AnchorInvalid);
}

#[test]
fn splicing_another_computers_anchor_into_the_series_is_detected() {
    let w = sealed(2);
    let other = World::new("c-other");
    lifetime(&other, 2, true);
    let mut mine = lines(&w.anchors());
    let theirs = lines(&other.anchors());
    mine[2] = theirs[2].clone();
    write_lines(&w.anchors(), &mine);
    assert!(matches!(
        verify(&w).unwrap_err(),
        VerifyError::AnchorWrongComputer { index: 2, .. }
    ));
}

#[test]
fn a_history_rewritten_behind_an_anchor_is_detected_even_with_every_hash_recomputed() {
    // The attacker rebuilds a fully valid chain with one event altered. The log's own chain is
    // fine; only the anchored head gives it away.
    let w = sealed(2);
    let mut b = ChainBuilder::new(&w.computer);
    b.extend(40, "x");
    let mut l = vec![lines(&w.log())[0].clone()];
    for e in &b.events {
        l.push(format!("{}\n", serde_json::to_string(e).unwrap()));
    }
    write_lines(&w.log(), &l);
    let e = verify(&w).unwrap_err();
    assert!(
        matches!(
            e,
            VerifyError::AnchorHeadMismatch { .. } | VerifyError::AnchorStateMismatch { .. }
        ),
        "{e}"
    );
    assert_eq!(e.class(), FailureClass::Mismatch);
}

#[test]
fn one_event_edited_with_every_later_hash_recomputed_is_caught_by_the_anchored_head_alone() {
    // Same states, same epochs, same sequence numbers: nothing but the digest differs, so only the
    // comparison against the anchored head can expose it.
    let w = sealed(2);
    let mut events: Vec<computer_takeover::Event> = lines(&w.log())[1..]
        .iter()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    events[2].detail = "a different reason".into();
    for i in 2..events.len() {
        events[i].prev = events[i - 1].hash;
        events[i].hash = events[i].compute_hash();
    }
    let mut l = vec![lines(&w.log())[0].clone()];
    l.extend(
        events
            .iter()
            .map(|e| format!("{}\n", serde_json::to_string(e).unwrap())),
    );
    write_lines(&w.log(), &l);
    let e = verify(&w).unwrap_err();
    assert!(matches!(e, VerifyError::AnchorHeadMismatch { .. }), "{e}");
}

#[test]
fn forking_the_history_at_an_anchor_and_extending_it_is_detected() {
    let w = sealed(2);
    let events = FileAuditSink::open(&w.log(), &w.computer).unwrap();
    drop(events);
    // Keep the first 4 events, then continue with a different valid suffix.
    let mut l = lines(&w.log());
    let honest: Vec<computer_takeover::Event> = l[1..=4]
        .iter()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    let mut b = ChainBuilder::continuing(&w.computer, honest[3].clone());
    b.events[0] = honest[3].clone();
    b.extend(12, "forked");
    l.truncate(5);
    for e in &b.events[1..] {
        l.push(format!("{}\n", serde_json::to_string(e).unwrap()));
    }
    write_lines(&w.log(), &l);
    let e = verify(&w).unwrap_err();
    assert!(
        matches!(
            e,
            VerifyError::AnchorHeadMismatch { .. } | VerifyError::AnchorStateMismatch { .. }
        ),
        "{e}"
    );
}

#[test]
fn anchors_signed_with_the_wrong_key_are_forgeries() {
    let w = sealed(2);
    let evil = SoftKey::from_seed(computer_audit::DEFAULT_KEY_NAME, [66; 32]).unwrap();
    let mut o = VerifyOptions::new(vec![evil.verifier().unwrap()]);
    o.require_anchors = true;
    let e = verify_with(&w, &o).unwrap_err();
    assert!(
        matches!(e, VerifyError::AnchorSignature { index: 0 }),
        "{e}"
    );
    assert_eq!(e.class(), FailureClass::AnchorInvalid);
}

#[test]
fn an_attacker_who_re_signs_the_whole_series_with_their_own_key_is_not_trusted() {
    // They rewrote the log AND produced a perfectly consistent anchor series, signed by their key.
    let w = sealed(2);
    let evil = SoftKey::from_seed(computer_audit::DEFAULT_KEY_NAME, [66; 32]).unwrap();
    let events = FileAuditSink::open(&w.log(), &w.computer)
        .unwrap()
        .read_all()
        .unwrap();
    std::fs::remove_file(w.anchors()).unwrap();
    {
        let mut sink = FileAnchorSink::open(&w.anchors()).unwrap();
        let mut prev: Option<computer_audit::SignedAnchor> = None;
        for (i, size) in [1u64, events.len() as u64].into_iter().enumerate() {
            let e = &events[size as usize - 1];
            let a = computer_audit::Anchor {
                computer: w.computer.clone(),
                size,
                head: e.hash,
                seq: i as u64,
                epoch: e.epoch,
                state: e.to,
                time_ms: 1_700_000_000_000 + i as u64,
                trigger: if i == 1 {
                    computer_audit::AnchorTrigger::Final
                } else {
                    computer_audit::AnchorTrigger::Transition
                },
                prev: prev.as_ref().map(|p| p.anchor.digest()),
                max_unanchored: 96,
            };
            let signed = computer_audit::SignedAnchor::sign(a, &evil).unwrap();
            computer_audit::AnchorSink::publish(&mut sink, &signed).unwrap();
            prev = Some(signed);
        }
    }
    // Against the genuine public key it is a forgery; against the attacker's key it "verifies",
    // which is exactly why the verifier key must come from outside the attacker's reach.
    assert!(matches!(
        verify(&w).unwrap_err(),
        VerifyError::AnchorSignature { .. }
    ));
    let mut o = VerifyOptions::new(vec![evil.verifier().unwrap()]);
    o.require_anchors = true;
    verify_with(&w, &o).unwrap();
}

#[test]
fn editing_a_signed_anchor_in_place_breaks_its_signature() {
    let w = sealed(1);
    let mut l = lines(&w.anchors());
    // Re-encode the anchor note with a smaller size, keeping the old signature.
    let raw = decode_b64(l[1].trim());
    let text = String::from_utf8(raw).unwrap();
    let lines_of_text: Vec<&str> = text.split('\n').collect();
    let size: u64 = lines_of_text[1].parse().unwrap();
    let edited = text.replacen(&format!("\n{size}\n"), &format!("\n{}\n", size - 1), 1);
    l[1] = format!("{}\n", encode_b64(edited.as_bytes()));
    write_lines(&w.anchors(), &l);
    assert!(matches!(
        verify(&w).unwrap_err(),
        VerifyError::AnchorSignature { index: 1 }
    ));
}

#[test]
fn deleting_all_anchors_is_detected() {
    let w = sealed(2);
    std::fs::write(w.anchors(), b"").unwrap();
    let e = verify(&w).unwrap_err();
    assert!(matches!(e, VerifyError::NoAnchors { .. }), "{e}");
    assert_eq!(e.class(), FailureClass::AnchorMissing);
    std::fs::remove_file(w.anchors()).unwrap();
    assert!(matches!(
        verify(&w).unwrap_err(),
        VerifyError::NoAnchors { .. }
    ));
}

#[test]
fn a_gap_in_the_anchor_sequence_is_detected() {
    let w = sealed(3);
    let mut l = lines(&w.anchors());
    l.remove(2);
    write_lines(&w.anchors(), &l);
    let e = verify(&w).unwrap_err();
    assert!(
        matches!(
            e,
            VerifyError::AnchorGap {
                index: 2,
                expected: 2,
                found: 3
            }
        ),
        "{e}"
    );
}

#[test]
fn a_validly_signed_anchor_with_a_broken_previous_link_is_refused() {
    // A signer fault or a split-brain writer: right key, right Computer, right sequence number, the
    // right head, but it does not continue the anchor before it. Only the link check sees it.
    let w = sealed(3);
    let mut l = lines(&w.anchors());
    let parsed: Vec<computer_audit::SignedAnchor> = l
        .iter()
        .map(|x| computer_audit::SignedAnchor::parse(&decode_b64(x.trim())).unwrap())
        .collect();
    let mut bent = parsed[2].anchor.clone();
    bent.prev = Some([7u8; 32]);
    let bent = computer_audit::SignedAnchor::sign(bent, w.key.as_ref()).unwrap();
    l[2] = format!("{}\n", encode_b64(bent.to_bytes()));
    write_lines(&w.anchors(), &l);
    assert!(matches!(
        verify(&w).unwrap_err(),
        VerifyError::AnchorChainBroken { index: 2 }
    ));
}

#[test]
fn a_sealing_anchor_over_a_log_that_does_not_end_in_close_is_refused() {
    // A signer fault (or a stolen key used carelessly): a final anchor over an open record.
    let w = World::new("c-badseal");
    let events = lifetime(&w, 1, false);
    let last = events.last().unwrap();
    let mut l = lines(&w.anchors());
    let newest =
        computer_audit::SignedAnchor::parse(&decode_b64(l.last().unwrap().trim())).unwrap();
    let fin = computer_audit::Anchor {
        computer: w.computer.clone(),
        size: events.len() as u64,
        head: last.hash,
        seq: newest.anchor.seq + 1,
        epoch: last.epoch,
        state: last.to,
        time_ms: newest.anchor.time_ms + 1,
        trigger: computer_audit::AnchorTrigger::Final,
        prev: Some(newest.anchor.digest()),
        max_unanchored: 96,
    };
    let fin = computer_audit::SignedAnchor::sign(fin, w.key.as_ref()).unwrap();
    l.push(format!("{}\n", encode_b64(fin.to_bytes())));
    write_lines(&w.anchors(), &l);
    let e = verify(&w).unwrap_err();
    assert!(matches!(e, VerifyError::SealViolation { .. }), "{e}");
}

#[test]
fn reordered_or_repeated_anchors_are_detected() {
    let w = sealed(3);
    let original = lines(&w.anchors());
    let mut l = original.clone();
    l.swap(1, 2);
    write_lines(&w.anchors(), &l);
    assert!(matches!(
        verify(&w).unwrap_err(),
        VerifyError::AnchorGap { .. }
    ));
    let mut l = original.clone();
    l.insert(2, original[1].clone());
    write_lines(&w.anchors(), &l);
    assert!(matches!(
        verify(&w).unwrap_err(),
        VerifyError::AnchorOutOfOrder { .. }
    ));
    write_lines(&w.anchors(), &original);
    verify(&w).unwrap();
}

#[test]
fn an_anchor_after_the_seal_is_detected() {
    let w = sealed(1);
    let mut l = lines(&w.anchors());
    let first = l[0].clone();
    l.push(first);
    write_lines(&w.anchors(), &l);
    assert!(verify(&w).is_err());
}

#[test]
fn rolling_back_the_newest_anchors_while_the_log_keeps_growing_is_detected_as_stale() {
    let w = World::new("c-stale");
    let mut m = machine(&w.computer);
    let mut a = w.audit();
    a.flush(&mut m, Flush::Transition).unwrap(); // anchor 0
                                                 // 200 refusals-worth of events, persisted but, by policy, not anchored... until N is reached.
    let alice = computer_takeover::Principal::new("alice").unwrap();
    for i in 0..3 {
        m.request_takeover(10 + i * 3, &alice, "").unwrap();
        a.flush(&mut m, Flush::Transition).unwrap();
        m.release(11 + i * 3, &alice).unwrap();
        a.flush(&mut m, Flush::Transition).unwrap();
        m.agent_request_resume(12 + i * 3).unwrap();
        a.flush(&mut m, Flush::Transition).unwrap();
    }
    drop(a);
    verify(&w).unwrap();
    // Keep only the first anchor but let the allowed window (policy.every_n + slack) be small.
    let mut l = lines(&w.anchors());
    l.truncate(1);
    write_lines(&w.anchors(), &l);
    let mut o = opts(&w);
    o.max_unanchored = Some(4);
    let e = verify_with(&w, &o).unwrap_err();
    assert!(
        matches!(e, VerifyError::StaleAnchors { allowed: 4, .. }),
        "{e}"
    );
    assert_eq!(e.class(), FailureClass::AnchorMissing);
}

#[test]
fn a_consistent_rollback_of_the_log_and_the_anchors_together_needs_the_witness() {
    let w = sealed(3);
    let first = verify(&w).unwrap();
    let witness = first.witness.clone().unwrap();
    // The attacker restores an older consistent state: the first 3 anchors and the log up to the
    // third anchor's size. By itself that is a valid, shorter history...
    let anchors = lines(&w.anchors());
    write_lines(&w.anchors(), &anchors[..3]);
    let size3: u64 = {
        let raw = decode_b64(anchors[2].trim());
        let text = String::from_utf8(raw).unwrap();
        text.split('\n').nth(1).unwrap().parse().unwrap()
    };
    let l = lines(&w.log());
    write_lines(&w.log(), &l[..=size3 as usize]);
    let r = verify(&w).unwrap();
    assert!(
        !r.sealed,
        "a valid shorter history: undetectable by one snapshot"
    );
    // ...but the auditor remembered the newest anchor it saw, and the series no longer reaches it.
    let mut o = opts(&w);
    o.witness = Some(witness.clone());
    let e = verify_with(&w, &o).unwrap_err();
    assert!(
        matches!(
            e,
            VerifyError::AnchorRollback {
                replaced: false,
                ..
            }
        ),
        "{e}"
    );
    assert_eq!(e.class(), FailureClass::AnchorMissing);
    // And a substituted series of the same length is caught as "replaced".
    let w2 = sealed(3);
    let mut o = VerifyOptions::new(w2.trusted());
    let mut wit = witness;
    wit.anchor_digest = "00".repeat(32);
    o.witness = Some(wit);
    assert!(matches!(
        verify_with(&w2, &o).unwrap_err(),
        VerifyError::AnchorRollback { replaced: true, .. }
    ));
}

#[test]
fn the_witness_from_a_good_run_accepts_a_later_good_run() {
    let w = World::new("c-grow");
    lifetime(&w, 1, false);
    let first = verify(&w).unwrap();
    // Continue the same Computer's record: reopen and extend through recovery-style sealing.
    let mut o = opts(&w);
    o.witness = first.witness.clone();
    verify_with(&w, &o).unwrap();
}

#[test]
fn the_log_must_belong_to_the_expected_computer() {
    let w = sealed(1);
    let mut o = opts(&w);
    o.expect_computer = Some("somebody-else".into());
    assert!(matches!(
        verify_with(&w, &o).unwrap_err(),
        VerifyError::ContextMismatch { .. }
    ));
    let mut l = lines(&w.log());
    l[0] = l[0].replace("c-sealed", "c-forged");
    write_lines(&w.log(), &l);
    assert!(matches!(
        verify(&w).unwrap_err(),
        VerifyError::LogChainBroken { .. }
    ));
}

#[test]
fn a_flipped_bit_never_yields_a_different_verified_record() {
    // For one bit in every byte of both files: either verification fails, or the parsed content is
    // identical to the original (a flip that changes only the spelling, such as the case of a hex
    // digit). It must never verify as something else.
    let w = sealed(1);
    let log_bytes = std::fs::read(w.log()).unwrap();
    let anchor_bytes = std::fs::read(w.anchors()).unwrap();
    // `require_sealed`: a flip of an anchor line's newline turns it into a torn tail, which a
    // verifier tolerates (a crash does that) and which then looks exactly like a deleted final
    // anchor: weaker evidence, honestly reported as `sealed: false`, and refused here.
    let mut strict = opts(&w);
    strict.require_sealed = true;
    let good = verify_with(&w, &strict).unwrap();
    let mut failures = 0usize;
    for (path, original) in [(w.log(), &log_bytes), (w.anchors(), &anchor_bytes)] {
        for i in 0..original.len() {
            let mut b = original.clone();
            flip_bit(&mut b, i, (i % 8) as u8);
            std::fs::write(&path, &b).unwrap();
            match verify_files(&w.log(), &w.anchors(), &strict) {
                Ok(r) => assert_eq!(r, good, "byte {i} of {}", path.display()),
                Err(_) => failures += 1,
            }
        }
        std::fs::write(&path, original).unwrap();
    }
    assert!(
        failures > (log_bytes.len() + anchor_bytes.len()) * 9 / 10,
        "{failures}"
    );
    assert_eq!(verify_with(&w, &strict).unwrap(), good);
}

#[test]
fn verification_of_parsed_inputs_matches_the_file_api() {
    let w = sealed(1);
    let bytes = std::fs::read(w.log()).unwrap();
    let log = computer_audit::parse_log(&w.log(), &bytes).unwrap();
    let anchors =
        computer_audit::parse_anchor_file(&w.anchors(), &std::fs::read(w.anchors()).unwrap())
            .unwrap()
            .anchors;
    assert_eq!(
        verify_with_anchor(&log, &anchors, &opts(&w))
            .unwrap()
            .events,
        log.events.len() as u64
    );
}

fn decode_b64(s: &str) -> Vec<u8> {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let mut acc = 0u32;
    let mut bits = 0;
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

fn encode_b64(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in data.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        out.push(A[(n >> 18) as usize & 63] as char);
        out.push(A[(n >> 12) as usize & 63] as char);
        out.push(if c.len() > 1 {
            A[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if c.len() > 2 {
            A[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}
