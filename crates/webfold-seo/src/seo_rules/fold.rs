//! Folding of findings that report one problem under several codes.
//!
//! The families run one rule per incumbent check, so one defect can produce several findings. The
//! fold runs once after every family (see `crate::seo_audit::audit`), per URL, in two passes:
//!
//! 1. Umbrella codes ([`UMBRELLA_CODES`] that no alias group names) are folded into another finding
//!    on the same URL only when their message is identical to that finding's message. A broad rule
//!    such as the axe wrapper's "names" check is the same problem only when it names the same
//!    element; the identical message is the evidence for that.
//! 2. Alias groups (`ALIAS_GROUPS` of every family): on each URL, the primary code is kept when it is
//!    present, otherwise the first alias in table order. The other codes of the group fold into the
//!    kept finding.
//!
//! A folded finding keeps its own message. Its severity is the highest of the members, and it is
//! penalised when any member was. Its `also` lists the folded codes, so no code is lost.

use std::collections::BTreeSet;

use crate::seo::SignalSeverity;
use crate::seo_audit::Finding;

/// Codes whose rules are broad: they can report a problem that another rule also reports. Folded
/// only into a finding with an identical message (pass 1).
pub const UMBRELLA_CODES: &[&str] = &[
    "A11Y_AXE_ARIA",
    "A11Y_AXE_FRAMES",
    "A11Y_AXE_KEYBOARD",
    "A11Y_AXE_LANDMARKS",
    "A11Y_AXE_LANGUAGE",
    "A11Y_AXE_LISTS",
    "A11Y_AXE_NAMES",
    "A11Y_AXE_OTHER",
    "A11Y_ARIA_LABELS",
    "A11Y_ARIA_LABELS_BUTTONS",
    "A11Y_LANDMARK_REGIONS",
    "A11Y_SQ_LANDMARK_REGIONS",
];

fn rank(severity: SignalSeverity) -> u8 {
    match severity {
        SignalSeverity::Pass => 0,
        SignalSeverity::Warn => 1,
        SignalSeverity::Fail => 2,
    }
}

/// Folds `from` into `into`: the codes go into `into.also`, the severity is the higher of the two,
/// and `penalized` is the OR of both.
fn absorb(into: &mut Finding, from: Finding) {
    if rank(from.severity) > rank(into.severity) {
        into.severity = from.severity;
    }
    into.penalized |= from.penalized;
    let codes = std::iter::once(from.code).chain(from.also);
    for code in codes {
        if code != into.code && !into.also.contains(&code) {
            into.also.push(code);
        }
    }
}

/// Folds the findings with the crate's own tables.
pub fn fold_aliases(findings: Vec<Finding>) -> Vec<Finding> {
    fold_with(findings, &super::alias_groups(), UMBRELLA_CODES)
}

/// Folds `findings` with the given alias groups and umbrella codes. See the module documentation.
pub fn fold_with(
    findings: Vec<Finding>,
    groups: &[(&str, &[&str])],
    umbrella: &[&str],
) -> Vec<Finding> {
    let mut items: Vec<Option<Finding>> = findings.into_iter().map(Some).collect();
    let grouped: Vec<&str> = groups
        .iter()
        .flat_map(|(primary, aliases)| std::iter::once(*primary).chain(aliases.iter().copied()))
        .collect();

    // Pass 1: umbrella findings with the same message as another finding on their URL.
    for i in 0..items.len() {
        let Some(u) = items[i].as_ref() else { continue };
        if !umbrella.contains(&u.code) || grouped.contains(&u.code) {
            continue;
        }
        // Prefer a non-umbrella finding, then the earliest one.
        let target = items
            .iter()
            .enumerate()
            .filter_map(|(j, w)| {
                let w = w.as_ref()?;
                (j != i && w.url == u.url && w.code != u.code && w.message == u.message)
                    .then_some((umbrella.contains(&w.code), j))
            })
            .min();
        if let Some((_, j)) = target {
            if let Some(from) = items[i].take() {
                if let Some(into) = items[j].as_mut() {
                    absorb(into, from);
                }
            }
        }
    }

    // Pass 2: alias groups, per URL.
    let urls: BTreeSet<Option<String>> = items.iter().flatten().map(|f| f.url.clone()).collect();
    for (primary, aliases) in groups {
        let rank_of = |code: &str| {
            if code == *primary {
                Some(0)
            } else {
                aliases.iter().position(|a| *a == code).map(|k| k + 1)
            }
        };
        for url in &urls {
            // (rank in the group, index), for the findings of this group on this URL.
            let mut members: Vec<(usize, usize)> = items
                .iter()
                .enumerate()
                .filter_map(|(j, slot)| {
                    let f = slot.as_ref()?;
                    (f.url == *url).then_some(())?;
                    Some((rank_of(f.code)?, j))
                })
                .collect();
            members.sort_unstable();
            let Some(&(_, keeper)) = members.first() else {
                continue;
            };
            for &(_, j) in &members[1..] {
                let keeper_code = items[keeper].as_ref().map(|f| f.code);
                let same_code = items[j].as_ref().map(|f| f.code) == keeper_code;
                if same_code {
                    continue;
                }
                if let Some(from) = items[j].take() {
                    if let Some(into) = items[keeper].as_mut() {
                        absorb(into, from);
                    }
                }
            }
        }
    }
    items.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(
        code: &'static str,
        url: Option<&str>,
        sev: SignalSeverity,
        penalized: bool,
        msg: &str,
    ) -> Finding {
        Finding {
            category: "accessibility",
            code,
            severity: sev,
            message: msg.to_string(),
            url: url.map(str::to_string),
            penalized,
            also: Vec::new(),
        }
    }

    const GROUPS: &[(&str, &[&str])] = &[("P", &["A", "B"]), ("Q", &["C"])];
    const UMB: &[&str] = &["U"];
    const URL1: Option<&str> = Some("https://x.test/1");
    const URL2: Option<&str> = Some("https://x.test/2");

    fn shape(out: &[Finding]) -> Vec<(&'static str, Vec<&'static str>)> {
        out.iter().map(|f| (f.code, f.also.clone())).collect()
    }

    #[test]
    fn primary_absorbs_aliases_on_the_same_url() {
        let out = fold_with(
            vec![
                f("A", URL1, SignalSeverity::Warn, true, "a"),
                f("P", URL1, SignalSeverity::Pass, false, "p"),
                f("B", URL1, SignalSeverity::Fail, true, "b"),
            ],
            GROUPS,
            UMB,
        );
        assert_eq!(shape(&out), vec![("P", vec!["A", "B"])]);
        assert_eq!(
            out[0].severity,
            SignalSeverity::Fail,
            "the most severe member sets the severity"
        );
        assert!(out[0].penalized);
    }

    #[test]
    fn first_alias_in_table_order_is_kept_when_the_primary_is_absent() {
        let out = fold_with(
            vec![
                f("B", URL1, SignalSeverity::Warn, true, "b"),
                f("A", URL1, SignalSeverity::Warn, false, "a"),
            ],
            GROUPS,
            UMB,
        );
        assert_eq!(
            shape(&out),
            vec![("A", vec!["B"])],
            "table order, not input order"
        );
        assert!(
            out[0].penalized,
            "a penalised member penalises the kept finding"
        );
    }

    #[test]
    fn penalty_of_an_alias_is_not_lost_when_the_primary_is_an_observation() {
        let out = fold_with(
            vec![
                f("P", URL1, SignalSeverity::Pass, false, "p"),
                f("A", URL1, SignalSeverity::Warn, true, "a"),
            ],
            GROUPS,
            UMB,
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].code, "P", "the primary of its group is kept");
        assert_eq!(out[0].also, vec!["A"]);
        assert_eq!(out[0].severity, SignalSeverity::Warn);
        assert!(out[0].penalized);
    }

    #[test]
    fn different_urls_are_not_folded_and_site_level_findings_fold_apart() {
        let out = fold_with(
            vec![
                f("P", URL1, SignalSeverity::Warn, true, "p"),
                f("A", URL2, SignalSeverity::Warn, true, "a"),
                f("P", None, SignalSeverity::Warn, true, "p-site"),
                f("A", None, SignalSeverity::Warn, true, "a-site"),
            ],
            GROUPS,
            UMB,
        );
        // URL1 and URL2 each keep their own finding; the two site-level findings fold together.
        assert_eq!(out.len(), 3);
        let site: Vec<&Finding> = out.iter().filter(|f| f.url.is_none()).collect();
        assert_eq!(site.len(), 1);
        assert_eq!(site[0].code, "P");
        assert_eq!(site[0].also, vec!["A"]);
        assert!(out
            .iter()
            .filter(|f| f.url.is_some())
            .all(|f| f.also.is_empty()));
    }

    #[test]
    fn umbrella_folds_only_into_an_identical_message() {
        let out = fold_with(
            vec![
                f("U", URL1, SignalSeverity::Warn, true, "same"),
                f("Z", URL1, SignalSeverity::Warn, true, "same"),
                f("U", URL2, SignalSeverity::Warn, true, "other"),
                f("Z", URL2, SignalSeverity::Warn, true, "different"),
            ],
            GROUPS,
            UMB,
        );
        assert_eq!(out.len(), 3);
        let kept = out
            .iter()
            .find(|f| f.code == "Z" && f.url.as_deref() == URL1)
            .expect("kept");
        assert_eq!(kept.also, vec!["U"]);
    }

    #[test]
    fn same_code_instances_are_not_folded_into_each_other() {
        let out = fold_with(
            vec![
                f("P", URL1, SignalSeverity::Warn, true, "one"),
                f("P", URL1, SignalSeverity::Warn, true, "two"),
            ],
            GROUPS,
            UMB,
        );
        assert_eq!(out.len(), 2);
        assert!(out.iter().all(|f| f.also.is_empty()));
    }
}
