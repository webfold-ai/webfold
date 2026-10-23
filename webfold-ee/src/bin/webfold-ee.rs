//! The Enterprise Edition CLI.
//!
//! One binary, one job: the faces that moved out of the core crate. It
//! depends on `webfold` (GPL-3.0-or-later + apeiron exception) as an
//! ordinary path dependency, so the core is used at arm's length — the
//! boundary the licence actually draws.
//!
//! ```text
//! webfold-ee osint sites                       the probe table
//! webfold-ee osint ip <address> [--json]
//! webfold-ee osint self [--json]
//! webfold-ee osint phone <number> [--region ID] [--json]
//! webfold-ee osint username <name> [--json] [--sites a,b] [--concurrency N]
//! webfold-ee capabilities [--json]             what this build has compiled in
//! ```

fn usage() -> ! {
    eprintln!("{}", USAGE);
    std::process::exit(2)
}

const USAGE: &str = "\
webfold-ee — Enterprise Edition faces (OSINT; tor transport when built with --features tor)

  osint sites                       the probe table
  osint ip <address> [--json]
  osint self [--json]
  osint phone <number> [--region ID] [--json]
  osint username <name> [--json] [--sites a,b] [--concurrency N] [--timeout N]
  capabilities [--json]            what this build has compiled in

Everything else lives in `webfold` itself: scan, scan-raw, sandbox,
headless/cdp, sinks and the lift are core capabilities and were never moved.";

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("osint") => {
            #[cfg(feature = "osint")]
            {
                webfold_ee::cli_osint::run(&args[1..]).await
            }
            #[cfg(not(feature = "osint"))]
            {
                eprintln!("this build has no osint face: rebuild with --features osint");
                2
            }
        }
        Some("capabilities") => {
            let caps = [(webfold_ee::Capability::Osint, cfg!(feature = "osint"))];
            if args.iter().any(|a| a == "--json") {
                let items: Vec<_> = caps
                    .iter()
                    .map(|(c, on)| {
                        format!(
                            "{{\"capability\":\"{}\",\"feature\":\"{}\",\"compiled_in\":{}}}",
                            format!("{c:?}").to_lowercase(),
                            c.feature(),
                            on
                        )
                    })
                    .collect();
                println!("[{}]", items.join(","));
            } else {
                for (c, on) in caps {
                    println!(
                        "{:<8} {:<16} {}",
                        format!("{c:?}").to_lowercase(),
                        c.feature(),
                        if on { "compiled in" } else { "absent" }
                    );
                }
            }
            0
        }
        _ => usage(),
    };
    std::process::exit(code);
}
