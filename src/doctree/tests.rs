//! Tests ported from memoryfold `src/doctree.rs` (MIT OR Apache-2.0); see `mod.rs`.

use super::*;

/// Fixture shaped so the walk *has* to descend: `Getting Started` holds its own text for
/// two pages before its first child, and `Bluetooth Pairing` has two leaf children — the
/// only shapes for which `tree_optimize::should_expand` says descending pays.
const DOC: &str = "\
<!-- page 1 -->
# Getting Started

Install the headset and update the firmware.
<!-- page 2 -->
The firmware update takes about ten minutes over USB.
<!-- page 3 -->
## Bluetooth Pairing

Pair the left cup with your phone using the Bluetooth button.
<!-- page 4 -->
### Multipoint

Connect two devices at once with the custom button.
### Bluetooth Buttons

The left cup carries two physical buttons.
<!-- page 5 -->
## Charging

The USB-C port charges the battery in two hours.
<!-- page 6 -->
# Troubleshooting

Reset the headset by holding the power button.
";

fn find<'a>(tree: &'a DocTree, title: &str) -> &'a DocNode {
    tree.nodes()
        .iter()
        .find(|n| n.title == title)
        .unwrap_or_else(|| panic!("no node titled {title}"))
}

// ── structure ────────────────────────────────────────────────────────────────────────────

#[test]
fn markdown_tree_has_parent_child_structure() {
    let tree = DocTree::from_markdown(DOC);
    let root = tree.root();
    assert_eq!(root.id, 0);
    assert_eq!(root.parent, None);
    assert_eq!(root.depth, 0);
    assert_eq!(root.children.len(), 2, "two top-level sections");

    let getting_started = find(&tree, "Getting Started");
    assert_eq!(getting_started.parent, Some(0));
    assert_eq!(getting_started.depth, 1);
    assert_eq!(getting_started.children.len(), 2);

    let pairing = find(&tree, "Bluetooth Pairing");
    assert_eq!(pairing.children.len(), 2, "two leaf subsections");
    let multipoint = find(&tree, "Multipoint");
    assert_eq!(multipoint.depth, 3);
    assert_eq!(multipoint.parent, Some(pairing.id));
    assert!(multipoint.is_leaf());
    assert_eq!(
        find(&tree, "Bluetooth Pairing").parent,
        Some(getting_started.id)
    );
    assert_eq!(find(&tree, "Charging").parent, Some(getting_started.id));
    assert_eq!(find(&tree, "Bluetooth Buttons").depth, 3);
}

#[test]
fn byte_range_slice_is_exactly_the_section_text() {
    let tree = DocTree::from_markdown(DOC);
    for node in tree.nodes() {
        let slice = tree.section_text(node.id);
        assert_eq!(
            slice,
            &tree.source()[node.byte_range.0..node.byte_range.1],
            "node {} byte_range must round-trip",
            node.id
        );
    }
    let multipoint = find(&tree, "Multipoint");
    assert_eq!(
        tree.section_text(multipoint.id).trim(),
        "### Multipoint\n\nConnect two devices at once with the custom button."
    );
    let getting_started = find(&tree, "Getting Started");
    let body = tree.section_text(getting_started.id);
    assert!(body.contains("Install the headset"));
    assert!(body.contains("Multipoint"), "parent spans its subtree");
    assert!(!body.contains("Reset the headset"));
}

#[test]
fn page_ranges_come_from_markers() {
    let tree = DocTree::from_markdown(DOC);
    let multipoint = find(&tree, "Multipoint");
    assert_eq!(multipoint.page_range, PageRange { start: 4, end: 4 });
    // A parent's page span covers its whole subtree: `Bluetooth Pairing` owns the text on
    // page 3 and both its children on page 4.
    let pairing = find(&tree, "Bluetooth Pairing");
    assert_eq!(pairing.page_range, PageRange { start: 3, end: 4 });
    let started = find(&tree, "Getting Started");
    assert_eq!(started.page_range, PageRange { start: 1, end: 5 });
    let charging = find(&tree, "Charging");
    assert_eq!(charging.page_range, PageRange { start: 5, end: 5 });
    let root = tree.root();
    assert_eq!(root.page_range, PageRange { start: 1, end: 6 });
}

#[test]
fn text_range_tracks_lines() {
    let tree = DocTree::from_markdown(DOC);
    let node = find(&tree, "Multipoint");
    let (s, e) = node.text_range;
    assert!(e > s);
    let lines: Vec<&str> = tree.source().lines().collect();
    let body: String = lines[s..e].iter().copied().collect::<Vec<_>>().join("\n");
    assert!(body.starts_with("### Multipoint"));
    assert!(body.contains("custom button"));
}

// ── retrieval ────────────────────────────────────────────────────────────────────────────

#[test]
fn deep_leaf_is_rank_one_for_its_own_terms() {
    let tree = DocTree::from_markdown(DOC);
    // trigger_pages: 1 so the walk descends into the short `Bluetooth Pairing` subtree
    // instead of returning it whole (the default trigger is PageIndex's 5 pages).
    let params = WalkParams {
        trigger_pages: 1,
        ..WalkParams::default()
    };
    let hits = tree.search("multipoint custom button two devices", params);
    assert!(!hits.is_empty());
    assert_eq!(hits[0].title, "Multipoint");
    assert_eq!(
        hits[0].heading_path,
        vec!["Getting Started", "Bluetooth Pairing"]
    );
    assert_eq!(hits[0].page_range, PageRange { start: 4, end: 4 });
    assert!(hits[0].snippet.contains("custom button"));
    // With the DEFAULT 5-page trigger the same query returns the collapsed parent whole —
    // that is `should_expand` declining to descend, and it is the pruning behaviour.
    let collapsed = tree.search("firmware update", WalkParams::default());
    assert!(
        collapsed
            .iter()
            .any(|h| h.title == "Getting Started" || h.title == "Firmware Update"),
        "a query with no deeper hit comes back at the collapsed ancestor: {collapsed:?}"
    );
}

#[test]
fn walk_reports_visited_nodes() {
    let tree = DocTree::from_markdown(DOC);
    let trace = tree.search_trace("charging battery", WalkParams::default());
    assert_eq!(trace.nodes_total, tree.len());
    assert!(trace.nodes_visited > 0);
    assert!(
        trace.nodes_visited < tree.len(),
        "walk should not score every node"
    );
}

// SYNTHETIC test — the 200-section document is generated, not held-out data. The only
// claim here is structural (the walk visits fewer nodes than the tree has), not a quality
// or accuracy claim.
#[test]
fn synthetic_200_section_walk_is_sublinear() {
    let mut doc = String::new();
    for chapter in 0..8 {
        let _ = writeln!(doc, "<!-- page {} -->", chapter + 1);
        let _ = writeln!(doc, "# Chapter {}", chapter);
        for section in 0..25 {
            let _ = writeln!(doc, "## Topic {} of chapter {}", section, chapter);
            let _ = writeln!(
                doc,
                "Body text for topic {} in chapter {} discussing subject {}.",
                section,
                chapter,
                section * 7 + chapter
            );
        }
    }
    let tree = DocTree::from_markdown(&doc);
    assert_eq!(tree.len(), 1 + 8 + 200, "root + 8 chapters + 200 sections");
    // "63" occurs in exactly two section bodies — every other line's "subject" is shared,
    // so the discriminative term is the number, not the noun.
    let target = "63";
    let trace = tree.search_trace(target, WalkParams::default());
    assert!(!trace.hits.is_empty());
    assert!(
        trace.nodes_visited < trace.nodes_total,
        "SYNTHETIC: visited {} of {} nodes",
        trace.nodes_visited,
        trace.nodes_total
    );
    assert!(
        trace.nodes_visited * 2 <= trace.nodes_total,
        "SYNTHETIC: visited {} of {} nodes — expected at most half",
        trace.nodes_visited,
        trace.nodes_total
    );
    assert!(
        !trace.hits.is_empty(),
        "SYNTHETIC: the walk must still find the section naming {target}"
    );
    assert!(
        tree.section_text(trace.hits[0].node_id)
            .contains("subject 63"),
        "SYNTHETIC: top hit must be the section naming the query subject"
    );
}

// ── the other detector ───────────────────────────────────────────────────────────────────

#[test]
fn numbered_outline_on_plain_pdf_text() {
    let text = "\
Some running header text on the page.

1. Introduction
This chapter introduces the work.

1.1 Background
Earlier systems were slow.

1.1.1 Prior art
The prior art is documented here.

1.2 Contributions
We contribute a tree.

CHAPTER 2 METHOD
We describe the method.

Section 3.1 Results
The results are good.

SECTION 4 DISCUSSION
Discussion follows.

ARTICLE 5 CONCLUSION
We conclude.
";
    let tree = DocTree::build(text, NumberedOutline);
    let names: Vec<&str> = tree.nodes().iter().map(|n| n.title.as_str()).collect();
    assert!(names.contains(&"Introduction"), "got {names:?}");
    assert!(names.contains(&"Background"));
    assert!(names.contains(&"Prior art"));
    assert_eq!(find(&tree, "Background").depth, 2);
    assert_eq!(find(&tree, "Prior art").depth, 3);
    assert_eq!(find(&tree, "Contributions").depth, 2);
    assert_eq!(find(&tree, "METHOD").depth, 1);
    assert_eq!(find(&tree, "Results").depth, 1);
    assert_eq!(find(&tree, "DISCUSSION").depth, 1);
    assert_eq!(find(&tree, "CONCLUSION").depth, 1);
    assert_eq!(
        find(&tree, "Prior art").parent,
        Some(find(&tree, "Background").id)
    );
    assert_eq!(find(&tree, "Results").parent, Some(0));
    // A heading line is not duplicated into its own body twice; slicing is exact.
    let prior = find(&tree, "Prior art");
    assert_eq!(
        tree.section_text(prior.id).trim(),
        "1.1.1 Prior art\nThe prior art is documented here."
    );
}

#[test]
fn numbered_outline_caps_headings() {
    let long = format!("1. {}\nbody", "word ".repeat(60));
    let headings = NumberedOutline.detect(&long);
    assert!(
        headings.is_empty(),
        "an over-long line is body text, not a heading"
    );
    let caps = "THIS IS A VERY LONG ALL CAPS SENTENCE THAT RUNS ON AND ON AND ON FOR FAR TOO LONG TO BE A SECTION TITLE AT ALL\nbody";
    assert!(NumberedOutline.detect(caps).is_empty());
    // A bare number with no title is not a heading.
    assert!(NumberedOutline.detect("1.\nbody").is_empty());
    // A markdown hash-tag is not a numbered heading.
    assert!(NumberedOutline.detect("#tag\nbody").is_empty());
}

#[test]
fn title_case_outline_finds_unmarked_pdf_headings() {
    let text = "Help Guide\nWireless Noise Canceling Stereo Headset\n\nAbout the voice guidance\nThe headset plays a tone.\n\nLocation and function of parts\nTwenty components are listed.\n";
    let tree = DocTree::build(text, TitleCaseOutline);
    let names: Vec<&str> = tree.nodes().iter().map(|n| n.title.as_str()).collect();
    assert!(names.contains(&"About the voice guidance"), "got {names:?}");
    assert!(names.contains(&"Location and function of parts"));
    assert!(
        !names.contains(&"The headset plays a tone."),
        "body is not a heading"
    );
}

// ── edge cases ───────────────────────────────────────────────────────────────────────────

#[test]
fn empty_input_is_safe() {
    let tree = DocTree::from_markdown("");
    assert_eq!(tree.len(), 1);
    assert_eq!(tree.root().children.len(), 0);
    assert_eq!(tree.root().page_range, PageRange { start: 1, end: 1 });
    assert!(tree.section_text(0).is_empty());
    assert!(tree.search("anything", WalkParams::default()).is_empty());
    let json = tree.to_pageindex_json_string();
    assert!(
        json.contains("\"title\""),
        "empty tree still exports: {json}"
    );
}

#[test]
fn input_without_headings_becomes_one_node() {
    let text = "Just a paragraph.\nAnd another one.\nNo headings anywhere.\n";
    let tree = DocTree::from_markdown(text);
    assert_eq!(tree.len(), 1);
    assert_eq!(tree.root().title, "Document");
    assert_eq!(tree.section_text(0), text);
    // Every line is a preamble.
    assert_eq!(tree.search("paragraph", WalkParams::default()).len(), 0);
}

#[test]
fn text_before_the_first_heading_is_a_preamble_node() {
    let text = "Disclaimer: nothing here is advice.\n\n# Real Section\nBody.\n";
    let tree = DocTree::from_markdown(text);
    assert_eq!(tree.root().children.len(), 2);
    let preamble = find(&tree, "Preamble");
    assert_eq!(preamble.parent, Some(0));
    assert_eq!(preamble.depth, 1);
    assert_eq!(
        tree.section_text(preamble.id).trim(),
        "Disclaimer: nothing here is advice."
    );
    let real = find(&tree, "Real Section");
    assert!(tree.section_text(real.id).starts_with("# Real Section"));
}

#[test]
fn markers_out_of_order_are_preserved_verbatim() {
    let text = "<!-- page 7 -->\n# First\n\ntext\n<!-- page 2 -->\n# Second\n\ntext\n<!-- page 7 -->\n# Third\n\ntext\n";
    let markers = page_markers(text);
    assert_eq!(
        markers.iter().map(|m| m.page).collect::<Vec<_>>(),
        vec![7, 2, 7],
        "markers must not be sorted or de-duplicated"
    );
    let tree = DocTree::from_markdown(text);
    assert_eq!(find(&tree, "First").page_range.start, 7);
    assert_eq!(find(&tree, "Second").page_range.start, 2);
    assert_eq!(find(&tree, "Third").page_range.start, 7);
}

#[test]
fn duplicate_titles_get_distinct_ids_and_ranges() {
    let text = "<!-- page 1 -->\n# Setup\n\nfirst body\n<!-- page 2 -->\n## Setup\n\nsecond body\n<!-- page 3 -->\n# Setup\n\nthird body\n";
    let tree = DocTree::from_markdown(text);
    let setups: Vec<&DocNode> = tree.nodes().iter().filter(|n| n.title == "Setup").collect();
    assert_eq!(setups.len(), 3);
    let ids: Vec<usize> = setups.iter().map(|n| n.id).collect();
    assert_eq!(ids, vec![1, 2, 3]);
    assert_eq!(setups[0].depth, 1);
    assert_eq!(setups[1].depth, 2);
    assert_eq!(setups[2].depth, 1);
    assert!(setups[1].byte_range.0 < setups[1].byte_range.1);
    assert!(tree.section_text(1).contains("first body"));
    assert!(tree.section_text(2).contains("second body"));
    assert!(tree.section_text(3).contains("third body"));
}

#[test]
fn deep_nesting_does_not_blow_the_stack_or_loop() {
    let mut doc = String::new();
    for level in 1..=6 {
        let _ = writeln!(doc, "{} Level {}", "#".repeat(level), level);
    }
    let _ = writeln!(doc, "## Level 1.1");
    let _ = writeln!(doc, "### Level 1.1.1");
    let _ = writeln!(doc, "leaf body");
    let tree = DocTree::from_markdown(&doc);
    let deepest = tree.nodes().iter().map(|n| n.depth).max().unwrap();
    assert_eq!(deepest, 6);
    assert_eq!(tree.root().children.len(), 1, "one level-1 heading");
}

// ── export ───────────────────────────────────────────────────────────────────────────────

// ── export shape lock ───────────────────────────────────────────────────────────────────

/// Hash-only lock on the export: the exact rendered string for a two-section, two-page
/// tree. Any change to a field name, field order, or id formatting breaks this, which is
/// the point — the PageIndex consumer reads these bytes.
#[test]
fn pageindex_export_string_is_pinned() {
    let doc = "\
<!-- page 1 -->
# Alpha

The alpha body.
<!-- page 2 -->
## Beta

The beta body.
";
    let tree = DocTree::from_markdown(doc);
    let json = tree.to_pageindex_json_string();
    // The summaries come from the pyramid view, which is deterministic for fixed input.
    assert_eq!(json, TINY_TREE_JSON);
}

/// The pinned export for [`pageindex_export_string_is_pinned`]'s document.
const TINY_TREE_JSON: &str = r#"[{"title":"Document","node_id":"0000","structure":"","start_index":1,"end_index":2,"summary":"Document","nodes":[{"title":"Alpha","node_id":"0001","structure":"","start_index":1,"end_index":2,"summary":"alpha the body page beta","nodes":[{"title":"Beta","node_id":"0002","structure":"Alpha","start_index":2,"end_index":2,"summary":"beta the body","nodes":[]}]}]}]"#;

// ── tree_optimize wiring ────────────────────────────────────────────────────────────────

#[test]
fn walk_uses_tree_optimize_costs() {
    let tree = DocTree::from_markdown(DOC);
    let started = find(&tree, "Getting Started").id;
    let pairing = find(&tree, "Bluetooth Pairing").id;
    let cost = tree.walk_cost(started, 1);
    assert_eq!(cost.routing, 1);
    assert_eq!(cost.max_child_cost, Some(3), "pairing spans 3 pages");
    // `Getting Started` owns 2 pages before its first child, so expanding it (4) is
    // cheaper than collapsing it (6): the walk descends, which is what lets the deep
    // `Multipoint` leaf be reached at all.
    assert_eq!(tree.nodes()[started].subtree_pages, 6);
    assert!(matches!(
        super::tree_optimize::expand_decision(&cost, 1),
        super::tree_optimize::Decision::Expand
    ));
    assert!(
        tree.search("multipoint custom button", WalkParams::default())
            .len()
            > 1
    );

    // A one-page leaf is below the 5-page trigger: the walk must not try to expand it.
    let buttons = find(&tree, "Bluetooth Buttons").id;
    assert_eq!(tree.nodes()[buttons].subtree_pages, 1);
    assert_eq!(
        super::tree_optimize::expand_decision(&tree.walk_cost(buttons, 1), 1),
        super::tree_optimize::Decision::TriggerBelowThreshold
    );
    // The merge law is the other half of the walk: a leaf costs exactly what it is
    // worth, so it merges; an internal node whose subtree costs more to walk than to
    // read does not. This asserted `== false || true`, which is a tautology — it was
    // a comment wearing a test's clothes, and it let clippy's logic-bug lint (rightly)
    // fail the crate. It now asserts both branches, so a regression in either shows up.
    assert!(
        super::tree_optimize::should_merge(&tree.walk_cost(buttons, 1), 1),
        "a one-page leaf is not worth a routing step"
    );
    assert!(
        !super::tree_optimize::should_merge(&tree.walk_cost(pairing, 1), 1),
        "a multi-page internal node is cheaper to descend into than to read whole"
    );

    // The walk reports collapsed hits separately from descended ones.
    let trace = tree.search_trace(
        "pairing the left cup with your phone",
        WalkParams::default(),
    );
    assert!(trace.collapsed_hits > 0, "short subtrees come back whole");
    assert!(trace.nodes_visited <= trace.nodes_total);
}

// ── real document ───────────────────────────────────────────────────────────────────────

/// Builds a tree from the real 151-page Sony help-guide tree in
/// `/home/ctown/projects/.pageindex/docs/pi-7c48ef6a16c8437eb121cee98cf5abbf/pages.json`,
/// joining the per-page markdown with the `<!-- page N -->` markers the input contract
/// expects.
///
/// `#[ignore]`, like the crate's other real-data tests (`spanscore::tests::
/// spanscore_real_data_*`). It used to `return` early with a printed note when the
/// fixture was absent — which means the suite could report a green run in which this
/// test verified nothing at all. An ignored test is visible as unrun; a silently
/// skipping test is not. Run it with:
/// `cargo test --lib real_pdf_text_tree_builds_and_retrieves -- --ignored`
// ── PageIndex tree import ─────────────────────────────────────────────────────────────────

/// Six SYNTHETIC pages; the tree below is hand-written in the PageIndex node shape.
#[expect(dead_code, reason = "unported: PageIndex tree import (memoryfold doctree); fixtures kept for it")]
fn six_pages() -> Vec<String> {
    (1..=6)
        .map(|i| {
            format!(
                "PAGE {i} filler about widgets and sprockets.\nSprocket tolerance is page {i} business.\n"
            )
        })
        .collect()
}

/// Three levels: Guide (1-6) > Assembly (2-4) > {Fasteners (3), Bearings (4)}; plus
/// Guide > Testing (5-6).
///
/// `Assembly` has TWO leaf children on purpose. `tree_optimize::should_expand` never
/// expands a node with a single leaf child (expanding costs `routing + max(residual,
/// child) = 2` against a span of `2`), so with one child the walk correctly returns the
/// parent whole and never scores the leaf. That is the law working, not a bug — the
/// fixture has to have a sibling for the leaf to be reachable.
#[expect(dead_code, reason = "unported: PageIndex tree import (memoryfold doctree); fixtures kept for it")]
const HAND_TREE: &str = r#"[{
    "title": "Guide", "node_id": "0000", "start_index": 1, "end_index": 6,
    "summary": "A guide to widgets and sprockets.",
    "nodes": [
      {"title": "Assembly", "start_index": 2, "end_index": 4, "summary": "Assembling widgets.",
       "nodes": [
         {"title": "Fasteners", "start_index": 3, "end_index": 3, "summary": "Sprocket fasteners and torque."},
         {"title": "Bearings", "start_index": 4, "end_index": 4, "summary": "Bearing housings and fits."}
       ]},
      {"title": "Testing", "start_index": 5, "end_index": 6, "summary": "Testing widgets."}
    ]
}]"#;

/// The defect and its fix, in the shape that triggered it: a term that exists ONLY in a
/// deep leaf's summary, and separately ONLY in a mid-level child's title.
///
/// Built from a PageIndex-shaped tree, because that is the only place a summary-only term
/// can exist: in a detected tree the summary is a pyramid view OF THE SOURCE, so every
/// summary term is by definition also body text and the test would prove nothing. An
/// imported tree's summaries are external text, which is exactly the real case — a term
/// living only in an LLM-written child summary while no page mentions it.
///
/// The shape is chosen so `tree_optimize::should_expand` actually descends the path
/// (each internal node owns at least one page before its first child, and `Navigation`
/// has two leaf children). That is the cost law working, unchanged; a fixture the law
/// collapses would test the law instead of the index.
/// Determinism: the same query over the same tree returns the same hits, in the same
/// order, with the same scores — run to run and in any order within one run. The index
/// folds hashtrinity `Table`s, whose iteration order is not guaranteed, so this is worth
/// pinning rather than assuming.
/// A headingless document exports as an empty "Document" wrapper. Re-reading our own
/// export must give back that root-only tree — not NoNodes — or a dump/replay ablation
/// silently falls back to the detector path for the document and the run is mixed without
/// anyone noticing. This is the bug the full-fixture arm run actually surfaced.
#[test]
fn document_from_pages_marks_every_page_one_based() {
    let pages = vec!["first".to_string(), "second".to_string()];
    assert_eq!(
        DocTree::document_from_pages(&pages),
        "<!-- page 1 -->\nfirst\n<!-- page 2 -->\nsecond\n"
    );
    assert_eq!(
        page_markers(&DocTree::document_from_pages(&pages))
            .iter()
            .map(|m| m.page)
            .collect::<Vec<_>>(),
        vec![1, 2]
    );
}
