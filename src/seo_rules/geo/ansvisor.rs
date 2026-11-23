//! Trust, attribution and citation bands of the ansvisor incumbent, judged per page: byline,
//! citation density, contact details, first-person voice, content age, authority links, privacy
//! and terms links, quotations and statistic density; plus the llms.txt presence observation,
//! which the incumbent reports without scoring. Each band is the incumbent's own threshold.

use super::scan::{json_strings, visible_text, warn, PageFacts};
use crate::seo::SignalSeverity;
use crate::seo_audit::{Finding, SiteInputs};
use crate::seo_rules::{finding, info};

/// Per-page checks, run on every OK page.
pub(super) fn page(f: &PageFacts, out: &mut Vec<Finding>) {
    let url = Some(f.page.url.as_str());
    byline(f, url, out);
    citation_density(f, url, out);
    contact_info(f, url, out);
    first_person(f, url, out);
    freshness_age(f, url, out);
    privacy_terms(f, url, out);
    quotations(f, url, out);
    statistic_density(f, url, out);
    authority_links(f, url, out);
}

/// Site-level observation: llms.txt is reported, never scored.
pub(super) fn site(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    let present = inputs
        .probes
        .llms_txt
        .as_ref()
        .is_some_and(|p| p.status == 200 && !p.body.trim().is_empty());
    let message = if present {
        "/llms.txt exists and is not empty (informational; not scored)"
    } else {
        "/llms.txt is missing or empty (informational; not scored)"
    };
    out.push(info("ai_readiness", "GEO_LLMS_TXT_PRESENCE", message, None));
}

/// A finding at the given severity, with the category of the warn helper.
fn at(sev: SignalSeverity, code: &'static str, message: String, url: Option<&str>) -> Finding {
    let category = if code.starts_with("EEAT_") {
        "eeat"
    } else {
        "ai_readiness"
    };
    finding(category, code, sev, message, url, false)
}

/// The visible text's first `n` characters.
fn head(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// Pass: an author name in JSON-LD, a meta author, an author or byline element, or a "By First
/// Last" line in the first 2,000 characters. Fail otherwise.
fn byline(f: &PageFacts, url: Option<&str>, out: &mut Vec<Finding>) {
    let lower = f.page.html.to_ascii_lowercase();
    let markup = [
        "rel=\"author\"",
        "rel='author'",
        "itemprop=\"author\"",
        "class=\"author",
        "class=\"byline",
        "name=\"author\"",
    ]
    .iter()
    .any(|p| lower.contains(p));
    let schema = f.page.analysis.author.is_some()
        || f.json
            .iter()
            .any(|raw| !json_strings(raw, "name").is_empty() && raw.contains("\"author\""));
    let pattern = by_line_pattern(&head(&f.text, 2000));
    if markup || schema || pattern {
        return;
    }
    out.push(at(
        SignalSeverity::Fail,
        "EEAT_BYLINE_MISSING",
        "No author byline: no author in JSON-LD or meta, no author element, and no \"By First Last\" line in the first 2,000 characters".to_string(),
        url,
    ));
}

/// Whether the text has "By" followed by two capitalised words.
fn by_line_pattern(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    words.windows(3).any(|w| {
        w[0] == "By"
            && [w[1], w[2]].iter().all(|n| {
                let mut c = n.chars();
                c.next().is_some_and(|f| f.is_uppercase())
                    && c.all(|x| x.is_alphabetic() || x == '-' || x == '\'')
                    && n.chars().count() > 1
            })
    })
}

/// External links per 1,000 words: 2.0 or more passes, 1.0 or more warns, below 1.0 fails.
fn citation_density(f: &PageFacts, url: Option<&str>, out: &mut Vec<Finding>) {
    if f.words == 0 {
        return;
    }
    let own = url::Url::parse(&f.page.url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string));
    let external = f
        .anchors
        .iter()
        .filter_map(|a| a.abs.as_deref())
        .filter_map(|abs| url::Url::parse(abs).ok())
        .filter(|u| u.scheme().starts_with("http") && u.host_str() != own.as_deref())
        .count();
    let density = external as f64 * 1000.0 / f.words as f64;
    let message = format!(
        "{external} external link(s) in {} words: {density:.1} per 1,000 words (2.0 expected)",
        f.words
    );
    if density >= 2.0 {
        return;
    }
    if density >= 1.0 {
        out.push(warn("GEO_CITATION_DENSITY", message, url, false));
    } else {
        out.push(at(
            SignalSeverity::Fail,
            "GEO_CITATION_DENSITY",
            message,
            url,
        ));
    }
}

/// Pass: a mailto or tel link, a link whose href or text names contact (contact, kontakt,
/// iletişim), or an email address in the text. Fail otherwise.
fn contact_info(f: &PageFacts, url: Option<&str>, out: &mut Vec<Finding>) {
    let lower = f.page.html.to_ascii_lowercase();
    let link = lower.contains("href=\"mailto:") || lower.contains("href=\"tel:");
    let named = f.anchors.iter().any(|a| {
        let t = format!("{} {}", a.href, a.text).to_lowercase();
        ["contact", "kontakt", "iletişim", "iletisim"]
            .iter()
            .any(|w| t.contains(w))
    });
    let email = f.text.split_whitespace().any(|w| {
        w.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty() && domain.contains('.') && !domain.ends_with('.')
        })
    });
    if link || named || email {
        return;
    }
    out.push(at(
        SignalSeverity::Fail,
        "GEO_CONTACT_INFO_MISSING",
        "No contact details: no mailto or tel link, no contact link, and no email address in the text".to_string(),
        url,
    ));
}

/// English pages: sentences with a first-person pronoun. Pass at 2 or more, warn at 1, fail at 0.
/// Pages with fewer than 50 words, and pages in another language, are not judged.
fn first_person(f: &PageFacts, url: Option<&str>, out: &mut Vec<Finding>) {
    let english = f
        .page
        .analysis
        .lang
        .as_deref()
        .map_or(true, |l| l.to_ascii_lowercase().starts_with("en"));
    if !english || f.words < 50 {
        return;
    }
    const PRONOUNS: &[&str] = &[
        "i", "i'm", "i've", "i'd", "my", "me", "we", "we're", "our", "us",
    ];
    let n = f
        .text
        .split(|c: char| c == '.' || c == '!' || c == '?')
        .filter(|s| {
            s.split_whitespace().any(|w| {
                let w = w
                    .trim_matches(|c: char| !c.is_alphanumeric() && c != '\'')
                    .to_ascii_lowercase();
                PRONOUNS.contains(&w.as_str())
            })
        })
        .count();
    let message = format!("{n} first-person sentence(s) in the copy (2 expected)");
    if n >= 2 {
        return;
    }
    if n == 1 {
        out.push(warn("GEO_FIRST_PERSON_LOW", message, url, false));
    } else {
        out.push(at(
            SignalSeverity::Fail,
            "GEO_FIRST_PERSON_LOW",
            message,
            url,
        ));
    }
}

/// Days since 1970-01-01 of a civil date.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The newest ISO date (YYYY-MM-DD) among JSON-LD dates, time elements and article dates.
fn newest_date_days(f: &PageFacts) -> Option<i64> {
    let mut dates: Vec<String> = Vec::new();
    for key in ["datePublished", "dateModified"] {
        dates.extend(json_strings(&f.page.html, key));
    }
    let lower = f.page.html.to_ascii_lowercase();
    for part in lower.split("<time").skip(1) {
        if let Some(v) = part
            .split("datetime=\"")
            .nth(1)
            .and_then(|r| r.split('"').next())
        {
            dates.push(v.to_string());
        }
    }
    for key in ["article:published_time", "article:modified_time"] {
        if let Some(v) = f.page.analysis.og.get(key) {
            dates.push(v.clone());
        }
    }
    dates
        .iter()
        .filter_map(|d| {
            let b = d.trim().as_bytes();
            if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
                return None;
            }
            let y: i64 = d.get(0..4)?.parse().ok()?;
            let m: i64 = d.get(5..7)?.parse().ok()?;
            let day: i64 = d.get(8..10)?.parse().ok()?;
            Some(days_from_civil(y, m, day))
        })
        .max()
}

/// Today as days since 1970-01-01, from the system clock.
fn today_days() -> i64 {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    secs.div_euclid(86_400)
}

/// Age of the newest date: 365 days or less passes, 366 to 730 warns, beyond or none fails.
fn freshness_age(f: &PageFacts, url: Option<&str>, out: &mut Vec<Finding>) {
    if !f.content {
        return;
    }
    match newest_date_days(f) {
        Some(d) => {
            let age = today_days() - d;
            if age <= 365 {
                return;
            }
            let message = format!("Newest date is {age} days old (365 or less expected)");
            if age <= 730 {
                out.push(warn("GEO_FRESHNESS_AGE", message, url, false));
            } else {
                out.push(at(SignalSeverity::Fail, "GEO_FRESHNESS_AGE", message, url));
            }
        }
        None => out.push(at(
            SignalSeverity::Fail,
            "GEO_FRESHNESS_AGE",
            "No dated signal on the page, so its age is unknown".to_string(),
            url,
        )),
    }
}

/// Pass: a privacy link and a terms link (href or text). Warn: one of the two. Fail: neither.
fn privacy_terms(f: &PageFacts, url: Option<&str>, out: &mut Vec<Finding>) {
    let hit = |words: &[&str]| {
        f.anchors.iter().any(|a| {
            let t = format!("{} {}", a.href, a.text).to_lowercase();
            words.iter().any(|w| t.contains(w))
        })
    };
    let privacy = hit(&["privacy"]);
    let terms = hit(&["terms", "tos", "conditions"]);
    match (privacy, terms) {
        (true, true) => {}
        (false, false) => out.push(at(
            SignalSeverity::Fail,
            "GEO_PRIVACY_TERMS_LINKS",
            "Neither a privacy nor a terms link on the page".to_string(),
            url,
        )),
        (true, false) => out.push(warn(
            "GEO_PRIVACY_TERMS_LINKS",
            "No terms link on the page",
            url,
            false,
        )),
        (false, true) => out.push(warn(
            "GEO_PRIVACY_TERMS_LINKS",
            "No privacy link on the page",
            url,
            false,
        )),
    }
}

/// Pass: a blockquote or q element. Fail otherwise.
fn quotations(f: &PageFacts, url: Option<&str>, out: &mut Vec<Finding>) {
    let lower = f.page.html.to_ascii_lowercase();
    if lower.contains("<blockquote") || lower.contains("<q>") || lower.contains("<q ") {
        return;
    }
    out.push(at(
        SignalSeverity::Fail,
        "GEO_QUOTATIONS_MISSING",
        "No blockquote or q element on the page".to_string(),
        url,
    ));
}

/// Numeric tokens (with optional currency, percent, million, billion or k) per 1,000 words:
/// 3 or more passes, 1.5 or more warns, below 1.5 fails.
fn statistic_density(f: &PageFacts, url: Option<&str>, out: &mut Vec<Finding>) {
    if f.words == 0 {
        return;
    }
    let numeric = visible_text(&f.page.html)
        .split_whitespace()
        .filter(|w| {
            let core = w.trim_matches(|c: char| {
                !c.is_alphanumeric()
                    && c != '%'
                    && c != '$'
                    && c != '€'
                    && c != '£'
                    && c != '.'
                    && c != ','
            });
            core.chars().any(|c| c.is_ascii_digit())
        })
        .count();
    let density = numeric as f64 * 1000.0 / f.words as f64;
    let message = format!(
        "{numeric} numeric token(s) in {} words: {density:.1} per 1,000 words (3 expected)",
        f.words
    );
    if density >= 3.0 {
        return;
    }
    if density >= 1.5 {
        out.push(warn("GEO_STATISTIC_DENSITY", message, url, false));
    } else {
        out.push(at(
            SignalSeverity::Fail,
            "GEO_STATISTIC_DENSITY",
            message,
            url,
        ));
    }
}

/// Distinct external hosts classed as authority: 2 or more passes, 1 warns, 0 fails.
fn authority_links(f: &PageFacts, url: Option<&str>, out: &mut Vec<Finding>) {
    let own = url::Url::parse(&f.page.url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string));
    let mut hosts: Vec<String> = f
        .anchors
        .iter()
        .filter_map(|a| a.abs.as_deref())
        .filter_map(|abs| url::Url::parse(abs).ok())
        .filter_map(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
        .filter(|h| Some(h.as_str()) != own.as_deref())
        .filter(|h| super::eeat::authoritative_host(h))
        .collect();
    hosts.sort();
    hosts.dedup();
    let n = hosts.len();
    if n >= 2 {
        return;
    }
    let message = format!("{n} authoritative external host(s) linked (2 expected)");
    if n == 1 {
        out.push(warn("GEO_AUTHORITY_LINKS", message, url, false));
    } else {
        out.push(at(
            SignalSeverity::Fail,
            "GEO_AUTHORITY_LINKS",
            message,
            url,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::by_line_pattern;

    #[test]
    fn by_line_needs_two_capitalised_words_after_by() {
        assert!(by_line_pattern("Posted today. By Ana Reyes and more"));
        assert!(!by_line_pattern("By the way, buy it now"));
        assert!(!by_line_pattern("written by ana reyes"));
    }

    #[test]
    fn days_from_civil_counts_from_the_epoch() {
        assert_eq!(super::days_from_civil(1970, 1, 1), 0);
        assert_eq!(super::days_from_civil(1970, 1, 2), 1);
        assert_eq!(
            super::days_from_civil(2000, 3, 1) - super::days_from_civil(2000, 2, 28),
            2
        );
    }
}
