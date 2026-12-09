//! `webfold auth login|logout|whoami|status`: sign this machine in to the Webfold platform with the OAuth 2.0 Device
//! Authorization Grant (RFC 8628). All logic lives in the `webfold-auth` crate; this file only parses arguments and
//! prints. No token is ever printed. (`webfold login <credential>` is the older, unrelated website-credential login.)

use std::process::{Command, Stdio};
use webfold_auth::Config;

const USAGE: &str = "usage: webfold auth <login|logout|whoami|status> [--no-browser] [--json] [--issuer URL]
  login    sign in to the platform: prints a URL and a code, you approve in the browser (RFC 8628)
  logout   revoke the stored refresh token and delete it from this machine
  whoami   which account the stored sign-in belongs to
  status   what is stored (never a token): signed in, scope, expiry
  env: WEBFOLD_AUTH_ISSUER (default https://auth.webfold.ai), WEBFOLD_CONFIG_DIR (default ~/.config/webfold)
  nothing is sent to the platform except what you explicitly push (`webfold push`, off by default)";

const LOGIN_USAGE: &str = "usage: webfold auth login [--no-browser] [--issuer URL]
  Requests a device code, prints the verification URL and user code, polls until the code is
  approved in the browser, then stores the tokens. Ctrl-C cancels; an expired code is not reused.";
const LOGOUT_USAGE: &str = "usage: webfold auth logout [--issuer URL]
  Revokes the stored refresh token at the issuer and deletes the local sign-in.";
const WHOAMI_USAGE: &str = "usage: webfold auth whoami [--json] [--issuer URL]
  Prints which account the stored sign-in belongs to (never a token).";
const STATUS_USAGE: &str = "usage: webfold auth status [--json] [--issuer URL]
  Prints what is stored (never a token): signed in, scope, expiry, storage backend.";

/// The usage to print when `--help`/`-h` follows a subcommand. Pure: it reads arguments only, so a
/// help request can never reach the store, the keyring or the network (and never issues a device
/// code). `webfold auth --help` without a subcommand prints the general usage and exits 0; an
/// unknown subcommand keeps the old exit-2 path.
fn help_requested(args: &[String]) -> Option<&'static str> {
    if !help_flag(args) {
        return None;
    }
    match args.get(2).map(String::as_str) {
        Some("login") => Some(LOGIN_USAGE),
        Some("logout") => Some(LOGOUT_USAGE),
        Some("whoami") => Some(WHOAMI_USAGE),
        Some("status") => Some(STATUS_USAGE),
        Some(s) if !s.starts_with('-') => None,
        _ => Some(USAGE),
    }
}

/// `--help` and `-h`, the convention the rest of the CLI uses.
fn help_flag(args: &[String]) -> bool {
    args.iter().any(|a| a == "--help" || a == "-h")
}

fn flag(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}
fn val(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn open_browser(url: &str) {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "explorer"
    } else {
        "xdg-open"
    };
    // Best effort and silent: a headless box simply prints the URL.
    let _ = Command::new(opener)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

pub fn run_auth(args: &[String]) -> i32 {
    if let Some(usage) = help_requested(args) {
        println!("{usage}");
        return 0;
    }
    let mut cfg = Config::from_env();
    if let Some(i) = val(args, "--issuer") {
        cfg.issuer = i.trim_end_matches('/').to_string();
    }
    let json = flag(args, "--json");
    match args.get(2).map(String::as_str) {
        Some("login") => {
            let no_browser = flag(args, "--no-browser");
            let mut show = |p: &webfold_auth::Prompt| {
                let url = p
                    .verification_uri_complete
                    .clone()
                    .unwrap_or_else(|| p.verification_uri.clone());
                eprintln!("To sign in, open:\n  {url}\nand confirm the code {}\n(the code expires in {} minutes; Ctrl-C to cancel)", p.user_code, p.expires_in / 60);
                if !no_browser {
                    open_browser(&url);
                }
            };
            match webfold_auth::login(&cfg, &mut show) {
                Ok(t) => {
                    eprintln!("Signed in. Granted: {}", t.scope);
                    0
                }
                Err(e) => {
                    eprintln!("auth login: {e}");
                    1
                }
            }
        }
        Some("logout") => match webfold_auth::logout(&cfg) {
            Ok(true) => {
                eprintln!("Signed out; the stored token was revoked and deleted.");
                0
            }
            Ok(false) => {
                eprintln!("Not signed in; nothing to remove.");
                0
            }
            Err(e) => {
                eprintln!("auth logout: {e}");
                1
            }
        },
        Some("whoami") => match webfold_auth::whoami(&cfg) {
            Ok(v) => {
                if json {
                    println!("{v}");
                } else {
                    let g = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("-");
                    println!("{} ({}) account {}", g("name"), g("email"), g("sub"));
                }
                0
            }
            Err(e) => {
                eprintln!("auth whoami: {e}");
                1
            }
        },
        Some("status") => match webfold_auth::status(&cfg) {
            Ok(s) => {
                if json {
                    println!("{}", serde_json::to_string(&s).unwrap_or_default());
                } else if s.signed_in {
                    println!(
                        "signed in to {} as client {}; access token {}s left; refresh token {}; scope: {}\nstorage: {} ({})",
                        s.issuer,
                        s.client_id,
                        s.access_expires_in.unwrap_or(0),
                        if s.has_refresh_token { "stored" } else { "absent" },
                        s.scope.unwrap_or_default(),
                        s.storage.unwrap_or_default(),
                        s.store_path
                    );
                } else {
                    println!("not signed in to {} (store: {})", s.issuer, s.store_path);
                }
                if s.signed_in {
                    0
                } else {
                    1
                }
            }
            Err(e) => {
                eprintln!("auth status: {e}");
                1
            }
        },
        _ => {
            eprintln!("{USAGE}");
            2
        }
    }
}

const SYNC_USAGE: &str = "usage: webfold sync <on|off|status>
  Sync is OFF by default. `on` allows `webfold push --send`; nothing is ever pushed without it.";

fn sync_help_requested(args: &[String]) -> Option<&'static str> {
    help_flag(args).then_some(SYNC_USAGE)
}

pub fn run_sync(args: &[String]) -> i32 {
    let st = match webfold_auth::store::Store::default_location() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("sync: {e}");
            return 1;
        }
    };
    run_sync_in(args, &st)
}

/// The body of `sync`, with the store injected so a test can prove a help request writes nothing.
fn run_sync_in(args: &[String], st: &webfold_auth::store::Store) -> i32 {
    if let Some(usage) = sync_help_requested(args) {
        println!("{usage}");
        return 0;
    }
    let mut p = webfold_auth::push::load(st);
    match args.get(2).map(String::as_str) {
        Some(v @ ("on" | "off")) => {
            p.sync = v == "on";
            if let Err(e) = webfold_auth::push::save(st, &p) {
                eprintln!("sync: {e}");
                return 1;
            }
            println!("sync is {}", if p.sync { "on" } else { "off" });
            0
        }
        Some("status") => {
            println!(
                "sync is {} (api {}; device {})",
                if p.sync { "on" } else { "off" },
                p.api,
                p.device_id.as_deref().unwrap_or("not registered")
            );
            0
        }
        _ => {
            eprintln!("{SYNC_USAGE}");
            2
        }
    }
}

const PUSH_USAGE: &str = "usage: webfold push <usage|sessions> --from FILE [--since YYYY-MM-DD] [--send]
  usage     FILE is {\"entries\":[{day,agent,model,requests,input_tokens,output_tokens,cached_tokens,cost_micros}]}: counts only
  sessions  FILE is {\"sessions\":[{id,agent,model,started_at,ended_at,turns,tokens,project_hash,checkpoints:[{at,label}]}]}
  Without --send this is a DRY RUN: it prints exactly the JSON that would be sent and sends nothing.
  --send needs `webfold sync on` and a prior `webfold auth login`. A title or checkpoint summary is session CONTENT: the
  platform refuses it unless you enabled content sync for this device. Unknown fields in FILE are an error, never dropped.";

fn push_help_requested(args: &[String]) -> Option<&'static str> {
    help_flag(args).then_some(PUSH_USAGE)
}

pub fn run_push(args: &[String]) -> i32 {
    if let Some(usage) = push_help_requested(args) {
        println!("{usage}");
        return 0;
    }
    let kind = args.get(2).map(String::as_str);
    let (Some(kind @ ("usage" | "sessions")), Some(file)) = (kind, val(args, "--from")) else {
        eprintln!("{PUSH_USAGE}");
        return 2;
    };
    let raw = match std::fs::read(&file) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("push: cannot read {file}: {}", e.kind());
            return 1;
        }
    };
    let since = val(args, "--since");
    let plan = if kind == "usage" {
        webfold_auth::push::plan_usage(&raw, since.as_deref())
    } else {
        webfold_auth::push::plan_sessions(&raw, since.as_deref())
    };
    let plan = match plan {
        Ok(p) => p,
        Err(e) => {
            eprintln!("push: {e}");
            return 1;
        }
    };
    let send = flag(args, "--send");
    eprintln!(
        "{} {kind} item(s) in {} request(s); {} carry content{}",
        plan.items(),
        plan.bodies().len(),
        plan.content_items(),
        if send {
            ""
        } else {
            "  [DRY RUN: nothing is sent]"
        }
    );
    if !send {
        for b in plan.bodies() {
            println!("{}", serde_json::to_string_pretty(&b).unwrap_or_default());
        }
        return 0;
    }
    let cfg = Config::from_env();
    let st = match webfold_auth::store::Store::default_location() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("push: {e}");
            return 1;
        }
    };
    match webfold_auth::push::send(
        &cfg,
        &st,
        &plan,
        env!("CARGO_PKG_VERSION"),
        webfold_auth::device::now(),
    ) {
        Ok(n) => {
            eprintln!("the platform accepted {n} item(s)");
            0
        }
        Err(e) => {
            eprintln!("push: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    // Each test reads arguments only: no store is opened, no keyring is touched and no request
    // is made, which is exactly the guarantee `--help` must keep.

    #[test]
    fn login_help_names_login_and_starts_no_login() {
        assert_eq!(
            help_requested(&args(&["webfold", "auth", "login", "--help"])),
            Some(LOGIN_USAGE)
        );
    }

    #[test]
    fn logout_help_names_logout_and_revokes_nothing() {
        assert_eq!(
            help_requested(&args(&["webfold", "auth", "logout", "--help"])),
            Some(LOGOUT_USAGE)
        );
    }

    #[test]
    fn whoami_help_names_whoami_and_asks_nobody() {
        assert_eq!(
            help_requested(&args(&["webfold", "auth", "whoami", "--help"])),
            Some(WHOAMI_USAGE)
        );
    }

    #[test]
    fn status_help_names_status_and_reads_nothing() {
        assert_eq!(
            help_requested(&args(&["webfold", "auth", "status", "--help"])),
            Some(STATUS_USAGE)
        );
    }

    #[test]
    fn without_help_the_subcommand_runs() {
        for sub in ["login", "logout", "whoami", "status"] {
            assert_eq!(help_requested(&args(&["webfold", "auth", sub])), None);
        }
        // An unknown subcommand with --help keeps the general usage path (exit 2).
        assert_eq!(
            help_requested(&args(&["webfold", "auth", "bogus", "--help"])),
            None
        );
    }

    #[test]
    fn every_auth_subcommand_accepts_minus_h() {
        for (sub, usage) in [
            ("login", LOGIN_USAGE),
            ("logout", LOGOUT_USAGE),
            ("whoami", WHOAMI_USAGE),
            ("status", STATUS_USAGE),
        ] {
            assert_eq!(
                help_requested(&args(&["webfold", "auth", sub, "-h"])),
                Some(usage),
                "{sub} -h"
            );
        }
    }

    #[test]
    fn minus_h_after_another_flag_is_still_help() {
        assert_eq!(
            help_requested(&args(&["webfold", "auth", "logout", "--json", "-h"])),
            Some(LOGOUT_USAGE)
        );
    }

    #[test]
    fn auth_without_a_subcommand_prints_the_general_usage_and_exits_zero() {
        let a = args(&["webfold", "auth", "--help"]);
        assert_eq!(help_requested(&a), Some(USAGE));
        assert_eq!(run_auth(&a), 0);
    }

    #[test]
    fn sync_help_changes_nothing_and_writes_no_state() {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("sync-help-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let st = webfold_auth::store::Store::at(dir.clone());
        let saved = st.path().with_file_name("platform.json");
        let a = args(&["webfold", "sync", "on", "--help"]);
        assert_eq!(sync_help_requested(&a), Some(SYNC_USAGE));
        assert_eq!(run_sync_in(&a, &st), 0);
        assert!(!saved.exists(), "sync on --help must not save");
        // The control: without --help the same call DOES write the state.
        assert_eq!(run_sync_in(&args(&["webfold", "sync", "on"]), &st), 0);
        assert!(saved.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn push_help_sends_nothing_and_reads_no_file() {
        let a = args(&[
            "webfold",
            "push",
            "usage",
            "--from",
            "/nonexistent/usage.json",
            "--send",
            "--help",
        ]);
        assert_eq!(push_help_requested(&a), Some(PUSH_USAGE));
        // With --send and a missing file, only the help branch can answer 0: no read, no request.
        assert_eq!(run_push(&a), 0);
    }
}
