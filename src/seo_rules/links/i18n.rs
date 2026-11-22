//! i18n rules: the page's language attribute, hreflang annotations and how they point at other
//! crawled pages, and spelling mixes. A hreflang target is judged only when the crawl fetched it.

use std::collections::{BTreeSet, HashMap, HashSet};

use super::scan;
use super::{flag, noindex, Parsed, Site};
use crate::crawl_plan::{normalize, resolve};
use crate::seo_audit::{CrawledPage, Finding};
use crate::seo_rules::header_of;

/// British and American spellings of the same words. Both on one page is a locale mix.
const SPELLING_PAIRS: [(&str, &str); 8] = [
    ("colour", "color"),
    ("centre", "center"),
    ("behaviour", "behavior"),
    ("favourite", "favorite"),
    ("licence", "license"),
    ("organise", "organize"),
    ("analyse", "analyze"),
    ("optimise", "optimize"),
];

pub(super) fn page_checks(p: &Parsed, out: &mut Vec<Finding>) {
    let url = p.page.url.as_str();
    let own = p.key();
    let entries = hreflang_entries(p);
    let html_lang = p
        .page
        .analysis
        .lang
        .as_deref()
        .map(str::trim)
        .filter(|l| !l.is_empty());

    if let Some(lang) = html_lang {
        if !valid_lang(lang) {
            let message = format!("lang=\"{lang}\" is not a language code such as en or en-US");
            out.push(flag("i18n", "I18N_LANG_FORMAT", message, Some(url), false));
        }
    }

    if !entries.is_empty()
        && header_of(&p.page.headers, "link")
            .is_some_and(|v| v.to_ascii_lowercase().contains("hreflang"))
    {
        let message = "hreflang is declared both in the HTML and in a Link header; use one method"
            .to_string();
        out.push(flag(
            "i18n",
            "I18N_HREFLANG_MULTIPLE_METHODS",
            message,
            Some(url),
            false,
        ));
    }

    let self_entry = entries.iter().find(|(_, href)| normalize(href) == own);
    if let (Some((code, _)), Some(lang)) = (self_entry, html_lang) {
        let code_lang = code.split('-').next().unwrap_or("");
        let page_lang = lang.split('-').next().unwrap_or("").to_ascii_lowercase();
        if code != "x-default" && !code_lang.is_empty() && code_lang != page_lang {
            let message = format!("hreflang says {code} for this page, but its lang is {lang}");
            out.push(flag(
                "i18n",
                "I18N_HREFLANG_LANG_MISMATCH",
                message,
                Some(url),
                true,
            ));
        }
    }

    let x_default = entries.iter().find(|(c, _)| c == "x-default");
    if let (Some((_, x_href)), Some((_, self_href))) = (x_default, self_entry) {
        if normalize(x_href) != normalize(self_href) {
            let message =
                "The language annotation for this page does not point at the x-default URL"
                    .to_string();
            out.push(flag(
                "i18n",
                "I18N_HREFLANG_XDEFAULT_DIFFERS",
                message,
                Some(url),
                false,
            ));
        }
    }

    let text = scan::visible_text(p.html()).to_ascii_lowercase();
    let tokens: HashSet<&str> = text.split(|c: char| !c.is_ascii_alphabetic()).collect();
    let mixed: Vec<String> = SPELLING_PAIRS
        .iter()
        .filter(|(a, b)| tokens.contains(a) && tokens.contains(b))
        .map(|(a, b)| format!("{a}/{b}"))
        .collect();
    if !mixed.is_empty() {
        let message = format!(
            "Page uses both British and American spellings: {}",
            mixed.join(", ")
        );
        out.push(flag(
            "i18n",
            "I18N_LOCALE_MIXING",
            message,
            Some(url),
            false,
        ));
    }
}

/// Site-level i18n checks: a multilingual site with no hreflang, and each annotation's target.
pub(super) fn site_checks(site: &Site, out: &mut Vec<Finding>) {
    let all: HashMap<String, &CrawledPage> = site
        .inputs
        .pages
        .iter()
        .filter_map(|p| normalize(&p.url).map(|k| (k, p)))
        .collect();

    let langs: BTreeSet<String> = site
        .pages
        .iter()
        .filter_map(|p| p.page.analysis.lang.as_deref())
        .map(|l| l.split('-').next().unwrap_or("").to_ascii_lowercase())
        .filter(|l| !l.is_empty())
        .collect();
    let any_hreflang = site.pages.iter().any(|p| !hreflang_entries(p).is_empty());
    if langs.len() >= 2 && !any_hreflang {
        let message = format!(
            "Pages declare different languages ({}) but none has hreflang annotations",
            langs.iter().cloned().collect::<Vec<_>>().join(", ")
        );
        out.push(flag("i18n", "I18N_HREFLANG_MISSING", message, None, true));
    }

    for p in &site.pages {
        let url = p.page.url.as_str();
        let Some(own) = p.key() else { continue };
        for (_, href) in hreflang_entries(p) {
            let Some(target_key) = normalize(&href) else {
                continue;
            };
            if target_key == own {
                continue;
            }
            if let Some(target) = site.by_key(&target_key) {
                let links_back = hreflang_entries(target)
                    .iter()
                    .any(|(_, h)| normalize(h).as_deref() == Some(own.as_str()));
                if !links_back {
                    let message =
                        format!("hreflang target {target_key} does not link back to this page");
                    out.push(flag(
                        "i18n",
                        "I18N_HREFLANG_NO_RETURN",
                        message,
                        Some(url),
                        true,
                    ));
                }
                if noindex(target.page) {
                    let message = format!(
                        "hreflang target {target_key} is noindex, so search engines ignore it"
                    );
                    out.push(flag(
                        "i18n",
                        "I18N_HREFLANG_TO_NOINDEX",
                        message,
                        Some(url),
                        true,
                    ));
                }
                let canonical = target
                    .page
                    .analysis
                    .canonical
                    .as_deref()
                    .and_then(|c| resolve(&target.page.url, c))
                    .and_then(|c| normalize(&c));
                if canonical.is_some_and(|c| c != target_key) {
                    let message =
                        format!("hreflang target {target_key} canonicalises to another URL");
                    out.push(flag(
                        "i18n",
                        "I18N_HREFLANG_TO_NON_CANONICAL",
                        message,
                        Some(url),
                        true,
                    ));
                }
            }
            if let Some(t) = all.get(&target_key) {
                if t.status == 0 || t.status >= 400 {
                    let message = format!(
                        "hreflang target {target_key} answers with status {}",
                        t.status
                    );
                    out.push(flag(
                        "i18n",
                        "I18N_HREFLANG_TO_BROKEN",
                        message,
                        Some(url),
                        true,
                    ));
                }
            }
        }
    }

    for p in &site.pages {
        let Some(own) = p.key() else { continue };
        for (code, href) in hreflang_entries(p) {
            let Some(target_key) = normalize(&href) else {
                continue;
            };
            if target_key == own || valid_hreflang(&code) {
                continue;
            }
            if let Some(target) = site.by_key(&target_key) {
                let message = format!(
                    "{} annotates this page with the invalid language code {code}",
                    p.page.url
                );
                out.push(flag(
                    "i18n",
                    "I18N_HREFLANG_INCOMING_INVALID",
                    message,
                    Some(target.page.url.as_str()),
                    true,
                ));
            }
        }
    }
}

/// The hreflang annotations of a page: (lowercase language code, absolute target URL).
pub(super) fn hreflang_entries(p: &Parsed) -> Vec<(String, String)> {
    let url = p.page.url.as_str();
    p.named("link")
        .into_iter()
        .filter(|l| {
            l.attr("rel").is_some_and(|r| {
                r.split_ascii_whitespace()
                    .any(|t| t.eq_ignore_ascii_case("alternate"))
            })
        })
        .filter_map(|l| {
            let code = l.attr("hreflang")?.trim().to_ascii_lowercase();
            let href = resolve(url, l.attr("href")?.trim())?;
            Some((code, href))
        })
        .collect()
}

/// `xx` or `xx-XX`, as the lang attribute is written.
fn valid_lang(lang: &str) -> bool {
    let b = lang.as_bytes();
    let two_lower = |s: &[u8]| s.len() == 2 && s.iter().all(u8::is_ascii_lowercase);
    match b.len() {
        2 => two_lower(b),
        5 => two_lower(&b[..2]) && b[2] == b'-' && b[3..].iter().all(u8::is_ascii_uppercase),
        _ => false,
    }
}

/// A language code as hreflang takes it: a language, an optional script, an optional region, or
/// `x-default`. Structure only; the region is not checked against the ISO list.
fn valid_hreflang(code: &str) -> bool {
    if code == "x-default" {
        return true;
    }
    let mut parts = code.split('-');
    let Some(lang) = parts.next() else {
        return false;
    };
    if !(2..=3).contains(&lang.len()) || !lang.bytes().all(|c| c.is_ascii_lowercase()) {
        return false;
    }
    let mut rest: Vec<&str> = parts.collect();
    if rest
        .first()
        .is_some_and(|s| s.len() == 4 && s.bytes().all(|c| c.is_ascii_alphabetic()))
    {
        rest.remove(0);
    }
    match rest.as_slice() {
        [] => true,
        [region] => {
            (region.len() == 2 && region.bytes().all(|c| c.is_ascii_alphabetic()))
                || (region.len() == 3 && region.bytes().all(|c| c.is_ascii_digit()))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::support::{has, page, run, site};
    use super::*;

    fn alt(code: &str, href: &str) -> String {
        format!(r#"<link rel="alternate" hreflang="{code}" href="{href}">"#)
    }

    fn lang(mut p: CrawledPage, code: &str) -> CrawledPage {
        p.analysis.lang = Some(code.into());
        p
    }

    #[test]
    fn lang_attribute_format_is_advisory() {
        assert!(has(
            &run(&site(vec![lang(
                page("https://ex.test/", "<p>x</p>"),
                "en_US"
            )])),
            "I18N_LANG_FORMAT"
        ));
        assert!(!has(
            &run(&site(vec![lang(
                page("https://ex.test/", "<p>x</p>"),
                "en-US"
            )])),
            "I18N_LANG_FORMAT"
        ));
        assert!(!has(
            &run(&site(vec![lang(
                page("https://ex.test/", "<p>x</p>"),
                "fr"
            )])),
            "I18N_LANG_FORMAT"
        ));
    }

    #[test]
    fn multilingual_site_without_hreflang_is_flagged() {
        let en = lang(page("https://ex.test/", "<p>x</p>"), "en");
        let fr = lang(page("https://ex.test/fr", "<p>x</p>"), "fr");
        assert!(has(&run(&site(vec![en, fr])), "I18N_HREFLANG_MISSING"));
        let en2 = lang(page("https://ex.test/", &alt("fr", "/fr")), "en");
        let fr2 = lang(page("https://ex.test/fr", &alt("en", "/")), "fr");
        assert!(!has(&run(&site(vec![en2, fr2])), "I18N_HREFLANG_MISSING"));
    }

    #[test]
    fn annotations_must_link_back() {
        let a = page("https://ex.test/", &alt("fr", "/fr"));
        let b = page("https://ex.test/fr", "<p>no back link</p>");
        assert!(has(&run(&site(vec![a, b])), "I18N_HREFLANG_NO_RETURN"));
        let a2 = page("https://ex.test/", &alt("fr", "/fr"));
        let b2 = page("https://ex.test/fr", &alt("en", "/"));
        assert!(!has(&run(&site(vec![a2, b2])), "I18N_HREFLANG_NO_RETURN"));
    }

    #[test]
    fn annotations_must_not_target_noindex_or_non_canonical_or_broken_pages() {
        let mut noindex_target = page("https://ex.test/fr", &alt("en", "/"));
        noindex_target.analysis.robots = Some("noindex".into());
        let a = page("https://ex.test/", &alt("fr", "/fr"));
        assert!(has(
            &run(&site(vec![a, noindex_target])),
            "I18N_HREFLANG_TO_NOINDEX"
        ));

        let mut canonical_elsewhere = page("https://ex.test/fr", &alt("en", "/"));
        canonical_elsewhere.analysis.canonical = Some("https://ex.test/other".into());
        let a = page("https://ex.test/", &alt("fr", "/fr"));
        assert!(has(
            &run(&site(vec![a, canonical_elsewhere])),
            "I18N_HREFLANG_TO_NON_CANONICAL"
        ));

        let mut broken = page("https://ex.test/fr", "");
        broken.status = 404;
        let a = page("https://ex.test/", &alt("fr", "/fr"));
        assert!(has(&run(&site(vec![a, broken])), "I18N_HREFLANG_TO_BROKEN"));
    }

    #[test]
    fn page_language_must_match_its_own_hreflang_code() {
        let a = lang(page("https://ex.test/", &alt("fr", "/")), "en");
        assert!(has(&run(&site(vec![a])), "I18N_HREFLANG_LANG_MISMATCH"));
        let b = lang(page("https://ex.test/", &alt("en", "/")), "en");
        assert!(!has(&run(&site(vec![b])), "I18N_HREFLANG_LANG_MISMATCH"));
    }

    #[test]
    fn hreflang_in_html_and_headers_is_advisory_when_both_appear() {
        let mut p = page("https://ex.test/", &alt("en", "/"));
        p.headers = vec![(
            "Link".into(),
            "<https://ex.test/>; rel=\"alternate\"; hreflang=\"en\"".into(),
        )];
        assert!(has(&run(&site(vec![p])), "I18N_HREFLANG_MULTIPLE_METHODS"));
    }

    #[test]
    fn x_default_must_match_the_page_annotation() {
        let html = format!("{}{}", alt("en", "/"), alt("x-default", "/intl"));
        assert!(has(
            &run(&site(vec![page("https://ex.test/", &html)])),
            "I18N_HREFLANG_XDEFAULT_DIFFERS"
        ));
        let same = format!("{}{}", alt("en", "/"), alt("x-default", "/"));
        assert!(!has(
            &run(&site(vec![page("https://ex.test/", &same)])),
            "I18N_HREFLANG_XDEFAULT_DIFFERS"
        ));
    }

    #[test]
    fn invalid_codes_are_reported_on_the_annotated_target() {
        let a = page("https://ex.test/", &alt("english", "/b"));
        let b = page("https://ex.test/b", "<p>b</p>");
        let findings = run(&site(vec![a, b]));
        let f = findings
            .iter()
            .find(|f| f.code == "I18N_HREFLANG_INCOMING_INVALID");
        assert_eq!(f.and_then(|f| f.url.as_deref()), Some("https://ex.test/b"));
    }

    #[test]
    fn spelling_mixes_are_advisory() {
        assert!(has(
            &run(&site(vec![page(
                "https://ex.test/",
                "<p>colour and color</p>"
            )])),
            "I18N_LOCALE_MIXING"
        ));
        assert!(!has(
            &run(&site(vec![page("https://ex.test/", "<p>colour only</p>")])),
            "I18N_LOCALE_MIXING"
        ));
    }

    #[test]
    fn helpers_check_codes_and_languages() {
        assert!(valid_lang("en"));
        assert!(valid_lang("pt-BR"));
        assert!(!valid_lang("en_US"));
        assert!(valid_hreflang("zh-hant-tw"));
        assert!(valid_hreflang("es-419"));
        assert!(valid_hreflang("x-default"));
        assert!(!valid_hreflang("english"));
        assert!(!valid_hreflang("en-usa-x"));
    }
}
