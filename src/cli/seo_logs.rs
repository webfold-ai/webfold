//! `webfold seo-logs <logfile>... [--audit report.json] [--format text|json|csv] [--out FILE]
//! [--verify-bots] [--top N]`: analyse web-server access logs for crawler activity.
//!
//! Exit codes: 0 the report was written, 2 usage or unreadable input. Malformed log lines are
//! counted in the report, not treated as errors.

use std::fs::File;
use webfold::seo_logs::audit_join::read_audit_text;
use webfold::seo_logs::render;
use webfold::seo_logs::report::ReportOptions;
use webfold::seo_urls::{parse_format, OutputFormat};

const DEFAULT_TOP: usize = 20;
const MAX_TOP: usize = 1000;

const USAGE: &str = "\
{prog} — analyse Apache or Nginx access logs for search, AI and SEO-tool crawlers

USAGE:
    {prog} <logfile>... [--audit report.json] [--format text|json|csv] [--out FILE]
                      [--verify-bots] [--top N]

Logs may be plain text or gzip. Combined and common log formats are read; a line that does not
parse is counted, not fatal. At most 5,000,000 lines are read per run; lines over 16 KB are skipped.

OPTIONS:
    --audit FILE       join with an audit report from `webfold seo-audit --json` (path only)
    --format FORMAT    text (default), json or csv
    --out FILE         write the report to FILE instead of stdout
    --verify-bots      verify each crawler request's IP; without a range file every crawler is
                       reported as not verifiable (no network is used)
    --bot-ranges NAME=FILE
                       a published IP range file for the crawler NAME (e.g. googlebot), in the
                       JSON shape operators publish: {\"prefixes\":[{\"ipv4Prefix\":...},
                       {\"ipv6Prefix\":...}]}. Repeatable; giving one implies --verify-bots.
                       Operators publish these files in their own documentation about verifying
                       their crawlers: download them and pass them here. This crate embeds none.
    --top N            rows in each ranked list, 1..=1000 (default 20)
    -h, --help         this help

EXIT CODES:
    0  the report was written
    2  bad arguments, or an input could not be read
";

/// Parsed command-line options.
#[derive(Debug, Clone, PartialEq)]
pub struct Args {
    pub files: Vec<String>,
    pub audit: Option<String>,
    pub format: OutputFormat,
    pub out: Option<String>,
    pub verify: bool,
    pub top: usize,
    /// `(crawler name, range file path)` pairs from `--bot-ranges`.
    pub bot_ranges: Vec<(String, String)>,
}

#[derive(Debug, PartialEq)]
pub enum Parsed {
    Run(Args),
    Help,
}

fn usage(prog: &str) -> String {
    USAGE.replace("{prog}", prog)
}

fn flag_value(args: &[String], i: &mut usize, flag: &str) -> Result<String, String> {
    *i += 1;
    args.get(*i)
        .cloned()
        .ok_or_else(|| format!("{flag} needs a value"))
}

/// Parse the arguments after the subcommand name.
pub fn parse_args(args: &[String]) -> Result<Parsed, String> {
    let mut parsed = Args {
        files: Vec::new(),
        audit: None,
        format: OutputFormat::Text,
        out: None,
        verify: false,
        top: DEFAULT_TOP,
        bot_ranges: Vec::new(),
    };
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-h" | "--help" => return Ok(Parsed::Help),
            "--verify-bots" => parsed.verify = true,
            "--bot-ranges" => {
                let raw = flag_value(args, &mut i, arg)?;
                match raw.split_once('=') {
                    Some((name, file)) if !name.trim().is_empty() && !file.trim().is_empty() => {
                        parsed
                            .bot_ranges
                            .push((name.trim().to_string(), file.trim().to_string()));
                        parsed.verify = true;
                    }
                    _ => return Err(format!("--bot-ranges needs NAME=FILE, got {raw:?}")),
                }
            }
            "--audit" => parsed.audit = Some(flag_value(args, &mut i, arg)?),
            "--out" => parsed.out = Some(flag_value(args, &mut i, arg)?),
            "--format" => {
                let raw = flag_value(args, &mut i, arg)?;
                parsed.format = parse_format(&raw)
                    .ok_or_else(|| format!("--format needs text, json or csv, got {raw:?}"))?;
            }
            "--top" => {
                let raw = flag_value(args, &mut i, arg)?;
                let n: usize = raw
                    .parse()
                    .map_err(|_| format!("--top needs a whole number, got {raw:?}"))?;
                if !(1..=MAX_TOP).contains(&n) {
                    return Err(format!("--top must be 1 to {MAX_TOP}, got {n}"));
                }
                parsed.top = n;
            }
            flag if flag.starts_with('-') => return Err(format!("unknown option: {flag}")),
            file => parsed.files.push(file.to_string()),
        }
        i += 1;
    }
    if parsed.files.is_empty() {
        return Err("seo-logs needs at least one log file".to_string());
    }
    Ok(Parsed::Run(parsed))
}

/// Entry point for `webfold seo-logs`. Returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    run_with(args.get(2..).unwrap_or(&[]), "webfold seo-logs")
}

fn run_with(rest: &[String], prog: &str) -> i32 {
    let args = match parse_args(rest) {
        Ok(Parsed::Help) => {
            print!("{}", usage(prog));
            return 0;
        }
        Ok(Parsed::Run(a)) => a,
        Err(e) => {
            eprintln!("{prog}: {e}\n\n{}", usage(prog));
            return 2;
        }
    };
    let audit = match &args.audit {
        Some(path) => match std::fs::read_to_string(path) {
            Ok(text) => match read_audit_text(&text) {
                Ok(snapshot) => Some(snapshot),
                Err(e) => {
                    eprintln!("{prog}: {path}: {e}");
                    return 2;
                }
            },
            Err(e) => {
                eprintln!("{prog}: cannot read {path}: {e}");
                return 2;
            }
        },
        None => None,
    };
    let mut handles = Vec::with_capacity(args.files.len());
    for path in &args.files {
        match File::open(path) {
            Ok(file) => handles.push(file),
            Err(e) => {
                eprintln!("{prog}: cannot read {path}: {e}");
                return 2;
            }
        }
    }
    let mut ranges = webfold::seo_logs::verify::RangeSet::default();
    for (name, file) in &args.bot_ranges {
        let text = match std::fs::read_to_string(file) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("{prog}: cannot read {file}: {e}");
                return 2;
            }
        };
        match webfold::seo_logs::verify::parse_range_file(&text) {
            Ok(cidrs) => ranges.insert(name, cidrs),
            Err(e) => {
                eprintln!("{prog}: {file}: {e}");
                return 2;
            }
        }
    }
    let opts = ReportOptions {
        top: args.top,
        verify: args.verify,
        ranges,
    };
    let analysis = match webfold::seo_logs::analyse_inputs(handles, opts, audit.as_ref()) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{prog}: cannot read the logs: {e}");
            return 2;
        }
    };
    if analysis.tally.truncated {
        eprintln!("{prog}: stopped at the 5,000,000 line cap; the report covers the lines read");
    }
    let body = match args.format {
        OutputFormat::Text => render::text(&analysis.report),
        OutputFormat::Json => render::json(&analysis.report),
        OutputFormat::Csv => render::csv(&analysis.report),
    };
    match &args.out {
        Some(path) => {
            if let Err(e) = std::fs::write(path, format!("{body}\n")) {
                eprintln!("{prog}: cannot write {path}: {e}");
                return 2;
            }
        }
        None => println!("{body}"),
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    fn run_args(args: &[&str]) -> Args {
        match parse_args(&s(args)) {
            Ok(Parsed::Run(a)) => a,
            other => panic!("expected a run, got {other:?}"),
        }
    }

    #[test]
    fn defaults_and_positional_files() {
        let a = run_args(&["access.log", "access.log.1.gz"]);
        assert_eq!(a.files, vec!["access.log", "access.log.1.gz"]);
        assert_eq!(a.format, OutputFormat::Text);
        assert_eq!(a.top, DEFAULT_TOP);
        assert!(!a.verify);
        assert_eq!(a.audit, None);
        assert_eq!(a.out, None);
    }

    #[test]
    fn every_flag_sets_its_option() {
        let a = run_args(&[
            "a.log",
            "--audit",
            "r.json",
            "--format",
            "csv",
            "--out",
            "o.csv",
            "--verify-bots",
            "--top",
            "5",
        ]);
        assert_eq!(a.audit.as_deref(), Some("r.json"));
        assert_eq!(a.format, OutputFormat::Csv);
        assert_eq!(a.out.as_deref(), Some("o.csv"));
        assert!(a.verify);
        assert_eq!(a.top, 5);
    }

    #[test]
    fn argument_errors_are_specific() {
        assert!(parse_args(&s(&[]))
            .unwrap_err()
            .contains("at least one log file"));
        assert!(parse_args(&s(&["--verify-bots"])).is_err());
        assert!(parse_args(&s(&["a.log", "--format", "xml"]))
            .unwrap_err()
            .contains("text, json or csv"));
        assert!(parse_args(&s(&["a.log", "--format"]))
            .unwrap_err()
            .contains("needs a value"));
        assert!(parse_args(&s(&["a.log", "--top", "lots"])).is_err());
        assert!(parse_args(&s(&["a.log", "--top", "0"]))
            .unwrap_err()
            .contains("1 to 1000"));
        assert!(parse_args(&s(&["a.log", "--top", "1001"])).is_err());
        assert_eq!(
            parse_args(&s(&["a.log", "--bogus"])).unwrap_err(),
            "unknown option: --bogus"
        );
    }

    #[test]
    fn bot_ranges_take_name_and_file_and_imply_verification() {
        let a = run_args(&[
            "a.log",
            "--bot-ranges",
            "googlebot=g.json",
            "--bot-ranges",
            "bingbot=b.json",
        ]);
        assert_eq!(
            a.bot_ranges,
            vec![
                ("googlebot".to_string(), "g.json".to_string()),
                ("bingbot".to_string(), "b.json".to_string())
            ]
        );
        assert!(a.verify);
        assert!(!run_args(&["a.log"]).verify);
        assert!(parse_args(&s(&["a.log", "--bot-ranges", "googlebot"]))
            .unwrap_err()
            .contains("NAME=FILE"));
        assert!(parse_args(&s(&["a.log", "--bot-ranges", "=g.json"])).is_err());
        assert!(parse_args(&s(&["a.log", "--bot-ranges", "googlebot="])).is_err());
    }

    #[test]
    fn help_is_recognised_anywhere() {
        assert_eq!(parse_args(&s(&["--help"])), Ok(Parsed::Help));
        assert_eq!(parse_args(&s(&["a.log", "-h"])), Ok(Parsed::Help));
    }

    #[test]
    fn unreadable_input_and_bad_audit_exit_2() {
        let missing = s(&["/nonexistent/webfold-test/access.log"]);
        assert_eq!(run_with(&missing, "t"), 2);
        let no_args: Vec<String> = Vec::new();
        assert_eq!(run_with(&no_args, "t"), 2);
        let bad_audit = s(&[
            "/nonexistent/webfold-test/access.log",
            "--audit",
            "/nonexistent/r.json",
        ]);
        assert_eq!(run_with(&bad_audit, "t"), 2);
    }

    #[test]
    fn a_small_log_writes_a_report_and_exits_0() {
        let path =
            std::env::temp_dir().join(format!("webfold-seo-logs-cli-{}.log", std::process::id()));
        let line = "66.249.66.1 - - [10/Oct/2026:09:00:01 +0000] \"GET /about HTTP/1.1\" 200 512 \"-\" \"Mozilla/5.0 (compatible; Googlebot/2.1)\"\nnot a log line\n";
        std::fs::write(&path, line).expect("write fixture");
        let out = path.with_extension("json");
        let args = s(&[
            path.to_str().unwrap(),
            "--format",
            "json",
            "--out",
            out.to_str().unwrap(),
            "--verify-bots",
        ]);
        let code = run_with(&args, "t");
        let written = std::fs::read_to_string(&out).unwrap_or_default();
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&out);
        assert_eq!(code, 0);
        let doc: serde_json::Value = serde_json::from_str(&written).expect("json output");
        assert_eq!(doc["totals"]["parsed"], 1);
        assert_eq!(doc["totals"]["malformed"], 1);
    }

    #[test]
    fn ipv4_and_ipv6_range_files_verify_and_an_impostor_is_outside() {
        let dir = std::env::temp_dir();
        let pid = std::process::id();
        let log = dir.join(format!("webfold-seo-logs-ranges-{pid}.log"));
        let ranges = dir.join(format!("webfold-seo-logs-ranges-{pid}.json"));
        let out = dir.join(format!("webfold-seo-logs-ranges-{pid}.out.json"));
        let google = "Mozilla/5.0 (compatible; Googlebot/2.1)";
        let body = format!(
            "66.249.66.1 - - [10/Oct/2026:09:00:01 +0000] \"GET / HTTP/1.1\" 200 1 \"-\" \"{google}\"\n\
             2001:4860:4801:1::5 - - [10/Oct/2026:09:00:02 +0000] \"GET / HTTP/1.1\" 200 1 \"-\" \"{google}\"\n\
             203.0.113.9 - - [10/Oct/2026:09:00:03 +0000] \"GET / HTTP/1.1\" 200 1 \"-\" \"{google}\"\n"
        );
        std::fs::write(&log, body).expect("write log");
        std::fs::write(
            &ranges,
            r#"{"prefixes":[{"ipv4Prefix":"66.249.64.0/19"},{"ipv6Prefix":"2001:4860:4801::/48"}]}"#,
        )
        .expect("write ranges");
        let args = s(&[
            log.to_str().unwrap(),
            "--bot-ranges",
            &format!("googlebot={}", ranges.to_str().unwrap()),
            "--format",
            "json",
            "--out",
            out.to_str().unwrap(),
        ]);
        let code = run_with(&args, "t");
        let written = std::fs::read_to_string(&out).unwrap_or_default();
        for p in [&log, &ranges, &out] {
            let _ = std::fs::remove_file(p);
        }
        assert_eq!(code, 0);
        let doc: serde_json::Value = serde_json::from_str(&written).expect("json output");
        let verdicts = &doc["bots"][0]["verification"];
        assert_eq!(verdicts["verified"], 2);
        assert_eq!(verdicts["outside published ranges"], 1);
    }

    #[test]
    fn a_bad_range_file_exits_2() {
        let path =
            std::env::temp_dir().join(format!("webfold-seo-logs-bad-{}.json", std::process::id()));
        std::fs::write(&path, "{\"prefixes\": []}").expect("write fixture");
        let args = s(&[
            "/nonexistent/webfold-test/access.log",
            "--bot-ranges",
            &format!("googlebot={}", path.to_str().unwrap()),
        ]);
        let code = run_with(&args, "t");
        let _ = std::fs::remove_file(&path);
        assert_eq!(code, 2);
    }
}
