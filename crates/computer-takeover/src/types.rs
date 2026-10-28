//! Plain data types shared by the arbitration state machine and its audit log.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

/// A fencing token. Every change of who may inject input bumps it; injectors present the epoch they
/// were granted and are refused when it is not the current one.
pub type Epoch = u64;

/// Longest accepted principal (identity) string, in bytes.
pub const MAX_PRINCIPAL_LEN: usize = 128;
/// Longest accepted free-text reason, in bytes.
pub const MAX_REASON_LEN: usize = 256;

/// A bounded, control-character-free identity string (a token id, an operator name).
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct Principal(String);

impl Principal {
    /// Validates and wraps `text`.
    pub fn new(text: impl Into<String>) -> Result<Self, Refusal> {
        let text = text.into();
        check_text(&text, MAX_PRINCIPAL_LEN, false)?;
        Ok(Self(text))
    }

    /// The identity as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for Principal {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Principal::new(text).map_err(|e| D::Error::custom(e.to_string()))
    }
}

/// Validates free text: bounded, no control characters. `allow_empty` is for reasons.
pub(crate) fn check_text(text: &str, max: usize, allow_empty: bool) -> Result<(), Refusal> {
    if text.len() > max {
        return Err(Refusal::InvalidInput("text too long"));
    }
    if !allow_empty && text.is_empty() {
        return Err(Refusal::InvalidInput("text is empty"));
    }
    if text.chars().any(char::is_control) {
        return Err(Refusal::InvalidInput("text contains control characters"));
    }
    Ok(())
}

/// Who is trying to inject input.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Actor {
    /// The AI agent.
    Agent,
    /// A human, identified by the principal that took control.
    Human(Principal),
}

impl Actor {
    /// A short, stable label for the audit log.
    pub fn label(&self) -> String {
        match self {
            Actor::Agent => "agent".to_string(),
            Actor::Human(p) => format!("human:{}", p.as_str()),
        }
    }
}

/// The five arbitration states.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// The agent may inject (with the current epoch). The initial state.
    AgentControl,
    /// One human holds the desktop. The agent is refused.
    HumanControl,
    /// The human has let go but the agent has not yet re-synchronised (re-observed). Nobody may inject.
    Handback,
    /// An operator froze the Computer. Nobody may inject.
    Suspended,
    /// Terminal. Nothing is accepted.
    Closed,
}

impl State {
    /// All states, for exhaustive tests.
    pub const ALL: [State; 5] = [
        State::AgentControl,
        State::HumanControl,
        State::Handback,
        State::Suspended,
        State::Closed,
    ];

    /// Stable one-byte tag for the hash encoding. Never renumber.
    pub(crate) fn tag(self) -> u8 {
        match self {
            State::AgentControl => 1,
            State::HumanControl => 2,
            State::Handback => 3,
            State::Suspended => 4,
            State::Closed => 5,
        }
    }
}

/// Every operation the machine knows. Closed set: the transition table is total over
/// `State x Op`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    /// The Computer was created (genesis event).
    Create,
    /// A human asks to take control.
    RequestTakeover,
    /// The holder hands control back.
    Release,
    /// The agent asks to resume after a handback, having re-observed the desktop.
    AgentResume,
    /// An operator removes the human holder.
    ForceRevoke,
    /// An operator freezes the Computer.
    Suspend,
    /// An operator lifts a suspension (lands in `Handback`).
    Unsuspend,
    /// The human was idle for too long.
    IdleTimeout,
    /// The takeover ran for the maximum duration.
    MaxDuration,
    /// The Computer is closed.
    Close,
    /// An input was refused (rate-limited record, see the crate docs).
    InputRefused,
    /// An operator revoked capability token(s). A note: it never changes the state or the epoch
    /// (revoking the holder's token is followed by a separate `Release`).
    TokenRevoked,
    /// A capability token was minted. A note, like [`Op::TokenRevoked`]: it never changes the state
    /// or the epoch. The detail names the token id, scope and lifetime, never the token itself.
    TokenMinted,
    /// A mobile device's display was rotated. A note, like [`Op::TokenMinted`]: it never changes
    /// the state or the epoch. The detail names the rotation.
    DeviceRotated,
    /// An app was installed on a mobile device. A note; the detail is the APK digest.
    AppInstalled,
    /// A URL was opened on a mobile device. A note; the detail is the scheme and host, never the
    /// query.
    UrlOpened,
    /// An app's data was cleared on a mobile device. A note; the detail is the package.
    StateCleared,
    /// A mobile device's network was switched on or off. A note; the detail says which and whether
    /// the device confirmed it.
    NetworkSet,
    /// A setting of the Computer (display, viewport, stream, input, limits) was changed, or a
    /// change was refused. A note: it never changes the state or the epoch.
    SettingsChanged,
}

impl Op {
    /// The notes that record a change to a mobile device (see [`Takeover::record_device_event`]).
    pub const DEVICE_NOTES: [Op; 5] = [
        Op::DeviceRotated,
        Op::AppInstalled,
        Op::UrlOpened,
        Op::StateCleared,
        Op::NetworkSet,
    ];

    /// All operations, for exhaustive tests.
    pub const ALL: [Op; 19] = [
        Op::Create,
        Op::RequestTakeover,
        Op::Release,
        Op::AgentResume,
        Op::ForceRevoke,
        Op::Suspend,
        Op::Unsuspend,
        Op::IdleTimeout,
        Op::MaxDuration,
        Op::Close,
        Op::InputRefused,
        Op::TokenRevoked,
        Op::TokenMinted,
        Op::DeviceRotated,
        Op::AppInstalled,
        Op::UrlOpened,
        Op::StateCleared,
        Op::NetworkSet,
        Op::SettingsChanged,
    ];

    pub(crate) fn tag(self) -> u8 {
        match self {
            Op::Create => 1,
            Op::RequestTakeover => 2,
            Op::Release => 3,
            Op::AgentResume => 4,
            Op::ForceRevoke => 5,
            Op::Suspend => 6,
            Op::Unsuspend => 7,
            Op::IdleTimeout => 8,
            Op::MaxDuration => 9,
            Op::Close => 10,
            Op::InputRefused => 11,
            Op::TokenRevoked => 12,
            Op::TokenMinted => 13,
            Op::DeviceRotated => 15,
            Op::AppInstalled => 16,
            Op::UrlOpened => 17,
            Op::StateCleared => 18,
            Op::NetworkSet => 19,
            Op::SettingsChanged => 14,
        }
    }
}

/// Why something was refused. Contains no secrets.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// The Computer is closed.
    Closed,
    /// The Computer is suspended by an operator.
    Suspended,
    /// The presented epoch is not the current one (a slow action issued before a takeover, or a replay).
    StaleEpoch {
        /// What the injector presented.
        presented: Epoch,
        /// The current epoch.
        current: Epoch,
    },
    /// A human holds control; the agent may not inject.
    HumanHolds,
    /// The agent holds control; a human without a grant may not inject.
    AgentHolds,
    /// The human handed back and the agent has not re-synchronised yet.
    PendingResync,
    /// The caller is not the principal that holds control.
    NotHolder,
    /// Somebody already holds control.
    AlreadyHeld,
    /// There is no human holder to revoke.
    NothingToRevoke,
    /// There is nothing to release.
    NothingToRelease,
    /// The operation is not defined from this state.
    InvalidTransition {
        /// The state it was attempted from.
        from: State,
        /// The operation.
        op: Op,
    },
    /// Bad caller-supplied text.
    InvalidInput(&'static str),
    /// The undrained audit log is full; transitions fail closed until it is drained.
    AuditFull,
    /// The epoch counter is exhausted; transitions fail closed.
    EpochExhausted,
}

impl Refusal {
    /// A short stable code for logs and APIs.
    pub fn code(&self) -> &'static str {
        match self {
            Refusal::Closed => "closed",
            Refusal::Suspended => "suspended",
            Refusal::StaleEpoch { .. } => "stale_epoch",
            Refusal::HumanHolds => "human_holds",
            Refusal::AgentHolds => "agent_holds",
            Refusal::PendingResync => "pending_resync",
            Refusal::NotHolder => "not_holder",
            Refusal::AlreadyHeld => "already_held",
            Refusal::NothingToRevoke => "nothing_to_revoke",
            Refusal::NothingToRelease => "nothing_to_release",
            Refusal::InvalidTransition { .. } => "invalid_transition",
            Refusal::InvalidInput(_) => "invalid_input",
            Refusal::AuditFull => "audit_full",
            Refusal::EpochExhausted => "epoch_exhausted",
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refusal::StaleEpoch { presented, current } => {
                write!(f, "stale epoch {presented} (current {current})")
            }
            Refusal::InvalidTransition { from, op } => {
                write!(f, "{op:?} is not allowed from {from:?}")
            }
            Refusal::InvalidInput(why) => write!(f, "invalid input: {why}"),
            other => f.write_str(other.code()),
        }
    }
}

impl std::error::Error for Refusal {}

/// A 32-byte SHA-256 digest that prints and serialises as lowercase hex.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Digest(pub [u8; 32]);

impl Digest {
    /// The all-zero digest.
    pub const ZERO: Digest = Digest([0u8; 32]);

    /// Lowercase hex.
    pub fn to_hex(&self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut out = String::with_capacity(64);
        for b in self.0 {
            out.push(char::from(HEX[usize::from(b >> 4)]));
            out.push(char::from(HEX[usize::from(b & 0x0f)]));
        }
        out
    }

    /// Parses 64 lowercase or uppercase hex digits.
    pub fn from_hex(text: &str) -> Option<Digest> {
        let bytes = text.as_bytes();
        if bytes.len() != 64 {
            return None;
        }
        let mut out = [0u8; 32];
        for (i, pair) in bytes.chunks_exact(2).enumerate() {
            let hi = hex_val(*pair.first()?)?;
            let lo = hex_val(*pair.get(1)?)?;
            *out.get_mut(i)? = (hi << 4) | lo;
        }
        Some(Digest(out))
    }
}

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

impl fmt::Debug for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Digest({})", self.to_hex())
    }
}

impl fmt::Display for Digest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl Serialize for Digest {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Digest {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;
        Digest::from_hex(&text).ok_or_else(|| D::Error::custom("expected 64 hex digits"))
    }
}
