//! External link rules, from the target statuses `probes.linkscan.external` recorded. A target that
//! answers 404, 410 or 5xx, or whose redirect loops, is broken. A status of 0, 401, 403 or 429 does
//! not prove the link dead (the checker may have been refused or timed out), so it is not reported.

use super::flag;
use crate::seo_audit::{Finding, SiteInputs};

pub(super) fn site_checks(inputs: &SiteInputs, out: &mut Vec<Finding>) {
    for fact in &inputs.probes.linkscan.external {
        if fact.sources.is_empty() {
            continue;
        }
        let loops = fact.error.as_deref() == Some("redirect loop");
        let broken = loops || matches!(fact.status, 404 | 410) || (500..600).contains(&fact.status);
        let redirected = fact.hops > 0 && (200..300).contains(&fact.status);
        if broken {
            let what = if loops {
                "redirects in a loop".to_string()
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
