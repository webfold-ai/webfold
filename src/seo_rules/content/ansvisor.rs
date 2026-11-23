//! Structure and length bands of the ansvisor incumbent: heading quality and coverage, heading
//! depth, word-count band, list and table structure, a YouTube embed, and the English Flesch
//! band. Each rule reads the page's markup and visible copy; none reads layout. Their thresholds
//! are the incumbent's own bands, so a page in the pass band gets no finding.

use super::html::Token;
use super::{fail, text, warn, Ctx, CONTENT};
use crate::seo_audit::Finding;

pub(super) fn run(ctx: &Ctx<'_>, out: &mut Vec<Finding>) {
    let url = Some(ctx.page.url.as_str());
    h1_quality(ctx, url, out);
    h2_coverage(ctx, url, out);
    heading_depth(ctx, url, out);
    length_band(ctx, url, out);
    lists(ctx, url, out);
    tables(ctx, url, out);
    youtube_embed(ctx, url, out);
    readability_band(ctx, url, out);
}

/// Visible heading texts of one level, in document order (hidden headings excluded).
fn heading_texts(ctx: &Ctx<'_>, level: u8) -> Vec<String> {
    ctx.doc
        .headings()
        .into_iter()
        .filter(|h| h.level == level && !h.hidden)
        .map(|h| h.text.trim().to_string())
        .collect()
}

/// Pass: exactly one h1 of 20 to 70 characters. Warn: an h1 of 10 to 90 characters. Fail: other.
fn h1_quality(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    let h1 = heading_texts(ctx, 1);
    let len = |s: &String| s.chars().count();
    if h1.len() == 1 && (20..=70).contains(&len(&h1[0])) {
        return;
    }
    let message = match h1.as_slice() {
        [] => "No visible h1 heading (exactly one of 20 to 70 characters is expected)".to_string(),
        [one] => format!("h1 is {} character(s), expected 20 to 70", len(one)),
        many => format!("{} h1 headings, expected exactly one", many.len()),
    };
    if h1.iter().any(|t| (10..=90).contains(&len(t))) && h1.len() == 1 {
        warn(out, CONTENT, "CONTENT_H1_QUALITY", message, url, false);
    } else {
        fail(out, CONTENT, "CONTENT_H1_QUALITY", message, url, false);
    }
}

/// An answer-engine format observation: reported, never scored. The label names what the incumbent
/// looks for, and the message starts with it.
fn observe(
    out: &mut Vec<Finding>,
    label: &str,
    code: &'static str,
    message: impl Into<String>,
    url: Option<&str>,
) {
    out.push(crate::seo_rules::info(
        "ai_readiness",
        code,
        format!("{label}: {}", message.into()),
        url,
    ));
}

/// Pass: three or more h2 headings. Warn: one or two. Fail: none.
fn h2_coverage(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    let n = heading_texts(ctx, 2).len();
    if n >= 3 {
        return;
    }
    let message = format!("{n} h2 heading(s), three or more expected");
    observe(
        out,
        "h2 headings (three or more expected)",
        "CONTENT_H2_COVERAGE",
        message,
        url,
    );
}

/// Pass: h1, h2 and h3 all present with no skipped level. Warn: at least two heading levels
/// used. Fail: otherwise.
fn heading_depth(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    let levels: Vec<u8> = ctx
        .doc
        .headings()
        .into_iter()
        .filter(|h| !h.hidden)
        .map(|h| h.level)
        .collect();
    let has = |l: u8| levels.contains(&l);
    let skipped = levels.windows(2).any(|w| w[1] > w[0] + 1);
    if has(1) && has(2) && has(3) && !skipped {
        return;
    }
    let mut distinct: Vec<u8> = levels.clone();
    distinct.sort_unstable();
    distinct.dedup();
    let message =
        format!(
        "Heading levels used: {}{}; h1, h2 and h3 all present with no skipped level is expected",
        distinct.iter().map(|l| format!("h{l}")).collect::<Vec<_>>().join(", "),
        if skipped { " (a level is skipped)" } else { "" }
    );
    observe(
        out,
        "heading structure (h1 to h3, no skipped level)",
        "CONTENT_HEADING_DEPTH",
        message,
        url,
    );
}

/// Word-count bands: 800 to 3000 pass; 400 to 799 or 3001 to 5000 warn; otherwise fail.
fn length_band(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    let words = ctx.page.analysis.word_count;
    let message = format!("Page has {words} words; 800 to 3000 is the target band");
    match words {
        800..=3000 => {}
        _ => observe(
            out,
            "word count band (800 to 3000)",
            "CONTENT_LENGTH_BAND",
            message,
            url,
        ),
    }
}

/// Direct item counts of every ul and ol on the page, in document order.
fn list_sizes(ctx: &Ctx<'_>) -> Vec<usize> {
    let mut sizes = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    for t in &ctx.doc.tokens {
        match t {
            Token::Open(tag) if !tag.self_closing && matches!(tag.name.as_str(), "ul" | "ol") => {
                open.push(0);
            }
            Token::Open(tag) if tag.name == "li" => {
                if let Some(top) = open.last_mut() {
                    *top += 1;
                }
            }
            Token::Close(tag) if matches!(tag.name.as_str(), "ul" | "ol") => {
                if let Some(n) = open.pop() {
                    sizes.push(n);
                }
            }
            _ => {}
        }
    }
    sizes
}

/// Pass: some list has three or more direct items. Warn: lists exist but none has three. Fail: none.
fn lists(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    let sizes = list_sizes(ctx);
    if sizes.iter().any(|&n| n >= 3) {
        return;
    }
    if sizes.is_empty() {
        observe(
            out,
            "lists (three or more items)",
            "CONTENT_LIST_COVERAGE",
            "No ul or ol list on the page",
            url,
        );
    } else {
        warn(
            out,
            CONTENT,
            "CONTENT_LIST_COVERAGE",
            format!(
                "Lists have at most {} direct items; three or more expected",
                sizes.iter().max().copied().unwrap_or(0)
            ),
            url,
            false,
        );
    }
}

/// Pass: a table with both thead and tbody. Warn: tables without both. Fail: no table.
fn tables(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    let opens = ctx.doc.opens("table");
    if opens.is_empty() {
        observe(
            out,
            "tables (thead and tbody)",
            "CONTENT_TABLE_STRUCTURE",
            "No table on the page",
            url,
        );
        return;
    }
    let complete = opens.iter().any(|(idx, _)| {
        let inner = ctx.doc.inner(*idx);
        let has = |name: &str| {
            inner
                .iter()
                .any(|t| matches!(t, Token::Open(tag) if tag.name == name))
        };
        has("thead") && has("tbody")
    });
    if !complete {
        warn(
            out,
            CONTENT,
            "CONTENT_TABLE_STRUCTURE",
            format!("{} table(s) without both thead and tbody", opens.len()),
            url,
            false,
        );
    }
}

/// Pass: an iframe whose src is a YouTube address. Fail otherwise (the incumbent's rule).
fn youtube_embed(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    let found = ctx.doc.opens("iframe").into_iter().any(|(_, tag)| {
        tag.attr("src").is_some_and(|s| {
            let s = s.to_ascii_lowercase();
            s.contains("youtube.com")
                || s.contains("youtube-nocookie.com")
                || s.contains("youtu.be")
        })
    });
    if !found {
        observe(
            out,
            "YouTube embed",
            "CONTENT_YOUTUBE_EMBED_MISSING",
            "No YouTube embed (iframe with a youtube.com, youtube-nocookie.com or youtu.be source)",
            url,
        );
    }
}

/// The English Flesch Reading Ease band: 50 to 70 passes; 30 to 49 or above 70 warns; below 30
/// fails. Other languages and pages with fewer than 100 words are not judged.
fn readability_band(ctx: &Ctx<'_>, url: Option<&str>, out: &mut Vec<Finding>) {
    let english = ctx
        .doc
        .opens("html")
        .first()
        .and_then(|(_, t)| t.attr("lang"))
        .map_or(true, |l| l.to_ascii_lowercase().starts_with("en"));
    if !english || ctx.page.analysis.word_count < 100 {
        return;
    }
    let Some(score) = text::flesch(&ctx.doc.visible()) else {
        return;
    };
    let message = format!("Flesch Reading Ease {score:.0}; 50 to 70 is the target band");
    if (50.0..=70.0).contains(&score) {
        return;
    }
    observe(
        out,
        "Flesch reading ease (50 to 70)",
        "CONTENT_READABILITY_BAND",
        message,
        url,
    );
}

#[cfg(test)]
mod tests {
    use super::super::page_checks;
    use super::super::tests::{codes, inputs, test_page};

    fn judged(html: &str) -> std::collections::BTreeSet<&'static str> {
        let page = test_page("https://example.com/guide", html);
        let i = inputs("https://example.com/", vec![page.clone()]);
        codes(&page_checks(&i, &page, false))
    }

    fn words(n: usize) -> String {
        "steady gardening habits keep the plan on track. ".repeat(n / 8 + 1)
    }

    #[test]
    fn h1_band_passes_one_heading_of_twenty_to_seventy_characters() {
        let good = format!(
            "<h1>Frost protection for small gardens</h1><h2>a</h2><h2>b</h2><h2>c</h2><p>{}</p>",
            words(900)
        );
        assert!(!judged(&good).contains("CONTENT_H1_QUALITY"));
        let short = format!(
            "<h1>Frost</h1><h2>a</h2><h2>b</h2><h2>c</h2><p>{}</p>",
            words(900)
        );
        assert!(judged(&short).contains("CONTENT_H1_QUALITY"));
    }

    #[test]
    fn h2_coverage_needs_three_h2_headings() {
        let two = format!(
            "<h1>Frost protection for small gardens</h1><h2>a</h2><h2>b</h2><p>{}</p>",
            words(900)
        );
        assert!(judged(&two).contains("CONTENT_H2_COVERAGE"));
        let three = format!(
            "<h1>Frost protection for small gardens</h1><h2>a</h2><h2>b</h2><h2>c</h2><p>{}</p>",
            words(900)
        );
        assert!(!judged(&three).contains("CONTENT_H2_COVERAGE"));
    }

    #[test]
    fn heading_depth_flags_a_skipped_level() {
        let skipped = format!(
            "<h1>Frost protection for small gardens</h1><h3>x</h3><p>{}</p>",
            words(900)
        );
        assert!(judged(&skipped).contains("CONTENT_HEADING_DEPTH"));
        let clean = format!(
            "<h1>Frost protection for small gardens</h1><h2>a</h2><h3>x</h3><p>{}</p>",
            words(900)
        );
        assert!(!judged(&clean).contains("CONTENT_HEADING_DEPTH"));
    }

    #[test]
    fn length_band_warns_below_eight_hundred_words() {
        let short = format!(
            "<h1>Frost protection for small gardens</h1><p>{}</p>",
            words(500)
        );
        assert!(judged(&short).contains("CONTENT_LENGTH_BAND"));
        let target = format!(
            "<h1>Frost protection for small gardens</h1><p>{}</p>",
            words(900)
        );
        assert!(!judged(&target).contains("CONTENT_LENGTH_BAND"));
    }

    #[test]
    fn list_needs_three_direct_items() {
        let two = "<h1>Frost protection for small gardens</h1><ul><li>a</li><li>b</li></ul>";
        assert!(judged(two).contains("CONTENT_LIST_COVERAGE"));
        // Items of a nested list count for the nested list only: the outer list has two.
        let nested = "<h1>Frost protection for small gardens</h1><ul><li>a<ul><li>x</li><li>y</li></ul></li><li>b</li></ul>";
        assert!(judged(nested).contains("CONTENT_LIST_COVERAGE"));
        let three =
            "<h1>Frost protection for small gardens</h1><ul><li>a</li><li>b</li><li>c</li></ul>";
        assert!(!judged(three).contains("CONTENT_LIST_COVERAGE"));
    }

    #[test]
    fn table_needs_thead_and_tbody() {
        let bare = "<h1>Frost protection for small gardens</h1><table><tr><td>1</td></tr></table>";
        assert!(judged(bare).contains("CONTENT_TABLE_STRUCTURE"));
        let full = "<h1>Frost protection for small gardens</h1><table><thead><tr><th>a</th></tr></thead><tbody><tr><td>1</td></tr></tbody></table>";
        assert!(!judged(full).contains("CONTENT_TABLE_STRUCTURE"));
    }

    #[test]
    fn youtube_embed_is_missing_without_a_youtube_iframe() {
        let none = "<h1>Frost protection for small gardens</h1><p>x</p>";
        assert!(judged(none).contains("CONTENT_YOUTUBE_EMBED_MISSING"));
        let yt = "<h1>Frost protection for small gardens</h1><iframe src=\"https://www.youtube-nocookie.com/embed/x\"></iframe>";
        assert!(!judged(yt).contains("CONTENT_YOUTUBE_EMBED_MISSING"));
    }

    #[test]
    fn readability_band_is_judged_on_english_copy_only() {
        let long_words =
            "Horticultural considerations necessitate comprehensive environmental documentation. "
                .repeat(60);
        let hard = format!("<html lang=\"en\"><body><h1>Frost protection for small gardens</h1><p>{long_words}</p></body></html>");
        assert!(judged(&hard).contains("CONTENT_READABILITY_BAND"));
        let other = format!("<html lang=\"de\"><body><h1>Frost protection for small gardens</h1><p>{long_words}</p></body></html>");
        assert!(!judged(&other).contains("CONTENT_READABILITY_BAND"));
    }
}
