//! Server access-log analysis for SEO (`webfold seo-logs`).
//!
//! Apache and Nginx combined or common log lines are parsed ([`parse`]), each request's user
//! agent is classified ([`bots`]), optionally verified against published IP ranges the user supplies
//! ([`verify`]), aggregated ([`report`]), and optionally joined with an audit report
//! ([`audit_join`]). [`render`] prints the result. Nothing here touches the network.

pub mod audit_join;
pub mod bots;
pub mod parse;
pub mod render;
pub mod report;
pub mod verify;

use audit_join::AuditSnapshot;
use parse::Tally;
use report::{Aggregator, Report, ReportOptions};
use std::io::{self, Read};

/// The result of one analysis run.
#[derive(Debug, Clone, PartialEq)]
pub struct Analysis {
    pub report: Report,
    pub tally: Tally,
}

/// Analyse one or more log inputs as one run. Each input may be plain text or gzip. An I/O or
/// decompression error on any input fails the run; malformed lines do not.
pub fn analyse_inputs<R: Read>(
    inputs: Vec<R>,
    opts: ReportOptions,
    audit: Option<&AuditSnapshot>,
) -> io::Result<Analysis> {
    let mut aggregator = Aggregator::new(opts);
    let mut tally = Tally::default();
    for input in inputs {
        parse::ingest_reader(input, &mut tally, &mut |record| aggregator.add(&record))?;
    }
    let report = aggregator.finish(&tally, audit);
    Ok(Analysis { report, tally })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const GOOGLE: &str = "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)";

    fn sample_log() -> String {
        let mut s = String::new();
        s.push_str(&format!(
            "66.249.66.1 - - [10/Oct/2026:09:00:01 +0000] \"GET / HTTP/1.1\" 200 512 \"-\" \"{GOOGLE}\"\n"
        ));
        s.push_str(&format!(
            "66.249.66.1 - - [10/Oct/2026:09:00:02 +0000] \"GET /about HTTP/1.1\" 200 900 \"-\" \"{GOOGLE}\"\n"
        ));
        s.push_str(&format!(
            "66.249.66.2 - - [10/Oct/2026:09:00:03 +0000] \"GET /old-page HTTP/1.1\" 404 0 \"-\" \"{GOOGLE}\"\n"
        ));
        s.push_str(&format!(
            "66.249.66.2 - - [10/Oct/2026:09:00:04 +0000] \"GET /old-page HTTP/1.1\" 404 0 \"-\" \"{GOOGLE}\"\n"
        ));
        s.push_str(
            "10.0.0.5 - - [10/Oct/2026:09:05:00 +0000] \"GET /about HTTP/1.1\" 200 900 \"https://ex.test/\" \"Mozilla/5.0 (X11; Linux) Firefox/121.0\"\n",
        );
        s.push_str("garbage line\n");
        s
    }

    fn audit_snapshot() -> AuditSnapshot {
        let doc = serde_json::json!({
            "url": "https://ex.test/",
            "pages": [
                {"url": "https://ex.test/", "status": 200},
                {"url": "https://ex.test/about", "status": 200},
                {"url": "https://ex.test/contact", "status": 200}
            ],
            "findings": [
                {"category": "meta", "code": "CORE_TITLE_LENGTH", "severity": "Warn",
                 "message": "m", "url": "https://ex.test/about", "penalized": true}
            ],
            "sitemap_urls": 3
        });
        audit_join::parse_audit(&doc).expect("audit fixture")
    }

    #[test]
    fn plain_log_runs_end_to_end_with_the_join() {
        let mut ranges = verify::RangeSet::default();
        ranges.insert(
            "googlebot",
            verify::parse_range_file(r#"{"prefixes":[{"ipv4Prefix":"66.249.64.0/19"}]}"#).unwrap(),
        );
        let opts = ReportOptions {
            top: 10,
            verify: true,
            ranges,
        };
        let log = sample_log().into_bytes();
        let analysis =
            analyse_inputs(vec![log.as_slice()], opts, Some(&audit_snapshot())).expect("runs");
        assert_eq!(analysis.tally.parsed, 5);
        assert_eq!(analysis.tally.malformed, 1);
        let googlebot = analysis
            .report
            .bots
            .iter()
            .find(|b| b.name == "Googlebot")
            .expect("googlebot row");
        assert_eq!(googlebot.requests, 4);
        assert_eq!(googlebot.verdicts, vec![("verified", 4)]);
        let join = analysis.report.audit.expect("join present");
        assert_eq!(
            join.crawled_not_audited_total, 1,
            "/old-page is not audited"
        );
        assert_eq!(join.crawled_not_audited[0].path, "/old-page");
        assert_eq!(join.audited_not_crawled, vec!["/contact"]);
        assert_eq!(
            join.audited_with_findings_crawled.len(),
            1,
            "/about has a warning and a crawler hit"
        );
        assert_eq!(join.non_200_crawled[0].path, "/old-page");
    }

    #[test]
    fn gzip_and_plain_inputs_count_together() {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(sample_log().as_bytes()).unwrap();
        let gz = encoder.finish().unwrap();
        let plain = sample_log().into_bytes();
        let inputs: Vec<Box<dyn Read + '_>> =
            vec![Box::new(gz.as_slice()), Box::new(plain.as_slice())];
        let analysis = analyse_inputs(inputs, ReportOptions::new(), None).unwrap();
        assert_eq!(analysis.tally.parsed, 10);
        assert!(analysis.report.audit.is_none());
        assert_eq!(analysis.report.totals.requests, 10);
    }

    #[test]
    fn a_corrupt_input_fails_the_run() {
        let bad: Vec<&[u8]> = vec![&[0x1f_u8, 0x8b, 0x08, 0x00, 0xff, 0xff, 0xff][..]];
        assert!(analyse_inputs(bad, ReportOptions::new(), None).is_err());
    }

    #[test]
    fn the_rendered_text_has_every_section() {
        let analysis = analyse_inputs(
            vec![sample_log().into_bytes().as_slice()],
            ReportOptions {
                top: 10,
                ..ReportOptions::new()
            },
            Some(&audit_snapshot()),
        )
        .unwrap();
        let text = render::text(&analysis.report);
        for needle in [
            "Server log analysis",
            "Lines read: 6",
            "Googlebot",
            "Most crawled URLs",
            "URLs with 4xx or 5xx for crawlers",
            "Crawl by day",
            "Path segments",
            "Join with the audit report",
            "Crawled by search or AI bots but not audited",
        ] {
            assert!(text.contains(needle), "missing {needle:?} in:\n{text}");
        }
        let json: serde_json::Value =
            serde_json::from_str(&render::json(&analysis.report)).unwrap();
        assert_eq!(json["totals"]["parsed"], 5);
        assert!(json["audit"]["non_200_crawled"].is_array());
        let csv = render::csv(&analysis.report);
        assert!(csv.starts_with("section,key,requests,bytes,detail\n"));
        assert!(csv.contains("not_crawled,/contact"));
    }

    #[test]
    fn empty_input_produces_an_empty_report() {
        let empty: Vec<&[u8]> = vec![&b""[..]];
        let analysis = analyse_inputs(empty, ReportOptions::new(), None).unwrap();
        assert_eq!(analysis.tally.lines, 0);
        assert!(analysis.report.bots.is_empty());
        assert!(render::text(&analysis.report).contains("no dated requests"));
    }
}
