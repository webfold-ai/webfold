//! The pre-launch checklist over an audit report: the items a script can check, answered from the
//! audit's findings, and the items a person must answer, listed with their owner and weight
//! (a behavioral port of the source suite's `launch_check.py` and its
//! `data/launch-checklist.json`, which the skills package carries at
//! `skills/seo-suite/data/launch-checklist.json`; see ATTRIBUTION.md).
//!
//! The checklist has two axes, as the source does. The weight is the checklist's: a blocking
//! item that fails stops a launch, a warning is to be fixed within two weeks, and an information
//! item is a decision to make or a nicety. The verdict is the audit's answer to one item: pass,
//! fail, warn (short of the item's weight: an undeclared sitemap, an hreflang set without
//! x-default), info (an information item whose subject is absent: a person decides), or not
//! applicable (the subject is not on the site: hreflang on a monolingual site, the source's
//! `skip`). Only a failed blocking item is open at launch.
//!
//! The automatic items are answered by the codes the audit emits, with one exception: the
//! structured-data item is answered by the entities the home page's JSON-LD actually declares
//! (`launch_check` takes their `@type` values), because the absence code for Organization is
//! emitted only on a site that has about or contact pages, so the absence of that code does not
//! mean the entity is present (Orca item 782 review). The manual items (the domain verification,
//! the conversion event, the redirect map of the old site, the brand profiles, the legal pages,
//! the field CWV after 28 days) are listed for a person, each with the role the checklist names as
//! its default owner.
//!
//! One divergence is recorded: the source's `ai_crawlers` item asks a person to confirm when
//! robots.txt names no AI crawler at all. The audit has a code only for a crawler that is
//! disallowed, so the item reads `info` when one is disallowed (the decision exists, confirm it)
//! and `pass` otherwise; it never blocks either way.

use std::collections::BTreeSet;

use crate::seo_audit::SiteReport;

/// A checklist item's weight.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Weight {
    /// Not passing stops the launch.
    Block,
    /// Fix within two weeks of launch.
    Warn,
    /// A decision to make, or optional.
    Info,
}

impl Weight {
    /// The checklist's own name for the weight, as the JSON reports it.
    pub fn name(self) -> &'static str {
        match self {
            Weight::Block => "block",
            Weight::Warn => "warn",
            Weight::Info => "info",
        }
    }
}

impl Verdict {
    /// The verdict's name, as the JSON reports it.
    pub fn name(&self) -> &'static str {
        match self {
            Verdict::Pass => "pass",
            Verdict::Fail(_) => "fail",
            Verdict::Warn(_) => "warn",
            Verdict::Info(_) => "info",
            Verdict::NotApplicable => "not_applicable",
        }
    }

    /// The codes behind the verdict; empty for pass and not applicable.
    pub fn codes(&self) -> &[&'static str] {
        match self {
            Verdict::Pass | Verdict::NotApplicable => &[],
            Verdict::Fail(c) | Verdict::Warn(c) | Verdict::Info(c) => c,
        }
    }
}

/// What the audit says about one automatic item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    /// The codes that failed it.
    Fail(Vec<&'static str>),
    /// Short of the item's weight: the codes that fell short.
    Warn(Vec<&'static str>),
    /// An information item: the codes the audit noticed, for a person to decide on.
    Info(Vec<&'static str>),
    /// The item's subject is not on the site.
    NotApplicable,
}

/// One automatic item and the audit's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoItem {
    pub id: &'static str,
    pub title: &'static str,
    pub owner: &'static str,
    pub weight: Weight,
    pub verdict: Verdict,
}

/// One manual item, for a person to answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManualItem {
    pub id: &'static str,
    pub title: &'static str,
    pub owner: &'static str,
    pub weight: Weight,
}

/// The checklist over one audit.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LaunchReport {
    pub auto: Vec<AutoItem>,
    pub manual: Vec<ManualItem>,
    /// The blocking items that failed: none of these may be open at launch.
    pub blocking: Vec<&'static str>,
}

/// How an automatic item reads the audit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// Fails when any of the codes was found.
    Any(&'static [&'static str]),
    /// Fails when the home page's JSON-LD declares none of the entity types the item needs; the
    /// verdict then names the absence code of each entity that is not there.
    HomeEntities {
        /// The `@type` values that satisfy the item, any one of them.
        any_of: &'static [&'static str],
        /// (the `@type` values of one entity, its absence code), one per entity the item names.
        entities: &'static [(&'static [&'static str], &'static str)],
    },
    /// Fails when any of `fail` was found; falls short of the weight when any of `warn` was.
    AnyOrWarn {
        fail: &'static [&'static str],
        warn: &'static [&'static str],
    },
}

/// One automatic item of the checklist.
struct Item {
    id: &'static str,
    title: &'static str,
    owner: &'static str,
    weight: Weight,
    rule: Rule,
    /// The item's subject is optional on the site: not applicable unless this code was found.
    present: Option<&'static str>,
}

/// The automatic items in the checklist's order.
const AUTO: &[Item] = &[
    Item {
        id: "reachable",
        title: "Homepage returns 200",
        owner: "engineering",
        weight: Weight::Block,
        rule: Rule::Any(&["CRAWL_SITE_UNREACHABLE", "CRAWL_SITE_REFUSED_ADDRESS"]),
        present: None,
    },
    Item {
        id: "https",
        title: "Production uses HTTPS; HTTP redirects to HTTPS",
        owner: "engineering",
        weight: Weight::Block,
        rule: Rule::Any(&["SECURITY_HTTPS"]),
        present: None,
    },
    Item {
        id: "robots",
        title: "robots.txt exists and does not disallow the whole site",
        owner: "engineering",
        weight: Weight::Block,
        rule: Rule::Any(&["ROBOTS_MISSING", "ROBOTS_BLOCKS_SITE", "TECH_ROBOTS_SYNTAX"]),
        present: None,
    },
    Item {
        id: "noindex",
        title: "Sampled pages have no noindex (remove staging blocks at launch)",
        owner: "engineering",
        weight: Weight::Block,
        rule: Rule::Any(&["NOINDEX", "CRAWL_HEADER_NOINDEX"]),
        present: None,
    },
    Item {
        id: "sitemap",
        title: "Sitemap is readable, has at least one URL and is declared in robots.txt",
        owner: "engineering",
        weight: Weight::Block,
        rule: Rule::AnyOrWarn {
            fail: &["SITEMAP_MISSING", "SITEMAP_EMPTY", "CRAWL_SITEMAP_INVALID"],
            warn: &["ROBOTS_NO_SITEMAP"],
        },
        present: None,
    },
    Item {
        id: "canonical",
        title: "Sampled pages have an absolute canonical pointing to the production domain",
        owner: "engineering",
        weight: Weight::Block,
        rule: Rule::Any(&[
            "NO_CANONICAL",
            "CRAWL_CANONICAL_INVALID",
            "CANONICAL_CROSS_HOST",
        ]),
        present: None,
    },
    Item {
        id: "titles",
        title: "Sampled pages have unique titles and meta descriptions",
        owner: "content",
        weight: Weight::Warn,
        rule: Rule::Any(&[
            "MISSING_TITLE",
            "MISSING_DESC",
            "DUPLICATE_TITLE",
            "DUPLICATE_DESCRIPTION",
        ]),
        present: None,
    },
    Item {
        id: "h1",
        title: "Each sampled page has one H1",
        owner: "content",
        weight: Weight::Warn,
        rule: Rule::Any(&["MISSING_H1", "MULTIPLE_H1"]),
        present: None,
    },
    Item {
        id: "lang",
        title: "The html element declares lang",
        owner: "engineering",
        weight: Weight::Warn,
        rule: Rule::Any(&["LANG_MISSING"]),
        present: None,
    },
    Item {
        id: "hreflang",
        title: "Multilingual sites: hreflang lists itself with full URLs (x-default recommended)",
        owner: "engineering",
        weight: Weight::Block,
        rule: Rule::AnyOrWarn {
            fail: &["HREFLANG_SELF_MISSING", "HREFLANG_RELATIVE_URL"],
            warn: &["HREFLANG_X_DEFAULT_MISSING"],
        },
        present: Some("HREFLANG_ALTERNATES_OBSERVED"),
    },
    Item {
        id: "jsonld",
        title: "Homepage has Organization or WebSite structured data",
        owner: "engineering",
        weight: Weight::Warn,
        rule: Rule::HomeEntities {
            any_of: HOME_ENTITY_TYPES,
            entities: &[
                (ORGANIZATION_TYPES, "SCHEMA_ORGANIZATION_MISSING"),
                (WEBSITE_TYPES, "SCHEMA_WEBSITE_MISSING"),
            ],
        },
        present: None,
    },
    Item {
        id: "og",
        title: "Homepage has og:title and an absolute og:image",
        owner: "design",
        weight: Weight::Warn,
        rule: Rule::Any(&["OG_TITLE_MISSING", "OG_IMAGE_MISSING"]),
        present: None,
    },
    Item {
        id: "viewport",
        title: "Viewport meta is present",
        owner: "engineering",
        weight: Weight::Block,
        rule: Rule::Any(&["MOBILE_VIEWPORT_MISSING"]),
        present: None,
    },
    Item {
        id: "not_found",
        title: "Unknown URLs return 404, not 200 (soft 404)",
        owner: "engineering",
        weight: Weight::Warn,
        rule: Rule::Any(&["TECH_SOFT_404"]),
        present: None,
    },
    Item {
        id: "speed",
        title: "Homepage responds in under 800 ms (local preview is indicative only)",
        owner: "engineering",
        weight: Weight::Warn,
        rule: Rule::Any(&["PERF_RESPONSE_TIME_SLOW"]),
        present: None,
    },
    Item {
        id: "llms_txt",
        title: "llms.txt exists (optional; not needed for Google Search)",
        owner: "content",
        weight: Weight::Info,
        rule: Rule::Any(&["AI_LLMS_TXT_MISSING"]),
        present: None,
    },
    Item {
        id: "ai_crawlers",
        title: "robots.txt AI crawler rules are a deliberate decision",
        owner: "product owner",
        weight: Weight::Info,
        rule: Rule::Any(&["AI_CRAWLER_BLOCKED", "AGENT_AI_CRAWLER_CLASS_BLOCKED"]),
        present: None,
    },
    Item {
        id: "favicon",
        title: "Favicon exists (shown in search results)",
        owner: "design",
        weight: Weight::Info,
        rule: Rule::Any(&["FAVICON_MISSING"]),
        present: None,
    },
];

/// The entity types the structured-data item accepts, as the source's `run_checks` reads them from
/// the home page (`Organization`, `WebSite`, `Corporation`, `OnlineBusiness`), with our own names
/// for the same entities (NewsMediaOrganization, the LocalBusiness family).
const ORGANIZATION_TYPES: &[&str] = &[
    "Organization",
    "Corporation",
    "NewsMediaOrganization",
    "OnlineBusiness",
    "LocalBusiness",
    "OnlineStore",
    "ProfessionalService",
];
const WEBSITE_TYPES: &[&str] = &["WebSite"];
const HOME_ENTITY_TYPES: &[&str] = &[
    "Organization",
    "Corporation",
    "NewsMediaOrganization",
    "OnlineBusiness",
    "LocalBusiness",
    "OnlineStore",
    "ProfessionalService",
    "WebSite",
];

/// The manual items in the checklist's order: id, title, owner, weight.
const MANUAL: &[(&str, &str, &str, Weight)] = &[
    (
        "gsc_verify",
        "GSC domain property verified (DNS TXT); submit the sitemap on launch day",
        "site owner",
        Weight::Block,
    ),
    (
        "bing_verify",
        "Bing Webmaster verified (can import from GSC); enable IndexNow",
        "site owner",
        Weight::Warn,
    ),
    (
        "conversion_tracking",
        "Primary conversion event fires once on the preview and is recorded",
        "engineering",
        Weight::Block,
    ),
    (
        "redirect_map",
        "When replacing an old site: every old URL with clicks has a 301",
        "engineering",
        Weight::Block,
    ),
    (
        "brand_profiles",
        "Social and directory profiles match the site name and description",
        "marketing",
        Weight::Info,
    ),
    (
        "legal_pages",
        "About, contact, privacy and terms pages exist and are linked from the footer",
        "product owner",
        Weight::Warn,
    ),
    (
        "cwv_field",
        "Check field CWV (LCP, INP, CLS) 28 days after launch",
        "engineering",
        Weight::Warn,
    ),
];

/// The codes of `rule`'s fail and warn sets that the audit found.
fn judge(rule: &Rule, found: &BTreeSet<&str>, home_types: &[String]) -> Verdict {
    let hits = |codes: &'static [&'static str]| -> Vec<&'static str> {
        codes
            .iter()
            .copied()
            .filter(|c| found.contains(*c))
            .collect()
    };
    match rule {
        Rule::Any(codes) => {
            let failed = hits(codes);
            if failed.is_empty() {
                Verdict::Pass
            } else {
                Verdict::Fail(failed)
            }
        }
        Rule::HomeEntities { any_of, entities } => {
            // Presence is read from the home page's own JSON-LD, not from the audit's absence codes.
            if home_types.iter().any(|t| any_of.contains(&t.as_str())) {
                Verdict::Pass
            } else {
                Verdict::Fail(
                    entities
                        .iter()
                        .filter(|(types, _)| {
                            !home_types.iter().any(|t| types.contains(&t.as_str()))
                        })
                        .map(|(_, code)| *code)
                        .collect(),
                )
            }
        }
        Rule::AnyOrWarn { fail, warn } => {
            let failed = hits(fail);
            if !failed.is_empty() {
                Verdict::Fail(failed)
            } else {
                let short = hits(warn);
                if short.is_empty() {
                    Verdict::Pass
                } else {
                    Verdict::Warn(short)
                }
            }
        }
    }
}

/// The checklist over one audit report. `home_types` are the JSON-LD `@type` values of the home
/// page, for the one item that reads presence rather than absence codes.
pub fn launch_check(report: &SiteReport, home_types: &[String]) -> LaunchReport {
    let found: BTreeSet<&str> = report.findings.iter().map(|f| f.code).collect();
    let mut out = LaunchReport::default();
    for item in AUTO {
        let verdict = match item.present {
            Some(present) if !found.contains(present) => Verdict::NotApplicable,
            _ => match judge(&item.rule, &found, home_types) {
                // An information item never fails: what the audit noticed is the person's call.
                Verdict::Fail(codes) if item.weight == Weight::Info => Verdict::Info(codes),
                v => v,
            },
        };
        if item.weight == Weight::Block && matches!(verdict, Verdict::Fail(_)) {
            out.blocking.push(item.id);
        }
        out.auto.push(AutoItem {
            id: item.id,
            title: item.title,
            owner: item.owner,
            weight: item.weight,
            verdict,
        });
    }
    for (id, title, owner, weight) in MANUAL {
        out.manual.push(ManualItem {
            id,
            title,
            owner,
            weight: *weight,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seo::SignalSeverity;
    use crate::seo_audit::Finding;
    use crate::seo_score::Scores;
    use std::collections::BTreeMap;

    fn report(codes: &[&'static str]) -> SiteReport {
        SiteReport {
            score: 100,
            category_scores: Scores::default(),
            bucket_scores: Scores::default(),
            pages: Vec::new(),
            findings: codes
                .iter()
                .map(|code| Finding {
                    category: "crawlability",
                    code,
                    severity: SignalSeverity::Warn,
                    message: String::new(),
                    url: None,
                    penalized: true,
                    also: Vec::new(),
                })
                .collect(),
            categories: Default::default(),
        }
    }

    fn item<'a>(r: &'a LaunchReport, id: &str) -> &'a AutoItem {
        r.auto.iter().find(|i| i.id == id).expect("item")
    }

    /// The checklist over a report from a home page with no structured data.
    fn check(codes: &[&'static str]) -> LaunchReport {
        launch_check(&report(codes), &[])
    }

    fn types(values: &[&str]) -> Vec<String> {
        values.iter().map(|s| s.to_string()).collect()
    }

    /// The one automatic item that is not applicable on a monolingual site.
    const NOT_APPLICABLE: &str = "hreflang";

    #[test]
    fn a_clean_audit_passes_every_automatic_item_and_lists_the_manual_ones() {
        let r = launch_check(&report(&[]), &types(&["WebSite"]));
        assert_eq!(r.auto.len(), 18);
        assert!(r.blocking.is_empty());
        for i in &r.auto {
            let expected = if i.id == NOT_APPLICABLE {
                Verdict::NotApplicable
            } else {
                Verdict::Pass
            };
            assert_eq!(i.verdict, expected, "{}", i.id);
        }
        assert_eq!(r.manual.len(), 7);
        assert_eq!(r.manual[0].id, "gsc_verify");
        assert_eq!(r.manual[0].owner, "site owner");
        assert_eq!(r.manual[0].weight, Weight::Block);
        // a multilingual site with every hreflang in order: pass
        let r = check(&["HREFLANG_ALTERNATES_OBSERVED"]);
        assert_eq!(item(&r, "hreflang").verdict, Verdict::Pass);
    }

    #[test]
    fn each_code_fails_its_item_and_blockers_are_collected() {
        let r = check(&[
            "NOINDEX",
            "SITEMAP_MISSING",
            "HREFLANG_ALTERNATES_OBSERVED",
            "HREFLANG_RELATIVE_URL",
            "MISSING_TITLE",
            "AI_LLMS_TXT_MISSING",
        ]);
        assert_eq!(item(&r, "noindex").verdict, Verdict::Fail(vec!["NOINDEX"]));
        assert_eq!(
            item(&r, "sitemap").verdict,
            Verdict::Fail(vec!["SITEMAP_MISSING"])
        );
        assert_eq!(
            item(&r, "hreflang").verdict,
            Verdict::Fail(vec!["HREFLANG_RELATIVE_URL"])
        );
        assert_eq!(
            item(&r, "titles").verdict,
            Verdict::Fail(vec!["MISSING_TITLE"])
        );
        // information items never fail: what the audit noticed is the person's decision
        assert_eq!(
            item(&r, "llms_txt").verdict,
            Verdict::Info(vec!["AI_LLMS_TXT_MISSING"])
        );
        assert_eq!(item(&r, "llms_txt").weight, Weight::Info);
        // the blockers, in checklist order
        assert_eq!(r.blocking, vec!["noindex", "sitemap", "hreflang"]);
    }

    /// The source rates an undeclared sitemap `warn` though the checklist weights the item
    /// `block`, and an hreflang set without x-default `warn` (a recommendation).
    #[test]
    fn an_undeclared_sitemap_or_a_missing_x_default_fall_short_without_blocking() {
        let r = check(&["ROBOTS_NO_SITEMAP"]);
        assert_eq!(
            item(&r, "sitemap").verdict,
            Verdict::Warn(vec!["ROBOTS_NO_SITEMAP"])
        );
        assert_eq!(item(&r, "sitemap").weight, Weight::Block);
        assert!(r.blocking.is_empty());
        let r = check(&["HREFLANG_ALTERNATES_OBSERVED", "HREFLANG_X_DEFAULT_MISSING"]);
        assert_eq!(
            item(&r, "hreflang").verdict,
            Verdict::Warn(vec!["HREFLANG_X_DEFAULT_MISSING"])
        );
        assert!(r.blocking.is_empty());
        // a failing code outranks the warning beside it
        let r = check(&["SITEMAP_EMPTY", "ROBOTS_NO_SITEMAP"]);
        assert_eq!(
            item(&r, "sitemap").verdict,
            Verdict::Fail(vec!["SITEMAP_EMPTY"])
        );
        assert_eq!(r.blocking, vec!["sitemap"]);
    }

    /// The structured-data item is answered by what the home page declares, not by the audit's
    /// absence codes: on a site without about or contact pages the Organization absence code is
    /// never emitted, so a pass read from the codes alone was wrong (Orca item 782 review).
    #[test]
    fn the_structured_data_item_reads_presence_from_the_home_page() {
        // no entity on the home page, and only the unconditional WebSite absence code in the report
        let r = launch_check(&report(&["SCHEMA_WEBSITE_MISSING"]), &types(&[]));
        assert_eq!(
            item(&r, "jsonld").verdict,
            Verdict::Fail(vec![
                "SCHEMA_ORGANIZATION_MISSING",
                "SCHEMA_WEBSITE_MISSING"
            ]),
            "neither entity is present, whatever the codes say"
        );
        // no code at all and no entity: still a failure
        let r = launch_check(&report(&[]), &types(&[]));
        assert_eq!(
            item(&r, "jsonld").verdict,
            Verdict::Fail(vec![
                "SCHEMA_ORGANIZATION_MISSING",
                "SCHEMA_WEBSITE_MISSING"
            ])
        );
        // either entity satisfies the item, as the source's set does
        for present in [
            &["WebSite"][..],
            &["Organization"][..],
            &["Corporation", "Thing"][..],
            &["OnlineBusiness"][..],
            &["LocalBusiness"][..],
            &["NewsMediaOrganization"][..],
        ] {
            let r = launch_check(
                &report(&["SCHEMA_ORGANIZATION_MISSING", "SCHEMA_WEBSITE_MISSING"]),
                &types(present),
            );
            assert_eq!(item(&r, "jsonld").verdict, Verdict::Pass, "{present:?}");
        }
        // an entity the item does not name does not satisfy it
        let r = launch_check(&report(&[]), &types(&["Article", "BreadcrumbList"]));
        assert_eq!(
            item(&r, "jsonld").verdict,
            Verdict::Fail(vec![
                "SCHEMA_ORGANIZATION_MISSING",
                "SCHEMA_WEBSITE_MISSING"
            ])
        );
    }

    #[test]
    fn information_items_carry_the_observation_and_never_block() {
        let r = check(&["FAVICON_MISSING", "AI_CRAWLER_BLOCKED"]);
        assert_eq!(
            item(&r, "favicon").verdict,
            Verdict::Info(vec!["FAVICON_MISSING"])
        );
        assert_eq!(
            item(&r, "ai_crawlers").verdict,
            Verdict::Info(vec!["AI_CRAWLER_BLOCKED"])
        );
        assert!(r.blocking.is_empty());
        assert_eq!(Verdict::Info(vec![]).name(), "info");
        assert_eq!(Verdict::Warn(vec![]).name(), "warn");
        assert_eq!(Verdict::NotApplicable.name(), "not_applicable");
        assert!(Verdict::NotApplicable.codes().is_empty());
    }

    #[test]
    fn verdict_names_follow_the_source_statuses() {
        assert_eq!(Verdict::Pass.name(), "pass");
        assert_eq!(Verdict::Fail(vec![]).name(), "fail");
        for w in [Weight::Block, Weight::Warn, Weight::Info] {
            assert!(!w.name().is_empty());
        }
    }

    #[test]
    fn every_item_matches_the_checklist() {
        assert_eq!(AUTO.len() + MANUAL.len(), 25);
        let ids: BTreeSet<&str> = AUTO
            .iter()
            .map(|a| a.id)
            .chain(MANUAL.iter().map(|m| m.0))
            .collect();
        assert_eq!(ids.len(), 25);
        // the checklist's weights: 8 blocking automatic items, 7 warnings, 3 information items
        let weights: BTreeMap<Weight, usize> = AUTO.iter().fold(BTreeMap::new(), |mut m, a| {
            *m.entry(a.weight).or_default() += 1;
            m
        });
        assert_eq!(weights[&Weight::Block], 8);
        assert_eq!(weights[&Weight::Warn], 7);
        assert_eq!(weights[&Weight::Info], 3);
        let every_code = |code: &'static str| {
            assert!(
                crate::seo_report::catalogue::severity_of(code).is_some(),
                "{code} is not a catalogue code"
            );
        };
        for item in AUTO {
            if let Some(present) = item.present {
                every_code(present);
            }
            match item.rule {
                Rule::Any(c) => c.iter().for_each(|c| every_code(c)),
                Rule::HomeEntities { entities, .. } => {
                    entities.iter().for_each(|(_, code)| every_code(code))
                }
                Rule::AnyOrWarn { fail, warn } => {
                    fail.iter().chain(warn).for_each(|c| every_code(c))
                }
            }
        }
    }
}
