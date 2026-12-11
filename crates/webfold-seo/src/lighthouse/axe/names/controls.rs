//! Names of form controls and buttons: `button`, `input` (buttons, image buttons, fields), `label`
//! targets, `select`, and the ARIA field roles.

use super::helpers::{
    elements_with_generated_text, referenced_elements, visibility_undecidable, visible_on_screen,
};
use crate::a11y::{NameComputer, NameSource};
use crate::css::StyleResolver;
use crate::dom::Document;
use crate::lighthouse::axe::aria::roles;
use crate::lighthouse::axe::aria::support::{
    attr_nonblank, elements, explicit_name, is_presentational, node, role_attr, screen_hidden, tag,
    Names, Tally,
};
use crate::lighthouse::axe::{AxeCx, Outcome};
use std::collections::HashSet;

/// The `input` types that are buttons (their name comes from `value` or a label).
const BUTTON_TYPES: &[&str] = &["button", "submit", "reset"];

/// The `input` types that take no label: hidden, buttons and images.
const UNLABELLED_TYPES: &[&str] = &["hidden", "button", "image", "submit", "reset"];

fn input_type(e: &crate::dom::Element) -> String {
    e.attr("type").unwrap_or("text").trim().to_ascii_lowercase()
}

/// A field that needs a label: a text-like `input` (not hidden or a button) or a `textarea`, or a
/// `select`.
fn labelled_field(doc: &crate::dom::Document, el: usize) -> bool {
    let Some(e) = doc.elements.get(el) else {
        return false;
    };
    match tag(doc, el).as_str() {
        "input" => !UNLABELLED_TYPES.contains(&input_type(e).as_str()),
        "textarea" | "select" => true,
        _ => false,
    }
}

/// `button-name`: a `button` must have an accessible name.
pub(crate) fn button_name(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        if tag(cx.doc, el) != "button"
            || screen_hidden(&nc, cx.doc, el)
            || is_presentational(cx.doc, el)
        {
            continue;
        }
        t.select();
        if nc.name(el).is_empty() {
            t.fail(node(cx.doc, el, "The button has no accessible name; give it text, an aria-label or an aria-labelledby."));
        }
    }
    t.finish()
}

/// `input-button-name`: a `button`, `submit` or `reset` input needs a name. A `value` attribute
/// that is present but empty does not count.
pub(crate) fn input_button_name(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        if tag(cx.doc, el) != "input" || !BUTTON_TYPES.contains(&input_type(e).as_str()) {
            continue;
        }
        if screen_hidden(&nc, cx.doc, el) || is_presentational(cx.doc, el) {
            continue;
        }
        t.select();
        let empty_value = e.attr("value").is_some_and(|v| v.trim().is_empty());
        if empty_value && !explicit_name(&nc, cx.doc, el) {
            t.fail(node(cx.doc, el, "The button's value attribute is empty, so the button has no name; add a value or an aria-label."));
        } else if nc.name(el).is_empty() {
            t.fail(node(
                cx.doc,
                el,
                "The button has no accessible name; add a value, an aria-label or a label.",
            ));
        }
    }
    t.finish()
}

/// `input-image-alt`: an `input type="image"` needs a non-empty `alt`, or another name source.
/// Its `value` does not count.
pub(crate) fn input_image_alt(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        if tag(cx.doc, el) != "input" || input_type(e) != "image" {
            continue;
        }
        if screen_hidden(&nc, cx.doc, el) || is_presentational(cx.doc, el) {
            continue;
        }
        t.select();
        if attr_nonblank(e, "alt").is_some()
            || explicit_name(&nc, cx.doc, el)
            || nc.labels_text(el).is_some()
        {
            continue;
        }
        t.fail(node(
            cx.doc,
            el,
            "The image button has no alt text; set alt to describe what the button does.",
        ));
    }
    t.finish()
}

/// `label`: a text field needs a label, an accessible name from `aria-label`, `aria-labelledby`,
/// a `title` or a `placeholder`.
pub(crate) fn label(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        if !labelled_field(cx.doc, el)
            || screen_hidden(&nc, cx.doc, el)
            || is_presentational(cx.doc, el)
        {
            continue;
        }
        if tag(cx.doc, el) == "select" {
            continue;
        }
        t.select();
        if nc.name(el).is_empty() {
            t.fail(node(cx.doc, el, "The form field has no label; add a <label> for it, or an aria-label, aria-labelledby or title."));
        }
    }
    t.finish()
}

/// `select-name`: a `select` needs an accessible name.
pub(crate) fn select_name(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        if tag(cx.doc, el) != "select"
            || screen_hidden(&nc, cx.doc, el)
            || is_presentational(cx.doc, el)
        {
            continue;
        }
        t.select();
        if nc.name(el).is_empty() {
            t.fail(node(cx.doc, el, "The select has no accessible name; add a <label>, an aria-label or an aria-labelledby."));
        }
    }
    t.finish()
}

/// `form-field-multiple-labels`: a field should have one label.
///
/// axe's `multiple-label` check can only return `false` or `undefined`: with more than one label a
/// user can see, it asks for a review, because assistive technologies disagree about which label
/// they read (iOS/Safari reads the last, a screen reader on another platform the first, and an
/// `aria-labelledby` can override both). The port reports the same review, with the same reason,
/// instead of calling the field a violation.
pub(crate) fn form_field_multiple_labels(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        if !labelled_field(cx.doc, el) || screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        let labels = nc.labels_of(el);
        let visible = labels.iter().filter(|l| !nc.is_hidden(**l)).count();
        if visible > 1 {
            t.review(node(
                cx.doc,
                el,
                format!(
                    "The field has {visible} labels, and assistive technologies do not agree on which one they read; axe asks for a review rather than reporting a violation."
                ),
            ));
        }
    }
    t.finish()
}

/// Shared check for the ARIA field roles: a name must exist; a native label whose text is not part
/// of the name is a review, since the name may be meant to differ.
fn aria_field_names(cx: &AxeCx<'_>, roles_wanted: &[&str], what: &str) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        let Some(role) = role_attr(e).and_then(roles::resolve_role_attr) else {
            continue;
        };
        if !roles_wanted.contains(&role) || screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        let name = nc.name(el);
        if name.is_empty() {
            t.fail(node(cx.doc, el, format!("The {what} with role \"{role}\" has no accessible name; add an aria-label, an aria-labelledby or a title.")));
            continue;
        }
        if let Some(label) = nc.labels_text(el) {
            if !name.to_lowercase().contains(&label.to_lowercase()) {
                t.review(node(cx.doc, el, format!("The label \"{label}\" is not part of the accessible name \"{name}\"; check that this is intended.")));
            }
        }
    }
    t.finish()
}

/// `aria-input-field-name`: a combobox, listbox, searchbox, slider, spinbutton or textbox needs a
/// name.
pub(crate) fn aria_input_field_name(cx: &AxeCx<'_>) -> Outcome {
    aria_field_names(
        cx,
        &[
            "combobox",
            "listbox",
            "searchbox",
            "slider",
            "spinbutton",
            "textbox",
        ],
        "field",
    )
}

/// The label a form control shows, as axe reads it.
enum ControlLabel {
    /// The control has a label a user can see.
    Visible,
    /// The control has no label.
    None,
    /// Whether the control has a visible label cannot be decided.
    Undecided,
}

/// The label of a form control: the text of the `aria-labelledby` reference axe can see on
/// screen, else its `aria-label`, else the text of an associated `<label>`.
fn control_label(
    nc: &NameComputer<'_>,
    styles: &StyleResolver<'_>,
    doc: &Document,
    el: usize,
    generated: &HashSet<usize>,
) -> ControlLabel {
    match nc.name_source(el).source {
        NameSource::AriaLabel => ControlLabel::Visible,
        // An associated `<label>` whose text webfold can read.
        NameSource::RelatedElement => ControlLabel::Visible,
        NameSource::LabelledBy => {
            // axe reads the referenced text as a label only when the reference is visible on
            // screen; a `display:none` reference does not label the control.
            let refs = referenced_elements(doc, el);
            if refs.iter().any(|r| visibility_undecidable(doc, styles, *r)) {
                return ControlLabel::Undecided;
            }
            if refs.iter().any(|r| visible_on_screen(doc, styles, *r)) {
                return ControlLabel::Visible;
            }
            if refs.iter().any(|r| generated.contains(r)) {
                return ControlLabel::Undecided;
            }
            ControlLabel::None
        }
        _ => {
            // The label may be an associated `<label>` whose text CSS generates.
            let labels = nc.labels_of(el);
            if labels
                .iter()
                .any(|l| !nc.is_hidden(*l) && generated.contains(l))
            {
                return ControlLabel::Undecided;
            }
            ControlLabel::None
        }
    }
}

/// `label-title-only`: a form control must not be named only by its `title` attribute (or only
/// by an `aria-describedby`): the name must be visible.
///
/// The facts this rule reads are the control's visible label (its `aria-labelledby` reference,
/// its `aria-label`, or the text of an associated `<label>`), the `title` attribute and the
/// `aria-describedby` attribute. All of them are computable from the DOM and the cascade, so the
/// rule is undecided only when the label's text may come from CSS webfold cannot compute (a
/// `::before`/`::after` rule on the label) or when the label may sit off screen (a clip, or a
/// negative offset): in either case the control may have a visible label after all.
pub(crate) fn label_title_only(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let generated = elements_with_generated_text(cx.doc, cx.sheet);
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        let tag_name = tag(cx.doc, el);
        if !matches!(tag_name.as_str(), "input" | "select" | "textarea") {
            continue;
        }
        // axe's `label-matches`: a hidden input and the button-like inputs are not labelled
        // fields.
        if tag_name == "input"
            && matches!(
                input_type(e).as_str(),
                "hidden" | "image" | "button" | "submit" | "reset"
            )
        {
            continue;
        }
        if screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        // Only a title or a description names the control.
        let title = attr_nonblank(e, "title").is_some() && !is_presentational(cx.doc, el);
        let described = attr_nonblank(e, "aria-describedby").is_some();
        match control_label(&nc, &names.styles, cx.doc, el, &generated) {
            ControlLabel::Visible => continue,
            ControlLabel::Undecided => {
                if title || described {
                    t.review(node(
                        cx.doc,
                        el,
                        "The control's label may be text that CSS generates, or text webfold cannot place on screen; whether the name is visible cannot be decided.",
                    ));
                }
                continue;
            }
            ControlLabel::None => {}
        }
        if title || described {
            t.fail(node(
                cx.doc,
                el,
                "The form control's name comes only from its title attribute (or from an aria-describedby); give it a visible label.",
            ));
        }
    }
    t.finish()
}

/// `aria-toggle-field-name`: a checkbox, menu item checkbox or radio, radio, switch or option
/// needs a name.
pub(crate) fn aria_toggle_field_name(cx: &AxeCx<'_>) -> Outcome {
    aria_field_names(
        cx,
        &[
            "checkbox",
            "menuitemcheckbox",
            "menuitemradio",
            "radio",
            "switch",
            "option",
        ],
        "control",
    )
}
