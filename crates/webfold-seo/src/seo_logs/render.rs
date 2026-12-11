//! Text, JSON and CSV output for a [`Report`]. All three are pure functions of the report.

use super::audit_join::{AuditJoin, JoinRow};
use super::report::{BotRow, Report, UrlRow};
use crate::seo_urls::csv_escape;
use serde_json::{json, Value};
use std::fmt::Write as _;

fn statuses_text(statuses: &[(u16, u64)]) -> String {
    statuses
        .iter()
        .map(|(s, n)| format!("{s}x{n}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn statuses_json(statuses: &[(u16, u64)]) -> Value {
    Value::Object(
        statuses
            .iter()
            .map(|(s, n)| (s.to_string(), json!(n)))
            .collect(),
    )
}

fn join_codes(codes: &[String]) -> String {
    codes.join(", ")
}

/// Human-readable report.
pub fn text(r: &Report) -> String {
    let t = &r.totals;
    let mut out = String::new();
    let _ = writeln!(out, "Server log analysis");
    let _ = writeln!(
        out,
        "Lines read: {}  parsed: {}  malformed: {}  oversize skipped: {}{}",
        t.lines,
        t.parsed,
        t.malformed,
        t.oversize,
        if t.truncated {
            "  (stopped at the line cap)"
        } else {
            ""
        }
    );
    let period = match (&t.first_day, &t.last_day) {
        (Some(a), Some(b)) => format!("{a} to {b}"),
        _ => "no dated requests".to_string(),
    };
    let _ = writeln!(
        out,
        "Period: {period}  requests: {}  bytes: {}  crawler requests: {}",
        t.requests, t.bytes, t.crawler_requests
    );

    out.push_str("\nClasses:\n");
    for c in &r.classes {
        let _ = writeln!(
            out,
            "  {:<14} requests {:>8}  bytes {:>12}  urls {:>6}",
            c.class.label(),
            c.requests,
            c.bytes,
            c.distinct_urls
        );
    }

    out.push_str("\nBots (requests, bytes, distinct URLs, status codes):\n");
    if r.bots.is_empty() {
        out.push_str("  none\n");
    }
    for b in &r.bots {
        let _ = writeln!(
            out,
            "  {} [{}]: {} req, {} bytes, {} urls, {}",
            b.name,
            b.class.label(),
            b.requests,
            b.bytes,
            b.distinct_urls,
            statuses_text(&b.statuses)
        );
        if !b.verdicts.is_empty() {
            let v: Vec<String> = b
                .verdicts
                .iter()
                .map(|(label, n)| format!("{label} {n}"))
                .collect();
            let _ = writeln!(out, "      verification: {}", v.join(", "));
        }
    }
    if t.verified_checks {
        out.push_str("  verification uses the --bot-ranges files; no network was used\n");
    }

    push_url_section(&mut out, "Most crawled URLs", &r.top_urls);
    push_url_section(
        &mut out,
        "URLs with 4xx or 5xx for crawlers",
        &r.crawler_errors,
    );

    out.push_str("\nCrawl by day (crawler requests):\n");
    for (day, n) in &r.by_day {
        let _ = writeln!(out, "  {day}  {n}");
    }
    out.push_str("\nCrawl by hour (crawler requests, local time as logged):\n");
    for (hour, n) in r.by_hour.iter().enumerate() {
        if *n > 0 {
            let _ = writeln!(out, "  {hour:02}:00  {n}");
        }
    }

    out.push_str("\nPath segments (crawler requests):\n");
    for (segment, n) in &r.segments {
        let _ = writeln!(out, "  /{segment}  {n}");
    }

    if !r.slowest.is_empty() {
        out.push_str("\nSlowest URLs for crawlers (mean request time):\n");
        for s in &r.slowest {
            let _ = writeln!(
                out,
                "  {:.3}s mean, {:.3}s max, {} timed  {}",
                s.mean_secs, s.max_secs, s.timed, s.path
            );
        }
    }

    if let Some(join) = &r.audit {
        push_audit(&mut out, join);
    }
    out.trim_end().to_string()
}

fn push_url_section(out: &mut String, title: &str, rows: &[UrlRow]) {
    let _ = writeln!(out, "\n{title}:");
    if rows.is_empty() {
        out.push_str("  none\n");
    }
    for u in rows {
        let _ = writeln!(
            out,
            "  {:>6}  {}  [{}]  {}",
            u.hits,
            u.path,
            statuses_text(&u.statuses),
            u.bots.join(", ")
        );
    }
}

fn push_join_rows(out: &mut String, title: &str, total: usize, rows: &[JoinRow]) {
    let _ = writeln!(out, "\n{title} ({total} total, top {} shown):", rows.len());
    if rows.is_empty() {
        out.push_str("  none\n");
    }
    for row in rows {
        let audit = row
            .audit_status
            .map_or(String::new(), |s| format!("  audit status {s}"));
        let findings = if row.findings > 0 {
            format!("  {} finding(s): {}", row.findings, join_codes(&row.codes))
        } else {
            String::new()
        };
        let _ = writeln!(
            out,
            "  {:>6}  {}  [{}]{audit}{findings}",
            row.crawler_hits,
            row.path,
            statuses_text(&row.statuses)
        );
    }
}

fn push_audit(out: &mut String, join: &AuditJoin) {
    out.push_str("\nJoin with the audit report:\n");
    let _ = writeln!(out, "  audited pages: {}", join.audited_pages);
    let sitemap = join
        .sitemap_urls
        .map_or("no sitemap count in the report".to_string(), |n| {
            format!("{n} URL(s) in the sitemap, not listed in the report")
        });
    let _ = writeln!(out, "  sitemap: {sitemap}; {}", join.sitemap_note);
    push_join_rows(
        out,
        "Crawled by search or AI bots but not audited",
        join.crawled_not_audited_total,
        &join.crawled_not_audited,
    );
    let _ = writeln!(
        out,
        "\nAudited but not requested by any crawler ({} total):",
        join.audited_not_crawled_total
    );
    if join.audited_not_crawled.is_empty() {
        out.push_str("  none\n");
    }
    for path in &join.audited_not_crawled {
        let _ = writeln!(out, "  {path}");
    }
    push_join_rows(
        out,
        "Audited pages with findings that crawlers request",
        join.audited_with_findings_crawled.len(),
        &join.audited_with_findings_crawled,
    );
    push_join_rows(
        out,
        "Non-200 pages crawlers keep requesting",
        join.non_200_crawled.len(),
        &join.non_200_crawled,
    );
}

fn url_json(u: &UrlRow) -> Value {
    json!({
        "path": u.path,
        "hits": u.hits,
        "bytes": u.bytes,
        "error_hits": u.error_hits,
        "bots": u.bots,
        "statuses": statuses_json(&u.statuses),
    })
}

fn join_row_json(row: &JoinRow) -> Value {
    json!({
        "path": row.path,
        "crawler_hits": row.crawler_hits,
        "statuses": statuses_json(&row.statuses),
        "audit_status": row.audit_status,
        "findings": row.findings,
        "codes": row.codes,
        "bots": row.bots,
    })
}

fn bot_json(b: &BotRow) -> Value {
    json!({
        "name": b.name,
        "class": b.class.label(),
        "requests": b.requests,
        "bytes": b.bytes,
        "distinct_urls": b.distinct_urls,
        "statuses": statuses_json(&b.statuses),
        "verification": b.verdicts.iter().map(|(l, n)| (l.to_string(), json!(n))).collect::<serde_json::Map<String, Value>>(),
    })
}

/// JSON document with every section of the report.
pub fn json(r: &Report) -> String {
    let t = &r.totals;
    let audit = r.audit.as_ref().map(|j| {
        json!({
            "audited_pages": j.audited_pages,
            "sitemap_urls": j.sitemap_urls,
            "sitemap_note": j.sitemap_note,
            "crawled_not_audited_total": j.crawled_not_audited_total,
            "crawled_not_audited": j.crawled_not_audited.iter().map(join_row_json).collect::<Vec<_>>(),
            "audited_not_crawled_total": j.audited_not_crawled_total,
            "audited_not_crawled": j.audited_not_crawled,
            "audited_with_findings_crawled": j.audited_with_findings_crawled.iter().map(join_row_json).collect::<Vec<_>>(),
            "non_200_crawled": j.non_200_crawled.iter().map(join_row_json).collect::<Vec<_>>(),
        })
    });
    let doc = json!({
        "totals": {
            "lines": t.lines,
            "parsed": t.parsed,
            "malformed": t.malformed,
            "oversize": t.oversize,
            "truncated": t.truncated,
            "requests": t.requests,
            "bytes": t.bytes,
            "crawler_requests": t.crawler_requests,
            "first_day": t.first_day,
            "last_day": t.last_day,
            "verified_checks": t.verified_checks,
        },
        "classes": r.classes.iter().map(|c| json!({
            "class": c.class.label(),
            "requests": c.requests,
            "bytes": c.bytes,
            "distinct_urls": c.distinct_urls,
        })).collect::<Vec<_>>(),
        "bots": r.bots.iter().map(bot_json).collect::<Vec<_>>(),
        "top_urls": r.top_urls.iter().map(url_json).collect::<Vec<_>>(),
        "crawler_errors": r.crawler_errors.iter().map(url_json).collect::<Vec<_>>(),
        "by_day": r.by_day.iter().map(|(d, n)| json!({"day": d, "crawler_requests": n})).collect::<Vec<_>>(),
        "by_hour": r.by_hour.to_vec(),
        "segments": r.segments.iter().map(|(s, n)| json!({"segment": s, "crawler_requests": n})).collect::<Vec<_>>(),
        "slowest": r.slowest.iter().map(|s| json!({
            "path": s.path,
            "timed": s.timed,
            "mean_secs": s.mean_secs,
            "max_secs": s.max_secs,
        })).collect::<Vec<_>>(),
        "audit": audit,
    });
    serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".to_string())
}

/// Long-format CSV: `section,key,requests,bytes,detail`, one row per entry.
pub fn csv(r: &Report) -> String {
    let mut rows: Vec<[String; 5]> = Vec::new();
    let row = |section: &str, key: &str, requests: u64, bytes: u64, detail: String| {
        [
            section.to_string(),
            key.to_string(),
            requests.to_string(),
            bytes.to_string(),
            detail,
        ]
    };
    for c in &r.classes {
        rows.push(row(
            "class",
            c.class.label(),
            c.requests,
            c.bytes,
            format!("{} urls", c.distinct_urls),
        ));
    }
    for b in &r.bots {
        let mut detail = statuses_text(&b.statuses);
        if !b.verdicts.is_empty() {
            let v: Vec<String> = b.verdicts.iter().map(|(l, n)| format!("{l}={n}")).collect();
            detail = format!("{detail}; {}", v.join(" "));
        }
        rows.push(row("bot", b.name, b.requests, b.bytes, detail));
    }
    for u in &r.top_urls {
        rows.push(row(
            "top_url",
            &u.path,
            u.hits,
            u.bytes,
            statuses_text(&u.statuses),
        ));
    }
    for u in &r.crawler_errors {
        rows.push(row(
            "error_url",
            &u.path,
            u.error_hits,
            u.bytes,
            statuses_text(&u.statuses),
        ));
    }
    for (day, n) in &r.by_day {
        rows.push(row("day", day, *n, 0, String::new()));
    }
    for (hour, n) in r.by_hour.iter().enumerate() {
        rows.push(row("hour", &format!("{hour:02}"), *n, 0, String::new()));
    }
    for (segment, n) in &r.segments {
        rows.push(row("segment", segment, *n, 0, String::new()));
    }
    for s in &r.slowest {
        rows.push(row(
            "slow_url",
            &s.path,
            s.timed,
            0,
            format!("mean {:.3}s max {:.3}s", s.mean_secs, s.max_secs),
        ));
    }
    if let Some(j) = &r.audit {
        let join_rows = |section: &str, items: &[JoinRow], rows: &mut Vec<[String; 5]>| {
            for item in items {
                let audit = item
                    .audit_status
                    .map_or(String::new(), |s| format!("audit {s}"));
                let findings = if item.findings > 0 {
                    format!("{} finding(s): {}", item.findings, join_codes(&item.codes))
                } else {
                    String::new()
                };
                let detail = [audit, findings]
                    .iter()
                    .filter(|s| !s.is_empty())
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("; ");
                rows.push(row(section, &item.path, item.crawler_hits, 0, detail));
            }
        };
        join_rows("not_audited", &j.crawled_not_audited, &mut rows);
        for path in &j.audited_not_crawled {
            rows.push(row("not_crawled", path, 0, 0, String::new()));
        }
        join_rows(
            "audited_with_findings",
            &j.audited_with_findings_crawled,
            &mut rows,
        );
        join_rows("non_200", &j.non_200_crawled, &mut rows);
    }
    let mut out = String::from("section,key,requests,bytes,detail\n");
    for cells in rows {
        let line: Vec<String> = cells.iter().map(|c| csv_escape(c)).collect();
        out.push_str(&line.join(","));
        out.push('\n');
    }
    out
}
