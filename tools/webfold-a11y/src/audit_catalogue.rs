//! Webfold audit inventory. The CLI and SaaS consume identical source.
//! A recurring observation reuses the same categories and evidence.
use serde_json::{json, Value};

type Group = (
    &'static str,
    &'static str,
    &'static [&'static str],
    Option<&'static str>,
);
pub const GROUPS: &[Group] = &[
    (
        "infrastructure",
        "Infrastructure",
        &[
            "dns",
            "dnssec",
            "mail_security",
            "security_headers",
            "tech_stack",
        ],
        Some("best-practices"),
    ),
    ("accessibility", "Accessibility", &[], Some("accessibility")),
    ("performance", "Performance", &[], Some("performance")),
    ("seo", "SEO", &["seo"], Some("seo")),
    (
        "agent_readiness",
        "Agent readiness",
        &[],
        Some("agentic-browsing"),
    ),
];

pub fn categories() -> String {
    GROUPS
        .iter()
        .filter_map(|g| g.3)
        .collect::<Vec<_>>()
        .join(",")
}

/// The static and browser observations remain distinct even for the same family.
/// No numeric zero is substituted for a missing or failed observation.
pub fn coverage(static_results: &Value, rendered: impl Fn(&str) -> Option<u32>) -> Value {
    let groups: Vec<_> = GROUPS.iter().map(|(id,label,checks,category)| {
        let states: Vec<_> = checks.iter().map(|name| {
            let state = static_results[*name]["status"].as_str().unwrap_or("not_measured");
            json!({"check":name,"state":state})
        }).collect();
        let score = category.and_then(&rendered);
        json!({"id":id,"label":label,"checks":states,"category":category,
            "rendered_bps":score,"rendered_state":if score.is_some() {"measured"} else {"not_measured"}})
    }).collect();
    json!({"schema":"webfold.audit.coverage.v1","categories":categories(),"groups":groups})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_inventory_covers_every_category_once() {
        let mut seen = std::collections::BTreeSet::new();
        for group in GROUPS {
            assert!(seen.insert(group.3.unwrap()));
        }
        assert_eq!(
            seen,
            [
                "accessibility",
                "agentic-browsing",
                "best-practices",
                "performance",
                "seo"
            ]
            .into()
        );
    }
    #[test]
    fn static_seo_is_not_a_rendered_score_and_zero_is_measured() {
        let report = coverage(&json!({"seo":{"status":"partial"}}), |k| {
            (k == "performance").then_some(0)
        });
        let find = |id: &str| {
            report["groups"]
                .as_array()
                .unwrap()
                .iter()
                .find(|v| v["id"] == id)
                .unwrap()
        };
        assert_eq!(find("seo")["checks"][0]["state"], "partial");
        assert!(find("seo")["rendered_bps"].is_null());
        assert_eq!(find("performance")["rendered_bps"], 0);
        assert_eq!(find("infrastructure")["checks"][0]["state"], "not_measured");
    }
}
