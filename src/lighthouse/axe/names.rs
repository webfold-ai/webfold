//! Accessibility rules, group `names`: accessible names and labels of controls, images, frames,
//! objects, links, the document title and the ARIA roles that must be named. See `axe/mod.rs`.
//!
//! Names come from `crate::a11y::NameComputer` (accname 1.2 with webfold's stylesheet-aware
//! hiding). The rules in `names/controls.rs`, `names/media.rs` and `names/aria_roles.rs` only
//! decide which elements are selected and what a failing name looks like.

use super::RuleDef;

mod aria_roles;
mod controls;
mod media;

#[cfg(test)]
mod tests;

/// The rules of this group.
pub const RULES: &[RuleDef] = &[
    RuleDef {
        id: "aria-command-name",
        impact: "serious",
        tags: &["cat.aria", "wcag2a", "wcag412", "TTv5", "TT6.a", "EN-301-549", "EN-9.4.1.2", "ACT", "RGAAv4", "RGAA-11.9.1"],
        check: aria_roles::command_name,
    },
    RuleDef {
        id: "aria-dialog-name",
        impact: "serious",
        tags: &["cat.aria", "best-practice"],
        check: aria_roles::dialog_name,
    },
    RuleDef {
        id: "aria-input-field-name",
        impact: "serious",
        tags: &["cat.aria", "wcag2a", "wcag412", "TTv5", "TT5.c", "EN-301-549", "EN-9.4.1.2", "ACT", "RGAAv4", "RGAA-11.1.1"],
        check: controls::aria_input_field_name,
    },
    RuleDef {
        id: "aria-meter-name",
        impact: "serious",
        tags: &["cat.aria", "wcag2a", "wcag111", "EN-301-549", "EN-9.1.1.1", "RGAAv4", "RGAA-11.1.1"],
        check: aria_roles::meter_name,
    },
    RuleDef {
        id: "aria-progressbar-name",
        impact: "serious",
        tags: &["cat.aria", "wcag2a", "wcag111", "EN-301-549", "EN-9.1.1.1", "RGAAv4", "RGAA-11.1.1"],
        check: aria_roles::progressbar_name,
    },
    RuleDef {
        id: "aria-toggle-field-name",
        impact: "serious",
        tags: &["cat.aria", "wcag2a", "wcag412", "TTv5", "TT5.c", "EN-301-549", "EN-9.4.1.2", "ACT", "RGAAv4", "RGAA-7.1.1"],
        check: controls::aria_toggle_field_name,
    },
    RuleDef {
        id: "aria-tooltip-name",
        impact: "serious",
        tags: &["cat.aria", "wcag2a", "wcag412", "EN-301-549", "EN-9.4.1.2"],
        check: aria_roles::tooltip_name,
    },
    RuleDef {
        id: "aria-treeitem-name",
        impact: "serious",
        tags: &["cat.aria", "best-practice"],
        check: aria_roles::treeitem_name,
    },
    RuleDef {
        id: "button-name",
        impact: "critical",
        tags: &["cat.name-role-value", "wcag2a", "wcag412", "section508", "section508.22.a", "TTv5", "TT6.a", "EN-301-549", "EN-9.4.1.2", "ACT", "RGAAv4", "RGAA-11.9.1"],
        check: controls::button_name,
    },
    RuleDef {
        id: "document-title",
        impact: "serious",
        tags: &["cat.text-alternatives", "wcag2a", "wcag242", "TTv5", "TT12.a", "EN-301-549", "EN-9.2.4.2", "ACT", "RGAAv4", "RGAA-8.5.1"],
        check: media::document_title,
    },
    RuleDef {
        id: "form-field-multiple-labels",
        impact: "moderate",
        tags: &["cat.forms", "wcag2a", "wcag332", "TTv5", "TT5.c", "EN-301-549", "EN-9.3.3.2", "RGAAv4", "RGAA-11.2.1"],
        check: controls::form_field_multiple_labels,
    },
    RuleDef {
        id: "frame-title",
        impact: "serious",
        tags: &["cat.text-alternatives", "wcag2a", "wcag412", "section508", "section508.22.i", "TTv5", "TT12.d", "EN-301-549", "EN-9.4.1.2", "RGAAv4", "RGAA-2.1.1"],
        check: media::frame_title,
    },
    RuleDef {
        id: "image-alt",
        impact: "critical",
        tags: &["cat.text-alternatives", "wcag2a", "wcag111", "section508", "section508.22.a", "TTv5", "TT7.a", "TT7.b", "EN-301-549", "EN-9.1.1.1", "ACT", "RGAAv4", "RGAA-1.1.1"],
        check: media::image_alt,
    },
    RuleDef {
        id: "image-redundant-alt",
        impact: "minor",
        tags: &["cat.text-alternatives", "best-practice"],
        check: media::image_redundant_alt,
    },
    RuleDef {
        id: "input-button-name",
        impact: "critical",
        tags: &["cat.name-role-value", "wcag2a", "wcag412", "section508", "section508.22.a", "TTv5", "TT5.c", "EN-301-549", "EN-9.4.1.2", "ACT", "RGAAv4", "RGAA-11.9.1"],
        check: controls::input_button_name,
    },
    RuleDef {
        id: "input-image-alt",
        impact: "critical",
        tags: &["cat.text-alternatives", "wcag2a", "wcag111", "wcag412", "section508", "section508.22.a", "TTv5", "TT7.a", "EN-301-549", "EN-9.1.1.1", "EN-9.4.1.2", "ACT", "RGAAv4", "RGAA-1.1.3"],
        check: controls::input_image_alt,
    },
    RuleDef {
        id: "label",
        impact: "critical",
        tags: &["cat.forms", "wcag2a", "wcag412", "section508", "section508.22.n", "TTv5", "TT5.c", "EN-301-549", "EN-9.4.1.2", "ACT", "RGAAv4", "RGAA-11.1.1"],
        check: controls::label,
    },
    RuleDef {
        id: "label-content-name-mismatch",
        impact: "serious",
        tags: &["cat.semantics", "wcag21a", "wcag253", "EN-301-549", "EN-9.2.5.3", "RGAAv4", "RGAA-6.1.5", "experimental"],
        check: aria_roles::label_content_name_mismatch,
    },
    RuleDef {
        id: "link-name",
        impact: "serious",
        tags: &["cat.name-role-value", "wcag2a", "wcag244", "wcag412", "section508", "section508.22.a", "TTv5", "TT6.a", "EN-301-549", "EN-9.2.4.4", "EN-9.4.1.2", "ACT", "RGAAv4", "RGAA-6.2.1"],
        check: aria_roles::link_name,
    },
    RuleDef {
        id: "object-alt",
        impact: "serious",
        tags: &["cat.text-alternatives", "wcag2a", "wcag111", "section508", "section508.22.a", "EN-301-549", "EN-9.1.1.1", "RGAAv4", "RGAA-1.1.6"],
        check: media::object_alt,
    },
    RuleDef {
        id: "select-name",
        impact: "critical",
        tags: &["cat.forms", "wcag2a", "wcag412", "section508", "section508.22.n", "TTv5", "TT5.c", "EN-301-549", "EN-9.4.1.2", "ACT", "RGAAv4", "RGAA-11.1.1"],
        check: controls::select_name,
    },
    RuleDef {
        id: "svg-img-alt",
        impact: "serious",
        tags: &["cat.text-alternatives", "wcag2a", "wcag111", "section508", "section508.22.a", "TTv5", "TT7.a", "EN-301-549", "EN-9.1.1.1", "ACT", "RGAAv4", "RGAA-1.1.5"],
        check: media::svg_img_alt,
    },
    RuleDef {
        id: "identical-links-same-purpose",
        impact: "minor",
        tags: &["cat.semantics", "wcag2aaa", "wcag249"],
        check: aria_roles::identical_links_same_purpose,
    },
];
