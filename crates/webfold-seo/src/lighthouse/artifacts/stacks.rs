//! `stacks`: the libraries and frameworks the page uses, from its script URLs, its markup, its
//! generator meta tag and its response headers. `tech_stack` supplies the markup and header
//! signals; this file adds the JavaScript libraries it does not name, with versions read from URLs.

use super::context::{header_values, walk, Ctx};
use super::Stack;
use crate::tech_stack::{analyze, TechCategory};

/// A JavaScript library: its id, its name, its npm package, and the URL needles that name it.
const LIBRARIES: &[(&str, &str, &str, &[&str])] = &[
    ("jquery", "jQuery", "jquery", &["jquery"]),
    (
        "react",
        "React",
        "react",
        &[
            "react.production",
            "react.development",
            "/react@",
            "react-dom",
        ],
    ),
    (
        "vue",
        "Vue.js",
        "vue",
        &["vue.runtime", "vue.global", "vue.min", "/vue@", "vue.esm"],
    ),
    (
        "angular",
        "Angular",
        "@angular/core",
        &["@angular/core", "angular.min"],
    ),
    ("lodash", "Lodash", "lodash", &["lodash"]),
    (
        "moment",
        "Moment.js",
        "moment",
        &["moment.min", "moment-with-locales", "moment.js"],
    ),
    ("d3", "D3", "d3", &["d3.min", "d3.v", "/d3@", "d3.js"]),
    (
        "chartjs",
        "Chart.js",
        "chart.js",
        &["chart.umd", "chart.min", "chart.js"],
    ),
    ("gsap", "GSAP", "gsap", &["gsap.min", "gsap@", "/gsap."]),
    (
        "three",
        "Three.js",
        "three",
        &["three.min", "three.module", "three.js"],
    ),
    (
        "alpine",
        "Alpine.js",
        "alpinejs",
        &["alpine.min", "alpinejs", "alpine.js"],
    ),
    (
        "htmx",
        "htmx",
        "htmx.org",
        &["htmx.min", "htmx.js", "htmx@"],
    ),
    (
        "backbone",
        "Backbone.js",
        "backbone",
        &["backbone.min", "backbone.js"],
    ),
    (
        "swiper",
        "Swiper",
        "swiper",
        &["swiper-bundle", "swiper.min", "swiper@"],
    ),
    (
        "bootstrap",
        "Bootstrap",
        "bootstrap",
        &["bootstrap.min", "bootstrap.bundle", "bootstrap@"],
    ),
];

/// Detect the stacks of page `page`. A stack appears once, under its first signal.
pub(super) fn stacks(cx: &Ctx<'_>) -> Vec<Stack> {
    let mut out: Vec<Stack> = Vec::new();
    let push = |out: &mut Vec<Stack>, s: Stack| {
        if !out.iter().any(|o| o.id == s.id) {
            out.push(s);
        }
    };

    // Markup and header signals from `tech_stack`.
    let html = if cx.rendered_html.is_empty() {
        cx.page.html.as_str()
    } else {
        cx.rendered_html.as_str()
    };
    for finding in analyze(html, &cx.page.headers) {
        let js = finding.category == TechCategory::JsFramework;
        push(
            &mut out,
            Stack {
                id: slug(finding.name),
                name: finding.name.to_string(),
                version: None,
                npm: npm_of(finding.name),
                detector: if js { "js" } else { "other" },
            },
        );
    }

    // The generator meta tag names a CMS or a builder, often with its version.
    for visit in walk(&cx.dom) {
        let Some(el) = cx.dom.elements.get(visit.idx) else {
            continue;
        };
        if !el.local_name().eq_ignore_ascii_case("meta")
            || !el
                .attr("name")
                .is_some_and(|n| n.eq_ignore_ascii_case("generator"))
        {
            continue;
        }
        let content = el.attr("content").unwrap_or("").trim();
        if content.is_empty() {
            continue;
        }
        let (name, version) = split_generator(content);
        push(
            &mut out,
            Stack {
                id: slug(&name),
                name,
                version,
                npm: None,
                detector: "other",
            },
        );
    }

    // JavaScript libraries named by script URLs (and the rendered script list).
    let mut urls: Vec<String> = cx
        .render
        .map(|r| {
            r.scripts
                .iter()
                .filter(|s| !s.url.is_empty())
                .map(|s| s.url.clone())
                .collect()
        })
        .unwrap_or_default();
    for asset in cx.linkscan.assets.iter().filter(|a| a.kind == "script") {
        urls.push(asset.url.clone());
    }
    for url in &urls {
        let lower = url.to_ascii_lowercase();
        for (id, name, npm, needles) in LIBRARIES {
            if needles.iter().any(|n| lower.contains(n)) {
                push(
                    &mut out,
                    Stack {
                        id: (*id).to_string(),
                        name: (*name).to_string(),
                        version: version_after(&lower, needles),
                        npm: Some((*npm).to_string()),
                        detector: "js",
                    },
                );
            }
        }
    }
    // A stack the headers name (`X-Powered-By`) is a server stack.
    for value in header_values(&cx.page.headers, "x-powered-by") {
        let name = value.split('/').next().unwrap_or("").trim().to_string();
        if !name.is_empty() {
            push(
                &mut out,
                Stack {
                    id: slug(&name),
                    version: value.split_once('/').map(|(_, v)| v.trim().to_string()),
                    name,
                    npm: None,
                    detector: "other",
                },
            );
        }
    }
    out
}

/// A stable id: lower case, with runs of other characters turned into `-`.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// The npm package of a framework `tech_stack` names, when it has a well-known one.
fn npm_of(name: &str) -> Option<String> {
    let npm = match name {
        "React" => "react",
        "Vue.js" => "vue",
        "Next.js" => "next",
        "Nuxt.js" => "nuxt",
        "jQuery" => "jquery",
        "Svelte" => "svelte",
        "Bootstrap" => "bootstrap",
        "Tailwind CSS" => "tailwindcss",
        _ => return None,
    };
    Some(npm.to_string())
}

/// Split a generator string such as `WordPress 6.4.2` into its name and version.
fn split_generator(content: &str) -> (String, Option<String>) {
    let mut words = content.split_whitespace();
    let name = words.next().unwrap_or("").to_string();
    let version = words
        .find(|w| w.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .map(|v| {
            v.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.')
                .to_string()
        })
        .filter(|v| !v.is_empty());
    (name, version)
}

/// The version after the first needle in a URL, such as `3.6.0` in `jquery-3.6.0.min.js` or
/// `react@18.2.0`. Read as digits and dots only.
fn version_after(lower: &str, needles: &[&str]) -> Option<String> {
    let at = needles
        .iter()
        .filter_map(|n| lower.find(n).map(|i| i + n.len()))
        .min()?;
    let tail = &lower[at..];
    let start = tail.find(|c: char| c.is_ascii_digit())?;
    if start > 3 {
        return None;
    }
    let version: String = tail[start..]
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let version = version.trim_end_matches('.').to_string();
    if version.contains('.') {
        Some(version)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_read_from_a_url() {
        assert_eq!(
            version_after("https://cdn.test/jquery-3.6.0.min.js", &["jquery"]).as_deref(),
            Some("3.6.0")
        );
        assert_eq!(
            version_after("https://cdn.test/react@18.2.0/x.js", &["/react@"]).as_deref(),
            Some("18.2.0")
        );
        assert_eq!(slug("Next.js"), "next-js");
        assert_eq!(
            split_generator("WordPress 6.4.2").1.as_deref(),
            Some("6.4.2")
        );
    }
}
