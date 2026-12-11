//! Unused JavaScript during load (`seomator:perf-unused-js`). The incumbent needs per-file code
//! coverage: how many bytes of each file the runtime executed. The render collector fills
//! `ScriptRun::executed_bytes` from the runtime's function-level coverage (a function that never
//! ran is unused; code outside any function counts as executed), and the rule is silent for a
//! script without it. The incumbent's thresholds apply: a file with at least 20 KiB unused is
//! wasteful (warn), and 250 KiB unused in total fails. Only external files count; inline scripts
//! are not files.

use super::*;

/// Unused bytes in one file at which the file is wasteful.
const WASTEFUL_BYTES: u64 = 20 * 1024;
/// Unused bytes across all files at which the page fails.
const FAIL_TOTAL_BYTES: u64 = 250 * 1024;

fn kib(bytes: u64) -> String {
    format!("{} KiB", bytes / 1024)
}

pub(super) fn page_checks(
    inputs: &SiteInputs,
    page: &CrawledPage,
    url: Option<&str>,
    out: &mut Vec<Finding>,
) {
    let Some(render) = page_index(inputs, page).and_then(|i| inputs.probes.render.get(i)) else {
        return;
    };
    if !render.ran {
        return;
    }
    // Per file: unused = bytes the file has minus the bytes the runtime executed. A file with no
    // coverage figure is not counted.
    let files: Vec<u64> = render
        .scripts
        .iter()
        .filter(|s| !s.inline && !s.url.is_empty())
        .filter_map(|s| {
            s.executed_bytes
                .map(|executed| (s.bytes as u64).saturating_sub(executed.min(s.bytes as u64)))
        })
        .collect();
    if files.is_empty() {
        return;
    }
    let total: u64 = files.iter().sum();
    let wasteful = files.iter().filter(|b| **b >= WASTEFUL_BYTES).count();
    let fix = "Split bundles by route and load code when it is needed; drop libraries the page does not use.";
    if total >= FAIL_TOTAL_BYTES {
        out.push(finding(
            CATEGORY,
            "PERF_UNUSED_JS",
            SignalSeverity::Fail,
            format!(
                "{} of JavaScript loaded but never run during page load ({fix})",
                kib(total)
            ),
            url,
            true,
        ));
    } else if wasteful > 0 {
        out.push(finding(
            CATEGORY,
            "PERF_UNUSED_JS",
            SignalSeverity::Warn,
            format!(
                "{wasteful} JavaScript file(s) are mostly unused during load ({} in total) ({fix})",
                kib(total)
            ),
            url,
            true,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo_probe::render::{RenderFacts, ScriptRun};
    use crate::seo_rules::Probes;

    fn script(bytes: usize, executed: Option<u64>) -> ScriptRun {
        ScriptRun {
            url: "https://ex.test/app.js".into(),
            bytes,
            executed_bytes: executed,
            ..Default::default()
        }
    }

    fn codes(scripts: Vec<ScriptRun>) -> Vec<(&'static str, SignalSeverity)> {
        let page = CrawledPage {
            url: "https://ex.test/".into(),
            status: 200,
            ..Default::default()
        };
        let inputs = SiteInputs {
            start_url: page.url.clone(),
            pages: vec![page.clone()],
            probes: Probes {
                render: vec![RenderFacts {
                    ran: true,
                    scripts,
                    ..Default::default()
                }],
                ..Default::default()
            },
            ..Default::default()
        };
        let mut out = Vec::new();
        page_checks(&inputs, &page, Some(&page.url), &mut out);
        out.iter().map(|f| (f.code, f.severity)).collect()
    }

    #[test]
    fn no_coverage_figure_means_no_finding() {
        assert!(codes(vec![script(500 * 1024, None)]).is_empty());
    }

    #[test]
    fn one_wasteful_file_warns() {
        let c = codes(vec![script(40 * 1024, Some(4 * 1024))]);
        assert_eq!(c, vec![("PERF_UNUSED_JS", SignalSeverity::Warn)]);
    }

    #[test]
    fn a_mostly_used_file_is_silent() {
        assert!(codes(vec![script(40 * 1024, Some(35 * 1024))]).is_empty());
    }

    #[test]
    fn large_total_unused_fails() {
        let scripts = (0..4)
            .map(|_| script(100 * 1024, Some(10 * 1024)))
            .collect();
        let c = codes(scripts);
        assert_eq!(c, vec![("PERF_UNUSED_JS", SignalSeverity::Fail)]);
    }

    #[test]
    fn inline_scripts_are_not_files() {
        let inline = ScriptRun {
            inline: true,
            ..script(100 * 1024, Some(0))
        };
        assert!(codes(vec![inline]).is_empty());
    }
}
