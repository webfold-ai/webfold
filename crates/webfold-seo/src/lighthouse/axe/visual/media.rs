//! Rule `audio-caption`: an `<audio>` element's captions.
//! Rule `no-autoplay-audio`: a media element must not play itself.

use crate::dom::Document;
use crate::lighthouse::axe::structure::util::{
    all_elements, attr, element_children, has_attr, is_ancestor_or_descendant, node, tag_of,
    undecided,
};
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};

pub(super) const AUDIO_CAPTION: RuleDef = RuleDef {
    id: "audio-caption",
    impact: "critical",
    tags: &[
        "cat.time-and-media",
        "wcag2a",
        "wcag121",
        "EN-301-549",
        "EN-9.1.2.1",
        "section508",
        "section508.22.a",
        "deprecated",
    ],
    check: check_audio_caption,
};

pub(super) const NO_AUTOPLAY_AUDIO: RuleDef = RuleDef {
    id: "no-autoplay-audio",
    impact: "moderate",
    tags: &[
        "cat.time-and-media",
        "wcag2a",
        "wcag142",
        "TTv5",
        "TT2.a",
        "EN-301-549",
        "EN-9.1.4.2",
        "ACT",
        "RGAAv4",
        "RGAA-4.10.1",
    ],
    check: check_no_autoplay_audio,
};

/// Rule `audio-caption`.
///
/// The fact the rule reads is the `kind` of the `<track>` elements under the audio. axe asks the
/// `caption` check, which holds — and so passes the rule — when the audio carries a captions
/// track, and cannot tell otherwise, because the captions may come from a source the page does
/// not show. So the rule never reports a violation: an audio with a captions track passes, an
/// audio without one is a review.
fn check_audio_caption(cx: &AxeCx<'_>) -> Outcome {
    let doc = cx.doc;
    let audios: Vec<usize> = all_elements(doc)
        .into_iter()
        .filter(|&el| tag_of(doc, el) == "audio")
        .collect();
    if audios.is_empty() {
        return Outcome::NotApplicable;
    }
    let reviews = audios
        .into_iter()
        .filter(|&el| !has_captions_track(doc, el))
        .map(|el| {
            node(
                doc,
                el,
                "The audio has no captions track; the captions may come from another source, so this needs a review.",
            )
        })
        .collect();
    undecided(reviews)
}

/// Does the media element carry a `<track kind="captions">`?
fn has_captions_track(doc: &Document, media: usize) -> bool {
    all_elements(doc).into_iter().any(|el| {
        tag_of(doc, el) == "track"
            && attr(doc, el, "kind").is_some_and(|k| k.eq_ignore_ascii_case("captions"))
            && is_ancestor_or_descendant(doc, media, el)
    })
}

/// Rule `no-autoplay-audio`.
///
/// The facts the rule reads are the `autoplay`, `muted`, `paused`, `loop`, `controls` and `src`
/// attributes and the `<source>` children of the media element. Two of them webfold cannot read:
/// the media's *duration* (axe preloads the media to learn it) and whether the media is actually
/// playing. And axe's own rule declares `reviewOnFail`, so even the case it does decide — a looping
/// media element with no control to stop or mute it — is reported as a review, never as a
/// violation: the rule asks a human to confirm that audio plays. So every node this rule reports
/// is undecided.
fn check_no_autoplay_audio(cx: &AxeCx<'_>) -> Outcome {
    let doc = cx.doc;
    let candidates: Vec<usize> = all_elements(doc)
        .into_iter()
        .filter(|&el| {
            matches!(tag_of(doc, el).as_str(), "audio" | "video") && has_attr(doc, el, "autoplay")
        })
        .collect();
    if candidates.is_empty() {
        return Outcome::NotApplicable;
    }
    let mut reviews = Vec::new();
    let mut evaluated = 0usize;
    for el in candidates {
        // axe's `matches`: a media element with no source, or with the `muted` or `paused`
        // attribute, is not evaluated at all.
        if has_attr(doc, el, "muted") || has_attr(doc, el, "paused") {
            continue;
        }
        if !has_source(doc, el) {
            continue;
        }
        evaluated += 1;
        if has_attr(doc, el, "loop") {
            // With `loop` the playable duration does not matter: the element must have controls.
            if !has_attr(doc, el, "controls") {
                reviews.push(node(
                    doc,
                    el,
                    "The media plays automatically, loops, and has no control to stop or mute it; axe reports this failing check for review rather than as a violation, because whether audible media actually plays needs a human.",
                ));
            }
            continue;
        }
        reviews.push(node(
            doc,
            el,
            "The media plays automatically; its duration cannot be read, so whether it plays for more than three seconds without a control to stop it cannot be decided.",
        ));
    }
    if evaluated == 0 {
        return Outcome::NotApplicable;
    }
    undecided(reviews)
}

/// Does the media element have a source to play?
fn has_source(doc: &Document, media: usize) -> bool {
    if attr(doc, media, "src").is_some_and(|s| !s.trim().is_empty()) {
        return true;
    }
    element_children(doc, media).into_iter().any(|child| {
        tag_of(doc, child) == "source"
            && attr(doc, child, "src").is_some_and(|s| !s.trim().is_empty())
    })
}
