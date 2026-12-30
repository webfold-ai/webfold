//! webfold-seo: the SEO command line, the half of `webfold` that is a consumer of the engine.
//!
//! Same subcommands the webfold binary used to dispatch: `seo-audit`, `seo-diff`, `seo-gsc`,
//! `seo-logs`, `seo-rules`, `seo-urls`, `lighthouse`.

#[path = "../knowledge.rs"]
mod knowledge;
use webfold_seo::cli;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let code = match args.get(1).map(String::as_str) {
        Some("knowledge-audit") if args.len() == 2 => knowledge::run(),
        Some("knowledge-audit") if args.len() == 3 && args[2] == "--help" => {
            println!("webfold-seo knowledge-audit < receipts.json (see KNOWLEDGE.md)");
            0
        }
        Some("seo-audit") => cli::seo_audit::run_seo_audit(&args),
        Some("seo-diff") => cli::seo_diff::run_seo_diff(&args),
        Some("seo-field") => cli::seo_field::run(&args),
        Some("seo-gsc") => cli::seo_gsc::run(&args),
        Some("seo-logs") => cli::seo_logs::run(&args),
        Some("seo-rules") => cli::seo_rules::run_seo_rules(&args),
        Some("seo-urls") => cli::seo_urls::run(&args),
        Some("lighthouse") => cli::lighthouse::run_lighthouse(&args),
        Some("-h") | Some("--help") | None => {
            println!(
                "webfold-seo <command> [options]\n\n\
                 commands: knowledge-audit, seo-audit, seo-diff, seo-field, seo-gsc, seo-logs, seo-rules, seo-urls, lighthouse\n\
                 run `webfold-seo <command> --help` for a command's options"
            );
            0
        }
        Some(other) => {
            eprintln!("webfold-seo: unknown command `{other}` (try --help)");
            2
        }
    };
    std::process::exit(code);
}
