//! Facts the visual rules share: whether an element is hidden from everyone, and whether it is
//! on the screen.
//!
//! axe reads both from the browser: `isHiddenForEveryone` from the cascade, `isVisibleOnScreen`
//! from the cascade *and* the box. webfold reads the cascade from its own stylesheet and the box
//! from its own layout; when the layout did not run, the box is missing and the rule says so
//! instead of guessing.

use crate::lighthouse::axe::structure::util::{has_attr, parent_of, View};

/// Is `el`, or an ancestor of it, hidden from everyone (axe's `isHiddenForEveryone`): the
/// `hidden` attribute, `display:none` or `visibility:hidden`. `aria-hidden` does not count — it
/// hides an element from assistive technology, not from the screen, and axe still reports an
/// element that is only `aria-hidden` (see its `blink` fixture).
pub(super) fn hidden_for_everyone(view: &View<'_>, el: usize) -> bool {
    let mut cur = Some(el);
    while let Some(i) = cur {
        if has_attr(view.doc, i, "hidden") {
            return true;
        }
        let st = view.style(i);
        if st.display_none() || st.visibility_hidden() {
            return true;
        }
        cur = parent_of(view.doc, i);
    }
    false
}

/// Whether an element is on the screen.
pub(super) enum OnScreen {
    /// It is painted, and inside the viewport.
    Yes,
    /// It is not painted, or it lies outside the viewport.
    No,
    /// The fact cannot be decided, and the string says why.
    Unknown(String),
}

/// Is the element on the screen? A hidden element is not, and neither is one whose opacity is 0
/// (axe's `opacityHidden`). An element that is painted but has no box — because the layout did
/// not run — cannot be placed on the screen at all.
pub(super) fn on_screen(view: &View<'_>, el: usize) -> OnScreen {
    if hidden_for_everyone(view, el) {
        return OnScreen::No;
    }
    if view.style(el).opacity() <= 0.0 {
        return OnScreen::No;
    }
    let Some(rect) = view.rect(el) else {
        return OnScreen::Unknown(
            "the layout did not run, so the element has no box to place on the screen".to_string(),
        );
    };
    if rect.w <= 0 || rect.h <= 0 {
        return OnScreen::No;
    }
    let (vw, vh) = view.viewport;
    let inside = rect.x < vw && rect.y < vh && rect.x + rect.w > 0 && rect.y + rect.h > 0;
    if inside {
        OnScreen::Yes
    } else {
        OnScreen::No
    }
}
