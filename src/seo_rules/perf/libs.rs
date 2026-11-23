//! Known JavaScript libraries: which library and version a page loads, judged against a built-in
//! table, and HTML markup found inside script source.
//!
//! The table is built in and was written on 2026-11-23 from the published advisories and end-of-life
//! notices listed beside each entry. It is not fetched and not updated at run time. Versions come
//! from the script URL (`jquery@3.4.1`, `/libs/jquery/3.4.1/`) and from banner comments in the
//! start page's script bodies. A library with no readable version is not judged, except where the
//! table flags the whole library (AngularJS 1.x and moment.js).

use super::*;

/// How a table entry decides a version is affected.
#[derive(Clone, Copy)]
enum Affected {
    /// Any version whose leading number is `major` (or any major when None) and that is below `fixed_in`.
    BelowFixed {
        major: Option<u64>,
        fixed_in: &'static str,
    },
    /// Every version with this leading number, for a line that is end-of-life.
    MajorEndOfLife { major: u64 },
    /// Every version: the library is in maintenance mode.
    Maintenance,
}

struct LibRule {
    /// Lowercase library name as `lib_name` reads it from a script URL.
    name: &'static str,
    affected: Affected,
    /// Finding code: `PERF_JS_LIBRARY_VULNERABLE` for a published security fix, otherwise `PERF_JS_LIBRARY_OUTDATED`.
    code: &'static str,
    /// What the table entry rests on, for the message.
    why: &'static str,
}

const VULNERABLE: &str = "PERF_JS_LIBRARY_VULNERABLE";
const OUTDATED: &str = "PERF_JS_LIBRARY_OUTDATED";

/// Built-in table, written 2026-11-23.
const LIB_TABLE: &[LibRule] = &[
    LibRule {
        name: "jquery",
        affected: Affected::BelowFixed {
            major: None,
            fixed_in: "3.5.0",
        },
        code: VULNERABLE,
        why: "below 3.5.0, which fixed XSS in htmlPrefilter (CVE-2020-11022, CVE-2020-11023)",
    },
    LibRule {
        name: "bootstrap",
        affected: Affected::BelowFixed {
            major: Some(3),
            fixed_in: "3.4.1",
        },
        code: VULNERABLE,
        why: "3.x below 3.4.1, which fixed XSS in tooltip and popover data attributes (CVE-2019-8331)",
    },
    LibRule {
        name: "bootstrap",
        affected: Affected::BelowFixed {
            major: Some(4),
            fixed_in: "4.3.1",
        },
        code: VULNERABLE,
        why: "4.x below 4.3.1, which fixed the same XSS (CVE-2019-8331)",
    },
    LibRule {
        name: "lodash",
        affected: Affected::BelowFixed {
            major: None,
            fixed_in: "4.17.21",
        },
        code: VULNERABLE,
        why: "below 4.17.21, which fixed command injection and prototype pollution (CVE-2021-23337, CVE-2020-28500)",
    },
    LibRule {
        name: "angular",
        affected: Affected::MajorEndOfLife { major: 1 },
        code: OUTDATED,
        why: "AngularJS 1.x reached end of life on 2022-01-01 and receives no security fixes",
    },
    LibRule {
        name: "moment",
        affected: Affected::Maintenance,
        code: OUTDATED,
        why: "moment.js has been in maintenance mode since 2020 and recommends newer date libraries",
    },
];

/// A library and version found on the page, with where it was found.
#[derive(Debug, PartialEq)]
struct Hit {
    name: String,
    version: String,
    source: String,
}

/// Leading numeric parts of a dotted version, e.g. `3.4.1-beta` gives `[3, 4, 1]`.
fn version_parts(v: &str) -> Vec<u64> {
    v.split('.')
        .map_while(|p| {
            let digits: String = p.chars().take_while(char::is_ascii_digit).collect();
            digits.parse().ok()
        })
        .collect()
}

/// Whether `a` is below `b`, comparing numeric parts and treating missing parts as zero.
fn below(a: &[u64], b: &[u64]) -> bool {
    let n = a.len().max(b.len());
    for i in 0..n {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        if x != y {
            return x < y;
        }
    }
    false
}

/// The table entries a hit falls under.
fn rules_for(hit: &Hit) -> Vec<&'static LibRule> {
    let parts = version_parts(&hit.version);
    LIB_TABLE
        .iter()
        .filter(|r| r.name == hit.name)
        .filter(|r| match r.affected {
            Affected::Maintenance => true,
            Affected::MajorEndOfLife { major } => parts.first() == Some(&major),
            Affected::BelowFixed { major, fixed_in } => {
                !parts.is_empty()
                    && major.is_none_or(|m| parts.first() == Some(&m))
                    && below(&parts, &version_parts(fixed_in))
            }
        })
        .collect()
}

/// The library name before any dot, so `bootstrap.bundle.min.js` reads as `bootstrap`.
fn library_name(url: &str) -> (String, String) {
    let (name, version) = super::lib_name(url);
    (name.split('.').next().unwrap_or("").to_string(), version)
}

/// Banner comments that name a library and version. Only the first 400 bytes are read.
fn banner_hits(body: &str, source: &str, out: &mut Vec<Hit>) {
    let head: String = body.chars().take(400).collect();
    let markers: [(&str, &str); 3] = [
        ("jQuery v", "jquery"),
        ("Bootstrap v", "bootstrap"),
        ("AngularJS v", "angular"),
    ];
    for (marker, name) in markers {
        if let Some(rest) = head.split(marker).nth(1) {
            let version: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            if !version.is_empty() {
                out.push(Hit {
                    name: name.to_string(),
                    version,
                    source: source.to_string(),
                });
            }
        }
    }
    if head.contains("moment.js") {
        if let Some(rest) = head.split("version : ").nth(1) {
            let version: String = rest
                .chars()
                .take_while(|c| c.is_ascii_digit() || *c == '.')
                .collect();
            out.push(Hit {
                name: "moment".to_string(),
                version,
                source: source.to_string(),
            });
        }
    }
}

/// Library hits for one page: script URLs in its HTML, and on the start page the banners of the
/// probed script bodies.
fn hits(inputs: &SiteInputs, doc: &Doc, is_start: bool) -> Vec<Hit> {
    let mut found = Vec::new();
    for e in doc.els.iter().filter(|e| e.name == "script") {
        if let Some(src) = src_of(e) {
            let (name, version) = library_name(src);
            if !name.is_empty() {
                found.push(Hit {
                    name,
                    version,
                    source: src.to_string(),
                });
            }
        }
    }
    if is_start {
        for a in inputs
            .probes
            .assets
            .iter()
            .filter(|a| a.kind == AssetKind::Script && ok_status(&a.probe))
        {
            banner_hits(&a.probe.body, &a.probe.url, &mut found);
        }
    }
    found
}

/// Judge the libraries a page loads.
pub(super) fn checks(
    inputs: &SiteInputs,
    doc: &Doc,
    url: Option<&str>,
    is_start: bool,
    out: &mut Vec<Finding>,
) {
    let mut vulnerable: Vec<String> = Vec::new();
    let mut vulnerable_why: Vec<&str> = Vec::new();
    let mut outdated: Vec<String> = Vec::new();
    let mut outdated_why: Vec<&str> = Vec::new();
    for hit in hits(inputs, doc, is_start) {
        for rule in rules_for(&hit) {
            let label = format!("{} {} ({})", hit.name, hit.version, hit.source);
            let (items, why) = if rule.code == VULNERABLE {
                (&mut vulnerable, &mut vulnerable_why)
            } else {
                (&mut outdated, &mut outdated_why)
            };
            items.push(label);
            if !why.contains(&rule.why) {
                why.push(rule.why);
            }
        }
    }
    if !vulnerable.is_empty() {
        out.push(finding(
            CATEGORY,
            VULNERABLE,
            SignalSeverity::Fail,
            format!(
                "{} library version(s) without a published security fix applied: {}. Built-in table of 2026-11-23: {}",
                vulnerable.len(),
                list(&vulnerable, 3),
                vulnerable_why.join("; ")
            ),
            url,
            true,
        ));
    }
    if !outdated.is_empty() {
        warn(
            out,
            OUTDATED,
            url,
            false,
            format!(
                "{} outdated library version(s) loaded: {}. Built-in table of 2026-11-23: {}",
                outdated.len(),
                list(&outdated, 3),
                outdated_why.join("; ")
            ),
        );
    }
}

/// HTML content tags inside script source: a text or markup payload shipped in a bundle.
const CONTENT_MARKERS: &[&str] = &["<h1", "<h2", "<h3", "<p>", "<p class", "<a href", "<li>"];

/// Count of HTML content markers in one script body.
fn content_markers(body: &str) -> usize {
    let lower = body.to_ascii_lowercase();
    CONTENT_MARKERS
        .iter()
        .map(|m| lower.matches(m).count())
        .sum()
}

/// Content markup in the page's inline scripts, and in the start page's probed script bodies.
pub(super) fn content_in_js(
    inputs: &SiteInputs,
    doc: &Doc,
    url: Option<&str>,
    is_start: bool,
    out: &mut Vec<Finding>,
) {
    let mut found: Vec<usize> = Vec::new();
    let mut scripts: Vec<&str> = doc
        .els
        .iter()
        .filter(|e| e.name == "script" && src_of(e).is_none())
        .map(|e| e.raw.as_str())
        .collect();
    if is_start {
        scripts.extend(
            inputs
                .probes
                .assets
                .iter()
                .filter(|a| a.kind == AssetKind::Script && ok_status(&a.probe))
                .map(|a| a.probe.body.as_str()),
        );
    }
    for body in scripts {
        let n = content_markers(body);
        if n > 0 {
            found.push(n);
        }
    }
    let total: usize = found.iter().sum();
    if total >= 3 {
        warn(
            out,
            "PERF_CONTENT_IN_JS",
            url,
            false,
            format!(
                "{total} HTML content tags (headings, paragraphs, links, list items) appear inside JavaScript source in {} script(s); that text reaches crawlers only after the script runs",
                found.len()
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(name: &str, version: &str) -> Hit {
        Hit {
            name: name.to_string(),
            version: version.to_string(),
            source: "s".to_string(),
        }
    }

    #[test]
    fn table_flags_only_affected_versions() {
        assert_eq!(rules_for(&hit("jquery", "3.4.1"))[0].code, VULNERABLE);
        assert!(rules_for(&hit("jquery", "3.5.0")).is_empty());
        assert!(rules_for(&hit("jquery", "")).is_empty());
        assert_eq!(rules_for(&hit("bootstrap", "3.3.7"))[0].code, VULNERABLE);
        assert!(rules_for(&hit("bootstrap", "4.3.1")).is_empty());
        assert_eq!(rules_for(&hit("bootstrap", "4.2.0"))[0].code, VULNERABLE);
        assert!(rules_for(&hit("bootstrap", "5.0.0")).is_empty());
        assert_eq!(rules_for(&hit("lodash", "4.17.20"))[0].code, VULNERABLE);
        assert!(rules_for(&hit("lodash", "4.17.21")).is_empty());
        assert_eq!(rules_for(&hit("angular", "1.8.2"))[0].code, OUTDATED);
        assert!(rules_for(&hit("angular", "2.0.0")).is_empty());
        assert_eq!(rules_for(&hit("moment", "2.29.4"))[0].code, OUTDATED);
    }

    #[test]
    fn library_names_and_banners_are_read() {
        assert_eq!(
            library_name("https://cdn.ex.test/bootstrap.bundle.min.js"),
            ("bootstrap".to_string(), String::new())
        );
        let mut found = Vec::new();
        banner_hits(
            "/*! jQuery v3.4.1 | (c) */",
            "https://ex.test/j.js",
            &mut found,
        );
        assert_eq!(
            found,
            vec![Hit {
                name: "jquery".to_string(),
                version: "3.4.1".to_string(),
                source: "https://ex.test/j.js".to_string(),
            }]
        );
    }

    #[test]
    fn content_markers_need_three() {
        assert_eq!(content_markers("var x = 1;"), 0);
        assert_eq!(content_markers("a('<h1>Hi</h1><p>one</p><p>two</p>')"), 4);
    }
}
