//! Which keys a verifier trusts, for which time, and how that set changes: key rotation and
//! revocation.
//!
//! # The model
//!
//! Every anchor names the key that signed it (`name` and a 4-byte key id, in the signature line)
//! and carries the wall-clock time it was signed (`time <ms>`, covered by the signature). A
//! [`TrustSet`] answers: *was this key believed at that time?*
//!
//! * **Windows.** A pinned key has `valid_from_ms`, an optional `valid_until_ms` and an optional
//!   `revoked_at_ms`. A signature made at time `t` is accepted when `valid_from <= t`, `t <
//!   valid_until` (when set) and `t < revoked_at` (when set).
//! * **Rotation chain.** A [`RotationNote`] is a signed note, signed by the *old* key, that names
//!   the new key, the instant it takes over (`effective`) and how long the old key stays
//!   acceptable after that (`grace`). A verifier that pins only the oldest key and is handed the
//!   notes derives the rest: a note counts only if its signer is itself trusted at `effective`.
//!   Notes may be given in any order.
//! * **Revocation.** A pinned list can say a key is believed only before `revoked_at_ms`.
//!   Anchors it signed after that are rejected, and so are rotation notes it signed with an
//!   `effective` at or after that time. Revoking a key does **not** revoke the keys derived from
//!   it: the operator revokes those too (a thief of the old key could have signed a rotation to a
//!   key of their own); see `docs/desktop/computers/audit.md`.
//!
//! # What this cannot do
//!
//! A time-based window trusts the time the *signer* wrote into the anchor. Someone holding a
//! stolen key can write any time into a note they sign. What stops them is not the window but the
//! rest of the scheme: anchors are chained and never go backwards in time, so a thief appending to
//! the real series cannot sign an anchor "earlier" than the last honest one; a thief forging a
//! whole new series is caught by the copies the receiver and the witness hold. Choose the
//! revocation time as the moment of the last anchor you still believe.

use crate::anchor::{parse_note, sign_note, NoteSignature};
use crate::error::AuditError;
use crate::keys::{KeyProvider, VerifierKey};
use crate::util::{b64_decode, b64_encode};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const ROTATION_ORIGIN: &str = "ptyktos.computer-audit.key-rotation.v1";
/// Most rotation notes in one trust list (a rotation per week for centuries still fits).
const MAX_NOTES: usize = 4096;

/// When a key is believed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyWindow {
    /// First instant (ms since the Unix epoch) at which signatures are accepted.
    #[serde(default)]
    pub valid_from_ms: u64,
    /// First instant at which they no longer are (`None`: no end).
    #[serde(default)]
    pub valid_until_ms: Option<u64>,
    /// First instant at which the key is believed compromised (`None`: never revoked).
    #[serde(default)]
    pub revoked_at_ms: Option<u64>,
}

impl KeyWindow {
    /// Always valid, never revoked: what a bare `--pubkey` means.
    pub const FOREVER: KeyWindow = KeyWindow {
        valid_from_ms: 0,
        valid_until_ms: None,
        revoked_at_ms: None,
    };

    /// Whether a signature made at `t` is accepted, or why not.
    pub fn check(&self, t: u64) -> Result<(), KeyRejection> {
        if let Some(r) = self.revoked_at_ms.filter(|r| t >= *r) {
            return Err(KeyRejection::Revoked { revoked_at_ms: r });
        }
        if t < self.valid_from_ms {
            return Err(KeyRejection::NotYetValid {
                valid_from_ms: self.valid_from_ms,
            });
        }
        if let Some(u) = self.valid_until_ms.filter(|u| t >= *u) {
            return Err(KeyRejection::Expired { valid_until_ms: u });
        }
        Ok(())
    }
}

/// Why a correctly signed anchor was still not accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyRejection {
    /// The key was not yet believed when the anchor claims to have been signed.
    NotYetValid {
        /// The key's first valid instant.
        valid_from_ms: u64,
    },
    /// The key's window had closed (rotation or expiry).
    Expired {
        /// The first instant it no longer counted.
        valid_until_ms: u64,
    },
    /// The key was revoked at or before the anchor's time.
    Revoked {
        /// When.
        revoked_at_ms: u64,
    },
}

/// A key a verifier trusts, with its window and how it came to be trusted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrustedKey {
    /// The key.
    pub key: VerifierKey,
    /// When it is believed.
    pub window: KeyWindow,
    /// `None` for a pinned key; otherwise the rotation note that introduced it.
    pub derived_from: Option<KeyDerivation>,
}

/// The rotation that made a key trusted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyDerivation {
    /// Name of the signing (old) key.
    pub signer_name: String,
    /// Id of the signing (old) key.
    pub signer_id: u32,
    /// The note's sequence number.
    pub seq: u64,
}

/// The content of a rotation note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RotationNote {
    /// Position in the rotation series (informational and ordering; not trusted for security).
    pub seq: u64,
    /// The key that takes over.
    pub new_key: VerifierKey,
    /// The instant it takes over (ms since the Unix epoch).
    pub effective_ms: u64,
    /// How long the old key stays acceptable after `effective_ms`.
    pub grace_ms: u64,
    sigs: Vec<NoteSignature>,
    bytes: Vec<u8>,
}

impl RotationNote {
    fn text(seq: u64, new_key: &VerifierKey, effective_ms: u64, grace_ms: u64) -> String {
        format!(
            "{ROTATION_ORIGIN}\nrotation {seq}\nnew {}\neffective {effective_ms}\ngrace {grace_ms}\n",
            new_key.encode()
        )
    }

    /// Signs a rotation to `new_key`, effective at `effective_ms`, with the key being retired.
    pub fn sign(
        seq: u64,
        new_key: &VerifierKey,
        effective_ms: u64,
        grace_ms: u64,
        old: &dyn KeyProvider,
    ) -> Result<Self, AuditError> {
        let text = Self::text(seq, new_key, effective_ms, grace_ms);
        let (sig, bytes) = sign_note(&text, old)?;
        Ok(Self {
            seq,
            new_key: new_key.clone(),
            effective_ms,
            grace_ms,
            sigs: vec![sig],
            bytes,
        })
    }

    /// The signed note, as bytes.
    pub fn to_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The note, base64 (one line: what a trust list stores).
    pub fn to_base64(&self) -> String {
        b64_encode(&self.bytes)
    }

    /// Parses a signed note. Syntax only; the signature is checked by [`TrustSet`].
    pub fn parse(bytes: &[u8]) -> Result<Self, AuditError> {
        let bad = |m: &str| AuditError::AnchorFormat(format!("rotation note: {m}"));
        let (text, sigs) = parse_note(bytes)?;
        let lines: Vec<&str> = text
            .strip_suffix('\n')
            .ok_or_else(|| bad("no trailing newline"))?
            .split('\n')
            .collect();
        if lines.len() != 5 || lines[0] != ROTATION_ORIGIN {
            return Err(bad("unknown origin or wrong number of lines"));
        }
        let num = |line: &str, key: &str| -> Result<u64, AuditError> {
            let v = line
                .strip_prefix(key)
                .and_then(|r| r.strip_prefix(' '))
                .ok_or_else(|| bad("missing field"))?;
            if v.is_empty()
                || (v.len() > 1 && v.starts_with('0'))
                || !v.bytes().all(|b| b.is_ascii_digit())
            {
                return Err(bad("not a canonical number"));
            }
            v.parse().map_err(|_| bad("number out of range"))
        };
        let seq = num(lines[1], "rotation")?;
        let new_key = VerifierKey::parse(
            lines[2]
                .strip_prefix("new ")
                .ok_or_else(|| bad("missing new key"))?,
        )?;
        let effective_ms = num(lines[3], "effective")?;
        let grace_ms = num(lines[4], "grace")?;
        if Self::text(seq, &new_key, effective_ms, grace_ms) != text {
            return Err(bad("not in canonical form"));
        }
        Ok(Self {
            seq,
            new_key,
            effective_ms,
            grace_ms,
            sigs,
            bytes: bytes.to_vec(),
        })
    }

    fn signed_text(&self) -> String {
        Self::text(self.seq, &self.new_key, self.effective_ms, self.grace_ms)
    }
}

/// One line of a trust list file.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PinnedEntry {
    key: String,
    #[serde(flatten)]
    window: KeyWindow,
}

/// The JSON form of a trust list: the externally pinned keys and the rotation notes. The file is
/// meant to be distributed out of band and compared by digest; the verifier trusts nothing in it
/// that a pinned key did not authorise, apart from the pins themselves.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct TrustFile {
    v: u32,
    #[serde(default)]
    keys: Vec<PinnedEntry>,
    #[serde(default)]
    rotations: Vec<String>,
}

/// What a verifier trusts. See the module documentation.
#[derive(Clone, Debug, Default)]
pub struct TrustSet {
    pins: Vec<TrustedKey>,
    revocations: BTreeMap<(String, u32), u64>,
    notes: Vec<RotationNote>,
    effective: Vec<TrustedKey>,
    rejected: Vec<RejectedNote>,
}

/// A rotation note that did not make its key trusted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RejectedNote {
    /// The note's sequence number.
    pub seq: u64,
    /// The key it would have introduced.
    pub new_key: String,
    /// Why not.
    pub reason: String,
}

impl TrustSet {
    /// An empty set: nothing verifies.
    pub fn new() -> Self {
        Self::default()
    }

    /// Every key valid forever (what the `trusted: Vec<VerifierKey>` of [`crate::VerifyOptions`]
    /// means).
    pub fn forever(keys: &[VerifierKey]) -> Self {
        let mut t = Self::new();
        for k in keys {
            t.pin(k.clone(), KeyWindow::FOREVER);
        }
        t
    }

    /// Pins `key` with no time limit unless it is already pinned (an explicit window wins).
    pub fn pin_forever(&mut self, key: &VerifierKey) {
        self.pin_if_absent(key);
    }

    pub(crate) fn pin_if_absent(&mut self, key: &VerifierKey) {
        let known = self
            .pins
            .iter()
            .any(|p| p.key.name() == key.name() && p.key.id() == key.id());
        if !known {
            self.pin(key.clone(), KeyWindow::FOREVER);
        }
    }

    /// Pins `key` with `window` (replacing an earlier pin of the same key).
    pub fn pin(&mut self, key: VerifierKey, window: KeyWindow) {
        self.pins
            .retain(|p| !(p.key.name() == key.name() && p.key.id() == key.id()));
        self.pins.push(TrustedKey {
            key,
            window,
            derived_from: None,
        });
        self.recompute();
    }

    /// Declares `key` compromised from `at_ms` on (whether it was pinned or derived).
    pub fn revoke(&mut self, key: &VerifierKey, at_ms: u64) {
        let slot = self
            .revocations
            .entry((key.name().to_string(), key.id()))
            .or_insert(at_ms);
        *slot = (*slot).min(at_ms);
        self.recompute();
    }

    /// Adds a rotation note. Whether it takes effect depends on its signer being trusted; see
    /// [`TrustSet::rejected_notes`] for those that did not.
    pub fn add_rotation(&mut self, note: RotationNote) -> Result<(), AuditError> {
        if self.notes.len() >= MAX_NOTES {
            return Err(AuditError::Key("too many rotation notes".into()));
        }
        if !self.notes.iter().any(|n| n.bytes == note.bytes) {
            self.notes.push(note);
        }
        self.recompute();
        Ok(())
    }

    /// The keys currently trusted, with their final windows.
    pub fn keys(&self) -> &[TrustedKey] {
        &self.effective
    }

    /// Rotation notes that did not make their key trusted, with the reason (a note signed by a
    /// key nobody trusts, by a revoked key, outside the signer's window, with a bad signature).
    pub fn rejected_notes(&self) -> &[RejectedNote] {
        &self.rejected
    }

    /// The trusted entry for a key named by a signature line.
    fn find(&self, name: &str, id: u32) -> Option<&TrustedKey> {
        self.effective
            .iter()
            .find(|k| k.key.name() == name && k.key.id() == id)
    }

    /// Whether `sig` over `text` by the key `(name, id)`, claimed to have been made at `time_ms`,
    /// is believed. `Err(None)`: no such key or the signature is wrong; `Err(Some(r))`: a correct
    /// signature by a key that was not believed at that time.
    pub(crate) fn check(
        &self,
        name: &str,
        id: u32,
        text: &[u8],
        sig: &[u8],
        time_ms: u64,
    ) -> Result<(), Option<KeyRejection>> {
        let k = self.find(name, id).ok_or(None)?;
        if !k.key.verify(text, sig) {
            return Err(None);
        }
        k.window.check(time_ms).map_err(Some)
    }

    fn revoked_at(&self, key: &VerifierKey) -> Option<u64> {
        self.revocations
            .get(&(key.name().to_string(), key.id()))
            .copied()
    }

    /// Rebuilds the effective set: pins, then notes whose signer is believed at `effective`,
    /// repeated until nothing changes.
    fn recompute(&mut self) {
        let mut eff: Vec<TrustedKey> = self.pins.clone();
        let mut accepted = vec![false; self.notes.len()];
        loop {
            let mut changed = false;
            for (i, n) in self.notes.iter().enumerate() {
                if accepted[i] {
                    continue;
                }
                let text = n.signed_text();
                // Which signature line verifies, under a key believed at `effective`.
                let signer = n.sigs.iter().find_map(|s| {
                    let k = eff
                        .iter()
                        .find(|k| k.key.name() == s.name && k.key.id() == s.id)?;
                    if !k.key.verify(text.as_bytes(), &s.sig) {
                        return None;
                    }
                    let mut w = k.window;
                    if let Some(r) = self.revocations.get(&(s.name.clone(), s.id)) {
                        w.revoked_at_ms = Some(w.revoked_at_ms.map_or(*r, |x| x.min(*r)));
                    }
                    w.check(n.effective_ms).ok()?;
                    Some((s.name.clone(), s.id))
                });
                let Some((sname, sid)) = signer else { continue };
                accepted[i] = true;
                changed = true;
                // The old key stays acceptable for the grace period, then stops.
                let end = n.effective_ms.saturating_add(n.grace_ms);
                if let Some(old) = eff
                    .iter_mut()
                    .find(|k| k.key.name() == sname && k.key.id() == sid)
                {
                    old.window.valid_until_ms =
                        Some(old.window.valid_until_ms.map_or(end, |u| u.min(end)));
                }
                // The new key: an explicit pin wins over a derivation.
                let known = eff
                    .iter()
                    .any(|k| k.key.name() == n.new_key.name() && k.key.id() == n.new_key.id());
                if !known {
                    eff.push(TrustedKey {
                        key: n.new_key.clone(),
                        window: KeyWindow {
                            valid_from_ms: n.effective_ms,
                            valid_until_ms: None,
                            revoked_at_ms: None,
                        },
                        derived_from: Some(KeyDerivation {
                            signer_name: sname,
                            signer_id: sid,
                            seq: n.seq,
                        }),
                    });
                }
            }
            if !changed {
                break;
            }
        }
        // Revocations apply to every key, pinned or derived, whatever order things arrived in.
        for k in &mut eff {
            if let Some(r) = self.revoked_at(&k.key) {
                k.window.revoked_at_ms = Some(k.window.revoked_at_ms.map_or(r, |x| x.min(r)));
            }
        }
        self.rejected = self
            .notes
            .iter()
            .zip(&accepted)
            .filter(|(_, ok)| !**ok)
            .map(|(n, _)| RejectedNote {
                seq: n.seq,
                new_key: n.new_key.encode(),
                reason:
                    "not signed by a key that is trusted (and unrevoked, in its window) at the \
                         note's effective time"
                        .into(),
            })
            .collect();
        self.effective = eff;
    }

    /// Parses a trust list (JSON). Unknown fields are refused.
    pub fn from_json(text: &str) -> Result<Self, AuditError> {
        let bad = |m: String| AuditError::Key(format!("trust list: {m}"));
        let f: TrustFile = serde_json::from_str(text).map_err(|e| bad(e.to_string()))?;
        if f.v != 1 {
            return Err(bad("unsupported version".into()));
        }
        let mut t = TrustSet::new();
        for e in f.keys {
            if let (Some(u), from) = (e.window.valid_until_ms, e.window.valid_from_ms) {
                if u <= from {
                    return Err(bad("valid_until_ms must be after valid_from_ms".into()));
                }
            }
            let key = VerifierKey::parse(&e.key)?;
            if let Some(r) = e.window.revoked_at_ms {
                t.revocations.insert((key.name().to_string(), key.id()), r);
            }
            t.pins.push(TrustedKey {
                key,
                window: e.window,
                derived_from: None,
            });
        }
        if f.rotations.len() > MAX_NOTES {
            return Err(bad("too many rotation notes".into()));
        }
        for r in f.rotations {
            let raw = b64_decode(r.trim()).ok_or_else(|| bad("rotation is not base64".into()))?;
            t.notes.push(RotationNote::parse(&raw)?);
        }
        t.recompute();
        Ok(t)
    }

    /// The JSON form of the pins and notes (the derived keys are recomputed on load). A revocation
    /// of a derived key is written as an extra pin-less entry only if it was also pinned; revoke
    /// derived keys by pinning them with `revoked_at_ms` in the list.
    pub fn to_json(&self) -> String {
        let f = TrustFile {
            v: 1,
            keys: self
                .pins
                .iter()
                .map(|p| PinnedEntry {
                    key: p.key.encode(),
                    window: KeyWindow {
                        revoked_at_ms: match (p.window.revoked_at_ms, self.revoked_at(&p.key)) {
                            (Some(a), Some(b)) => Some(a.min(b)),
                            (a, b) => a.or(b),
                        },
                        ..p.window
                    },
                })
                .collect(),
            rotations: self.notes.iter().map(RotationNote::to_base64).collect(),
        };
        serde_json::to_string_pretty(&f).unwrap_or_default()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::keys::SoftKey;

    fn key(n: u8) -> SoftKey {
        SoftKey::from_seed(&format!("anchor-{n}"), [n; 32]).unwrap()
    }
    fn v(k: &SoftKey) -> VerifierKey {
        k.verifier().unwrap()
    }
    fn msg_sig(k: &SoftKey, m: &[u8]) -> Vec<u8> {
        k.sign(m).unwrap().to_vec()
    }
    fn accepts(t: &TrustSet, k: &SoftKey, time: u64) -> Result<(), Option<KeyRejection>> {
        let m = b"anchor text";
        let id = v(k).id();
        t.check(&k.name(), id, m, &msg_sig(k, m), time)
    }

    #[test]
    fn a_window_has_a_start_an_end_and_a_revocation() {
        let k = key(1);
        let mut t = TrustSet::new();
        t.pin(
            v(&k),
            KeyWindow {
                valid_from_ms: 100,
                valid_until_ms: Some(200),
                revoked_at_ms: None,
            },
        );
        assert_eq!(
            accepts(&t, &k, 99),
            Err(Some(KeyRejection::NotYetValid { valid_from_ms: 100 }))
        );
        assert_eq!(accepts(&t, &k, 100), Ok(()));
        assert_eq!(accepts(&t, &k, 199), Ok(()));
        assert_eq!(
            accepts(&t, &k, 200),
            Err(Some(KeyRejection::Expired {
                valid_until_ms: 200
            }))
        );
        t.revoke(&v(&k), 150);
        assert_eq!(accepts(&t, &k, 149), Ok(()));
        assert_eq!(
            accepts(&t, &k, 150),
            Err(Some(KeyRejection::Revoked { revoked_at_ms: 150 }))
        );
        // A wrong signature or an unknown key says nothing about windows.
        let other = key(2);
        assert_eq!(accepts(&t, &other, 120), Err(None));
        let m = b"anchor text";
        assert_eq!(
            t.check(&k.name(), v(&k).id(), b"other text", &msg_sig(&k, m), 120),
            Err(None)
        );
    }

    #[test]
    fn a_verifier_that_pins_only_the_oldest_key_follows_the_rotation_chain() {
        let (k1, k2, k3) = (key(1), key(2), key(3));
        let n12 = RotationNote::sign(0, &v(&k2), 1_000, 50, &k1).unwrap();
        let n23 = RotationNote::sign(1, &v(&k3), 2_000, 0, &k2).unwrap();
        let mut t = TrustSet::new();
        t.pin(v(&k1), KeyWindow::FOREVER);
        // Alone, the pin trusts only k1.
        assert_eq!(accepts(&t, &k2, 1_500), Err(None));
        // The notes may arrive in any order.
        t.add_rotation(RotationNote::parse(n23.to_bytes()).unwrap())
            .unwrap();
        assert_eq!(accepts(&t, &k3, 2_500), Err(None), "k2 is not trusted yet");
        t.add_rotation(RotationNote::parse(n12.to_bytes()).unwrap())
            .unwrap();
        assert!(t.rejected_notes().is_empty());
        // k1 until 1000 (+50 grace), k2 from 1000 to 2000, k3 from 2000.
        assert_eq!(accepts(&t, &k1, 999), Ok(()));
        assert_eq!(accepts(&t, &k1, 1_049), Ok(()));
        assert!(
            accepts(&t, &k1, 1_050).is_err(),
            "k1 retired after the grace"
        );
        assert_eq!(accepts(&t, &k2, 1_000), Ok(()));
        assert!(matches!(
            accepts(&t, &k2, 999),
            Err(Some(KeyRejection::NotYetValid { .. }))
        ));
        assert_eq!(accepts(&t, &k2, 1_999), Ok(()));
        assert!(accepts(&t, &k2, 2_000).is_err());
        assert_eq!(accepts(&t, &k3, 2_000), Ok(()));
        assert_eq!(accepts(&t, &k3, 10_000_000), Ok(()));
        let derived: Vec<_> = t
            .keys()
            .iter()
            .filter(|k| k.derived_from.is_some())
            .collect();
        assert_eq!(derived.len(), 2);
    }

    #[test]
    fn a_rotation_note_signed_by_nobody_we_trust_is_ignored_and_reported() {
        let (k1, k2, attacker) = (key(1), key(2), key(66));
        let mut t = TrustSet::new();
        t.pin(v(&k1), KeyWindow::FOREVER);
        // The attacker rotates "k1" to their own key but cannot sign as k1.
        let forged = RotationNote::sign(0, &v(&attacker), 5, 0, &attacker).unwrap();
        t.add_rotation(forged).unwrap();
        assert_eq!(accepts(&t, &attacker, 10), Err(None));
        assert_eq!(t.rejected_notes().len(), 1);
        // A note whose text was edited after signing no longer verifies either.
        let real = RotationNote::sign(0, &v(&k2), 100, 0, &k1).unwrap();
        let edited = String::from_utf8(real.to_bytes().to_vec())
            .unwrap()
            .replace("effective 100", "effective 1");
        t.add_rotation(RotationNote::parse(edited.as_bytes()).unwrap())
            .unwrap();
        assert_eq!(accepts(&t, &k2, 50), Err(None));
        assert_eq!(t.rejected_notes().len(), 2);
        // The genuine one works.
        t.add_rotation(real).unwrap();
        assert_eq!(accepts(&t, &k2, 100), Ok(()));
    }

    #[test]
    fn a_revoked_key_cannot_introduce_a_successor_after_its_revocation() {
        let (k1, k2, k3) = (key(1), key(2), key(3));
        let mut t = TrustSet::new();
        t.pin(v(&k1), KeyWindow::FOREVER);
        t.revoke(&v(&k1), 1_000);
        // Effective before the revocation time: fine. At or after: refused.
        t.add_rotation(RotationNote::sign(0, &v(&k2), 900, 0, &k1).unwrap())
            .unwrap();
        t.add_rotation(RotationNote::sign(1, &v(&k3), 1_000, 0, &k1).unwrap())
            .unwrap();
        assert_eq!(accepts(&t, &k2, 950), Ok(()));
        assert_eq!(accepts(&t, &k3, 1_500), Err(None));
        assert_eq!(t.rejected_notes().len(), 1);
        assert_eq!(t.rejected_notes()[0].seq, 1);
        // Revocation of a derived key works the same, in whatever order it was declared.
        let mut u = TrustSet::new();
        u.revoke(&v(&k2), 2_000);
        u.pin(v(&k1), KeyWindow::FOREVER);
        u.add_rotation(RotationNote::sign(0, &v(&k2), 900, 0, &k1).unwrap())
            .unwrap();
        assert_eq!(accepts(&u, &k2, 1_999), Ok(()));
        assert_eq!(
            accepts(&u, &k2, 2_000),
            Err(Some(KeyRejection::Revoked {
                revoked_at_ms: 2_000
            }))
        );
    }

    #[test]
    fn a_pin_wins_over_a_derivation_and_the_trust_list_round_trips() {
        let (k1, k2) = (key(1), key(2));
        let mut t = TrustSet::new();
        t.pin(v(&k1), KeyWindow::FOREVER);
        t.pin(
            v(&k2),
            KeyWindow {
                valid_from_ms: 5_000,
                valid_until_ms: None,
                revoked_at_ms: None,
            },
        );
        t.add_rotation(RotationNote::sign(0, &v(&k2), 100, 0, &k1).unwrap())
            .unwrap();
        // The explicit pin (from 5000) is authoritative, not the note's earlier effective time.
        assert!(accepts(&t, &k2, 200).is_err());
        assert_eq!(accepts(&t, &k2, 5_000), Ok(()));
        t.revoke(&v(&k1), 9_000);
        let json = t.to_json();
        let back = TrustSet::from_json(&json).unwrap();
        assert_eq!(back.keys(), t.keys());
        assert!(TrustSet::from_json(r#"{"v":2}"#).is_err());
        assert!(TrustSet::from_json(r#"{"v":1,"surprise":1}"#).is_err());
        assert!(TrustSet::from_json(r#"{"v":1,"keys":[{"key":"x"}]}"#).is_err());
        assert!(TrustSet::from_json(&format!(
            r#"{{"v":1,"keys":[{{"key":"{}","valid_from_ms":10,"valid_until_ms":10}}]}}"#,
            v(&k1).encode()
        ))
        .is_err());
    }

    #[test]
    fn rotation_notes_are_canonical_and_strictly_parsed() {
        let (k1, k2) = (key(1), key(2));
        let n = RotationNote::sign(7, &v(&k2), 123, 45, &k1).unwrap();
        let back = RotationNote::parse(n.to_bytes()).unwrap();
        assert_eq!(
            (back.seq, back.effective_ms, back.grace_ms, &back.new_key),
            (7, 123, 45, &v(&k2))
        );
        let text = String::from_utf8(n.to_bytes().to_vec()).unwrap();
        for bad in [
            text.replacen("rotation 7", "rotation 07", 1),
            text.replacen("grace 45", "grace -1", 1),
            text.replacen(ROTATION_ORIGIN, "other.origin", 1),
            text.replacen("effective 123\n", "", 1),
            text.replacen("new ", "new  ", 1),
        ] {
            assert!(RotationNote::parse(bad.as_bytes()).is_err(), "{bad}");
        }
        // An anchor note is not a rotation note and the reverse.
        assert!(RotationNote::parse(b"ptyktos.computer-audit.v1/c1\n").is_err());
    }
}
