//! The event stream of one exec, and its wire forms (JSON, SSE).

use serde::{Deserialize, Serialize};

/// Why an exec was cancelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CancelReason {
    /// The caller asked.
    Client,
    /// The wall-clock `timeout_ms` passed.
    Timeout,
    /// The event stream's client went away and the request said `kill_on_disconnect`.
    Disconnect,
    /// Output passed the cap.
    OutputLimit,
    /// The gateway is shutting down.
    Shutdown,
}

impl CancelReason {
    /// Wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            CancelReason::Client => "client",
            CancelReason::Timeout => "timeout",
            CancelReason::Disconnect => "disconnect",
            CancelReason::OutputLimit => "output_limit",
            CancelReason::Shutdown => "shutdown",
        }
    }
}

/// Stable codes for [`ExecEventBody::Error`]. A tier may add codes; these are the shared ones.
pub mod codes {
    /// The CPU budget (cpu_seconds; wasm: fuel) ran out.
    pub const LIMIT_CPU: &str = "limit_cpu";
    /// The memory limit was hit.
    pub const LIMIT_MEMORY: &str = "limit_memory";
    /// The stack limit was hit.
    pub const LIMIT_STACK: &str = "limit_stack";
    /// The process/thread limit was hit.
    pub const LIMIT_PIDS: &str = "limit_pids";
    /// The file-size limit was hit.
    pub const LIMIT_FILE_SIZE: &str = "limit_file_size";
    /// The program trapped (wasm: unreachable, bad memory access, divide by zero, ...).
    pub const TRAP: &str = "trap";
    /// A capability was requested that the profile does not grant (network, file).
    pub const DENIED: &str = "denied";
    /// The sandbox itself failed.
    pub const HOST: &str = "host";
}

/// The payload of one event. `#[non_exhaustive]`: clients ignore types they do not know.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum ExecEventBody {
    /// The exec is running. Always the first event.
    Started,
    /// Bytes on standard output (base64 on the wire).
    Stdout {
        /// The bytes.
        #[serde(with = "b64")]
        data: Vec<u8>,
    },
    /// Bytes on standard error (base64 on the wire).
    Stderr {
        /// The bytes.
        #[serde(with = "b64")]
        data: Vec<u8>,
    },
    /// The program ended by itself: an exit code, or the signal that killed it.
    Exit {
        /// Exit code.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<i32>,
        /// Terminating signal.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        signal: Option<i32>,
    },
    /// A human took the Computer; the exec is frozen. Never emitted by headless tiers.
    Paused {
        /// Always `"human"`.
        by: String,
        /// The takeover epoch.
        epoch: u64,
    },
    /// The exec thawed after the human handed back.
    Resumed {
        /// The epoch.
        epoch: u64,
    },
    /// The exec was stopped from outside. Terminal.
    Cancelled {
        /// Why.
        reason: CancelReason,
    },
    /// Output beyond the cap was dropped. `bytes` is how much output (stdout and stderr) was
    /// delivered before that.
    Truncated {
        /// Bytes delivered.
        bytes: u64,
    },
    /// The exec failed or hit a limit; see [`codes`]. Terminal.
    Error {
        /// Stable code.
        code: String,
    },
    /// Reader-side marker: events `from..=to` were evicted from the retained window. Never stored.
    Gap {
        /// First missing sequence number.
        from: u64,
        /// Last missing sequence number.
        to: u64,
    },
}

impl ExecEventBody {
    /// Wire name of the type.
    pub fn kind(&self) -> &'static str {
        match self {
            ExecEventBody::Started => "started",
            ExecEventBody::Stdout { .. } => "stdout",
            ExecEventBody::Stderr { .. } => "stderr",
            ExecEventBody::Exit { .. } => "exit",
            ExecEventBody::Paused { .. } => "paused",
            ExecEventBody::Resumed { .. } => "resumed",
            ExecEventBody::Cancelled { .. } => "cancelled",
            ExecEventBody::Truncated { .. } => "truncated",
            ExecEventBody::Error { .. } => "error",
            ExecEventBody::Gap { .. } => "gap",
        }
    }

    /// True for the events that end an exec: exit, cancelled, error.
    pub fn is_terminal(&self) -> bool {
        matches!(
            self,
            ExecEventBody::Exit { .. }
                | ExecEventBody::Cancelled { .. }
                | ExecEventBody::Error { .. }
        )
    }
}

/// One event with its position and time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecEvent {
    /// Position in this exec's stream, from 0, gap-free (a [`ExecEventBody::Gap`] carries the
    /// sequence number of the first event it replaces).
    pub seq: u64,
    /// Milliseconds since the exec was admitted, on a monotonic clock.
    pub at_ms: u64,
    /// What happened.
    #[serde(flatten)]
    pub body: ExecEventBody,
}

impl ExecEvent {
    /// One SSE frame: `id: <seq>`, `event: <type>`, `data: <json>`. The id lets a client resume
    /// with `?from=<last id + 1>` (or `Last-Event-ID`).
    pub fn to_sse(&self) -> String {
        let json = serde_json::to_string(self).unwrap_or_else(|_| "{}".to_string());
        format!(
            "id: {}\nevent: {}\ndata: {}\n\n",
            self.seq,
            self.body.kind(),
            json
        )
    }
}

mod b64 {
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(v: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&super::base64_encode(v))
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let s = String::deserialize(d)?;
        super::base64_decode(&s).ok_or_else(|| serde::de::Error::custom("not base64"))
    }
}

const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding.
pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            chunk.get(1).copied().unwrap_or(0),
            chunk.get(2).copied().unwrap_or(0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                let idx = usize::try_from((n >> (18 - 6 * i)) & 63).unwrap_or(0);
                out.push(char::from(ALPHABET[idx]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Strict standard base64 with padding; `None` on any irregularity.
pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if !b.len().is_multiple_of(4) {
        return None;
    }
    let val = |c: u8| -> Option<u32> {
        match c {
            b'A'..=b'Z' => Some(u32::from(c - b'A')),
            b'a'..=b'z' => Some(u32::from(c - b'a') + 26),
            b'0'..=b'9' => Some(u32::from(c - b'0') + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(b.len() / 4 * 3);
    let quads = b.len() / 4;
    for (qi, q) in b.chunks(4).enumerate() {
        let last = qi + 1 == quads;
        let pad = q.iter().rev().take_while(|c| **c == b'=').count();
        if pad > 2 || (pad > 0 && !last) {
            return None;
        }
        let mut n = 0u32;
        for (i, c) in q.iter().enumerate() {
            let v = if i >= 4 - pad {
                if *c != b'=' {
                    return None;
                }
                0
            } else {
                val(*c)?
            };
            n = (n << 6) | v;
        }
        let bytes = n.to_be_bytes();
        out.extend_from_slice(&bytes[1..4 - pad]);
    }
    Some(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_the_rfc_vectors() {
        for (raw, enc) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64_encode(raw.as_bytes()), enc);
            assert_eq!(base64_decode(enc).unwrap(), raw.as_bytes());
        }
    }

    #[test]
    fn base64_round_trips_every_byte_and_rejects_garbage() {
        let all: Vec<u8> = (0..=255u8).collect();
        for n in 0..all.len() {
            assert_eq!(base64_decode(&base64_encode(&all[..n])).unwrap(), &all[..n]);
        }
        for bad in ["Zg=", "Zg==Zg==", "Z===", "Zm9v!", "====", "Zm9"] {
            assert!(base64_decode(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn events_serialise_flat_and_round_trip() {
        let e = ExecEvent {
            seq: 3,
            at_ms: 9,
            body: ExecEventBody::Stdout {
                data: b"hi".to_vec(),
            },
        };
        let j = serde_json::to_string(&e).unwrap();
        assert_eq!(j, r#"{"seq":3,"at_ms":9,"type":"stdout","data":"aGk="}"#);
        assert_eq!(serde_json::from_str::<ExecEvent>(&j).unwrap(), e);
        let x = ExecEvent {
            seq: 4,
            at_ms: 10,
            body: ExecEventBody::Exit {
                code: Some(0),
                signal: None,
            },
        };
        assert_eq!(
            serde_json::to_string(&x).unwrap(),
            r#"{"seq":4,"at_ms":10,"type":"exit","code":0}"#
        );
        assert!(x.to_sse().starts_with("id: 4\nevent: exit\ndata: {"));
    }
}
