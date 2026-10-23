use crate::{arg_present, arg_usize, arg_val};
use std::time::Instant;

use crate::cli_search::{engine_report, engines_from_args, run_consensus};

/// `webfold ask <query>`: search several engines, read the top pages, rank passages, answer with
/// citations. Without `--llm` the answer is the best sentence quoted verbatim from a source.
pub(crate) fn ask_cmd(args: &[String]) {
    let query = args.get(2).filter(|a| !a.starts_with("--")).unwrap_or_else(|| {
        eprintln!("usage: webfold ask <query> [--profile web|tech|academic|all | --engines a,b] [--pages n] [--passages n] [--llm [--model m]]");
        std::process::exit(2)
    });
    let t0 = Instant::now();
    let engines = engines_from_args(args);
    let pages = arg_usize(args, "--pages").unwrap_or(5).clamp(1, 20);
    let want = arg_usize(args, "--passages").unwrap_or(6).clamp(1, 20);
    let (attempts, hits) = run_consensus(query, &engines, pages.max(10));
    let t_search = t0.elapsed();
    let top: Vec<_> = hits.iter().take(pages).collect();
    // Pages are read through the policy router: webfold's own async fetcher (SSRF guard, robots,
    // stealth headers), per-host queues and a bounded pool, not one curl process per page.
    let router = crate::cli_route::build_router(args, 16).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(2)
    });
    let urls: Vec<String> = top.iter().map(|h| h.url.clone()).collect();
    let (set, _) = webfold::search::route::build_urlset(&urls);
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
    let records = rt.block_on(router.run(&set));
    let sources: Vec<webfold::search::answer::Source> = top
        .iter()
        .filter_map(|h| {
            let canonical = webfold::search::urlset::canonicalize(&h.url)?;
            let rec = records
                .iter()
                .find(|r| r.entry.canonical == canonical && r.outcome.is_usable())?;
            Some(webfold::search::answer::Source {
                url: h.url.clone(),
                title: h.title.clone(),
                markdown: rec.text.clone()?,
                agree: h.agree,
            })
        })
        .collect();
    let t_read = t0.elapsed();
    let passages = webfold::search::answer::rank(query, &sources, want, 90);
    let quick = webfold::search::answer::quick_answer(query, &passages);
    let mut out = serde_json::json!({
        "query": query,
        "engines": engine_report(query, &attempts),
        "sources": sources.iter().enumerate().map(|(i, s)| serde_json::json!({ "n": i, "url": s.url, "title": s.title, "agree": s.agree, "bytes_markdown": s.markdown.len() })).collect::<Vec<_>>(),
        "passages": passages.iter().enumerate().map(|(i, p)| serde_json::json!({ "n": i + 1, "source": p.source, "url": sources[p.source].url, "section": p.heading_path, "byte_range": p.byte_range, "score": p.score, "text": p.text })).collect::<Vec<_>>(),
        "quick_answer": quick.as_ref().map(|(text, from)| serde_json::json!({ "text": text, "source": sources[*from].url })),
        "fetch": records.iter().map(|r| serde_json::json!({ "url": r.entry.original, "outcome": r.outcome, "route": r.route, "trail": r.trail, "ms": r.ms })).collect::<Vec<_>>(),
        "ms": { "search": t_search.as_millis() as u64, "read": (t_read - t_search).as_millis() as u64 },
    });
    if arg_present(args, "--llm") && !passages.is_empty() {
        let mut opts = webfold::llm::ChatOptions {
            max_tokens: 700,
            ..Default::default()
        };
        if let Some(m) = arg_val(args, "--model") {
            opts.model = m;
        }
        let prompt = webfold::search::answer::citation_prompt(query, &passages, &sources);
        match webfold::llm::chat_completion(&prompt, &opts) {
            Ok(answer) => {
                let checks = webfold::search::answer::check_citations(&answer, &passages);
                out["llm_answer"] = serde_json::json!(answer);
                out["citation_checks"] = serde_json::json!(checks);
            }
            Err(e) => out["llm_error"] = serde_json::json!(e),
        }
    }
    println!("{out}");
}
