//! External link rules, from the target statuses `probes.linkscan.external` recorded. A target that
//! answers 404, 410 or 5xx, or whose redirect loops, is broken. A status of 0, 401, 403 or 429 does
//! not prove the link dead (the checker may have been refused or timed out), so it is not reported.

use super::flag;
use crate::seo_audit::{Finding, SiteInputs};

/// True when a failed request's error text says the host did not resolve or refused the
/// connection (ansvisor's `link-broken` definition counts DNS failure and connection refused).
/// Texts from the fetch layer: the hop guard's `did not resolve` and `resolved to no address`, the
/// resolver's `dns error` and `failed to lookup`, and a refused dial. A timeout is not listed, so
/// it stays unknown.
pub(super) fn unreachable_error(error: &str) -> bool {
    let e = error.to_ascii_lowercase();
    e.contains("did not resolve")
        || e.contains("resolved to no address")
        || e.contains("dns error")
        || e.contains("failed to lookup")
        || e.contains("name or service not known")
        || e.contains("connection refused")
}

pub(super) fn site_checks(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    for fact in &inputs.probes.linkscan.external {
        if fact.sources.is_empty() {
            continue;
        }
        let loops = fact.error.as_deref() == Some("redirect loop");
        let unreachable = fact.status == 0 && fact.error.as_deref().is_some_and(unreachable_error);
        let broken = loops
            || unreachable
            || matches!(fact.status, 404 | 410)
            || (500..600).contains(&fact.status);
        let redirected = fact.hops > 0 && (200..300).contains(&fact.status);
        if broken {
            let what = if loops {
                "redirects in a loop".to_string()
            } else if unreachable {
                "cannot be reached (DNS failure or refused connection)".to_string()
            } else {
                format!("answers HTTP {}", fact.status)
            };
            for source in &fact.sources {
                let message = format!("External link to {} {what}", fact.url);
                out.push(flag(
                    "links",
                    "LINK_EXTERNAL_BROKEN",
                    message,
                    Some(source),
                    true,
                ));
            }
        } else if redirected {
            for source in &fact.sources {
                let message = format!(
                    "External link to {} redirects {} time(s) to {}",
                    fact.url, fact.hops, fact.final_url
                );
                out.push(flag(
                    "links",
                    "LINK_EXTERNAL_REDIRECT",
                    message,
                    Some(source),
                    false,
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fetch::hop_guard::{resolve_permitted, DestinationPolicy};

    #[test]
    fn real_dns_failure_text_is_broken() {
        // The hop guard's own resolution error for a name that cannot resolve (.invalid is reserved).
        let err = resolve_permitted("broken-external.invalid", 80, DestinationPolicy::default())
            .expect_err("a .invalid name must not resolve");
        assert!(unreachable_error(&err));
        assert!(unreachable_error(&format!("refused {err}")));
    }

    #[test]
    fn refused_connection_is_broken_but_timeouts_are_unknown() {
        assert!(unreachable_error(
            "error sending request: Connection refused (os error 111)"
        ));
        assert!(!unreachable_error(
            "request timeout: https://x.test/ after 8000 ms"
        ));
        assert!(!unreachable_error("refused: redirect loop"));
    }
}
