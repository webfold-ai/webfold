//! Per-exec audit: a hash-chained record of what ran, with what limits, and how it ended.
//!
//! This is a separate chain from a Computer's takeover log (`computer-takeover` is a pure state
//! machine over one desktop; an exec may have no desktop at all). Each record commits to the one
//! before it, so editing, removing, reordering or splicing breaks every hash after it; truncating
//! the tail is detectable only against an externally held head, as for the takeover log.
//!
//! What is recorded by default is **digests**, not content: the SHA-256 of argv, of the sorted
//! environment *names*, and of stdin, plus stdin's length. Environment values are never recorded.
//! [`AuditDetail`] can add argv, or argv and stdin, for deployments that need them.

use crate::event::CancelReason;
use crate::request::{ExecLimits, ExecRequest};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

const DOMAIN: &[u8] = b"ptyktos.computer-exec.audit.v1";
const GENESIS: &[u8] = b"ptyktos.computer-exec.genesis.v1";

/// How much of a request the audit keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuditDetail {
    /// Digests only (the default).
    #[default]
    Hash,
    /// Digests, and argv.
    Argv,
    /// Digests, argv and stdin.
    ArgvAndStdin,
}

/// What happened, as recorded.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
#[allow(clippy::large_enum_variant)] // records are short-lived and written once
pub enum AuditBody {
    /// Admitted and started.
    ExecStarted {
        /// Public id of the token.
        token_id: String,
        /// Takeover epoch at admission.
        epoch: u64,
        /// The Computer, if any.
        computer: Option<String>,
        /// The tier.
        tier: String,
        /// SHA-256 of the argv (length-prefixed).
        argv_sha256: String,
        /// SHA-256 of the sorted environment variable *names*.
        env_names_sha256: String,
        /// SHA-256 of stdin.
        stdin_sha256: String,
        /// Length of stdin.
        stdin_len: u64,
        /// Working directory.
        cwd: Option<String>,
        /// Limits as applied (after defaults and clamps).
        limits: ExecLimits,
        /// Wall-clock limit as applied.
        timeout_ms: u64,
        /// Whether a display was asked for.
        display: bool,
        /// The caller's idempotency key.
        client_ref: Option<String>,
        /// The capability profile.
        profile: Option<String>,
        /// argv, when the detail level says so.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        argv: Option<Vec<String>>,
        /// stdin (base64), when the detail level says so.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stdin_b64: Option<String>,
    },
    /// Ended by itself, failed, or hit a limit.
    ExecExited {
        /// Exit code.
        code: Option<i32>,
        /// Terminating signal.
        signal: Option<i32>,
        /// Error code (limit or failure).
        error: Option<String>,
        /// Stdout bytes delivered.
        stdout_bytes: u64,
        /// Stderr bytes delivered.
        stderr_bytes: u64,
        /// Whether output was cut.
        truncated: bool,
    },
    /// Stopped from outside.
    ExecCancelled {
        /// Why.
        reason: CancelReason,
        /// Stdout bytes delivered.
        stdout_bytes: u64,
        /// Stderr bytes delivered.
        stderr_bytes: u64,
        /// Whether output was cut.
        truncated: bool,
    },
    /// Frozen for a human.
    ExecFrozen {
        /// Takeover epoch.
        epoch: u64,
    },
    /// Thawed.
    ExecThawed {
        /// Takeover epoch.
        epoch: u64,
    },
}

/// One chained record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuditRecord {
    /// Position, from 0.
    pub seq: u64,
    /// Wall-clock milliseconds since the Unix epoch.
    pub wall_ms: u64,
    /// The tenant.
    pub tenant: String,
    /// The exec.
    pub exec_id: String,
    /// What happened.
    pub body: AuditBody,
    /// Hex digest of the previous record (the genesis digest for 0).
    pub prev: String,
    /// Hex digest over every field above.
    pub hash: String,
}

fn hex32(d: [u8; 32]) -> String {
    crate::hex(&d)
}

/// The digest an empty chain starts from, bound to `context` (the gateway instance or log name).
pub fn genesis(context: &str) -> String {
    let mut h = Sha256::new();
    h.update(GENESIS);
    h.update((context.len() as u64).to_be_bytes());
    h.update(context.as_bytes());
    hex32(h.finalize().into())
}

impl AuditRecord {
    /// The digest this record should carry.
    pub fn compute_hash(&self) -> String {
        let body = serde_json::to_string(&(
            self.seq,
            self.wall_ms,
            &self.tenant,
            &self.exec_id,
            &self.body,
        ))
        .unwrap_or_default();
        let mut h = Sha256::new();
        h.update(DOMAIN);
        h.update(self.prev.as_bytes());
        h.update((body.len() as u64).to_be_bytes());
        h.update(body.as_bytes());
        hex32(h.finalize().into())
    }
}

/// Why verification failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChainError {
    /// Index of the first bad record.
    pub index: usize,
    /// What was wrong.
    pub reason: &'static str,
}

/// Verifies a complete log from its first record; returns the head digest.
pub fn verify_chain(context: &str, records: &[AuditRecord]) -> Result<String, ChainError> {
    let mut prev = genesis(context);
    for (index, r) in records.iter().enumerate() {
        let bad = |reason| Err(ChainError { index, reason });
        if r.seq != index as u64 {
            return bad("sequence number is not contiguous");
        }
        if r.prev != prev {
            return bad("previous-digest link does not match");
        }
        if r.compute_hash() != r.hash {
            return bad("record digest does not match its content");
        }
        prev = r.hash.clone();
    }
    Ok(prev)
}

/// Where records become durable.
pub trait AuditSink: Send {
    /// Makes `rec` durable. `Ok` means durable; on `Err` nothing was written.
    fn append(&mut self, rec: &AuditRecord) -> Result<(), String>;
}

/// An in-memory sink, shareable so tests can read what was written.
#[derive(Clone, Default)]
pub struct MemoryAudit {
    inner: Arc<Mutex<(Vec<AuditRecord>, bool)>>,
}

impl MemoryAudit {
    /// An empty sink.
    pub fn new() -> Self {
        Self::default()
    }
    /// Everything written so far.
    pub fn records(&self) -> Vec<AuditRecord> {
        self.inner.lock().map(|g| g.0.clone()).unwrap_or_default()
    }
    /// Makes every later append fail (or succeed again).
    pub fn set_failing(&self, fail: bool) {
        if let Ok(mut g) = self.inner.lock() {
            g.1 = fail;
        }
    }
}

impl AuditSink for MemoryAudit {
    fn append(&mut self, rec: &AuditRecord) -> Result<(), String> {
        let mut g = self.inner.lock().map_err(|_| "poisoned".to_string())?;
        if g.1 {
            return Err("sink failing".into());
        }
        g.0.push(rec.clone());
        Ok(())
    }
}

/// An append-only JSON-lines file, `fsync`ed per record. Opening an existing file verifies its
/// chain and continues it; a file that does not verify is refused.
pub struct FileAudit {
    file: File,
}

impl FileAudit {
    /// Opens (creating `0600`) and returns the sink with the chain tail to resume from.
    pub fn open(path: &Path, context: &str) -> Result<(Self, Tail), String> {
        use std::os::unix::fs::OpenOptionsExt;
        let existing = match File::open(path) {
            Ok(f) => {
                let mut recs = Vec::new();
                for line in BufReader::new(f).lines() {
                    let line = line.map_err(|e| e.to_string())?;
                    recs.push(
                        serde_json::from_str::<AuditRecord>(&line)
                            .map_err(|_| "audit file has an unreadable record".to_string())?,
                    );
                }
                recs
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(e.to_string()),
        };
        let head = verify_chain(context, &existing)
            .map_err(|e| format!("audit file is damaged at record {}: {}", e.index, e.reason))?;
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| e.to_string())?;
        Ok((
            Self { file },
            Tail {
                next_seq: existing.len() as u64,
                head,
            },
        ))
    }
}

impl AuditSink for FileAudit {
    fn append(&mut self, rec: &AuditRecord) -> Result<(), String> {
        let mut line = serde_json::to_string(rec).map_err(|e| e.to_string())?;
        line.push('\n');
        self.file
            .write_all(line.as_bytes())
            .and_then(|()| self.file.sync_data())
            .map_err(|e| e.to_string())
    }
}

/// Where a chain continues.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tail {
    /// Next sequence number.
    pub next_seq: u64,
    /// Head digest.
    pub head: String,
}

/// Owns the chain state in front of a sink. A failed append does not advance the chain, so the
/// caller may retry or give up cleanly.
pub struct Auditor {
    context: String,
    sink: Mutex<(Box<dyn AuditSink>, Tail)>,
    detail: AuditDetail,
}

impl Auditor {
    /// A fresh chain for `context`.
    pub fn new(context: &str, sink: Box<dyn AuditSink>, detail: AuditDetail) -> Self {
        let tail = Tail {
            next_seq: 0,
            head: genesis(context),
        };
        Self::resume(context, sink, tail, detail)
    }

    /// Continues a chain from `tail` (from [`FileAudit::open`]).
    pub fn resume(
        context: &str,
        sink: Box<dyn AuditSink>,
        tail: Tail,
        detail: AuditDetail,
    ) -> Self {
        Self {
            context: context.to_string(),
            sink: Mutex::new((sink, tail)),
            detail,
        }
    }

    /// The chain's context.
    pub fn context(&self) -> &str {
        &self.context
    }

    /// The detail level.
    pub fn detail(&self) -> AuditDetail {
        self.detail
    }

    /// Appends one record. `Err` leaves the chain unchanged.
    pub fn record(&self, tenant: &str, exec_id: &str, body: AuditBody) -> Result<(), String> {
        let mut g = self.sink.lock().map_err(|_| "audit poisoned".to_string())?;
        let wall_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
        let mut rec = AuditRecord {
            seq: g.1.next_seq,
            wall_ms,
            tenant: tenant.to_string(),
            exec_id: exec_id.to_string(),
            body,
            prev: g.1.head.clone(),
            hash: String::new(),
        };
        rec.hash = rec.compute_hash();
        g.0.append(&rec)?;
        g.1.next_seq += 1;
        g.1.head = rec.hash;
        Ok(())
    }

    /// The `exec_started` body for `req` at this auditor's detail level.
    pub fn started_body(
        &self,
        ctx: &crate::ExecContext,
        tier: &str,
        req: &ExecRequest,
        timeout_ms: u64,
    ) -> AuditBody {
        AuditBody::ExecStarted {
            token_id: ctx.token_id.clone(),
            epoch: ctx.epoch,
            computer: ctx.computer.clone(),
            tier: tier.to_string(),
            argv_sha256: argv_digest(&req.argv),
            env_names_sha256: env_names_digest(req),
            stdin_sha256: hex32(Sha256::digest(&req.stdin).into()),
            stdin_len: req.stdin.len() as u64,
            cwd: req.cwd.clone(),
            limits: req.limits,
            timeout_ms,
            display: req.display,
            client_ref: req.client_ref.clone(),
            profile: req.profile.clone(),
            argv: (self.detail != AuditDetail::Hash).then(|| req.argv.clone()),
            stdin_b64: (self.detail == AuditDetail::ArgvAndStdin)
                .then(|| crate::event::base64_encode(&req.stdin)),
        }
    }
}

/// SHA-256 over the length-prefixed arguments.
pub fn argv_digest(argv: &[String]) -> String {
    let mut h = Sha256::new();
    h.update((argv.len() as u64).to_be_bytes());
    for a in argv {
        h.update((a.len() as u64).to_be_bytes());
        h.update(a.as_bytes());
    }
    hex32(h.finalize().into())
}

fn env_names_digest(req: &ExecRequest) -> String {
    let mut h = Sha256::new();
    h.update((req.env.len() as u64).to_be_bytes());
    for k in req.env.keys() {
        h.update((k.len() as u64).to_be_bytes());
        h.update(k.as_bytes());
    }
    hex32(h.finalize().into())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::{ExecContext, ExecId};

    fn ctx() -> ExecContext {
        ExecContext {
            tenant: "t".into(),
            exec_id: ExecId::random().unwrap(),
            token_id: "tok".into(),
            computer: None,
            epoch: 0,
        }
    }

    #[test]
    fn default_detail_keeps_hashes_never_content_or_env_values() {
        let a = Auditor::new("ctx", Box::new(MemoryAudit::new()), AuditDetail::Hash);
        let mut req = ExecRequest::new(&["/bin/x", "secret-arg"]).with_stdin("secret code");
        req.env.insert("API_MODE".into(), "secret-value".into());
        let b = a.started_body(&ctx(), "wasm", &req, 1000);
        let j = serde_json::to_string(&b).unwrap();
        assert!(!j.contains("secret"), "{j}");
        assert!(j.contains("argv_sha256") && j.contains("stdin_sha256"));
        assert!(!j.contains("\"argv\""));
    }

    #[test]
    fn detail_levels_add_content_but_never_env_values() {
        let mut req = ExecRequest::new(&["/bin/x", "a1"]).with_stdin("code-here");
        req.env.insert("K".into(), "env-value-xyz".into());
        for (d, argv, stdin) in [
            (AuditDetail::Hash, false, false),
            (AuditDetail::Argv, true, false),
            (AuditDetail::ArgvAndStdin, true, true),
        ] {
            let a = Auditor::new("c", Box::new(MemoryAudit::new()), d);
            let j = serde_json::to_string(&a.started_body(&ctx(), "wasm", &req, 5)).unwrap();
            assert_eq!(j.contains("a1"), argv, "{d:?}");
            assert_eq!(
                j.contains(&crate::event::base64_encode(b"code-here")),
                stdin,
                "{d:?}"
            );
            assert!(!j.contains("env-value-xyz"));
        }
    }

    fn chain(n: usize) -> Vec<AuditRecord> {
        let sink = MemoryAudit::new();
        let a = Auditor::new("ctx", Box::new(sink.clone()), AuditDetail::Hash);
        for i in 0..n {
            a.record("t", "exe_x", AuditBody::ExecFrozen { epoch: i as u64 })
                .unwrap();
        }
        sink.records()
    }

    #[test]
    fn the_chain_detects_edit_removal_reorder_splice_and_wrong_context() {
        let c = chain(5);
        assert!(verify_chain("ctx", &c).is_ok());
        assert!(verify_chain("other", &c).is_err());
        let mut e = c.clone();
        e[2].tenant = "evil".into();
        assert_eq!(verify_chain("ctx", &e).unwrap_err().index, 2);
        let mut r = c.clone();
        r.remove(1);
        assert!(verify_chain("ctx", &r).is_err());
        let mut o = c.clone();
        o.swap(1, 2);
        assert!(verify_chain("ctx", &o).is_err());
        let mut s = c.clone();
        s.splice(2..2, chain(1));
        assert!(verify_chain("ctx", &s).is_err());
        // Tail truncation is the documented blind spot.
        assert!(verify_chain("ctx", &c[..3]).is_ok());
    }

    #[test]
    fn a_failed_append_does_not_advance_the_chain() {
        let sink = MemoryAudit::new();
        let a = Auditor::new("c", Box::new(sink.clone()), AuditDetail::Hash);
        a.record("t", "e", AuditBody::ExecFrozen { epoch: 1 })
            .unwrap();
        sink.set_failing(true);
        assert!(a
            .record("t", "e", AuditBody::ExecFrozen { epoch: 2 })
            .is_err());
        sink.set_failing(false);
        a.record("t", "e", AuditBody::ExecFrozen { epoch: 3 })
            .unwrap();
        assert!(verify_chain("c", &sink.records()).is_ok());
        assert_eq!(sink.records().len(), 2);
    }

    #[test]
    fn the_file_sink_resumes_and_refuses_a_damaged_file() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("exec.log");
        {
            let (sink, tail) = FileAudit::open(&p, "c").unwrap();
            let a = Auditor::resume("c", Box::new(sink), tail, AuditDetail::Hash);
            a.record("t", "e", AuditBody::ExecFrozen { epoch: 1 })
                .unwrap();
            a.record("t", "e", AuditBody::ExecThawed { epoch: 1 })
                .unwrap();
        }
        let (sink, tail) = FileAudit::open(&p, "c").unwrap();
        assert_eq!(tail.next_seq, 2);
        let a = Auditor::resume("c", Box::new(sink), tail, AuditDetail::Hash);
        a.record("t", "e", AuditBody::ExecFrozen { epoch: 2 })
            .unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        let recs: Vec<AuditRecord> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert!(verify_chain("c", &recs).is_ok());
        assert!(FileAudit::open(&p, "wrong-context").is_err());
        std::fs::write(&p, text.replace("\"epoch\":1", "\"epoch\":9")).unwrap();
        assert!(FileAudit::open(&p, "c").is_err());
    }
}
