//! `aria-braille-equivalent`: a braille label or a braille role description must have a
//! non-braille equivalent, so that a braille user is told what a sighted user is told.
//!
//! axe-core 4.14.0 gives this rule `reviewOnFail`. Whether a braille label really says what
//! the visible label says cannot be read off the page — it is a judgement about the braille
//! pattern a screen reader speaks — so axe reports every failure of the rule as a **review**
//! (an incomplete) and never as a violation. This port keeps that: the rule returns
//! `Outcome::Incomplete` for the nodes it cannot clear, and never `Outcome::Violation`.
//!
//! Facts the rule reads: the `aria-braillelabel` and `aria-brailleroledescription` attributes,
//! the `aria-roledescription` attribute, and the element's accessible text (the accessible name
//! `crate::a11y::NameComputer` computes). Every one of them is in the parsed document, so the
//! rule always decides; what it cannot decide is the equivalence itself, which is why the
//! failures are reviews.

use super::support::{attr_nonblank, elements, node, screen_hidden, Names, Tally};
use crate::lighthouse::axe::{AxeCx, Outcome};

/// `aria-braille-equivalent`: the braille attributes must have a non-braille equivalent.
pub(crate) fn braille_equivalent(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        let braille_label = attr_nonblank(e, "aria-braillelabel");
        let braille_role = attr_nonblank(e, "aria-brailleroledescription");
        // axe's selector is `[aria-brailleroledescription], [aria-braillelabel]`: the element is
        // selected by the presence of the attribute, not by its value.
        if e.attr("aria-braillelabel").is_none() && e.attr("aria-brailleroledescription").is_none()
        {
            continue;
        }
        if screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        let mut why: Vec<String> = Vec::new();
        if braille_label.is_some() && nc.name(el).trim().is_empty() {
            why.push(
                "aria-braillelabel is set but the element has no accessible text, so the braille \
                 label has no non-braille equivalent"
                    .to_string(),
            );
        }
        if braille_role.is_some() {
            match e.attr("aria-roledescription") {
                None => why.push(
                    "aria-brailleroledescription is set but the element has no \
                     aria-roledescription, so the braille role description has no non-braille \
                     equivalent"
                        .to_string(),
                ),
                Some(v) if v.trim().is_empty() => why.push(
                    "aria-brailleroledescription is set but the element's aria-roledescription is \
                     empty, so the braille role description has no non-braille equivalent"
                        .to_string(),
                ),
                Some(_) => {}
            }
        }
        if !why.is_empty() {
            t.review(node(cx.doc, el, format!("{}.", why.join("; "))));
        }
    }
    t.finish()
}
