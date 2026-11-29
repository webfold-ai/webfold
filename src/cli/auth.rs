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

pub fn run_sync(args: &[String]) -> i32 {
    let st = match webfold_auth::store::Store::default_location() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("sync: {e}");
            return 1;
        }
    };
    let mut p = webfold_auth::push::load(&st);
    match args.get(2).map(String::as_str) {
        Some(v @ ("on" | "off")) => {
            p.sync = v == "on";
            if let Err(e) = webfold_auth::push::save(&st, &p) {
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

pub fn run_push(args: &[String]) -> i32 {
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
