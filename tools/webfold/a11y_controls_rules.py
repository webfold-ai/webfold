"""Mutants for the a11y rule engine, AX tree and corpus; loaded by a11y_controls.py."""

CORPUS = "a11y_corpus"
RULES = "a11y_rules"
AX = "a11y_axtree"
C = "src/crates/webfold-view/src/a11y/rules_content.rs"
V = "src/crates/webfold-view/src/a11y/rules_visual.rs"
I = "src/crates/webfold-view/src/a11y/rules_interactive.rs"

MUTANTS = [
    ("rule-1.1.1-missing-alt-ignored", C, "None if name.is_empty() => out.push(", "None if false => out.push(", CORPUS),
    ("rule-1.3.1-heading-skip-threshold", C, "if level > prev + 1 {", "if level > prev + 9 {", CORPUS),
    ("rule-1.3.5-autocomplete-validator-accepts-all", C,
     "pub fn is_valid_autocomplete(value: &str) -> bool {",
     "pub fn is_valid_autocomplete(value: &str) -> bool {\n    if !value.is_empty() {\n        return true;\n    }", CORPUS),
    ("rule-1.4.3-never-fails", V, "if ratio < required {", "if ratio < 0.0 {", CORPUS),
    ("rule-1.4.3-large-text-threshold", "src/crates/webfold-view/src/css/computed.rs", "px >= 24.0 || (px >= 18.66", "px >= 14.0 || (px >= 18.66", RULES),
    ("rule-1.4.3-opacity-ignored", "src/crates/webfold-view/src/a11y/colors.rs", ".with_alpha_scaled(opacity)", ".with_alpha_scaled(1.0)", RULES),
    ("rule-1.4.6-threshold", V, "contrast_rule(cx, CONTRAST_ENH, 7.0, 4.5, false)", "contrast_rule(cx, CONTRAST_ENH, 3.0, 2.0, false)", CORPUS),
    ("rule-1.4.4-user-scalable-ignored", V, '"user-scalable" => matches!(v, "no" | "0" | "false"),', '"user-scalable" => false,', CORPUS),
    ("rule-1.4.10-explicit-width-ignored", V, "if px > w as f64 + 0.5 {", "if px > w as f64 + 5000.0 {", CORPUS),
    ("rule-1.4.10-two-dimensional-exemption-removed", V, "if TWO_D_TAGS.contains(&cx.tag(i).as_str()) {", "if false && TWO_D_TAGS.contains(&cx.tag(i).as_str()) {", CORPUS),
    ("rule-1.4.11-field-threshold", V, "} else if text_field && best < 3.0 {", "} else if text_field && best < 0.0 {", CORPUS),
    ("rule-1.4.12-clip-ignored", V, "(clipped, fixed)", "(false, fixed)", CORPUS),
    ("rule-2.1.1-widget-role-without-tabindex", I, '&& !cx.has_attr(el, "tabindex")', '&& cx.has_attr(el, "tabindex")', CORPUS),
    ("rule-2.1.2-trap-never-reported", I, "if !trace.possible_trap {", "if true {", CORPUS),
    ("rule-2.4.1-skip-target-unchecked", I, "if target.is_some() {", "if true {", CORPUS),
    ("rule-2.4.2-empty-title-ignored", C, "if text.is_empty() {", "if false && text.is_empty() {", CORPUS),
    ("rule-2.4.3-positive-tabindex", I, ".filter(|t| *t > 0)", ".filter(|t| *t > 100)", CORPUS),
    ("rule-2.4.4-nameless-link-ignored", C, "        let name = cx.name(el);\n        if name.is_empty() {\n            out.push(cx.finding(\n                LINK_PURPOSE,", "        let name = cx.name(el);\n        if false && name.is_empty() {\n            out.push(cx.finding(\n                LINK_PURPOSE,", CORPUS),
    ("rule-2.4.6-empty-heading-ignored", C, "if heading_level(cx, el).is_some() && cx.name(el).is_empty() {", "if false && heading_level(cx, el).is_some() && cx.name(el).is_empty() {", CORPUS),
    ("rule-2.4.7-focus-state-not-forced", V, "let f = cx.styles.style_with_state(el, StateSet::keyboard_focus());", "let f = (*cx.style(el)).clone();", CORPUS),
    ("rule-2.4.7-hidden-outline-counts", V, "f.outline_visible()\n        } else if k == \"box-shadow\"", "true\n        } else if k == \"box-shadow\"", CORPUS),
    ("rule-2.5.3-always-contained", C, "if !contained {", "if false && !contained {", CORPUS),
    ("rule-2.5.8-minimum-size", V, "const MIN_TARGET: i64 = 24;", "const MIN_TARGET: i64 = 10;", CORPUS),
    ("rule-2.5.8-spacing-exception-always-ok", V, ").sqrt() < MIN_TARGET as f64", ").sqrt() < 1.0", CORPUS),
    ("rule-3.1.1-invalid-lang-accepted", C, "Some(l) if !is_valid_lang_tag(l) =>", "Some(l) if false && !is_valid_lang_tag(l) =>", CORPUS),
    ("rule-3.3.2-placeholder-not-reported", C, "NameSource::AriaLabel | NameSource::Title | NameSource::Placeholder", "NameSource::AriaLabel | NameSource::Title", CORPUS),
    ("rule-4.1.1-duplicates-ignored", C, "if first.insert(id, el).is_some() {", "if false && first.insert(id, el).is_some() {", CORPUS),
    ("rule-4.1.2-invalid-role-ignored", I, "if !rc.valid {", "if false && !rc.valid {", CORPUS),
    ("rule-4.1.2-required-attribute-ignored", I, "&& !cx.has_attr(el, attr)", "&& cx.has_attr(el, attr)", CORPUS),
    ("rule-4.1.2-idref-ignored", I, "if relevant && !expanded_false {", "if false && relevant && !expanded_false {", CORPUS),
    ("ax-aria-hidden-subtree-reason", "src/crates/webfold-view/src/a11y/axtree.rs", 'reasons.push("ariaHiddenSubtree");', 'reasons.push("ariaHiddenElement");', AX),
    ("ax-checked-state-dropped", "src/crates/webfold-view/src/a11y/axtree.rs", 'push("checked", v);', "let _ = v;", AX),
    ("ax-heading-level-off-by-one", "src/crates/webfold-view/src/a11y/axtree.rs", 'push("level", AxValue::Int(l));', 'push("level", AxValue::Int(l + 1));', AX),
]
