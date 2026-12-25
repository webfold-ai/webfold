//! `disclosure-lookup` command line. Parsing only; the work is in the library.

use std::io::{BufRead, IsTerminal, Write};
use std::process::ExitCode;
use std::time::Duration;

use disclosure_lookup::run::{self, Options};
use disclosure_lookup::transport::{Http, Transport};
use disclosure_lookup::{DEFAULT_ENDPOINT, NAME, REMINDER, VERSION};

fn help() -> String {
    format!(
        "{NAME}: where to report a security issue for each domain, from lookup.disclose.io

USAGE: {NAME} [options] [domain ...]
       cat hosts.txt | {NAME} [options]

  Each argument, or each line of stdin when there are no arguments, may be a domain, a
  host:port or a full URL. Only the registered domain is looked up (example.com, not
  vpn.example.com; alice.github.io, not github.io) and each domain is asked once however
  many times it appears. One JSON object per input is written to stdout; progress and
  errors go to stderr.

WHAT THIS SENDS, AND WHERE
  This tool sends every registered domain you give it to lookup.disclose.io, one request
  per domain. That is how it works, and there is no offline mode. If your target list is
  confidential, do not use this tool on it.

  Sent: the registered domain only. Never an IP address, never an internal name such as
  vpn.corp.internal, never a subdomain, never a name under a suffix that is not public.
  Each request carries the client name and version ({NAME}/{VERSION}, also the
  User-Agent) and one random session id made fresh for this run; with --api-key, the key.
  Not sent: anything else about you, your machine or your list. The target itself is never
  contacted. The API's TLS certificate is always verified and redirects are never followed.

OUTPUT (one JSON object per line)
  input        what you gave, reduced to a host name
  domain       the registered domain that was sent (null when nothing was sent)
  status       complete | partial | failed as lookup.disclose.io reports it; skipped when
               nothing was sent; error when the API could not be reached or answered oddly
  owner        the organization lookup.disclose.io attributes the domain to, or null
  route_class  first_party | authorized_agent | responsible_operator | related_party, or
               inferred | none when there is no verified route
  routes       the verified reporting routes, the API's recommendation first; each with
               kind, route_class, value, confidence, source, label and recommended
  coordinator  a coordinator such as CERT/CC when one is known: never the owner's contact
  note         \"{REMINDER}\" Check the owner's policy first: a route says where a report
               goes, not whether testing is welcome.

OPTIONS
  --api-key KEY     lookup.disclose.io API key (raises the rate limit);
                    or set DISCLOSE_LOOKUP_API_KEY
  --endpoint URL    https endpoint to ask (default {DEFAULT_ENDPOINT})
  --rate-limit N    most lookups per minute (default 25; the API allows 30 per minute
                    without a key)
  --max-lookups N   most domains to ask in one run (default 500)
  --timeout SECS    seconds to wait for one lookup (default 30)
  --version         print the version
  --help            this text

EXIT STATUS
  0  at least one input got an answer from the API
  1  no input got an answer (nothing to look up, everything skipped, or every lookup failed)
  2  usage error
"
    )
}

#[derive(Debug)]
enum Parsed {
    Help,
    Version,
    Run(Args),
}

#[derive(Debug)]
struct Args {
    options: Options,
    domains: Vec<String>,
}

fn parse(argv: &[String]) -> Result<Parsed, String> {
    let mut options = Options {
        api_key: std::env::var("DISCLOSE_LOOKUP_API_KEY")
            .ok()
            .filter(|k| !k.trim().is_empty()),
        ..Options::default()
    };
    let mut domains = Vec::new();
    let mut it = argv.iter().skip(1);
    let mut only_domains = false;
    while let Some(a) = it.next() {
        if only_domains || !a.starts_with('-') || a == "-" {
            domains.push(a.clone());
            continue;
        }
        let mut value = |name: &str| -> Result<String, String> {
            it.next()
                .cloned()
                .ok_or_else(|| format!("{name} needs a value"))
        };
        match a.as_str() {
            "--" => only_domains = true,
            "--help" | "-h" => return Ok(Parsed::Help),
            "--version" | "-V" => return Ok(Parsed::Version),
            "--api-key" => options.api_key = Some(value("--api-key")?),
            "--endpoint" => options.endpoint = value("--endpoint")?,
            "--rate-limit" => {
                options.rate_limit = number(&value("--rate-limit")?, "--rate-limit")?;
            }
            "--max-lookups" => {
                options.max_lookups = number(&value("--max-lookups")?, "--max-lookups")?;
            }
            "--timeout" => {
                let secs = number(&value("--timeout")?, "--timeout")?;
                options.timeout = Duration::from_secs(secs.into());
            }
            other => return Err(format!("unknown option {other:?}; try --help")),
        }
    }
    Ok(Parsed::Run(Args { options, domains }))
}

fn number(raw: &str, name: &str) -> Result<u32, String> {
    let n: u32 = raw
        .trim()
        .parse()
        .map_err(|_| format!("{name} needs a whole number, not {raw:?}"))?;
    if n == 0 {
        return Err(format!("{name} must be at least 1"));
    }
    Ok(n)
}

/// One invocation: the arguments, then stdin when there were no arguments.
fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().collect();
    let args = match parse(&argv) {
        Ok(Parsed::Help) => {
            print!("{}", help());
            return ExitCode::SUCCESS;
        }
        Ok(Parsed::Version) => {
            println!("{NAME} {VERSION}");
            return ExitCode::SUCCESS;
        }
        Ok(Parsed::Run(args)) => args,
        Err(e) => {
            eprintln!("{NAME}: {e}");
            return ExitCode::from(run::EXIT_USAGE);
        }
    };
    if let Err(e) = run::validate(&args.options) {
        eprintln!("{NAME}: {e}");
        return ExitCode::from(run::EXIT_USAGE);
    }
    let stdin = std::io::stdin();
    let inputs: Vec<String> = if args.domains.is_empty() {
        if stdin.is_terminal() {
            eprintln!("{NAME}: reading domains from stdin, one per line (end with Ctrl-D)");
        }
        stdin.lock().lines().map_while(Result::ok).collect()
    } else {
        args.domains
    };
    let mut transport = Http::new(args.options.timeout);
    let session = uuid::Uuid::new_v4().to_string();
    let mut stdout = std::io::stdout().lock();
    let mut stderr = std::io::stderr();
    let (_, code) = run::run(
        &args.options,
        &session,
        inputs,
        &mut transport as &mut dyn Transport,
        &mut std::thread::sleep,
        &mut stdout,
        &mut stderr,
    );
    let _ = stdout.flush();
    ExitCode::from(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(s: &[&str]) -> Vec<String> {
        s.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn help_and_version_are_recognised_first() {
        assert!(matches!(
            parse(&argv(&["disclosure-lookup", "--help"])),
            Ok(Parsed::Help)
        ));
        assert!(matches!(
            parse(&argv(&["disclosure-lookup", "-h", "--bogus"])),
            Ok(Parsed::Help)
        ));
        assert!(matches!(
            parse(&argv(&["disclosure-lookup", "-V"])),
            Ok(Parsed::Version)
        ));
    }

    #[test]
    fn options_and_domains_are_separated() {
        let Parsed::Run(args) = parse(&argv(&[
            "disclosure-lookup",
            "--rate-limit",
            "10",
            "example.com",
            "--api-key",
            "k",
            "--",
            "--not-an-option.example",
            "-",
        ]))
        .unwrap() else {
            panic!("a run");
        };
        assert_eq!(args.options.rate_limit, 10);
        assert_eq!(args.options.api_key.as_deref(), Some("k"));
        assert_eq!(args.options.endpoint, DEFAULT_ENDPOINT);
        assert_eq!(
            args.domains,
            vec!["example.com", "--not-an-option.example", "-"]
        );
    }

    #[test]
    fn bad_options_are_usage_errors() {
        for bad in [
            vec!["disclosure-lookup", "--nope"],
            vec!["disclosure-lookup", "--rate-limit"],
            vec!["disclosure-lookup", "--rate-limit", "ten"],
            vec!["disclosure-lookup", "--timeout", "-5"],
            vec!["disclosure-lookup", "--max-lookups", "1.5"],
            vec!["disclosure-lookup", "--rate-limit", "0"],
            vec!["disclosure-lookup", "--max-lookups", "0"],
        ] {
            let argv: Vec<String> = bad.iter().map(|s| s.to_string()).collect();
            assert!(parse(&argv).is_err(), "{bad:?} must not parse");
        }
        // This one parses; the option check refuses it before anything is sent.
        let bad = argv(&["disclosure-lookup", "--endpoint", "http://x.example/api"]);
        match parse(&bad) {
            Ok(Parsed::Run(args)) => assert!(run::validate(&args.options).is_err()),
            other => panic!("an http endpoint should parse: {other:?}"),
        }
    }

    #[test]
    fn a_flag_takes_its_value_after_a_space() {
        assert!(parse(&argv(&[
            "disclosure-lookup",
            "--endpoint=https://x.example"
        ]))
        .is_err());
        let Parsed::Run(args) = parse(&argv(&[
            "disclosure-lookup",
            "--endpoint",
            "https://x.example",
        ]))
        .unwrap() else {
            panic!("a run");
        };
        assert_eq!(args.options.endpoint, "https://x.example");
        assert_eq!(args.options.timeout, Duration::from_secs(30));
    }

    #[test]
    fn the_help_carries_the_privacy_contract() {
        // Compared with the line wrapping flattened, as a reader reads it.
        let help = help().split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(help.contains(&format!("{NAME}/{VERSION}")));
        assert!(help.contains(REMINDER));
        assert!(help.contains("no offline mode"));
        assert!(help.contains("If your target list is confidential, do not use this tool on it."));
        assert!(help.contains("Never an IP address, never an internal name"));
        assert!(help.contains("TLS certificate is always verified"));
        assert!(help.contains(DEFAULT_ENDPOINT));
        assert!(help.contains("exit") || help.contains("EXIT STATUS"));
    }
}
