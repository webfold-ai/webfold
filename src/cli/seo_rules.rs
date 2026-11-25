//! `webfold seo-rules`: print every finding code webfold can emit, with its category, default
//! severity, whether it is scored, a description, and the incumbent rules it covers.
//!
//! Exit codes: 0 printed, 2 bad arguments.

use webfold::seo_report::catalogue;
use webfold::seo_score::CATEGORY_IDS;

const USAGE: &str = "\
{prog} — list the SEO finding codes webfold can emit

USAGE:
    {prog} [--format text|json|md] [--category C] [--code CODE]

OPTIONS:
    --format F      text (default), json, or md (the docs/seo/RULES.md table)
    --category C    only codes in category C (a canonical category id)
    --code CODE     only the named code
    -h, --help      this help

EXIT CODES:
    0  printed
    2  bad arguments
";

/// Entry point for `webfold seo-rules`. Returns the process exit code.
pub fn run_seo_rules(args: &[String]) -> i32 {
    run(args.get(2..).unwrap_or(&[]), "webfold seo-rules")
}

fn run(rest: &[String], prog: &str) -> i32 {
    let mut format = "text".to_string();
    let mut category: Option<String> = None;
    let mut code: Option<String> = None;
    let mut i = 0;
    while i < rest.len() {
        let arg = rest[i].as_str();
        let value = |i: &mut usize| -> Result<String, String> {
            *i += 1;
            rest.get(*i)
                .cloned()
                .ok_or_else(|| format!("{arg} needs a value"))
        };
        let outcome = match arg {
            "-h" | "--help" => {
                print!("{}", USAGE.replace("{prog}", prog));
                return 0;
            }
            "--format" => value(&mut i).map(|v| format = v),
            "--category" => value(&mut i).map(|v| category = Some(v)),
            "--code" => value(&mut i).map(|v| code = Some(v)),
            other => Err(format!("unknown argument: {other}")),
        };
        if let Err(e) = outcome {
            eprintln!("{prog}: {e}\n\n{}", USAGE.replace("{prog}", prog));
            return 2;
        }
        i += 1;
    }
    if !matches!(format.as_str(), "text" | "json" | "md") {
        eprintln!("{prog}: --format must be text, json or md, got {format:?}");
        return 2;
    }
    if let Some(c) = &category {
        if !CATEGORY_IDS.contains(&c.as_str()) {
            eprintln!(
                "{prog}: unknown category {c:?}; the categories are {}",
                CATEGORY_IDS.join(", ")
            );
            return 2;
        }
    }
    let entries = catalogue::filter(catalogue::entries(), category.as_deref(), code.as_deref());
    if let Some(c) = &code {
        if entries.is_empty() {
            eprintln!("{prog}: no catalogue entry for code {c:?}");
            return 2;
        }
    }
    match format.as_str() {
        "json" => match serde_json::to_string_pretty(&catalogue::to_json(&entries)) {
            Ok(text) => println!("{text}"),
            Err(e) => {
                eprintln!("{prog}: cannot render JSON: {e}");
                return 2;
            }
        },
        "md" => print!("{}", catalogue::to_markdown(&entries)),
        _ => print!("{}", catalogue::to_text(&entries)),
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn bad_arguments_exit_2() {
        assert_eq!(run(&s(&["--format", "xml"]), "p"), 2);
        assert_eq!(run(&s(&["--format"]), "p"), 2);
        assert_eq!(run(&s(&["--category", "nonsense"]), "p"), 2);
        assert_eq!(run(&s(&["--code", "NOT_A_CODE"]), "p"), 2);
        assert_eq!(run(&s(&["--bogus"]), "p"), 2);
    }

    #[test]
    fn valid_arguments_exit_0() {
        assert_eq!(
            run(&s(&["--format", "md", "--code", "LINK_BROKEN"]), "p"),
            0
        );
        assert_eq!(
            run(&s(&["--format", "json", "--category", "links"]), "p"),
            0
        );
    }
}
