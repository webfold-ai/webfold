//! Rule `video-caption`: a video needs a captions track. axe's rule is informative: a video with
//! no captions track is undecided, since the captions may come from a source the page does not show.

use crate::lighthouse::axe::structure::util::{
    all_elements, attr, is_ancestor_or_descendant, node, tag_of, undecided, View,
};
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};

pub(super) const VIDEO_CAPTION: RuleDef = RuleDef {
    id: "video-caption",
    impact: "critical",
    tags: &[
        "cat.text-alternatives",
        "wcag2a",
        "wcag122",
        "section508",
        "section508.22.a",
        "TTv5",
        "TT17.a",
        "EN-301-549",
        "EN-9.1.2.2",
        "RGAAv4",
        "RGAA-4.3.1",
    ],
    check: check_video_caption,
};

fn check_video_caption(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let videos = view.visible_elements(|el| tag_of(doc, el) == "video");
    if videos.is_empty() {
        return Outcome::NotApplicable;
    }
    let tracks: Vec<usize> = all_elements(doc)
        .into_iter()
        .filter(|&el| {
            tag_of(doc, el) == "track"
                && attr(doc, el, "kind").is_some_and(|k| k.eq_ignore_ascii_case("captions"))
        })
        .collect();
    let undecided_nodes = videos
        .into_iter()
        .filter(|&v| !tracks.iter().any(|&t| is_ancestor_or_descendant(doc, v, t)))
        .map(|v| {
            node(
                doc,
                v,
                "The video has no captions track; add a track with kind=\"captions\".",
            )
        })
        .collect();
    undecided(undecided_nodes)
}
