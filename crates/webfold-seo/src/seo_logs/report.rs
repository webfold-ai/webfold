//! Aggregates over parsed records: per class, per bot, per URL, per day and hour, per path
//! segment, and request timings. [`Aggregator::add`] runs once per record; [`Aggregator::finish`]
//! sorts and trims everything into a [`Report`].
//!
//! "Crawler" means any class except people. Crawler-only views (URLs, errors, days, hours,
//! segments, timings) use crawler requests; the class and bot tables cover everything.

use super::audit_join::{self, AuditJoin, AuditSnapshot};
use super::bots::{self, Class};
use super::parse::{LogRecord, Tally};
use super::verify;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Options for one analysis.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReportOptions {
    /// Rows kept in each ranked list.
    pub top: usize,
    /// Verify each crawler request's client IP (`--verify-bots`). Without a range file for a
    /// crawler, its requests are "not verifiable".
    pub verify: bool,
    /// Published ranges per crawler name, from `--bot-ranges`.
    pub ranges: verify::RangeSet,
}

impl ReportOptions {
    /// Options with the default list length and verification off.
    pub fn new() -> Self {
        Self {
            top: 20,
            ..Self::default()
        }
    }
}

/// Everything one crawler did to one path.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathHits {
    pub path: String,
    pub hits: u64,
    pub bytes: u64,
    pub statuses: BTreeMap<u16, u64>,
    pub bots: BTreeSet<&'static str>,
}

impl PathHits {
    /// Hits whose status is 400 or above.
    pub fn error_hits(&self) -> u64 {
        self.statuses
            .iter()
            .filter(|(s, _)| **s >= 400)
            .map(|(_, n)| n)
            .sum()
    }
}

#[derive(Debug, Clone, Default)]
struct ClassAgg {
    requests: u64,
    bytes: u64,
    urls: HashSet<String>,
}

#[derive(Debug, Clone, Default)]
struct BotAgg {
    requests: u64,
    bytes: u64,
    urls: HashSet<String>,
    statuses: BTreeMap<u16, u64>,
    verdicts: BTreeMap<&'static str, u64>,
}

#[derive(Debug, Clone, Copy, Default)]
struct TimeAgg {
    count: u64,
    total: f64,
    max: f64,
}

/// Streaming aggregate. Feed it every record, then call [`Aggregator::finish`].
#[derive(Debug, Default)]
pub struct Aggregator {
    opts: ReportOptions,
    requests: u64,
    bytes: u64,
    crawler_requests: u64,
    period: Option<(String, String)>,
    classes: BTreeMap<Class, ClassAgg>,
    bots: BTreeMap<(Class, &'static str), BotAgg>,
    paths: HashMap<String, PathHits>,
    days: BTreeMap<String, u64>,
    hours: [u64; 24],
    segments: HashMap<String, u64>,
    timing: HashMap<String, TimeAgg>,
}

/// The first path component, or `(root)` for `/`.
pub fn path_segment(path: &str) -> String {
    let first = path.trim_start_matches('/').split('/').next().unwrap_or("");
    if first.is_empty() {
        "(root)".to_string()
    } else {
        first.to_string()
    }
}

impl Aggregator {
    pub fn new(opts: ReportOptions) -> Self {
        Self {
            opts,
            ..Self::default()
        }
    }

    /// Count one record.
    pub fn add(&mut self, rec: &LogRecord) {
        self.requests += 1;
        self.bytes += rec.bytes;
        let period = self
            .period
            .get_or_insert_with(|| (rec.day.clone(), rec.day.clone()));
        if rec.day < period.0 {
            period.0.clone_from(&rec.day);
        }
        if rec.day > period.1 {
            period.1.clone_from(&rec.day);
        }

        let id = bots::classify(&rec.user_agent);
        let class = self.classes.entry(id.class).or_default();
        class.requests += 1;
        class.bytes += rec.bytes;
        if !class.urls.contains(&rec.path) {
            class.urls.insert(rec.path.clone());
        }

        let bot = self.bots.entry((id.class, id.name)).or_default();
        bot.requests += 1;
        bot.bytes += rec.bytes;
        if !bot.urls.contains(&rec.path) {
            bot.urls.insert(rec.path.clone());
        }
        *bot.statuses.entry(rec.status).or_insert(0) += 1;
        if self.opts.verify {
            let label = verify::verify(&id, &rec.ip, &self.opts.ranges).label();
            *bot.verdicts.entry(label).or_insert(0) += 1;
        }

        if !id.class.is_crawler() {
            return;
        }
        self.crawler_requests += 1;
        *self.days.entry(rec.day.clone()).or_insert(0) += 1;
        if let Some(slot) = self.hours.get_mut(usize::from(rec.hour)) {
            *slot += 1;
        }
        *self.segments.entry(path_segment(&rec.path)).or_insert(0) += 1;
        let hits = self.paths.entry(rec.path.clone()).or_default();
        if hits.path.is_empty() {
            hits.path.clone_from(&rec.path);
        }
        hits.hits += 1;
        hits.bytes += rec.bytes;
        *hits.statuses.entry(rec.status).or_insert(0) += 1;
        hits.bots.insert(id.name);
        if let Some(secs) = rec.request_secs {
            let t = self.timing.entry(rec.path.clone()).or_default();
            t.count += 1;
            t.total += secs;
            if secs > t.max {
                t.max = secs;
            }
        }
    }

    /// Sort and trim everything. `audit`, when given, adds the join with the audit report.
    pub fn finish(self, tally: &Tally, audit: Option<&AuditSnapshot>) -> Report {
        let top = self.opts.top;
        let mut classes: Vec<ClassRow> = Class::ALL
            .iter()
            .map(|class| {
                let agg = self.classes.get(class).cloned().unwrap_or_default();
                ClassRow {
                    class: *class,
                    requests: agg.requests,
                    bytes: agg.bytes,
                    distinct_urls: agg.urls.len() as u64,
                }
            })
            .collect();
        classes.sort_by_key(|row| std::cmp::Reverse(row.requests));

        let mut bot_rows: Vec<BotRow> = self
            .bots
            .iter()
            .map(|((class, name), agg)| BotRow {
                class: *class,
                name: *name,
                requests: agg.requests,
                bytes: agg.bytes,
                distinct_urls: agg.urls.len() as u64,
                statuses: agg.statuses.iter().map(|(s, n)| (*s, *n)).collect(),
                verdicts: agg.verdicts.iter().map(|(v, n)| (*v, *n)).collect(),
            })
            .collect();
        bot_rows.sort_by(|a, b| b.requests.cmp(&a.requests).then(a.name.cmp(b.name)));

        let mut paths: Vec<&PathHits> = self.paths.values().collect();
        paths.sort_by(|a, b| b.hits.cmp(&a.hits).then(a.path.cmp(&b.path)));
        let top_urls: Vec<UrlRow> = paths.iter().take(top).map(|p| url_row(p)).collect();

        let mut error_paths: Vec<&PathHits> = paths
            .iter()
            .copied()
            .filter(|p| p.error_hits() > 0)
            .collect();
        error_paths.sort_by(|a, b| {
            b.error_hits()
                .cmp(&a.error_hits())
                .then(a.path.cmp(&b.path))
        });
        let crawler_errors: Vec<UrlRow> =
            error_paths.iter().take(top).map(|p| url_row(p)).collect();

        let mut slowest: Vec<SlowRow> = self
            .timing
            .iter()
            .filter(|(_, t)| t.count > 0)
            .map(|(path, t)| SlowRow {
                path: path.clone(),
                timed: t.count,
                mean_secs: t.total / t.count as f64,
                max_secs: t.max,
            })
            .collect();
        slowest.sort_by(|a, b| {
            b.mean_secs
                .total_cmp(&a.mean_secs)
                .then(a.path.cmp(&b.path))
        });
        slowest.truncate(top);

        let mut segments: Vec<(String, u64)> = self.segments.into_iter().collect();
        segments.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        segments.truncate(top);

        let audit = audit.map(|snapshot| {
            let crawled: Vec<PathHits> = self.paths.values().cloned().collect();
            audit_join::join(snapshot, &crawled, top)
        });

        Report {
            totals: Totals {
                lines: tally.lines,
                parsed: tally.parsed,
                malformed: tally.malformed,
                oversize: tally.oversize,
                truncated: tally.truncated,
                requests: self.requests,
                bytes: self.bytes,
                crawler_requests: self.crawler_requests,
                first_day: self.period.as_ref().map(|p| p.0.clone()),
                last_day: self.period.as_ref().map(|p| p.1.clone()),
                verified_checks: self.opts.verify,
            },
            classes,
            bots: bot_rows,
            top_urls,
            crawler_errors,
            by_day: self.days.into_iter().collect(),
            by_hour: self.hours,
            segments,
            slowest,
            audit,
        }
    }
}

fn url_row(p: &PathHits) -> UrlRow {
    UrlRow {
        path: p.path.clone(),
        hits: p.hits,
        bytes: p.bytes,
        error_hits: p.error_hits(),
        bots: p.bots.iter().copied().collect(),
        statuses: p.statuses.iter().map(|(s, n)| (*s, *n)).collect(),
    }
}

/// Request totals for the whole input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Totals {
    pub lines: u64,
    pub parsed: u64,
    pub malformed: u64,
    pub oversize: u64,
    pub truncated: bool,
    pub requests: u64,
    pub bytes: u64,
    pub crawler_requests: u64,
    /// Earliest and latest local date in the input, `YYYY-MM-DD`.
    pub first_day: Option<String>,
    pub last_day: Option<String>,
    /// True when `--verify-bots` was on, so the verdict counts are meaningful.
    pub verified_checks: bool,
}

/// One row of the class table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassRow {
    pub class: Class,
    pub requests: u64,
    pub bytes: u64,
    pub distinct_urls: u64,
}

/// One row of the bot table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotRow {
    pub class: Class,
    pub name: &'static str,
    pub requests: u64,
    pub bytes: u64,
    pub distinct_urls: u64,
    /// Status code and count, ascending by code.
    pub statuses: Vec<(u16, u64)>,
    /// Verdict label and count. Empty unless verification was on.
    pub verdicts: Vec<(&'static str, u64)>,
}

/// One URL in a ranked list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrlRow {
    pub path: String,
    pub hits: u64,
    pub bytes: u64,
    /// Hits with a 4xx or 5xx status.
    pub error_hits: u64,
    pub bots: Vec<&'static str>,
    pub statuses: Vec<(u16, u64)>,
}

/// One path in the timing table.
#[derive(Debug, Clone, PartialEq)]
pub struct SlowRow {
    pub path: String,
    /// Crawler requests on this path that carried a request time.
    pub timed: u64,
    pub mean_secs: f64,
    pub max_secs: f64,
}

/// Everything the renderers need.
#[derive(Debug, Clone, PartialEq)]
pub struct Report {
    pub totals: Totals,
    pub classes: Vec<ClassRow>,
    pub bots: Vec<BotRow>,
    pub top_urls: Vec<UrlRow>,
    /// Paths with at least one 4xx or 5xx crawler hit, most errors first.
    pub crawler_errors: Vec<UrlRow>,
    pub by_day: Vec<(String, u64)>,
    pub by_hour: [u64; 24],
    pub segments: Vec<(String, u64)>,
    pub slowest: Vec<SlowRow>,
    pub audit: Option<AuditJoin>,
}

#[cfg(test)]
mod tests {
    use super::super::parse::parse_line;
    use super::*;

    const GOOGLE: &str = "Mozilla/5.0 (compatible; Googlebot/2.1; +http://www.google.com/bot.html)";

    fn line(
        ip: &str,
        day: &str,
        hour: u8,
        path: &str,
        status: u16,
        bytes: u64,
        ua: &str,
        tail: &str,
    ) -> String {
        format!(
            "{ip} - - [{day_part}:{hour:02}:00:00 +0000] \"GET {path} HTTP/1.1\" {status} {bytes} \"-\" \"{ua}\"{tail}",
            day_part = day_part(day)
        )
    }

    /// `2026-10-10` to `10/Oct/2026`.
    fn day_part(day: &str) -> String {
        let parts: Vec<&str> = day.split('-').collect();
        let month = [
            "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
        ][parts[1].parse::<usize>().unwrap() - 1];
        format!("{}/{}/{}", parts[2], month, parts[0])
    }

    fn records(lines: &[String]) -> Vec<LogRecord> {
        lines
            .iter()
            .map(|l| parse_line(l).expect("fixture parses"))
            .collect()
    }

    fn synthetic() -> Vec<LogRecord> {
        let human = "Mozilla/5.0 (Windows NT 10.0) Chrome/120.0";
        records(&[
            line(
                "66.249.66.1",
                "2026-10-10",
                9,
                "/",
                200,
                1000,
                GOOGLE,
                " 0.100",
            ),
            line(
                "66.249.66.1",
                "2026-10-10",
                9,
                "/blog/a/",
                200,
                2000,
                GOOGLE,
                " 0.300",
            ),
            line(
                "66.249.66.2",
                "2026-10-11",
                14,
                "/blog/a",
                200,
                2000,
                GOOGLE,
                " 0.500",
            ),
            line("66.249.66.2", "2026-10-11", 14, "/gone", 404, 0, GOOGLE, ""),
            line("203.0.113.9", "2026-10-11", 15, "/gone", 404, 0, GOOGLE, ""),
            line(
                "20.15.1.1",
                "2026-10-12",
                3,
                "/private/x",
                500,
                10,
                "GPTBot/1.2",
                "",
            ),
            line(
                "198.51.100.4",
                "2026-10-12",
                4,
                "/blog/b",
                200,
                500,
                human,
                "",
            ),
            line(
                "198.51.100.4",
                "2026-10-12",
                4,
                "/blog/b",
                200,
                500,
                human,
                "",
            ),
        ])
    }

    /// Ranges for the fixture: Googlebot is published as 66.249.64.0/19 and an IPv6 block.
    fn fixture_ranges() -> verify::RangeSet {
        let mut set = verify::RangeSet::default();
        let cidrs = verify::parse_range_file(
            r#"{"prefixes":[{"ipv4Prefix":"66.249.64.0/19"},{"ipv6Prefix":"2001:4860:4801::/48"}]}"#,
        )
        .expect("fixture parses");
        set.insert("googlebot", cidrs);
        set
    }

    fn analyse(recs: &[LogRecord], verify: bool) -> Report {
        let opts = ReportOptions {
            top: 20,
            verify,
            ranges: fixture_ranges(),
        };
        let mut agg = Aggregator::new(opts);
        for r in recs {
            agg.add(r);
        }
        let tally = Tally {
            lines: recs.len() as u64,
            parsed: recs.len() as u64,
            ..Tally::default()
        };
        agg.finish(&tally, None)
    }

    #[test]
    fn totals_and_period_cover_every_record() {
        let report = analyse(&synthetic(), false);
        assert_eq!(report.totals.requests, 8);
        assert_eq!(report.totals.crawler_requests, 6);
        assert_eq!(
            report.totals.bytes,
            1000 + 2000 + 2000 + 0 + 0 + 10 + 500 + 500
        );
        assert_eq!(report.totals.first_day.as_deref(), Some("2026-10-10"));
        assert_eq!(report.totals.last_day.as_deref(), Some("2026-10-12"));
        assert!(!report.totals.verified_checks);
    }

    #[test]
    fn class_table_lists_every_class_with_people_separate() {
        let report = analyse(&synthetic(), false);
        let get = |c: Class| report.classes.iter().find(|r| r.class == c).unwrap();
        assert_eq!(get(Class::Search).requests, 5);
        assert_eq!(get(Class::Ai).requests, 1);
        assert_eq!(get(Class::Human).requests, 2);
        assert_eq!(get(Class::Human).distinct_urls, 1);
        assert_eq!(get(Class::SeoTool).requests, 0);
        assert_eq!(report.classes.len(), 5);
    }

    #[test]
    fn bot_table_has_per_bot_requests_bytes_urls_and_status_codes() {
        let report = analyse(&synthetic(), false);
        let google = report.bots.iter().find(|b| b.name == "Googlebot").unwrap();
        assert_eq!(google.requests, 5);
        assert_eq!(google.bytes, 1000 + 2000 + 2000);
        assert_eq!(
            google.distinct_urls, 3,
            "/, /blog/a (trailing slash merged), /gone"
        );
        assert_eq!(google.statuses, vec![(200, 3), (404, 2)]);
        assert!(
            google.verdicts.is_empty(),
            "no verdicts when verification is off"
        );
        let gpt = report.bots.iter().find(|b| b.name == "GPTBot").unwrap();
        assert_eq!(gpt.statuses, vec![(500, 1)]);
    }

    #[test]
    fn verification_counts_verdicts_per_request_when_enabled() {
        let report = analyse(&synthetic(), true);
        let google = report.bots.iter().find(|b| b.name == "Googlebot").unwrap();
        assert_eq!(
            google.verdicts,
            vec![("outside published ranges", 1), ("verified", 4)],
            "the impostor IP is not verified"
        );
        let gpt = report.bots.iter().find(|b| b.name == "GPTBot").unwrap();
        assert_eq!(
            gpt.verdicts,
            vec![("not verifiable (no range file given)", 1)]
        );
        assert!(report.totals.verified_checks);
    }

    #[test]
    fn most_crawled_urls_rank_by_hits_and_trailing_slashes_merge() {
        let report = analyse(&synthetic(), false);
        assert_eq!(report.top_urls[0].path, "/blog/a");
        assert_eq!(report.top_urls[0].hits, 2);
        let paths: Vec<&str> = report.top_urls.iter().map(|u| u.path.as_str()).collect();
        assert!(!paths.contains(&"/blog/b"), "people are not crawler hits");
        assert!(!paths.contains(&"/blog/a/"));
    }

    #[test]
    fn crawler_errors_list_only_4xx_and_5xx_hits() {
        let report = analyse(&synthetic(), false);
        let paths: Vec<(&str, u64)> = report
            .crawler_errors
            .iter()
            .map(|u| (u.path.as_str(), u.error_hits))
            .collect();
        assert_eq!(paths, vec![("/gone", 2), ("/private/x", 1)]);
        assert_eq!(report.crawler_errors[0].statuses, vec![(404, 2)]);
    }

    #[test]
    fn days_hours_and_segments_count_crawler_hits() {
        let report = analyse(&synthetic(), false);
        assert_eq!(
            report.by_day,
            vec![
                ("2026-10-10".to_string(), 2),
                ("2026-10-11".to_string(), 3),
                ("2026-10-12".to_string(), 1),
            ]
        );
        assert_eq!(report.by_hour[9], 2);
        assert_eq!(report.by_hour[14], 2);
        assert_eq!(report.by_hour[4], 0, "the human hour is not counted");
        let segments: Vec<(&str, u64)> = report
            .segments
            .iter()
            .map(|(s, n)| (s.as_str(), *n))
            .collect();
        assert_eq!(segments[0], ("blog", 2));
        assert!(segments.contains(&("(root)", 1)));
        assert!(segments.contains(&("private", 1)));
        assert_eq!(path_segment("/"), "(root)");
    }

    #[test]
    fn slowest_urls_use_mean_request_time_of_timed_crawler_hits() {
        let report = analyse(&synthetic(), false);
        let slow = &report.slowest[0];
        assert_eq!(slow.path, "/blog/a");
        assert_eq!(slow.timed, 2);
        assert!((slow.mean_secs - 0.4).abs() < 1e-9);
        assert!((slow.max_secs - 0.5).abs() < 1e-9);
        assert_eq!(report.slowest.len(), 2, "only paths that carried a time");
    }

    #[test]
    fn top_limit_trims_every_ranked_list() {
        let mut agg = Aggregator::new(ReportOptions {
            top: 1,
            ..ReportOptions::new()
        });
        for r in &synthetic() {
            agg.add(r);
        }
        let report = agg.finish(&Tally::default(), None);
        assert_eq!(report.top_urls.len(), 1);
        assert_eq!(report.segments.len(), 1);
        assert_eq!(report.crawler_errors.len(), 1);
    }

    #[test]
    fn empty_input_gives_an_empty_report() {
        let report = analyse(&[], false);
        assert_eq!(report.totals.requests, 0);
        assert_eq!(report.totals.first_day, None);
        assert!(report.bots.is_empty());
        assert_eq!(report.classes.len(), 5);
        assert_eq!(report.by_hour, [0; 24]);
    }
}
