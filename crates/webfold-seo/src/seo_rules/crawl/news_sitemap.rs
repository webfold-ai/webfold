//! News-sitemap checks over `probes.sitemaps`: the 48-hour freshness window, the required
//! publication/publication_date/title trio, the `<news:news>` coverage, publication-name
//! consistency, `news:title` format, the direct-200 rule, article pages that carry noindex,
//! the URL-count window and robots.txt discoverability.
//!
//! Behavioral port of `news_sitemap_check.py` (everyinfra/seo-skills; see ATTRIBUTION.md): no
//! source text is copied, and the checks and their test expectations follow the source's
//! contract. The facts come from the sitemap collector, which flags news documents
//! (`SitemapDoc::is_news`), keeps the per-entry `news:news` fields, re-requests a news document
//! without following redirects, and records whether robots.txt made the document discoverable
//! directly or through a declared index.
//!
//! Two source checks are already ours in a stricter shape and are not repeated: a relative
//! `<loc>` makes the whole document invalid (`CRAWL_SITEMAP_INVALID`), and the 50,000-URL
//! protocol limit is `CRAWL_SITEMAP_URL_LIMIT`. The source's `--pub-name` comparison has no
//! audit input (the expected publication name is not known to the audit), so only the
//! internal consistency of the name is judged.

use std::collections::BTreeMap;

use crate::crawl_plan::normalize;
use crate::seo::SignalSeverity;
use crate::seo_audit::{Finding, SiteInputs};
use crate::seo_probe::sitemap::{NewsEntryFact, SitemapDoc, SitemapEntryFact, SitemapFacts};

use super::push;

/// The Google News freshness window: a news sitemap lists articles from the last 48 hours.
const FRESH_HOURS: i64 = 48;
/// A news sitemap far above this count suggests a broken rolling window (the 48-hour window
/// keeps a news sitemap naturally small).
const SOFT_URL_LIMIT: usize = 1_000;
/// `news:title` values at or above this length are named in the title-format finding; Google
/// names no limit for `news:title`, so length alone is never a finding.
const LONG_TITLE: usize = 100;
/// Locs listed in one finding before the list is cut short.
const SAMPLE: usize = 10;
/// Publication titles compared in one finding before the list is cut short.
const SAMPLE_NAMES: usize = 5;

pub(super) fn site_checks(inputs: &SiteInputs) -> Vec<Finding> {
    let facts = &inputs.probes.sitemaps;
    let mut out = Vec::new();
    for doc in facts
        .documents
        .iter()
        .filter(|d| d.is_news && d.parse_ok && !d.is_index)
    {
        document_checks(doc, facts, &mut out);
    }
    out
}

/// Every news check for one news document.
fn document_checks(doc: &SitemapDoc, facts: &SitemapFacts, out: &mut Vec<Finding>) {
    let url = doc.url.as_str();
    // The sitemap URL itself must answer 200 without redirecting: Google News reads the
    // sitemap at the declared address, and an http→https or a trailing-slash hop breaks it.
    if let Some(status) = doc.direct_status {
        if (300..400).contains(&status) {
            let target = doc.direct_location.as_deref().unwrap_or("?");
            push(
                out,
                "NEWS_SITEMAP_REDIRECT",
                SignalSeverity::Fail,
                true,
                Some(url),
                format!(
                    "News sitemap {url} answers HTTP {status} with a redirect to {target}; serve it directly at 200, a redirected news sitemap cannot be read"
                ),
            );
        }
    }

    let total = doc.entries.len();
    if total == 0 {
        push(
            out,
            "NEWS_SITEMAP_NOT_NEWS",
            SignalSeverity::Fail,
            true,
            Some(url),
            format!("News sitemap {url} has no entries"),
        );
        discoverability(doc, out);
        return;
    }
    if doc.url_count > SOFT_URL_LIMIT {
        push(
            out,
            "NEWS_SITEMAP_SOFT_LIMIT",
            SignalSeverity::Warn,
            true,
            Some(url),
            format!(
                "News sitemap {url} lists {} URLs, far above the 1,000 a 48-hour window keeps; the rolling window logic is likely broken",
                doc.url_count
            ),
        );
    }

    let with_news: Vec<&SitemapEntryFact> =
        doc.entries.iter().filter(|e| e.news.is_some()).collect();
    let mixed: Vec<&str> = doc
        .entries
        .iter()
        .filter(|e| e.news.is_none())
        .map(|e| e.loc.as_str())
        .collect();
    if with_news.is_empty() {
        push(
            out,
            "NEWS_SITEMAP_NOT_NEWS",
            SignalSeverity::Fail,
            true,
            Some(url),
            format!(
                "News sitemap {url} has no <news:news> element on any of its {total} entries; it is a plain urlset, not a news sitemap"
            ),
        );
    } else if !mixed.is_empty() {
        push(
            out,
            "NEWS_SITEMAP_MIXED_ENTRIES",
            SignalSeverity::Warn,
            true,
            Some(url),
            format!(
                "News sitemap {url} mixes non-news URLs into its entries: {} of {} carry <news:news>, {} do not ({})",
                with_news.len(),
                total,
                mixed.len(),
                sample(&mixed)
            ),
        );
    }

    trio(doc, &with_news, out);
    freshness(doc, facts, &with_news, out);
    precision(doc, &with_news, out);
    publication_names(doc, &with_news, out);
    title_format(doc, &with_news, out);
    article_noindex(doc, facts, out);
    discoverability(doc, out);
}

/// The required trio: publication name+language, publication_date and title on every entry.
fn trio(doc: &SitemapDoc, with_news: &[&SitemapEntryFact], out: &mut Vec<Finding>) {
    let mut missing: Vec<String> = Vec::new();
    for entry in with_news {
        let Some(news) = entry.news.as_ref() else {
            continue;
        };
        let lack: Vec<&str> = [
            ("publication name", news.publication_name.is_some()),
            ("publication language", news.publication_language.is_some()),
            ("publication_date", news.publication_date.is_some()),
            ("title", news.title.is_some()),
        ]
        .iter()
        .filter(|(_, ok)| !ok)
        .map(|(name, _)| *name)
        .collect();
        if !lack.is_empty() {
            missing.push(format!("{} (missing {})", entry.loc, lack.join(", ")));
        }
    }
    if !missing.is_empty() {
        push(
            out,
            "NEWS_SITEMAP_MISSING_TRIO",
            SignalSeverity::Fail,
            true,
            Some(&doc.url),
            format!(
                "{} of {} news entries miss required elements (publication name+language, publication_date, title): {}",
                missing.len(),
                with_news.len(),
                sample(&missing)
            ),
        );
    }
}

/// The 48-hour window: every publication_date (or lastmod when it is not written) within 48
/// hours, or a finding that names the stale and the unreadable ones. A date in the future
/// is fresh, as the source clamps a negative age to zero.
fn freshness(
    doc: &SitemapDoc,
    facts: &SitemapFacts,
    with_news: &[&SitemapEntryFact],
    out: &mut Vec<Finding>,
) {
    let now = facts.collected_at;
    let mut stale: Vec<String> = Vec::new();
    for entry in with_news {
        let Some(instant) = entry.news_date_instant else {
            let raw = entry
                .news
                .as_ref()
                .and_then(|n| n.publication_date.as_deref())
                .or(entry.lastmod.as_deref())
                .unwrap_or("(none)");
            stale.push(format!(
                "{} (publication_date/lastmod is not a valid date: {raw})",
                entry.loc
            ));
            continue;
        };
        let age_hours = (now - instant) / 3_600;
        if age_hours > FRESH_HOURS {
            stale.push(format!("{} ({}h old)", entry.loc, age_hours));
        }
    }
    if !stale.is_empty() {
        push(
            out,
            "NEWS_SITEMAP_STALE",
            SignalSeverity::Fail,
            true,
            Some(&doc.url),
            format!(
                "{} of {} news entries are older than the 48-hour window or carry an unreadable date; Google News drops them: {}",
                stale.len(),
                with_news.len(),
                sample(&stale)
            ),
        );
    }
}

/// publication_date values that give a date without a time (the source's precision note).
fn precision(doc: &SitemapDoc, with_news: &[&SitemapEntryFact], out: &mut Vec<Finding>) {
    let date_only = with_news
        .iter()
        .filter_map(|e| e.news.as_ref())
        .filter_map(|n: &NewsEntryFact| n.publication_date.as_deref())
        .filter(|d| {
            d.len() == 10
                && d.as_bytes()[4] == b'-'
                && d.as_bytes()[7] == b'-'
                && d.chars().all(|c| c.is_ascii_digit() || c == '-')
        })
        .count();
    if date_only > 0 {
        push(
            out,
            "NEWS_SITEMAP_DATE_PRECISION",
            SignalSeverity::Warn,
            false,
            Some(&doc.url),
            format!(
                "{date_only} publication_date value(s) give a date without a time or a timezone; prefer ISO 8601 with seconds and a timezone"
            ),
        );
    }
}

/// The publication name must be consistent within the sitemap; drift weakens the News
/// association. The expected name is not known to the audit, so only the internal
/// consistency is judged.
fn publication_names(doc: &SitemapDoc, with_news: &[&SitemapEntryFact], out: &mut Vec<Finding>) {
    let mut names: BTreeMap<&str, usize> = BTreeMap::new();
    for name in with_news
        .iter()
        .filter_map(|e| e.news.as_ref())
        .filter_map(|n| n.publication_name.as_deref())
    {
        *names.entry(name).or_default() += 1;
    }
    if names.len() > 1 {
        let listed: Vec<String> = names
            .iter()
            .take(SAMPLE_NAMES)
            .map(|(name, count)| format!("{name}×{count}"))
            .collect();
        push(
            out,
            "NEWS_SITEMAP_PUBNAME_INCONSISTENT",
            SignalSeverity::Warn,
            false,
            Some(&doc.url),
            format!(
                "The publication name differs across {} values: {}",
                names.len(),
                listed.join(", ")
            ),
        );
    }
}

/// news:title should be the bare article headline, not "Site - Title" or "Title - Site".
/// Titles of 100 characters or more are named when such a finding exists; length alone is
/// never a finding because Google names no limit.
fn title_format(doc: &SitemapDoc, with_news: &[&SitemapEntryFact], out: &mut Vec<Finding>) {
    let mut reversed: Vec<&str> = Vec::new();
    let mut long = 0usize;
    for (news, loc) in with_news
        .iter()
        .filter_map(|e| Some((e.news.as_ref()?, e.loc.as_str())))
    {
        let Some(title) = news.title.as_deref() else {
            continue;
        };
        if title.chars().count() >= LONG_TITLE {
            long += 1;
        }
        let Some(name) = news.publication_name.as_deref() else {
            continue;
        };
        let (t, n) = (title.to_lowercase(), name.to_lowercase());
        if t.ends_with(&format!(" - {n}"))
            || t.ends_with(&format!(" | {n}"))
            || t.starts_with(&format!("{n} - "))
            || t.starts_with(&format!("{n} | "))
        {
            reversed.push(loc);
        }
    }
    if !reversed.is_empty() {
        let mut message = format!(
            "{} news:title value(s) repeat the publication name before or after the headline; use the bare article title: {}",
            reversed.len(),
            sample(&reversed)
        );
        if long > 0 {
            message.push_str(&format!(
                "; {long} title(s) are at least {LONG_TITLE} characters (informational, Google names no limit)"
            ));
        }
        push(
            out,
            "NEWS_SITEMAP_TITLE_FORMAT",
            SignalSeverity::Warn,
            false,
            Some(&doc.url),
            message,
        );
    }
}

/// News article URLs that answer 2xx but carry noindex. The collector probes every listed
/// URL (or reads it from the crawl), so every sampled article is judged, not only the first
/// few as the source's `--sample 3` does.
fn article_noindex(doc: &SitemapDoc, facts: &SitemapFacts, out: &mut Vec<Finding>) {
    let mut noindex: Vec<&str> = Vec::new();
    for entry in &doc.entries {
        if entry.news.is_none() {
            continue;
        }
        let Some(status) = facts
            .url_status
            .iter()
            .find(|st| normalize(&st.url).as_deref() == normalize(&entry.loc).as_deref())
        else {
            continue;
        };
        if !(200..300).contains(&status.status) {
            continue;
        }
        let header_noindex = status
            .x_robots_tag
            .as_deref()
            .is_some_and(|v| v.to_ascii_lowercase().contains("noindex"));
        let meta_noindex = status
            .robots_meta
            .as_deref()
            .is_some_and(|v| v.to_ascii_lowercase().contains("noindex"));
        if header_noindex || meta_noindex {
            noindex.push(entry.loc.as_str());
        }
    }
    if !noindex.is_empty() {
        push(
            out,
            "NEWS_SITEMAP_NOINDEX",
            SignalSeverity::Fail,
            true,
            Some(&doc.url),
            format!(
                "{} news article URL(s) answer 200 but carry noindex, so Google News cannot index them: {}",
                noindex.len(),
                sample(&noindex)
            ),
        );
    }
}

/// A news sitemap nobody declares is found late. Declared directly, or through a
/// robots-declared index, is discoverable; otherwise one warning for the document.
fn discoverability(doc: &SitemapDoc, out: &mut Vec<Finding>) {
    if doc.declared_in_robots || doc.declared_via_index {
        return;
    }
    push(
        out,
        "NEWS_SITEMAP_NOT_DECLARED",
        SignalSeverity::Warn,
        false,
        Some(&doc.url),
        format!(
            "robots.txt does not declare {} (directly or through its sitemap index); a news sitemap is discovered later without it",
            doc.url
        ),
    );
}

/// The first `SAMPLE` items, then a count of the rest.
fn sample(items: &[impl AsRef<str>]) -> String {
    let shown: Vec<&str> = items.iter().take(SAMPLE).map(AsRef::as_ref).collect();
    if items.len() <= SAMPLE {
        shown.join(", ")
    } else {
        format!("{}, … (+{} more)", shown.join(", "), items.len() - SAMPLE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo_probe::sitemap::{SitemapDoc, SitemapUrlStatus};

    /// `2026-12-22T12:00:00Z`, the fixed `collected_at` of every fixture below.
    const NOW: i64 = 1_797_940_800;

    fn entry(loc: &str, news: Option<NewsEntryFact>, instant: Option<i64>) -> SitemapEntryFact {
        SitemapEntryFact {
            loc: loc.to_string(),
            news,
            news_date_instant: instant,
            ..Default::default()
        }
    }

    fn news(
        name: Option<&str>,
        language: Option<&str>,
        date: Option<&str>,
        title: Option<&str>,
    ) -> NewsEntryFact {
        NewsEntryFact {
            publication_name: name.map(str::to_string),
            publication_language: language.map(str::to_string),
            publication_date: date.map(str::to_string),
            title: title.map(str::to_string),
        }
    }

    /// A clean news document: three fresh entries, all fields present, declared in robots,
    /// fetched directly at 200.
    fn clean_doc() -> SitemapDoc {
        let fresh = |hours: i64| Some(NOW - hours * 3_600);
        SitemapDoc {
            url: "https://ex.test/news.xml".into(),
            status: 200,
            parse_ok: true,
            is_news: true,
            url_count: 3,
            direct_status: Some(200),
            declared_in_robots: true,
            entries: vec![
                entry(
                    "https://ex.test/news/a",
                    Some(news(
                        Some("Example News"),
                        Some("en"),
                        Some("2026-12-22T10:00:00Z"),
                        Some("Big story today"),
                    )),
                    fresh(2),
                ),
                entry(
                    "https://ex.test/news/b",
                    Some(news(
                        Some("Example News"),
                        Some("en"),
                        Some("2026-12-22T08:00:00Z"),
                        Some("Other story"),
                    )),
                    fresh(4),
                ),
                entry(
                    "https://ex.test/news/c",
                    Some(news(
                        Some("Example News"),
                        Some("en"),
                        Some("2026-12-21T18:00:00Z"),
                        Some("Yesterday"),
                    )),
                    fresh(18),
                ),
            ],
            ..Default::default()
        }
    }

    fn facts(docs: Vec<SitemapDoc>, url_status: Vec<SitemapUrlStatus>) -> SitemapFacts {
        SitemapFacts {
            documents: docs,
            url_status,
            collected_at: NOW,
            ..Default::default()
        }
    }

    fn run(sitemaps: SitemapFacts) -> Vec<Finding> {
        let inputs = SiteInputs {
            probes: crate::seo_rules::Probes {
                sitemaps,
                ..Default::default()
            },
            ..Default::default()
        };
        site_checks(&inputs)
    }

    fn codes(findings: &[Finding]) -> Vec<&'static str> {
        findings.iter().map(|f| f.code).collect()
    }

    fn only(doc: SitemapDoc, code: &str) -> Finding {
        let f = run(facts(vec![doc], vec![]));
        let found = f
            .iter()
            .find(|f| f.code == code)
            .unwrap_or_else(|| panic!("{code} not emitted; got {:?}", codes(&f)));
        found.clone()
    }

    // ── Golden fixture (`test_all_fresh_pass`): a clean news sitemap emits nothing ──────

    #[test]
    fn clean_news_sitemap_is_silent() {
        assert!(run(facts(vec![clean_doc()], vec![])).is_empty());
    }

    // ── Golden fixtures: the source suite's defect cases, one document each ─────────────

    /// `test_stale_entries_listed_per_url` and `test_unparseable_date_is_stale`: fresh (2h),
    /// stale (49h) and older (72h); the stale ones are listed by URL, the fresh one is not.
    #[test]
    fn stale_entries_are_listed_with_their_age() {
        let mut doc = clean_doc();
        doc.entries[0].news_date_instant = Some(NOW - 49 * 3_600);
        doc.entries[1].news_date_instant = Some(NOW - 72 * 3_600);
        let stale = only(doc, "NEWS_SITEMAP_STALE");
        assert_eq!(stale.severity, SignalSeverity::Fail);
        assert!(stale.penalized);
        assert_eq!(stale.url.as_deref(), Some("https://ex.test/news.xml"));
        assert!(stale.message.contains("2 of 3"));
        assert!(stale.message.contains("https://ex.test/news/a (49h old)"));
        assert!(stale.message.contains("https://ex.test/news/b (72h old)"));
        assert!(!stale.message.contains("/c ("), "{}", stale.message);

        // an unreadable publication_date counts as stale and names the raw value
        let mut doc = clean_doc();
        doc.entries[2].news_date_instant = None;
        doc.entries[2].news = Some(news(
            Some("Example News"),
            Some("en"),
            Some("not-a-date"),
            Some("Yesterday"),
        ));
        let stale = only(doc, "NEWS_SITEMAP_STALE");
        assert!(stale.message.contains("not a valid date: not-a-date"));
    }

    /// A date in the future is fresh (the source clamps a negative age to zero).
    #[test]
    fn a_future_publication_date_is_fresh() {
        let mut doc = clean_doc();
        doc.entries[0].news_date_instant = Some(NOW + 5 * 3_600);
        assert!(!codes(&run(facts(vec![doc], vec![]))).contains(&"NEWS_SITEMAP_STALE"));
    }

    /// The list of stale entries is cut at ten with a count of the rest.
    #[test]
    fn long_lists_are_cut() {
        let mut doc = clean_doc();
        doc.url_count = 13;
        doc.entries[1].news_date_instant = Some(NOW - 72 * 3_600);
        for i in 4..=13 {
            doc.entries.push(entry(
                &format!("https://ex.test/news/{i}"),
                doc.entries[0].news.clone(),
                Some(NOW - 72 * 3_600),
            ));
        }
        let stale = only(doc, "NEWS_SITEMAP_STALE");
        assert!(stale.message.contains("11 of 13"));
        assert!(stale.message.ends_with("(+1 more)"));
    }

    /// `test_required_trio_missing_listed`: each missing element is named per entry.
    #[test]
    fn missing_trio_parts_are_listed_per_entry() {
        let mut doc = clean_doc();
        doc.entries[0].news = Some(news(
            Some("Example News"),
            None,
            Some("2026-12-22T10:00:00Z"),
            None,
        ));
        doc.entries[1].news = Some(news(None, Some("en"), None, Some("Headline")));
        let trio = only(doc, "NEWS_SITEMAP_MISSING_TRIO");
        assert_eq!(trio.severity, SignalSeverity::Fail);
        assert!(trio.penalized);
        assert!(trio.message.contains("2 of 3"));
        assert!(
            trio.message
                .contains("https://ex.test/news/a (missing publication language, title)"),
            "{}",
            trio.message
        );
        assert!(
            trio.message
                .contains("https://ex.test/news/b (missing publication name, publication_date)"),
            "{}",
            trio.message
        );
        assert!(!trio.message.contains("/c ("));
    }

    /// `test_zero_news_tags_is_not_news_sitemap`.
    #[test]
    fn zero_news_tags_is_not_a_news_sitemap() {
        let mut doc = clean_doc();
        for e in &mut doc.entries {
            e.news = None;
            e.news_date_instant = None;
        }
        let not_news = only(doc.clone(), "NEWS_SITEMAP_NOT_NEWS");
        assert_eq!(not_news.severity, SignalSeverity::Fail);
        assert!(not_news.penalized);
        assert!(not_news
            .message
            .contains("no <news:news> element on any of its 3 entries"));
        // the count, trio and freshness checks need news entries and stay silent
        let all = run(facts(vec![doc], vec![]));
        assert_eq!(codes(&all), vec!["NEWS_SITEMAP_NOT_NEWS"]);
    }

    /// `test_news_tag_ratio_and_mixed_urls`.
    #[test]
    fn mixed_non_news_urls_warn_with_the_list() {
        let mut doc = clean_doc();
        doc.entries.push(entry("https://ex.test/about", None, None));
        doc.entries
            .push(entry("https://ex.test/contact", None, None));
        doc.url_count = 5;
        let mixed = only(doc, "NEWS_SITEMAP_MIXED_ENTRIES");
        assert_eq!(mixed.severity, SignalSeverity::Warn);
        assert!(mixed.penalized);
        assert!(
            mixed
                .message
                .contains("3 of 5 carry <news:news>, 2 do not (https://ex.test/about, https://ex.test/contact)"),
            "{}",
            mixed.message
        );
    }

    /// An empty urlset in the news namespace is reported, and is undeclared when nothing
    /// declares it.
    #[test]
    fn empty_news_document_is_reported() {
        let mut doc = clean_doc();
        doc.entries.clear();
        doc.url_count = 0;
        let all = run(facts(vec![doc.clone()], vec![]));
        assert_eq!(codes(&all), vec!["NEWS_SITEMAP_NOT_NEWS"]);
        assert!(all[0].message.contains("has no entries"));
        doc.declared_in_robots = false;
        let all = run(facts(vec![doc], vec![]));
        assert_eq!(
            codes(&all),
            vec!["NEWS_SITEMAP_NOT_NEWS", "NEWS_SITEMAP_NOT_DECLARED"]
        );
    }

    /// `test_redirect_fails`: a 3xx at the sitemap address fails even when the redirect
    /// was followed and the final document parsed.
    #[test]
    fn redirected_news_sitemap_fails_even_when_the_redirect_parsed() {
        let mut doc = clean_doc();
        doc.declared_in_robots = false;
        doc.direct_status = Some(301);
        doc.direct_location = Some("https://ex.test/news-final.xml".into());
        let red = only(doc.clone(), "NEWS_SITEMAP_REDIRECT");
        assert_eq!(red.severity, SignalSeverity::Fail);
        assert!(red.penalized);
        assert!(red.message.contains("HTTP 301"));
        assert!(red.message.contains("https://ex.test/news-final.xml"));
        // the redirect also leaves the document undeclared (separate check)
        assert!(codes(&run(facts(vec![doc], vec![]))).contains(&"NEWS_SITEMAP_NOT_DECLARED"));

        // a redirect whose Location is missing still names the status
        let mut doc = clean_doc();
        doc.direct_status = Some(302);
        doc.direct_location = None;
        assert!(only(doc, "NEWS_SITEMAP_REDIRECT")
            .message
            .contains("redirect to ?"));
    }

    /// `test_count_soft_limit_warn`: 1,001 URLs is over the 1,000 best practice.
    #[test]
    fn soft_url_limit_warns_when_the_window_is_too_large() {
        let mut doc = clean_doc();
        doc.url_count = 1_001;
        // entries are capped; the count is judged on url_count
        let limit = only(doc.clone(), "NEWS_SITEMAP_SOFT_LIMIT");
        assert_eq!(limit.severity, SignalSeverity::Warn);
        assert!(limit.message.contains("lists 1001 URLs"));
        assert!(limit.message.contains("1,000"));
        // exactly 1,000 is within the best practice
        doc.url_count = 1_000;
        assert!(!codes(&run(facts(vec![doc], vec![]))).contains(&"NEWS_SITEMAP_SOFT_LIMIT"));
    }

    /// `test_date_only_precision_warn`.
    #[test]
    fn date_only_publication_dates_warn_without_scoring() {
        let mut doc = clean_doc();
        doc.entries[0].news = Some(news(
            Some("Example News"),
            Some("en"),
            Some("2026-12-22"),
            Some("Big story today"),
        ));
        doc.entries[1].news = Some(news(
            Some("Example News"),
            Some("en"),
            Some("2026-12-21"),
            Some("Other story"),
        ));
        let precision = only(doc, "NEWS_SITEMAP_DATE_PRECISION");
        assert_eq!(precision.severity, SignalSeverity::Warn);
        assert!(!precision.penalized);
        assert!(precision.message.contains("2 publication_date"));
        // a full timestamp is not date-only
        let mut doc = clean_doc();
        doc.entries[0].news = Some(news(
            Some("Example News"),
            Some("en"),
            Some("2026-12-22T00:00:00Z"),
            Some("Big story today"),
        ));
        assert!(!codes(&run(facts(vec![doc], vec![]))).contains(&"NEWS_SITEMAP_DATE_PRECISION"));
    }

    /// `test_pubname_inconsistent_and_flag_compare`.
    #[test]
    fn inconsistent_publication_names_warn() {
        let mut doc = clean_doc();
        doc.entries[1].news = Some(news(
            Some("Other News"),
            Some("en"),
            Some("2026-12-22T08:00:00Z"),
            Some("Other story"),
        ));
        let names = only(doc, "NEWS_SITEMAP_PUBNAME_INCONSISTENT");
        assert_eq!(names.severity, SignalSeverity::Warn);
        assert!(!names.penalized);
        assert!(names.message.contains("Example News×2"));
        assert!(names.message.contains("Other News×1"));
        assert!(names.message.contains("across 2 values"));
    }

    /// `test_long_title_and_site_name_suffix_warn`: the prefix and the suffix forms both
    /// count, and a long title alone is only noted.
    #[test]
    fn site_name_in_the_title_warns_and_long_titles_are_noted() {
        let mut doc = clean_doc();
        doc.entries[0].news = Some(news(
            Some("Example News"),
            Some("en"),
            Some("2026-12-22T10:00:00Z"),
            Some("Example News - Big story today"),
        ));
        doc.entries[1].news = Some(news(
            Some("Example News"),
            Some("en"),
            Some("2026-12-22T08:00:00Z"),
            Some("Other story | Example News"),
        ));
        let long = "A very long headline that goes on and on and crosses the hundred character mark just to be counted as long";
        doc.entries[2].news = Some(news(
            Some("Example News"),
            Some("en"),
            Some("2026-12-21T18:00:00Z"),
            Some(long),
        ));
        let title = only(doc.clone(), "NEWS_SITEMAP_TITLE_FORMAT");
        assert_eq!(title.severity, SignalSeverity::Warn);
        assert!(!title.penalized);
        assert!(title.message.contains("2 news:title value(s)"));
        assert!(title.message.contains("https://ex.test/news/a"));
        assert!(title.message.contains("https://ex.test/news/b"));
        assert!(title
            .message
            .contains("1 title(s) are at least 100 characters"));
        // a long title alone is not a finding
        let mut doc = clean_doc();
        doc.entries[0].news = Some(news(
            Some("Example News"),
            Some("en"),
            Some("2026-12-22T10:00:00Z"),
            Some(long),
        ));
        assert!(run(facts(vec![doc], vec![])).is_empty());
        // a title that merely contains the name is not the reversed form
        let mut doc = clean_doc();
        doc.entries[0].news = Some(news(
            Some("Example News"),
            Some("en"),
            Some("2026-12-22T10:00:00Z"),
            Some("Example News wins an award"),
        ));
        assert!(run(facts(vec![doc], vec![])).is_empty());
    }

    /// `test_sample_noindex_fail`: an article that answers 200 with a noindex meta or header
    /// fails; a non-200 answer is not a noindex finding.
    #[test]
    fn noindex_article_urls_fail() {
        let status = |url: &str, status: u16, robots_meta: Option<&str>, x_robots: Option<&str>| {
            SitemapUrlStatus {
                url: url.into(),
                status,
                robots_meta: robots_meta.map(str::to_string),
                x_robots_tag: x_robots.map(str::to_string),
                ..Default::default()
            }
        };
        let doc = clean_doc();
        let f = run(facts(
            vec![doc.clone()],
            vec![
                status("https://ex.test/news/a", 200, Some("noindex, follow"), None),
                status("https://ex.test/news/b", 200, None, Some("noindex")),
                status("https://ex.test/news/c", 200, None, None),
            ],
        ));
        let found = f
            .iter()
            .find(|f| f.code == "NEWS_SITEMAP_NOINDEX")
            .expect("noindex");
        assert_eq!(found.severity, SignalSeverity::Fail);
        assert!(found.penalized);
        assert!(found.message.contains("2 news article URL(s)"));
        assert!(found
            .message
            .contains("https://ex.test/news/a, https://ex.test/news/b"));
        assert!(!found.message.contains("/c"));

        // non-2xx statuses are not noindex findings
        let f = run(facts(
            vec![doc],
            vec![status("https://ex.test/news/a", 404, Some("noindex"), None)],
        ));
        assert!(!codes(&f).contains(&"NEWS_SITEMAP_NOINDEX"));
    }

    /// `test_robots_undeclared_warn`, and the declared-index case of the source's
    /// `_declared_via_index`.
    #[test]
    fn undeclared_news_sitemap_warns_declared_via_index_does_not() {
        let mut doc = clean_doc();
        doc.declared_in_robots = false;
        let f = run(facts(vec![doc.clone()], vec![]));
        assert_eq!(codes(&f), vec!["NEWS_SITEMAP_NOT_DECLARED"]);
        assert!(!f[0].penalized);
        doc.declared_via_index = true;
        assert!(run(facts(vec![doc], vec![])).is_empty());
    }

    /// Plain sitemaps, indexes and unparsed documents are not judged here.
    #[test]
    fn plain_indexes_and_unparsed_documents_are_skipped() {
        let mut doc = clean_doc();
        doc.is_news = false;
        assert!(run(facts(vec![doc.clone()], vec![])).is_empty());
        doc.is_news = true;
        doc.parse_ok = false;
        assert!(run(facts(vec![doc.clone()], vec![])).is_empty());
        doc.parse_ok = true;
        doc.is_index = true;
        assert!(run(facts(vec![doc], vec![])).is_empty());
    }

    #[test]
    fn sample_cuts_long_lists() {
        assert_eq!(sample(&["a"]), "a");
        assert_eq!(sample(&["a", "b", "c"]), "a, b, c");
        let many: Vec<String> = (0..SAMPLE + 3).map(|i| i.to_string()).collect();
        assert!(sample(&many).ends_with("(+3 more)"));
    }
}
