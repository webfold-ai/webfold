//! Mobile rules: viewport metadata, zoom, tap and text sizes, horizontal overflow, image maps and
//! popups. Where webfold's layout ran for the page (`probes.layout[i]`, the 390x844 viewport), the
//! rules read those facts; a page without them falls back to inline-style and markup heuristics.
//! The layout is webfold's own modelled layout, not a screenshot. Sizes are in CSS pixels.

use super::facts;
use super::scan::El;
use super::{finding, flag, Parsed};
use crate::seo::SignalSeverity;
use crate::seo_audit::{Finding, SiteInputs};

/// Inline font sizes under this many pixels are too small to read on a phone.
const SMALL_FONT: f64 = 12.0;
/// Form controls under this many pixels make iOS zoom the page when focused.
const INPUT_FONT: f64 = 16.0;
/// Touch targets under this many pixels in either direction are too small.
const TAP_TARGET: u32 = 44;
/// Inline widths over this many pixels overflow a phone screen.
/// Body text under this many CSS pixels on a phone fails the 16px minimum.
const SMALL_BODY: f64 = 16.0;
/// A fixed element covering this share of the mobile viewport is an intrusive interstitial.
const OVERLAY_COVERAGE: f64 = 0.5;
const POPUP_MARKERS: [&str; 4] = ["popup", "modal", "overlay", "interstitial"];
const POPUP_SCRIPTS: [&str; 5] = ["popup.js", "modal.js", "mailchimp", "sumo", "optinmonster"];

pub(super) fn page_checks(inputs: &SiteInputs, p: &Parsed, out: &mut Vec<Finding>) {
    let url = p.page.url.as_str();
    let layout = facts::layout(inputs, p.page);
    viewport(p, url, layout, out);
    let maps = p.named("map").len();
    if maps > 0 {
        let message =
            format!("{maps} image map(s) use <map>, which does not scale with the screen");
        out.push(flag(
            "mobile",
            "MOBILE_IMAGE_MAP",
            message,
            Some(url),
            false,
        ));
    }
    inline_sizes(p, url, layout, out);
    horizontal_scroll(p, url, layout, out);
    popups(p, url, layout, out);
}

fn viewport(
    p: &Parsed,
    url: &str,
    layout: Option<&crate::seo_probe::layoutfacts::LayoutFacts>,
    out: &mut Vec<Finding>,
) {
    let contents: Vec<String> = p
        .named("meta")
        .iter()
        .filter(|m| {
            m.attr("name")
                .is_some_and(|n| n.trim().eq_ignore_ascii_case("viewport"))
        })
        .map(|m| m.attr("content").unwrap_or("").to_ascii_lowercase())
        .collect();
    let Some(content) = contents.first() else {
        let message = "No viewport meta tag; add <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">".to_string();
        out.push(finding(
            "mobile",
            "MOBILE_VIEWPORT_MISSING",
            SignalSeverity::Fail,
            message,
            Some(url),
            true,
        ));
        return;
    };
    if contents.len() > 1 {
        let message = format!(
            "{} viewport meta tags; a page should have one",
            contents.len()
        );
        out.push(flag(
            "mobile",
            "MOBILE_VIEWPORT_MULTIPLE",
            message,
            Some(url),
            true,
        ));
    }
    let directives = directives(content);
    let width = directive(&directives, "width");
    if width != Some("device-width") {
        let message = match width {
            None => "Viewport sets no width; use width=device-width".to_string(),
            Some(w) => format!("Viewport width is {w}, not device-width"),
        };
        out.push(flag(
            "mobile",
            "MOBILE_VIEWPORT_FIXED_WIDTH",
            message,
            Some(url),
            true,
        ));
    }
    if directive(&directives, "minimum-scale").is_some() {
        let message =
            "Viewport sets minimum-scale, which can stop the page fitting the screen".to_string();
        out.push(flag(
            "mobile",
            "MOBILE_VIEWPORT_CONTENT",
            message,
            Some(url),
            true,
        ));
    }
    if directive(&directives, "initial-scale").is_none() {
        let message = "Viewport has no initial-scale".to_string();
        out.push(flag(
            "mobile",
            "MOBILE_VIEWPORT_CONTENT",
            message,
            Some(url),
            false,
        ));
    }
    let no_zoom = match layout {
        Some(l) => l.user_scalable_no || l.maximum_scale.is_some_and(|m| m <= 1.0),
        None => {
            matches!(directive(&directives, "user-scalable"), Some("no" | "0"))
                || matches!(directive(&directives, "maximum-scale"), Some("1" | "1.0"))
        }
    };
    if no_zoom {
        let message = "Viewport disables user zoom, an accessibility problem".to_string();
        out.push(flag(
            "mobile",
            "MOBILE_VIEWPORT_ZOOM_DISABLED",
            message,
            Some(url),
            true,
        ));
    }
}

/// The `key=value` pairs of a viewport content string, keys and values trimmed.
fn directives(content: &str) -> Vec<(String, String)> {
    content
        .split([',', ';'])
        .filter_map(|d| {
            let (k, v) = d.split_once('=')?;
            Some((k.trim().to_string(), v.trim().to_string()))
        })
        .collect()
}

fn directive<'a>(list: &'a [(String, String)], key: &str) -> Option<&'a str> {
    list.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// Text, form-control and touch-target sizes at the mobile viewport. The layout facts decide when
/// they were collected; otherwise inline styles are read.
fn inline_sizes(
    p: &Parsed,
    url: &str,
    layout: Option<&crate::seo_probe::layoutfacts::LayoutFacts>,
    out: &mut Vec<Finding>,
) {
    if let Some(l) = layout {
        layout_sizes(l, url, out);
        return;
    }
    let (mut small_text, mut small_input, mut small_targets) = (0usize, 0usize, 0usize);
    for e in &p.els {
        let Some(style) = e.attr("style") else {
            continue;
        };
        if let Some(px) = font_px(style) {
            if matches!(e.name.as_str(), "input" | "select" | "textarea") {
                if px < INPUT_FONT {
                    small_input += 1;
                }
            } else if px < SMALL_FONT {
                small_text += 1;
            }
        }
        let tappable = (e.name == "a" && e.has("href")) || e.name == "button";
        if tappable
            && ["width", "height"]
                .iter()
                .any(|prop| style_px(style, prop).is_some_and(|v| v < TAP_TARGET))
        {
            small_targets += 1;
        }
    }
    if small_text > 0 {
        let message = format!("{small_text} element(s) set an inline font-size under 12px");
        out.push(flag(
            "mobile",
            "MOBILE_FONT_SIZE_SMALL",
            message,
            Some(url),
            true,
        ));
    }
    if small_input > 0 {
        let message = format!("{small_input} form control(s) set an inline font-size under 16px");
        out.push(flag(
            "mobile",
            "MOBILE_INPUT_ZOOM",
            message,
            Some(url),
            false,
        ));
    }
    if small_targets > 0 {
        let message = format!(
            "{small_targets} link(s) or button(s) set an inline width or height under 44px"
        );
        out.push(flag(
            "mobile",
            "MOBILE_TAP_TARGET_SMALL",
            message,
            Some(url),
            false,
        ));
    }
}

/// Mobile text, control and tap-target sizes from the laid-out page.
fn layout_sizes(l: &crate::seo_probe::layoutfacts::LayoutFacts, url: &str, out: &mut Vec<Finding>) {
    let base = l.base_font_px_mobile.filter(|px| *px < SMALL_BODY);
    if base.is_some() || !l.small_text_mobile.is_empty() {
        let body = base.map_or_else(
            || "body text".to_string(),
            |px| format!("body text is {px:.0}px"),
        );
        let message = format!(
            "Modelled mobile layout: {body}, {} element(s) under 12px (minimum 16px for body text)",
            l.small_text_mobile.len()
        );
        out.push(flag(
            "mobile",
            "MOBILE_FONT_SIZE_SMALL",
            message,
            Some(url),
            true,
        ));
    }
    let inputs_small = l
        .elements
        .iter()
        .filter(|e| {
            e.is_control
                && matches!(e.tag.as_str(), "input" | "select" | "textarea")
                && e.font_px_mobile.is_some_and(|px| px < INPUT_FONT)
        })
        .count();
    if inputs_small > 0 {
        let message = format!(
            "Modelled mobile layout: {inputs_small} form control(s) under 16px, so iOS zooms when they are focused"
        );
        out.push(flag(
            "mobile",
            "MOBILE_INPUT_ZOOM",
            message,
            Some(url),
            false,
        ));
    }
    // A target that sits wholly outside the mobile viewport (a skip link parked at a negative
    // offset) is not reachable by touch, so it is not a tap target.
    let offscreen = offscreen_selectors(l);
    let tap: Vec<String> = l
        .tap_targets_small_mobile
        .iter()
        .filter(|t| {
            !offscreen
                .iter()
                .any(|sel| t.starts_with(&format!("{sel} (")))
        })
        .cloned()
        .collect();
    if !tap.is_empty() {
        let message = format!(
            "Modelled mobile layout: {} link(s) or control(s) under 48x48px: {}",
            tap.len(),
            examples_of(&tap)
        );
        out.push(flag(
            "mobile",
            "MOBILE_TAP_TARGET_SMALL",
            message,
            Some(url),
            false,
        ));
    }
}

/// Selectors of the elements whose mobile box lies wholly outside the viewport horizontally.
fn offscreen_selectors(l: &crate::seo_probe::layoutfacts::LayoutFacts) -> Vec<&str> {
    let width = l.mobile.width;
    l.elements
        .iter()
        .filter(|e| e.mobile.is_some_and(|r| r.x + r.w <= 0 || r.x >= width))
        .map(|e| e.selector.as_str())
        .collect()
}

/// Whether every element that sticks out of the mobile viewport is a replaced image, and every
/// element was measured. The layout model sizes an `<img>` from its width attribute and does not
/// apply `max-width: 100%`, so an image's overflow is not a figure this rule can trust.
fn overflow_is_images_only(l: &crate::seo_probe::layoutfacts::LayoutFacts) -> bool {
    if l.elements_truncated {
        return false;
    }
    let width = l.mobile.width;
    let mut overflowing = l
        .elements
        .iter()
        .filter(|e| e.mobile.is_some_and(|r| r.x + r.w > width))
        .peekable();
    overflowing.peek().is_some() && overflowing.all(|e| e.tag == "img")
}

/// The first few entries of a list, for a message.
fn examples_of(items: &[String]) -> String {
    let shown: Vec<&str> = items.iter().take(3).map(String::as_str).collect();
    let more = items.len().saturating_sub(shown.len());
    if more == 0 {
        shown.join(", ")
    } else {
        format!("{} and {more} more", shown.join(", "))
    }
}

fn horizontal_scroll(
    p: &Parsed,
    url: &str,
    layout: Option<&crate::seo_probe::layoutfacts::LayoutFacts>,
    out: &mut Vec<Finding>,
) {
    if let Some(l) = layout {
        let (width, content) = (l.mobile.width, l.mobile.content_width);
        if content > width && !overflow_is_images_only(l) {
            let message = format!(
                "Modelled mobile layout: content is {content}px wide on a {width}px viewport, so the page scrolls sideways"
            );
            out.push(flag(
                "mobile",
                "MOBILE_HORIZONTAL_SCROLL",
                message,
                Some(url),
                false,
            ));
        }
        return;
    }
    // Static markup: report only evidence that something is wider than the viewport. A table in a
    // scroll container, or one with at most SIMPLE_COLUMNS columns, does not make the page scroll.
    let mut wide = 0usize;
    let mut tables = 0usize;
    let mut nowrap = 0usize;
    let mut images = 0usize;
    for e in &p.els {
        let style = e.attr("style").unwrap_or("");
        let contained = in_scroll_container(p, e);
        match e.name.as_str() {
            "table" if !contained && table_columns(p, e) > SIMPLE_COLUMNS => tables += 1,
            "img" if !contained && image_is_too_wide(e, style) => images += 1,
            _ if contained => {}
            _ => {
                if style_px(style, "width").is_some_and(|w| w > FALLBACK_WIDTH)
                    && declared(style, "max-width").is_none()
                {
                    wide += 1;
                } else if declared(style, "white-space").as_deref() == Some("nowrap")
                    && visible_text_chars(p, e) > LONG_TEXT
                {
                    nowrap += 1;
                }
            }
        }
    }
    if wide + tables + nowrap + images > 0 {
        let message = format!(
            "May scroll sideways on mobile: {wide} fixed-width element(s) over {FALLBACK_WIDTH}px, {tables} table(s) over {SIMPLE_COLUMNS} columns outside a scroll container, {nowrap} nowrap block(s) of long text, {images} image(s) wider than {FALLBACK_WIDTH}px"
        );
        out.push(flag(
            "mobile",
            "MOBILE_HORIZONTAL_SCROLL",
            message,
            Some(url),
            false,
        ));
    }
}

/// Widths over this many CSS px overflow a 390px phone.
const FALLBACK_WIDTH: u32 = 480;
/// Tables with at most this many columns are assumed to fit the viewport.
const SIMPLE_COLUMNS: usize = 6;
/// Text longer than this, set nowrap, cannot wrap on a phone.
const LONG_TEXT: usize = 60;

/// Whether an ancestor of `e` scrolls or clips its own overflow sideways, or `e` does itself.
fn in_scroll_container(p: &Parsed, e: &El) -> bool {
    let scrolls = |style: &str| {
        ["auto", "scroll", "hidden"].iter().any(|v| {
            declared(style, "overflow-x").as_deref() == Some(*v)
                || declared(style, "overflow").as_deref() == Some(*v)
        })
    };
    if scrolls(e.attr("style").unwrap_or("")) {
        return true;
    }
    p.els
        .iter()
        .any(|a| a.open < e.open && a.close >= e.end && scrolls(a.attr("style").unwrap_or("")))
}

/// Widest row of a table, counted from its cells in the first row that has any.
fn table_columns(p: &Parsed, table: &El) -> usize {
    let Some(body) = p.page.html.get(table.body..table.close) else {
        return 0;
    };
    let lower = body.to_ascii_lowercase();
    let mut widest = 0usize;
    let mut rest = lower.as_str();
    // Walk the rows in order, so a later row cannot hide an earlier, wider one.
    while let Some(start) = rest.find("<tr") {
        let after = &rest[start..];
        let end = after.find("</tr").unwrap_or(after.len());
        let row = &after[..end];
        let cells = row.matches("<td").count() + row.matches("<th").count();
        widest = widest.max(cells);
        rest = &after[end.max(1)..];
    }
    widest
}

/// A replaced image wider than the fallback width, with no `max-width` to shrink it.
fn image_is_too_wide(e: &El, style: &str) -> bool {
    let attr_width = e.attr("width").and_then(|w| w.trim().parse::<u32>().ok());
    attr_width.is_some_and(|w| w > FALLBACK_WIDTH) && declared(style, "max-width").is_none()
}

/// Visible text characters inside an element, tags stripped.
fn visible_text_chars(p: &Parsed, e: &El) -> usize {
    let Some(inner) = p.page.html.get(e.body..e.close) else {
        return 0;
    };
    let mut in_tag = false;
    inner
        .chars()
        .filter(|c| match c {
            '<' => {
                in_tag = true;
                false
            }
            '>' => {
                in_tag = false;
                false
            }
            _ => !in_tag && !c.is_whitespace(),
        })
        .count()
}

fn popups(
    p: &Parsed,
    url: &str,
    layout: Option<&crate::seo_probe::layoutfacts::LayoutFacts>,
    out: &mut Vec<Finding>,
) {
    if let Some(l) = layout {
        let covering: Vec<&str> = l
            .fixed_overlays
            .iter()
            .filter(|o| o.viewport_coverage >= OVERLAY_COVERAGE)
            .map(|o| o.selector.as_str())
            .collect();
        if !covering.is_empty() {
            let message = format!(
                "Modelled mobile layout: {} fixed or sticky element(s) cover at least half the viewport on load: {}",
                covering.len(),
                examples_of(&covering.iter().map(|s| s.to_string()).collect::<Vec<_>>())
            );
            out.push(flag(
                "mobile",
                "MOBILE_INTERSTITIAL",
                message,
                Some(url),
                false,
            ));
        }
        return;
    }
    let lower = p.html().to_ascii_lowercase();
    let markers = p
        .named("div")
        .iter()
        .filter(|d| {
            [d.attr("class"), d.attr("id")].iter().flatten().any(|v| {
                POPUP_MARKERS
                    .iter()
                    .any(|m| v.to_ascii_lowercase().contains(m))
            })
        })
        .count();
    let scripts = POPUP_SCRIPTS.iter().filter(|s| lower.contains(*s)).count();
    if markers + scripts > 0 {
        let message = format!(
            "Popup or modal markup found ({markers} element(s), {scripts} known popup script(s)); check it does not cover content on load"
        );
        out.push(flag(
            "mobile",
            "MOBILE_INTERSTITIAL",
            message,
            Some(url),
            false,
        ));
    }
}

/// The pixel value of an integer `px` declaration. Decimal values are not read.
fn style_px(style: &str, prop: &str) -> Option<u32> {
    let value = declared(style, prop)?;
    let digits: String = value.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() || !value[digits.len()..].starts_with("px") {
        return None;
    }
    digits.parse().ok()
}

/// The pixel value of an integer `px` or `pt` font size. Points convert at 1.33 px each.
fn font_px(style: &str) -> Option<f64> {
    let value = declared(style, "font-size")?;
    let digits: String = value.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    let n: f64 = digits.parse().ok()?;
    let rest = &value[digits.len()..];
    if rest.starts_with("px") {
        Some(n)
    } else if rest.starts_with("pt") {
        Some(n * 1.33)
    } else {
        None
    }
}

/// The lowercase value of one property in an inline style.
fn declared(style: &str, prop: &str) -> Option<String> {
    style.split(';').find_map(|d| {
        let (k, v) = d.split_once(':')?;
        k.trim()
            .eq_ignore_ascii_case(prop)
            .then(|| v.trim().to_ascii_lowercase())
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::support::{has, page, run, site};
    use super::*;

    fn check(html: &str, code: &str) -> bool {
        has(&run(&site(vec![page("https://ex.test/", html)])), code)
    }

    const GOOD_VIEWPORT: &str =
        r#"<meta name="viewport" content="width=device-width, initial-scale=1">"#;

    #[test]
    fn missing_viewport_is_a_fail() {
        let findings = run(&site(vec![page("https://ex.test/", "<p>x</p>")]));
        let f = findings
            .iter()
            .find(|f| f.code == "MOBILE_VIEWPORT_MISSING");
        assert!(f.is_some_and(|f| f.severity == crate::seo::SignalSeverity::Fail));
        assert!(!check(GOOD_VIEWPORT, "MOBILE_VIEWPORT_MISSING"));
    }

    #[test]
    fn viewport_width_must_be_device_width() {
        assert!(check(
            r#"<meta name="viewport" content="width=600">"#,
            "MOBILE_VIEWPORT_FIXED_WIDTH"
        ));
        assert!(check(
            r#"<meta name="viewport" content="initial-scale=1">"#,
            "MOBILE_VIEWPORT_FIXED_WIDTH"
        ));
        assert!(!check(GOOD_VIEWPORT, "MOBILE_VIEWPORT_FIXED_WIDTH"));
    }

    #[test]
    fn viewport_content_flags_minimum_scale_and_missing_initial_scale() {
        assert!(check(
            r#"<meta name="viewport" content="width=device-width, minimum-scale=1">"#,
            "MOBILE_VIEWPORT_CONTENT"
        ));
        assert!(check(
            r#"<meta name="viewport" content="width=device-width">"#,
            "MOBILE_VIEWPORT_CONTENT"
        ));
        assert!(!check(GOOD_VIEWPORT, "MOBILE_VIEWPORT_CONTENT"));
    }

    #[test]
    fn disabled_zoom_is_flagged() {
        let no = r#"<meta name="viewport" content="width=device-width, initial-scale=1, user-scalable=no">"#;
        let capped = r#"<meta name="viewport" content="width=device-width, initial-scale=1, maximum-scale=1.0">"#;
        assert!(check(no, "MOBILE_VIEWPORT_ZOOM_DISABLED"));
        assert!(check(capped, "MOBILE_VIEWPORT_ZOOM_DISABLED"));
        let two = r#"<meta name="viewport" content="width=device-width, initial-scale=1, maximum-scale=2">"#;
        assert!(!check(two, "MOBILE_VIEWPORT_ZOOM_DISABLED"));
    }

    #[test]
    fn several_viewport_tags_are_flagged() {
        let twice = format!("{GOOD_VIEWPORT}{GOOD_VIEWPORT}");
        assert!(check(&twice, "MOBILE_VIEWPORT_MULTIPLE"));
        assert!(!check(GOOD_VIEWPORT, "MOBILE_VIEWPORT_MULTIPLE"));
    }

    #[test]
    fn image_maps_are_advisory() {
        assert!(check(
            r#"<map name="m"><area href="/x"></map>"#,
            "MOBILE_IMAGE_MAP"
        ));
        assert!(!check("<p>x</p>", "MOBILE_IMAGE_MAP"));
    }

    #[test]
    fn tiny_inline_fonts_are_flagged_and_input_fonts_use_sixteen() {
        assert!(check(
            r#"<p style="font-size: 10px">x</p>"#,
            "MOBILE_FONT_SIZE_SMALL"
        ));
        assert!(
            !check(
                r#"<p style="font-size: 10.5px">x</p>"#,
                "MOBILE_FONT_SIZE_SMALL"
            ),
            "decimals are not read"
        );
        assert!(check(
            r#"<input style="font-size: 14px">"#,
            "MOBILE_INPUT_ZOOM"
        ));
        assert!(!check(
            r#"<input style="font-size: 16px">"#,
            "MOBILE_INPUT_ZOOM"
        ));
    }

    #[test]
    fn small_inline_tap_targets_are_advisory() {
        assert!(check(
            r#"<a href="/x" style="width: 20px">x</a>"#,
            "MOBILE_TAP_TARGET_SMALL"
        ));
        assert!(!check(
            r#"<a href="/x" style="width: 80px; height: 50px">x</a>"#,
            "MOBILE_TAP_TARGET_SMALL"
        ));
    }

    #[test]
    fn wide_fixed_elements_may_scroll_sideways() {
        assert!(check(
            r#"<div style="width: 900px">x</div>"#,
            "MOBILE_HORIZONTAL_SCROLL"
        ));
        assert!(!check(
            r#"<div style="width: 300px">x</div>"#,
            "MOBILE_HORIZONTAL_SCROLL"
        ));
        // A fixed width that can shrink, or that sits in a scroll container, does not overflow.
        assert!(!check(
            r#"<div style="width: 900px; max-width: 100%">x</div>"#,
            "MOBILE_HORIZONTAL_SCROLL"
        ));
        assert!(!check(
            r#"<div style="overflow-x: auto"><div style="width: 900px">x</div></div>"#,
            "MOBILE_HORIZONTAL_SCROLL"
        ));
    }

    #[test]
    fn tables_scroll_only_when_wide_and_unwrapped() {
        // A plain table with few columns, and a wide one inside a scroll container, are fine.
        assert!(!check(
            "<table><tr><td>1</td><td>2</td></tr></table>",
            "MOBILE_HORIZONTAL_SCROLL"
        ));
        assert!(!check(
            r#"<div style="overflow-x: auto"><table><tr><td>1</td><td>2</td><td>3</td><td>4</td><td>5</td><td>6</td><td>7</td></tr></table></div>"#,
            "MOBILE_HORIZONTAL_SCROLL"
        ));
        assert!(check(
            "<table><tr><td>1</td><td>2</td><td>3</td><td>4</td><td>5</td><td>6</td><td>7</td></tr></table>",
            "MOBILE_HORIZONTAL_SCROLL"
        ));
    }

    #[test]
    fn nowrap_long_text_and_wide_images_are_evidence() {
        let long = "word ".repeat(20);
        assert!(check(
            &format!(r#"<p style="white-space: nowrap">{long}</p>"#),
            "MOBILE_HORIZONTAL_SCROLL"
        ));
        assert!(!check(
            r#"<p style="white-space: nowrap">Short</p>"#,
            "MOBILE_HORIZONTAL_SCROLL"
        ));
        assert!(check(
            r#"<img src="/a.webp" width="800" height="450" alt="x">"#,
            "MOBILE_HORIZONTAL_SCROLL"
        ));
        assert!(!check(
            r#"<img src="/a.webp" width="800" style="max-width: 100%" alt="x">"#,
            "MOBILE_HORIZONTAL_SCROLL"
        ));
        assert!(!check(
            r#"<iframe width="300"></iframe>"#,
            "MOBILE_HORIZONTAL_SCROLL"
        ));
    }

    #[test]
    fn popup_markup_is_advisory() {
        assert!(check(
            r#"<div class="newsletter-modal">x</div>"#,
            "MOBILE_INTERSTITIAL"
        ));
        assert!(check(
            r#"<script src="/js/optinmonster.js"></script>"#,
            "MOBILE_INTERSTITIAL"
        ));
        assert!(!check("<div class=\"card\">x</div>", "MOBILE_INTERSTITIAL"));
    }

    #[test]
    fn style_helpers_read_integer_pixels_only() {
        assert_eq!(style_px("width: 44px", "width"), Some(44));
        assert_eq!(style_px("max-width: 20px", "width"), None);
        assert_eq!(font_px("font-size: 9pt"), Some(9.0 * 1.33));
        assert_eq!(font_px("font-size: 2em"), None);
    }
}
