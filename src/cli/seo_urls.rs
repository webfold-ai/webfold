//! `webfold seo-urls <file-or-> [--format text|json|csv] [--out FILE] [--max N]
//! [--concurrency N]`: fetch each URL in a list and report its status, redirects, timing, headers
//! and, for HTML, title, meta robots and canonical.
//!
//! Exit codes: 0 the report was written (individual URL errors are in the report), 2 usage or
//! unreadable input.

use std::io::Read;
use webfold::fetch::native::NativeFetcher;
use webfold::seo_urls::{
    check_urls, parse_format, parse_url_list, render_csv, render_json, render_text, take_urls,
    OutputFormat, DEFAULT_CONCURRENCY, DEFAULT_MAX_URLS, MAX_CONCURRENCY,
};

const USAGE: &str = "\
{prog} — check the status, redirects and headers of a list of URLs

USAGE:
    {prog} <file-or-> [--format text|json|csv] [--out FILE] [--max N] [--concurrency N]

Reads one URL per line from FILE, or from standard input with `-`. Lines starting with `#` and
blank lines are skipped. Each redirect hop is a separate request through webfold's fetch backend,
which applies the destination policy (loopback is refused by default).

OPTIONS:
    --format FORMAT    text (default), json or csv
    --out FILE         write the report to FILE instead of stdout
    --max N            check at most N URLs (default 1000)
    --concurrency N    requests in flight, 1..=32 (default 8; larger values are capped at 32)
    -h, --help         this help

EXIT CODES:
    0  the report was written
    2  bad arguments, or the input could not be read
";

/// Parsed command-line options.
#[derive(Debug, Clone, PartialEq)]
pub struct Args {
    /// `-` for standard input.
    pub input: String,
    pub format: OutputFormat,
    pub out: Option<String>,
    pub max: usize,
    pub concurrency: usize,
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

fn whole_number(raw: &str, flag: &str) -> Result<usize, String> {
    raw.parse()
        .map_err(|_| format!("{flag} needs a whole number, got {raw:?}"))
}

/// Parse the arguments after the subcommand name.
pub fn parse_args(args: &[String]) -> Result<Parsed, String> {
    let mut input: Option<String> = None;
    let mut parsed = Args {
        input: String::new(),
        format: OutputFormat::Text,
        out: None,
        max: DEFAULT_MAX_URLS,
        concurrency: DEFAULT_CONCURRENCY,
    };
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-h" | "--help" => return Ok(Parsed::Help),
            "--out" => parsed.out = Some(flag_value(args, &mut i, arg)?),
            "--format" => {
                let raw = flag_value(args, &mut i, arg)?;
                parsed.format = parse_format(&raw)
                    .ok_or_else(|| format!("--format needs text, json or csv, got {raw:?}"))?;
            }
            "--max" => {
                let n = whole_number(&flag_value(args, &mut i, arg)?, arg)?;
                if n == 0 {
                    return Err("--max must be at least 1".to_string());
                }
                parsed.max = n;
            }
            "--concurrency" => {
                let n = whole_number(&flag_value(args, &mut i, arg)?, arg)?;
                if n == 0 {
                    return Err("--concurrency must be at least 1".to_string());
                }
                parsed.concurrency = n.min(MAX_CONCURRENCY);
            }
            flag if flag.starts_with('-') && flag != "-" => {
                return Err(format!("unknown option: {flag}"));
            }
            positional => {
                if input.is_some() {
                    return Err(format!(
                        "only one input may be given, found a second: {positional}"
                    ));
                }
                input = Some(positional.to_string());
            }
        }
        i += 1;
    }
    parsed.input = input.ok_or("missing <file-or-> (use - to read URLs from standard input)")?;
    Ok(Parsed::Run(parsed))
}

/// Entry point for `webfold seo-urls`. Returns the process exit code.
pub fn run(args: &[String]) -> i32 {
    run_with(args.get(2..).unwrap_or(&[]), "webfold seo-urls")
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
    let text = if args.input == "-" {
        let mut buf = String::new();
        if let Err(e) = std::io::stdin().read_to_string(&mut buf) {
            eprintln!("{prog}: cannot read standard input: {e}");
            return 2;
        }
        buf
    } else {
        match std::fs::read_to_string(&args.input) {
            Ok(t) => t,
            Err(e) => {
                eprintln!("{prog}: cannot read {}: {e}", args.input);
                return 2;
            }
        }
    };
    let (urls, dropped) = take_urls(parse_url_list(&text), args.max);
    if urls.is_empty() {
        eprintln!("{prog}: the input has no URLs");
        return 2;
    }

    let runtime = match tokio::runtime::Runtime::new() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("{prog}: tokio runtime init failed: {e}");
            return 2;
        }
    };
    let fetcher = NativeFetcher::new();
    let handle = runtime.handle().clone();
    let concurrency = args.concurrency;
    // The checks block on the runtime, so they run on a blocking thread, as seo-audit does.
    let outcome = runtime.block_on(async move {
        tokio::task::spawn_blocking(move || check_urls(&fetcher, &handle, &urls, concurrency)).await
    });
    let reports = match outcome {
        Ok(reports) => reports,
        Err(e) => {
            eprintln!("{prog}: the checks failed to run: {e}");
            return 2;
        }
    };
    let body = match args.format {
        OutputFormat::Text => render_text(&reports, dropped),
        OutputFormat::Json => render_json(&reports, dropped),
        OutputFormat::Csv => render_csv(&reports),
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
    fn defaults_apply_to_a_file_input() {
        let a = run_args(&["urls.txt"]);
        assert_eq!(a.input, "urls.txt");
        assert_eq!(a.format, OutputFormat::Text);
        assert_eq!((a.max, a.concurrency), (1000, 8));
        assert_eq!(a.out, None);
    }

    #[test]
    fn dash_means_standard_input_and_flags_apply() {
        let a = run_args(&[
            "-",
            "--format",
            "json",
            "--out",
            "r.json",
            "--max",
            "50",
            "--concurrency",
            "4",
        ]);
        assert_eq!(a.input, "-");
        assert_eq!(a.format, OutputFormat::Json);
        assert_eq!(a.out.as_deref(), Some("r.json"));
        assert_eq!((a.max, a.concurrency), (50, 4));
    }

    #[test]
    fn concurrency_is_capped_not_refused() {
        assert_eq!(
            run_args(&["-", "--concurrency", "500"]).concurrency,
            MAX_CONCURRENCY
        );
    }

    #[test]
    fn argument_errors_are_specific() {
        assert!(parse_args(&s(&[]))
            .unwrap_err()
            .contains("missing <file-or->"));
        assert!(parse_args(&s(&["a", "b"]))
            .unwrap_err()
            .contains("only one input"));
        assert!(parse_args(&s(&["a", "--format", "yaml"]))
            .unwrap_err()
            .contains("text, json or csv"));
        assert!(parse_args(&s(&["a", "--max"]))
            .unwrap_err()
            .contains("needs a value"));
        assert!(parse_args(&s(&["a", "--max", "x"]))
            .unwrap_err()
            .contains("whole number"));
        assert_eq!(
            parse_args(&s(&["a", "--max", "0"])).unwrap_err(),
            "--max must be at least 1"
        );
        assert_eq!(
            parse_args(&s(&["a", "--concurrency", "0"])).unwrap_err(),
            "--concurrency must be at least 1"
        );
        assert_eq!(
            parse_args(&s(&["a", "--nope"])).unwrap_err(),
            "unknown option: --nope"
        );
    }

    #[test]
    fn help_is_recognised() {
        assert_eq!(parse_args(&s(&["-h"])), Ok(Parsed::Help));
    }

    #[test]
    fn unreadable_input_and_empty_input_exit_2() {
        assert_eq!(
            run_with(&s(&["/nonexistent/webfold-test/urls.txt"]), "t"),
            2
        );
        assert_eq!(run_with(&s(&["--max", "x", "a"]), "t"), 2);
        let path =
            std::env::temp_dir().join(format!("webfold-seo-urls-cli-{}.txt", std::process::id()));
        std::fs::write(&path, "# only a comment\n\n").expect("write fixture");
        let code = run_with(&[path.to_string_lossy().into_owned()], "t");
        let _ = std::fs::remove_file(&path);
        assert_eq!(code, 2, "an input with no URLs is a usage error");
    }
}
