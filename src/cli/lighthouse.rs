//! `webfold lighthouse <url>`: a Lighthouse-compatible audit of one page, or of a site with
//! `--site`, on webfold's own engine (no Chrome, no Node).
//!
//! Exit codes: 0 the run finished and every threshold and budget held, 1 a threshold or budget
//! failed, 2 usage error, bad URL, budget file or fetch error. The benchmark binary calls [`run`]
//! with the arguments after `lighthouse`.

use std::fmt::Write as _;
use webfold::fetch::hop_guard;
use webfold::lighthouse::site::{budget, history, report, run_job, Job, Report};
use webfold::lighthouse::{config, lhr, FormFactor, Settings};

const DEFAULT_MAX_PAGES: usize = 50;
const MAX_PAGES_LIMIT: usize = 500;
const DEFAULT_SAMPLE: usize = 5;
const MAX_SAMPLE: usize = 10_000;
/// Largest budget file read.
const MAX_BUDGET_BYTES: u64 = 1 << 20;
/// Options that only a site run uses.
const SITE_ONLY: [&str; 7] = [
    "--max-pages",
    "--max-render-pages",
    "--sample",
    "--no-sampling",
    "--include",
    "--exclude",
    "--full",
];
/// Options that the history-only comparison (no URL) accepts.
const HISTORY_ONLY: [&str; 3] = ["--history", "--compare", "--quiet"];

const USAGE: &str = "\
{prog} — Lighthouse-compatible audit of a page or a site, on webfold's own engine

USAGE:
    {prog} <url> [--form-factor mobile|desktop] [--only-categories a,b]
                 [--output json|md|csv] [--output-path FILE] [--fail-under N]
                 [--budget FILE] [--quiet]
    {prog} <url> --site [--max-pages N] [--sample N | --no-sampling]
                 [--include GLOB]... [--exclude GLOB]... [--full] [options above]
    {prog} <url> --history DIR [--compare]     append this run; with --compare, show the change
    {prog} --history DIR --compare             the change in the last two runs of each URL

OPTIONS:
    --form-factor F      mobile (default) or desktop
    --only-categories a,b
                         categories to run: performance, accessibility, best-practices, seo,
                         agentic-browsing (default: all)
    --output FORMAT      json, md or csv (default: a terminal summary)
    --output-path FILE   write the output to FILE instead of stdout
    --fail-under N       exit 1 when a category score is below N (0 to 100), or unscored
    --budget FILE        JSON budget: {\"categories\", \"metrics\", \"audits\"}; exit 1 when broken
    --allow-script-post  let the audited site's own scripts send POST requests while rendering; off, such requests
                         are not sent. PUT, PATCH and DELETE are never sent.
    --quiet              no progress lines on stderr
    --site               crawl and audit many pages from one crawl
    --max-pages N        pages to crawl, 1 to 500 (default 50; site only)
    --max-render-pages N render (run the scripts of) at most N crawled pages (default: every crawled page)
    --sample N           keep N pages per dynamic-route group (default 5; site only)
    --no-sampling        audit every page of every route group (site only)
    --include GLOB       audit only paths matching GLOB, e.g. /product/* (site only, repeatable)
    --exclude GLOB       drop paths matching GLOB (site only, repeatable)
    --full               embed each page's whole result in the JSON (site only)
    --history DIR        append one line per run to DIR/lighthouse-history.jsonl
    --compare            with --history: the change against the previous run of this URL and
                         form factor (or, with no URL, for every URL in the history)
    -h, --help           this help

EXIT CODES:
    0  the run finished and every threshold and budget held
    1  a threshold or budget failed
    2  usage error, bad URL, unreadable budget file, or the start page could not be fetched
";

/// The usage text, with the program name filled in.
pub fn usage(prog: &str) -> String {
    USAGE.replace("{prog}", prog)
}

/// The output format of the run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    Terminal,
    Json,
    Md,
    Csv,
}

/// Parsed options. `url` is `None` only for the history-only comparison.
#[derive(Debug, Clone, PartialEq)]
pub struct Args {
    pub url: Option<String>,
    pub form_factor: FormFactor,
    pub only_categories: Vec<String>,
    pub output: Output,
    pub output_path: Option<String>,
    pub fail_under: Option<u32>,
    pub budget: Option<String>,
    pub quiet: bool,
    pub site: bool,
    pub max_pages: usize,
    /// `--max-render-pages`: render (run the scripts of) at most this many crawled pages. None renders every page.
    pub max_render_pages: Option<usize>,
    /// Pages kept per dynamic-route group; `None` for `--no-sampling`.
    pub sample: Option<usize>,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub full: bool,
    pub history: Option<String>,
    pub compare: bool,
    /// `--allow-script-post`: let page scripts send POST requests while rendering.
    pub script_post: bool,
}

#[derive(Debug, PartialEq)]
pub enum Parsed {
    Run(Box<Args>),
    Help,
}

fn defaults() -> Args {
    Args {
        url: None,
        form_factor: FormFactor::Mobile,
        only_categories: Vec::new(),
        output: Output::Terminal,
        output_path: None,
        fail_under: None,
        budget: None,
        quiet: false,
        site: false,
        max_pages: DEFAULT_MAX_PAGES,
        max_render_pages: None,
        sample: Some(DEFAULT_SAMPLE),
        include: Vec::new(),
        exclude: Vec::new(),
        full: false,
        history: None,
        compare: false,
        script_post: false,
    }
}

/// The value after `flag`, advancing the cursor past it.
fn flag_value(args: &[String], i: &mut usize, flag: &str) -> Result<String, String> {
    *i += 1;
    args.get(*i)
        .cloned()
        .ok_or_else(|| format!("{flag} needs a value"))
}

fn parse_bounded(raw: &str, flag: &str, min: usize, max: usize) -> Result<usize, String> {
    let n: usize = raw
        .parse()
        .map_err(|_| format!("{flag} needs a whole number, got {raw:?}"))?;
    if n < min || n > max {
        return Err(format!(
            "{flag} needs a number from {min} to {max}, got {n}"
        ));
    }
    Ok(n)
}

fn parse_score(raw: &str) -> Result<u32, String> {
    let n: u32 = raw
        .parse()
        .map_err(|_| format!("--fail-under needs a score from 0 to 100, got {raw:?}"))?;
    if n > 100 {
        return Err(format!("--fail-under needs a score from 0 to 100, got {n}"));
    }
    Ok(n)
}

fn parse_categories(raw: &str) -> Result<Vec<String>, String> {
    let known: Vec<&str> = config::categories().iter().map(|c| c.id).collect();
    let mut out = Vec::new();
    for part in raw.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        if !known.contains(&part) {
            return Err(format!(
                "--only-categories: unknown category {part:?} (known: {})",
                known.join(", ")
            ));
        }
        out.push(part.to_string());
    }
    if out.is_empty() {
        return Err("--only-categories needs at least one category".into());
    }
    Ok(out)
}

fn parse_glob(raw: &str, flag: &str) -> Result<String, String> {
    if !raw.starts_with('/') {
        return Err(format!(
            "{flag} needs a path glob starting with /, got {raw:?}"
        ));
    }
    Ok(raw.to_string())
}

/// The start URL must be an absolute http or https URL with a host.
fn validate_url(raw: &str) -> Result<(), String> {
    let parsed = url::Url::parse(raw).map_err(|e| format!("invalid URL {raw:?}: {e}"))?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => return Err(format!("URL must be http or https, got {other}:")),
    }
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err(format!("URL has no host: {raw}"));
    }
    Ok(())
}

/// Parse the arguments that follow `lighthouse`. Every error is a usage error.
pub fn parse_args(args: &[String]) -> Result<Parsed, String> {
    let mut a = defaults();
    let mut seen: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        if matches!(arg, "-h" | "--help") {
            return Ok(Parsed::Help);
        }
        if arg.starts_with('-') {
            seen.push(arg.to_string());
        }
        match arg {
            "--site" => a.site = true,
            "--quiet" => a.quiet = true,
            "--full" => a.full = true,
            "--compare" => a.compare = true,
            "--allow-script-post" => a.script_post = true,
            "--no-sampling" => a.sample = None,
            "--form-factor" => {
                let v = flag_value(args, &mut i, arg)?;
                a.form_factor = match v.as_str() {
                    "mobile" => FormFactor::Mobile,
                    "desktop" => FormFactor::Desktop,
                    other => {
                        return Err(format!(
                            "--form-factor needs mobile or desktop, got {other:?}"
                        ))
                    }
                };
            }
            "--only-categories" => {
                let v = flag_value(args, &mut i, arg)?;
                a.only_categories = parse_categories(&v)?;
            }
            "--output" => {
                let v = flag_value(args, &mut i, arg)?;
                a.output = match v.as_str() {
                    "json" => Output::Json,
                    "md" => Output::Md,
                    "csv" => Output::Csv,
                    other => return Err(format!("--output needs json, md or csv, got {other:?}")),
                };
            }
            "--output-path" => a.output_path = Some(flag_value(args, &mut i, arg)?),
            "--fail-under" => {
                let v = flag_value(args, &mut i, arg)?;
                a.fail_under = Some(parse_score(&v)?);
            }
            "--budget" => a.budget = Some(flag_value(args, &mut i, arg)?),
            "--history" => a.history = Some(flag_value(args, &mut i, arg)?),
            "--max-pages" => {
                let v = flag_value(args, &mut i, arg)?;
                a.max_pages = parse_bounded(&v, arg, 1, MAX_PAGES_LIMIT)?;
            }
            "--max-render-pages" => {
                let v = flag_value(args, &mut i, arg)?;
                a.max_render_pages = Some(parse_bounded(&v, arg, 1, MAX_PAGES_LIMIT)?);
            }
            "--sample" => {
                let v = flag_value(args, &mut i, arg)?;
                a.sample = Some(parse_bounded(&v, arg, 1, MAX_SAMPLE)?);
            }
            "--include" => {
                let v = flag_value(args, &mut i, arg)?;
                a.include.push(parse_glob(&v, arg)?);
            }
            "--exclude" => {
                let v = flag_value(args, &mut i, arg)?;
                a.exclude.push(parse_glob(&v, arg)?);
            }
            flag if flag.starts_with('-') => return Err(format!("unknown option: {flag}")),
            positional => {
                if a.url.is_some() {
                    return Err(format!(
                        "only one URL may be given, found a second: {positional}"
                    ));
                }
                a.url = Some(positional.to_string());
            }
        }
        i += 1;
    }

    if seen.iter().any(|f| f == "--sample") && seen.iter().any(|f| f == "--no-sampling") {
        return Err("--sample and --no-sampling cannot be combined".into());
    }
    if a.compare && a.history.is_none() {
        return Err("--compare needs --history DIR".into());
    }
    match &a.url {
        None => {
            if a.history.is_none() || !a.compare {
                return Err("missing <url> (without a URL, use --history DIR --compare)".into());
            }
            if let Some(f) = seen.iter().find(|f| !HISTORY_ONLY.contains(&f.as_str())) {
                return Err(format!("{f} needs a URL"));
            }
        }
        Some(url) => {
            validate_url(url)?;
            if !a.site {
                if let Some(f) = seen.iter().find(|f| SITE_ONLY.contains(&f.as_str())) {
                    return Err(format!("{f} needs --site"));
                }
            }
        }
    }
    Ok(Parsed::Run(Box::new(a)))
}

/// Entry point for `webfold lighthouse`. Returns the process exit code.
pub fn run_lighthouse(args: &[String]) -> i32 {
    run(args.get(2..).unwrap_or(&[]), "webfold lighthouse")
}

/// Run the command from the arguments after `lighthouse`. `prog` names the program in messages.
pub fn run(rest: &[String], prog: &str) -> i32 {
    let args = match parse_args(rest) {
        Ok(Parsed::Help) => {
            print!("{}", usage(prog));
            return 0;
        }
        Ok(Parsed::Run(a)) => *a,
        Err(e) => {
            eprintln!("{prog}: {e}\n\n{}", usage(prog));
            return 2;
        }
    };
    if args.script_post {
        // The job's settings do not carry the option yet (src/lighthouse/site.rs builds the audit options).
        eprintln!("{prog}: --allow-script-post is not passed to the audit yet; page scripts' POST requests stay unsent");
    }
    let Some(url) = args.url.clone() else {
        return compare_history(&args, prog);
    };
    if let Err(e) = hop_guard::check_url(&url) {
        eprintln!("{prog}: start URL refused: {e}");
        return 2;
    }
    let budget = match args.budget.as_deref().map(load_budget) {
        None => None,
        Some(Ok(b)) => Some(b),
        Some(Err(e)) => {
            eprintln!("{prog}: {e}");
            return 2;
        }
    };
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("{prog}: tokio runtime init failed: {e}");
            return 2;
        }
    };
    if !args.quiet {
        let what = if args.site {
            format!("site, up to {} pages", args.max_pages)
        } else {
            "one page".to_string()
        };
        eprintln!("{prog}: auditing {url} ({what})");
    }
    let job = Job {
        url: url.clone(),
        settings: Settings {
            form_factor: args.form_factor,
            only_categories: args.only_categories.clone(),
            live_network: true,
        },
        site: args.site,
        max_pages: args.max_pages,
        max_render_pages: args.max_render_pages,
        sample: args.sample,
        include: args.include.clone(),
        exclude: args.exclude.clone(),
        budget,
        fail_under: args.fail_under,
    };
    let fetcher = webfold::fetch::native::NativeFetcher::new();
    let handle = runtime.handle().clone();
    // The audit blocks on the runtime and some collectors need a reactor in scope, so it runs on
    // a blocking thread of this runtime, as the seo-audit command does.
    let outcome = runtime.block_on(async move {
        tokio::task::spawn_blocking(move || run_job(&fetcher, &handle, &job)).await
    });
    let report = match outcome {
        Ok(Ok(r)) => r,
        Ok(Err(e)) => {
            eprintln!("{prog}: the audit could not run: {e}");
            return 2;
        }
        Err(e) => {
            eprintln!("{prog}: the audit thread failed: {e}");
            return 2;
        }
    };
    if report.start_unreachable {
        eprintln!("{prog}: the start page {url} could not be fetched");
        return 2;
    }

    // The previous run is read before this one is appended.
    let mut comparison: Option<Vec<String>> = None;
    if let Some(dir) = &args.history {
        let entry = history::entry(&report);
        if args.compare {
            comparison = Some(match read_history(dir) {
                Ok(entries) => {
                    let ff = form_factor_key(&args);
                    match history::previous(&entries, &url, ff) {
                        Some(prev) => {
                            let since = prev.get("time").and_then(|t| t.as_str()).unwrap_or("?");
                            let mut lines = vec![format!("History: change since {since}")];
                            lines
                                .extend(history::comparison_lines(&history::compare(prev, &entry)));
                            lines
                        }
                        None => vec!["History: no earlier run of this URL and form factor".into()],
                    }
                }
                Err(e) => {
                    eprintln!("{prog}: {e}");
                    return 2;
                }
            });
        }
        if let Err(e) = history::append(std::path::Path::new(dir), &entry) {
            eprintln!("{prog}: {e}");
            return 2;
        }
    }

    let text = render(&args, &report);
    if let Some(path) = &args.output_path {
        if let Err(e) = std::fs::write(path, &text) {
            eprintln!("{prog}: cannot write {path}: {e}");
            return 2;
        }
    } else {
        print!("{text}");
    }
    if let Some(lines) = comparison {
        for line in lines {
            // Machine output keeps stdout clean, so the comparison goes to stderr there.
            if args.output == Output::Terminal {
                println!("{line}");
            } else {
                eprintln!("{line}");
            }
        }
    }
    let failures = report::failure_lines(&report);
    if report.failed() {
        for f in &failures {
            eprintln!("{prog}: {f}");
        }
        eprintln!("{prog}: {} threshold or budget failure(s)", failures.len());
        return 1;
    }
    0
}

fn form_factor_key(args: &Args) -> &'static str {
    match args.form_factor {
        FormFactor::Mobile => "mobile",
        FormFactor::Desktop => "desktop",
    }
}

fn load_budget(path: &str) -> Result<budget::Budget, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("cannot read budget {path}: {e}"))?;
    if meta.len() > MAX_BUDGET_BYTES {
        return Err(format!("budget {path} is larger than 1 MiB"));
    }
    let text =
        std::fs::read_to_string(path).map_err(|e| format!("cannot read budget {path}: {e}"))?;
    budget::parse(&text).map_err(|e| format!("budget {path}: {e}"))
}

fn read_history(dir: &str) -> Result<Vec<serde_json::Value>, String> {
    history::read_recent(std::path::Path::new(dir))
}

/// `--history DIR --compare` with no URL: the change between the last two runs of each URL and
/// form factor in the history.
fn compare_history(args: &Args, prog: &str) -> i32 {
    let Some(dir) = &args.history else {
        eprintln!("{prog}: --compare needs --history DIR");
        return 2;
    };
    let entries = match read_history(dir) {
        Ok(e) => e,
        Err(e) => {
            eprintln!("{prog}: {e}");
            return 2;
        }
    };
    let pairs = history::latest_pairs(&entries);
    if pairs.is_empty() {
        println!("No URL and form factor has two runs in {dir} yet.");
        return 0;
    }
    let mut out = String::new();
    for (url, ff, prev, cur) in pairs {
        let _ = writeln!(out, "{url} ({ff})");
        let _ = writeln!(
            out,
            "  {} -> {}",
            prev.get("time").and_then(|t| t.as_str()).unwrap_or("?"),
            cur.get("time").and_then(|t| t.as_str()).unwrap_or("?")
        );
        for line in history::comparison_lines(&history::compare(prev, cur)) {
            let _ = writeln!(out, "{line}");
        }
    }
    print!("{out}");
    0
}

/// The text of the run's output in the chosen format.
fn render(args: &Args, report: &Report) -> String {
    match (args.output, report.site) {
        (Output::Json, false) => match report.pages.first() {
            Some(p) => format!("{}\n", pretty(&lhr::to_json(&p.lhr))),
            None => String::new(),
        },
        (Output::Json, true) => format!("{}\n", pretty(&report::site_json(report, args.full))),
        (Output::Md, false) => report::page_markdown(report),
        (Output::Md, true) => report::site_markdown(report),
        (Output::Csv, false) => report::page_csv(report),
        (Output::Csv, true) => report::site_csv(report),
        (Output::Terminal, false) => report::page_terminal(report),
        (Output::Terminal, true) => report::site_terminal(report),
    }
}

fn pretty(v: &serde_json::Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_else(|_| v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    fn run_args(args: &[&str]) -> Args {
        match parse_args(&s(args)) {
            Ok(Parsed::Run(a)) => *a,
            other => panic!("expected a run, got {other:?}"),
        }
    }

    fn err(args: &[&str]) -> String {
        match parse_args(&s(args)) {
            Err(e) => e,
            other => panic!("expected an error, got {other:?}"),
        }
    }

    #[test]
    fn a_bare_url_takes_the_defaults() {
        let a = run_args(&["https://example.test/"]);
        assert_eq!(a.url.as_deref(), Some("https://example.test/"));
        assert_eq!(a.form_factor, FormFactor::Mobile);
        assert_eq!(a.output, Output::Terminal);
        assert!(!a.site && !a.quiet && !a.full && !a.compare);
        assert_eq!(a.max_pages, 50);
        assert_eq!(a.sample, Some(5));
        assert!(a.only_categories.is_empty() && a.fail_under.is_none());
    }

    #[test]
    fn every_option_parses() {
        let a = run_args(&[
            "https://example.test/",
            "--form-factor",
            "desktop",
            "--only-categories",
            "seo, performance",
            "--output",
            "md",
            "--output-path",
            "/tmp/x.md",
            "--fail-under",
            "90",
            "--budget",
            "budget.json",
            "--quiet",
            "--site",
            "--max-pages",
            "12",
            "--sample",
            "3",
            "--include",
            "/product/*",
            "--include",
            "/blog/**",
            "--exclude",
            "/product/1*",
            "--full",
            "--history",
            "/tmp/h",
            "--compare",
        ]);
        assert_eq!(a.form_factor, FormFactor::Desktop);
        assert_eq!(a.only_categories, vec!["seo", "performance"]);
        assert_eq!(a.output, Output::Md);
        assert_eq!(a.output_path.as_deref(), Some("/tmp/x.md"));
        assert_eq!(a.fail_under, Some(90));
        assert_eq!(a.budget.as_deref(), Some("budget.json"));
        assert!(a.quiet && a.site && a.full && a.compare);
        assert_eq!(a.max_pages, 12);
        assert_eq!(a.sample, Some(3));
        assert_eq!(a.include, vec!["/product/*", "/blog/**"]);
        assert_eq!(a.exclude, vec!["/product/1*"]);
        assert_eq!(a.history.as_deref(), Some("/tmp/h"));
    }

    #[test]
    fn max_render_pages_is_parsed_and_bounded() {
        assert_eq!(
            run_args(&["https://x.test/", "--site", "--max-render-pages", "4"]).max_render_pages,
            Some(4)
        );
        assert_eq!(run_args(&["https://x.test/"]).max_render_pages, None);
        assert!(
            err(&["https://x.test/", "--site", "--max-render-pages", "0"]).contains("from 1 to")
        );
    }

    #[test]
    fn no_sampling_turns_sampling_off() {
        let a = run_args(&["https://example.test/", "--site", "--no-sampling"]);
        assert_eq!(a.sample, None);
    }

    #[test]
    fn help_is_recognised() {
        assert_eq!(parse_args(&s(&["--help"])), Ok(Parsed::Help));
        assert_eq!(parse_args(&s(&["https://x.test/", "-h"])), Ok(Parsed::Help));
    }

    #[test]
    fn history_only_comparison_needs_no_url() {
        let a = run_args(&["--history", "/tmp/h", "--compare"]);
        assert!(a.url.is_none());
        assert!(a.compare);
    }

    #[test]
    fn every_usage_error_is_reported() {
        let cases: Vec<(&[&str], &str)> = vec![
            (&[], "missing <url>"),
            (&["--bogus", "https://x.test/"], "unknown option"),
            (&["https://x.test/", "--form-factor"], "needs a value"),
            (
                &["https://x.test/", "--form-factor", "tablet"],
                "mobile or desktop",
            ),
            (
                &["https://x.test/", "--only-categories", "fast"],
                "unknown category",
            ),
            (
                &["https://x.test/", "--only-categories", " , "],
                "at least one category",
            ),
            (&["https://x.test/", "--output", "html"], "json, md or csv"),
            (&["https://x.test/", "--fail-under", "101"], "from 0 to 100"),
            (
                &["https://x.test/", "--fail-under", "high"],
                "from 0 to 100",
            ),
            (
                &["https://x.test/", "--site", "--max-pages", "0"],
                "from 1 to 500",
            ),
            (
                &["https://x.test/", "--site", "--max-pages", "501"],
                "from 1 to 500",
            ),
            (
                &["https://x.test/", "--site", "--max-pages", "many"],
                "whole number",
            ),
            (&["https://x.test/", "--site", "--sample", "0"], "from 1 to"),
            (
                &[
                    "https://x.test/",
                    "--site",
                    "--sample",
                    "2",
                    "--no-sampling",
                ],
                "cannot be combined",
            ),
            (
                &["https://x.test/", "--site", "--include", "product/*"],
                "starting with /",
            ),
            (
                &["https://x.test/", "--site", "--exclude", "*.pdf"],
                "starting with /",
            ),
            (&["https://x.test/", "--budget"], "needs a value"),
            (&["https://x.test/", "--output-path"], "needs a value"),
            (&["https://x.test/", "https://y.test/"], "only one URL"),
            (&["ftp://x.test/"], "http or https"),
            (&["https://"], "invalid URL"),
            (&["https://x.test/", "--max-pages", "5"], "needs --site"),
            (&["https://x.test/", "--full"], "needs --site"),
            (&["https://x.test/", "--include", "/a"], "needs --site"),
            (&["--compare"], "needs --history"),
            (&["--history", "/tmp/h"], "missing <url>"),
            (
                &["--history", "/tmp/h", "--compare", "--site"],
                "needs a URL",
            ),
            (
                &["--history", "/tmp/h", "--compare", "--output", "json"],
                "needs a URL",
            ),
        ];
        for (args, want) in cases {
            let e = err(args);
            assert!(
                e.contains(want),
                "{args:?}: {e:?} does not mention {want:?}"
            );
        }
    }

    #[test]
    fn run_returns_the_usage_code_for_bad_arguments() {
        assert_eq!(run(&s(&["--bogus"]), "test"), 2);
        assert_eq!(run(&s(&["ftp://x.test/"]), "test"), 2);
        assert_eq!(
            run(
                &s(&["https://x.test/", "--budget", "/nonexistent/b.json"]),
                "test"
            ),
            2
        );
    }

    #[test]
    fn budget_files_are_read_and_checked() {
        let dir =
            std::env::temp_dir().join(format!("webfold-lh-cli-budget-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let good = dir.join("good.json");
        std::fs::write(&good, r#"{"categories": {"performance": 90}}"#).unwrap();
        let bad = dir.join("bad.json");
        std::fs::write(&bad, r#"{"categories": {"speed": 90}}"#).unwrap();
        assert!(load_budget(good.to_str().unwrap()).is_ok());
        assert!(load_budget(bad.to_str().unwrap())
            .unwrap_err()
            .contains("unknown category"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
