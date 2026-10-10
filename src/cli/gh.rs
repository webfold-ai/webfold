//! CLI surface for the developer-scoring face: `webfold gh …`.
//!
//! The scoring formula is a pure function, and this command feeds it. The
//! metrics come from a JSON document — on stdin or a file — because webfold has
//! no GitHub API client and inventing one here would be a different, much
//! larger piece of work with its own auth, pagination and rate-limit story.
//! Keeping the input explicit is also what makes the command reproducible: the
//! same document always produces the same score, forever, with no network.

use webfold::gh::card::{card, mini_card, score_badge};
use webfold::gh::labels::Lang;
use webfold::gh::risk::render_flags;
use webfold::gh::{score, RawMetrics, Tier};

const USAGE: &str = "\
webfold gh — deterministic developer-account scoring.

  gh score [metrics.json] [--json] [--lang en|zh]
      Score an account. Reads a RawMetrics JSON document from a file argument,
      or from stdin when the argument is `-` or absent.

  gh badge <metrics.json> [--out file.svg]
      Emit the score badge as SVG.

  gh card <metrics.json> [--mini] [--out file.svg]
      Emit the profile card (or the compact one-line card) as SVG.

Exit codes: 0 ok · 2 usage · 3 the metrics document did not parse.";

/// Flags that consume the following argument as their value.
const VALUE_FLAGS: &[&str] = &["--out", "--lang"];

/// The first positional argument after the subcommand, skipping flags.
///
/// Scanning is required rather than indexing: `gh card --mini m.json` puts the
/// path at index 4, not 3. Getting this wrong reads stdin instead of the file
/// and reports a parse error on empty input, which looks like a corrupt
/// document rather than a parsing bug.
fn positional(args: &[String]) -> Option<String> {
    let mut i = 3;
    while i < args.len() {
        let a = &args[i];
        if let Some(_v) = a.strip_prefix("--") {
            i += if a.contains('=') || !VALUE_FLAGS.contains(&a.as_str()) { 1 } else { 2 };
            continue;
        }
        if a.starts_with('-') && a.len() > 1 {
            i += 1;
            continue;
        }
        return Some(a.clone());
    }
    None
}

/// Read the metrics document from a path, `-`, or stdin.
fn read_metrics(args: &[String]) -> Result<RawMetrics, String> {
    let source = positional(args).unwrap_or_else(|| "-".to_string());
    let text = if source == "-" {
        use std::io::Read as _;
        let mut buf = String::new();
        std::io::stdin()
            .read_to_string(&mut buf)
            .map_err(|e| format!("could not read stdin: {e}"))?;
        buf
    } else {
        let name = &source;
        std::fs::read_to_string(name).map_err(|e| format!("could not read {name}: {e}"))?
    };
    serde_json::from_str(&text).map_err(|e| format!("metrics document did not parse: {e}"))
}

fn flag_value(args: &[String], flag: &str) -> Option<String> {
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == flag {
            return args.get(i + 1).cloned();
        }
        if let Some(v) = a.strip_prefix(&format!("{flag}=")) {
            return Some(v.to_string());
        }
        i += 1;
    }
    None
}

pub fn run(args: &[String]) -> i32 {
    if args.get(2).map(String::as_str) == Some("--help") {
        println!("{USAGE}");
        return 0;
    }
    let sub = args.get(2).map(String::as_str).unwrap_or("score");
    let metrics = match read_metrics(args) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error: {e}");
            eprintln!("hint:  a minimal document is {{\"username\":\"octocat\",\"account_age_years\":5}}");
            return 3;
        }
    };
    let scored = score(&metrics);

    match sub {
        "score" => {
            let as_json = args.iter().any(|a| a == "--json");
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&webfold::gh::score_response(&metrics.username, &scored))
                        .unwrap_or_default()
                );
                return 0;
            }
            let lang = flag_value(args, "--lang")
                .and_then(|v| Lang::parse(&v))
                .unwrap_or(Lang::En);
            print_human(&metrics, &scored, lang);
            0
        }
        "badge" => emit_svg(score_badge(&metrics.username, &scored), args),
        "card" => {
            let svg = if args.iter().any(|a| a == "--mini") {
                mini_card(&metrics.username, &scored)
            } else {
                card(&metrics.username, &scored, &scored.sub_scores)
            };
            emit_svg(svg, args)
        }
        other => {
            eprintln!("unknown gh subcommand: {other}\n\n{USAGE}");
            2
        }
    }
}

/// A score with no supporting numbers is a rumour. The breakdown is the point.
fn print_human(m: &RawMetrics, s: &webfold::gh::Scoring, lang: Lang) {
    println!("{} — {:.2}/100  ·  {} ({})", m.username, s.final_score, s.tier.label(), s.tier.key());
    println!();
    let max = webfold::gh::SUBSCORE_MAX;
    for (label, value, ceiling) in [
        ("Account maturity", s.sub_scores.account_maturity, max.account_maturity),
        ("Original project quality", s.sub_scores.original_project_quality, max.original_project_quality),
        ("Contribution quality", s.sub_scores.contribution_quality, max.contribution_quality),
        ("Ecosystem impact", s.sub_scores.ecosystem_impact, max.ecosystem_impact),
        ("Community influence", s.sub_scores.community_influence, max.community_influence),
        ("Activity authenticity", s.sub_scores.activity_authenticity, max.activity_authenticity),
    ] {
        let frac = if ceiling > 0.0 { (value / ceiling).clamp(0.0, 1.0) } else { 0.0 };
        let filled = (frac * 24.0).round() as usize;
        let bar = format!("{}{}", "█".repeat(filled), "·".repeat(24 - filled));
        println!("  {label:<26} {bar} {value:>5.1} / {ceiling:<5.0}");
    }
    println!();
    println!("  base {:.1} − penalty {:.2} = {:.2}", s.base_score, s.total_penalty, s.final_score);
    println!(
        "  risk  {} ({:.0}/100, confidence {:.0}%)",
        s.risk_assessment.level.as_str(),
        s.risk_assessment.risk_score,
        s.risk_assessment.confidence
    );
    if s.red_flags.is_empty() {
        println!("  no penalizing red flags");
    } else {
        println!("  red flags:");
        println!("{}", indent(&render_flags(&s.red_flags, lang), 2));
    }
    // Surface the footprint signals too. They cost nothing, but a reader who
    // sees "mostly forks" and no explanation will assume it was ignored.
    let notes: Vec<_> = s
        .risk_assessment
        .signals
        .iter()
        .filter(|sig| sig.penalty <= 0.005)
        .collect();
    if !notes.is_empty() {
        println!();
        println!("  context only (no penalty):");
        for sig in notes {
            println!("    [{}] {}", sig.flag, webfold::gh::labels::red_flag_label_owned(&sig.flag, lang));
        }
    }
    if let Some((threshold, tier)) = webfold::gh::next_tier(s.final_score) {
        println!();
        println!("  next tier: {} at {:.0}", tier_label(tier), threshold);
    }
}

fn tier_label(t: Tier) -> &'static str {
    t.label()
}

fn indent(text: &str, n: usize) -> String {
    let pad = " ".repeat(n);
    text.lines()
        .map(|l| format!("{pad}{l}"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn emit_svg(svg: String, args: &[String]) -> i32 {
    match flag_value(args, "--out") {
        Some(path) if path != "-" => match std::fs::write(&path, svg) {
            Ok(()) => {
                println!("{path}");
                0
            }
            Err(e) => {
                eprintln!("error: could not write {path}: {e}");
                3
            }
        },
        _ => {
            println!("{svg}");
            0
        }
    }
}

