//! `webfold-wizard` command line. Parsing only; the work is in the library.

use std::path::PathBuf;
use std::process::ExitCode;
use webfold_wizard::doctor::{self, Context};
use webfold_wizard::install::{self, DirSource, GhCli, Options, ReleaseSource};
use webfold_wizard::register::{self, Agent};
use webfold_wizard::{pathfix, Error, Result};

const HELP: &str = "webfold-wizard: install webfold, fix PATH, register the MCP server

USAGE: webfold-wizard <command> [options]

COMMANDS
  install          install the latest stable release (checksum required)
  path             put the install directory on PATH for new shells
  register         register webfold-mcp with Claude Code, Codex, Cursor and opencode
  doctor           check install, PATH and agent registrations agree
  all              install, path, register, doctor
  harness-install  cut this host over to the keyed per-task harness: register the
                   `telos` MCP server (telos-hook harness-mcp) and install the
                   PreToolUse gate (telos-hook gate), removing the retired
                   syndesi/harness-gate.sh wiring

OPTIONS
  --home DIR        home directory (default $HOME)
  --bin-dir DIR     install directory (default <home>/.local/bin)
  --agent NAME      claude, codex, cursor, opencode or all (default all)
  --version TAG     release to install (default latest stable)
  --libc gnu|musl   archive flavour (default gnu)
  --repo OWNER/NAME release repository (default webfold-ai/webfold)
  --from-dir DIR    install from a downloaded release directory (needs --version)
  --prune-dead      remove agent entries whose absolute command is missing
  --dry-run         report what would change, write nothing
  --offline         doctor: skip the latest-release check
  --help            this text

ENVIRONMENT
  WEBFOLD_WIZARD_GH   the gh executable (default gh)
";

struct Args {
    cmd: String,
    home: PathBuf,
    bin_dir: PathBuf,
    agents: Vec<Agent>,
    version: Option<String>,
    libc: String,
    repo: String,
    from_dir: Option<PathBuf>,
    prune: bool,
    dry_run: bool,
    offline: bool,
}

fn parse(argv: &[String]) -> Result<Option<Args>> {
    let mut it = argv.iter().skip(1);
    let Some(cmd) = it.next() else {
        return Ok(None);
    };
    if cmd == "--help" || cmd == "-h" || cmd == "help" {
        return Ok(None);
    }
    let home_env = std::env::var_os("HOME").map(PathBuf::from);
    let mut home = home_env;
    let mut bin_dir: Option<PathBuf> = None;
    let mut agents = Agent::ALL.to_vec();
    let (mut version, mut libc, mut repo) =
        (None, "gnu".to_string(), "webfold-ai/webfold".to_string());
    let mut from_dir: Option<PathBuf> = None;
    let (mut prune, mut dry_run, mut offline) = (false, false, false);
    while let Some(a) = it.next() {
        let mut val = |name: &str| -> Result<String> {
            it.next()
                .cloned()
                .ok_or_else(|| Error::new("arguments", format!("{name} needs a value")))
        };
        match a.as_str() {
            "--home" => home = Some(PathBuf::from(val("--home")?)),
            "--bin-dir" => bin_dir = Some(PathBuf::from(val("--bin-dir")?)),
            "--agent" => {
                agents = match val("--agent")?.as_str() {
                    "claude" => vec![Agent::Claude],
                    "codex" => vec![Agent::Codex],
                    "cursor" => vec![Agent::Cursor],
                    "opencode" => vec![Agent::Opencode],
                    "all" => Agent::ALL.to_vec(),
                    other => {
                        return Err(Error::new("arguments", format!("unknown agent {other:?}")))
                    }
                }
            }
            "--version" => version = Some(val("--version")?),
            "--libc" => libc = val("--libc")?,
            "--repo" => repo = val("--repo")?,
            "--from-dir" => from_dir = Some(PathBuf::from(val("--from-dir")?)),
            "--prune-dead" => prune = true,
            "--dry-run" => dry_run = true,
            "--offline" => offline = true,
            other => return Err(Error::new("arguments", format!("unknown option {other:?}"))),
        }
    }
    let home = home.ok_or_else(|| Error::new("arguments", "HOME is not set; pass --home"))?;
    let bin_dir = bin_dir.unwrap_or_else(|| home.join(".local").join("bin"));
    Ok(Some(Args {
        cmd: cmd.clone(),
        home,
        bin_dir,
        agents,
        version,
        libc,
        repo,
        from_dir,
        prune,
        dry_run,
        offline,
    }))
}

fn gh(args: &Args) -> GhCli {
    let gh =
        std::env::var_os("WEBFOLD_WIZARD_GH").map_or_else(|| PathBuf::from("gh"), PathBuf::from);
    GhCli {
        gh,
        repo: args.repo.clone(),
    }
}

fn do_install(args: &Args) -> Result<()> {
    let opts = Options {
        version: args.version.clone(),
        bin_dir: args.bin_dir.clone(),
        arch: std::env::consts::ARCH.to_string(),
        libc: args.libc.clone(),
        dry_run: args.dry_run,
    };
    let source: Box<dyn ReleaseSource> = match &args.from_dir {
        Some(dir) => {
            let tag = args
                .version
                .clone()
                .ok_or_else(|| Error::new("arguments", "--from-dir needs --version TAG"))?;
            let tag = if tag.starts_with('v') {
                tag
            } else {
                format!("v{tag}")
            };
            Box::new(DirSource {
                tag,
                dir: dir.clone(),
            })
        }
        None => Box::new(gh(args)),
    };
    let done = install::install(source.as_ref(), &opts)?;
    let verb = if args.dry_run {
        "would install"
    } else {
        "installed"
    };
    println!(
        "{verb} webfold {} into {}",
        done.tag,
        args.bin_dir.display()
    );
    for f in &done.files {
        println!("  {}", f.display());
    }
    Ok(())
}

fn do_path(args: &Args) -> Result<()> {
    let actions = pathfix::ensure(&args.home, &args.bin_dir, args.dry_run)?;
    if actions.is_empty() {
        println!("path: already set");
    }
    for a in actions {
        println!("path: {a}");
    }
    Ok(())
}

fn do_register(args: &Args) -> Result<()> {
    for agent in &args.agents {
        let r = register::register(*agent, &args.home, &args.bin_dir, args.prune, args.dry_run)?;
        if r.actions.is_empty() {
            println!("{}: already registered ({})", r.agent, r.file.display());
        }
        for a in &r.actions {
            println!(
                "{}: {}{a}",
                r.agent,
                if args.dry_run { "would: " } else { "" }
            );
        }
        if r.wrote {
            println!(
                "{}: wrote {} (previous copy kept as *.wizard-bak-*)",
                r.agent,
                r.file.display()
            );
        }
    }
    Ok(())
}

fn do_doctor(args: &Args) -> Result<bool> {
    let path_env = std::env::var("PATH").unwrap_or_default();
    let source = gh(args);
    let ctx = Context {
        home: &args.home,
        bin_dir: &args.bin_dir,
        path_env: &path_env,
        release: if args.offline { None } else { Some(&source) },
    };
    let checks = doctor::run(&ctx);
    let mut all_ok = true;
    for c in &checks {
        println!(
            "{} {}: {}",
            if c.ok { "ok  " } else { "FAIL" },
            c.name,
            c.detail
        );
        all_ok &= c.ok;
    }
    Ok(all_ok)
}

/// `harness-install`: the keyed per-task harness replaces `syndesi harness` + the repo-root
/// `.harness/` slot. The binary is the one `telos` installs; `--bin` is not needed because
/// `telos-hook` lives in the same bin directory as every other webfold binary.
fn do_harness_install(args: &Args) -> Result<()> {
    let bin = webfold_wizard::harness::bin_path(&args.home);
    let reports = webfold_wizard::harness::install(&args.home, &bin, args.dry_run)?;
    for r in &reports {
        if r.actions.is_empty() {
            println!("ok   {}: already cut over", r.file.display());
            continue;
        }
        println!(
            "{} {}: {}",
            if r.wrote { "edit" } else { "dry " },
            r.file.display(),
            r.actions.join("; ")
        );
    }
    if !bin.exists() {
        println!(
            "note: {} does not exist yet — install telos-hook (cargo install --path telos-hook) before the gate can run",
            bin.display()
        );
    }
    Ok(())
}

fn run(args: &Args) -> Result<bool> {
    match args.cmd.as_str() {
        "install" => do_install(args).map(|()| true),
        "path" => do_path(args).map(|()| true),
        "register" => do_register(args).map(|()| true),
        "doctor" => do_doctor(args),
        "harness-install" => do_harness_install(args).map(|()| true),
        "all" => {
            do_install(args)?;
            do_path(args)?;
            do_register(args)?;
            do_doctor(args)
        }
        other => Err(Error::new(
            "arguments",
            format!("unknown command {other:?}; try --help"),
        )),
    }
}

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().collect();
    match parse(&argv) {
        Ok(None) => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        Ok(Some(args)) => match run(&args) {
            Ok(true) => ExitCode::SUCCESS,
            Ok(false) => ExitCode::from(1),
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::from(2)
            }
        },
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}
