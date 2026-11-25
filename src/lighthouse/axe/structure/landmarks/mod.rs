//! The landmark family: the eight `landmark-*` rules, and the one walk they share.
//!
//! A landmark is a region of the page a screen reader can jump to: `banner`, `main`,
//! `complementary`, `contentinfo`, `navigation`, `region`, `search` or `form`. axe's rules all
//! ask the same question about the same set — the landmarks of the page — so they share one
//! walk here instead of each re-deriving it.
//!
//! **"In the accessibility tree"**: axe selects the landmarks from the accessibility tree it
//! builds. webfold has one too (`crate::a11y::ax_tree`), with Chromium's shape: every element
//! gets a node, and a node that is not exposed carries `ignored` with the reason
//! (`notRendered`, `notVisible`, `ariaHiddenElement`, `ariaHiddenSubtree`,
//! `presentationalRole`, `uninteresting`). A landmark is in the tree when its node is not
//! ignored — that is the fact the landmark rules read, and it is always computable, so none of
//! them has an undecided case.

mod region;

pub(super) use region::REGION;

use crate::a11y::{ax_tree, effective_role, NameComputer};
use crate::css::StyleResolver;
use crate::dom::Document;
use crate::lighthouse::axe::structure::util::{
    all_elements, explicit_role_strict, node, node_related, parent_of, tag_of, verdict,
};
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};
use std::collections::HashMap;

pub(super) const LANDMARK_BANNER_IS_TOP_LEVEL: RuleDef = RuleDef {
    id: "landmark-banner-is-top-level",
    impact: "moderate",
    tags: &["cat.semantics", "best-practice"],
    check: check_banner_is_top_level,
};

pub(super) const LANDMARK_COMPLEMENTARY_IS_TOP_LEVEL: RuleDef = RuleDef {
    id: "landmark-complementary-is-top-level",
    impact: "moderate",
    tags: &["cat.semantics", "best-practice", "deprecated"],
    check: check_complementary_is_top_level,
};

pub(super) const LANDMARK_CONTENTINFO_IS_TOP_LEVEL: RuleDef = RuleDef {
    id: "landmark-contentinfo-is-top-level",
    impact: "moderate",
    tags: &["cat.semantics", "best-practice"],
    check: check_contentinfo_is_top_level,
};

pub(super) const LANDMARK_MAIN_IS_TOP_LEVEL: RuleDef = RuleDef {
    id: "landmark-main-is-top-level",
    impact: "moderate",
    tags: &["cat.semantics", "best-practice"],
    check: check_main_is_top_level,
};

pub(super) const LANDMARK_NO_DUPLICATE_BANNER: RuleDef = RuleDef {
    id: "landmark-no-duplicate-banner",
    impact: "moderate",
    tags: &["cat.semantics", "best-practice"],
    check: check_no_duplicate_banner,
};

pub(super) const LANDMARK_NO_DUPLICATE_CONTENTINFO: RuleDef = RuleDef {
    id: "landmark-no-duplicate-contentinfo",
    impact: "moderate",
    tags: &["cat.semantics", "best-practice"],
    check: check_no_duplicate_contentinfo,
};

pub(super) const LANDMARK_NO_DUPLICATE_MAIN: RuleDef = RuleDef {
    id: "landmark-no-duplicate-main",
    impact: "moderate",
    tags: &["cat.semantics", "best-practice"],
    check: check_no_duplicate_main,
};

pub(super) const LANDMARK_UNIQUE: RuleDef = RuleDef {
    id: "landmark-unique",
    impact: "moderate",
    tags: &["cat.semantics", "best-practice"],
    check: check_landmark_unique,
};

/// The landmark roles, in the order axe's standards table lists them.
const LANDMARK_ROLES: &[&str] = &[
    "banner",
    "complementary",
    "contentinfo",
    "form",
    "main",
    "navigation",
    "region",
    "search",
];

/// Is this a landmark role?
pub(super) fn is_landmark_role(role: &str) -> bool {
    LANDMARK_ROLES.contains(&role)
}

/// The elements that are in the accessibility tree: webfold's own tree, minus the nodes it
/// marks as not exposed.
fn in_accessibility_tree(cx: &AxeCx<'_>) -> Vec<usize> {
    let tree = ax_tree(cx.doc, cx.sheet);
    let mut ignored: HashMap<usize, bool> = HashMap::new();
    for node in &tree {
        if let Some(el) = node.el_idx {
            ignored.insert(el, node.ignored);
        }
    }
    all_elements(cx.doc)
        .into_iter()
        .filter(|&el| !ignored.get(&el).copied().unwrap_or(false))
        .collect()
}

/// The landmarks of the page: the elements whose effective role is a landmark role and that are
/// in the accessibility tree.
fn landmarks(cx: &AxeCx<'_>) -> Vec<usize> {
    let doc = cx.doc;
    in_accessibility_tree(cx)
        .into_iter()
        .filter(|&el| is_landmark_role(&effective_role(doc, el)))
        .collect()
}

/// The landmarks of one role, in document order.
fn landmarks_of_role(cx: &AxeCx<'_>, role: &str) -> Vec<usize> {
    let doc = cx.doc;
    landmarks(cx)
        .into_iter()
        .filter(|&el| effective_role(doc, el) == role)
        .collect()
}

/// The role of an ancestor, the way axe's `landmark-is-top-level` reads it: the explicit role
/// when the `role` attribute names one role, otherwise the implicit role — except for a `form`,
/// whose implicit role axe leaves out.
fn ancestor_role(doc: &Document, el: usize) -> Option<String> {
    if let Some(role) = explicit_role_strict(doc, el) {
        return Some(role);
    }
    if tag_of(doc, el) == "form" {
        return None;
    }
    Some(effective_role(doc, el))
}

/// Is the landmark at the top level — that is, is no ancestor of it a landmark? A `main` may
/// hold a `complementary` (an `aside` inside the main content), which axe allows.
fn is_top_level(doc: &Document, node: usize) -> bool {
    let node_role = effective_role(doc, node);
    let mut parent = parent_of(doc, node);
    while let Some(p) = parent {
        if let Some(role) = ancestor_role(doc, p) {
            if is_landmark_role(&role) && !(role == "main" && node_role == "complementary") {
                return false;
            }
        }
        parent = parent_of(doc, p);
    }
    true
}

/// The shared check of the four `landmark-*-is-top-level` rules.
fn check_top_level(cx: &AxeCx<'_>, role: &str) -> Outcome {
    let doc = cx.doc;
    let candidates = landmarks_of_role(cx, role);
    if candidates.is_empty() {
        return Outcome::NotApplicable;
    }
    let bad = candidates
        .iter()
        .filter(|&&el| !is_top_level(doc, el))
        .map(|&el| {
            node(
                doc,
                el,
                &format!("The {role} landmark is contained in another landmark."),
            )
        })
        .collect();
    verdict(bad)
}

/// The shared check of the three `landmark-no-duplicate-*` rules: at most one landmark of the
/// role, and the others as the related nodes of the first.
fn check_no_duplicate(cx: &AxeCx<'_>, role: &str) -> Outcome {
    let doc = cx.doc;
    let candidates = landmarks_of_role(cx, role);
    if candidates.is_empty() {
        return Outcome::NotApplicable;
    }
    if candidates.len() == 1 {
        return Outcome::Pass;
    }
    verdict(vec![node_related(
        doc,
        candidates[0],
        &format!("The document has more than one {role} landmark."),
        &candidates[1..],
    )])
}

fn check_banner_is_top_level(cx: &AxeCx<'_>) -> Outcome {
    check_top_level(cx, "banner")
}

fn check_complementary_is_top_level(cx: &AxeCx<'_>) -> Outcome {
    check_top_level(cx, "complementary")
}

fn check_contentinfo_is_top_level(cx: &AxeCx<'_>) -> Outcome {
    check_top_level(cx, "contentinfo")
}

fn check_main_is_top_level(cx: &AxeCx<'_>) -> Outcome {
    check_top_level(cx, "main")
}

fn check_no_duplicate_banner(cx: &AxeCx<'_>) -> Outcome {
    check_no_duplicate(cx, "banner")
}

fn check_no_duplicate_contentinfo(cx: &AxeCx<'_>) -> Outcome {
    check_no_duplicate(cx, "contentinfo")
}

fn check_no_duplicate_main(cx: &AxeCx<'_>) -> Outcome {
    check_no_duplicate(cx, "main")
}

/// `landmark-unique`: two landmarks of the same role must be told apart by their accessible
/// name. The name is the one a screen reader announces (`aria-label`, `aria-labelledby`, the
/// `title` attribute); the text inside a landmark is not its name, so two `main` elements
/// without a name are not distinguishable.
fn check_landmark_unique(cx: &AxeCx<'_>) -> Outcome {
    let doc = cx.doc;
    let candidates = landmarks(cx);
    if candidates.is_empty() {
        return Outcome::NotApplicable;
    }
    let styles = StyleResolver::new(doc, cx.sheet);
    let names = NameComputer::with_styles(doc, &styles);
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    for el in candidates {
        let key = format!(
            "{}\u{1}{}",
            effective_role(doc, el),
            names.name(el).trim().to_lowercase()
        );
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, els)) => els.push(el),
            None => groups.push((key, vec![el])),
        }
    }
    let bad = groups
        .iter()
        .filter(|(_, els)| els.len() > 1)
        .map(|(_, els)| {
            node_related(
                doc,
                els[0],
                "This landmark has the same role and the same name as another landmark; give it a name of its own.",
                &els[1..],
            )
        })
        .collect();
    verdict(bad)
}
