//! `webfold seo-diff`: compare two audit reports (JSON files, or the last two stored by
//! `seo-audit --history DIR` for one host).
//!
//! Exit codes: 0 compared, 1 a new Fail finding appeared and `--fail-on-new` was given, 2 bad
//! arguments or unreadable reports.

use std::path::Path;

use serde_json::Value;
use webfold::seo_report::{diff, history};

const USAGE: &str = "\
{prog} — compare two SEO audit reports

USAGE:
    {prog} <old.json> <new.json> [--format text|json|md] [--fail-on-new]
    {prog} --history DIR --host HOST [--format text|json|md] [--fail-on-new]

OPTIONS:
    --format F       text (default), json, or md
    --history DIR    use the two newest reports stored for --host in DIR
    --host HOST      the host whose history to compare
    --fail-on-new   exit 1 when a new penalised Fail finding appears
    -h, --help       this help

EXIT CODES:
    0  compared
    1  a new Fail finding appeared (with --fail-on-new)
    2  bad arguments or unreadable reports
";

/// Entry point for `webfold seo-diff`. Returns the process exit code.
pub fn run_seo_diff(args: &[String]) -> i32 {
    run(args.get(2..).unwrap_or(&[]), "webfold seo-diff")
}

fn run(rest: &[String], prog: &str) -> i32 {
    let usage = || USAGE.replace("{prog}", prog);
    let mut format = "text".to_string();
    let mut fail_on_new = false;
    let mut history_dir: Option<String> = None;
    let mut host: Option<String> = None;
    let mut files: Vec<String> = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let arg = rest[i].as_str();
        let mut value = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            rest.get(*i)
                .cloned()
                .ok_or_else(|| format!("{arg} needs a value"))
        };
        let outcome = match arg {
            "-h" | "--help" => {
                print!("{}", usage());
                return 0;
            }
            "--format" => value(&mut i).map(|v| format = v),
            "--history" => value(&mut i).map(|v| history_dir = Some(v)),
            "--host" => value(&mut i).map(|v| host = Some(v)),
            "--fail-on-new" => {
                fail_on_new = true;
                Ok(())
            }
            flag if flag.starts_with('-') => Err(format!("unknown option: {flag}")),
            file => {
                files.push(file.to_string());
                Ok(())
            }
        };
        if let Err(e) = outcome {
            eprintln!("{prog}: {e}\n\n{}", usage());
            return 2;
        }
        i += 1;
    }
    if !matches!(format.as_str(), "text" | "json" | "md") {
        eprintln!("{prog}: --format must be text, json or md, got {format:?}");
        return 2;
    }
    let (old_path, new_path) = match (&history_dir, &host, files.as_slice()) {
        (Some(dir), Some(host), []) => match history::last_two(Path::new(dir), host) {
            Ok(pair) => pair,
            Err(e) => {
                eprintln!("{prog}: {e}");
                return 2;
            }
        },
        (None, None, [old, new]) => (old.into(), new.into()),
        _ => {
            eprintln!(
                "{prog}: give two report files, or --history DIR with --host HOST\n\n{}",
                usage()
            );
            return 2;
        }
    };
    let (old, new) = match (load(&old_path), load(&new_path)) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => {
            eprintln!("{prog}: {e}");
            return 2;
        }
    };
    let d = diff::diff(&old, &new);
    match format.as_str() {
        "json" => println!("{}", diff::to_json(&d)),
        "md" => print!("{}", diff::to_md(&d)),
        _ => println!("{}", diff::to_text(&d)),
    }
    if fail_on_new && d.new_fails() > 0 {
        eprintln!("{prog}: {} new Fail finding(s)", d.new_fails());
        return 1;
    }
    0
}

fn load(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{} is not a report: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn needs_two_files_or_history() {
        assert_eq!(run(&s(&["only-one.json"]), "p"), 2);
        assert_eq!(run(&s(&["--host", "x"]), "p"), 2);
        assert_eq!(run(&s(&["a.json", "b.json", "--format", "xml"]), "p"), 2);
        assert_eq!(run(&s(&["a.json", "b.json", "--bogus"]), "p"), 2);
        assert_eq!(run(&s(&["/no/such/old.json", "/no/such/new.json"]), "p"), 2);
    }
}
