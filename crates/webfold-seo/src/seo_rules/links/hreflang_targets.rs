//! hreflang rules that read the link scan's redirect chains and the page's own annotations: a
//! target that redirects, an x-default that shares its URL with a language alternate, and one URL
//! labelled with several languages.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use super::flag;
use super::i18n::hreflang_entries;
use super::Site;
use crate::crawl_plan::normalize;
use crate::seo_audit::{Finding, SiteInputs};

pub(super) fn site_checks(site: &Site, out: &mut Vec<Finding>) {
    let inputs: &SiteInputs = site.inputs;
    for p in &site.pages {
        let Some(own) = p.key() else { continue };
        let url = p.page.url.as_str();
        let entries = hreflang_entries(p);

        let mut redirected: HashSet<String> = HashSet::new();
        for (_, href) in &entries {
            let Some(target) = normalize(href) else {
                continue;
            };
            if target == own || !redirected.insert(target.clone()) {
                continue;
            }
            let chain = inputs.probes.linkscan.chains.iter().find(|c| {
                !c.hops.is_empty() && normalize(&c.start).as_deref() == Some(target.as_str())
            });
            if let Some(chain) = chain {
                let message = format!(
                    "hreflang target {target} redirects {} time(s) to {}",
                    chain.hops.len(),
                    chain.final_url
                );
                out.push(flag(
                    "i18n",
                    "I18N_HREFLANG_TO_REDIRECT",
                    message,
                    Some(url),
                    true,
                ));
            }
        }

        let x_default = entries
            .iter()
            .find(|(code, _)| code == "x-default")
            .and_then(|(_, href)| normalize(href));
        if let Some(xd) = x_default {
            let shared = entries.iter().any(|(code, href)| {
                code != "x-default" && normalize(href).as_deref() == Some(xd.as_str())
            });
            if shared {
                let message = format!(
                    "x-default and a language alternate both point at {xd}; check that this is the intended fallback"
                );
                out.push(flag(
                    "i18n",
                    "I18N_HREFLANG_XDEFAULT_SHARED",
                    message,
                    Some(url),
                    false,
                ));
            }
        }

        let mut by_url: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (code, href) in &entries {
            if code == "x-default" {
                continue;
            }
            if let Some(target) = normalize(href) {
                by_url.entry(target).or_default().insert(code.clone());
            }
        }
        for (target, codes) in &by_url {
            if codes.len() >= 2 {
                let list: Vec<&str> = codes.iter().map(String::as_str).collect();
                let message = format!(
                    "hreflang URL {target} is labelled with {} languages: {}",
                    codes.len(),
                    list.join(", ")
                );
                out.push(flag(
                    "i18n",
                    "I18N_HREFLANG_URL_MULTI_LANG",
                    message,
                    Some(url),
                    true,
                ));
            }
        }
    }
}
