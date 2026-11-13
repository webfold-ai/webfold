//! Offline analysis of two inputs a reviewer already has: DMARC aggregate reports (RFC 7489 Appendix
//! C, the XML that receivers send to `rua=`) and the raw headers of an email. Both are pure text
//! parsers and make no network calls.
//!
//! The XML reader is a tag scanner for the aggregate schema, not a general XML parser. It reads
//! uncompressed `<feedback>` documents. Gzip and zip attachments must be extracted first.

/// One `<record>` from an aggregate report, after the receiver's policy evaluation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AggregateRow {
    pub source_ip: String,
    pub count: u64,
    /// `none`, `quarantine` or `reject`, as the receiver applied it.
    pub disposition: String,
    /// The DMARC-aligned DKIM result: `pass` or `fail`.
    pub dkim: String,
    /// The DMARC-aligned SPF result: `pass` or `fail`.
    pub spf: String,
    pub header_from: String,
}

impl AggregateRow {
    /// DMARC passes when either aligned mechanism passes (RFC 7489 §4.2).
    pub fn dmarc_pass(&self) -> bool {
        self.dkim == "pass" || self.spf == "pass"
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AggregateSummary {
    pub reporter: Option<String>,
    pub report_id: Option<String>,
    pub domain: Option<String>,
    pub rows: Vec<AggregateRow>,
    pub messages: u64,
    pub dmarc_pass: u64,
    pub dmarc_fail: u64,
}

/// The text between `<name>` and `</name>` in `xml`, trimmed. `None` when the element is absent.
fn element<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let start = xml.find(&open)? + open.len();
    let end = start + xml[start..].find(&close)?;
    Some(xml[start..end].trim())
}

/// Every `<record>...</record>` block, in document order.
fn record_blocks(xml: &str) -> Vec<&str> {
    let mut blocks = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<record>") {
        let body_start = start + "<record>".len();
        match rest[body_start..].find("</record>") {
            Some(end) => {
                blocks.push(&rest[body_start..body_start + end]);
                rest = &rest[body_start + end + "</record>".len()..];
            }
            None => break,
        }
    }
    blocks
}

fn parse_row(block: &str) -> Result<AggregateRow, String> {
    let evaluated =
        element(block, "policy_evaluated").ok_or("record has no <policy_evaluated> element")?;
    let count = element(block, "count")
        .ok_or("record has no <count>")?
        .parse::<u64>()
        .map_err(|_| "record <count> is not a number".to_string())?;
    Ok(AggregateRow {
        source_ip: element(block, "source_ip").unwrap_or("").to_string(),
        count,
        disposition: element(evaluated, "disposition").unwrap_or("").to_string(),
        dkim: element(evaluated, "dkim").unwrap_or("").to_string(),
        spf: element(evaluated, "spf").unwrap_or("").to_string(),
        header_from: element(block, "header_from").unwrap_or("").to_string(),
    })
}

/// Reads a DMARC aggregate report. The reporter, report id and published domain come from the
/// report metadata, and each record becomes one row with its counts.
pub fn parse_dmarc_aggregate(xml: &str) -> Result<AggregateSummary, String> {
    if !xml.contains("<feedback") {
        return Err("not a DMARC aggregate report: no <feedback> element".to_string());
    }
    let blocks = record_blocks(xml);
    if blocks.is_empty() {
        return Err("aggregate report contains no <record> elements".to_string());
    }
    let rows = blocks
        .iter()
        .map(|b| parse_row(b))
        .collect::<Result<Vec<_>, _>>()?;

    let mut messages = 0u64;
    let mut dmarc_pass = 0u64;
    let mut dmarc_fail = 0u64;
    for row in &rows {
        messages += row.count;
        if row.dmarc_pass() {
            dmarc_pass += row.count;
        } else {
            dmarc_fail += row.count;
        }
    }
    let metadata = element(xml, "report_metadata").unwrap_or("");
    Ok(AggregateSummary {
        reporter: element(metadata, "org_name").map(str::to_string),
        report_id: element(metadata, "report_id").map(str::to_string),
        domain: element(xml, "domain").map(str::to_string),
        rows,
        messages,
        dmarc_pass,
        dmarc_fail,
    })
}

// ── Email headers ───────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DkimSignature {
    /// `d=`: the signing domain.
    pub domain: String,
    /// `s=`: the selector.
    pub selector: String,
    /// `a=`: the algorithm, such as `rsa-sha256`.
    pub algorithm: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeaderReport {
    pub from: Option<String>,
    pub reply_to: Option<String>,
    pub subject: Option<String>,
    pub date: Option<String>,
    pub message_id: Option<String>,
    /// Each Received header, unfolded, in the order the message carries them (newest first).
    pub received: Vec<String>,
    /// Results from the receiving server's Authentication-Results header, keyed by mechanism.
    pub spf: Option<String>,
    pub dkim: Option<String>,
    pub dmarc: Option<String>,
    pub dkim_signatures: Vec<DkimSignature>,
    pub findings: Vec<String>,
}

/// Splits a raw message into its header block, unfolded into `(name, value)` pairs. Folded lines
/// (starting with a space or tab) continue the previous header.
fn header_pairs(raw: &str) -> Vec<(String, String)> {
    let block = raw
        .split_once("\r\n\r\n")
        .or_else(|| raw.split_once("\n\n"))
        .map_or(raw, |(head, _)| head);
    let mut pairs: Vec<(String, String)> = Vec::new();
    for line in block.lines() {
        if line.starts_with(' ') || line.starts_with('\t') {
            if let Some((_, value)) = pairs.last_mut() {
                value.push(' ');
                value.push_str(line.trim());
            }
        } else if let Some((name, value)) = line.split_once(':') {
            pairs.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
        }
    }
    pairs
}

/// The `key=value` result for `mechanism` in an Authentication-Results or Received-SPF value.
fn mechanism_result(value: &str, mechanism: &str) -> Option<String> {
    value.split(';').find_map(|part| {
        let part = part.trim();
        let rest = part.strip_prefix(mechanism)?.strip_prefix('=')?;
        rest.split_whitespace().next().map(str::to_string)
    })
}

fn dkim_signature(value: &str) -> DkimSignature {
    let tag = |name: &str| {
        value.split(';').find_map(|part| {
            let (k, v) = part.trim().split_once('=')?;
            k.trim()
                .eq_ignore_ascii_case(name)
                .then(|| v.trim().to_string())
        })
    };
    DkimSignature {
        domain: tag("d").unwrap_or_default(),
        selector: tag("s").unwrap_or_default(),
        algorithm: tag("a").unwrap_or_default(),
    }
}

/// Reads the headers of a raw email and reports what the receiving server recorded about it.
pub fn analyse_headers(raw: &str) -> HeaderReport {
    let pairs = header_pairs(raw);
    let first = |name: &str| {
        pairs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
    };
    let all = |name: &str| -> Vec<String> {
        pairs
            .iter()
            .filter(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
            .collect()
    };

    let mut report = HeaderReport {
        from: first("from"),
        reply_to: first("reply-to"),
        subject: first("subject"),
        date: first("date"),
        message_id: first("message-id"),
        received: all("received"),
        dkim_signatures: all("dkim-signature")
            .iter()
            .map(|v| dkim_signature(v))
            .collect(),
        ..HeaderReport::default()
    };

    // Authentication-Results can repeat (one per hop). The receiver that checked the message is the
    // first one, which is the one this report should describe.
    if let Some(ar) = first("authentication-results") {
        report.spf = mechanism_result(&ar, "spf");
        report.dkim = mechanism_result(&ar, "dkim");
        report.dmarc = mechanism_result(&ar, "dmarc");
    } else if let Some(rspf) = first("received-spf") {
        report.spf = rspf.split_whitespace().next().map(str::to_ascii_lowercase);
    }

    if report.from.is_none() {
        report.findings.push("no From header".to_string());
    }
    if report.date.is_none() {
        report.findings.push("no Date header".to_string());
    }
    if report.message_id.is_none() {
        report.findings.push("no Message-ID header".to_string());
    }
    if first("authentication-results").is_none() && first("received-spf").is_none() {
        report.findings.push(
            "no Authentication-Results or Received-SPF header; the receiver recorded no checks"
                .to_string(),
        );
    }
    for (label, result) in [
        ("SPF", &report.spf),
        ("DKIM", &report.dkim),
        ("DMARC", &report.dmarc),
    ] {
        if let Some(r) = result {
            if r == "fail" || r == "permerror" || r == "temperror" {
                report.findings.push(format!("{label} result is {r}"));
            }
        }
    }
    if report.dkim_signatures.is_empty() {
        report
            .findings
            .push("message is not DKIM-signed".to_string());
    }
    if let (Some(from), Some(reply_to)) = (&report.from, &report.reply_to) {
        let domain = |s: &str| {
            s.rsplit_once('@')
                .map(|(_, d)| d.trim_end_matches('>').to_ascii_lowercase())
        };
        if let (Some(a), Some(b)) = (domain(from), domain(reply_to)) {
            if a != b {
                report
                    .findings
                    .push(format!("Reply-To domain {b} differs from From domain {a}"));
            }
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    const AGGREGATE: &str = r#"<?xml version="1.0"?>
<feedback>
  <report_metadata>
    <org_name>mailer.example.test</org_name>
    <report_id>abc-123</report_id>
  </report_metadata>
  <policy_published>
    <domain>example.test</domain>
    <p>reject</p>
  </policy_published>
  <record>
    <row>
      <source_ip>192.0.2.10</source_ip>
      <count>40</count>
      <policy_evaluated>
        <disposition>none</disposition>
        <dkim>pass</dkim>
        <spf>pass</spf>
      </policy_evaluated>
    </row>
    <identifiers><header_from>example.test</header_from></identifiers>
  </record>
  <record>
    <row>
      <source_ip>198.51.100.7</source_ip>
      <count>5</count>
      <policy_evaluated>
        <disposition>reject</disposition>
        <dkim>fail</dkim>
        <spf>fail</spf>
      </policy_evaluated>
    </row>
    <identifiers><header_from>example.test</header_from></identifiers>
  </record>
</feedback>"#;

    #[test]
    fn aggregate_report_totals_messages_and_splits_pass_and_fail() {
        let s = parse_dmarc_aggregate(AGGREGATE).unwrap();
        assert_eq!(s.reporter.as_deref(), Some("mailer.example.test"));
        assert_eq!(s.report_id.as_deref(), Some("abc-123"));
        assert_eq!(s.domain.as_deref(), Some("example.test"));
        assert_eq!(s.rows.len(), 2);
        assert_eq!(s.rows[0].source_ip, "192.0.2.10");
        assert_eq!(s.rows[1].disposition, "reject");
        assert_eq!((s.messages, s.dmarc_pass, s.dmarc_fail), (45, 40, 5));
    }

    #[test]
    fn aggregate_report_rejects_non_reports_and_bad_counts() {
        assert!(parse_dmarc_aggregate("<html></html>").is_err());
        assert!(parse_dmarc_aggregate("<feedback></feedback>").is_err());
        let bad = AGGREGATE.replace("<count>5</count>", "<count>five</count>");
        assert!(parse_dmarc_aggregate(&bad).is_err());
    }

    // Folded continuation lines must begin with a real space. A Rust `\` line continuation would
    // strip it, so each physical line is written out in full.
    const MESSAGE: &str = concat!(
        "Return-Path: <bounce@example.test>\r\n",
        "Received: from mx.example.test (mx.example.test [192.0.2.50])\r\n",
        " by mx2.receiver.test with ESMTPS; Tue, 10 Nov 2026 02:00:00 +0000\r\n",
        "Received: from sender.example.test (sender.example.test [192.0.2.10])\r\n",
        " by mx.example.test; Tue, 10 Nov 2026 01:59:58 +0000\r\n",
        "Authentication-Results: mx2.receiver.test; spf=pass smtp.mailfrom=example.test;\r\n",
        " dkim=fail header.d=example.test; dmarc=fail header.from=example.test\r\n",
        "DKIM-Signature: v=1; a=rsa-sha256; d=example.test; s=google; h=from:to;\r\n",
        "From: Billing <billing@example.test>\r\n",
        "Reply-To: help@other.test\r\n",
        "To: customer@receiver.test\r\n",
        "Subject: Your invoice\r\n",
        "Date: Tue, 10 Nov 2026 01:59:57 +0000\r\n",
        "Message-ID: <abc@example.test>\r\n",
        "\r\n",
        "Body text here.\r\n",
    );

    #[test]
    fn header_analysis_extracts_results_signatures_and_hops() {
        let r = analyse_headers(MESSAGE);
        assert_eq!(r.received.len(), 2);
        assert!(
            r.received[0].contains("mx2.receiver.test"),
            "folded header unfolded"
        );
        assert_eq!(r.spf.as_deref(), Some("pass"));
        assert_eq!(r.dkim.as_deref(), Some("fail"));
        assert_eq!(r.dmarc.as_deref(), Some("fail"));
        assert_eq!(r.dkim_signatures[0].domain, "example.test");
        assert_eq!(r.dkim_signatures[0].selector, "google");
        assert_eq!(r.dkim_signatures[0].algorithm, "rsa-sha256");
        assert_eq!(r.subject.as_deref(), Some("Your invoice"));
    }

    #[test]
    fn header_analysis_reports_failures_and_mismatched_reply_to() {
        let r = analyse_headers(MESSAGE);
        assert!(r.findings.iter().any(|f| f == "DKIM result is fail"));
        assert!(r.findings.iter().any(|f| f == "DMARC result is fail"));
        assert!(r
            .findings
            .iter()
            .any(|f| f.contains("Reply-To domain other.test")));
    }

    #[test]
    fn dmarc_passes_when_either_aligned_mechanism_passes() {
        let row = |dkim: &str, spf: &str| AggregateRow {
            source_ip: "192.0.2.1".to_string(),
            count: 1,
            disposition: "none".to_string(),
            dkim: dkim.to_string(),
            spf: spf.to_string(),
            header_from: "example.test".to_string(),
        };
        assert!(
            row("pass", "fail").dmarc_pass(),
            "DKIM alignment alone is enough"
        );
        assert!(
            row("fail", "pass").dmarc_pass(),
            "SPF alignment alone is enough"
        );
        assert!(row("pass", "pass").dmarc_pass());
        assert!(!row("fail", "fail").dmarc_pass());
    }

    #[test]
    fn header_analysis_flags_a_message_nobody_checked() {
        let r = analyse_headers("From: a@example.test\r\n\r\nhi");
        assert!(r.findings.iter().any(|f| f.contains("recorded no checks")));
        assert!(r.findings.iter().any(|f| f == "message is not DKIM-signed"));
    }
}
