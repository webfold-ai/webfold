//! `webfold seo-audit <url>`: run the site audit from the command line.
//!
//! The audit is the one the MCP `site_audit` tool runs (`crate::mcp::site_audit_report`).
//! The default output is a text report. `--json` prints the JSON report on stdout and nothing
//! else. Logs go to stderr.
//!
//! Exit codes: 0 the audit ran, 1 the score is below `--fail-under`, 2 the audit could not run.

use crate::seo_probe::AuditOptions;
use serde_json::Value;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use webfold::fetch::hop_guard;

const DEFAULT_MAX_PAGES: usize = 50;
const MAX_PAGES_LIMIT: u64 = 500;

const USAGE: &str = "\
{prog} — audit a site for SEO, accessibility and crawl problems

USAGE:
    {prog} <url> [--max-pages N] [--json] [--no-render]
                      [--no-api-probes] [--offline-extras] [--out FILE] [--fail-under N]
                      [--threat-list FILE] [--llm-quality] [--allow-script-post]

OPTIONS:
    --max-pages N       pages to crawl, clamped to 1..=500 (default 50)
    --max-render-pages N  render (run the scripts of) at most N crawled pages (default: every crawled page)
    --json              print the full JSON report on stdout and nothing else
    --no-render        skip the page-script render and the layout facts
    --no-api-probes     skip the read-only API exposure probes
    --offline-extras    make no live network requests beyond the crawl
    --out FILE          also write the JSON report to FILE
    --fail-under N      exit 1 when the overall score is below N (0..=100)
    --export-dir DIR    write pages.csv, findings.csv, report.md and report.json into DIR
    --history DIR       store the report as DIR/<host>/<UTC time>.json (newest 50 kept per host)
    --policy FILE       apply a rule policy (JSON: disable, severity, unscored, categories)
    --extract 'NAME=CSS'  extract the text of matching elements on each page (repeatable)
    --search 'TEXT'     check whether TEXT occurs in each page's visible text (repeatable)
    --persist-dir DIR   write the run's per-category files under DIR (findings/<category>.md, envelope.json)
    --resume            with --persist-dir, read each category back from its file instead of rebuilding it
    --apply-fixes DIR   write the fix plan's artefacts under DIR (the report carries previews without it)
    --threat-list FILE  hosts or URLs, one per line, checked against the page's outbound references
    --llm-quality       ask the configured model to judge up to 10 pages' main text (OPENAI_API_KEY)
    --allow-script-post let the audited site's own scripts send POST requests while rendering; off, such requests
                        are not sent. PUT, PATCH and DELETE are never sent.
    -h, --help          this help

EXIT CODES:
    0  the audit ran (and the score met --fail-under, when given)
    1  the score is below --fail-under
    2  the audit could not run (bad arguments, bad URL, start page unreachable)
";

/// The usage text, with the program name filled in.
pub fn usage(prog: &str) -> String {
    USAGE.replace("{prog}", prog)
}

/// Parsed command-line options for one audit.
#[derive(Debug, Clone, PartialEq)]
pub struct SeoAuditArgs {
    pub url: String,
    pub max_pages: usize,
    pub json: bool,
    pub render: bool,
    pub api_probes: bool,
    pub live_network: bool,
    pub out: Option<String>,
    pub fail_under: Option<u32>,
    pub threat_list: Option<String>,
    pub llm_quality: bool,
    pub script_post: bool,
    pub max_render_pages: Option<usize>,
    pub export_dir: Option<String>,
    pub history: Option<String>,
    pub policy: Option<String>,
    pub extract: Vec<String>,
    pub search: Vec<String>,
    /// `--persist-dir DIR`: write the run's per-category files under DIR.
    pub persist_dir: Option<String>,
    /// `--resume`: with `--persist-dir`, read each category back from its file.
    pub resume: bool,
    /// `--apply-fixes DIR`: write the fix plan's artefacts under DIR (a dry run without it).
    pub apply_fixes: Option<String>,
}

#[derive(Debug, PartialEq)]
// One value per process, built once from the command line: boxing the arguments would only add an
// indirection.
#[allow(clippy::large_enum_variant)]
pub enum Parsed {
    Run(SeoAuditArgs),
    Help,
}

/// Parse the arguments that follow the subcommand name (or the program name).
pub fn parse_args(args: &[String]) -> Result<Parsed, String> {
    let mut url: Option<String> = None;
    let mut parsed = SeoAuditArgs {
        url: String::new(),
        max_pages: DEFAULT_MAX_PAGES,
        json: false,
        render: true,
        api_probes: true,
        live_network: true,
        out: None,
        fail_under: None,
        threat_list: None,
        llm_quality: false,
        script_post: false,
        max_render_pages: None,
        export_dir: None,
        history: None,
        policy: None,
        extract: Vec::new(),
        search: Vec::new(),
        persist_dir: None,
        resume: false,
        apply_fixes: None,
    };
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-h" | "--help" => return Ok(Parsed::Help),
            "--json" => parsed.json = true,
            "--no-render" => parsed.render = false,
            "--no-api-probes" => parsed.api_probes = false,
            "--offline-extras" => parsed.live_network = false,
            "--llm-quality" => parsed.llm_quality = true,
            "--allow-script-post" => parsed.script_post = true,
            "--max-render-pages" => {
                let v = flag_value(args, &mut i, arg)?;
                parsed.max_render_pages = Some(parse_max_render_pages(&v)?);
            }
            "--threat-list" => parsed.threat_list = Some(flag_value(args, &mut i, arg)?),
            "--max-pages" => {
                let v = flag_value(args, &mut i, arg)?;
                parsed.max_pages = parse_max_pages(&v)?;
            }
            "--out" => parsed.out = Some(flag_value(args, &mut i, arg)?),
            "--fail-under" => {
                let v = flag_value(args, &mut i, arg)?;
                parsed.fail_under = Some(parse_score(&v)?);
            }
            "--export-dir" => parsed.export_dir = Some(flag_value(args, &mut i, arg)?),
            "--history" => parsed.history = Some(flag_value(args, &mut i, arg)?),
            "--policy" => parsed.policy = Some(flag_value(args, &mut i, arg)?),
            "--extract" => parsed.extract.push(flag_value(args, &mut i, arg)?),
            "--search" => parsed.search.push(flag_value(args, &mut i, arg)?),
            "--persist-dir" => parsed.persist_dir = Some(flag_value(args, &mut i, arg)?),
            "--resume" => parsed.resume = true,
            "--apply-fixes" => parsed.apply_fixes = Some(flag_value(args, &mut i, arg)?),
            flag if flag.starts_with('-') => return Err(format!("unknown option: {flag}")),
            positional => {
                if url.is_some() {
                    return Err(format!(
                        "only one URL may be given, found a second: {positional}"
                    ));
                }
                url = Some(positional.to_string());
            }
        }
        i += 1;
    }
    parsed.url = url.ok_or("missing <url>")?;
    Ok(Parsed::Run(parsed))
}

/// The value after `flag`, advancing the cursor past it.
fn flag_value(args: &[String], i: &mut usize, flag: &str) -> Result<String, String> {
    *i += 1;
    args.get(*i)
        .cloned()
        .ok_or_else(|| format!("{flag} needs a value"))
}

/// `--max-render-pages`: a whole number of at least 1.
fn parse_max_render_pages(raw: &str) -> Result<usize, String> {
    match raw.trim().parse::<usize>() {
        Ok(n) if n >= 1 => Ok(n),
        _ => Err(format!(
            "--max-render-pages needs a whole number of at least 1, got {raw:?}"
        )),
    }
}

/// `--max-pages`: a number, clamped to 1..=500.
fn parse_max_pages(raw: &str) -> Result<usize, String> {
    let n: u64 = raw
        .parse()
        .map_err(|_| format!("--max-pages needs a whole number, got {raw:?}"))?;
    Ok(n.clamp(1, MAX_PAGES_LIMIT) as usize)
}

/// `--fail-under`: a score from 0 to 100.
fn parse_score(raw: &str) -> Result<u32, String> {
    let n: u32 = raw
        .parse()
        .map_err(|_| format!("--fail-under needs a score from 0 to 100, got {raw:?}"))?;
    if n > 100 {
        return Err(format!("--fail-under needs a score from 0 to 100, got {n}"));
    }
    Ok(n)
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

/// Entry point for `webfold seo-audit`. Returns the process exit code.
pub fn run_seo_audit(args: &[String]) -> i32 {
    run_audit(args.get(2..).unwrap_or(&[]), "webfold seo-audit")
}

/// Run one audit from already-split arguments. `prog` names the program in messages. The
/// destination policy is whatever the process has set: the shipped CLI keeps the default, which
/// refuses loopback.
pub fn run_audit(rest: &[String], prog: &str) -> i32 {
    let parsed = match parse_args(rest) {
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
    if let Err(e) = validate_url(&parsed.url) {
        eprintln!("{prog}: {e}");
        return 2;
    }
    if let Err(e) = hop_guard::check_url(&parsed.url) {
        eprintln!("{prog}: start URL refused: {e}");
        return 2;
    }

    let ropts = match build_report_options(&parsed) {
        Ok(o) => o,
        Err(e) => {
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
    let fetcher = webfold::fetch::native::NativeFetcher::new();
    let options = AuditOptions {
        live_network: parsed.live_network,
        render: parsed.render,
        api_probes: parsed.api_probes,
        threat_list: parsed.threat_list.clone(),
        llm_quality: parsed.llm_quality,
        script_post: parsed.script_post,
        max_render_pages: parsed.max_render_pages.unwrap_or(usize::MAX),
        ..AuditOptions::default()
    };
    eprintln!(
        "{prog}: auditing {} (up to {} pages)",
        parsed.url, parsed.max_pages
    );
    // The audit blocks on the runtime, and some collectors need a reactor in scope while they
    // set up their futures. So it runs on a blocking thread of this runtime, as the MCP tool does.
    let handle = runtime.handle().clone();
    let url = parsed.url.clone();
    let max_pages = parsed.max_pages;
    let outcome = runtime.block_on(async move {
        tokio::task::spawn_blocking(move || {
            crate::mcp::site_audit_report_with(&fetcher, &handle, &url, max_pages, &options, &ropts)
        })
        .await
    });
    let json = match outcome {
        Ok(Ok(json)) => json,
        Ok(Err(e)) => {
            eprintln!("{prog}: the audit could not run: {e}");
            return 2;
        }
        Err(e) => {
            eprintln!("{prog}: the audit thread failed: {e}");
            return 2;
        }
    };
    finish(&parsed, &json, prog)
}

/// The report options named by `--policy`, `--extract` and `--search`. Policy warnings go to
/// stderr here, and are also listed in the report.
fn build_report_options(args: &SeoAuditArgs) -> Result<crate::seo_report::ReportOptions, String> {
    use crate::seo_report::{extract, policy::Policy};
    let policy = match &args.policy {
        Some(path) => {
            let text = std::fs::read_to_string(path)
                .map_err(|e| format!("cannot read policy {path}: {e}"))?;
            let policy = Policy::from_json(&text).map_err(|e| format!("policy {path}: {e}"))?;
            for warning in &policy.warnings {
                eprintln!("policy: warning: {warning}");
            }
            policy
        }
        None => Policy::default(),
    };
    let extract = args
        .extract
        .iter()
        .map(|raw| extract::parse_extract(raw))
        .collect::<Result<Vec<_>, _>>()?;
    let search = args
        .search
        .iter()
        .map(|raw| extract::parse_search(raw))
        .collect::<Result<Vec<_>, _>>()?;
    if args.resume && args.persist_dir.is_none() {
        return Err("--resume needs --persist-dir".to_string());
    }
    Ok(crate::seo_report::ReportOptions {
        policy,
        extract,
        search,
        run_dir: args.persist_dir.clone().map(std::path::PathBuf::from),
        resume: args.resume,
        fixes_dir: args.apply_fixes.clone().map(std::path::PathBuf::from),
    })
}

/// Write the outputs for a finished audit and choose the exit code.
fn finish(args: &SeoAuditArgs, json: &str, prog: &str) -> i32 {
    let report: Value = match serde_json::from_str(json) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("{prog}: internal error, the report is not JSON: {e}");
            return 2;
        }
    };
    if start_page_unreachable(&report) {
        eprintln!("{prog}: the start page {} could not be fetched", args.url);
        return 2;
    }
    if let Some(dir) = &args.export_dir {
        if let Err(e) = crate::seo_report::export::write_all(std::path::Path::new(dir), json) {
            eprintln!("{prog}: {e}");
            return 2;
        }
    }
    if let Some(dir) = &args.history {
        let host = url::Url::parse(&args.url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .unwrap_or_default();
        let stored = crate::seo_report::history::store(
            std::path::Path::new(dir),
            &host,
            json,
            crate::seo_report::history::now_unix(),
        );
        match stored {
            Ok(path) => eprintln!("{prog}: stored {}", path.display()),
            Err(e) => {
                eprintln!("{prog}: {e}");
                return 2;
            }
        }
    }
    if let Some(path) = &args.out {
        if let Err(e) = std::fs::write(path, json) {
            eprintln!("{prog}: cannot write {path}: {e}");
            return 2;
        }
    }
    if args.json {
        println!("{json}");
    } else {
        println!("{}", format_text(&report));
    }
    let score = report
        .get("overall_score")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    match args.fail_under {
        Some(min) if score < u64::from(min) => {
            eprintln!("{prog}: score {score} is below --fail-under {min}");
            1
        }
        _ => 0,
    }
}

/// The start page is the first page the crawl fetched. Status 0 means the fetch failed.
fn start_page_unreachable(report: &Value) -> bool {
    report
        .get("pages")
        .and_then(Value::as_array)
        .and_then(|pages| pages.first())
        .and_then(|page| page.get("status"))
        .and_then(Value::as_u64)
        .is_none_or(|status| status == 0)
}

fn str_field<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

fn u64_field(v: &Value, key: &str) -> u64 {
    v.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// Rank for sorting: Fail first, then Warn, then Pass, then anything else.
fn severity_rank(severity: &str) -> u8 {
    match severity {
        "Fail" => 0,
        "Warn" => 1,
        "Pass" | "Info" => 2,
        _ => 3,
    }
}

fn severity_label(severity: &str) -> String {
    match severity {
        "Fail" => "FAIL".to_string(),
        "Warn" => "WARN".to_string(),
        "Pass" => "PASS".to_string(),
        other => other.to_uppercase(),
    }
}

/// The readable report: header, counts per category, then findings grouped by category and
/// sorted by severity. Each finding is one line: `SEVERITY CODE url — message`.
pub fn format_text(report: &Value) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "SEO audit: {}", str_field(report, "url"));
    let _ = writeln!(
        out,
        "Overall score: {}/100",
        u64_field(report, "overall_score")
    );
    let _ = writeln!(
        out,
        "Pages analysed: {}",
        u64_field(report, "pages_analyzed")
    );
    let _ = writeln!(
        out,
        "Penalised: {} fail, {} warn",
        u64_field(report, "total_fails"),
        u64_field(report, "total_warns")
    );

    if let Some(scores) = report.get("category_scores").and_then(Value::as_object) {
        let mut rows: Vec<(&str, u64)> = scores
            .iter()
            .filter_map(|(name, s)| s.as_u64().map(|s| (name.as_str(), s)))
            .collect();
        rows.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(b.0)));
        if !rows.is_empty() {
            out.push_str("\nCategory scores (lowest first):\n");
            for (name, score) in rows {
                let _ = writeln!(out, "  {name}: {score}/100");
            }
        }
    }

    let mut counts: BTreeMap<&str, (u64, u64)> = BTreeMap::new();
    if let Some(cats) = report.get("categories").and_then(Value::as_object) {
        for (name, c) in cats {
            counts.insert(
                name.as_str(),
                (u64_field(c, "fails"), u64_field(c, "warns")),
            );
        }
    }
    if !counts.is_empty() {
        out.push_str("\nCategories:\n");
        for (name, (fails, warns)) in &counts {
            let _ = writeln!(out, "  {name}: {fails} fail, {warns} warn");
        }
    }

    let findings: &[Value] = report
        .get("findings")
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice);
    let mut groups: BTreeMap<&str, Vec<&Value>> = BTreeMap::new();
    for f in findings {
        groups.entry(str_field(f, "category")).or_default().push(f);
    }
    if findings.is_empty() {
        out.push_str("\nNo findings.\n");
    }
    for (category, mut items) in groups {
        items.sort_by_key(|f| severity_rank(str_field(f, "severity")));
        let _ = writeln!(out, "\n[{category}] ({} findings)", items.len());
        for f in items {
            let url = f.get("url").and_then(Value::as_str).unwrap_or("(site)");
            let scored = f.get("penalized").and_then(Value::as_bool).unwrap_or(true);
            let note = if scored { "" } else { " [not scored]" };
            let also = also_text(f);
            let _ = writeln!(
                out,
                "{} {} {} — {}{}{}",
                severity_label(str_field(f, "severity")),
                str_field(f, "code"),
                url,
                str_field(f, "message"),
                also,
                note
            );
        }
    }
    out.trim_end().to_string()
}

/// " (also: CODE, CODE)" for a finding that folded other codes into it, otherwise empty.
fn also_text(f: &Value) -> String {
    let codes: Vec<&str> = f
        .get("also")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if codes.is_empty() {
        String::new()
    } else {
        format!(" (also: {})", codes.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::pin::Pin;
    use webfold::fetch::{FetchBackend, FetchOptions, FetchResponse};

    fn s(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    fn run_args(args: &[&str]) -> SeoAuditArgs {
        match parse_args(&s(args)) {
            Ok(Parsed::Run(a)) => a,
            other => panic!("expected a run, got {other:?}"),
        }
    }

    #[test]
    fn threat_list_and_llm_quality_flags_are_parsed_and_off_by_default() {
        let a = run_args(&["http://a/"]);
        assert_eq!(a.threat_list, None);
        assert!(!a.llm_quality);
        let b = run_args(&["http://a/", "--threat-list", "hosts.txt", "--llm-quality"]);
        assert_eq!(b.threat_list.as_deref(), Some("hosts.txt"));
        assert!(b.llm_quality);
        assert!(parse_args(&s(&["http://a/", "--threat-list"])).is_err());
    }

    #[test]
    fn max_render_pages_defaults_to_every_page_and_parses_a_count() {
        assert_eq!(run_args(&["http://a/"]).max_render_pages, None);
        assert_eq!(
            run_args(&["http://a/", "--max-render-pages", "25"]).max_render_pages,
            Some(25)
        );
        assert!(parse_args(&s(&["http://a/", "--max-render-pages", "0"])).is_err());
        assert!(parse_args(&s(&["http://a/", "--max-render-pages", "x"])).is_err());
    }

    #[test]
    fn allow_script_post_is_parsed_and_off_by_default() {
        assert!(!run_args(&["http://a/"]).script_post);
        assert!(run_args(&["http://a/", "--allow-script-post"]).script_post);
    }

    #[test]
    fn defaults_apply_when_only_a_url_is_given() {
        let a = run_args(&["https://example.com/"]);
        assert_eq!(a.url, "https://example.com/");
        assert_eq!(a.max_pages, 50);
        assert!(!a.json);
        assert!(a.render);
        assert!(a.api_probes);
        assert!(a.live_network);
        assert_eq!(a.out, None);
        assert_eq!(a.fail_under, None);
    }

    #[test]
    fn max_pages_is_clamped_to_1_through_500() {
        assert_eq!(run_args(&["http://a/", "--max-pages", "0"]).max_pages, 1);
        assert_eq!(run_args(&["http://a/", "--max-pages", "7"]).max_pages, 7);
        assert_eq!(
            run_args(&["http://a/", "--max-pages", "500"]).max_pages,
            500
        );
        assert_eq!(
            run_args(&["http://a/", "--max-pages", "9000"]).max_pages,
            500
        );
        assert!(parse_args(&s(&["http://a/", "--max-pages", "lots"])).is_err());
        assert!(parse_args(&s(&["http://a/", "--max-pages"])).is_err());
    }

    #[test]
    fn each_flag_sets_its_option() {
        let a = run_args(&[
            "http://a/",
            "--json",
            "--no-render",
            "--no-api-probes",
            "--offline-extras",
            "--out",
            "/tmp/x.json",
            "--fail-under",
            "80",
        ]);
        assert!(a.json);
        assert!(!a.render);
        assert!(!a.api_probes);
        assert!(!a.live_network);
        assert_eq!(a.out.as_deref(), Some("/tmp/x.json"));
        assert_eq!(a.fail_under, Some(80));
    }

    #[test]
    fn fail_under_must_be_a_score() {
        assert!(parse_args(&s(&["http://a/", "--fail-under", "101"])).is_err());
        assert!(parse_args(&s(&["http://a/", "--fail-under", "x"])).is_err());
        assert_eq!(
            run_args(&["http://a/", "--fail-under", "0"]).fail_under,
            Some(0)
        );
    }

    #[test]
    fn allow_loopback_is_no_longer_a_flag() {
        // The destination policy is set only by in-process code, never by a flag.
        let err = parse_args(&s(&["http://127.0.0.1:1/", "--allow-loopback"])).unwrap_err();
        assert!(err.contains("unknown option: --allow-loopback"), "{err}");
    }

    #[test]
    fn help_unknown_flags_and_positionals_are_handled() {
        assert_eq!(parse_args(&s(&["--help"])), Ok(Parsed::Help));
        assert!(parse_args(&s(&["http://a/", "--bogus"])).is_err());
        assert!(parse_args(&s(&["http://a/", "http://b/"])).is_err());
        assert!(parse_args(&s(&["--json"])).is_err());
    }

    #[test]
    fn url_validation_accepts_only_absolute_http_urls() {
        assert!(validate_url("http://127.0.0.1:18765/").is_ok());
        assert!(validate_url("https://example.com/a").is_ok());
        assert!(validate_url("ftp://example.com/").is_err());
        assert!(validate_url("example.com").is_err());
        assert!(validate_url("not a url").is_err());
    }

    fn hand_built_report() -> Value {
        serde_json::json!({
            "url": "https://example.com/",
            "overall_score": 71,
            "pages_analyzed": 3,
            "total_fails": 2,
            "total_warns": 1,
            "categories": {
                "meta": {"fails": 1, "warns": 1},
                "links": {"fails": 1, "warns": 0}
            },
            "findings": [
                {"category": "meta", "code": "META_WARN", "severity": "Warn",
                 "message": "Description is long", "url": "https://example.com/b",
                 "penalized": true},
                {"category": "meta", "code": "TITLE_MISSING", "severity": "Fail",
                 "message": "Title is missing", "url": "https://example.com/a",
                 "penalized": true},
                {"category": "links", "code": "LINK_BROKEN", "severity": "Fail",
                 "message": "Link returns 404", "url": null, "penalized": true},
                {"category": "meta", "code": "OK_THING", "severity": "Pass",
                 "message": "Fine", "url": "https://example.com/c", "penalized": true}
            ]
        })
    }

    #[test]
    fn text_report_lists_category_scores_lowest_first() {
        let mut report = hand_built_report();
        report["category_scores"] = serde_json::json!({
            "content": 90, "core": 70, "links": 70, "legal": 100
        });
        let text = format_text(&report);
        let lines: Vec<&str> = text.lines().collect();
        let at = |line: &str| {
            lines
                .iter()
                .position(|l| *l == line)
                .unwrap_or_else(|| panic!("missing line {line:?} in {text}"))
        };
        assert!(at("  core: 70/100") < at("  links: 70/100"));
        assert!(at("  links: 70/100") < at("  content: 90/100"));
        assert!(at("  content: 90/100") < at("  legal: 100/100"));
        assert!(at("Category scores (lowest first):") > at("Overall score: 71/100"));
    }

    #[test]
    fn text_report_groups_by_category_and_sorts_fail_first() {
        let text = format_text(&hand_built_report());
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines.contains(&"Overall score: 71/100"));
        assert!(lines.contains(&"Pages analysed: 3"));
        assert!(lines.contains(&"  meta: 1 fail, 1 warn"));
        assert!(lines.contains(&"  links: 1 fail, 0 warn"));

        let meta_at = lines
            .iter()
            .position(|l| *l == "[meta] (3 findings)")
            .unwrap();
        let links_at = lines
            .iter()
            .position(|l| *l == "[links] (1 findings)")
            .unwrap();
        assert!(links_at < meta_at, "categories are alphabetical");

        let fail_at = lines
            .iter()
            .position(|l| *l == "FAIL TITLE_MISSING https://example.com/a — Title is missing")
            .unwrap();
        let warn_at = lines
            .iter()
            .position(|l| *l == "WARN META_WARN https://example.com/b — Description is long")
            .unwrap();
        let pass_at = lines
            .iter()
            .position(|l| *l == "PASS OK_THING https://example.com/c — Fine")
            .unwrap();
        assert!(meta_at < fail_at && fail_at < warn_at && warn_at < pass_at);
        assert!(
            lines
                .iter()
                .position(|l| l.starts_with("FAIL LINK_BROKEN"))
                .unwrap()
                > links_at
        );
        assert!(lines.contains(&"FAIL LINK_BROKEN (site) — Link returns 404"));
    }

    #[test]
    fn text_report_marks_unscored_findings_and_handles_none() {
        let report = serde_json::json!({
            "url": "u", "overall_score": 100, "pages_analyzed": 1,
            "categories": {}, "findings": [
                {"category": "c", "code": "X", "severity": "Warn", "message": "m",
                 "url": null, "penalized": false}
            ]
        });
        assert!(format_text(&report).contains("WARN X (site) — m [not scored]"));
        let empty = serde_json::json!({"url": "u", "overall_score": 100, "findings": []});
        assert!(format_text(&empty).contains("No findings."));
    }

    #[test]
    fn text_report_names_the_folded_codes() {
        let report = serde_json::json!({
            "url": "u", "overall_score": 100, "pages_analyzed": 1,
            "categories": {}, "findings": [
                {"category": "a11y", "code": "A11Y_BUTTON_NAME", "severity": "Fail", "message": "m",
                 "url": "https://x/", "penalized": true, "also": ["A11Y_SQ_BUTTON_NAME", "A11Y_AXE_NAMES"]}
            ]
        });
        assert!(format_text(&report).contains(
            "FAIL A11Y_BUTTON_NAME https://x/ — m (also: A11Y_SQ_BUTTON_NAME, A11Y_AXE_NAMES)"
        ));
    }

    #[test]
    fn unreachable_start_page_is_detected() {
        let down = serde_json::json!({"pages": [{"url": "http://a/", "status": 0}]});
        let up = serde_json::json!({"pages": [{"url": "http://a/", "status": 200}]});
        let none = serde_json::json!({"pages": []});
        assert!(start_page_unreachable(&down));
        assert!(start_page_unreachable(&none));
        assert!(!start_page_unreachable(&up));
    }

    /// Serves one page and 404s everything else. No socket is opened.
    struct OnePage;

    impl FetchBackend for OnePage {
        fn fetch<'a>(
            &'a self,
            url: &'a str,
            _options: &'a FetchOptions,
        ) -> Pin<Box<dyn Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
            Box::pin(async move {
                let (status, body) = if url == "https://site.test/" {
                    (
                        200,
                        r#"<html lang="en"><head><title>Home</title></head><body><h1>Home</h1><a href="/about">about</a></body></html>"#,
                    )
                } else {
                    (404, "")
                };
                Ok(FetchResponse {
                    status,
                    headers: Vec::new(),
                    body: body.as_bytes().to_vec(),
                })
            })
        }
    }

    #[test]
    fn json_report_has_the_benchmark_fields() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let options = AuditOptions::offline();
        let json =
            crate::mcp::site_audit_report(&OnePage, rt.handle(), "https://site.test/", 5, &options)
                .expect("audit runs against the in-memory site");
        let report: Value = serde_json::from_str(&json).expect("stdout is one JSON object");
        assert!(report
            .get("overall_score")
            .and_then(Value::as_u64)
            .is_some());
        assert!(report.get("findings").and_then(Value::as_array).is_some());
        assert!(report.get("audit_ms").and_then(Value::as_u64).is_some());
        assert!(report.get("rules").and_then(Value::as_u64).unwrap_or(0) > 0);
        assert_eq!(
            report.get("webfold_version").and_then(Value::as_str),
            Some(env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(
            report.pointer("/options/render").and_then(Value::as_bool),
            Some(options.render)
        );
        assert!(!start_page_unreachable(&report));
    }
}
