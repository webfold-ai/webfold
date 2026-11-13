//! E4 bounded extraction: the explicit open/close stack, the depth and output bounds, and the
//! named refusals. Every test name carries an `extraction` token so the focused target is
//! `cargo test --test extraction_review`.
//!
//! Grade: `tested`. The controls that show these refusals can fail are the two mutants named in
//! `docs/VERIFIED-RECOVERY-ENGINE.md` §7 E4: one that ignores an unclosed element at end of
//! source, one that lets the stack grow past the depth bound.

use webfold::html_extract::extraction_state::{
    counts_toward_depth, extract_traced, BoundedExtraction, ExtractionBounds, ExtractionRefusal,
    DEFAULT_MAX_DEPTH,
};
use webfold::html_extract::to_blocks;

fn markdown(html: &str) -> String {
    to_blocks(html, "https://fixture.test/")
        .iter()
        .map(|block| block.md.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

fn bounds(max_depth: usize, max_output_bytes: usize, max_blocks: usize) -> ExtractionBounds {
    ExtractionBounds {
        max_depth,
        max_output_bytes,
        max_blocks,
    }
}

#[test]
fn extraction_traced_blocks_are_ordered_and_source_traced() {
    let html = "<div><h1>Title</h1><p>Body <em>x</em> tail &amp; more</p></div>";
    let blocks = extract_traced(html, ExtractionBounds::default()).expect("well-formed source");
    let text: Vec<&str> = blocks.iter().map(|block| block.text.as_str()).collect();
    // Runs are verbatim; only a run that is entirely whitespace is skipped.
    assert_eq!(text, ["Title", "Body ", "x", " tail & more"]);
    let starts: Vec<usize> = blocks.iter().map(|block| block.start).collect();
    assert!(
        starts.windows(2).all(|pair| pair[0] < pair[1]),
        "blocks are not in source order: {starts:?}"
    );
    let depths: Vec<usize> = blocks.iter().map(|block| block.depth).collect();
    // `div` and `h1` count (depth 2 inside them); `p` carries an optional end tag and `em` is inline
    // formatting (re-opened by the parser, never structural nesting), so neither counts.
    assert_eq!(
        depths,
        [2, 1, 1, 1],
        "depth must follow the counted open stack"
    );
    for block in &blocks {
        assert!(
            block.start < block.end && block.end <= html.len(),
            "run span {}..{} is not inside the source",
            block.start,
            block.end
        );
    }
    // The runs without a character reference name their own bytes exactly; the fourth carries
    // `&amp;`, which `extraction_traced_block_text_is_entity_decoded` covers.
    for block in &blocks[..3] {
        assert_eq!(&html[block.start..block.end], block.text);
    }

    // Without the <div> wrapper, `h1` and `p` carry optional end tags and do not raise depth,
    // so `span` is the only counted element (`em` is inline formatting and no longer counts).
    let flat = extract_traced(
        "<h1>T</h1><p>B <span>x</span></p>",
        ExtractionBounds::default(),
    )
    .expect("well-formed source");
    let depths: Vec<usize> = flat.iter().map(|block| block.depth).collect();
    assert_eq!(depths, [1, 0, 1]);
}

#[test]
fn extraction_comments_and_raw_text_bodies_are_not_blocks() {
    let html =
        "<p>kept</p><!-- <p>comment</p> --><script>var hidden = 1;</script><style>.a{}</style>";
    let blocks = extract_traced(html, ExtractionBounds::default()).expect("well-formed source");
    let text: Vec<&str> = blocks.iter().map(|block| block.text.as_str()).collect();
    assert_eq!(text, ["kept"]);
}

#[test]
fn extraction_traced_block_text_is_entity_decoded() {
    let html = "<p>a &amp; b</p>";
    let blocks = extract_traced(html, ExtractionBounds::default()).expect("well-formed source");
    assert_eq!(blocks[0].text, "a & b");
    assert_eq!(&html[blocks[0].start..blocks[0].end], "a &amp; b");
}

#[test]
fn extraction_mismatched_close_is_a_named_refusal() {
    let mut state = BoundedExtraction::new(bounds(8, 1 << 20, 8));
    state.open(b"section", 0).expect("first element");
    state.open(b"div", 8).expect("second element");
    let refusal = state
        .close(b"p", 16)
        .expect_err("</p> does not close <div>");
    assert_eq!(
        refusal,
        ExtractionRefusal::MismatchedClose {
            expected: "div".to_string(),
            found: "p".to_string(),
            offset: 16,
        }
    );
    assert_eq!(refusal.code(), "mismatched-close");
    assert_eq!(refusal.offset(), Some(16));
    // The refused close left the stack as it was: both elements are still open.
    assert_eq!(state.depth(), 2);
    assert_eq!(state.nesting_depth(), 2);
    assert_eq!(state.refusals(), [refusal]);

    let err = extract_traced("<section><div></p></section>", ExtractionBounds::default())
        .expect_err("a mismatched end tag is refused");
    assert_eq!(err.code(), "mismatched-close");
}

#[test]
fn extraction_close_with_nothing_open_is_refused() {
    let mut state = BoundedExtraction::new(bounds(8, 1 << 20, 8));
    let refusal = state.close(b"div", 4).expect_err("nothing is open");
    assert_eq!(
        refusal,
        ExtractionRefusal::UnexpectedClose {
            tag: "div".to_string(),
            offset: 4,
        }
    );
    assert_eq!(refusal.code(), "unexpected-close");
    assert!(refusal.to_string().contains("nothing open"));
    assert_eq!(state.depth(), 0);
    assert!(extract_traced("</div>", ExtractionBounds::default()).is_err());
}

#[test]
fn extraction_unclosed_element_is_refused_at_end_of_source() {
    let mut state = BoundedExtraction::new(bounds(8, 1 << 20, 8));
    state.open(b"div", 0).expect("one element");
    state.push_block("text", 5, 9).expect("one block");
    let refusal = state
        .finish()
        .expect_err("the source ended with <div> open");
    assert_eq!(
        refusal,
        ExtractionRefusal::UnclosedElements {
            open: vec!["div".to_string()]
        }
    );
    assert_eq!(refusal.code(), "unclosed-elements");
    assert_eq!(refusal.offset(), None);
    let err = extract_traced("<div>text", ExtractionBounds::default())
        .expect_err("an unclosed element is refused, not silently closed");
    assert_eq!(
        err,
        ExtractionRefusal::UnclosedElements {
            open: vec!["div".to_string()]
        }
    );
}

#[test]
fn extraction_depth_overflow_is_a_named_refusal() {
    let mut state = BoundedExtraction::new(bounds(3, 1 << 20, 8));
    for depth in 1..=3 {
        let entry = state.open(b"div", depth * 5).expect("within the bound");
        assert_eq!(entry.depth, depth);
    }
    let refusal = state
        .open(b"div", 20)
        .expect_err("the fourth nesting level is past the bound of 3");
    assert_eq!(
        refusal,
        ExtractionRefusal::DepthExceeded {
            limit: 3,
            offset: 20
        }
    );
    assert_eq!(refusal.code(), "depth-exceeded");
    assert_eq!(refusal.offset(), Some(20));
    assert_eq!(state.depth(), 3, "the refused element is not pushed");

    let deep = format!(
        "{}deepest{}",
        "<div>".repeat(DEFAULT_MAX_DEPTH + 1),
        "</div>".repeat(DEFAULT_MAX_DEPTH + 1)
    );
    let err = extract_traced(&deep, ExtractionBounds::for_source(deep.len()))
        .expect_err("nesting past the bound is refused");
    assert_eq!(err.code(), "depth-exceeded");
}

#[test]
fn extraction_elements_with_optional_end_tags_do_not_count_toward_the_bound() {
    // HTML lets these stand unclosed, so a long list is not deep nesting; a document that leaves
    // them unclosed is still refused, as `finish` sees a non-empty stack.
    assert!(!counts_toward_depth(b"li"));
    assert!(!counts_toward_depth(b"p"));
    assert!(counts_toward_depth(b"div"));

    let mut state = BoundedExtraction::new(bounds(2, 1 << 20, 8));
    for index in 0..6 {
        state.open(b"li", index * 5).expect("no depth refusal");
    }
    assert_eq!(state.depth(), 6);
    assert_eq!(state.nesting_depth(), 0);
    assert!(state.refusals().is_empty());
    let refusal = state.finish().expect_err("six <li> are still open");
    assert_eq!(
        refusal,
        ExtractionRefusal::UnclosedElements {
            open: vec!["li".to_string(); 6]
        }
    );
}

#[test]
fn extraction_output_overflow_is_refused_and_nothing_is_truncated() {
    let mut state = BoundedExtraction::new(bounds(8, 12, 1));
    state.open(b"p", 0).expect("one element");
    state.push_block("first", 3, 8).expect("within the bounds");
    assert_eq!(state.blocks().len(), 1);
    assert_eq!(state.output_bytes(), 5);

    let refusal = state
        .push_block("second block", 8, 19)
        .expect_err("the second block would exceed max_blocks = 1");
    assert_eq!(refusal, ExtractionRefusal::BlockLimitExceeded { limit: 1 });
    assert_eq!(refusal.code(), "block-limit-exceeded");
    assert_eq!(state.blocks().len(), 1, "the refused block is not emitted");
    state.close(b"p", 19).expect("close the element");
    assert_eq!(state.finish().expect("stack empty").len(), 1);

    let mut bounded = BoundedExtraction::new(bounds(8, 12, 8));
    bounded.open(b"p", 0).expect("one element");
    bounded.push_block("12345", 3, 8).expect("within the bound");
    let refusal = bounded
        .push_block("67890123", 8, 16)
        .expect_err("13 bytes exceed the output bound of 12");
    assert_eq!(
        refusal,
        ExtractionRefusal::OutputExceeded {
            limit: 12,
            emitted: 13
        }
    );
    assert_eq!(refusal.code(), "output-exceeded");
    assert_eq!(bounded.blocks().len(), 1);
    assert_eq!(bounded.output_bytes(), 5);
}

#[test]
fn extraction_production_scan_stops_at_the_depth_bound() {
    let deep = format!(
        "{}deepest<p>tail</p>{}",
        "<div>".repeat(DEFAULT_MAX_DEPTH + 4),
        "</div>".repeat(DEFAULT_MAX_DEPTH + 4)
    );
    let extracted = markdown(&deep);
    assert!(
        !extracted.contains("deepest"),
        "the production scan kept scanning past its depth bound: {extracted:?}"
    );
    assert!(!extracted.contains("tail"), "{extracted:?}");

    // A source within the bound is unaffected, and its block text is still produced.
    let shallow = format!("<div>{}kept<p>tail</p></div>", "<div>".repeat(8));
    let extracted = markdown(&shallow);
    assert!(extracted.contains("kept"), "{extracted:?}");
    assert!(extracted.contains("tail"), "{extracted:?}");
}

#[test]
fn extraction_production_scan_keeps_tolerant_emission_for_mismatched_end_tags() {
    // The bounded state refuses the mismatched end tag; the containment stack still emits, which
    // is the pre-existing behaviour for legal HTML.
    let extracted = markdown("<section><div>kept</section><p>after</p>");
    assert!(extracted.contains("kept"), "{extracted:?}");
    assert!(extracted.contains("after"), "{extracted:?}");
}

#[test]
fn extraction_production_scan_bounds_a_deeply_nested_list_without_depth_refusal() {
    // 200 unclosed <li> elements: no depth refusal, and the text is still extracted.
    let list = format!("<ul>{}<li>item</ul>", "<li>".repeat(200));
    let extracted = markdown(&list);
    assert!(extracted.contains("item"), "{extracted:?}");
}
