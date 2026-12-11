//! Start-page checks: the subresources the crawl probed for the start page (sizes, caching,
//! source maps, minification, font loading, robots and failed loads). Owned by one author with
//! `perf.rs`.

use super::*;

// ─────────────────────────────────────────────────────────────────────────────
// Start-page checks: the probed subresources
// ─────────────────────────────────────────────────────────────────────────────

/// Assets of one kind, over a size, from their content-length.
fn over(assets: &[AssetProbe], kinds: &[AssetKind], limit: usize) -> Vec<String> {
    assets
        .iter()
        .filter(|a| kinds.contains(&a.kind) && ok_status(&a.probe))
        .filter(|a| size(&a.probe).is_some_and(|s| s > limit))
        .map(|a| format!("{} ({} KB)", a.probe.url, size(&a.probe).unwrap_or(0) / KB))
        .collect()
}

pub(super) fn start_assets(inputs: &SiteInputs, page: &CrawledPage, out: &mut Vec<Finding>) {
    let url = Some(page.url.as_str());
    let assets = &inputs.probes.assets;
    let host = host_of_url(&page.url);
    let same_host: Vec<&AssetProbe> = assets
        .iter()
        .filter(|a| host_of_url(&a.probe.url) == host)
        .collect();

    let css_big = over(assets, &[AssetKind::Stylesheet], 150 * KB);
    if !css_big.is_empty() {
        warn(
            out,
            "PERF_CSS_FILE_LARGE",
            url,
            true,
            format!(
                "{} CSS file(s) over 150 KB: {}",
                css_big.len(),
                list(&css_big, 5)
            ),
        );
    }
    let js_big = over(assets, &[AssetKind::Script], 250 * KB);
    if !js_big.is_empty() {
        warn(
            out,
            "PERF_JS_FILE_LARGE",
            url,
            true,
            format!(
                "{} JavaScript file(s) over 250 KB: {}",
                js_big.len(),
                list(&js_big, 5)
            ),
        );
    }
    let mut images = over(assets, &[AssetKind::Image], 100 * KB);
    images.extend(
        assets
            .iter()
            .filter(|a| {
                a.kind == AssetKind::Image && {
                    let p = without_query(&a.probe.url).to_ascii_lowercase();
                    [".bmp", ".tif", ".tiff"].iter().any(|x| p.ends_with(x))
                }
            })
            .map(|a| a.probe.url.clone()),
    );
    if !images.is_empty() {
        warn(
            out,
            "PERF_IMAGE_ENCODING",
            url,
            true,
            format!(
                "{} image(s) over 100 KB or in BMP/TIFF: {}",
                images.len(),
                list(&images, 5)
            ),
        );
    }

    let total: usize = page.html.len()
        + assets
            .iter()
            .filter(|a| ok_status(&a.probe))
            .filter_map(|a| size(&a.probe))
            .sum::<usize>();
    if total > 1600 * KB {
        warn(
            out,
            "PERF_ASSET_TOTAL_WEIGHT",
            url,
            true,
            format!(
                "Page weight is about {} KB with its subresources (over 1600 KB)",
                total / KB
            ),
        );
    }

    let short: Vec<String> = same_host
        .iter()
        .filter(|a| ok_status(&a.probe) && short_cache(a.probe.header("cache-control")))
        .map(|a| a.probe.url.clone())
        .collect();
    if !short.is_empty() {
        warn(
            out,
            "PERF_ASSET_CACHE_SHORT",
            url,
            true,
            format!(
                "{} same-host asset(s) cached under an hour or not at all: {}",
                short.len(),
                list(&short, 5)
            ),
        );
    }
    let uncached: Vec<String> = same_host
        .iter()
        .filter(|a| ok_status(&a.probe) && !has_cache_policy(&a.probe.headers))
        .map(|a| a.probe.url.clone())
        .collect();
    if !uncached.is_empty() {
        warn(
            out,
            "PERF_CACHE_HEADERS_MISSING",
            url,
            true,
            format!(
                "{} same-host asset(s) without Cache-Control or Expires: {}",
                uncached.len(),
                list(&uncached, 5)
            ),
        );
    }

    let maps: Vec<String> = same_host
        .iter()
        .filter(|a| {
            matches!(a.kind, AssetKind::Script | AssetKind::Stylesheet)
                && (a
                    .probe
                    .body
                    .to_ascii_lowercase()
                    .contains("sourcemappingurl=")
                    || a.probe.header("sourcemap").is_some()
                    || a.probe.header("x-sourcemap").is_some())
        })
        .map(|a| a.probe.url.clone())
        .collect();
    if !maps.is_empty() {
        warn(
            out,
            "PERF_SOURCE_MAP_EXPOSED",
            url,
            true,
            format!(
                "{} same-host asset(s) expose a source map: {}",
                maps.len(),
                list(&maps, 5)
            ),
        );
    }

    let css_min: Vec<String> = same_host
        .iter()
        .filter(|a| {
            a.kind == AssetKind::Stylesheet
                && a.probe.body.len() >= 2048
                && unminified_css(&a.probe.body)
        })
        .map(|a| a.probe.url.clone())
        .collect();
    if !css_min.is_empty() {
        warn(
            out,
            "PERF_UNMINIFIED_CSS",
            url,
            true,
            format!(
                "{} same-host stylesheet(s) appear unminified: {}",
                css_min.len(),
                list(&css_min, 5)
            ),
        );
    }
    let js_min: Vec<String> = same_host
        .iter()
        .filter(|a| {
            a.kind == AssetKind::Script
                && a.probe.body.len() >= 2048
                && unminified_js(&a.probe.body)
        })
        .map(|a| a.probe.url.clone())
        .collect();
    if !js_min.is_empty() {
        warn(
            out,
            "PERF_UNMINIFIED_JS",
            url,
            true,
            format!(
                "{} same-host script(s) appear unminified: {}",
                js_min.len(),
                list(&js_min, 5)
            ),
        );
    }

    let bodies: Vec<&str> = assets
        .iter()
        .filter(|a| a.kind == AssetKind::Stylesheet && ok_status(&a.probe))
        .map(|a| a.probe.body.as_str())
        .collect();
    css_checks(&bodies, url, out);

    if let Some(robots) = inputs.robots_txt.as_deref() {
        let rules = Robots::parse_for(robots, "*");
        let blocked: Vec<String> = same_host
            .iter()
            .filter(|a| {
                matches!(a.kind, AssetKind::Script | AssetKind::Stylesheet)
                    && !rules.allows(path_of(&a.probe.url))
            })
            .map(|a| a.probe.url.clone())
            .collect();
        if !blocked.is_empty() {
            warn(
                out,
                "JS_STATIC_BLOCKED_RESOURCE",
                url,
                true,
                format!(
                    "robots.txt disallows {} script or stylesheet(s): {}",
                    blocked.len(),
                    list(&blocked, 5)
                ),
            );
        }
    }

    let failed: Vec<String> = assets
        .iter()
        .filter(|a| a.probe.status >= 400)
        .map(|a| format!("{} ({})", a.probe.url, a.probe.status))
        .collect();
    if !failed.is_empty() {
        warn(
            out,
            "JS_STATIC_FAILED_SUBRESOURCE",
            url,
            true,
            format!(
                "{} subresource(s) returned an error: {}",
                failed.len(),
                list(&failed, 5)
            ),
        );
    }
}
