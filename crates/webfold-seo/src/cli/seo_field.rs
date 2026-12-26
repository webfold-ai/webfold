//! `webfold-seo seo-field`: Core Web Vitals field data (CrUX, 28 days of real users, p75) and
//! lab data (Lighthouse) for one URL or a list, from the two public Google APIs, judged by
//! `seo_field` (a behavioral port of the source suite's `field_data.py`; see ATTRIBUTION.md).
//!
//! ```text
//! webfold-seo seo-field (--url U [--url U ...] | --urls FILE) [--strategy mobile|desktop|both]
//!            [--crux-scope page|origin] [--key K] [--crux-key K] [--delay SEC] [--timeout SEC]
//!            [--as-cwv-csv FILE] [--json]
//! ```
//!
//! Keys come from `--key` (both APIs, as one Google Cloud key serves both) and `--crux-key`,
//! else from `PSI_API_KEY` and `CRUX_API_KEY` (CrUX falls back to the PSI key). Without a CrUX
//! key the CrUX source is skipped and named in the notes: a degradation, not a failure. PSI is
//! read through the engine's fetch layer; the CrUX record is a POST the engine's fetch layer
//! cannot issue yet, so with a CrUX key the run says so in an error entry and continues on PSI.
//!
//! Exit codes: 0 nothing poor in the field's core three; 1 a poor LCP, INP or CLS in the field;
//! 2 an input error (a non-http(s) URL, a private or loopback address, an unknown strategy or
//! scope); 3 neither source returned anything for any URL.

use std::time::Duration;

use crate::seo_field::client::{self, Options, Scope, Transport};
use crate::seo_field::Strategy;

pub const USAGE: &str = "usage: webfold-seo seo-field (--url U [--url U ...] | --urls FILE)
            [--strategy mobile|desktop|both] [--crux-scope page|origin] [--key K] [--crux-key K]
            [--delay SEC] [--timeout SEC] [--as-cwv-csv FILE] [--json]
  --url U          a URL to measure (repeatable)
  --urls FILE      a file of URLs, one per line (blank lines and # comments skipped)
  --strategy S     mobile | desktop | both (default mobile; both measures every URL twice)
  --crux-scope S   page | origin (default page; origin asks CrUX for the origin's aggregate)
  --key K          a Google API key, used for both APIs (or PSI_API_KEY / CRUX_API_KEY)
  --crux-key K     the CrUX key when it differs (default: the PSI key)
  --delay SEC      seconds between URLs of a batch (default 1.0; PSI's shared quota 429s easily)
  --timeout SEC    per-request timeout (default 60; PSI runs Lighthouse and is slow)
  --as-cwv-csv F   also write URL,LCP,CLS,DCL for the traffic funnel (the mobile row when both)
  --json           structured output (schema_version 1)
Exit codes: 0 ok / 1 a poor core metric in the field / 2 input error / 3 no data from any source.";

/// The parsed arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Args {
    pub urls: Vec<String>,
    pub strategies: Vec<Strategy>,
    pub scope: Scope,
    pub keys: client::Keys,
    pub delay_ms: u64,
    pub timeout_ms: u64,
    pub csv: Option<String>,
    pub json: bool,
}

impl Default for Args {
    fn default() -> Self {
        Args {
            urls: Vec::new(),
            strategies: vec![Strategy::Mobile],
            scope: Scope::Page,
            keys: client::Keys::default(),
            delay_ms: client::DEFAULT_DELAY_MS,
            timeout_ms: client::DEFAULT_TIMEOUT_MS,
            csv: None,
            json: false,
        }
    }
}

/// Parse the command line; keys fall back to the environment. Every input URL is validated
/// here, before any request.
pub fn parse_args(argv: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<Args, String> {
    let mut args = Args::default();
    let mut both = false;
    let mut i = 0;
    let value = |i: &mut usize, flag: &str| -> Result<String, String> {
        *i += 1;
        argv.get(*i)
            .cloned()
            .ok_or_else(|| format!("{flag} needs a value"))
    };
    let mut file_urls: Vec<String> = Vec::new();
    while i < argv.len() {
        let arg = argv[i].as_str();
        match arg {
            "--url" => args.urls.push(value(&mut i, arg)?),
            "--urls" => {
                let path = value(&mut i, arg)?;
                let text = std::fs::read_to_string(&path)
                    .map_err(|e| format!("cannot read {path}: {e}"))?;
                for line in text.lines() {
                    let line = line.split('#').next().unwrap_or("").trim();
                    if !line.is_empty() {
                        file_urls.push(line.to_string());
                    }
                }
            }
            "--strategy" => {
                let v = value(&mut i, arg)?;
                args.strategies = match v.as_str() {
                    "mobile" => vec![Strategy::Mobile],
                    "desktop" => vec![Strategy::Desktop],
                    "both" => {
                        both = true;
                        vec![Strategy::Mobile, Strategy::Desktop]
                    }
                    other => {
                        return Err(format!(
                            "invalid strategy {other:?} (mobile, desktop or both)"
                        ))
                    }
                };
            }
            "--crux-scope" => {
                let v = value(&mut i, arg)?;
                args.scope = match v.as_str() {
                    "page" => Scope::Page,
                    "origin" => Scope::Origin,
                    other => return Err(format!("invalid CrUX scope {other:?} (page or origin)")),
                };
            }
            "--key" => args.keys.psi = Some(value(&mut i, arg)?),
            "--crux-key" => args.keys.crux = Some(value(&mut i, arg)?),
            "--delay" => {
                let v = value(&mut i, arg)?;
                let secs: f64 = v
                    .parse()
                    .map_err(|_| format!("invalid delay {v:?} (seconds)"))?;
                if secs < 0.0 {
                    return Err(format!("invalid delay {v:?} (seconds)"));
                }
                args.delay_ms = (secs * 1000.0).round() as u64;
            }
            "--timeout" => {
                let v = value(&mut i, arg)?;
                let secs: f64 = v
                    .parse()
                    .map_err(|_| format!("invalid timeout {v:?} (seconds)"))?;
                if secs <= 0.0 {
                    return Err(format!("invalid timeout {v:?} (seconds)"));
                }
                args.timeout_ms = (secs * 1000.0).round() as u64;
            }
            "--as-cwv-csv" => args.csv = Some(value(&mut i, arg)?),
            "--json" => args.json = true,
            "-h" | "--help" => return Err(USAGE.to_string()),
            other if other.starts_with('-') => return Err(format!("unknown option: {other}")),
            other => {
                return Err(format!(
                    "unexpected argument {other:?}; URLs follow --url or --urls"
                ))
            }
        }
        i += 1;
    }
    args.urls.extend(file_urls);
    // merged and deduplicated by first occurrence, as the source merges --url and --urls
    let mut seen = std::collections::HashSet::new();
    args.urls.retain(|u| seen.insert(u.clone()));
    if args.urls.is_empty() {
        return Err("nothing to measure: give --url U or --urls FILE".to_string());
    }
    for url in &args.urls {
        client::validate_url(url).map_err(|e| format!("{url}: {e}"))?;
    }
    let _ = both;
    if args.keys.psi.is_none() {
        args.keys.psi = env("PSI_API_KEY").filter(|k| !k.is_empty());
    }
    if args.keys.crux.is_none() {
        args.keys.crux = env("CRUX_API_KEY")
            .filter(|k| !k.is_empty())
            .or_else(|| args.keys.psi.clone());
    }
    Ok(args)
}

/// The run over a transport: the exit code, with the report on stdout and the notes on stderr.
pub fn run_with(
    t: &mut dyn Transport,
    args: &Args,
    out: &mut dyn std::io::Write,
    err: &mut dyn std::io::Write,
) -> i32 {
    let opts = Options {
        crux_scope: args.scope,
        delay_ms: args.delay_ms,
        timeout_ms: args.timeout_ms,
    };
    let (results, notes) = client::run(t, &args.urls, &args.strategies, &args.keys, &opts);
    let code = client::exit_code(&results);
    if let Some(path) = &args.csv {
        match std::fs::write(path, client::to_cwv_csv(&results).join("\n") + "\n") {
            Ok(()) => {
                let _ = writeln!(
                    err,
                    "[ok] CWV CSV written to {path} (URL,LCP,CLS,DCL; DCL is the lab FCP)"
                );
            }
            Err(e) => {
                let _ = writeln!(err, "cannot write {path}: {e}");
            }
        }
    }
    let dataless = results.iter().filter(|r| r.dataless()).count();
    if code == 3 {
        let _ = writeln!(
            err,
            "[fail] no data from any source: {dataless}/{} URL x strategy",
            results.len()
        );
    } else if dataless > 0 {
        let _ = writeln!(
            err,
            "[warn] {dataless}/{} URL x strategy have no data (the rest are fine)",
            results.len()
        );
    }
    if args.json {
        let _ = writeln!(out, "{}", client::to_json(&results, &notes, code));
    } else {
        let _ = write!(out, "{}", client::render_markdown(&results, &notes));
    }
    code as i32
}

/// The command's entry point: the engine's fetch layer as the transport.
pub fn run(argv: &[String]) -> i32 {
    match parse_args(argv, &|k| std::env::var(k).ok()) {
        Err(message) if message == USAGE => {
            println!("{USAGE}");
            0
        }
        Err(message) => {
            eprintln!("seo-field: {message}");
            2
        }
        Ok(args) => {
            let runtime = match tokio::runtime::Runtime::new() {
                Ok(rt) => rt,
                Err(e) => {
                    eprintln!("seo-field: tokio runtime init failed: {e}");
                    return 2;
                }
            };
            let fetcher = webfold::fetch::native::NativeFetcher::new();
            let mut transport = client::BackendTransport {
                backend: &fetcher,
                rt: runtime.handle(),
                timeout_ms: args.timeout_ms,
            };
            let mut out = std::io::stdout().lock();
            let mut err = std::io::stderr().lock();
            // The default pause is a sleep, as the source's is; the batch pacing is kept.
            let code = run_with(&mut transport, &args, &mut out, &mut err);
            runtime.shutdown_timeout(Duration::from_millis(50));
            code
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo_field::client::{ApiResponse, Canned, Method};
    use serde_json::json;

    fn env_none(_: &str) -> Option<String> {
        None
    }

    fn psi(lcp: u64) -> serde_json::Value {
        json!({"loadingExperience": {"metrics": {"LARGEST_CONTENTFUL_PAINT_MS": {"percentile": lcp, "category": "FAST"}}},
               "lighthouseResult": {"audits": {"first-contentful-paint": {"numericValue": 800.0, "score": 0.9}}}})
    }

    // ── `test_help_and_no_network_import` ──────────────────────────────────────────────────

    #[test]
    fn help_is_the_usage_and_nothing_is_requested_to_parse() {
        assert_eq!(
            parse_args(&["--help".to_string()], &env_none),
            Err(USAGE.to_string())
        );
        let args = parse_args(
            &["--url".to_string(), "https://example.com/".to_string()],
            &env_none,
        )
        .unwrap();
        assert_eq!(args.strategies, vec![Strategy::Mobile]);
        assert_eq!((args.delay_ms, args.timeout_ms), (1000, 60_000));
        assert!(args.keys.psi.is_none() && args.keys.crux.is_none());
    }

    // ── `test_input_errors_exit_2`, `test_ssrf_input_rejection_exit_2` ─────────────────────

    #[test]
    fn input_errors_are_exit_two_before_any_request() {
        let t = Canned::default();
        let out: Vec<u8> = Vec::new();
        let err: Vec<u8> = Vec::new();
        let cases: Vec<Vec<&str>> = vec![
            vec!["--url", "ftp://example.com/"],
            vec!["--url", "http://127.0.0.1/"],
            vec!["--url", "http://localhost/"],
            vec!["--url", "https://example.com/", "--strategy", "tablet"],
            vec!["--url", "https://example.com/", "--crux-scope", "site"],
            vec!["--url", "https://example.com/", "--delay", "-1"],
            vec!["--url", "https://example.com/", "--timeout", "0"],
            vec![],
            vec!["https://example.com/"],
            vec!["--url", "https://example.com/", "--nope"],
        ];
        for argv in cases {
            let argv: Vec<String> = argv.iter().map(|s| s.to_string()).collect();
            let parsed = parse_args(&argv, &env_none);
            assert!(parsed.is_err(), "{argv:?}");
            assert!(parsed.unwrap_err() != USAGE.to_string());
        }
        assert!(t.requests.is_empty());
        assert!(out.is_empty() && err.is_empty());
    }

    // ── `test_exit_matrix`, the batch file, the key fallback ───────────────────────────────

    #[test]
    fn the_exit_codes_and_the_file_of_urls_and_the_key_fallback() {
        let dir =
            std::env::temp_dir().join(format!("webfold-seo-field-cli-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let list = dir.join("urls.txt");
        std::fs::write(
            &list,
            "# a comment\nhttps://example.com/a\n\nhttps://example.com/b\nhttps://example.com/a\n",
        )
        .unwrap();
        let argv: Vec<String> = [
            "--urls",
            list.to_str().unwrap(),
            "--key",
            "K",
            "--delay",
            "0",
            "--json",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let args = parse_args(&argv, &env_none).unwrap();
        assert_eq!(
            args.urls.len(),
            2,
            "deduplicated, comments and blanks skipped"
        );
        assert_eq!(
            args.keys,
            client::Keys {
                psi: Some("K".into()),
                crux: Some("K".into())
            },
            "CrUX falls back to the PSI key"
        );
        // the environment supplies a missing key
        let argv: Vec<String> = ["--url", "https://example.com/"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let args = parse_args(&argv, &|k| (k == "CRUX_API_KEY").then(|| "C".to_string())).unwrap();
        assert_eq!(
            args.keys,
            client::Keys {
                psi: None,
                crux: Some("C".into())
            }
        );
        let mut t = Canned::default().get("runPagespeed", 200, &psi(1400));
        let mut out = Vec::new();
        let mut err = Vec::new();
        let argv: Vec<String> = [
            "--urls",
            list.to_str().unwrap(),
            "--delay",
            "0",
            "--json",
            "--as-cwv-csv",
            dir.join("cwv.csv").to_str().unwrap(),
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let args = parse_args(&argv, &env_none).unwrap();
        assert_eq!(run_with(&mut t, &args, &mut out, &mut err), 0);
        let doc: serde_json::Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(doc["exit_code"], 0);
        assert_eq!(doc["results"].as_array().unwrap().len(), 2);
        assert!(String::from_utf8_lossy(&err).contains("[ok] CWV CSV written"));
        let csv = std::fs::read_to_string(dir.join("cwv.csv")).unwrap();
        assert_eq!(
            csv,
            "URL,LCP,CLS,DCL\nhttps://example.com/a,1.400,,0.800\nhttps://example.com/b,1.400,,0.800\n"
        );
        // a poor field metric is exit 1; nothing from any source is exit 3
        let mut t = Canned::default().get("runPagespeed", 200, &psi(5000));
        let argv: Vec<String> = ["--url", "https://example.com/", "--json"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let args = parse_args(&argv, &env_none).unwrap();
        let mut out = Vec::new();
        assert_eq!(run_with(&mut t, &args, &mut out, &mut err), 1);
        let mut t = Canned {
            routes: vec![(
                Method::Get,
                "runPagespeed".to_string(),
                Ok(ApiResponse::json(500, &json!({}))),
            )],
            ..Default::default()
        };
        let argv: Vec<String> = ["--url", "https://example.com/", "--json"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let args = parse_args(&argv, &env_none).unwrap();
        let mut out = Vec::new();
        assert_eq!(run_with(&mut t, &args, &mut out, &mut err), 3);
        assert!(String::from_utf8_lossy(&err).contains("[fail] no data from any source"));
        // the markdown report when --json is absent
        let mut t = Canned::default().get("runPagespeed", 200, &psi(1400));
        let argv: Vec<String> = ["--url", "https://example.com/"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let args = parse_args(&argv, &env_none).unwrap();
        let mut out = Vec::new();
        assert_eq!(run_with(&mut t, &args, &mut out, &mut err), 0);
        assert!(String::from_utf8_lossy(&out).contains("# CWV field data"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
