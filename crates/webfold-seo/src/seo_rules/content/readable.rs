//! Reading level, reading time, embedded media and heading structure of the visible copy.

use super::{text, warn, Ctx, CONTENT};
use crate::seo_audit::Finding;
use crate::seo_rules::info;

/// Flesch reading ease below which the copy is reported. RustySEO passes Standard (60) and easier.
const READING_EASE_FLOOR: f64 = 60.0;
/// Reading time, in whole minutes, at which a page is reported as long.
const READING_MINUTES_LIMIT: usize = 10;
const WORDS_PER_MINUTE: usize = 250;
/// Word count from which a page without subheadings or lists counts as one unbroken run of prose.
const UNSTRUCTURED_MIN_WORDS: usize = 300;

/// Runs every check in this module over one judgeable page.
pub(super) fn run(ctx: &Ctx<'_>, out: &mut Vec<Finding>) {
    reading_level(ctx, out);
    reading_time(ctx, out);
    media(ctx, out);
    structure(ctx, out);
}

/// The page's declared language is English, or none is declared. The Flesch formula is English only.
fn english(ctx: &Ctx<'_>) -> bool {
    let lang = ctx
        .doc
        .opens("html")
        .into_iter()
        .find_map(|(_, t)| t.attr("lang"))
        .unwrap_or("")
        .trim();
    lang.is_empty()
        || lang
            .split(['-', '_'])
            .next()
            .is_some_and(|primary| primary.eq_ignore_ascii_case("en"))
}

fn reading_level(ctx: &Ctx<'_>, out: &mut Vec<Finding>) {
    if !english(ctx) {
        return;
    }
    let Some(score) = text::flesch(&ctx.doc.visible()) else {
        return;
    };
    if score < READING_EASE_FLOOR {
        warn(
            out,
            CONTENT,
            "CONTENT_READING_LEVEL",
            format!(
                "Estimated Flesch reading ease is {score:.0} (aim for {READING_EASE_FLOOR:.0} or more; the estimate uses a vowel-group syllable count)"
            ),
            Some(ctx.page.url.as_str()),
            false,
        );
    }
}

fn reading_time(ctx: &Ctx<'_>, out: &mut Vec<Finding>) {
    let words = ctx.page.analysis.word_count;
    let minutes = words.div_ceil(WORDS_PER_MINUTE);
    if minutes >= READING_MINUTES_LIMIT {
        warn(
            out,
            CONTENT,
            "CONTENT_READING_TIME",
            format!(
                "About {minutes} minutes to read ({words} words at {WORDS_PER_MINUTE} per minute); consider splitting the page"
            ),
            Some(ctx.page.url.as_str()),
            false,
        );
    }
}

fn media(ctx: &Ctx<'_>, out: &mut Vec<Finding>) {
    let present = ["video", "iframe", "embed"]
        .iter()
        .any(|tag| ctx.doc.count_opens(tag) > 0);
    if !present {
        // An observation: a guide does not need media, so the absence is reported, not scored.
        out.push(info(
            CONTENT,
            "CONTENT_NO_MEDIA",
            "No video, iframe or embed on the page",
            Some(ctx.page.url.as_str()),
        ));
    }
}

/// A long page with no subheadings or lists is reported once; otherwise a page with no H2 is.
fn structure(ctx: &Ctx<'_>, out: &mut Vec<Finding>) {
    let url = Some(ctx.page.url.as_str());
    let headings = ctx.doc.headings();
    let has_lists = ["ul", "ol", "dl", "table"]
        .iter()
        .any(|tag| ctx.doc.count_opens(tag) > 0);
    let words = ctx.page.analysis.word_count;
    if words >= UNSTRUCTURED_MIN_WORDS && !has_lists && !headings.iter().any(|h| h.level >= 2) {
        warn(
            out,
            CONTENT,
            "CONTENT_UNSTRUCTURED",
            format!(
                "{words} words with no subheadings, lists or tables; readers and AI systems find sections by their headings"
            ),
            url,
            false,
        );
        return;
    }
    if !headings.iter().any(|h| h.level == 2) {
        warn(
            out,
            CONTENT,
            "CONTENT_H2_MISSING",
            "No H2 heading on the page",
            url,
            false,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{codes, healthy_body, inputs, test_page};
    use super::*;

    fn run_on(html: &str) -> std::collections::BTreeSet<&'static str> {
        let page = test_page("https://example.com/page", html);
        let site = inputs("https://example.com/", vec![page.clone()]);
        let ctx = Ctx::new(&site, &page, true);
        let mut out = Vec::new();
        run(&ctx, &mut out);
        codes(&out)
    }

    fn dense_prose() -> String {
        "Configuration requirements necessitate considerable comprehension of interdependent subsystems. "
            .repeat(20)
    }

    #[test]
    fn dense_copy_is_reported_and_plain_copy_is_not() {
        let dense = format!(
            "<html lang=\"en\"><head><title>x</title></head><body><h1>x</h1><h2>a</h2><p>{}</p></body></html>",
            dense_prose()
        );
        assert!(run_on(&dense).contains("CONTENT_READING_LEVEL"));
        let plain = format!(
            "<html lang=\"en\"><head><title>x</title></head><body><h1>x</h1><h2>a</h2><ul><li>b</li></ul><p>{}</p></body></html>",
            "Cats sit on mats. Dogs run in parks. ".repeat(40)
        );
        assert!(!run_on(&plain).contains("CONTENT_READING_LEVEL"));
    }

    #[test]
    fn reading_level_skips_non_english_pages() {
        let dense = format!(
            "<html lang=\"de\"><head><title>x</title></head><body><h1>x</h1><h2>a</h2><p>{}</p></body></html>",
            dense_prose()
        );
        assert!(!run_on(&dense).contains("CONTENT_READING_LEVEL"));
    }

    #[test]
    fn long_pages_are_reported_by_reading_time() {
        let long = format!(
            "<html lang=\"en\"><body><h1>x</h1><h2>a</h2><video></video><p>{}</p></body></html>",
            "word ".repeat(2600)
        );
        assert!(run_on(&long).contains("CONTENT_READING_TIME"));
        assert!(!run_on(&healthy_body("")).contains("CONTENT_READING_TIME"));
    }

    #[test]
    fn media_presence() {
        assert!(run_on(&healthy_body("")).contains("CONTENT_NO_MEDIA"));
        let with = healthy_body("<iframe src=\"https://example.com/v\"></iframe>");
        assert!(!run_on(&with).contains("CONTENT_NO_MEDIA"));
    }

    #[test]
    fn unstructured_long_prose_and_missing_h2() {
        let prose = format!(
            "<html lang=\"en\"><body><h1>Title here</h1><p>{}</p></body></html>",
            "Plain sentences keep going without breaks. ".repeat(70)
        );
        let got = run_on(&prose);
        assert!(got.contains("CONTENT_UNSTRUCTURED"), "{got:?}");
        assert!(!got.contains("CONTENT_H2_MISSING"), "{got:?}");

        let short = "<html lang=\"en\"><body><h1>Title here</h1><p>Short.</p></body></html>";
        let got = run_on(short);
        assert!(!got.contains("CONTENT_UNSTRUCTURED"));
        assert!(got.contains("CONTENT_H2_MISSING"));

        assert!(!run_on(&healthy_body("<h2>Section</h2>")).contains("CONTENT_H2_MISSING"));
    }
}
