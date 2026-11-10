//! CSV and JSON rendering for bulk DNS audits. These are pure functions over [`BulkRow`]s.
//!
//! Status columns keep "absent" apart from "failed". `dmarc_status=missing` means the query
//! succeeded and found no record. `dmarc_status=unavailable` means the lookup itself failed.
//!
//! CSV cells that start with `=`, `+`, `-`, `@`, tab or carriage return get a leading apostrophe.
//! TXT content is published by third parties, and a spreadsheet would otherwise evaluate a
//! crafted value such as `=HYPERLINK(...)` as a formula.

use super::audit::{BulkRow, DmarcStatus, DomainAudit, SpfStatus};

/// CSV header, in the order [`to_csv`] writes each row.
pub const CSV_COLUMNS: [&str; 17] = [
    "input",
    "domain",
    "status",
    "a",
    "aaaa",
    "mx",
    "ns",
    "txt_records",
    "spf_status",
    "spf_record",
    "dmarc_status",
    "dmarc_policy",
    "dmarc_subdomain_policy",
    "dmarc_rua",
    "checked_unix",
    "lookup_errors",
    "notes",
];

/// `lookup_error` when any query failed, else `ok`. Missing records do not change this status.
fn status(audit: &DomainAudit) -> &'static str {
    if audit.lookup_errors().is_empty() {
        "ok"
    } else {
        "lookup_error"
    }
}

fn spf_label(spf: &SpfStatus) -> &'static str {
    match spf {
        SpfStatus::Missing => "missing",
        SpfStatus::Found(_) => "found",
        SpfStatus::Multiple(_) => "multiple",
        SpfStatus::Unavailable(_) => "unavailable",
    }
}

fn dmarc_label(dmarc: &DmarcStatus) -> &'static str {
    match dmarc {
        DmarcStatus::Missing => "missing",
        DmarcStatus::Found(_) => "found",
        DmarcStatus::Invalid(_) => "invalid",
        DmarcStatus::Unavailable(_) => "unavailable",
    }
}

fn join<I: Iterator<Item = String>>(items: I) -> String {
    items.collect::<Vec<_>>().join("; ")
}

/// The CSV cells for one row, in [`CSV_COLUMNS`] order and before escaping.
fn csv_cells(row: &BulkRow) -> Vec<String> {
    match &row.result {
        Ok(audit) => {
            let dmarc_field = |pick: fn(&super::audit::DmarcRecord) -> String| match &audit.dmarc {
                DmarcStatus::Found(rec) => pick(rec),
                _ => String::new(),
            };
            vec![
                row.input.clone(),
                audit.domain.clone(),
                status(audit).to_string(),
                join(audit.dns.a.iter().map(ToString::to_string)),
                join(audit.dns.aaaa.iter().map(ToString::to_string)),
                join(
                    audit
                        .dns
                        .mx
                        .iter()
                        .map(|(pref, host)| format!("{pref} {host}")),
                ),
                join(audit.dns.ns.iter().cloned()),
                audit.dns.txt.len().to_string(),
                spf_label(&audit.spf).to_string(),
                match &audit.spf {
                    SpfStatus::Found(record) => record.clone(),
                    _ => String::new(),
                },
                dmarc_label(&audit.dmarc).to_string(),
                dmarc_field(|r| r.policy.clone()),
                dmarc_field(|r| r.subdomain_policy.clone().unwrap_or_default()),
                dmarc_field(|r| r.rua.clone().unwrap_or_default()),
                audit.checked_unix.to_string(),
                join(audit.lookup_errors().into_iter()),
                join(audit.notes().into_iter()),
            ]
        }
        Err(reason) => {
            // An invalid input never reached a resolver, so every DNS column stays empty.
            let mut cells = vec![
                row.input.clone(),
                String::new(),
                "invalid_input".to_string(),
            ];
            cells.extend((0..13).map(|_| String::new()));
            cells.push(format!("invalid input: {reason}"));
            cells
        }
    }
}

/// Makes a cell inert in a spreadsheet: a leading `'` stops `=`, `+`, `-` and `@` from being
/// evaluated as a formula.
fn sanitize_cell(value: &str) -> String {
    match value.chars().next() {
        Some('=' | '+' | '-' | '@' | '\t' | '\r') => format!("'{value}"),
        _ => value.to_string(),
    }
}

/// RFC 4180 quoting: a field with a comma, quote or line break is wrapped in quotes, and inner
/// quotes are doubled.
fn csv_field(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

/// The bulk report as CSV, with a header row and one row per input line in input order.
pub fn to_csv(rows: &[BulkRow]) -> String {
    let mut out = CSV_COLUMNS.join(",");
    out.push('\n');
    for row in rows {
        let line: Vec<String> = csv_cells(row)
            .iter()
            .map(|cell| csv_field(&sanitize_cell(cell)))
            .collect();
        out.push_str(&line.join(","));
        out.push('\n');
    }
    out
}

/// The bulk report as a JSON array, one object per input line in input order. Unlike the CSV,
/// this keeps full TXT values, MX preferences and per-record detail.
#[cfg(feature = "native")]
pub fn to_json(rows: &[BulkRow]) -> serde_json::Value {
    serde_json::Value::Array(rows.iter().map(row_json).collect())
}

#[cfg(feature = "native")]
fn row_json(row: &BulkRow) -> serde_json::Value {
    match &row.result {
        Ok(audit) => serde_json::json!({
            "input": row.input,
            "domain": audit.domain,
            "status": status(audit),
            "checked_unix": audit.checked_unix,
            "dns": {
                "a": audit.dns.a.iter().map(ToString::to_string).collect::<Vec<_>>(),
                "aaaa": audit.dns.aaaa.iter().map(ToString::to_string).collect::<Vec<_>>(),
                "mx": audit.dns.mx.iter()
                    .map(|(preference, host)| serde_json::json!({"preference": preference, "host": host}))
                    .collect::<Vec<_>>(),
                "ns": audit.dns.ns,
                "txt": audit.dns.txt,
            },
            "spf": spf_json(&audit.spf),
            "dmarc": dmarc_json(&audit.dmarc),
            "lookup_errors": audit.lookup_errors(),
            "notes": audit.notes(),
        }),
        Err(reason) => serde_json::json!({
            "input": row.input,
            "domain": null,
            "status": "invalid_input",
            "notes": [format!("invalid input: {reason}")],
        }),
    }
}

#[cfg(feature = "native")]
fn spf_json(spf: &SpfStatus) -> serde_json::Value {
    match spf {
        SpfStatus::Missing => serde_json::json!({"status": "missing"}),
        SpfStatus::Found(record) => serde_json::json!({"status": "found", "record": record}),
        SpfStatus::Multiple(count) => serde_json::json!({"status": "multiple", "count": count}),
        SpfStatus::Unavailable(error) => {
            serde_json::json!({"status": "unavailable", "error": error})
        }
    }
}

#[cfg(feature = "native")]
fn dmarc_json(dmarc: &DmarcStatus) -> serde_json::Value {
    match dmarc {
        DmarcStatus::Missing => serde_json::json!({"status": "missing"}),
        DmarcStatus::Found(rec) => serde_json::json!({
            "status": "found",
            "record": rec.record,
            "policy": rec.policy,
            "subdomain_policy": rec.subdomain_policy,
            "rua": rec.rua,
        }),
        DmarcStatus::Invalid(reason) => serde_json::json!({"status": "invalid", "reason": reason}),
        DmarcStatus::Unavailable(error) => {
            serde_json::json!({"status": "unavailable", "error": error})
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dns::audit::{DmarcRecord, DomainAudit};
    use crate::dns::DnsReport;

    fn sample_audit() -> DomainAudit {
        DomainAudit {
            domain: "example.com".to_string(),
            checked_unix: 1_700_000_000,
            dns: DnsReport {
                a: vec!["192.0.2.1".parse().unwrap()],
                mx: vec![(10, "mail.example.com".to_string())],
                txt: vec!["v=spf1 -all".to_string(), "x".to_string()],
                ..DnsReport::default()
            },
            spf: SpfStatus::Found("v=spf1 -all".to_string()),
            dmarc: DmarcStatus::Found(DmarcRecord {
                record: "v=DMARC1; p=reject".to_string(),
                policy: "reject".to_string(),
                subdomain_policy: None,
                rua: Some("mailto:d@example.com".to_string()),
            }),
        }
    }

    #[test]
    fn csv_rows_match_the_header_width_for_ok_and_invalid_rows() {
        let rows = vec![
            BulkRow {
                input: "example.com".to_string(),
                result: Ok(sample_audit()),
            },
            BulkRow {
                input: "not a domain".to_string(),
                result: Err("expected a domain name with at least one dot".to_string()),
            },
        ];
        assert_eq!(csv_cells(&rows[0]).len(), CSV_COLUMNS.len());
        assert_eq!(csv_cells(&rows[1]).len(), CSV_COLUMNS.len());
        let csv = to_csv(&rows);
        let lines: Vec<&str> = csv.lines().collect();
        assert_eq!(lines.len(), 3, "header + two rows");
        assert!(lines[1].starts_with("example.com,example.com,ok,192.0.2.1,,10 mail.example.com,"));
        assert!(lines[2].starts_with("not a domain,,invalid_input,"));
    }

    #[test]
    fn csv_separates_missing_from_unavailable_and_reports_lookup_errors_separately() {
        let mut audit = sample_audit();
        audit.spf = SpfStatus::Missing;
        audit.dmarc = DmarcStatus::Unavailable("DNS: query timed out".to_string());
        audit
            .dns
            .errors
            .push(("MX", "DNS: query timed out".to_string()));
        let csv = to_csv(&[BulkRow {
            input: "example.com".to_string(),
            result: Ok(audit),
        }]);
        let row = csv.lines().nth(1).unwrap();
        assert!(row.contains(",lookup_error,"), "status: {row}");
        assert!(
            row.contains(",missing,,unavailable,"),
            "spf missing, dmarc unavailable: {row}"
        );
        assert!(row.contains("MX: DNS: query timed out; DMARC: DNS: query timed out"));
    }

    #[test]
    fn csv_quotes_fields_containing_commas_quotes_and_newlines() {
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_field("plain"), "plain");
    }

    #[test]
    fn csv_neutralises_spreadsheet_formulas_from_third_party_txt() {
        assert_eq!(
            sanitize_cell("=HYPERLINK(\"http://x\")"),
            "'=HYPERLINK(\"http://x\")"
        );
        assert_eq!(sanitize_cell("+1+1"), "'+1+1");
        assert_eq!(sanitize_cell("-cmd"), "'-cmd");
        assert_eq!(sanitize_cell("@SUM(1)"), "'@SUM(1)");
        assert_eq!(sanitize_cell("v=spf1 -all"), "v=spf1 -all");
        // The apostrophe is applied before quoting, so a formula with a comma stays one cell.
        let cell = csv_field(&sanitize_cell("=A1,B1"));
        assert_eq!(cell, "\"'=A1,B1\"");
    }

    #[cfg(feature = "native")]
    #[test]
    fn json_keeps_full_detail_and_marks_invalid_input() {
        let rows = vec![
            BulkRow {
                input: "example.com".to_string(),
                result: Ok(sample_audit()),
            },
            BulkRow {
                input: "1.2.3.4".to_string(),
                result: Err("looks like an IP address, not a domain".to_string()),
            },
        ];
        let json = to_json(&rows);
        let arr = json.as_array().unwrap();
        assert_eq!(arr[0]["status"], "ok");
        assert_eq!(arr[0]["dns"]["mx"][0]["preference"], 10);
        assert_eq!(arr[0]["dmarc"]["policy"], "reject");
        assert_eq!(arr[0]["spf"]["status"], "found");
        assert_eq!(arr[1]["status"], "invalid_input");
        assert!(arr[1]["domain"].is_null());
    }
}
