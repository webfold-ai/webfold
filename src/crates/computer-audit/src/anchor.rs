//! The external head anchor: a signed checkpoint of the audit chain, published somewhere the
//! Computer (and whoever can write its audit directory) cannot rewrite.
//!
//! # Format
//!
//! An anchor is a [C2SP signed note](https://c2sp.org/signed-note) whose body has the shape of a
//! [C2SP tlog-checkpoint](https://c2sp.org/tlog-checkpoint), which is also what `bedrock`'s
//! `signed_note` and `tlog` bindings produce and verify. The platform's `audit-chain`
//! (`hosting-runtime/crates/audit-chain-verifier`) stores `(tenant, last_row_id, last_row_hash)`
//! cursors but no signed checkpoint, so this is the format it would adopt for one:
//!
//! ```text
//! ptyktos.computer-audit.v1/<computer id>      origin: names the log; cannot be replayed on another
//! <size>                                       number of events covered (head seq + 1)
//! <base64 of the chain head digest>            NOT a Merkle root: a linear hash chain's head
//! anchor <n>                                   position in this Computer's anchor series, from 0
//! epoch <fencing epoch at the head>
//! state <arbitration state at the head>
//! time <wall clock, ms since the Unix epoch>
//! trigger <periodic|every-n|transition|final>
//! prev <base64 SHA-256 of the previous anchor's text, or ->   the anchors form their own chain
//! max-unanchored <n>                           the writer's promise: never more events than this
//!                                              behind the newest anchor
//!
//! — computer-audit-anchor <base64(key id || Ed25519 signature)>
//! ```
//!
//! The first three lines are exactly a tlog-checkpoint, so any C2SP tooling reads them; the head
//! digest is the SHA-256 chain head of `computer-takeover`'s log rather than an RFC 6962 Merkle root,
//! which is why the origin carries its own version. The remaining lines are tlog-checkpoint
//! extension lines, covered by the signature.
//!
//! # What an anchor protects
//!
//! The chain inside the log is unkeyed: anyone who can write the log can recompute it. An anchor
//! binds a *prefix* of the history (`size` events ending in `head`) to a signature made by a key
//! the log writer cannot use. After that, truncating the log below the anchor, rewriting any event
//! before it, forking the history, or deleting the anchor and replaying the log are all detectable
//! by [`crate::verify_with_anchor`]. Events after the newest anchor are unprotected until the next
//! one: that window is bounded by the policy ([`AnchorPolicy`]) and promised in `max-unanchored`.

use crate::appendfile::{split_lines, AppendFile, RepairReport};
use crate::error::AuditError;
use crate::fsutil::{resolve, same_device};
use crate::keys::{KeyProvider, VerifierKey};
use crate::trust::{KeyRejection, TrustSet};
use crate::util::{b64_decode, b64_encode, digest_from_b64};
use computer_takeover::{Digest, State};
use sha2::{Digest as _, Sha256};
use std::path::{Path, PathBuf};
use std::time::Duration;

const ORIGIN_PREFIX: &str = "ptyktos.computer-audit.v1/";
const ANCHOR_DOMAIN: &[u8] = b"ptyktos.computer-audit.anchor.v1\0";
/// Largest signed note accepted.
pub(crate) const MAX_NOTE: usize = 4096;
const EM_DASH: &str = "\u{2014}";

/// Why an anchor was published.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnchorTrigger {
    /// The time interval elapsed with new events behind the last anchor.
    Periodic,
    /// `every_n_events` events accumulated.
    EveryN,
    /// A control transition (or token revocation) just happened.
    Transition,
    /// The Computer closed: the record is sealed.
    Final,
}

impl AnchorTrigger {
    fn as_str(self) -> &'static str {
        match self {
            AnchorTrigger::Periodic => "periodic",
            AnchorTrigger::EveryN => "every-n",
            AnchorTrigger::Transition => "transition",
            AnchorTrigger::Final => "final",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "periodic" => AnchorTrigger::Periodic,
            "every-n" => AnchorTrigger::EveryN,
            "transition" => AnchorTrigger::Transition,
            "final" => AnchorTrigger::Final,
            _ => return None,
        })
    }
}

/// When anchors are published.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnchorPolicy {
    /// Anchor after this many unanchored events (also the promise written into `max-unanchored`).
    pub every_n_events: u64,
    /// Anchor at least this often while there are unanchored events.
    pub interval: Duration,
    /// Anchor immediately after any control transition or token revocation.
    pub on_transition: bool,
}

impl Default for AnchorPolicy {
    fn default() -> Self {
        Self {
            every_n_events: 64,
            interval: Duration::from_secs(30),
            on_transition: true,
        }
    }
}

/// The signed content of an anchor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Anchor {
    /// The Computer whose log this anchors.
    pub computer: String,
    /// Events covered.
    pub size: u64,
    /// Chain head after `size` events.
    pub head: Digest,
    /// Position in the anchor series.
    pub seq: u64,
    /// Fencing epoch at the head.
    pub epoch: u64,
    /// Arbitration state at the head.
    pub state: State,
    /// Wall clock at signing, ms since the Unix epoch.
    pub time_ms: u64,
    /// Why it was published.
    pub trigger: AnchorTrigger,
    /// Digest of the previous anchor's text (`None` for the first).
    pub prev: Option<[u8; 32]>,
    /// The writer's bound on unanchored events behind this anchor.
    pub max_unanchored: u64,
}

fn state_name(s: State) -> &'static str {
    match s {
        State::AgentControl => "agent_control",
        State::HumanControl => "human_control",
        State::Handback => "handback",
        State::Suspended => "suspended",
        State::Closed => "closed",
    }
}

fn parse_state(s: &str) -> Option<State> {
    State::ALL.into_iter().find(|st| state_name(*st) == s)
}

impl Anchor {
    /// The origin line for a Computer.
    pub fn origin(computer: &str) -> String {
        format!("{ORIGIN_PREFIX}{computer}")
    }

    /// The note text that is signed.
    pub fn text(&self) -> String {
        format!(
            "{}\n{}\n{}\nanchor {}\nepoch {}\nstate {}\ntime {}\ntrigger {}\nprev {}\nmax-unanchored {}\n",
            Self::origin(&self.computer),
            self.size,
            b64_encode(&self.head.0),
            self.seq,
            self.epoch,
            state_name(self.state),
            self.time_ms,
            self.trigger.as_str(),
            self.prev.map_or_else(|| "-".to_string(), |p| b64_encode(&p)),
            self.max_unanchored,
        )
    }

    /// Parses note text strictly: exactly these lines, in this order, nothing else.
    pub fn parse_text(text: &str) -> Result<Anchor, AuditError> {
        let bad = |m: &str| AuditError::AnchorFormat(m.to_string());
        let body = text
            .strip_suffix('\n')
            .ok_or_else(|| bad("text must end with a newline"))?;
        let lines: Vec<&str> = body.split('\n').collect();
        if lines.len() != 10 {
            return Err(bad("wrong number of lines"));
        }
        let computer = lines[0]
            .strip_prefix(ORIGIN_PREFIX)
            .ok_or_else(|| bad("unknown origin"))?;
        crate::sink::validate_context(computer)
            .map_err(|_| bad("invalid computer id in origin"))?;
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
        let size: u64 = {
            let v = lines[1];
            if v.is_empty()
                || (v.len() > 1 && v.starts_with('0'))
                || !v.bytes().all(|b| b.is_ascii_digit())
            {
                return Err(bad("size is not a canonical number"));
            }
            v.parse().map_err(|_| bad("size out of range"))?
        };
        let head = digest_from_b64(lines[2]).ok_or_else(|| bad("head is not a base64 digest"))?;
        let seq = num(lines[3], "anchor")?;
        let epoch = num(lines[4], "epoch")?;
        let state = lines[5]
            .strip_prefix("state ")
            .and_then(parse_state)
            .ok_or_else(|| bad("unknown state"))?;
        let time_ms = num(lines[6], "time")?;
        let trigger = lines[7]
            .strip_prefix("trigger ")
            .and_then(AnchorTrigger::parse)
            .ok_or_else(|| bad("unknown trigger"))?;
        let prev = match lines[8]
            .strip_prefix("prev ")
            .ok_or_else(|| bad("missing prev"))?
        {
            "-" => None,
            other => {
                Some(digest_from_b64(other).ok_or_else(|| bad("prev is not a base64 digest"))?)
            }
        };
        let max_unanchored = num(lines[9], "max-unanchored")?;
        let a = Anchor {
            computer: computer.to_string(),
            size,
            head: Digest(head),
            seq,
            epoch,
            state,
            time_ms,
            trigger,
            prev,
            max_unanchored,
        };
        // Canonical form only: re-rendering must reproduce the text byte for byte.
        if a.text() != text {
            return Err(bad("not in canonical form"));
        }
        Ok(a)
    }

    /// Digest of the text: what the next anchor's `prev` carries.
    pub fn digest(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(ANCHOR_DOMAIN);
        h.update(self.text().as_bytes());
        h.finalize().into()
    }
}

/// Signs `text` with `key` and renders the signed note. The signature is checked against the
/// public key the provider reported before it is embedded, so a provider (or a remote signer)
/// that returns garbage or a signature by some other key never produces a note.
pub(crate) fn sign_note(
    text: &str,
    key: &dyn KeyProvider,
) -> Result<(NoteSignature, Vec<u8>), AuditError> {
    let signed = key.sign_identified(text.as_bytes())?;
    let verifier = VerifierKey::new(&signed.name, signed.public)?;
    if !verifier.verify(text.as_bytes(), &signed.signature) {
        return Err(AuditError::Key(
            "the signer returned a signature that does not verify under its own public key".into(),
        ));
    }
    let id = verifier.id();
    let mut raw = id.to_be_bytes().to_vec();
    raw.extend_from_slice(&signed.signature);
    let bytes = format!("{text}\n{EM_DASH} {} {}\n", signed.name, b64_encode(&raw)).into_bytes();
    Ok((
        NoteSignature {
            name: signed.name,
            id,
            sig: signed.signature.to_vec(),
        },
        bytes,
    ))
}

/// Splits a signed note into its text (with the trailing newline) and its signature lines.
pub(crate) fn parse_note(bytes: &[u8]) -> Result<(String, Vec<NoteSignature>), AuditError> {
    let bad = |m: &str| AuditError::AnchorFormat(m.to_string());
    if bytes.len() > MAX_NOTE {
        return Err(bad("note too large"));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| bad("not UTF-8"))?;
    if text.chars().any(|c| c < ' ' && c != '\n') {
        return Err(bad("control character"));
    }
    let (body, sigs) = text
        .split_once("\n\n")
        .ok_or_else(|| bad("no signature block"))?;
    let body = format!("{body}\n");
    let sigs = sigs
        .strip_suffix('\n')
        .ok_or_else(|| bad("signature block must end with a newline"))?;
    let mut parsed = Vec::new();
    for line in sigs.split('\n') {
        let rest = line
            .strip_prefix(EM_DASH)
            .and_then(|r| r.strip_prefix(' '))
            .ok_or_else(|| bad("signature line must start with an em dash"))?;
        let (name, b64) = rest
            .split_once(' ')
            .ok_or_else(|| bad("malformed signature line"))?;
        let raw = b64_decode(b64).ok_or_else(|| bad("signature is not base64"))?;
        if raw.len() != 4 + 64 {
            return Err(bad("signature has the wrong length"));
        }
        parsed.push(NoteSignature {
            name: name.to_string(),
            id: u32::from_be_bytes([raw[0], raw[1], raw[2], raw[3]]),
            sig: raw[4..].to_vec(),
        });
    }
    if parsed.is_empty() || parsed.len() > 4 {
        return Err(bad("expected 1 to 4 signatures"));
    }
    Ok((body, parsed))
}

/// One `— name base64(key id || signature)` line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteSignature {
    /// The signer's key name.
    pub name: String,
    /// The signer's 4-byte key id.
    pub id: u32,
    /// The signature.
    pub sig: Vec<u8>,
}

/// An anchor together with its signatures, exactly as published.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedAnchor {
    /// The parsed content.
    pub anchor: Anchor,
    /// The signatures.
    pub sigs: Vec<NoteSignature>,
    bytes: Vec<u8>,
}

impl SignedAnchor {
    /// Signs `anchor` with `key`.
    pub fn sign(anchor: Anchor, key: &dyn KeyProvider) -> Result<Self, AuditError> {
        let text = anchor.text();
        let (sig, bytes) = sign_note(&text, key)?;
        Ok(Self {
            anchor,
            sigs: vec![sig],
            bytes,
        })
    }

    /// The signed note, as bytes (what is stored and what the HTTP anchor client sends).
    pub fn to_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Parses a signed note. Checks the syntax only; use [`SignedAnchor::verify`] for signatures.
    pub fn parse(bytes: &[u8]) -> Result<Self, AuditError> {
        let (body, parsed) = parse_note(bytes)?;
        let anchor = Anchor::parse_text(&body)?;
        Ok(Self {
            anchor,
            sigs: parsed,
            bytes: bytes.to_vec(),
        })
    }

    /// Whether the note carries a signature that `trust` believes at the anchor's own time.
    /// `Err(None)`: no trusted key signed it (unknown key, or a wrong signature); `Err(Some(r))`:
    /// a correct signature by a key that was not believed then (revoked, expired, not yet valid).
    pub fn verify_in(&self, trust: &TrustSet) -> Result<(), Option<KeyRejection>> {
        let text = self.anchor.text();
        let mut rejection = None;
        for s in &self.sigs {
            match trust.check(&s.name, s.id, text.as_bytes(), &s.sig, self.anchor.time_ms) {
                Ok(()) => return Ok(()),
                Err(Some(r)) => rejection = rejection.or(Some(r)),
                Err(None) => {}
            }
        }
        Err(rejection)
    }

    /// Whether at least one signature on the note verifies under one of the `trusted` keys.
    pub fn verify(&self, trusted: &[VerifierKey]) -> bool {
        let text = self.anchor.text();
        self.sigs.iter().any(|s| {
            trusted
                .iter()
                .any(|k| k.name() == s.name && k.id() == s.id && k.verify(text.as_bytes(), &s.sig))
        })
    }
}

/// Anchors parsed from an anchor file.
#[derive(Debug)]
pub struct ParsedAnchors {
    /// The anchors, in file order.
    pub anchors: Vec<SignedAnchor>,
    /// `(offset, length)` of an unterminated final fragment.
    pub torn: Option<(u64, u64)>,
}

/// Parses an anchor file: one base64 line per signed note.
pub fn parse_anchor_file(path: &Path, bytes: &[u8]) -> Result<ParsedAnchors, AuditError> {
    let lines = split_lines(bytes);
    let mut anchors = Vec::with_capacity(lines.complete.len());
    for (offset, line) in &lines.complete {
        let corrupt = |why: String| AuditError::Corrupt {
            path: path.to_path_buf(),
            offset: *offset,
            why,
        };
        let text = std::str::from_utf8(line).map_err(|_| corrupt("not UTF-8".into()))?;
        let raw = b64_decode(text).ok_or_else(|| corrupt("not base64".into()))?;
        anchors.push(SignedAnchor::parse(&raw).map_err(|e| corrupt(e.to_string()))?);
    }
    Ok(ParsedAnchors {
        anchors,
        torn: lines.torn,
    })
}

/// Durable, append-only destination for signed anchors. It should live in a different trust domain
/// from the audit log (another host, another volume that a restore of the log's volume does not
/// rewind, another account), or it protects nothing.
pub trait AnchorSink: Send {
    /// Stores `anchor`. `Ok` means durable. Publishing the identical anchor again succeeds
    /// (idempotent); a different anchor with the same sequence number, a gap, a regression or a
    /// broken previous-anchor link is refused.
    fn publish(&mut self, anchor: &SignedAnchor) -> Result<(), AuditError>;

    /// Every anchor stored, oldest first.
    fn read_all(&self) -> Result<Vec<SignedAnchor>, AuditError>;

    /// Positions a *remote* sink after `last`, an anchor it was given in an earlier run. Local
    /// sinks know where they are; the default does nothing.
    fn resume_after(&mut self, _last: &SignedAnchor) {}

    /// Forgets how far this remote sink got (the receiver said it is behind). Local sinks ignore it.
    fn rewind(&mut self) {}
}

/// The ordering rules every [`AnchorSink`] enforces, given the newest anchor it already holds.
pub(crate) fn check_publish(
    last: Option<&SignedAnchor>,
    new: &SignedAnchor,
) -> Result<PublishAction, AuditError> {
    let Some(last) = last else {
        if new.anchor.seq != 0 || new.anchor.prev.is_some() {
            return Err(AuditError::AnchorOrder(
                "the first anchor must have sequence number 0 and no previous link".into(),
            ));
        }
        return Ok(PublishAction::Append);
    };
    let (l, n) = (&last.anchor, &new.anchor);
    if n.computer != l.computer {
        return Err(AuditError::AnchorOrder(
            "anchor is for another Computer".into(),
        ));
    }
    if n.seq == l.seq {
        return if last.to_bytes() == new.to_bytes() {
            Ok(PublishAction::AlreadyStored)
        } else {
            Err(AuditError::AnchorConflict { seq: n.seq })
        };
    }
    if n.seq < l.seq {
        return Err(AuditError::AnchorOrder(format!(
            "refusing to move the anchor backwards ({} -> {})",
            l.seq, n.seq
        )));
    }
    if n.seq != l.seq + 1 {
        return Err(AuditError::AnchorOrder(format!(
            "gap: {} follows {}",
            n.seq, l.seq
        )));
    }
    if n.prev != Some(l.digest()) {
        return Err(AuditError::AnchorOrder(
            "previous-anchor link does not match".into(),
        ));
    }
    if n.size < l.size || n.epoch < l.epoch || n.time_ms < l.time_ms {
        return Err(AuditError::AnchorOrder(
            "size, epoch and time may not decrease".into(),
        ));
    }
    if l.trigger == AnchorTrigger::Final {
        return Err(AuditError::Sealed);
    }
    Ok(PublishAction::Append)
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PublishAction {
    Append,
    AlreadyStored,
}

/// The anchor series in a local file: one base64 line per signed note, locked, `fsync`ed, torn-tail
/// safe. Put it on a different volume (ideally a different host) from the audit log.
pub struct FileAnchorSink {
    file: AppendFile,
    last: Option<SignedAnchor>,
}

impl std::fmt::Debug for FileAnchorSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileAnchorSink")
            .field("path", &self.file.path())
            .finish()
    }
}

impl FileAnchorSink {
    /// Opens (creating) the anchor file, refusing a torn or damaged tail.
    pub fn open(path: &Path) -> Result<Self, AuditError> {
        Self::open_inner(path, false).map(|(s, _)| s)
    }

    /// Like [`FileAnchorSink::open`], removing a torn final record (with a report).
    pub fn open_repairing(path: &Path) -> Result<(Self, Option<RepairReport>), AuditError> {
        Self::open_inner(path, true)
    }

    /// Opens the anchor file, refusing a location inside `audit_dir` (an anchor in the restorable
    /// log directory is rewound by the very restore it exists to detect).
    pub fn open_outside_of(audit_dir: &Path, path: &Path) -> Result<Self, AuditError> {
        let a = resolve(path).map_err(|e| AuditError::io(path, e))?;
        let d = resolve(audit_dir).map_err(|e| AuditError::io(audit_dir, e))?;
        if a.starts_with(&d) {
            return Err(AuditError::AnchorOrder(
                "the anchor must live outside the audit directory (another trust domain)".into(),
            ));
        }
        Self::open(path)
    }

    fn open_inner(path: &Path, repair: bool) -> Result<(Self, Option<RepairReport>), AuditError> {
        let (mut file, bytes, _) = AppendFile::open(path)?;
        let parsed = parse_anchor_file(path, &bytes)?;
        let mut report = None;
        if let Some((offset, len)) = parsed.torn {
            if !repair {
                return Err(AuditError::TornTail {
                    path: path.to_path_buf(),
                    offset,
                    len,
                });
            }
            report = Some(file.repair_tail(offset, &bytes[offset as usize..])?);
        }
        let last = parsed.anchors.last().cloned();
        Ok((Self { file, last }, report))
    }

    /// The file's path.
    pub fn path(&self) -> &Path {
        self.file.path()
    }

    /// Whether the anchor file shares a device with `other` (then a volume restore rewinds both).
    pub fn shares_volume_with(&self, other: &Path) -> Option<bool> {
        same_device(self.file.path(), other).ok()
    }

    #[cfg(test)]
    pub(crate) fn file_mut(&mut self) -> &mut AppendFile {
        &mut self.file
    }
}

impl AnchorSink for FileAnchorSink {
    fn publish(&mut self, anchor: &SignedAnchor) -> Result<(), AuditError> {
        if self.file.is_poisoned() {
            return Err(AuditError::Poisoned);
        }
        if check_publish(self.last.as_ref(), anchor)? == PublishAction::AlreadyStored {
            return Ok(());
        }
        let mut line = b64_encode(anchor.to_bytes()).into_bytes();
        line.push(b'\n');
        self.file.append(&line)?;
        self.last = Some(anchor.clone());
        Ok(())
    }

    fn read_all(&self) -> Result<Vec<SignedAnchor>, AuditError> {
        let bytes =
            std::fs::read(self.file.path()).map_err(|e| AuditError::io(self.file.path(), e))?;
        Ok(parse_anchor_file(self.file.path(), &bytes)?.anchors)
    }
}

/// An in-memory anchor series (tests; also the reference for the rules).
#[derive(Clone, Debug, Default)]
pub struct MemoryAnchorSink {
    inner: std::sync::Arc<std::sync::Mutex<(Vec<SignedAnchor>, bool)>>,
}

impl MemoryAnchorSink {
    /// An empty series.
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes later publishes fail (or succeed again).
    pub fn set_failing(&self, fail: bool) {
        if let Ok(mut g) = self.inner.lock() {
            g.1 = fail;
        }
    }

    /// A copy of the stored anchors.
    pub fn snapshot(&self) -> Vec<SignedAnchor> {
        self.inner.lock().map(|g| g.0.clone()).unwrap_or_default()
    }
}

impl AnchorSink for MemoryAnchorSink {
    fn publish(&mut self, anchor: &SignedAnchor) -> Result<(), AuditError> {
        let mut g = self.inner.lock().map_err(|_| AuditError::Poisoned)?;
        if g.1 {
            return Err(AuditError::Http {
                why: "injected failure".into(),
                retryable: true,
            });
        }
        if check_publish(g.0.last(), anchor)? == PublishAction::Append {
            g.0.push(anchor.clone());
        }
        Ok(())
    }

    fn read_all(&self) -> Result<Vec<SignedAnchor>, AuditError> {
        Ok(self.snapshot())
    }
}

/// The anchor file's default path under `dir` for a Computer.
pub fn anchor_path(dir: &Path, computer: &str) -> PathBuf {
    dir.join(computer).join("anchors.log")
}

/// The audit log's default path under `dir` for a Computer.
pub fn log_path(dir: &Path, computer: &str) -> PathBuf {
    dir.join(computer).join("audit.log")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::keys::SoftKey;

    pub(crate) fn anchor(seq: u64, size: u64, prev: Option<&SignedAnchor>) -> Anchor {
        Anchor {
            computer: "c1".into(),
            size,
            head: Digest([seq as u8 + 1; 32]),
            seq,
            epoch: 1 + seq,
            state: State::AgentControl,
            time_ms: 1_000 + seq,
            trigger: AnchorTrigger::Periodic,
            prev: prev.map(|p| p.anchor.digest()),
            max_unanchored: 64,
        }
    }

    #[test]
    fn the_signed_note_encoding_reproduces_the_published_c2sp_vector() {
        // Go's x/mod/sumdb/note example, also pinned in bedrock's signed_note tests. Ed25519 is
        // deterministic, so signing the same text with the same key must yield the same bytes.
        const SKEY: &str =
            "PRIVATE+KEY+PeterNeumann+c74f20a3+AYEKFALVFGyNhPJEMzD1QIDr+Y7hfZx09iUvxdXHKDFz";
        const VKEY: &str = "PeterNeumann+c74f20a3+ARpc2QcUPDhMQegwxbzhKqiBfsVkmqq/LDE4izWy10TW";
        const SIGNED: &str = "If you think cryptography is the answer to your problem,\nthen you don't know what your problem is.\n\n\u{2014} PeterNeumann x08go/ZJkuBS9UG/SffcvIAQxVBtiFupLLr8pAcElZInNIuGUgYN1FFYC2pZSNXgKvqfqdngotpRZb6KE6RyyBwJnAM=\n";
        let key = SoftKey::parse_private(SKEY).unwrap();
        let text = "If you think cryptography is the answer to your problem,\nthen you don't know what your problem is.\n";
        let sig = key.sign(text.as_bytes()).unwrap();
        let id = crate::keys::key_id(&key.name(), &key.public_key());
        let mut raw = id.to_be_bytes().to_vec();
        raw.extend_from_slice(&sig);
        let produced = format!("{text}\n\u{2014} {} {}\n", key.name(), b64_encode(&raw));
        assert_eq!(produced, SIGNED);
        // And the published signature verifies under the published verifier key.
        let v = VerifierKey::parse(VKEY).unwrap();
        let line = SIGNED
            .rsplit("\u{2014} PeterNeumann ")
            .next()
            .unwrap()
            .trim();
        let raw = b64_decode(line).unwrap();
        assert!(v.verify(text.as_bytes(), &raw[4..]));
    }

    #[test]
    fn anchors_round_trip_and_the_text_is_canonical() {
        let key = SoftKey::from_seed(crate::DEFAULT_KEY_NAME, [9; 32]).unwrap();
        let first = SignedAnchor::sign(anchor(0, 3, None), &key).unwrap();
        let second = SignedAnchor::sign(anchor(1, 9, Some(&first)), &key).unwrap();
        for a in [&first, &second] {
            let back = SignedAnchor::parse(a.to_bytes()).unwrap();
            assert_eq!(&back, a);
            assert!(back.verify(&[key.verifier().unwrap()]));
        }
        assert!(second
            .anchor
            .text()
            .starts_with("ptyktos.computer-audit.v1/c1\n9\n"));
        // A different key does not verify; neither does a tampered field.
        let other = SoftKey::from_seed(crate::DEFAULT_KEY_NAME, [8; 32]).unwrap();
        assert!(!first.verify(&[other.verifier().unwrap()]));
        let tampered = String::from_utf8(first.to_bytes().to_vec())
            .unwrap()
            .replacen("\n3\n", "\n2\n", 1);
        let t = SignedAnchor::parse(tampered.as_bytes()).unwrap();
        assert!(
            !t.verify(&[key.verifier().unwrap()]),
            "the signature covers the size"
        );
    }

    #[test]
    fn malformed_notes_are_refused() {
        let key = SoftKey::from_seed(crate::DEFAULT_KEY_NAME, [9; 32]).unwrap();
        let good = SignedAnchor::sign(anchor(0, 3, None), &key).unwrap();
        let text = String::from_utf8(good.to_bytes().to_vec()).unwrap();
        let cases = [
            text.replacen("anchor 0", "anchor 00", 1),
            text.replacen("trigger periodic", "trigger whenever", 1),
            text.replacen("state agent_control", "state weird", 1),
            text.replacen("\nepoch 1\n", "\nepoch 1\nextra line\n", 1),
            text.replacen("ptyktos.computer-audit.v1/c1", "other.origin/c1", 1),
            text.replacen("prev -", "prev AAAA", 1),
            text.replace('\u{2014}', "-"),
            text.replacen("\n\n", "\n", 1),
            format!("{text}{text}"),
            String::new(),
            "\u{0}".to_string(),
        ];
        for c in cases {
            assert!(SignedAnchor::parse(c.as_bytes()).is_err(), "{c:?}");
        }
        assert!(SignedAnchor::parse(&vec![b'a'; MAX_NOTE + 1]).is_err());
    }

    #[test]
    fn publish_rules_reject_gaps_regressions_conflicts_and_foreign_links() {
        let key = SoftKey::from_seed(crate::DEFAULT_KEY_NAME, [9; 32]).unwrap();
        let a0 = SignedAnchor::sign(anchor(0, 3, None), &key).unwrap();
        let a1 = SignedAnchor::sign(anchor(1, 5, Some(&a0)), &key).unwrap();
        let a2 = SignedAnchor::sign(anchor(2, 7, Some(&a1)), &key).unwrap();
        let mut m = MemoryAnchorSink::new();
        assert!(
            matches!(m.publish(&a1), Err(AuditError::AnchorOrder(_))),
            "must start at 0"
        );
        m.publish(&a0).unwrap();
        m.publish(&a0).unwrap(); // idempotent
        assert!(
            matches!(m.publish(&a2), Err(AuditError::AnchorOrder(_))),
            "gap"
        );
        m.publish(&a1).unwrap();
        assert!(
            matches!(m.publish(&a0), Err(AuditError::AnchorOrder(_))),
            "regression"
        );
        let mut other = anchor(1, 6, Some(&a0));
        other.time_ms += 1;
        let other = SignedAnchor::sign(other, &key).unwrap();
        assert!(matches!(
            m.publish(&other),
            Err(AuditError::AnchorConflict { seq: 1 })
        ));
        let mut wrong_prev = anchor(2, 7, Some(&a0));
        wrong_prev.size = 7;
        let wrong_prev = SignedAnchor::sign(wrong_prev, &key).unwrap();
        assert!(matches!(
            m.publish(&wrong_prev),
            Err(AuditError::AnchorOrder(_))
        ));
        let mut shrink = anchor(2, 4, Some(&a1));
        shrink.epoch = a1.anchor.epoch;
        let shrink = SignedAnchor::sign(shrink, &key).unwrap();
        assert!(
            matches!(m.publish(&shrink), Err(AuditError::AnchorOrder(_))),
            "size may not shrink"
        );
        let mut foreign = anchor(2, 7, Some(&a1));
        foreign.computer = "c2".into();
        let foreign = SignedAnchor::sign(foreign, &key).unwrap();
        assert!(matches!(
            m.publish(&foreign),
            Err(AuditError::AnchorOrder(_))
        ));
        m.publish(&a2).unwrap();
        assert_eq!(m.snapshot().len(), 3);
    }

    #[test]
    fn nothing_follows_a_final_anchor() {
        let key = SoftKey::from_seed(crate::DEFAULT_KEY_NAME, [9; 32]).unwrap();
        let a0 = SignedAnchor::sign(anchor(0, 3, None), &key).unwrap();
        let mut fin = anchor(1, 4, Some(&a0));
        fin.trigger = AnchorTrigger::Final;
        fin.state = State::Closed;
        let fin = SignedAnchor::sign(fin, &key).unwrap();
        let after = SignedAnchor::sign(anchor(2, 5, Some(&fin)), &key).unwrap();
        let mut m = MemoryAnchorSink::new();
        m.publish(&a0).unwrap();
        m.publish(&fin).unwrap();
        assert!(matches!(m.publish(&after), Err(AuditError::Sealed)));
    }

    #[test]
    fn the_file_anchor_survives_reopen_and_refuses_to_live_inside_the_log_directory() {
        let dir = tempfile::tempdir().unwrap();
        let key = SoftKey::from_seed(crate::DEFAULT_KEY_NAME, [9; 32]).unwrap();
        let a0 = SignedAnchor::sign(anchor(0, 3, None), &key).unwrap();
        let a1 = SignedAnchor::sign(anchor(1, 5, Some(&a0)), &key).unwrap();
        let path = dir.path().join("anchors/c1/anchors.log");
        {
            let mut s = FileAnchorSink::open(&path).unwrap();
            s.publish(&a0).unwrap();
            // A second handle is refused while the first is open.
            assert!(matches!(
                FileAnchorSink::open(&path),
                Err(AuditError::Locked { .. })
            ));
        }
        let mut s = FileAnchorSink::open(&path).unwrap();
        assert_eq!(s.read_all().unwrap(), vec![a0.clone()]);
        assert!(matches!(s.publish(&a0.clone()), Ok(())));
        s.publish(&a1).unwrap();
        drop(s);
        let s = FileAnchorSink::open(&path).unwrap();
        assert_eq!(s.read_all().unwrap().len(), 2);
        drop(s);
        let audit = dir.path().join("audit");
        assert!(FileAnchorSink::open_outside_of(&audit, &audit.join("c1/anchors.log")).is_err());
        assert!(
            FileAnchorSink::open_outside_of(&audit, &dir.path().join("elsewhere/anchors.log"))
                .is_ok()
        );
    }

    #[test]
    fn a_full_disk_while_publishing_an_anchor_leaves_the_series_intact_and_retryable() {
        use crate::appendfile::Fault;
        let dir = tempfile::tempdir().unwrap();
        let key = SoftKey::from_seed(crate::DEFAULT_KEY_NAME, [9; 32]).unwrap();
        let a0 = SignedAnchor::sign(anchor(0, 3, None), &key).unwrap();
        let a1 = SignedAnchor::sign(anchor(1, 5, Some(&a0)), &key).unwrap();
        let path = dir.path().join("anchors/c1/anchors.log");
        let mut s = FileAnchorSink::open(&path).unwrap();
        s.publish(&a0).unwrap();
        s.file_mut().fault = Fault {
            short_write: Some(40),
            ..Fault::default()
        };
        assert!(s.publish(&a1).is_err());
        assert_eq!(
            s.read_all().unwrap(),
            vec![a0.clone()],
            "no partial anchor remains"
        );
        s.publish(&a1).unwrap();
        drop(s);
        assert_eq!(
            FileAnchorSink::open(&path).unwrap().read_all().unwrap(),
            vec![a0, a1]
        );
    }

    #[test]
    fn a_torn_anchor_tail_is_refused_then_repaired_on_request() {
        let dir = tempfile::tempdir().unwrap();
        let key = SoftKey::from_seed(crate::DEFAULT_KEY_NAME, [9; 32]).unwrap();
        let a0 = SignedAnchor::sign(anchor(0, 3, None), &key).unwrap();
        let path = dir.path().join("anchors/c1/anchors.log");
        {
            let mut s = FileAnchorSink::open(&path).unwrap();
            s.publish(&a0).unwrap();
        }
        let mut bytes = std::fs::read(&path).unwrap();
        bytes.extend_from_slice(b"QUJD");
        std::fs::write(&path, &bytes).unwrap();
        assert!(matches!(
            FileAnchorSink::open(&path),
            Err(AuditError::TornTail { .. })
        ));
        let (s, rep) = FileAnchorSink::open_repairing(&path).unwrap();
        assert!(rep.is_some());
        assert_eq!(s.read_all().unwrap(), vec![a0]);
    }
}
