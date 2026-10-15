//! `webfold gain` — counted, not estimated, audit-log telemetry.
//!
//! The buyer is running `webfold claim_ledger` and emitting
//! `Receipt`s via their `AuditSink`. The audit log lives in the
//! same directory as the buyer's webfold workdir (default:
//! `$WEBFOLD_HOME/audit.log`, falling back to
//! `~/.webfold/audit.log`, falling back to `./audit.log`).
//!
//! This command reads that audit log and reports:
//! - the number of Receipts emitted
//! - the per-Receipt counts (claim_count, grounded_count,
//!   exhausted_count, unsupported_count)
//! - the recent-Receipt strip (one glyph per receipt:
//!   `█` for a receipt that was grounded, `·` for one that
//!   was exhausted, `_` for one that was unsupported)
//! - the busiest `content_hash` (the Receipts the buyer's
//!   research loop has hit most often — typically a sign
//!   that the same source is being re-queried)
//!
//! The discipline is the same as xerj's `gain` (counted, not
//! estimated). Every number is a real wire-level event from
//! the audit log. The output includes a `excluded_count`
//! field for any entries that look like audit log records
//! but are actually internal (the buyer's own JSON dump
//! field, etc.) — the honesty line.
//!
//! The audit log format is one JSON object per line:
//!   {"actor":"user"|"machine","op":"claim_ledger","content_hash":"...","claim_count":N,...}

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;

/// One parsed receipt from the audit log.
#[derive(Debug, Clone, Default)]
pub struct GainEvent {
    pub content_hash: String,
    pub claim_count: u32,
    pub grounded_count: u32,
    pub exhausted_count: u32,
    pub unsupported_count: u32,
}

/// Stats over the audit-log window.
#[derive(Debug, Default)]
pub struct GainStats {
    pub total: u64,
    pub with_grounding: u64,
    pub zero_grounding: u64,
    pub claim_count: u64,
    pub grounded_count: u64,
    pub exhausted_count: u64,
    pub unsupported_count: u64,
    pub busiest_hashes: Vec<(String, u64)>,
    pub excluded: u64,
}

const USAGE: &str = "\
webfold gain — what this node has done for you, counted (not estimated)

USAGE:
    webfold gain [--audit-log <path>] [--json]

Reads the audit log of Receipts emitted by `webfold claim_ledger`
(via the AuditSink trait) and reports real usage. The
audit-log path is `$WEBFOLD_HOME/audit.log` if set, else
`~/.webfold/audit.log`, else `./audit.log`.

OPTIONS:
    --audit-log <path>   override the audit-log path
    --json               machine-readable stats instead of the dashboard
    -h, --help           this help
";

/// Resolve the audit-log path. The precedence: explicit arg >
/// `$WEBFOLD_HOME/audit.log` > `~/.webfold/audit.log` >
/// `./audit.log`.
pub fn resolve_audit_log(explicit: Option<&str>) -> PathBuf {
    if let Some(p) = explicit {
        return PathBuf::from(p);
    }
    if let Ok(p) = std::env::var("WEBFOLD_HOME") {
        return PathBuf::from(p).join("audit.log");
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".webfold").join("audit.log");
    }
    PathBuf::from("audit.log")
}

/// Parse the audit log. Each line is a JSON object; lines that
/// fail to parse are counted in `excluded` (the honesty line).
pub fn parse_audit_log<R: BufRead>(reader: R) -> (Vec<GainEvent>, u64) {
    let mut events = Vec::new();
    let mut excluded: u64 = 0;
    for line in reader.lines() {
        let line = match line {
            Ok(l) => l,
            Err(_) => {
                excluded += 1;
                continue;
            }
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let v: serde_json::Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(_) => {
                excluded += 1;
                continue;
            }
        };
        let op = v.get("op").and_then(|x| x.as_str()).unwrap_or("");
        if op != "claim_ledger" {
            // Not a claim-ledger event; count as excluded.
            excluded += 1;
            continue;
        }
        let ev = GainEvent {
            content_hash: v
                .get("content_hash")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string(),
            claim_count: v.get("claim_count").and_then(|x| x.as_u64()).unwrap_or(0) as u32,
            grounded_count: v
                .get("grounded_count")
                .and_then(|x| x.as_u64())
                .unwrap_or(0) as u32,
            exhausted_count: v
                .get("exhausted_count")
                .and_then(|x| x.as_u64())
                .unwrap_or(0) as u32,
            unsupported_count: v
                .get("unsupported_count")
                .and_then(|x| x.as_u64())
                .unwrap_or(0) as u32,
        };
        events.push(ev);
    }
    (events, excluded)
}

/// Compute the dashboard stats from a list of events.
pub fn compute_stats(events: &[GainEvent], excluded: u64) -> GainStats {
    let mut stats = GainStats {
        excluded,
        ..Default::default()
    };
    let mut hash_counts: std::collections::BTreeMap<String, u64> =
        std::collections::BTreeMap::new();
    for ev in events {
        stats.total += 1;
        stats.claim_count += ev.claim_count as u64;
        stats.grounded_count += ev.grounded_count as u64;
        stats.exhausted_count += ev.exhausted_count as u64;
        stats.unsupported_count += ev.unsupported_count as u64;
        if ev.grounded_count > 0 {
            stats.with_grounding += 1;
        } else {
            stats.zero_grounding += 1;
        }
        if !ev.content_hash.is_empty() {
            *hash_counts.entry(ev.content_hash.clone()).or_insert(0) += 1;
        }
    }
    let mut top: Vec<(String, u64)> = hash_counts.into_iter().collect();
    top.sort_by_key(|x| std::cmp::Reverse(x.1));
    top.truncate(5);
    stats.busiest_hashes = top;
    stats
}

/// One glyph per recent event: `█` for grounded, `·` for exhausted,
/// `_` for unsupported. The strip is the same shape as xerj's.
pub fn recent_strip(events: &[GainEvent], width: usize) -> String {
    let start = events.len().saturating_sub(width);
    events[start..]
        .iter()
        .map(|ev| {
            if ev.grounded_count > 0 && ev.exhausted_count == 0 && ev.unsupported_count == 0 {
                '█'
            } else if ev.unsupported_count > 0 {
                '_'
            } else {
                '·'
            }
        })
        .collect()
}

/// Run the gain command. `args` is the full argv; the first two
/// elements are the binary name and the subcommand name.
pub fn run_gain(args: &[String]) -> i32 {
    let mut explicit_log: Option<String> = None;
    let mut as_json = false;
    for a in args.iter().skip(2) {
        match a.as_str() {
            "-h" | "--help" => {
                print!("{USAGE}");
                return 0;
            }
            "--json" => as_json = true,
            "--audit-log" => {
                // The next arg is the path; we ignore it here and
                // let resolve_audit_log find it via --audit-log
                // handling below.
            }
            other => {
                if other.starts_with("--audit-log=") {
                    explicit_log = Some(other.trim_start_matches("--audit-log=").to_string());
                } else if explicit_log.is_none() && !other.starts_with("--") {
                    explicit_log = Some(other.to_string());
                }
            }
        }
    }
    // Re-scan for the explicit --audit-log value (the first pass
    // was just for the "no value given" check).
    let mut i = 2;
    while i < args.len() {
        if args[i] == "--audit-log" {
            if let Some(v) = args.get(i + 1) {
                explicit_log = Some(v.clone());
            }
        }
        i += 1;
    }
    let path = resolve_audit_log(explicit_log.as_deref());
    let file = match fs::File::open(&path) {
        Ok(f) => f,
        Err(e) => {
            if as_json {
                println!("{{\"error\":\"open {path:?}: {e}\",\"stats\":{{\"total\":0}}}}");
            } else {
                eprintln!("webfold gain: could not open audit log {path:?}: {e}");
                eprintln!("(the audit log is written by the AuditSink trait; default buyers use NoopAuditSink, which doesn't write.)");
            }
            return 1;
        }
    };
    let reader = BufReader::new(file);
    let (events, excluded) = parse_audit_log(reader);
    let stats = compute_stats(&events, excluded);

    if as_json {
        let out = serde_json::json!({
            "audit_log_path": path.to_string_lossy(),
            "events_total": stats.total,
            "with_grounding": stats.with_grounding,
            "zero_grounding": stats.zero_grounding,
            "claim_count": stats.claim_count,
            "grounded_count": stats.grounded_count,
            "exhausted_count": stats.exhausted_count,
            "unsupported_count": stats.unsupported_count,
            "busiest_hashes": stats.busiest_hashes,
            "excluded_non_claim_ledger": stats.excluded,
            "recent_strip": recent_strip(&events, 50),
        });
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
        return 0;
    }

    if events.is_empty() {
        println!("webfold gain — no receipts in the audit log yet.");
        println!("(index something: webfold scrape <url> | webfold crawl <url> | webfold claim_ledger ...)");
        println!("(audit log path: {})", path.to_string_lossy());
        return 0;
    }

    println!("webfold gain — counted from the audit log, no estimates");
    println!();
    println!(
        "  receipts          {}  ({}% grounded; {} zero-grounding)",
        stats.total,
        if stats.total > 0 {
            (stats.with_grounding as f64 / stats.total as f64 * 100.0).round()
        } else {
            0.0
        },
        stats.zero_grounding,
    );
    println!(
        "  claim totals      {}  ({} grounded · {} exhausted · {} unsupported)",
        stats.claim_count, stats.grounded_count, stats.exhausted_count, stats.unsupported_count,
    );
    println!("  recent            {}", recent_strip(&events, 50));
    if !stats.busiest_hashes.is_empty() {
        println!("\n  busiest content_hashes");
        for (h, n) in &stats.busiest_hashes {
            println!("    {} {} ({})", &h[..h.len().min(16)], "…", n);
        }
    }
    if stats.excluded > 0 {
        println!("\n  excluded (not claim_ledger rows): {}", stats.excluded);
    }
    0
}

// ─── Tests ────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn parse_audit_log_counts_claim_ledger_rows() {
        let body = "{\"op\":\"claim_ledger\",\"content_hash\":\"a\",\"claim_count\":5,\"grounded_count\":3,\"exhausted_count\":1,\"unsupported_count\":1}\n\
                    {\"op\":\"claim_ledger\",\"content_hash\":\"b\",\"claim_count\":2,\"grounded_count\":2,\"exhausted_count\":0,\"unsupported_count\":0}\n";
        let (events, excluded) = parse_audit_log(Cursor::new(body));
        assert_eq!(events.len(), 2);
        assert_eq!(excluded, 0);
        assert_eq!(events[0].claim_count, 5);
        assert_eq!(events[1].grounded_count, 2);
    }

    #[test]
    fn parse_audit_log_excludes_non_claim_ledger_rows() {
        let body = "{\"op\":\"warc.write\",\"records_written\":1}\n\
                    {\"op\":\"claim_ledger\",\"content_hash\":\"a\",\"claim_count\":1,\"grounded_count\":1,\"exhausted_count\":0,\"unsupported_count\":0}\n";
        let (events, excluded) = parse_audit_log(Cursor::new(body));
        assert_eq!(events.len(), 1);
        assert_eq!(excluded, 1);
    }

    #[test]
    fn parse_audit_log_skips_blank_lines() {
        let body = "\n\n{\"op\":\"claim_ledger\",\"content_hash\":\"a\",\"claim_count\":1,\"grounded_count\":1,\"exhausted_count\":0,\"unsupported_count\":0}\n\n";
        let (events, _excluded) = parse_audit_log(Cursor::new(body));
        assert_eq!(events.len(), 1);
    }

    #[test]
    fn parse_audit_log_counts_malformed_lines_as_excluded() {
        let body = "not json\n\
                    {\"op\":\"claim_ledger\",\"content_hash\":\"a\",\"claim_count\":1,\"grounded_count\":1,\"exhausted_count\":0,\"unsupported_count\":0}\n";
        let (events, excluded) = parse_audit_log(Cursor::new(body));
        assert_eq!(events.len(), 1);
        assert_eq!(excluded, 1);
    }

    #[test]
    fn compute_stats_sums_correctly() {
        let events = vec![
            GainEvent {
                content_hash: "a".into(),
                claim_count: 5,
                grounded_count: 3,
                exhausted_count: 1,
                unsupported_count: 1,
            },
            GainEvent {
                content_hash: "b".into(),
                claim_count: 2,
                grounded_count: 2,
                exhausted_count: 0,
                unsupported_count: 0,
            },
            GainEvent {
                content_hash: "a".into(),
                claim_count: 1,
                grounded_count: 0,
                exhausted_count: 1,
                unsupported_count: 0,
            },
        ];
        let stats = compute_stats(&events, 0);
        assert_eq!(stats.total, 3);
        assert_eq!(stats.with_grounding, 2);
        assert_eq!(stats.zero_grounding, 1);
        assert_eq!(stats.claim_count, 8);
        assert_eq!(stats.grounded_count, 5);
        assert_eq!(stats.exhausted_count, 2);
        assert_eq!(stats.unsupported_count, 1);
        // busiest is "a" (2 occurrences) before "b" (1).
        assert_eq!(stats.busiest_hashes[0].0, "a");
        assert_eq!(stats.busiest_hashes[0].1, 2);
    }

    #[test]
    fn recent_strip_renders_correctly() {
        let events = vec![
            GainEvent {
                content_hash: "a".into(),
                claim_count: 1,
                grounded_count: 1,
                exhausted_count: 0,
                unsupported_count: 0,
            }, // █
            GainEvent {
                content_hash: "b".into(),
                claim_count: 1,
                grounded_count: 0,
                exhausted_count: 1,
                unsupported_count: 0,
            }, // ·
            GainEvent {
                content_hash: "c".into(),
                claim_count: 1,
                grounded_count: 0,
                exhausted_count: 0,
                unsupported_count: 1,
            }, // _
        ];
        assert_eq!(recent_strip(&events, 10), "█·_");
    }

    #[test]
    fn recent_strip_caps_at_width() {
        let events: Vec<GainEvent> = (0..100)
            .map(|i| GainEvent {
                content_hash: format!("h{i}"),
                claim_count: 1,
                grounded_count: 1,
                exhausted_count: 0,
                unsupported_count: 0,
            })
            .collect();
        let s = recent_strip(&events, 10);
        assert_eq!(s.chars().count(), 10);
    }
}
