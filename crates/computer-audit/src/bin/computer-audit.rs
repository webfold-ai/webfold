//! `computer-audit`: verify a Computer's durable audit log against its signed external anchors.
//!
//! ```text
//! computer-audit verify <log> <anchors> (--pubkey <KEY|@FILE|FILE> ... | --trust FILE)
//!                       [--witness FILE] [--require-sealed] [--max-unanchored N]
//!                       [--computer ID] [--json]
//! computer-audit keygen (<private-key-file> | KLEIS) [--name NAME]
//! computer-audit pubkey (<private-key-file> | KLEIS)
//! computer-audit rotate (<old-private-key-file> | KLEIS) --new <KEY|@FILE|FILE> --effective MS
//!                       [--grace MS] [--seq N] [--trust FILE]
//!
//! KLEIS = --kleis URL --kleis-token-file FILE --kleis-path PATH   (the key lives in kleis)
//! computer-audit trust <trust-list.json>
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
//! | 16 | `trust`: the list parses, but a rotation note in it is not trusted (see the output) |

#![forbid(unsafe_code)]

use computer_audit::{
    verify_files, AutoHttp, FailureClass, FileKeyProvider, FileVerifyError, KeyProvider, KleisHttp,
    KleisKeyProvider, KleisLocation, PlainHttp, RotationNote, SoftKey, TlsHttp, TlsOptions,
    TrustSet, VerifierKey, VerifyError, VerifyOptions, Witness, DEFAULT_KEY_NAME,
};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "usage:
  computer-audit verify <log> <anchors> (--pubkey <KEY|@FILE|FILE> [--pubkey ...] | --trust FILE)
                        [--witness FILE] [--require-sealed] [--max-unanchored N] [--computer ID] [--json]
  computer-audit keygen (<private-key-file> | KLEIS) [--name NAME]
  computer-audit pubkey (<private-key-file> | KLEIS)
  computer-audit rotate (<old-private-key-file> | KLEIS) --new <KEY|@FILE|FILE> --effective MS [--grace MS] [--seq N] [--trust FILE]
    KLEIS = --kleis URL --kleis-token-file FILE --kleis-path PATH   (the key is a secret in kleis, not a file)
  computer-audit trust <trust-list.json>";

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
    let mut trust: Option<TrustSet> = None;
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
            "--trust" => match it.next() {
                Some(v) if trust.is_none() => match load_trust(Path::new(v)) {
                    Ok(t) => trust = Some(t),
                    Err(e) => return input_error(format!("--trust: {e}")),
                },
                Some(_) => return usage("--trust may be given once"),
                None => return usage("--trust needs a file"),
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
    if keys.is_empty() && trust.is_none() {
        return usage("at least one --pubkey (or a --trust list) is required: anchors are only meaningful against a key you trust");
    }
    let mut opts = VerifyOptions::new(keys);
    opts.trust = trust;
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

/// `--kleis URL --kleis-token-file FILE --kleis-path PATH`, picked out of `args`; the rest are
/// returned in order.
fn take_kleis(args: &[String]) -> Result<(Option<KleisLocation>, Vec<String>), String> {
    let (mut url, mut tok, mut path) = (None, None, None);
    let mut rest = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--kleis" => url = it.next().cloned(),
            "--kleis-token-file" => tok = it.next().cloned(),
            "--kleis-path" => path = it.next().cloned(),
            _ => rest.push(a.clone()),
        }
    }
    match (url, tok, path) {
        (None, None, None) => Ok((None, rest)),
        (Some(url), Some(tok), Some(path)) => Ok((
            Some(KleisLocation {
                url,
                token_file: PathBuf::from(tok),
                path,
            }),
            rest,
        )),
        _ => Err("--kleis, --kleis-token-file and --kleis-path go together".into()),
    }
}

fn kleis_transport(loc: &KleisLocation) -> Result<Box<AutoHttp>, String> {
    let tls = if loc.url.starts_with("https://") {
        Some(TlsHttp::new(TlsOptions::default()).map_err(|e| e.to_string())?)
    } else {
        None
    };
    Ok(Box::new(AutoHttp::new(PlainHttp::default(), tls)))
}

fn kleis_client(loc: &KleisLocation) -> Result<KleisHttp, String> {
    let token = KleisHttp::token_from_file(&loc.token_file).map_err(|e| e.to_string())?;
    KleisHttp::new(&loc.url, token, kleis_transport(loc)?).map_err(|e| e.to_string())
}

fn keygen(args: &[String]) -> ExitCode {
    let (kleis, args) = match take_kleis(args) {
        Ok(x) => x,
        Err(e) => return usage(&e),
    };
    if let Some(loc) = kleis {
        let mut name = DEFAULT_KEY_NAME.to_string();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            match a.as_str() {
                "--name" => match it.next() {
                    Some(v) => name = v.clone(),
                    None => return usage("--name needs a value"),
                },
                _ => return usage("keygen with --kleis takes only --name"),
            }
        }
        let client = match kleis_client(&loc) {
            Ok(c) => c,
            Err(e) => return input_error(e),
        };
        return match KleisKeyProvider::create(&client, &loc.path, &name).and_then(|k| k.verifier())
        {
            Ok(v) => {
                println!("{}", v.encode());
                eprintln!(
                    "stored the private key in kleis at {} (it exists nowhere else)",
                    loc.path
                );
                ExitCode::SUCCESS
            }
            Err(e) => input_error(e),
        };
    }
    keygen_file(&args)
}

fn keygen_file(args: &[String]) -> ExitCode {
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

fn load_trust(path: &Path) -> Result<TrustSet, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    TrustSet::from_json(&text).map_err(|e| e.to_string())
}

/// `rotate`: signs a rotation note with the key being retired. Prints the note (base64, one
/// line); with `--trust FILE` also adds it to that trust list (created if missing).
fn rotate(args: &[String]) -> ExitCode {
    let (kleis, args) = match take_kleis(args) {
        Ok(x) => x,
        Err(e) => return usage(&e),
    };
    let args = &args[..];
    let (mut old, mut new, mut trust_path) = (None::<PathBuf>, None::<String>, None::<PathBuf>);
    let (mut effective, mut grace, mut seq) = (None::<u64>, 0u64, 0u64);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let num = |v: Option<&String>| v.and_then(|v| v.parse::<u64>().ok());
        match a.as_str() {
            "--new" => new = it.next().cloned(),
            "--effective" => match num(it.next()) {
                Some(n) => effective = Some(n),
                None => return usage("--effective needs milliseconds since the Unix epoch"),
            },
            "--grace" => match num(it.next()) {
                Some(n) => grace = n,
                None => return usage("--grace needs milliseconds"),
            },
            "--seq" => match num(it.next()) {
                Some(n) => seq = n,
                None => return usage("--seq needs a number"),
            },
            "--trust" => trust_path = it.next().map(PathBuf::from),
            s if s.starts_with("--") => return usage(&format!("unknown option {s}")),
            _ => old = Some(PathBuf::from(a)),
        }
    }
    let (Some(new), Some(effective)) = (new, effective) else {
        return usage("rotate needs the old key, --new and --effective");
    };
    let signer: Box<dyn KeyProvider> = match (&kleis, old) {
        (Some(loc), None) => match kleis_client(loc)
            .and_then(|c| KleisKeyProvider::load(&c, &loc.path).map_err(|e| e.to_string()))
        {
            Ok(k) => Box::new(k),
            Err(e) => return input_error(format!("old key from kleis: {e}")),
        },
        (None, Some(old)) => match FileKeyProvider::load(&old, &[]) {
            Ok(k) => Box::new(k),
            Err(e) => return input_error(format!("{}: {e}", old.display())),
        },
        _ => return usage("give the old key as a file or as --kleis options, not both"),
    };
    let new_key = match load_key(&new) {
        Ok(k) => k,
        Err(e) => return input_error(format!("--new: {e}")),
    };
    let note = match RotationNote::sign(seq, &new_key, effective, grace, signer.as_ref()) {
        Ok(n) => n,
        Err(e) => return input_error(e),
    };
    if let Some(p) = trust_path {
        let mut set = match std::fs::read_to_string(&p) {
            Ok(t) => match TrustSet::from_json(&t) {
                Ok(s) => s,
                Err(e) => return input_error(format!("{}: {e}", p.display())),
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let mut s = TrustSet::new();
                match signer.verifier() {
                    Ok(v) => s.pin(v, computer_audit::KeyWindow::FOREVER),
                    Err(e) => return input_error(e),
                }
                s
            }
            Err(e) => return input_error(format!("{}: {e}", p.display())),
        };
        if let Err(e) = set.add_rotation(note.clone()) {
            return input_error(e);
        }
        if !set.rejected_notes().is_empty() {
            return input_error(format!(
                "the new note is not signed by a key this trust list trusts at {effective}; {} not written",
                p.display()
            ));
        }
        if let Err(e) = write_atomic(&p, format!("{}\n", set.to_json()).as_bytes()) {
            return input_error(format!("{}: {e}", p.display()));
        }
        eprintln!("added to {}", p.display());
    }
    println!("{}", note.to_base64());
    ExitCode::SUCCESS
}

/// `trust`: shows the effective keys and windows of a trust list and any note that is not trusted.
fn trust_show(args: &[String]) -> ExitCode {
    let [path] = args else {
        return usage("trust needs a trust list file");
    };
    let set = match load_trust(Path::new(path)) {
        Ok(s) => s,
        Err(e) => return input_error(e),
    };
    for k in set.keys() {
        let w = k.window;
        println!(
            "{} from={} until={} revoked_at={} via={}",
            k.key.encode(),
            w.valid_from_ms,
            w.valid_until_ms
                .map_or_else(|| "-".to_string(), |n| n.to_string()),
            w.revoked_at_ms
                .map_or_else(|| "-".to_string(), |n| n.to_string()),
            k.derived_from.as_ref().map_or_else(
                || "pinned".to_string(),
                |d| format!("rotation {} by {}", d.seq, d.signer_name)
            )
        );
    }
    for r in set.rejected_notes() {
        eprintln!(
            "NOT TRUSTED rotation {} to {}: {}",
            r.seq, r.new_key, r.reason
        );
    }
    if set.rejected_notes().is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(16)
    }
}

fn pubkey(args: &[String]) -> ExitCode {
    let (kleis, args) = match take_kleis(args) {
        Ok(x) => x,
        Err(e) => return usage(&e),
    };
    if let Some(loc) = kleis {
        return match kleis_client(&loc)
            .and_then(|c| KleisKeyProvider::load(&c, &loc.path).map_err(|e| e.to_string()))
            .and_then(|k| k.verifier().map_err(|e| e.to_string()))
        {
            Ok(v) => {
                println!("{}", v.encode());
                ExitCode::SUCCESS
            }
            Err(e) => input_error(e),
        };
    }
    let [path] = args.as_slice() else {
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
        Some("rotate") => rotate(&args[1..]),
        Some("trust") => trust_show(&args[1..]),
        Some("help" | "--help" | "-h") => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        _ => usage("unknown or missing subcommand"),
    }
}
