//! `webfold seo-gsc <export.csv> --audit report.json [--queries FILE] [--format text|json|csv]
//! [--out FILE] [--min-impressions N] [--low-ctr PERCENT] [--top N]`: join a Search Console
//! Pages export to an audit report.
//!
//! Exit codes: 0 the report was written, 2 usage or unreadable input.

use webfold::seo_gsc::{self, GscOptions};
use webfold::seo_logs::audit_join::read_audit_text;
use webfold::seo_urls::{parse_format, OutputFormat};

const MAX_TOP: usize = 1000;

const USAGE: &str = "\
{prog} — join a Search Console performance export to an audit report

USAGE:
    {prog} <export.csv> --audit report.json [--queries FILE] [--format text|json|csv]
                      [--out FILE] [--min-impressions N] [--low-ctr PERCENT] [--top N]

Reads the English \"Pages\" export (columns: Top pages, Clicks, Impressions, CTR, Position). The
\"Queries\" export (Top queries, ...) is summarised, not joined: it has no page column.
Pages are matched by host and path; a leading www. and the scheme are ignored.

OPTIONS:
    --audit FILE           the audit report from `webfold seo-audit --json` (required)
    --queries FILE         the Queries export, summarised alongside the pages
    --format FORMAT        text (default), json or csv
    --out FILE             write the report to FILE instead of stdout
    --min-impressions N    impressions for the low-CTR view (default 100)
    --low-ctr PERCENT      CTR below this percentage is low (default 2)
    --top N                rows in each list, 1..=1000 (default 20)
    -h, --help             this help

EXIT CODES:
    0  the report was written
    2  bad arguments, or an input could not be read or parsed
";

/// Parsed command-line options.
#[derive(Debug, Clone, PartialEq)]
pub struct Args {
    pub pages: String,
    pub audit: String,
    pub queries: Option<String>,
    pub format: OutputFormat,
    pub out: Option<String>,
    pub options: GscOptions,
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
    let mut pages: Option<String> = None;
    let mut audit: Option<String> = None;
    let mut queries: Option<String> = None;
    let mut out: Option<String> = None;
    let mut format = OutputFormat::Text;
    let mut options = GscOptions::default();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-h" | "--help" => return Ok(Parsed::Help),
            "--audit" => audit = Some(flag_value(args, &mut i, arg)?),
            "--queries" => queries = Some(flag_value(args, &mut i, arg)?),
            "--out" => out = Some(flag_value(args, &mut i, arg)?),
            "--format" => {
                let raw = flag_value(args, &mut i, arg)?;
                format = parse_format(&raw)
                    .ok_or_else(|| format!("--format needs text, json or csv, got {raw:?}"))?;
            }
            "--min-impressions" => {
                let raw = flag_value(args, &mut i, arg)?;
                options.min_impressions = raw
                    .parse()
                    .map_err(|_| format!("--min-impressions needs a whole number, got {raw:?}"))?;
            }
            "--low-ctr" => {
                let raw = flag_value(args, &mut i, arg)?;
                let pct: f64 = raw
                    .parse()
                    .map_err(|_| format!("--low-ctr needs a percentage, got {raw:?}"))?;
                if !pct.is_finite() || !(0.0..=100.0).contains(&pct) {
                    return Err(format!("--low-ctr must be between 0 and 100, got {raw}"));
                }
                options.low_ctr = pct / 100.0;
            }
            "--top" => {
                let raw = flag_value(args, &mut i, arg)?;
                let n: usize = raw
                    .parse()
                    .map_err(|_| format!("--top needs a whole number, got {raw:?}"))?;
                if !(1..=MAX_TOP).contains(&n) {
                    return Err(format!("--top must be 1 to {MAX_TOP}, got {n}"));
                }
                options.top = n;
            }
            flag if flag.starts_with('-') => return Err(format!("unknown option: {flag}")),
            positional => {
                if pages.is_some() {
                    return Err(format!(
                        "only one export may be given, found a second: {positional}"
                    ));
                }
                pages = Some(positional.to_string());
            }
        }
        i += 1;
    }
    let pages = pages.ok_or("missing <export.csv>")?;
    let audit = audit.ok_or("seo-gsc needs --audit <report.json>")?;
    Ok(Parsed::Run(Args {
        pages,
        audit,
        queries,
        format,
        out,
        options,
    }))
}

/// Entry point for `webfold seo-gsc`. Returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    run_with(args.get(2..).unwrap_or(&[]), "webfold seo-gsc")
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
    let read =
        |path: &str| std::fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"));
    let pages_text = match read(&args.pages) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{prog}: {e}");
            return 2;
        }
    };
    let pages = match seo_gsc::parse_pages(&pages_text) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{prog}: {}: {e}", args.pages);
            return 2;
        }
    };
    let queries = match &args.queries {
        Some(path) => match read(path)
            .and_then(|t| seo_gsc::parse_queries(&t).map_err(|e| format!("{path}: {e}")))
        {
            Ok(q) => Some(q),
            Err(e) => {
                eprintln!("{prog}: {e}");
                return 2;
            }
        },
        None => None,
    };
    let audit_text = match read(&args.audit) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("{prog}: {e}");
            return 2;
        }
    };
    let audit = match read_audit_text(&audit_text) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{prog}: {}: {e}", args.audit);
            return 2;
        }
    };
    let report = seo_gsc::join(&pages, queries.as_deref(), &audit, args.options);
    let body = seo_gsc::render(&report, args.format);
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
    fn defaults_with_the_two_required_inputs() {
        let a = run_args(&["Pages.csv", "--audit", "r.json"]);
        assert_eq!(a.pages, "Pages.csv");
        assert_eq!(a.audit, "r.json");
        assert_eq!(a.queries, None);
        assert_eq!(a.format, OutputFormat::Text);
        assert_eq!(a.options, GscOptions::default());
    }

    #[test]
    fn every_flag_sets_its_option() {
        let a = run_args(&[
            "Pages.csv",
            "--audit",
            "r.json",
            "--queries",
            "Queries.csv",
            "--format",
            "json",
            "--out",
            "o.json",
            "--min-impressions",
            "50",
            "--low-ctr",
            "3",
            "--top",
            "7",
        ]);
        assert_eq!(a.queries.as_deref(), Some("Queries.csv"));
        assert_eq!(a.format, OutputFormat::Json);
        assert_eq!(a.out.as_deref(), Some("o.json"));
        assert_eq!(a.options.min_impressions, 50);
        assert!((a.options.low_ctr - 0.03).abs() < 1e-12);
        assert_eq!(a.options.top, 7);
    }

    #[test]
    fn argument_errors_are_specific() {
        assert!(parse_args(&s(&["Pages.csv"]))
            .unwrap_err()
            .contains("--audit"));
        assert!(parse_args(&s(&["--audit", "r.json"]))
            .unwrap_err()
            .contains("missing <export.csv>"));
        assert!(parse_args(&s(&["a", "b", "--audit", "r"]))
            .unwrap_err()
            .contains("only one export"));
        assert!(parse_args(&s(&["a", "--audit", "r", "--format", "xml"])).is_err());
        assert!(parse_args(&s(&["a", "--audit", "r", "--low-ctr", "150"]))
            .unwrap_err()
            .contains("between 0 and 100"));
        assert!(parse_args(&s(&["a", "--audit", "r", "--low-ctr", "x"])).is_err());
        assert!(parse_args(&s(&["a", "--audit", "r", "--top", "0"])).is_err());
        assert!(parse_args(&s(&["a", "--audit", "r", "--min-impressions", "-1"])).is_err());
        assert!(parse_args(&s(&["a", "--audit", "r", "--queries"]))
            .unwrap_err()
            .contains("needs a value"));
        assert_eq!(
            parse_args(&s(&["a", "--audit", "r", "--zap"])).unwrap_err(),
            "unknown option: --zap"
        );
    }

    #[test]
    fn help_is_recognised() {
        assert_eq!(parse_args(&s(&["--help"])), Ok(Parsed::Help));
    }

    #[test]
    fn unreadable_inputs_exit_2() {
        assert_eq!(
            run_with(
                &s(&[
                    "/nonexistent/webfold-test/Pages.csv",
                    "--audit",
                    "/nonexistent/r.json"
                ]),
                "t"
            ),
            2
        );
        assert_eq!(
            run_with(&s(&["x.csv"]), "t"),
            2,
            "no --audit is a usage error"
        );
    }

    #[test]
    fn a_bad_export_or_audit_exits_2() {
        let dir = std::env::temp_dir();
        let pid = std::process::id();
        let export = dir.join(format!("webfold-seo-gsc-cli-{pid}.csv"));
        let audit = dir.join(format!("webfold-seo-gsc-cli-{pid}.json"));
        std::fs::write(&export, "Foo\n1\n").expect("write fixture");
        std::fs::write(&audit, "{\"pages\": []}").expect("write fixture");
        let args = s(&[export.to_str().unwrap(), "--audit", audit.to_str().unwrap()]);
        let code = run_with(&args, "t");
        std::fs::write(
            &export,
            "Top pages,Clicks,Impressions,CTR,Position\nhttps://ex.test/,1,10,10%,2\n",
        )
        .expect("rewrite");
        std::fs::write(&audit, "not json").expect("rewrite");
        let bad_json = run_with(&args, "t");
        let _ = std::fs::remove_file(&export);
        let _ = std::fs::remove_file(&audit);
        assert_eq!(code, 2, "export without a page column");
        assert_eq!(bad_json, 2, "audit that is not JSON");
    }
}
