//! The exec request, its validation, and the error vocabulary shared by every tier.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;

/// Most arguments (argv[0] included).
pub const MAX_ARGS: usize = 64;
/// Longest single argument, in bytes.
pub const MAX_ARG_LEN: usize = 4096;
/// Largest stdin, in bytes. Agent code goes here, never into argv.
pub const MAX_STDIN: usize = 1 << 20;
/// Most environment variables.
pub const MAX_ENV: usize = 64;
/// Longest environment value, in bytes.
pub const MAX_ENV_VALUE: usize = 4096;
/// Longest client reference.
pub const MAX_CLIENT_REF: usize = 128;

/// An exec id: `exe_` plus 32 lower-case hex digits.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ExecId(String);

impl ExecId {
    /// A fresh random id.
    pub fn random() -> Result<Self, ExecError> {
        let mut b = [0u8; 16];
        getrandom::fill(&mut b).map_err(|_| ExecError::Internal("no randomness".into()))?;
        Ok(Self(format!("exe_{}", crate::hex(&b))))
    }

    /// Parses an id from untrusted text.
    pub fn parse(s: &str) -> Result<Self, ExecError> {
        let rest = s
            .strip_prefix("exe_")
            .ok_or_else(|| ExecError::invalid("exec_id", "bad exec id"))?;
        if rest.len() == 32 && rest.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            Ok(Self(s.to_string()))
        } else {
            Err(ExecError::invalid("exec_id", "bad exec id"))
        }
    }

    /// The id as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ExecId {
    type Error = ExecError;
    fn try_from(s: String) -> Result<Self, ExecError> {
        ExecId::parse(&s)
    }
}

impl From<ExecId> for String {
    fn from(i: ExecId) -> String {
        i.0
    }
}

impl fmt::Display for ExecId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Resource limits for one exec. Each is a ceiling; `None` means "the tier's default".
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecLimits {
    /// CPU seconds (wasm: converted to an instruction budget).
    #[serde(default)]
    pub cpu_seconds: Option<u32>,
    /// Memory in MiB.
    #[serde(default)]
    pub memory_mib: Option<u32>,
    /// Processes/threads.
    #[serde(default)]
    pub pids: Option<u32>,
    /// Largest file the exec may write, in MiB.
    #[serde(default)]
    pub file_size_mib: Option<u32>,
}

impl ExecLimits {
    /// True when no limit is set.
    pub fn is_empty(&self) -> bool {
        *self == ExecLimits::default()
    }

    /// True when every limit set here is within the same limit in `ceiling` (an unset ceiling
    /// admits nothing set here).
    pub fn within(&self, ceiling: &ExecLimits) -> bool {
        let ok = |v: Option<u32>, c: Option<u32>| match (v, c) {
            (None, _) => true,
            (Some(_), None) => false,
            (Some(v), Some(c)) => v <= c,
        };
        ok(self.cpu_seconds, ceiling.cpu_seconds)
            && ok(self.memory_mib, ceiling.memory_mib)
            && ok(self.pids, ceiling.pids)
            && ok(self.file_size_mib, ceiling.file_size_mib)
    }
}

/// What to run. Built from untrusted JSON; [`ExecRequest::validate`] is the single gate and every
/// backend calls it again (a backend never trusts its caller).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExecRequest {
    /// The program and its arguments, never a shell string. `argv[0]` is an absolute path
    /// (container, micro-VM and process tiers) or a content-addressed artifact `sha256:<64 hex>`
    /// (the wasm tier).
    pub argv: Vec<String>,
    /// Standard input, at most [`MAX_STDIN`] bytes.
    pub stdin: Vec<u8>,
    /// Non-secret environment. Values are never audited and never logged.
    pub env: BTreeMap<String, String>,
    /// Working directory (absolute), when the tier has one.
    pub cwd: Option<String>,
    /// Wall-clock limit in milliseconds. The manager fills in and clamps it.
    pub timeout_ms: Option<u64>,
    /// Resource limits.
    pub limits: ExecLimits,
    /// Ask for a display. Headless tiers refuse `true`.
    pub display: bool,
    /// Freeze the exec while a human holds the Computer (tiers with a human: yes, default `true`).
    pub pause_on_takeover: bool,
    /// Kill the exec when the event stream's client disconnects (default `false`).
    pub kill_on_disconnect: bool,
    /// A caller-chosen idempotency key, `[A-Za-z0-9:_.-]{1,128}`.
    pub client_ref: Option<String>,
    /// A named capability profile configured by the operator (preopens, egress). The caller picks
    /// a name; it can never supply the capabilities themselves.
    pub profile: Option<String>,
}

impl ExecRequest {
    /// A request for `argv` and nothing else.
    pub fn new(argv: &[&str]) -> Self {
        Self {
            argv: argv.iter().map(|s| (*s).to_string()).collect(),
            stdin: Vec::new(),
            env: BTreeMap::new(),
            cwd: None,
            timeout_ms: None,
            limits: ExecLimits::default(),
            display: false,
            pause_on_takeover: true,
            kill_on_disconnect: false,
            client_ref: None,
            profile: None,
        }
    }

    /// Builder: stdin.
    #[must_use]
    pub fn with_stdin(mut self, stdin: impl Into<Vec<u8>>) -> Self {
        self.stdin = stdin.into();
        self
    }

    /// Builder: timeout.
    #[must_use]
    pub fn with_timeout_ms(mut self, ms: u64) -> Self {
        self.timeout_ms = Some(ms);
        self
    }

    /// Builder: limits.
    #[must_use]
    pub fn with_limits(mut self, limits: ExecLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Checks every bound. Returns the first problem found, naming the field and never echoing the
    /// value.
    pub fn validate(&self) -> Result<(), ExecError> {
        let bad = |f: &'static str, m: &'static str| Err(ExecError::invalid(f, m));
        if self.argv.is_empty() || self.argv.len() > MAX_ARGS {
            return bad("argv", "1 to 64 arguments");
        }
        for a in &self.argv {
            if a.len() > MAX_ARG_LEN {
                return bad("argv", "argument longer than 4096 bytes");
            }
            if a.as_bytes().contains(&0) {
                return bad("argv", "argument contains NUL");
            }
        }
        let prog = &self.argv[0];
        if !(prog.starts_with('/') || is_artifact_ref(prog)) {
            return bad(
                "argv",
                "the program must be an absolute path or sha256:<64 hex>",
            );
        }
        if self.stdin.len() > MAX_STDIN {
            return bad("stdin", "larger than 1 MiB");
        }
        if self.env.len() > MAX_ENV {
            return bad("env", "more than 64 variables");
        }
        for (k, v) in &self.env {
            let name_ok = !k.is_empty()
                && k.len() <= 128
                && !k.as_bytes()[0].is_ascii_digit()
                && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
            if !name_ok {
                return bad("env", "bad variable name");
            }
            if v.len() > MAX_ENV_VALUE || v.as_bytes().contains(&0) {
                return bad("env", "bad variable value");
            }
        }
        if let Some(c) = &self.cwd {
            if !c.starts_with('/') || c.len() > MAX_ARG_LEN || c.as_bytes().contains(&0) {
                return bad("cwd", "must be an absolute path without NUL");
            }
        }
        if self.timeout_ms == Some(0) {
            return bad("timeout_ms", "must be positive");
        }
        let l = &self.limits;
        if [l.cpu_seconds, l.memory_mib, l.pids, l.file_size_mib].contains(&Some(0)) {
            return bad("limits", "a limit of zero");
        }
        if let Some(r) = &self.client_ref {
            if !valid_token(r, MAX_CLIENT_REF, true) {
                return bad("client_ref", "[A-Za-z0-9:_.-]{1,128}");
            }
        }
        if let Some(p) = &self.profile {
            if !valid_token(p, 64, false) {
                return bad("profile", "[A-Za-z0-9_.-]{1,64}");
            }
        }
        Ok(())
    }
}

/// `sha256:<64 lower-case hex>`.
pub fn is_artifact_ref(s: &str) -> bool {
    s.strip_prefix("sha256:")
        .is_some_and(|h| h.len() == 64 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

fn valid_token(s: &str, max: usize, colon: bool) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-') || (colon && b == b':')
        })
}

/// The JSON form of a request (what the gateway accepts). `stdin` is text, `stdin_b64` is bytes;
/// giving both is an error.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct ExecRequestWire {
    /// See [`ExecRequest::argv`].
    pub argv: Vec<String>,
    /// UTF-8 stdin.
    pub stdin: Option<String>,
    /// Base64 stdin.
    pub stdin_b64: Option<String>,
    /// See [`ExecRequest::env`].
    pub env: BTreeMap<String, String>,
    /// See [`ExecRequest::cwd`].
    pub cwd: Option<String>,
    /// See [`ExecRequest::timeout_ms`].
    pub timeout_ms: Option<u64>,
    /// See [`ExecRequest::limits`].
    pub limits: ExecLimits,
    /// See [`ExecRequest::display`].
    pub display: bool,
    /// See [`ExecRequest::pause_on_takeover`]; absent means `true`.
    pub pause_on_takeover: Option<bool>,
    /// See [`ExecRequest::kill_on_disconnect`].
    pub kill_on_disconnect: bool,
    /// See [`ExecRequest::client_ref`].
    pub client_ref: Option<String>,
    /// See [`ExecRequest::profile`].
    pub profile: Option<String>,
}

impl TryFrom<ExecRequestWire> for ExecRequest {
    type Error = ExecError;
    fn try_from(w: ExecRequestWire) -> Result<Self, ExecError> {
        let stdin = match (w.stdin, w.stdin_b64) {
            (Some(_), Some(_)) => {
                return Err(ExecError::invalid(
                    "stdin",
                    "give stdin or stdin_b64, not both",
                ))
            }
            (Some(s), None) => s.into_bytes(),
            (None, Some(b)) => crate::event::base64_decode(&b)
                .ok_or_else(|| ExecError::invalid("stdin_b64", "not base64"))?,
            (None, None) => Vec::new(),
        };
        let r = ExecRequest {
            argv: w.argv,
            stdin,
            env: w.env,
            cwd: w.cwd,
            timeout_ms: w.timeout_ms,
            limits: w.limits,
            display: w.display,
            pause_on_takeover: w.pause_on_takeover.unwrap_or(true),
            kill_on_disconnect: w.kill_on_disconnect,
            client_ref: w.client_ref,
            profile: w.profile,
        };
        r.validate()?;
        Ok(r)
    }
}

/// Why an exec was not started or could not be found. The codes are stable wire strings.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ExecError {
    /// A field is out of bounds. Never carries the value.
    Invalid {
        /// Field name.
        field: &'static str,
        /// What is wrong.
        why: &'static str,
    },
    /// The tier cannot do what was asked (a limit it does not enforce, a display, a cwd).
    Unsupported(&'static str),
    /// A concurrency or rate limit.
    Busy(&'static str),
    /// The audit could not be made durable; nothing was started.
    AuditUnavailable,
    /// No such exec for this tenant.
    NotFound,
    /// The same `client_ref` was used for a different request.
    ClientRefConflict,
    /// The artifact (module, component) is not in the cache or failed verification.
    Artifact(String),
    /// The backend failed to start the exec.
    Backend(String),
    /// A bug or an exhausted OS resource.
    Internal(String),
}

impl ExecError {
    /// A validation error.
    pub fn invalid(field: &'static str, why: &'static str) -> Self {
        ExecError::Invalid { field, why }
    }

    /// The stable wire code.
    pub fn code(&self) -> &'static str {
        match self {
            ExecError::Invalid { .. } => "invalid_request",
            ExecError::Unsupported(_) => "unsupported",
            ExecError::Busy(_) => "busy",
            ExecError::AuditUnavailable => "audit_unavailable",
            ExecError::NotFound => "not_found",
            ExecError::ClientRefConflict => "client_ref_conflict",
            ExecError::Artifact(_) => "artifact",
            ExecError::Backend(_) => "backend_error",
            ExecError::Internal(_) => "internal",
        }
    }
}

impl fmt::Display for ExecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExecError::Invalid { field, why } => write!(f, "invalid {field}: {why}"),
            ExecError::Unsupported(w) => write!(f, "unsupported: {w}"),
            ExecError::Busy(w) => write!(f, "busy: {w}"),
            ExecError::AuditUnavailable => f.write_str("audit unavailable"),
            ExecError::NotFound => f.write_str("not found"),
            ExecError::ClientRefConflict => {
                f.write_str("client_ref reused for a different request")
            }
            ExecError::Artifact(w) => write!(f, "artifact: {w}"),
            ExecError::Backend(w) => write!(f, "backend: {w}"),
            ExecError::Internal(w) => write!(f, "internal: {w}"),
        }
    }
}

impl std::error::Error for ExecError {}
