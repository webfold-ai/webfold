//! Rules `frame-focusable-content`, `frame-tested` and `frame-title-unique`: the frames of the
//! page.
//!
//! Two of the three need the frame's own document, which webfold does not fetch — the audit
//! reads one document, and a frame is another one. So `frame-focusable-content` (does the
//! frame's content hold anything focusable?) and `frame-tested` (was the frame audited at all?)
//! are undecided whenever the page has a frame, with the reason. The third, the titles, lives
//! in the parent document and is decided here — but as in axe it is reported for review rather
//! than as a failure, because axe marks the rule `reviewOnFail`.

use crate::dom::Document;
use crate::lighthouse::axe::structure::util::{
    all_elements, attr, collapse, node, node_related, tag_of, undecided,
};
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};
use std::collections::HashMap;

pub(crate) const FRAME_FOCUSABLE_CONTENT: RuleDef = RuleDef {
    id: "frame-focusable-content",
    impact: "serious",
    tags: &[
        "cat.keyboard",
        "wcag2a",
        "wcag211",
        "TTv5",
        "TT4.a",
        "EN-301-549",
        "EN-9.2.1.1",
        "RGAAv4",
        "RGAA-7.3.2",
    ],
    check: check_frame_focusable_content,
};

pub(crate) const FRAME_TESTED: RuleDef = RuleDef {
    id: "frame-tested",
    impact: "critical",
    tags: &["cat.structure", "best-practice", "review-item"],
    check: check_frame_tested,
};

pub(crate) const FRAME_TITLE_UNIQUE: RuleDef = RuleDef {
    id: "frame-title-unique",
    impact: "serious",
    tags: &[
        "cat.text-alternatives",
        "wcag2a",
        "wcag412",
        "TTv5",
        "TT12.d",
        "EN-301-549",
        "EN-9.4.1.2",
        "RGAAv4",
        "RGAA-2.2.1",
    ],
    check: check_frame_title_unique,
};

/// The frames of the page: the `frame` and `iframe` elements.
fn frames(doc: &Document) -> Vec<usize> {
    all_elements(doc)
        .into_iter()
        .filter(|&el| matches!(tag_of(doc, el).as_str(), "frame" | "iframe"))
        .collect()
}

/// `frame-focusable-content`: a frame whose content holds something focusable must not be
/// taken out of the tab order. The fact is the frame's own document, which webfold does not
/// fetch, so the rule is undecided while a frame is there.
///
/// **Facts read:** the frames of the page, and — the fact webfold cannot reach — the focusable
/// content of each frame's document.
fn check_frame_focusable_content(cx: &AxeCx<'_>) -> Outcome {
    let doc = cx.doc;
    let frames = frames(doc);
    if frames.is_empty() {
        return Outcome::NotApplicable;
    }
    undecided(
        frames
            .iter()
            .map(|&f| {
                node(
                    doc,
                    f,
                    "The frame's document could not be fetched, so its focusable content is unknown.",
                )
            })
            .collect(),
    )
}

/// `frame-tested`: a frame must have been audited with axe-core. webfold audits one document,
/// so a frame is never tested: the rule is undecided for every frame.
///
/// **Facts read:** the frames of the page, and — the fact webfold cannot reach — whether each
/// frame's document was audited.
fn check_frame_tested(cx: &AxeCx<'_>) -> Outcome {
    let doc = cx.doc;
    let frames = frames(doc);
    if frames.is_empty() {
        return Outcome::NotApplicable;
    }
    undecided(
        frames
            .iter()
            .map(|&f| {
                node(
                    doc,
                    f,
                    "The frame's document was not audited, so the frame still has to be tested.",
                )
            })
            .collect(),
    )
}

/// `frame-title-unique`: two frames must not share a title. axe reports this for review (the
/// rule is `reviewOnFail`), so the answer here is a review and not a failure.
///
/// **Facts read:** the `title` attribute of every frame. It is always in the document, so the
/// rule has no undecided case of its own — it is a review because axe calls it one.
fn check_frame_title_unique(cx: &AxeCx<'_>) -> Outcome {
    let doc = cx.doc;
    let titled: Vec<usize> = frames(doc)
        .into_iter()
        .filter(|&f| attr(doc, f, "title").is_some())
        .collect();
    if titled.is_empty() {
        return Outcome::NotApplicable;
    }
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for frame in titled {
        let title = collapse(&attr(doc, frame, "title").unwrap_or_default()).to_lowercase();
        match index.get(&title) {
            Some(&i) => groups[i].1.push(frame),
            None => {
                index.insert(title.clone(), groups.len());
                groups.push((title, vec![frame]));
            }
        }
    }
    let bad = groups
        .iter()
        .filter(|(_, els)| els.len() > 1)
        .map(|(title, els)| {
            node_related(
                doc,
                els[0],
                &format!(
                    "The frame title \"{title}\" is used by {} frames; every frame needs a title of its own.",
                    els.len()
                ),
                &els[1..],
            )
        })
        .collect();
    undecided(bad)
}
