//! axe_dump: the axe-core port's own verdict for every rule it implements, for one URL, as JSON.
//!
//! The Lighthouse route (`webfold lighthouse`) prints an LHR, and an LHR carries only the
//! accessibility audits the Lighthouse accessibility category reads — 66 of axe-core's 105 rules.
//! The axe-core bench (`webfold-bench/axe-bench`) needs the other 39 as well, so it needs the
//! accessibility artifact itself: every rule's outcome, with the nodes each rule reported.
//!
//! This example is that door. It runs the same pipeline the Lighthouse route runs — fetch,
//! render, layout, then `lighthouse::axe::run` over the page — and prints the artifact as JSON.
//! Nothing here decides anything: the verdicts are the port's own.
//!
//! Usage:
//!   cargo run --example axe_dump -- <url> [--output FILE] [--desktop]
//!
//!   --output FILE   write the JSON to FILE instead of stdout
//!   --desktop       use the desktop layout (1350x940) instead of the Lighthouse mobile one
//!
//! The JSON:
//!   {"url": ..., "version": "webfold-axe/1", "viewport": {"width": .., "height": ..},
//!    "violations": [{"id", "impact", "tags", "nodes": [{"selector", "snippet", "explanation",
//!                                                      "related": [...]}]}],
//!    "incomplete": [...], "passes": ["rule-id", ...], "not_applicable": ["rule-id", ...]}
//!
//! `incomplete` is the honesty path: a rule that needs a fact webfold cannot compute says so
//! there, with the reason in each node's explanation, instead of passing.

use std::io::Write;

use serde_json::{json, Value};
use webfold::fetch::hop_guard::{set_destination_policy, DestinationPolicy};
use webfold_seo::lighthouse::site::Crawl;
use webfold_seo::seo_probe::AuditOptions;

fn usage() -> &'static str {
    "usage: axe_dump <url> [--output FILE] [--desktop]"
}

fn main() {
    // Benchmark-only runner: the fixture server of the bench is on loopback. The shipped
    // `webfold` binary keeps refusing loopback; this example opts in, as `webfold-seo-bench`
    // does for the other benchmarks.
    set_destination_policy(DestinationPolicy { loopback: true });

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut url: Option<String> = None;
    let mut output: Option<String> = None;
    let mut desktop = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--output" => {
                i += 1;
                output = args.get(i).cloned();
            }
            "--desktop" => desktop = true,
            "--help" | "-h" => {
                println!("{}", usage());
                return;
            }
            other => {
                if url.is_none() && !other.starts_with("--") {
                    url = Some(other.to_string());
                } else {
                    eprintln!("axe_dump: unexpected argument {other}\n{}", usage());
                    std::process::exit(2);
                }
            }
        }
        i += 1;
    }
    let Some(url) = url else {
        eprintln!("axe_dump: no URL\n{}", usage());
        std::process::exit(2);
    };

    let runtime = match tokio::runtime::Runtime::new() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("axe_dump: tokio runtime init failed: {e}");
            std::process::exit(1);
        }
    };
    let fetcher = webfold::fetch::native::NativeFetcher::new();
    let options = AuditOptions {
        // The Lighthouse viewports and the desktop axe run, the way the Lighthouse route asks
        // for them: the mobile run is at 412x823, the desktop one at 1350x940.
        lighthouse: true,
        ..AuditOptions::default()
    };
    let crawl = match Crawl::collect(&fetcher, runtime.handle(), &url, 1, &options, false) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("axe_dump: {e}");
            std::process::exit(1);
        }
    };
    let Some(layout) = crawl.inputs.probes.layout.first() else {
        eprintln!("axe_dump: the page was not laid out, so the axe rules did not run");
        std::process::exit(1);
    };
    let acc = if desktop {
        &layout.axe_desktop
    } else {
        &layout.axe
    };
    let viewport = if desktop { (1350, 940) } else { (412, 823) };

    let out = json!({
        "url": url,
        "version": acc.version,
        "viewport": {"width": viewport.0, "height": viewport.1},
        "violations": acc.violations.iter().map(rule_json).collect::<Vec<Value>>(),
        "incomplete": acc.incomplete.iter().map(rule_json).collect::<Vec<Value>>(),
        "passes": &acc.passes,
        "not_applicable": &acc.not_applicable,
        "technique_catalogue": webfold_seo::lighthouse::axe::techniques::IDS,
        "technique_observations": acc.technique_observations.iter().map(|x| json!({"id": x.id, "criterion": x.criterion, "state": "needs_review"})).collect::<Vec<_>>(),
        "technique_state": if acc.version.is_empty() {"not_measured"} else {"observed"},
    });
    let text = serde_json::to_string(&out).unwrap_or_else(|e| {
        eprintln!("axe_dump: the result did not serialize: {e}");
        std::process::exit(1);
    });
    match output {
        Some(path) => {
            if let Err(e) = std::fs::write(&path, format!("{text}\n")) {
                eprintln!("axe_dump: {path} not written: {e}");
                std::process::exit(1);
            }
        }
        None => {
            let mut stdout = std::io::stdout().lock();
            if stdout.write_all(text.as_bytes()).is_err() || stdout.write_all(b"\n").is_err() {
                std::process::exit(1);
            }
        }
    }
}

/// One rule result: its id, axe's impact and tags, and the nodes it reported.
fn rule_json(rule: &webfold_seo::lighthouse::artifacts::AxeRuleResult) -> Value {
    json!({
        "id": rule.id,
        "impact": rule.impact,
        "tags": rule.tags,
        "nodes": rule.nodes.iter().map(|node| json!({
            "selector": node.selector,
            "snippet": node.snippet,
            "explanation": node.explanation,
            "related": node.related,
        })).collect::<Vec<Value>>(),
    })
}
