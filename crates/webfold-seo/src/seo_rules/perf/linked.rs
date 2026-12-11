//! Redirect facts from `probes.linkscan`: the page's own URL when it redirects, and scripts that
//! reach their final URL through redirects. Both come from the hop-by-hop chains and asset facts,
//! so nothing here fetches anything.

use super::*;

/// Trailing-slash-insensitive comparison of two URLs.
fn same_url(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

/// The page URL redirects before its content loads.
pub(super) fn page_redirects(
    inputs: &SiteInputs,
    page: &CrawledPage,
    url: Option<&str>,
    out: &mut Vec<Finding>,
) {
    let Some(chain) = inputs
        .probes
        .linkscan
        .chains
        .iter()
        .find(|c| same_url(&c.start, &page.url) && c.error.is_none())
    else {
        return;
    };
    if chain.hops.is_empty() {
        return;
    }
    warn(
        out,
        "PERF_PAGE_REDIRECTS",
        url,
        false,
        format!(
            "The page URL redirects {} time(s) before its content (ends at {})",
            chain.hops.len(),
            chain.final_url
        ),
    );
}

/// Scripts whose URL redirects before the final body. Start-page checks: the asset facts are one
/// list for the whole crawl.
pub(super) fn script_redirects(inputs: &SiteInputs, url: Option<&str>, out: &mut Vec<Finding>) {
    let moved: Vec<String> = inputs
        .probes
        .linkscan
        .assets
        .iter()
        .filter(|a| a.kind == "script" && a.hops > 0 && (200..300).contains(&a.status))
        .map(|a| format!("{} -> {} ({} hop(s))", a.url, a.final_url, a.hops))
        .collect();
    if moved.is_empty() {
        return;
    }
    warn(
        out,
        "PERF_SCRIPT_REDIRECTED",
        url,
        false,
        format!(
            "{} script(s) reach their code through redirects, which adds round-trips: {}",
            moved.len(),
            list(&moved, 5)
        ),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo_probe::linkscan::{AssetFact, Hop, RedirectChain};
    use crate::seo_rules::Probes;

    fn inputs_with(chains: Vec<RedirectChain>, assets: Vec<AssetFact>) -> SiteInputs {
        let page = CrawledPage {
            url: "https://ex.test/".to_string(),
            status: 200,
            html: "<body>x</body>".to_string(),
            ..Default::default()
        };
        let mut linkscan = crate::seo_probe::linkscan::LinkScanFacts::default();
        linkscan.chains = chains;
        linkscan.assets = assets;
        SiteInputs {
            start_url: "https://ex.test/".to_string(),
            pages: vec![page],
            probes: Probes {
                linkscan,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn chain(start: &str, hops: usize) -> RedirectChain {
        RedirectChain {
            start: start.to_string(),
            hops: (0..hops)
                .map(|_| Hop {
                    url: start.to_string(),
                    status: 301,
                    location: None,
                    kind: "http",
                })
                .collect(),
            final_url: "https://ex.test/final".to_string(),
            final_status: 200,
            loop_detected: false,
            error: None,
        }
    }

    fn asset(kind: &'static str, hops: usize) -> AssetFact {
        AssetFact {
            page: "https://ex.test/".to_string(),
            kind,
            url: "https://ex.test/a.js".to_string(),
            status: 200,
            final_url: "https://cdn.ex.test/a.js".to_string(),
            hops,
            content_type: None,
            content_length: None,
            body_bytes: 0,
            content_encoding: None,
            cache_control: None,
            etag: false,
            last_modified: false,
            same_origin: true,
            ..Default::default()
        }
    }

    #[test]
    fn page_redirect_fires_on_its_own_chain_only() {
        let page = CrawledPage {
            url: "https://ex.test/".to_string(),
            status: 200,
            ..Default::default()
        };
        let mut out = Vec::new();
        let redirected = inputs_with(vec![chain("https://ex.test/", 1)], vec![]);
        page_redirects(&redirected, &page, Some(&page.url), &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].code, "PERF_PAGE_REDIRECTS");

        let mut quiet = Vec::new();
        let direct = inputs_with(vec![chain("https://ex.test/", 0)], vec![]);
        page_redirects(&direct, &page, Some(&page.url), &mut quiet);
        assert!(quiet.is_empty());
    }

    #[test]
    fn script_redirect_needs_a_script_with_hops() {
        let mut out = Vec::new();
        script_redirects(
            &inputs_with(vec![], vec![asset("script", 1)]),
            Some("u"),
            &mut out,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].code, "PERF_SCRIPT_REDIRECTED");

        let mut quiet = Vec::new();
        script_redirects(
            &inputs_with(vec![], vec![asset("stylesheet", 1), asset("script", 0)]),
            Some("u"),
            &mut quiet,
        );
        assert!(quiet.is_empty());
    }
}
