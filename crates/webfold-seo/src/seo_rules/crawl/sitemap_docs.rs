//! Sitemap documents and the status of the URLs they list, from `probes.sitemaps`: validity, the
//! protocol limits, lastmod values, lastmod drift against the page's own `dateModified`, URLs
//! repeated across files, and listed URLs that do not answer 200 or that redirect.

use crate::crawl_plan::normalize;
use crate::seo::SignalSeverity;
use crate::seo_audit::{Finding, SiteInputs};
use crate::seo_probe::sitemap::{SitemapDoc, SitemapFacts};

use super::{push, sample, Index};

/// The sitemap protocol limit on URLs per file.
const URL_LIMIT: usize = 50_000;
/// The sitemap protocol limit on the size of one file, uncompressed.
const SIZE_LIMIT: usize = 50 * 1024 * 1024;

pub(super) fn site_checks(inputs: &SiteInputs, index: &Index) -> Vec<Finding> {
    let facts = &inputs.probes.sitemaps;
    let mut out = Vec::new();
    for doc in &facts.documents {
        document_checks(doc, &mut out);
    }
    cross_document(facts, &mut out);
    drift(facts, &mut out);
    url_statuses(facts, index, &mut out);
    out
}

/// Validity, the URL and size limits, and lastmod values of one document.
fn document_checks(doc: &SitemapDoc, out: &mut Vec<Finding>) {
    // An uncompressed size over the limit is reported on its own: the collector stops parsing at
    // 10 MiB, so such a file would also show as unparsed.
    if doc.bytes > SIZE_LIMIT && !doc.gzip {
        push(
            out,
            "CRAWL_SITEMAP_SIZE_LIMIT",
            SignalSeverity::Warn,
            true,
            Some(&doc.url),
            format!(
                "Sitemap {} is {} bytes, over the 50 MiB limit; split it into smaller files",
                doc.url, doc.bytes
            ),
        );
        return;
    }
    if !doc.parse_ok {
        let why = doc
            .parse_error
            .as_deref()
            .unwrap_or("it is not a valid sitemap");
        push(
            out,
            "CRAWL_SITEMAP_INVALID",
            SignalSeverity::Fail,
            true,
            Some(&doc.url),
            format!("Sitemap {} is not valid: {why}", doc.url),
        );
        return;
    }
    if !doc.is_index && doc.url_count > URL_LIMIT {
        push(
            out,
            "CRAWL_SITEMAP_URL_LIMIT",
            SignalSeverity::Fail,
            true,
            Some(&doc.url),
            format!(
                "Sitemap {} lists {} URLs, over the 50,000 limit; split it into an index",
                doc.url, doc.url_count
            ),
        );
    }
    let invalid = doc
        .entries
        .iter()
        .filter(|e| e.lastmod.is_some() && !e.lastmod_valid)
        .count();
    let future = doc.entries.iter().filter(|e| e.lastmod_in_future).count();
    let mut problems = Vec::new();
    if invalid > 0 {
        problems.push(format!("{invalid} lastmod value(s) are not W3C dates"));
    }
    if future > 0 {
        problems.push(format!("{future} lastmod value(s) are in the future"));
    }
    if doc.lastmod_all_identical {
        problems
            .push("every lastmod is the same instant, which suggests a build-time stamp".into());
    }
    if !problems.is_empty() {
        push(
            out,
            "CRAWL_SITEMAP_LASTMOD",
            SignalSeverity::Warn,
            false,
            Some(&doc.url),
            format!("Sitemap {}: {}", doc.url, problems.join("; ")),
        );
    }
}

/// URLs listed by more than one sitemap file.
fn cross_document(facts: &SitemapFacts, out: &mut Vec<Finding>) {
    if facts.cross_document_duplicates.is_empty() {
        return;
    }
    let listed: Vec<String> = facts
        .cross_document_duplicates
        .iter()
        .map(|(url, docs)| format!("{url} (in {} files)", docs.len()))
        .collect();
    push(
        out,
        "CRAWL_SITEMAP_CROSS_DUPLICATES",
        SignalSeverity::Warn,
        true,
        None,
        format!(
            "{} URL(s) are declared by more than one sitemap file: {}",
            listed.len(),
            sample(&listed)
        ),
    );
}

/// Sitemap lastmod against the page's JSON-LD `dateModified`, one day or more apart.
fn drift(facts: &SitemapFacts, out: &mut Vec<Finding>) {
    for d in facts
        .lastmod_drift
        .iter()
        .filter(|d| d.source == "jsonld" && d.days_apart >= 1)
    {
        push(
            out,
            "CRAWL_SITEMAP_LASTMOD_DRIFT",
            SignalSeverity::Warn,
            false,
            Some(&d.url),
            format!(
                "Sitemap lastmod {} and the page's dateModified {} are {} day(s) apart",
                d.sitemap_lastmod, d.page_date, d.days_apart
            ),
        );
    }
}

/// Listed URLs that fail, and listed URLs that redirect (from a probe's `Location`, or from a
/// crawled page that the crawl followed to another address).
fn url_statuses(facts: &SitemapFacts, index: &Index, out: &mut Vec<Finding>) {
    let mut failing = Vec::new();
    let mut redirecting = Vec::new();
    for st in &facts.url_status {
        let crawled = normalize(&st.url).and_then(|k| index.by_key.get(&k).copied());
        let followed = crawled.is_some_and(|p| {
            p.final_url
                .as_deref()
                .is_some_and(|f| normalize(f) != normalize(&p.url))
        });
        if st.status == 0 || st.status >= 400 {
            let label = if st.status == 0 {
                "request failed".to_string()
            } else {
                format!("HTTP {}", st.status)
            };
            failing.push(format!("{} ({label})", st.url));
        } else if (300..400).contains(&st.status) || followed {
            let target = st
                .location
                .clone()
                .or_else(|| crawled.and_then(|p| p.final_url.clone()))
                .unwrap_or_default();
            redirecting.push(format!("{} -> {target}", st.url));
        }
    }
    if !failing.is_empty() {
        push(
            out,
            "CRAWL_SITEMAP_NON_200",
            SignalSeverity::Warn,
            true,
            None,
            format!(
                "{} sitemap URL(s) do not answer 200: {}",
                failing.len(),
                sample(&failing)
            ),
        );
    }
    if !redirecting.is_empty() {
        push(
            out,
            "CRAWL_SITEMAP_REDIRECTING",
            SignalSeverity::Warn,
            true,
            None,
            format!(
                "{} sitemap URL(s) redirect instead of answering 200: {}",
                redirecting.len(),
                sample(&redirecting)
            ),
        );
    }
}
