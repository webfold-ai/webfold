//! `webfold view <url> [--kind K]` — acquire a page, convert it, and print the structured result.
//!
//! Without `--kind` the converted Markdown is printed; with it, one `label<TAB>text` line per matching
//! region in reading order. `K` is a region label: title, paragraph, list, table, figure, caption,
//! header_footer, formula, form, unknown.

use super::acquire::acquire;
use super::convert::convert;
use super::structured_surface::{query, RegionKind, Selector};

const USAGE: &str = "usage: webfold view <url> [--kind title|paragraph|list|table|figure|caption|header_footer|formula|form|unknown]";

fn parse_kind(s: &str) -> Option<RegionKind> {
    Some(match s {
        "title" => RegionKind::Title,
        "paragraph" => RegionKind::Paragraph,
        "list" => RegionKind::List,
        "table" => RegionKind::Table,
        "figure" => RegionKind::Figure,
        "caption" => RegionKind::Caption,
        "header_footer" => RegionKind::HeaderFooter,
        "formula" => RegionKind::Formula,
        "form" => RegionKind::Form,
        "unknown" => RegionKind::Unknown,
        _ => return None,
    })
}

/// Run the subcommand; `args` is everything after the `view` word. Returns the process exit code.
pub async fn run(args: &[String]) -> i32 {
    let Some(url) = args.first().filter(|a| !a.starts_with("--")) else {
        eprintln!("{USAGE}");
        return 2;
    };
    let kind = match args.iter().position(|a| a == "--kind") {
        None => None,
        Some(i) => match args.get(i + 1).map(String::as_str).and_then(parse_kind) {
            Some(k) => Some(k),
            None => {
                eprintln!("{USAGE}");
                return 2;
            }
        },
    };
    let acquired = match acquire(url).await {
        Ok(a) => a,
        Err(e) => {
            eprintln!("view: {e}");
            return 1;
        }
    };
    let converted = match convert("html", &acquired.body) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("view: convert failed: {e:?}");
            return 1;
        }
    };
    match kind {
        None => print!("{}", converted.markdown),
        Some(k) => {
            for node in query(&converted.graph, &Selector::kind(k)) {
                println!("{}\t{}", node.kind().label(), node.text());
            }
        }
    }
    0
}
