//! Image rules: alt text, dimensions, lazy loading, formats, file sizes, captions and broken images.
//!
//! Reads the `<img>`, `<picture>`, `<figure>` and inline `<svg>` markup of each page. File sizes
//! and status codes come only from the start page's image probes, so those rules judge the start
//! page alone.

use super::scan::El;
use super::{flag, path_of, report, same_site, Parsed};
use crate::crawl_plan::{host_of, resolve};
use crate::seo_audit::{Finding, SiteInputs};
use crate::seo_rules::AssetKind;

/// Hosts that serve optimised images. Images from them are not flagged as legacy or hotlinked.
const CDN_HOSTS: [&str; 8] = [
    "cloudinary.com",
    "imgix.net",
    "cloudfront.net",
    "imagekit.io",
    "cloudflare.com",
    "ctfassets.net",
    "akamaized.net",
    "fastly.net",
];
const LEGACY_EXTENSIONS: [&str; 7] = [".jpg", ".jpeg", ".png", ".gif", ".bmp", ".tif", ".tiff"];
/// alt values that name the kind of image and nothing else.
const GENERIC_ALT: [&str; 7] = [
    "image", "photo", "picture", "img", "icon", "graphic", "banner",
];
/// Images at these positions (zero-based, in document order) count as above and below the fold.
const ABOVE_FOLD: usize = 2;
const BELOW_FOLD_FROM: usize = 3;
const ALT_LIMIT: usize = 125;
const SVG_LIMIT: usize = 5_000;
const LARGE_FILE: u64 = 200_000;
const OVERSIZED_FILE: u64 = 500_000;
/// Declared width and height at or below this, with a large file, is delivery waste.
const THUMBNAIL: u32 = 600;
/// Declared width at or above this, without srcset, is a fixed-size image.
const FIXED_WIDTH: u32 = 320;

pub(super) fn page_checks(inputs: &SiteInputs, p: &Parsed, is_start: bool, out: &mut Vec<Finding>) {
    let url = p.page.url.as_str();
    let html = p.html();
    let pictures: Vec<(usize, usize)> = p
        .named("picture")
        .iter()
        .map(|e| (e.body, e.close))
        .collect();
    let imgs = p.named("img");

    let mut missing_alt = Vec::new();
    let mut alt_quality = Vec::new();
    let mut alt_long = Vec::new();
    let mut dims = Vec::new();
    let mut aspect = Vec::new();
    let mut lazy_missing = Vec::new();
    let mut lazy_above = Vec::new();
    let mut legacy = Vec::new();
    let mut not_responsive = Vec::new();
    let mut filenames = Vec::new();
    let mut broken = Vec::new();
    let mut hotlinked = Vec::new();

    for (index, img) in imgs.iter().enumerate() {
        let src = img.attr("src").map_or("", str::trim);
        let label = if src.is_empty() {
            "(no src)".to_string()
        } else {
            src.to_string()
        };
        let in_picture = pictures
            .iter()
            .any(|&(from, to)| img.open >= from && img.open < to);

        match img.attr("alt").map(str::trim) {
            None => missing_alt.push(label.clone()),
            Some("") => {}
            Some(alt) => {
                if looks_like_filename(alt)
                    || GENERIC_ALT.contains(&alt.to_ascii_lowercase().as_str())
                {
                    alt_quality.push(alt.to_string());
                }
                if alt.chars().count() > ALT_LIMIT {
                    alt_long.push(label.clone());
                }
            }
        }

        if !positive_int(img.attr("width")) || !positive_int(img.attr("height")) {
            dims.push(label.clone());
        }
        if let (Some((w, h)), Some(css)) =
            (attr_size(img), css_aspect(img.attr("style").unwrap_or("")))
        {
            let attr_ratio = f64::from(w) / f64::from(h);
            if (attr_ratio - css).abs() / attr_ratio > 0.1 {
                aspect.push(label.clone());
            }
        }

        let lazy = img.attr("loading").map(str::trim) == Some("lazy");
        if index < ABOVE_FOLD && lazy {
            lazy_above.push(label.clone());
        }
        if index >= BELOW_FOLD_FROM && !lazy {
            lazy_missing.push(label.clone());
        }

        if src.is_empty() || src == "#" || src.starts_with("data:error") {
            broken.push(label.clone());
        } else if !src.starts_with("data:") {
            if let Some(abs) = resolve(url, src) {
                let host = host_of(&abs);
                let cdn = CDN_HOSTS
                    .iter()
                    .any(|c| host == *c || host.ends_with(&format!(".{c}")));
                let lower_path = path_of(&abs).to_ascii_lowercase();
                if LEGACY_EXTENSIONS.iter().any(|e| lower_path.ends_with(e)) && !cdn && !in_picture
                {
                    legacy.push(label.clone());
                }
                if !same_site(&abs, url) && !cdn {
                    hotlinked.push(abs.clone());
                }
            }
        }

        let width = img.attr("width").and_then(|w| w.trim().parse::<u32>().ok());
        if !img.has("srcset") && !in_picture && width.is_some_and(|w| w >= FIXED_WIDTH) {
            not_responsive.push(label.clone());
        }
        if let Some(stem) = file_stem(src) {
            if poor_filename(&stem) {
                filenames.push(stem);
            }
        }
    }

    if is_start {
        for asset in inputs
            .probes
            .assets
            .iter()
            .filter(|a| a.kind == AssetKind::Image && a.probe.status >= 400)
        {
            broken.push(format!("{} ({})", asset.probe.url, asset.probe.status));
        }
    }
    report(
        out,
        "IMG_ALT_MISSING",
        true,
        url,
        "image(s) have no alt attribute",
        &missing_alt,
    );
    report(
        out,
        "IMG_ALT_QUALITY",
        false,
        url,
        "alt text(s) are a filename or a generic word",
        &alt_quality,
    );
    report(
        out,
        "IMG_ALT_TOO_LONG",
        true,
        url,
        "image(s) have alt text over 125 characters",
        &alt_long,
    );
    report(
        out,
        "IMG_DIMENSIONS_MISSING",
        true,
        url,
        "image(s) lack width or height (causes layout shift)",
        &dims,
    );
    report(
        out,
        "IMG_ASPECT_MISMATCH",
        true,
        url,
        "image(s) set an aspect ratio that differs from their width and height",
        &aspect,
    );
    report(
        out,
        "IMG_LAZY_ABOVE_FOLD",
        false,
        url,
        "image(s) near the top use loading=lazy",
        &lazy_above,
    );
    report(
        out,
        "IMG_LAZY_MISSING",
        false,
        url,
        "image(s) below the fold lack loading=lazy",
        &lazy_missing,
    );
    report(
        out,
        "IMG_LEGACY_FORMAT",
        false,
        url,
        "image(s) use JPEG, PNG, GIF or BMP and are not on a CDN",
        &legacy,
    );
    report(
        out,
        "IMG_NOT_RESPONSIVE",
        false,
        url,
        "image(s) at a fixed size have no srcset",
        &not_responsive,
    );
    report(
        out,
        "IMG_FILENAME_QUALITY",
        false,
        url,
        "image filename(s) are not descriptive",
        &filenames,
    );
    report(
        out,
        "IMG_HOTLINKED",
        false,
        url,
        "image(s) are hotlinked from another site",
        &hotlinked,
    );
    report(
        out,
        "IMG_BROKEN",
        true,
        url,
        "image(s) have no usable source",
        &broken,
    );

    let figures = p
        .named("figure")
        .iter()
        .filter(|f| !f.inner(html).to_ascii_lowercase().contains("<figcaption"))
        .count();
    if figures > 0 {
        let message = format!("{figures} figure(s) have no figcaption");
        out.push(flag(
            "images",
            "IMG_FIGURE_NO_CAPTION",
            message,
            Some(url),
            false,
        ));
    }

    let big_svgs: Vec<String> = p
        .named("svg")
        .iter()
        .map(|s| s.outer(html).len())
        .filter(|&n| n > SVG_LIMIT)
        .map(|n| format!("{} KB", n / 1000))
        .collect();
    report(
        out,
        "IMG_INLINE_SVG_LARGE",
        false,
        url,
        "inline SVG(s) are over 5 KB",
        &big_svgs,
    );

    let bare_pictures = p
        .named("picture")
        .iter()
        .filter(|pic| !pic.inner(html).to_ascii_lowercase().contains("<img"))
        .count();
    if bare_pictures > 0 {
        let message = format!("{bare_pictures} <picture> element(s) have no <img> fallback");
        out.push(flag(
            "images",
            "IMG_PICTURE_NO_FALLBACK",
            message,
            Some(url),
            true,
        ));
    }

    if is_start {
        file_size_rules(inputs, url, &imgs, &pictures, out);
    }
}

/// Start page only: image files over the size limits, and small images served from large files.
fn file_size_rules(
    inputs: &SiteInputs,
    url: &str,
    imgs: &[&El],
    pictures: &[(usize, usize)],
    out: &mut Vec<Finding>,
) {
    let large: Vec<String> = inputs
        .probes
        .assets
        .iter()
        .filter(|a| a.kind == AssetKind::Image)
        .filter_map(|a| {
            let bytes = a
                .probe
                .header("content-length")?
                .trim()
                .parse::<u64>()
                .ok()?;
            (bytes > LARGE_FILE).then(|| format!("{} ({} KB)", a.probe.url, bytes / 1000))
        })
        .collect();
    report(
        out,
        "IMG_FILE_SIZE_LARGE",
        true,
        url,
        "image file(s) are over 200 KB",
        &large,
    );

    let mut heavy = Vec::new();
    for img in imgs {
        let in_picture = pictures
            .iter()
            .any(|&(from, to)| img.open >= from && img.open < to);
        let small = attr_size(img).is_some_and(|(w, h)| w <= THUMBNAIL && h <= THUMBNAIL);
        if !small || img.has("srcset") || in_picture {
            continue;
        }
        let Some(abs) = img
            .attr("src")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .and_then(|s| resolve(url, s))
        else {
            continue;
        };
        let bytes = inputs
            .probes
            .assets
            .iter()
            .find(|a| a.kind == AssetKind::Image && a.probe.url == abs)
            .and_then(|a| a.probe.header("content-length"))
            .and_then(|v| v.trim().parse::<u64>().ok());
        if bytes.is_some_and(|b| b > OVERSIZED_FILE) {
            heavy.push(abs);
        }
    }
    report(
        out,
        "IMG_OVERSIZED_DELIVERY",
        false,
        url,
        "small image(s) without srcset are served from large files",
        &heavy,
    );
}

fn positive_int(value: Option<&str>) -> bool {
    value
        .and_then(|v| v.trim().parse::<u32>().ok())
        .is_some_and(|n| n > 0)
}

/// Integer width and height attributes, when both are present and non-zero.
fn attr_size(img: &El) -> Option<(u32, u32)> {
    let w = img.attr("width")?.trim().parse::<u32>().ok()?;
    let h = img.attr("height")?.trim().parse::<u32>().ok()?;
    (w > 0 && h > 0).then_some((w, h))
}

/// The width-to-height ratio an inline `aspect-ratio` declaration sets, if it has one.
fn css_aspect(style: &str) -> Option<f64> {
    let value = style.split(';').find_map(|d| {
        let (key, value) = d.split_once(':')?;
        key.trim()
            .eq_ignore_ascii_case("aspect-ratio")
            .then(|| value.trim().to_string())
    })?;
    let ratio = match value.split_once('/') {
        Some((a, b)) => a.trim().parse::<f64>().ok()? / b.trim().parse::<f64>().ok()?,
        None => value.parse::<f64>().ok()?,
    };
    (ratio.is_finite() && ratio > 0.0).then_some(ratio)
}

/// The file name without its extension, for raster images. `None` for data URLs and SVG.
fn file_stem(src: &str) -> Option<String> {
    if src.is_empty() || src.starts_with("data:") {
        return None;
    }
    let path = src.split(|c| c == '?' || c == '#').next().unwrap_or("");
    let segment = path.rsplit('/').next().unwrap_or("");
    if segment.to_ascii_lowercase().ends_with(".svg") {
        return None;
    }
    let stem = segment.rsplit_once('.').map_or(segment, |(stem, _)| stem);
    (!stem.is_empty()).then(|| stem.to_string())
}

/// Camera, device and generic names: IMG_1234, DSC0001, image1, photo, a 16-character hash.
fn poor_filename(stem: &str) -> bool {
    let s = stem.to_ascii_lowercase();
    if s.len() >= 16 && s.chars().all(|c| c.is_ascii_hexdigit()) {
        return true;
    }
    if s.len() >= 7 && s.starts_with('p') && s[1..].chars().all(|c| c.is_ascii_digit()) {
        return true;
    }
    let numbered = |prefix: &str| {
        s.strip_prefix(prefix).is_some_and(|rest| {
            let rest = rest.trim_start_matches(|c| c == '_' || c == '-');
            rest.is_empty() || rest.chars().all(|c| c.is_ascii_digit())
        })
    };
    [
        "img",
        "dsc",
        "dcim",
        "image",
        "photo",
        "pic",
        "picture",
        "screenshot",
        "untitled",
    ]
    .iter()
    .any(|p| numbered(p))
}

/// Alt text that is a file name: ends in an image extension, or is a camera name.
fn looks_like_filename(alt: &str) -> bool {
    let lower = alt.to_ascii_lowercase();
    [".jpg", ".jpeg", ".png", ".webp", ".gif", ".svg"]
        .iter()
        .any(|e| lower.ends_with(e))
        || lower.starts_with("img_")
        || lower.starts_with("dsc")
}

#[cfg(test)]
mod tests {
    use super::super::tests::support::{has, page, run, site};
    use super::*;
    use crate::seo_rules::{AssetProbe, Probe};

    /// Findings for a single start page whose body is the given markup.
    fn check(html: &str, code: &str) -> bool {
        has(&run(&site(vec![page("https://ex.test/", html)])), code)
    }

    #[test]
    fn missing_alt_is_flagged_and_empty_alt_is_decorative() {
        assert!(check(
            r#"<img src="a.webp" width="1" height="1">"#,
            "IMG_ALT_MISSING"
        ));
        assert!(!check(
            r#"<img src="a.webp" alt="" width="1" height="1">"#,
            "IMG_ALT_MISSING"
        ));
    }

    #[test]
    fn generic_and_filename_alt_text_is_low_quality() {
        assert!(check(
            r#"<img src="a.webp" alt="image">"#,
            "IMG_ALT_QUALITY"
        ));
        assert!(check(
            r#"<img src="a.webp" alt="IMG_2041.jpg">"#,
            "IMG_ALT_QUALITY"
        ));
        assert!(!check(
            r#"<img src="a.webp" alt="Revenue by quarter">"#,
            "IMG_ALT_QUALITY"
        ));
    }

    #[test]
    fn long_alt_text_is_flagged() {
        let long = "x".repeat(130);
        assert!(check(
            &format!(r#"<img src="a.webp" alt="{long}">"#),
            "IMG_ALT_TOO_LONG"
        ));
        assert!(!check(
            r#"<img src="a.webp" alt="short">"#,
            "IMG_ALT_TOO_LONG"
        ));
    }

    #[test]
    fn missing_dimensions_are_flagged() {
        assert!(check(
            r#"<img src="a.webp" alt="a">"#,
            "IMG_DIMENSIONS_MISSING"
        ));
        assert!(!check(
            r#"<img src="a.webp" alt="a" width="10" height="5">"#,
            "IMG_DIMENSIONS_MISSING"
        ));
    }

    #[test]
    fn inline_aspect_ratio_that_conflicts_with_attributes_is_flagged() {
        let bad =
            r#"<img src="a.webp" alt="a" width="1200" height="800" style="aspect-ratio: 1 / 1">"#;
        assert!(check(bad, "IMG_ASPECT_MISMATCH"));
        let ok =
            r#"<img src="a.webp" alt="a" width="1200" height="800" style="aspect-ratio: 3 / 2">"#;
        assert!(!check(ok, "IMG_ASPECT_MISMATCH"));
    }

    #[test]
    fn images_below_the_fold_without_lazy_loading_are_advisory() {
        let imgs: String = (0..5)
            .map(|i| format!(r#"<img src="p{i}.webp" alt="p{i}" width="10" height="10">"#))
            .collect();
        assert!(check(&imgs, "IMG_LAZY_MISSING"));
        let lazy: String = (0..5)
            .map(|i| {
                format!(r#"<img src="p{i}.webp" alt="p" width="10" height="10" loading="lazy">"#)
            })
            .collect();
        assert!(!check(&lazy, "IMG_LAZY_MISSING"));
    }

    #[test]
    fn lazy_first_image_is_flagged_above_the_fold() {
        assert!(check(
            r#"<img src="hero.webp" alt="h" width="9" height="9" loading="lazy">"#,
            "IMG_LAZY_ABOVE_FOLD"
        ));
        assert!(!check(
            r#"<img src="hero.webp" alt="h" width="9" height="9">"#,
            "IMG_LAZY_ABOVE_FOLD"
        ));
    }

    #[test]
    fn legacy_formats_are_advisory_and_cdn_or_picture_images_are_not() {
        assert!(check(
            r#"<img src="/a.jpg" alt="a" width="9" height="9">"#,
            "IMG_LEGACY_FORMAT"
        ));
        assert!(!check(
            r#"<img src="/a.webp" alt="a" width="9" height="9">"#,
            "IMG_LEGACY_FORMAT"
        ));
        assert!(!check(
            r#"<img src="https://res.cloudinary.com/x/a.jpg" alt="a" width="9" height="9">"#,
            "IMG_LEGACY_FORMAT"
        ));
        let picture = r#"<picture><source srcset="a.avif"><img src="a.jpg" alt="a" width="9" height="9"></picture>"#;
        assert!(!check(picture, "IMG_LEGACY_FORMAT"));
    }

    #[test]
    fn fixed_size_images_without_srcset_are_advisory() {
        assert!(check(
            r#"<img src="a.webp" alt="a" width="800" height="600">"#,
            "IMG_NOT_RESPONSIVE"
        ));
        assert!(!check(
            r#"<img src="a.webp" alt="a" width="800" height="600" srcset="b.webp 2x">"#,
            "IMG_NOT_RESPONSIVE"
        ));
    }

    #[test]
    fn figures_without_captions_are_advisory() {
        assert!(check(
            "<figure><img src=\"a.webp\" alt=\"a\"></figure>",
            "IMG_FIGURE_NO_CAPTION"
        ));
        assert!(!check(
            "<figure><img src=\"a.webp\" alt=\"a\"><figcaption>Cap</figcaption></figure>",
            "IMG_FIGURE_NO_CAPTION"
        ));
    }

    #[test]
    fn camera_and_generic_filenames_are_flagged() {
        assert!(check(
            r#"<img src="/media/IMG_1234.jpg" alt="a" width="9" height="9">"#,
            "IMG_FILENAME_QUALITY"
        ));
        assert!(check(
            r#"<img src="/media/image1.webp" alt="a" width="9" height="9">"#,
            "IMG_FILENAME_QUALITY"
        ));
        assert!(!check(
            r#"<img src="/media/quarterly-revenue.webp" alt="a" width="9" height="9">"#,
            "IMG_FILENAME_QUALITY"
        ));
    }

    #[test]
    fn large_inline_svg_is_advisory() {
        let big = format!("<svg>{}</svg>", "<path d=\"M0 0\"/>".repeat(400));
        assert!(check(&big, "IMG_INLINE_SVG_LARGE"));
        assert!(!check(
            "<svg><path d=\"M0 0\"/></svg>",
            "IMG_INLINE_SVG_LARGE"
        ));
    }

    #[test]
    fn picture_without_img_fallback_is_flagged() {
        assert!(check(
            r#"<picture><source srcset="a.avif"></picture>"#,
            "IMG_PICTURE_NO_FALLBACK"
        ));
        assert!(!check(
            r#"<picture><source srcset="a.avif"><img src="a.jpg" alt="a"></picture>"#,
            "IMG_PICTURE_NO_FALLBACK"
        ));
    }

    #[test]
    fn hotlinked_images_are_advisory_and_first_party_images_are_not() {
        assert!(check(
            r#"<img src="https://images.other.test/a.webp" alt="a" width="9" height="9">"#,
            "IMG_HOTLINKED"
        ));
        assert!(!check(
            r#"<img src="/a.webp" alt="a" width="9" height="9">"#,
            "IMG_HOTLINKED"
        ));
    }

    #[test]
    fn images_without_a_source_are_broken() {
        assert!(check(r#"<img alt="a" width="9" height="9">"#, "IMG_BROKEN"));
        assert!(check(
            r##"<img src="#" alt="a" width="9" height="9">"##,
            "IMG_BROKEN"
        ));
    }

    #[test]
    fn start_page_probes_drive_broken_and_large_image_rules() {
        let mut inputs = site(vec![page(
            "https://ex.test/",
            r#"<img src="/a.webp" alt="a" width="9" height="9">"#,
        )]);
        let mut probe = Probe {
            url: "https://ex.test/a.webp".into(),
            status: 404,
            ..Default::default()
        };
        inputs.probes.assets = vec![AssetProbe {
            kind: AssetKind::Image,
            probe: probe.clone(),
        }];
        assert!(has(&run(&inputs), "IMG_BROKEN"));

        probe.status = 200;
        probe.headers = vec![("Content-Length".into(), "300000".into())];
        inputs.probes.assets = vec![AssetProbe {
            kind: AssetKind::Image,
            probe: probe.clone(),
        }];
        assert!(has(&run(&inputs), "IMG_FILE_SIZE_LARGE"));

        probe.headers = vec![("content-length".into(), "2000".into())];
        inputs.probes.assets = vec![AssetProbe {
            kind: AssetKind::Image,
            probe,
        }];
        let findings = run(&inputs);
        assert!(!has(&findings, "IMG_FILE_SIZE_LARGE"));
        assert!(!has(&findings, "IMG_BROKEN"));
    }

    #[test]
    fn oversized_delivery_needs_a_small_declared_size_and_a_large_file() {
        let mut inputs = site(vec![page(
            "https://ex.test/",
            r#"<img src="/t.webp" alt="t" width="200" height="200">"#,
        )]);
        inputs.probes.assets = vec![AssetProbe {
            kind: AssetKind::Image,
            probe: Probe {
                url: "https://ex.test/t.webp".into(),
                status: 200,
                headers: vec![("content-length".into(), "900000".into())],
                ..Default::default()
            },
        }];
        assert!(has(&run(&inputs), "IMG_OVERSIZED_DELIVERY"));
    }

    #[test]
    fn helper_rules_parse_sizes_filenames_and_ratios() {
        assert_eq!(css_aspect("aspect-ratio: 16/9"), Some(16.0 / 9.0));
        assert_eq!(css_aspect("color: red"), None);
        assert_eq!(file_stem("/a/b.jpg?x=1"), Some("b".into()));
        assert_eq!(file_stem("/a/b.svg"), None);
        assert!(poor_filename("DSC0001"));
        assert!(!poor_filename("hero"));
        assert!(looks_like_filename("IMG_2041.jpg"));
    }
}
