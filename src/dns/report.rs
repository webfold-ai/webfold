//! CSV and JSON rendering for bulk DNS audits. These are pure functions over [`BulkRow`]s.
//!
//! Status columns keep "absent" apart from "failed". `dmarc_status=missing` means the query
//! succeeded and found no record. `dmarc_status=unavailable` means the lookup itself failed.
//!
//! CSV cells that start with `=`, `+`, `-`, `@`, tab or carriage return get a leading apostrophe.
//! TXT content is published by third parties, and a spreadsheet would otherwise evaluate a
//! crafted value such as `=HYPERLINK(...)` as a formula.

use super::audit::{BulkRow, DmarcStatus, DomainAudit, SpfStatus};
use super::mail::{CaaStatus, DkimStatus, TxtStatus};
use super::smtp::SmtpProbe;

/// CSV header, in the order [`to_csv`] writes each row. `notes` is always last.
pub const CSV_COLUMNS: &[&str] = &[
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
    "spf_all",
    "spf_lookup_terms",
    "dmarc_status",
    "dmarc_policy",
    "dmarc_subdomain_policy",
    "dmarc_rua",
    "caa_status",
    "caa_records",
    "dkim_status",
    "dkim_selectors",
    "mta_sts_dns",
    "mta_sts_mode",
    "tls_rpt_status",
    "smtp_starttls",
    "rdap_registrar",
    "rdap_registered",
    "rdap_expires",
    "rdap_status",
    "checked_unix",
    "lookup_errors",
    "notes",
];

/// Column index of `name` in [`CSV_COLUMNS`]. Panics on an unknown name, which is a programming
/// error caught by the tests.
#[cfg(test)]
fn column(name: &str) -> usize {
    CSV_COLUMNS
        .iter()
        .position(|c| *c == name)
        .unwrap_or_else(|| panic!("unknown CSV column {name}"))
}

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

fn caa_label(caa: &CaaStatus) -> &'static str {
    match caa {
        CaaStatus::Missing => "missing",
        CaaStatus::Found { .. } => "found",
        CaaStatus::Unavailable(_) => "unavailable",
    }
}

/// The SPF `all` qualifier as words. A bare `-` or `+` in a spreadsheet is a formula character,
/// so the label is spelled out: `fail (-all)` rather than `-`.
fn spf_all_label(all: Option<char>) -> &'static str {
    match all {
        Some('+') => "pass (+all)",
        Some('-') => "fail (-all)",
        Some('~') => "softfail (~all)",
        Some('?') => "neutral (?all)",
        _ => "none",
    }
}

fn caa_text(caa: &CaaStatus) -> String {
    match caa {
        CaaStatus::Found { at, records } => join(
            records
                .iter()
                .map(|r| format!("{at}: {} {}", r.tag, r.value)),
        ),
        _ => String::new(),
    }
}

fn dkim_label(dkim: &DkimStatus) -> &'static str {
    if !dkim.found.is_empty() {
        "found"
    } else if !dkim.errors.is_empty() {
        "unavailable"
    } else {
        "not_found"
    }
}

fn dkim_text(dkim: &DkimStatus) -> String {
    join(dkim.found.iter().map(|k| {
        if k.revoked {
            format!("{}({},revoked)", k.selector, k.key_type)
        } else {
            format!("{}({})", k.selector, k.key_type)
        }
    }))
}

fn txt_label(status: &TxtStatus) -> &'static str {
    match status {
        TxtStatus::Missing => "missing",
        TxtStatus::Found(_) => "found",
        TxtStatus::Invalid(_) => "invalid",
        TxtStatus::Unavailable(_) => "unavailable",
    }
}

fn smtp_text(smtp: &Option<Vec<SmtpProbe>>) -> String {
    match smtp {
        None => "skipped".to_string(),
        Some(probes) => join(
            probes
                .iter()
                .map(|p| format!("{}:{}", p.host, p.outcome.label())),
        ),
    }
}

/// An RDAP field for a CSV cell: blank when RDAP was not requested, `unavailable` when the lookup
/// failed, and otherwise whatever `pick` extracts.
fn rdap_text(
    rdap: &Option<Result<crate::whois::RdapDomain, String>>,
    pick: fn(&crate::whois::RdapDomain) -> String,
) -> String {
    match rdap {
        None => String::new(),
        Some(Err(_)) => "unavailable".to_string(),
        Some(Ok(domain)) => pick(domain),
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
            let (spf_all, spf_terms) = match &audit.spf_detail {
                Some(detail) => (
                    spf_all_label(detail.all).to_string(),
                    detail.lookup_terms.to_string(),
                ),
                None => (String::new(), String::new()),
            };
            let mta_mode = match &audit.mta_sts_policy {
                Some(Ok(policy)) => policy.mode.clone(),
                Some(Err(_)) => "unreachable".to_string(),
                None => String::new(),
            };
            // Built in CSV_COLUMNS order. The named-column tests fail if the two drift apart.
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
                spf_all,
                spf_terms,
                dmarc_label(&audit.dmarc).to_string(),
                dmarc_field(|r| r.policy.clone()),
                dmarc_field(|r| r.subdomain_policy.clone().unwrap_or_default()),
                dmarc_field(|r| r.rua.clone().unwrap_or_default()),
                caa_label(&audit.caa).to_string(),
                caa_text(&audit.caa),
                dkim_label(&audit.dkim).to_string(),
                dkim_text(&audit.dkim),
                txt_label(&audit.mta_sts).to_string(),
                mta_mode,
                txt_label(&audit.tls_rpt).to_string(),
                smtp_text(&audit.smtp),
                rdap_text(&audit.rdap, |d| d.registrar.clone().unwrap_or_default()),
                rdap_text(&audit.rdap, |d| d.registered.clone().unwrap_or_default()),
                rdap_text(&audit.rdap, |d| d.expires.clone().unwrap_or_default()),
                rdap_text(&audit.rdap, |d| d.status.join(" | ")),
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
            cells.extend((0..CSV_COLUMNS.len() - 4).map(|_| String::new()));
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
/// this keeps full TXT values, MX preferences, SPF and DKIM detail, and the SMTP outcomes.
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
            "spf": spf_json(&audit.spf, audit.spf_detail.as_ref()),
            "dmarc": dmarc_json(&audit.dmarc),
            "caa": caa_json(&audit.caa),
            "dkim": {
                "selectors_checked": audit.dkim.selectors_checked,
                "found": audit.dkim.found.iter().map(|k| serde_json::json!({
                    "selector": k.selector,
                    "key_type": k.key_type,
                    "revoked": k.revoked,
                })).collect::<Vec<_>>(),
            },
            "mta_sts": {
                "dns": txt_json(&audit.mta_sts),
                "policy": match &audit.mta_sts_policy {
                    None => serde_json::Value::Null,
                    Some(Ok(policy)) => serde_json::json!({
                        "mode": policy.mode,
                        "mx": policy.mx,
                        "max_age": policy.max_age,
                    }),
                    Some(Err(reason)) => serde_json::json!({"error": reason}),
                },
            },
            "tls_rpt": txt_json(&audit.tls_rpt),
            "rdap": match &audit.rdap {
                None => serde_json::Value::Null,
                Some(Ok(d)) => serde_json::json!({
                    "ldh_name": d.ldh_name,
                    "status": d.status,
                    "registrar": d.registrar,
                    "registered": d.registered,
                    "expires": d.expires,
                    "last_changed": d.last_changed,
                    "nameservers": d.nameservers,
                }),
                Some(Err(reason)) => serde_json::json!({"error": reason}),
            },
            "smtp": match &audit.smtp {
                None => serde_json::Value::Null,
                Some(probes) => serde_json::Value::Array(probes.iter().map(|p| serde_json::json!({
                    "host": p.host,
                    "preference": p.preference,
                    "outcome": p.outcome.label(),
                    "detail": match &p.outcome {
                        super::smtp::SmtpOutcome::TlsFailed(r)
                        | super::smtp::SmtpOutcome::Protocol(r)
                        | super::smtp::SmtpOutcome::Unreachable(r) => Some(r.clone()),
                        _ => None,
                    },
                })).collect()),
            },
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
fn spf_json(spf: &SpfStatus, detail: Option<&super::mail::SpfDetail>) -> serde_json::Value {
    let base = match spf {
        SpfStatus::Missing => serde_json::json!({"status": "missing"}),
        SpfStatus::Found(record) => serde_json::json!({"status": "found", "record": record}),
        SpfStatus::Multiple(count) => serde_json::json!({"status": "multiple", "count": count}),
        SpfStatus::Unavailable(error) => {
            serde_json::json!({"status": "unavailable", "error": error})
        }
    };
    match detail {
        Some(d) => {
            let mut value = base;
            value["all"] = serde_json::json!(d.all.map(|q| q.to_string()));
            value["lookup_terms"] = serde_json::json!(d.lookup_terms);
            value["issues"] = serde_json::json!(d.issues);
            value
        }
        None => base,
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

#[cfg(feature = "native")]
fn caa_json(caa: &CaaStatus) -> serde_json::Value {
    match caa {
        CaaStatus::Missing => serde_json::json!({"status": "missing"}),
        CaaStatus::Found { at, records } => serde_json::json!({
            "status": "found",
            "at": at,
            "records": records.iter().map(|r| serde_json::json!({
                "flags": r.flags,
                "tag": r.tag,
                "value": r.value,
            })).collect::<Vec<_>>(),
        }),
        CaaStatus::Unavailable(error) => {
            serde_json::json!({"status": "unavailable", "error": error})
        }
    }
}

#[cfg(feature = "native")]
fn txt_json(status: &TxtStatus) -> serde_json::Value {
    match status {
        TxtStatus::Missing => serde_json::json!({"status": "missing"}),
        TxtStatus::Found(record) => serde_json::json!({"status": "found", "record": record}),
        TxtStatus::Invalid(reason) => serde_json::json!({"status": "invalid", "reason": reason}),
        TxtStatus::Unavailable(error) => {
            serde_json::json!({"status": "unavailable", "error": error})
        }
    }
}

#[cfg(all(test, feature = "native"))]
mod tests {
    use super::*;
    use crate::dns::audit::{DmarcRecord, DomainAudit};
    use crate::dns::mail::{analyse_spf, DkimKey};
    use crate::dns::smtp::SmtpOutcome;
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
            spf_detail: Some(analyse_spf("v=spf1 -all")),
            dmarc: DmarcStatus::Found(DmarcRecord {
                record: "v=DMARC1; p=reject".to_string(),
                policy: "reject".to_string(),
                subdomain_policy: None,
                rua: Some("mailto:d@example.com".to_string()),
            }),
            caa: CaaStatus::Missing,
            dkim: DkimStatus {
                selectors_checked: 2,
                found: vec![DkimKey {
                    selector: "google".to_string(),
                    key_type: "rsa".to_string(),
                    revoked: false,
                }],
                errors: Vec::new(),
            },
            mta_sts: TxtStatus::Missing,
            mta_sts_policy: None,
            tls_rpt: TxtStatus::Missing,
            smtp: Some(vec![SmtpProbe {
                host: "mail.example.com".to_string(),
                preference: 10,
                outcome: SmtpOutcome::NoStarttls,
            }]),
            rdap: None,
        }
    }

    /// The value of `column` in a row's CSV cells, looked up by name.
    fn cell(row: &BulkRow, column_name: &str) -> String {
        csv_cells(row)[column(column_name)].clone()
    }

    fn ok_row(audit: DomainAudit) -> BulkRow {
        BulkRow {
            input: audit.domain.clone(),
            result: Ok(audit),
        }
    }

    #[test]
    fn csv_rows_match_the_header_width_for_ok_and_invalid_rows() {
        let rows = vec![
            ok_row(sample_audit()),
            BulkRow {
                input: "not a domain".to_string(),
                result: Err("expected a domain name with at least one dot".to_string()),
            },
        ];
        assert_eq!(csv_cells(&rows[0]).len(), CSV_COLUMNS.len());
        assert_eq!(csv_cells(&rows[1]).len(), CSV_COLUMNS.len());
        let csv = to_csv(&rows);
        assert_eq!(csv.lines().count(), 3, "header + two rows");
    }

    #[test]
    fn csv_carries_each_check_in_its_own_column() {
        let row = ok_row(sample_audit());
        assert_eq!(cell(&row, "spf_all"), "fail (-all)");
        assert_eq!(cell(&row, "dkim_status"), "found");
        assert_eq!(cell(&row, "dkim_selectors"), "google(rsa)");
        assert_eq!(cell(&row, "caa_status"), "missing");
        assert_eq!(cell(&row, "mta_sts_dns"), "missing");
        assert_eq!(cell(&row, "smtp_starttls"), "mail.example.com:no_starttls");
        assert_eq!(cell(&row, "status"), "ok");
    }

    #[test]
    fn csv_separates_missing_from_unavailable_and_reports_lookup_errors_separately() {
        let mut audit = sample_audit();
        audit.spf = SpfStatus::Missing;
        audit.spf_detail = None;
        audit.dmarc = DmarcStatus::Unavailable("DNS: query timed out".to_string());
        audit
            .dns
            .errors
            .push(("MX", "DNS: query timed out".to_string()));
        audit.caa = CaaStatus::Unavailable("DNS: query timed out".to_string());
        let row = ok_row(audit);
        assert_eq!(cell(&row, "status"), "lookup_error");
        assert_eq!(cell(&row, "spf_status"), "missing");
        assert_eq!(cell(&row, "dmarc_status"), "unavailable");
        assert_eq!(cell(&row, "caa_status"), "unavailable");
        assert_eq!(
            cell(&row, "lookup_errors"),
            "MX: DNS: query timed out; DMARC: DNS: query timed out; CAA: DNS: query timed out"
        );
    }

    #[test]
    fn smtp_skipped_and_unreachable_are_distinct_from_failures() {
        let mut audit = sample_audit();
        audit.smtp = None;
        assert_eq!(cell(&ok_row(audit.clone()), "smtp_starttls"), "skipped");
        audit.smtp = Some(vec![SmtpProbe {
            host: "mx.example.com".to_string(),
            preference: 10,
            outcome: SmtpOutcome::Unreachable("connect to port 25 timed out".to_string()),
        }]);
        let row = ok_row(audit);
        assert_eq!(cell(&row, "smtp_starttls"), "mx.example.com:unreachable");
        // An unreachable port 25 is a fact about the probe's network, so it is not a note.
        assert!(!cell(&row, "notes").contains("port 25"));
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

    #[test]
    fn json_keeps_full_detail_and_marks_invalid_input() {
        let rows = vec![
            ok_row(sample_audit()),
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
        assert_eq!(arr[0]["spf"]["all"], "-");
        assert_eq!(arr[0]["dkim"]["found"][0]["selector"], "google");
        assert_eq!(arr[0]["smtp"][0]["outcome"], "no_starttls");
        assert_eq!(arr[1]["status"], "invalid_input");
        assert!(arr[1]["domain"].is_null());
    }
}
