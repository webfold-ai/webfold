//! Local-business rules: NAP consistency across the crawl (telephone and street address), geo
//! meta tags on business pages, and location hub pages. The consistency checks stay silent
//! unless at least ten pages declare the value and one value holds 70% of them.

use std::collections::{HashMap, HashSet};

use super::scan::{
    collapse, first_segment, meta_contents, norm_words, presence, warn, PageFacts, Presence,
    LOCAL_TYPES,
};
use crate::seo_audit::{Finding, SiteInputs};

const GEO_META: &[&str] = &["geo.region", "geo.placename", "geo.position", "icbm"];
const SERVICE_AREA: &[&str] = &[
    "location",
    "locations",
    "service-area",
    "service-areas",
    "area-served",
    "areas-served",
    "cities",
    "neighborhood",
    "neighborhoods",
];

/// One page's value for a NAP field: the comparison key and the form it was written in.
struct Sample<'a> {
    url: &'a str,
    key: String,
    form: String,
}

/// Page-level local-business checks.
pub(super) fn page(f: &PageFacts, out: &mut Vec<Finding>) {
    if f.has_type(LOCAL_TYPES) && meta_contents(&f.page.html, GEO_META).is_empty() {
        out.push(warn(
            "LOCAL_GEO_META_MISSING",
            "Business page (LocalBusiness schema) sets no geo.region, geo.placename, geo.position or ICBM meta tag",
            Some(f.page.url.as_str()),
            false,
        ));
    }
    // A coordinate pair outside the latitude and longitude ranges is wrong on any page that sets it.
    for value in meta_contents(&f.page.html, &["geo.position", "icbm"]) {
        if !coordinates_in_range(&value) {
            out.push(warn(
                "LOCAL_GEO_META_INVALID",
                format!("Geo meta coordinates \"{}\" are outside latitude -90..90 and longitude -180..180", value.trim()),
                Some(f.page.url.as_str()),
                true,
            ));
        }
    }
}

/// Whether `value` reads as `lat;lon` or `lat, lon` with both numbers in range.
fn coordinates_in_range(value: &str) -> bool {
    let parts: Vec<f64> = value
        .split([';', ','])
        .filter_map(|p| p.trim().parse::<f64>().ok())
        .collect();
    match parts.as_slice() {
        [lat, lon] => (-90.0..=90.0).contains(lat) && (-180.0..=180.0).contains(lon),
        _ => true,
    }
}

/// Site-wide NAP and location checks over the OK pages.
pub(super) fn site(inputs: &SiteInputs, facts: &[PageFacts], out: &mut Vec<Finding>) {
    let phones: Vec<Sample> = facts
        .iter()
        .filter_map(|f| {
            phone_sample(f).map(|(key, form)| Sample {
                url: f.page.url.as_str(),
                key,
                form,
            })
        })
        .collect();
    if let Some((norm, others, forms)) = consistency(&phones) {
        if let Some(example) = others.first() {
            out.push(warn(
                "LOCAL_NAP_PHONE_MISMATCH",
                format!(
                    "{} page(s) show a different phone number to the site norm \"{norm}\", e.g. {example}",
                    others.len()
                ),
                None,
                true,
            ));
        }
        if forms > 1 {
            out.push(warn(
                "LOCAL_NAP_FORMAT_DRIFT",
                format!("The same phone number is written {forms} different ways across the site"),
                None,
                true,
            ));
        }
    }

    let addresses: Vec<Sample> = facts
        .iter()
        .filter_map(|f| {
            address_sample(f).map(|(key, form)| Sample {
                url: f.page.url.as_str(),
                key,
                form,
            })
        })
        .collect();
    if let Some((norm, others, _)) = consistency(&addresses) {
        if let Some(example) = others.first() {
            out.push(warn(
                "LOCAL_NAP_ADDRESS_MISMATCH",
                format!(
                    "{} page(s) show a different street address to the site norm \"{norm}\", e.g. {example}",
                    others.len()
                ),
                None,
                true,
            ));
        }
    }

    if facts.iter().any(|f| f.has_type(LOCAL_TYPES))
        && matches!(
            presence(
                inputs,
                facts,
                |p| SERVICE_AREA.contains(&first_segment(p)),
                |_| false
            ),
            Presence::Missing
        )
    {
        out.push(warn(
            "LOCAL_SERVICE_AREA_MISSING",
            "Business schema is declared but no location or service-area hub (/locations, /service-areas, /cities) was found",
            None,
            false,
        ));
    }
}

/// The first `tel:` link of a page: (last seven digits, the number as written).
fn phone_sample(f: &PageFacts) -> Option<(String, String)> {
    let link = f
        .anchors
        .iter()
        .find(|a| a.href.to_ascii_lowercase().starts_with("tel:"))?;
    let target = link.href.get(4..)?;
    let digits: String = target.chars().filter(char::is_ascii_digit).collect();
    if digits.len() < 7 {
        return None;
    }
    let written = if link.text.chars().filter(char::is_ascii_digit).count() >= 7 {
        link.text.as_str()
    } else {
        target
    };
    let form: String = written
        .chars()
        .filter(|c| c.is_ascii_digit() || "+()./- ".contains(*c))
        .collect();
    Some((digits[digits.len() - 7..].to_string(), collapse(&form)))
}

/// The first street address of a page's JSON-LD: (normalised key, the address as written).
fn address_sample(f: &PageFacts) -> Option<(String, String)> {
    let raw = f.json_values("streetAddress").into_iter().next()?;
    let key = norm_words(&raw);
    (!key.is_empty()).then(|| (key, collapse(&raw)))
}

/// The dominant key with its display form, the URLs whose key differs, and how many distinct
/// forms the dominant key was written in. `None` when there are fewer than ten samples or the
/// top key holds less than 70% of them.
fn consistency<'a>(samples: &[Sample<'a>]) -> Option<(String, Vec<&'a str>, usize)> {
    if samples.len() < 10 {
        return None;
    }
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for s in samples {
        *counts.entry(s.key.as_str()).or_insert(0) += 1;
    }
    let (top, n) = counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))?;
    if n * 100 < samples.len() * 70 {
        return None;
    }
    let norm = samples.iter().find(|s| s.key == top)?.form.clone();
    let others: Vec<&'a str> = samples
        .iter()
        .filter(|s| s.key != top)
        .map(|s| s.url)
        .collect();
    let forms: HashSet<&str> = samples
        .iter()
        .filter(|s| s.key == top)
        .map(|s| s.form.as_str())
        .collect();
    Some((norm, others, forms.len()))
}

#[cfg(test)]
mod tests {
    use super::super::testutil::{codes, page, site};

    fn business(tel_text: &str, tel_href: &str) -> String {
        format!(
            "<html><head><script type=\"application/ld+json\">{{\"@type\": \"LocalBusiness\", \"name\": \"Shop\", \"address\": {{\"streetAddress\": \"1 Main St\"}}}}</script></head>\
             <body><main><a href=\"{tel_href}\">{tel_text}</a><p>Hours and so on.</p></main></body></html>"
        )
    }

    #[test]
    fn a_stray_phone_number_is_a_mismatch() {
        let mut pages = Vec::new();
        for i in 0..9 {
            pages.push(page(
                &format!("https://x.test/p{i}"),
                &business("(415) 555-0142", "tel:+14155550142"),
            ));
        }
        pages.push(page(
            "https://x.test/odd",
            &business("(415) 555-0199", "tel:+14155550199"),
        ));
        let c = codes(&site(pages));
        assert!(c.contains(&"LOCAL_NAP_PHONE_MISMATCH"));
        assert!(!c.contains(&"LOCAL_NAP_FORMAT_DRIFT"));
    }

    #[test]
    fn one_number_written_two_ways_is_format_drift() {
        let mut pages = Vec::new();
        for i in 0..9 {
            pages.push(page(
                &format!("https://x.test/p{i}"),
                &business("(415) 555-0142", "tel:+14155550142"),
            ));
        }
        pages.push(page(
            "https://x.test/odd",
            &business("415.555.0142", "tel:+14155550142"),
        ));
        let c = codes(&site(pages));
        assert!(c.contains(&"LOCAL_NAP_FORMAT_DRIFT"));
        assert!(!c.contains(&"LOCAL_NAP_PHONE_MISMATCH"));
    }

    #[test]
    fn too_few_pages_stay_silent() {
        let pages = vec![
            page(
                "https://x.test/a",
                &business("(415) 555-0142", "tel:+14155550142"),
            ),
            page(
                "https://x.test/b",
                &business("(415) 555-0199", "tel:+14155550199"),
            ),
        ];
        assert!(!codes(&site(pages))
            .iter()
            .any(|c| c.starts_with("LOCAL_NAP")));
    }

    #[test]
    fn business_pages_need_geo_meta_and_a_service_area_hub() {
        let pages = vec![page(
            "https://x.test/",
            &business("Call", "tel:+14155550142"),
        )];
        let c = codes(&site(pages));
        assert!(c.contains(&"LOCAL_GEO_META_MISSING"));
        assert!(c.contains(&"LOCAL_SERVICE_AREA_MISSING"));

        let with_meta = "<meta name=\"geo.region\" content=\"US-CA\"><script type=\"application/ld+json\">{\"@type\": \"LocalBusiness\"}</script><p>x</p>";
        let pages = vec![
            page("https://x.test/", with_meta),
            page("https://x.test/locations", "<p>Our sites</p>"),
        ];
        let c = codes(&site(pages));
        assert!(!c.contains(&"LOCAL_GEO_META_MISSING"));
        assert!(!c.contains(&"LOCAL_SERVICE_AREA_MISSING"));
    }

    fn addressed(street: &str) -> String {
        format!(
            "<html><head><script type=\"application/ld+json\">{{\"@type\": \"LocalBusiness\", \"address\": {{\"streetAddress\": \"{street}\"}}}}</script></head><body><main>Shop</main></body></html>"
        )
    }

    #[test]
    fn a_different_street_address_is_a_mismatch() {
        let mut pages: Vec<_> = (0..9)
            .map(|i| page(&format!("https://x.test/p{i}"), &addressed("1 Main St")))
            .collect();
        pages.push(page("https://x.test/odd", &addressed("9 Other Rd")));
        assert!(codes(&site(pages)).contains(&"LOCAL_NAP_ADDRESS_MISMATCH"));

        let same: Vec<_> = (0..10)
            .map(|i| page(&format!("https://x.test/p{i}"), &addressed("1 Main St")))
            .collect();
        assert!(!codes(&site(same)).contains(&"LOCAL_NAP_ADDRESS_MISMATCH"));
    }
}
