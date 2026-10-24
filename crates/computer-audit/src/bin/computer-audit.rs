//! `computer-audit`: verify a Computer's durable audit log against its signed external anchors.
//!
//! ```text
//! computer-audit verify <log> <anchors> --pubkey <KEY|@FILE|FILE> [--pubkey ...]
//!                       [--witness FILE] [--require-sealed] [--max-unanchored N]
//!                       [--computer ID] [--json]
//! computer-audit keygen <private-key-file> [--name NAME]
//! computer-audit pubkey <private-key-file>
//! ```
//!
//! Exit codes:
//!
//! | code | meaning |
//! |---|---|
//! | 0 | verified (and sealed, with `--require-sealed`) |
//! | 2 | usage error |
//! | 3 | an input could not be read (missing file, permissions, a mistyped key) |
//! | 10 | the log's hash chain is broken or a record is unreadable (edit, bit flip, reorder, splice, gap) |
//! | 11 | the log is shorter than an anchor or its seal says (tail cut off) |
//! | 12 | an anchor is forged, foreign, reordered, regressed or broken (bad signature, wrong Computer) |
//! | 13 | anchors are missing, skip a number, are stale, or were rolled back (witness) |
//! | 14 | a valid anchor contradicts the log (history rewritten or forked behind it) |
//! | 15 | consistent but not sealed, and `--require-sealed` was given |

#![forbid(unsafe_code)]

use computer_audit::{
    verify_files, FailureClass, FileKeyProvider, FileVerifyError, KeyProvider, SoftKey,
    VerifierKey, VerifyError, VerifyOptions, Witness, DEFAULT_KEY_NAME,
};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "usage:
  computer-audit verify <log> <anchors> --pubkey <KEY|@FILE|FILE> [--pubkey ...]
                        [--witness FILE] [--require-sealed] [--max-unanchored N] [--computer ID] [--json]
  computer-audit keygen <private-key-file> [--name NAME]
  computer-audit pubkey <private-key-file>";

fn usage(msg: &str) -> ExitCode {
    eprintln!("computer-audit: {msg}\n{USAGE}");
    ExitCode::from(2)
}

fn input_error(msg: impl std::fmt::Display) -> ExitCode {
    eprintln!("computer-audit: {msg}");
    ExitCode::from(3)
}

fn exit_code(e: &VerifyError) -> u8 {
    match e.class() {
        FailureClass::Chain => 10,
        FailureClass::Truncation => 11,
        FailureClass::AnchorInvalid => 12,
        FailureClass::AnchorMissing => 13,
        FailureClass::Mismatch => 14,
        FailureClass::NotSealed => 15,
    }
}

fn load_key(arg: &str) -> Result<VerifierKey, String> {
    let text = if let Some(p) = arg.strip_prefix('@') {
        std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"))?
    } else if arg.contains('+') && !Path::new(arg).exists() {
        arg.to_string()
    } else {
        std::fs::read_to_string(arg).map_err(|e| format!("{arg}: {e}"))?
    };
    let text = text.trim();
    if text.starts_with("PRIVATE+KEY+") {
        return SoftKey::parse_private(text)
            .and_then(|k| k.verifier())
            .map_err(|e| e.to_string());
    }
    VerifierKey::parse(text).map_err(|e| e.to_string())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(format!(".tmp.{}", std::process::id()));
    let tmp = PathBuf::from(tmp);
    {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)?;
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::File::open(dir)?.sync_all()?;
    }
    Ok(())
}

fn verify(args: &[String]) -> ExitCode {
    let mut positional = Vec::new();
    let mut keys = Vec::new();
    let (mut witness_path, mut computer) = (None::<PathBuf>, None::<String>);
    let (mut require_sealed, mut json) = (false, false);
    let mut max_unanchored = None::<u64>;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--pubkey" => match it.next() {
                Some(v) => match load_key(v) {
                    Ok(k) => keys.push(k),
                    Err(e) => return input_error(format!("--pubkey: {e}")),
                },
                None => return usage("--pubkey needs a value"),
            },
            "--witness" => match it.next() {
                Some(v) => witness_path = Some(PathBuf::from(v)),
                None => return usage("--witness needs a file"),
            },
            "--computer" => match it.next() {
                Some(v) => computer = Some(v.clone()),
                None => return usage("--computer needs an id"),
            },
            "--max-unanchored" => match it.next().and_then(|v| v.parse().ok()) {
                Some(n) => max_unanchored = Some(n),
                None => return usage("--max-unanchored needs a number"),
            },
            "--require-sealed" => require_sealed = true,
            "--json" => json = true,
            s if s.starts_with("--") => return usage(&format!("unknown option {s}")),
            _ => positional.push(a.clone()),
        }
    }
    let [log, anchors] = positional.as_slice() else {
        return usage("verify needs <log> and <anchors>");
    };
    if keys.is_empty() {
        return usage("at least one --pubkey is required: anchors are only meaningful against a key you trust");
    }
    let mut opts = VerifyOptions::new(keys);
    opts.require_sealed = require_sealed;
    opts.max_unanchored = max_unanchored;
    opts.expect_computer = computer;
    if let Some(p) = &witness_path {
        match std::fs::read_to_string(p) {
            Ok(t) => match serde_json::from_str::<Witness>(&t) {
                Ok(w) => opts.witness = Some(w),
                Err(e) => return input_error(format!("{}: not a witness file: {e}", p.display())),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return input_error(format!("{}: {e}", p.display())),
        }
    }
    match verify_files(Path::new(log), Path::new(anchors), &opts) {
        Ok(report) => {
            if let (Some(p), Some(w)) = (&witness_path, &report.witness) {
                if let Some(old) = &opts.witness {
                    if old.computer != w.computer {
                        return usage("the witness file belongs to another Computer");
                    }
                }
                let text = serde_json::to_string_pretty(w).unwrap_or_default();
                if let Err(e) = write_atomic(p, format!("{text}\n").as_bytes()) {
                    return input_error(format!("{}: {e}", p.display()));
                }
            }
            if json {
                println!("{}", serde_json::json!({ "ok": true, "report": report }));
            } else {
                println!(
                    "OK computer={} events={} head={} anchors={} newest_anchor={} anchored={} unanchored_tail={} sealed={}",
                    report.computer,
                    report.events,
                    report.head,
                    report.anchors,
                    report.newest_anchor_seq.map_or_else(|| "-".to_string(), |n| n.to_string()),
                    report.anchored_size,
                    report.unanchored_tail,
                    report.sealed
                );
                if report.log_torn_tail_bytes > 0 {
                    eprintln!(
                        "warning: the log ends in an unterminated fragment of {} bytes (a crash during an append); it was ignored",
                        report.log_torn_tail_bytes
                    );
                }
                if report.anchors_torn_tail_bytes > 0 {
                    eprintln!(
                        "warning: the anchor file ends in an unterminated fragment of {} bytes; it was ignored",
                        report.anchors_torn_tail_bytes
                    );
                }
                if !report.sealed {
                    eprintln!("note: the record is not sealed (the Computer is still running, or it crashed before closing)");
                }
            }
            ExitCode::SUCCESS
        }
        Err(FileVerifyError::Input(e)) => input_error(e),
        Err(FileVerifyError::Failed(e)) => {
            let code = exit_code(&e);
            if json {
                println!(
                    "{}",
                    serde_json::json!({ "ok": false, "error": { "code": e.code(), "exit": code, "message": e.to_string() } })
                );
            } else {
                eprintln!("FAIL {}: {e}", e.code());
            }
            ExitCode::from(code)
        }
    }
}

fn keygen(args: &[String]) -> ExitCode {
    let mut path = None;
    let mut name = DEFAULT_KEY_NAME.to_string();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--name" => match it.next() {
                Some(v) => name = v.clone(),
                None => return usage("--name needs a value"),
            },
            s if s.starts_with("--") => return usage(&format!("unknown option {s}")),
            _ => path = Some(PathBuf::from(a)),
        }
    }
    let Some(path) = path else {
        return usage("keygen needs an output file");
    };
    match FileKeyProvider::create(&path, &name).and_then(|k| k.verifier()) {
        Ok(v) => {
            println!("{}", v.encode());
            eprintln!("wrote the private key to {} (mode 0600). Keep it OUT of the audit and anchor directories.", path.display());
            ExitCode::SUCCESS
        }
        Err(e) => input_error(e),
    }
}

fn pubkey(args: &[String]) -> ExitCode {
    let [path] = args else {
        return usage("pubkey needs a private key file");
    };
    match FileKeyProvider::load(Path::new(path), &[]).and_then(|k| k.verifier()) {
        Ok(v) => {
            println!("{}", v.encode());
            ExitCode::SUCCESS
        }
        Err(e) => input_error(e),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("verify") => verify(&args[1..]),
        Some("keygen") => keygen(&args[1..]),
        Some("pubkey") => pubkey(&args[1..]),
        Some("help" | "--help" | "-h") => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        _ => usage("unknown or missing subcommand"),
    }
}
