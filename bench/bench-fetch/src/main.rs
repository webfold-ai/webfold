//! bench-fetch: list | check [--remote] | fetch | inventory. All logic is in the library.
use bench_fetch::*;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "usage: bench-fetch [--bench-dir DIR] <command>\n\
  list                          every pinned source, its kind, size and local state\n\
  check [--remote] [id...]      verify what is on disk (no network); --remote also re-downloads\n\
                                into the cache and compares with the pinned digests\n\
  fetch [id...]                 download, verify sha256, install at the pinned local path\n\
  inventory [--rev REV] [--files]  classify every file under bench/ (rules: bench/CLASSES.toml)\n\
env: BENCH_DIR, BENCH_FETCH_CACHE (default bench/.cache/fetch)";

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut explicit: Option<PathBuf> = None;
    if args.first().map(String::as_str) == Some("--bench-dir") {
        if args.len() < 3 {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
        explicit = Some(PathBuf::from(args[1].clone()));
        args.drain(0..2);
    }
    let Some(cmd) = args.first().cloned() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let rest = &args[1..];
    let bench = match find_bench_dir(explicit) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("bench-fetch: {e}");
            return ExitCode::from(2);
        }
    };
    let res = match cmd.as_str() {
        "list" => cmd_list(&bench),
        "check" => {
            let remote = rest.iter().any(|a| a == "--remote");
            let ids: Vec<String> = rest.iter().filter(|a| *a != "--remote").cloned().collect();
            cmd_check(&bench, &ids, remote)
        }
        "fetch" => cmd_fetch(&bench, rest),
        "inventory" => {
            let files = rest.iter().any(|a| a == "--files");
            let rev = rest
                .iter()
                .position(|a| a == "--rev")
                .and_then(|i| rest.get(i + 1))
                .cloned();
            cmd_inventory(&bench, rev.as_deref().unwrap_or("HEAD"), files)
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match res {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("bench-fetch: {e}");
            ExitCode::from(1)
        }
    }
}
