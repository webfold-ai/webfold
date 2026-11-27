//! `webfold paper <doi|arxiv-id|url>`: one paper, resolved directly from a DOI or an arXiv id,
//! with its references, the works that cite it, and similar work as separate flags. JSON on stdout;
//! errors on stderr with exit status 1, usage with 2. Resolution is `src/paper/`.

use std::sync::Arc;

use webfold::fetch::native::NativeFetcher;
use webfold::paper::id::PaperId;
use webfold::paper::{PaperClient, PaperConfig, Request, DEFAULT_MAX};

use crate::{arg_usize, arg_val};

const USAGE: &str = "usage:
  webfold paper <id> [--references] [--cited-by] [--citations] [--similar] [--max N] [--timeout-ms MS]

<id> is a DOI (10.1073/pnas.2624491123, doi:..., https://doi.org/...), an arXiv id (2607.15832,
2607.15832v1, arXiv:2607.15832, hep-th/9901001), or an arxiv.org / doi.org / publisher URL that carries one.

  --references   the works this paper cites
  --cited-by     the works that cite this paper
  --citations    --references and --cited-by together
  --similar      work OpenAlex computes as related (separate from the citations)
  --max N        most items per list (default 500); a longer list is flagged truncated with its true total

Papers and lists come from OpenAlex; set OPENALEX_API_KEY for a larger request budget. When OpenAlex has no
record the paper's metadata comes from arXiv or Crossref, and `notes` says which lists were not returned.";

const VALUE_FLAGS: &[&str] = &["--max", "--timeout-ms"];
const BOOL_FLAGS: &[&str] = &["--references", "--cited-by", "--citations", "--similar"];

fn die_usage() -> ! {
    eprintln!("{USAGE}");
    std::process::exit(2)
}

fn die<E: std::fmt::Display>(e: E) -> ! {
    eprintln!("paper: {e}");
    std::process::exit(1)
}

/// The words after `webfold paper`. An unknown flag is a usage error.
fn positionals(args: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut skip_value = false;
    for a in args.iter().skip(2) {
        if skip_value {
            skip_value = false;
        } else if VALUE_FLAGS.contains(&a.as_str()) {
            skip_value = true;
        } else if BOOL_FLAGS.contains(&a.as_str()) {
            // flag without a value
        } else if a.starts_with("--") {
            eprintln!("paper: unknown flag {a}");
            die_usage();
        } else {
            out.push(a.clone());
        }
    }
    out
}

pub(crate) fn paper_cmd(args: &[String]) {
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("{USAGE}");
        return;
    }
    let words = positionals(args);
    let [raw] = words.as_slice() else {
        die_usage();
    };
    let id = PaperId::parse(raw).unwrap_or_else(|e| die(e));
    let has = |f: &str| args.iter().any(|a| a == f);
    let mut req = Request::new(id);
    req.references = has("--references") || has("--citations");
    req.cited_by = has("--cited-by") || has("--citations");
    req.similar = has("--similar");
    req.max = arg_usize(args, "--max").unwrap_or(DEFAULT_MAX);
    if req.max == 0 {
        die("--max must be at least 1");
    }
    if arg_val(args, "--max").is_some_and(|v| v.parse::<usize>().is_err()) {
        die("--max takes a whole number");
    }
    let mut cfg = PaperConfig {
        api_key: std::env::var("OPENALEX_API_KEY")
            .ok()
            .filter(|k| !k.is_empty()),
        ..PaperConfig::default()
    };
    if let Some(ms) = arg_usize(args, "--timeout-ms") {
        cfg.timeout_ms = u64::try_from(ms).unwrap_or(u64::MAX);
    }
    let client = PaperClient::new(Arc::new(NativeFetcher::new()), cfg);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap_or_else(|e| die(format!("cannot start runtime: {e}")));
    match rt.block_on(client.resolve(&req)) {
        Ok(r) => match serde_json::to_string(&r) {
            Ok(s) => println!("{s}"),
            Err(e) => die(e),
        },
        Err(e) => die(e),
    }
}
