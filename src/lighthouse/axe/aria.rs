//! Accessibility rules, group `aria`. See `axe/mod.rs`.
//!
//! The role, state and property facts are in `aria/roles.rs`; the shared helpers are in
//! `aria/support.rs`. `attrs.rs` holds the attribute rules, `relations.rs` the role-structure
//! rules and `focus.rs` the hidden-content and id rules.

use super::RuleDef;

pub(crate) mod focus;
pub(crate) mod html_roles;
pub(crate) mod roles;
pub(crate) mod support;

mod attrs;
mod relations;

#[cfg(test)]
mod tests;

/// The rules of this group.
pub const RULES: &[RuleDef] = &[
    RuleDef {
        id: "aria-allowed-attr",
        impact: "critical",
        tags: &[
            "cat.aria",
            "wcag2a",
            "wcag412",
            "EN-301-549",
            "EN-9.4.1.2",
            "RGAAv4",
            "RGAA-7.1.1",
        ],
        check: attrs::allowed_attr,
    },
    RuleDef {
        id: "aria-allowed-role",
        impact: "minor",
        tags: &["cat.aria", "best-practice"],
        check: relations::allowed_role,
    },
    RuleDef {
        id: "aria-conditional-attr",
        impact: "serious",
        tags: &[
            "cat.aria",
            "wcag2a",
            "wcag412",
            "EN-301-549",
            "EN-9.4.1.2",
            "RGAAv4",
            "RGAA-7.1.1",
        ],
        check: attrs::conditional_attr,
    },
    RuleDef {
        id: "aria-deprecated-role",
        impact: "minor",
        tags: &[
            "cat.aria",
            "wcag2a",
            "wcag412",
            "EN-301-549",
            "EN-9.4.1.2",
            "RGAAv4",
            "RGAA-7.1.1",
        ],
        check: relations::deprecated_role,
    },
    RuleDef {
        id: "aria-hidden-body",
        impact: "critical",
        tags: &[
            "cat.aria",
            "wcag2a",
            "wcag131",
            "wcag412",
            "EN-301-549",
            "EN-9.1.3.1",
            "EN-9.4.1.2",
            "RGAAv4",
            "RGAA-10.8.1",
        ],
        check: focus::hidden_body,
    },
    RuleDef {
        id: "aria-hidden-focus",
        impact: "serious",
        tags: &[
            "cat.name-role-value",
            "wcag2a",
            "wcag412",
            "TTv5",
            "TT6.a",
            "EN-301-549",
            "EN-9.4.1.2",
            "RGAAv4",
            "RGAA-10.8.1",
        ],
        check: focus::hidden_focus,
    },
    RuleDef {
        id: "aria-prohibited-attr",
        impact: "serious",
        tags: &[
            "cat.aria",
            "wcag2a",
            "wcag412",
            "EN-301-549",
            "EN-9.4.1.2",
            "RGAAv4",
            "RGAA-7.1.1",
        ],
        check: attrs::prohibited_attr,
    },
    RuleDef {
        id: "aria-required-attr",
        impact: "critical",
        tags: &[
            "cat.aria",
            "wcag2a",
            "wcag412",
            "EN-301-549",
            "EN-9.4.1.2",
            "RGAAv4",
            "RGAA-7.1.1",
        ],
        check: attrs::required_attr,
    },
    RuleDef {
        id: "aria-required-children",
        impact: "critical",
        tags: &[
            "cat.aria",
            "wcag2a",
            "wcag131",
            "EN-301-549",
            "EN-9.1.3.1",
            "RGAAv4",
            "RGAA-9.3.1",
        ],
        check: relations::required_children,
    },
    RuleDef {
        id: "aria-required-parent",
        impact: "critical",
        tags: &[
            "cat.aria",
            "wcag2a",
            "wcag131",
            "EN-301-549",
            "EN-9.1.3.1",
            "RGAAv4",
            "RGAA-9.3.1",
        ],
        check: relations::required_parent,
    },
    RuleDef {
        id: "aria-roles",
        impact: "critical",
        tags: &[
            "cat.aria",
            "wcag2a",
            "wcag412",
            "EN-301-549",
            "EN-9.4.1.2",
            "RGAAv4",
            "RGAA-7.1.1",
        ],
        check: relations::roles_valid,
    },
    RuleDef {
        id: "aria-text",
        impact: "serious",
        tags: &["cat.aria", "best-practice"],
        check: relations::text_role,
    },
    RuleDef {
        id: "aria-valid-attr",
        impact: "critical",
        tags: &[
            "cat.aria",
            "wcag2a",
            "wcag412",
            "EN-301-549",
            "EN-9.4.1.2",
            "RGAAv4",
            "RGAA-7.1.1",
        ],
        check: attrs::valid_attr,
    },
    RuleDef {
        id: "aria-valid-attr-value",
        impact: "critical",
        tags: &[
            "cat.aria",
            "wcag2a",
            "wcag412",
            "EN-301-549",
            "EN-9.4.1.2",
            "RGAAv4",
            "RGAA-7.1.1",
        ],
        check: attrs::valid_attr_value,
    },
    RuleDef {
        id: "duplicate-id-aria",
        impact: "critical",
        tags: &[
            "cat.parsing",
            "wcag2a",
            "wcag412",
            "EN-301-549",
            "EN-9.4.1.2",
            "RGAAv4",
            "RGAA-8.2.1",
        ],
        check: focus::duplicate_id_aria,
    },
    RuleDef {
        id: "presentation-role-conflict",
        impact: "minor",
        tags: &["cat.aria", "best-practice", "ACT"],
        check: focus::presentation_conflict,
    },
];
