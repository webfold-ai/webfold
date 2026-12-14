//! Rule `blink`: the obsolete `<blink>` element must not be used.
//! Rule `marquee`: the obsolete `<marquee>` element must not be used.

use crate::lighthouse::axe::structure::util::{
    all_elements, node, tag_of, undecided, verdict, View,
};
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};

pub(super) const BLINK: RuleDef = RuleDef {
    id: "blink",
    impact: "serious",
    tags: &[
        "cat.time-and-media",
        "wcag2a",
        "wcag222",
        "section508",
        "section508.22.j",
        "TTv5",
        "TT2.b",
        "EN-301-549",
        "EN-9.2.2.2",
        "RGAAv4",
        "RGAA-13.8.1",
    ],
    check: check_blink,
};

pub(super) const MARQUEE: RuleDef = RuleDef {
    id: "marquee",
    impact: "serious",
    tags: &[
        "cat.parsing",
        "wcag2a",
        "wcag222",
        "TTv5",
        "TT2.b",
        "EN-301-549",
        "EN-9.2.2.2",
        "RGAAv4",
        "RGAA-13.8.1",
    ],
    check: check_marquee,
};

fn check_blink(cx: &AxeCx<'_>) -> Outcome {
    check_obsolete(cx, "blink")
}

fn check_marquee(cx: &AxeCx<'_>) -> Outcome {
    check_obsolete(cx, "marquee")
}

/// The rule of an obsolete element: `<blink>` and `<marquee>`.
///
/// The facts the rule reads are the tag name and whether the element is on the screen — axe's
/// `is-on-screen` check, which reads the cascade and the box. The cascade half is always
/// readable: an element hidden with `display:none`, `visibility:hidden` or the `hidden` attribute
/// is not on the screen, and the rule passes it. The box half is not always readable: without a
/// layout there is no box to place on the screen, and the rule says so instead of passing the
/// element.
fn check_obsolete(cx: &AxeCx<'_>, tag: &str) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let candidates: Vec<usize> = all_elements(doc)
        .into_iter()
        .filter(|&el| tag_of(doc, el) == tag)
        .collect();
    if candidates.is_empty() {
        return Outcome::NotApplicable;
    }
    let mut violations = Vec::new();
    let mut reviews = Vec::new();
    for el in candidates {
        match super::common::on_screen(&view, el) {
            super::common::OnScreen::Yes => violations.push(node(
                doc,
                el,
                &format!("The <{tag}> element is obsolete and is shown on the screen."),
            )),
            super::common::OnScreen::No => {}
            super::common::OnScreen::Unknown(why) => reviews.push(node(
                doc,
                el,
                &format!("The <{tag}> element is obsolete, but whether it is on the screen cannot be decided because {why}."),
            )),
        }
    }
    if !violations.is_empty() {
        verdict(violations)
    } else {
        undecided(reviews)
    }
}
