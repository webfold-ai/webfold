//! The start page could not be fetched because the fetch layer's hop guard refused the address
//! (`canonry:site.reachability.refused-address`). A refusal is a policy outcome, not an outage:
//! the host may be up, but the address is private, loopback, link-local or otherwise not public.
//! A host that does not resolve, or a refused connection, stays `CRAWL_SITE_UNREACHABLE`.

use crate::seo::SignalSeverity;
use crate::seo_audit::{Finding, SiteInputs};
use crate::seo_rules::finding;

/// Longest fetch error quoted in the message.
const QUOTED_ERROR_CHARS: usize = 160;

/// True when a fetch error text is a hop-guard refusal. `crate::fetch` prefixes the guard's own
/// message with `refused ` when it wraps it, and the guard's address check names "non-public
/// address". A DNS failure reads "did not resolve" and is not a refusal.
pub(super) fn is_hop_guard_refusal(error: &str) -> bool {
    error.starts_with("refused") || error.contains("non-public address")
}

/// Emits `CRAWL_SITE_REFUSED_ADDRESS` and returns true when the start page failed on a hop-guard
/// refusal. Returns false otherwise, and the caller applies the unreachable rule.
pub(super) fn start_refused(inputs: &SiteInputs, out: &mut Vec<Finding>) -> bool {
    let Some(start) = inputs.pages.first() else {
        return false;
    };
    let Some(error) = start.fetch_error.as_deref() else {
        return false;
    };
    if start.status != 0 || !is_hop_guard_refusal(error) {
        return false;
    }
    let quoted: String = error.chars().take(QUOTED_ERROR_CHARS).collect();
    out.push(finding(
        "crawl",
        "CRAWL_SITE_REFUSED_ADDRESS",
        SignalSeverity::Fail,
        format!(
            "The start page's address is one the fetch layer refuses to dial (private, loopback, link-local or not public), so the site cannot be audited from its root: {quoted}"
        ),
        Some(&start.url),
        true,
    ));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo_audit::CrawledPage;
    use crate::fetch::hop_guard::{check_url_permitted, DestinationPolicy};

    fn start_with_error(error: Option<String>, status: u16) -> SiteInputs {
        SiteInputs {
            pages: vec![CrawledPage {
                url: "https://ex.test/".into(),
                status,
                fetch_error: error,
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn real_hop_guard_refusal_fires() {
        // The text the guard produces for a loopback address, wrapped as `crate::fetch` wraps it.
        let refusal = check_url_permitted("http://127.0.0.1/", DestinationPolicy::default())
            .expect_err("loopback must be refused under the default policy");
        let error = format!("refused {refusal}");
        assert!(is_hop_guard_refusal(&error));
        let inputs = start_with_error(Some(error), 0);
        let mut out = Vec::new();
        assert!(start_refused(&inputs, &mut out));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].code, "CRAWL_SITE_REFUSED_ADDRESS");
        assert!(out[0].penalized);
    }

    #[test]
    fn unresolved_host_and_connection_errors_are_not_refusals() {
        let dns = "destination host \"nope.invalid\" did not resolve: failed".to_string();
        let refused_conn = "error sending request: Connection refused (os error 111)".to_string();
        for error in [dns, refused_conn] {
            let inputs = start_with_error(Some(error), 0);
            let mut out = Vec::new();
            assert!(!start_refused(&inputs, &mut out));
            assert!(out.is_empty());
        }
    }

    #[test]
    fn answered_page_is_not_a_refusal() {
        let inputs = start_with_error(Some("refused x".into()), 503);
        let mut out = Vec::new();
        assert!(!start_refused(&inputs, &mut out));
    }
}
