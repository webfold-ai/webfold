//! webfold-scanner — GitHub product-basis competitive scanner CLI.
//!
//! Subcommands:
//!
//! ```text
//!   fetch    <owner/repo> [--dir D]        fetch + unpack repo tarball (HEAD)
//!   scan     <path> [--packs D] [--out D] [--meta owner/repo]
//!   discover --query Q [--max N]           partitioned GitHub repo search
//! ```

#![allow(
    dead_code,
    unused_variables,
    unused_assignments,
    unused_imports,
    clippy::all
)]

use webfold_seo::scanner::{analyze, ghfetch, load_packs, registry, report, scan};

use std::path::PathBuf;

fn main() {
    std::process::exit(run());
}

fn arg_of(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1).cloned())
}

fn run() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else {
        eprintln!("usage: webfold-scanner <fetch|scan|discover> ...");
        return 2;
    };
    let rest = &args[1..];
    let res = match cmd.as_str() {
        "fetch" => cmd_fetch(rest),
        "scan" => cmd_scan(rest),
        "discover" => cmd_discover(rest),
        other => {
            eprintln!("unknown subcommand: {other}");
            return 2;
        }
    };
    match res {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("error: {e:#}");
            1
        }
    }
}

fn cmd_fetch(args: &[String]) -> anyhow::Result<()> {
    let repo = args
        .first()
        .ok_or_else(|| anyhow::anyhow!("fetch <owner/repo> [--dir D]"))?;
    let dir: PathBuf = arg_of(args, "--dir")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".bench-cache"));
    let p = ghfetch::fetch_tarball(repo, &dir)?;
    println!("{}", p.display());
    Ok(())
}

fn cmd_scan(args: &[String]) -> anyhow::Result<()> {
    let path = args
        .first()
        .ok_or_else(|| anyhow::anyhow!("scan <path> [--packs D] [--out D] [--meta owner/repo]"))?
        .clone();
    let packs_dir: PathBuf = arg_of(args, "--packs")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("packs"));
    let out: PathBuf = arg_of(args, "--out")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("evidence"));
    let meta_repo = arg_of(args, "--meta");

    let packs = load_packs(&packs_dir)?;
    println!(
        "packs: {}",
        packs
            .iter()
            .map(|p| format!("{}@v{}", p.id, p.version))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let result = scan::scan_repo(std::path::Path::new(&path), &packs)?;
    let meta = meta_repo.as_deref().and_then(ghfetch::repo_meta);
    let analysis = analyze::analyze(&result, &packs, meta.as_ref());
    let dir = report::write_all(&result, &analysis, &out, meta.as_ref())?;
    println!(
        "{} → {}",
        report::summary_line(&result, &analysis),
        dir.display()
    );
    Ok(())
}

fn cmd_discover(args: &[String]) -> anyhow::Result<()> {
    let query =
        arg_of(args, "--query").ok_or_else(|| anyhow::anyhow!("discover --query Q [--max N]"))?;
    let max: u32 = arg_of(args, "--max")
        .and_then(|m| m.parse().ok())
        .unwrap_or(100);
    ghfetch::discover(&query, max)
}

// keep registry import used (glob/tok_hit re-exports for downstream users)
#[allow(unused_imports)]
use registry as _registry;
