//! Checks on facts from webfold's layout engine and link scan: SERP pixel widths, the Open Graph
//! image's reachability and the site's colour palette. A missing fact emits nothing.

use std::collections::BTreeSet;

use super::{warn, Ctx, CONTENT, SOCIAL};
use crate::crawl_plan;
use crate::seo_audit::{Finding, SiteInputs};
use crate::seo_probe::layoutfacts::{HiddenTextFact, LayoutFacts};
use crate::seo_probe::linkscan::OgImageFact;
use crate::seo_rules::is_ok;

/// Title width at which search results start to truncate, in CSS px.
const TITLE_PX_LIMIT: f64 = 580.0;
/// Description width at which search results start to truncate, in CSS px.
const DESCRIPTION_PX_LIMIT: f64 = 920.0;
/// Titles and descriptions longer than these already fail the character-length rules.
const TITLE_CHARS_LIMIT: usize = 60;
const DESCRIPTION_CHARS_LIMIT: usize = 160;
/// Largest og:image file most platforms accept, in bytes.
const OG_IMAGE_MAX_BYTES: u64 = 5 * 1024 * 1024;
/// Hidden elements with less text than this are ignored: the incumbent's bar (seomator content-hidden-text).
const HIDDEN_MIN_CHARS: usize = 80;
/// Pages with layout facts needed before the palette is judged, as squirrelscan does.
const PALETTE_MIN_PAGES: usize = 10;
/// Visually indistinguishable colours allowed before the palette is reported.
const PALETTE_REDUNDANT_LIMIT: usize = 6;
/// Distinct colours considered for the pairwise comparison.
const PALETTE_MAX_COLORS: usize = 400;
/// OKLab distance under which two colours are indistinguishable (about one just-noticeable step).
const PALETTE_JND: f64 = 0.02;

/// The layout facts of a page, when they were collected.
pub(super) fn layout_of<'a>(ctx: &Ctx<'a>) -> Option<&'a LayoutFacts> {
    let i = crate::seo_rules::page_index(ctx.inputs, ctx.page)?;
    ctx.inputs
        .probes
        .layout
        .get(i)
        .filter(|l| l.error.is_none() && !l.layout_mode.is_empty())
}

/// The `og:image` of the page's head, matched to its link-scan fact by resolved URL.
pub(super) fn og_image_fact<'a>(ctx: &Ctx<'a>) -> Option<&'a OgImageFact> {
    let image = ctx.page.analysis.og.get("image")?;
    let url = crawl_plan::resolve(&ctx.page.url, image)?;
    ctx.inputs
        .probes
        .linkscan
        .og_images
        .iter()
        .find(|f| f.page == ctx.page.url && f.url == url)
}

/// Per-page checks that read layout and link-scan facts.
pub(super) fn page(ctx: &Ctx<'_>, out: &mut Vec<Finding>) {
    serp_widths(ctx, out);
    og_image_reach(ctx, out);
}

/// Title and description widths in pixels, as the layout engine measures them.
fn serp_widths(ctx: &Ctx<'_>, out: &mut Vec<Finding>) {
    let Some(layout) = layout_of(ctx) else {
        return;
    };
    let url = Some(ctx.page.url.as_str());
    if let Some(px) = layout.title_px {
        let chars = ctx.page.analysis.title.trim().chars().count();
        // An over-long title already fails CORE_TITLE_LENGTH; it is not reported twice.
        if px > TITLE_PX_LIMIT && chars <= TITLE_CHARS_LIMIT {
            warn(
                out,
                CONTENT,
                "CONTENT_TITLE_PIXEL_WIDTH",
                format!(
                    "Title is about {px:.0}px wide (estimated); search results truncate past {TITLE_PX_LIMIT:.0}px"
                ),
                url,
                false,
            );
        }
    }
    if let Some(px) = layout.description_px {
        let chars = ctx.page.analysis.meta_description.trim().chars().count();
        if px > DESCRIPTION_PX_LIMIT && chars <= DESCRIPTION_CHARS_LIMIT {
            warn(
                out,
                CONTENT,
                "CONTENT_DESCRIPTION_PIXEL_WIDTH",
                format!(
                    "Description is about {px:.0}px wide (estimated); search results truncate past {DESCRIPTION_PX_LIMIT:.0}px"
                ),
                url,
                false,
            );
        }
    }
}

/// Whether the og:image answered as a reachable, real image of a sane size.
fn og_image_reach(ctx: &Ctx<'_>, out: &mut Vec<Finding>) {
    let Some(fact) = og_image_fact(ctx) else {
        return;
    };
    let mut problems = Vec::new();
    if fact.status == 0 {
        problems.push("could not be fetched".to_string());
    } else if !(200..300).contains(&fact.status) {
        problems.push(format!("answered with status {}", fact.status));
    } else if fact.format.is_none() {
        problems.push("is not a recognised image".to_string());
    }
    if fact.bytes > OG_IMAGE_MAX_BYTES {
        problems.push(format!(
            "is {:.1} MB (over {} MB)",
            fact.bytes as f64 / (1024.0 * 1024.0),
            OG_IMAGE_MAX_BYTES / (1024 * 1024)
        ));
    }
    if !problems.is_empty() {
        warn(
            out,
            SOCIAL,
            "SOCIAL_OG_IMAGE_UNREACHABLE",
            format!("og:image {} {}", fact.url, problems.join(", ")),
            Some(ctx.page.url.as_str()),
            false,
        );
    }
}

/// Text hidden by the layout engine's computed style. Collapsed UI (`display:none`, which covers
/// accordions, closed dialogs and the `hidden` attribute) is advisory; the other reasons are not.
pub(super) fn hidden_text(layout: &LayoutFacts, url: Option<&str>, out: &mut Vec<Finding>) {
    let hidden: Vec<&HiddenTextFact> = layout
        .hidden_text
        .iter()
        .filter(|h| h.chars >= HIDDEN_MIN_CHARS)
        .collect();
    if hidden.is_empty() {
        return;
    }
    let chars: usize = hidden.iter().map(|h| h.chars).sum();
    let collapsed = hidden.iter().filter(|h| h.reason == "display:none").count();
    let other = hidden.len() - collapsed;
    let message = format!(
        "{} hidden element(s) with {chars} characters of text ({collapsed} collapsed with display:none, {other} hidden another way), from computed style",
        hidden.len()
    );
    warn(out, CONTENT, "CONTENT_HIDDEN_TEXT", message, url, other > 0);
}

/// Site-wide checks that read layout facts.
pub(super) fn site(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    color_sprawl(inputs, out);
}

/// Colour sprawl: distinct colours of the site's stylesheets that cannot be told apart.
fn color_sprawl(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    let mut judged = 0usize;
    let mut seen = BTreeSet::new();
    let mut colors: Vec<[f64; 3]> = Vec::new();
    for (i, page) in inputs.pages.iter().enumerate() {
        let Some(layout) = inputs.probes.layout.get(i).filter(|l| l.error.is_none()) else {
            continue;
        };
        if !is_ok(page) {
            continue;
        }
        judged += 1;
        for raw in &layout.css.colors {
            if colors.len() >= PALETTE_MAX_COLORS {
                break;
            }
            let Some((key, lab)) = parse_color(raw) else {
                continue;
            };
            if seen.insert(key) {
                colors.push(lab);
            }
        }
    }
    if judged < PALETTE_MIN_PAGES || colors.is_empty() {
        return;
    }
    let redundant = (0..colors.len())
        .filter(|&i| {
            (0..colors.len()).any(|j| j != i && distance(colors[i], colors[j]) < PALETTE_JND)
        })
        .count();
    if redundant > PALETTE_REDUNDANT_LIMIT {
        warn(
            out,
            CONTENT,
            "CONTENT_COLOR_SPRAWL",
            format!(
                "{} distinct colors in the stylesheets, {redundant} visually indistinguishable from another (limit {PALETTE_REDUNDANT_LIMIT})",
                colors.len()
            ),
            None,
            false,
        );
    }
}

/// Parses a `#rrggbb` or `#rrggbbaa` colour (alpha dropped, fully transparent skipped) into its
/// key and OKLab coordinates.
fn parse_color(raw: &str) -> Option<(String, [f64; 3])> {
    let digits = raw.strip_prefix('#')?;
    if !(digits.len() == 6 || digits.len() == 8) || !digits.is_ascii() {
        return None;
    }
    if digits.len() == 8 && digits[6..].eq_ignore_ascii_case("00") {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).ok();
    let rgb = [byte(0)?, byte(2)?, byte(4)?];
    Some((digits[..6].to_ascii_lowercase(), oklab(rgb)))
}

/// sRGB bytes to OKLab (Björn Ottosson's matrices).
fn oklab(rgb: [u8; 3]) -> [f64; 3] {
    let lin = |c: u8| {
        let c = f64::from(c) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    let (r, g, b) = (lin(rgb[0]), lin(rgb[1]), lin(rgb[2]));
    let l = (0.412_221_470_8 * r + 0.536_332_536_3 * g + 0.051_445_992_9 * b).cbrt();
    let m = (0.211_903_498_2 * r + 0.680_699_545_1 * g + 0.107_396_956_6 * b).cbrt();
    let s = (0.088_302_461_9 * r + 0.281_718_837_6 * g + 0.629_978_700_5 * b).cbrt();
    [
        0.210_454_255_3 * l + 0.793_617_785_0 * m - 0.004_072_046_8 * s,
        1.977_998_495_1 * l - 2.428_592_205_0 * m + 0.450_593_709_9 * s,
        0.025_904_037_1 * l + 0.782_771_766_2 * m - 0.808_675_766_0 * s,
    ]
}

fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

#[cfg(test)]
mod tests {
    use super::super::tests::{codes, inputs, test_page};
    use super::*;
    use crate::seo_audit::CrawledPage;
    use crate::seo_probe::layoutfacts::CssFacts;
    use crate::seo_probe::linkscan::OgImageFact;

    fn with_layout(mut site: SiteInputs, facts: LayoutFacts) -> SiteInputs {
        site.probes.layout = vec![facts];
        site
    }

    fn run_page(site: &SiteInputs, page: &CrawledPage) -> BTreeSet<&'static str> {
        let ctx = Ctx::new(site, page, true);
        let mut out = Vec::new();
        self::page(&ctx, &mut out);
        codes(&out)
    }

    fn short_title_page() -> CrawledPage {
        test_page(
            "https://example.com/page",
            "<html lang=\"en\"><head><title>A title that is short enough</title></head><body><h1>x</h1></body></html>",
        )
    }

    #[test]
    fn title_and_description_pixel_widths() {
        let page = short_title_page();
        let base = inputs("https://example.com/", vec![page.clone()]);
        let wide = with_layout(
            base.clone(),
            LayoutFacts {
                layout_mode: "rich".into(),
                title_px: Some(640.0),
                description_px: Some(990.0),
                ..Default::default()
            },
        );
        let got = run_page(&wide, &page);
        assert!(got.contains("CONTENT_TITLE_PIXEL_WIDTH"), "{got:?}");
        assert!(got.contains("CONTENT_DESCRIPTION_PIXEL_WIDTH"), "{got:?}");

        let narrow = with_layout(
            base,
            LayoutFacts {
                layout_mode: "rich".into(),
                title_px: Some(400.0),
                description_px: Some(600.0),
                ..Default::default()
            },
        );
        let got = run_page(&narrow, &page);
        assert!(!got.contains("CONTENT_TITLE_PIXEL_WIDTH"));
        assert!(!got.contains("CONTENT_DESCRIPTION_PIXEL_WIDTH"));
    }

    #[test]
    fn no_pixel_finding_without_layout_facts() {
        let page = short_title_page();
        let site = inputs("https://example.com/", vec![page.clone()]);
        assert!(!run_page(&site, &page).contains("CONTENT_TITLE_PIXEL_WIDTH"));
    }

    #[test]
    fn og_image_unreachable_and_not_an_image() {
        let page = test_page(
            "https://example.com/page",
            "<html><head><meta property=\"og:image\" content=\"https://example.com/i.png\"></head><body><h1>x</h1></body></html>",
        );
        let mut site = inputs("https://example.com/", vec![page.clone()]);
        site.probes.linkscan.og_images.push(OgImageFact {
            page: page.url.clone(),
            url: "https://example.com/i.png".into(),
            status: 404,
            bytes: 10,
            natural_width: None,
            natural_height: None,
            format: None,
            declared_width: None,
            declared_height: None,
        });
        assert!(run_page(&site, &page).contains("SOCIAL_OG_IMAGE_UNREACHABLE"));

        site.probes.linkscan.og_images[0].status = 200;
        site.probes.linkscan.og_images[0].format = Some("png");
        assert!(!run_page(&site, &page).contains("SOCIAL_OG_IMAGE_UNREACHABLE"));
    }

    #[test]
    fn hidden_text_from_layout_is_advisory_when_collapsed() {
        let mut out = Vec::new();
        let facts = LayoutFacts {
            layout_mode: "rich".into(),
            hidden_text: vec![HiddenTextFact {
                selector: "div.accordion".into(),
                reason: "display:none".into(),
                chars: 120,
                ..Default::default()
            }],
            ..Default::default()
        };
        hidden_text(&facts, None, &mut out);
        assert_eq!(out.len(), 1);
        assert!(!out[0].penalized);

        out.clear();
        let facts = LayoutFacts {
            layout_mode: "rich".into(),
            hidden_text: vec![HiddenTextFact {
                selector: "p.x".into(),
                reason: "font-size:0".into(),
                chars: 120,
                ..Default::default()
            }],
            ..Default::default()
        };
        hidden_text(&facts, None, &mut out);
        assert!(out[0].penalized);
    }

    fn palette_site(colors: Vec<&str>, pages: usize) -> SiteInputs {
        let page = test_page(
            "https://example.com/",
            "<html><body><h1>x</h1></body></html>",
        );
        let urls: Vec<CrawledPage> = (0..pages)
            .map(|i| CrawledPage {
                url: format!("https://example.com/{i}"),
                ..page.clone()
            })
            .collect();
        let mut site = inputs("https://example.com/", urls);
        site.probes.layout = (0..pages)
            .map(|_| LayoutFacts {
                layout_mode: "rich".into(),
                css: CssFacts {
                    colors: colors.iter().map(|c| c.to_string()).collect(),
                    ..Default::default()
                },
                ..Default::default()
            })
            .collect();
        site
    }

    #[test]
    fn colour_sprawl_counts_indistinguishable_greys() {
        let greys = [
            "#333333", "#343434", "#353535", "#323232", "#363636", "#333435", "#333536", "#343536",
        ];
        let mut out = Vec::new();
        color_sprawl(&palette_site(greys.to_vec(), 10), &mut out);
        assert_eq!(
            out.len(),
            1,
            "{:?}",
            out.iter().map(|f| &f.message).collect::<Vec<_>>()
        );
        assert!(!out[0].penalized);

        let distinct = [
            "#ff0000", "#00ff00", "#0000ff", "#ffff00", "#ff00ff", "#00ffff", "#000000", "#ffffff",
        ];
        let mut out = Vec::new();
        color_sprawl(&palette_site(distinct.to_vec(), 10), &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn colour_sprawl_needs_enough_pages() {
        let greys = [
            "#333333", "#343434", "#353535", "#323232", "#363636", "#333435", "#333536", "#343536",
        ];
        let mut out = Vec::new();
        color_sprawl(&palette_site(greys.to_vec(), 3), &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn parse_color_drops_alpha_and_skips_transparent() {
        assert!(parse_color("#11223380").is_some());
        assert!(parse_color("#11223300").is_none());
        assert!(parse_color("var(--x)").is_none());
        assert!(parse_color("#abc").is_none());
    }
}
