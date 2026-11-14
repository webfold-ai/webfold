use super::*;

// ─────────────────────────────────────────────────────────────────────────────
// Text: white space and line breaking (UAX #14, CSS Text 3), see `inline.rs` and `bidi.rs`
// ─────────────────────────────────────────────────────────────────────────────

/// Every run of `html` drawn in rich mode at viewport width `w`, in paint order: its left edge,
/// its baseline and its text.
fn text_runs(html: &str, w: i64) -> Vec<(i64, i64, String)> {
    run_geometry(html, w)
        .into_iter()
        .map(|(x, _, b, s)| (x, b, s))
        .collect()
}

/// Every run of `html` drawn in rich mode at viewport width `w`, in paint order: its left edge,
/// its advance, its baseline and its text.
fn run_geometry(html: &str, w: i64) -> Vec<(i64, i64, i64, String)> {
    let book = crate::render::FontBook::bundled().expect("bundled fonts");
    let doc = build_dom_tree(html, "http://t/");
    let env = RichEnv {
        text: book,
        images: &NoImageSizes,
        animation: AnimationMode::Settled,
        scrollbar_w: 0,
        caret: false,
    };
    let layout = layout_with(
        &doc,
        &LayoutOptions {
            viewport_w: w,
            viewport_h: 600,
            rich: Some(&env),
            extra_sheet: None,
        },
    );
    layout
        .ops
        .iter()
        .filter_map(|op| match op {
            PaintOp::Run {
                x, w, baseline, s, ..
            } => Some((*x, *w, *baseline, s.clone())),
            _ => None,
        })
        .collect()
}

/// The baseline of the run whose text is `word`, which must be drawn once.
fn baseline_of(runs: &[(i64, i64, String)], word: &str) -> i64 {
    let hits: Vec<i64> = runs.iter().filter(|r| r.2 == word).map(|r| r.1).collect();
    assert_eq!(
        hits.len(),
        1,
        "`{word}` drawn {} times in {runs:?}",
        hits.len()
    );
    hits[0]
}

/// The left edge of the run whose text is `word`, which must be drawn once.
fn left_of(runs: &[(i64, i64, String)], word: &str) -> i64 {
    let hits: Vec<i64> = runs.iter().filter(|r| r.2 == word).map(|r| r.0).collect();
    assert_eq!(
        hits.len(),
        1,
        "`{word}` drawn {} times in {runs:?}",
        hits.len()
    );
    hits[0]
}

/// A no-break space is not white space: `10&nbsp;km` is one word at any width, so it is never
/// split across lines and its no-break space is kept (CSS Text 3 section 4, UAX #14 GL).
#[test]
fn no_break_space_stays_inside_its_word_at_any_width() {
    let runs = text_runs("<p>10&nbsp;km</p>", 1);
    let texts: Vec<&str> = runs.iter().map(|r| r.2.as_str()).collect();
    assert_eq!(texts, ["10\u{a0}km"]);
}

/// A subscript has no opportunity against the text it is glued to (UAX #14 LB23, NU x AL): the
/// base and the trailing letter stay on one line at any width.
#[test]
fn glued_subscript_is_not_split_from_its_base() {
    let runs = text_runs("<p>H<sub>2</sub>O</p>", 1);
    assert_eq!(baseline_of(&runs, "H"), baseline_of(&runs, "O"));
}

/// A `nowrap` span inside a wrapping block keeps its words on one line: its own white space
/// governs the opportunities inside it, while the block still wraps before the span.
#[test]
fn nowrap_span_inside_a_wrapping_block_does_not_wrap() {
    let runs = text_runs(
        "<p>aa <span style=\"white-space:nowrap\">bb cc dd</span></p>",
        50,
    );
    let line = baseline_of(&runs, "bb");
    assert_eq!(line, baseline_of(&runs, "cc"));
    assert_eq!(line, baseline_of(&runs, "dd"));
    assert_ne!(
        baseline_of(&runs, "aa"),
        line,
        "the block wraps before the span"
    );
}

/// A `normal` span inside a `nowrap` block wraps: the value of the box holding the space governs
/// the opportunity after it.
#[test]
fn normal_span_inside_a_nowrap_block_still_wraps() {
    let runs = text_runs(
        "<p style=\"white-space:nowrap\">aa <span style=\"white-space:normal\">bb cc dd</span></p>",
        50,
    );
    assert_ne!(baseline_of(&runs, "bb"), baseline_of(&runs, "cc"));
}

/// `pre-line` collapses the spaces of a line and keeps its newline as a forced break.
#[test]
fn pre_line_collapses_spaces_and_keeps_newlines() {
    let runs = text_runs("<p style=\"white-space:pre-line\">a    b\nc</p>", 800);
    let texts: Vec<&str> = runs.iter().map(|r| r.2.as_str()).collect();
    assert_eq!(texts, ["a", "b", "c"]);
    assert_eq!(baseline_of(&runs, "a"), baseline_of(&runs, "b"));
    assert_ne!(baseline_of(&runs, "b"), baseline_of(&runs, "c"));
    let collapsed = text_runs("<p>a b</p>", 800);
    assert_eq!(
        left_of(&runs, "b") - left_of(&runs, "a"),
        left_of(&collapsed, "b") - left_of(&collapsed, "a")
    );
}

/// `pre-wrap` keeps every space, and a tab advances to the next multiple of eight space advances
/// from the line start (CSS Text 3 `tab-size`): the `b` of `a<tab>b` sits where the `b` of eight
/// spaces and `b` sits, whatever the width of `a`.
#[test]
fn pre_wrap_keeps_spaces_and_tabs_advance_to_tab_stops() {
    let spaced = text_runs("<p style=\"white-space:pre-wrap\">        b</p>", 800);
    let tabbed = text_runs("<p style=\"white-space:pre-wrap\">a\tb</p>", 800);
    assert_eq!(left_of(&tabbed, "b"), left_of(&spaced, "b"));
    let collapsed = text_runs("<p>a b</p>", 800);
    assert!(
        left_of(&spaced, "b") > left_of(&collapsed, "b"),
        "spaces are kept"
    );
}

/// `break-spaces` keeps its spaces as content, like `pre-wrap` does on a line that fits.
#[test]
fn break_spaces_keeps_its_spaces_like_pre_wrap() {
    let broken = text_runs("<p style=\"white-space:break-spaces\">a   b</p>", 800);
    let wrapped = text_runs("<p style=\"white-space:pre-wrap\">a   b</p>", 800);
    assert_eq!(left_of(&broken, "b"), left_of(&wrapped, "b"));
}

/// A zero or negative available width is zero, not one: each word with room for nothing goes on a
/// line of its own, and nothing panics.
#[test]
fn zero_width_block_breaks_every_word_onto_its_own_line() {
    let runs = text_runs("<p style=\"width:0px\">aa bb</p>", 800);
    assert_ne!(baseline_of(&runs, "aa"), baseline_of(&runs, "bb"));
}

/// A collapsible space that opens a line is removed, so it takes no room in the line it opens: a
/// word after a forced break starts flush left, and the first word of the next line still fits
/// beside its own space.
#[test]
fn leading_collapsible_space_after_a_forced_break_takes_no_room() {
    let after_break = text_runs("<p style=\"white-space:pre-line\">aa\n bb</p>", 800);
    let plain = text_runs("<p>bb</p>", 800);
    assert_eq!(left_of(&after_break, "bb"), left_of(&plain, "bb"));
}

/// `break-spaces` has an opportunity after every preserved space, so the spaces that do not fit
/// on the first line wrap, take room at the start of the second line, and `bbbb` follows them
/// there (CSS Text 3 section 3).
#[test]
fn break_spaces_wraps_the_spaces_that_do_not_fit() {
    let runs = text_runs(
        "<p style=\"white-space:break-spaces;margin:0\">aaaa        bbbb</p>",
        50,
    );
    assert_ne!(baseline_of(&runs, "aaaa"), baseline_of(&runs, "bbbb"));
    assert!(
        left_of(&runs, "bbbb") > 0,
        "the spaces that do not fit must be content on the second line: {runs:?}"
    );
}

/// `pre-wrap` spaces hang at the break, so `bbbb` starts the second line at its left edge.
#[test]
fn pre_wrap_hanging_spaces_leave_the_next_word_at_the_line_start() {
    let runs = text_runs(
        "<p style=\"white-space:pre-wrap;margin:0\">aaaa        bbbb</p>",
        50,
    );
    assert_ne!(baseline_of(&runs, "aaaa"), baseline_of(&runs, "bbbb"));
    assert_eq!(left_of(&runs, "bbbb"), left_of(&runs, "aaaa"));
}

/// The end-of-line spaces of `break-spaces` are content, not hanging spaces: they stay in the line,
/// so right-aligned text sits left of its edge, while `pre-wrap` hangs them and sits flush right.
#[test]
fn break_spaces_trailing_spaces_are_content_at_the_line_end() {
    let kept = text_runs(
        "<p style=\"white-space:break-spaces;text-align:right;margin:0\">a   </p>",
        300,
    );
    let hung = text_runs(
        "<p style=\"white-space:pre-wrap;text-align:right;margin:0\">a   </p>",
        300,
    );
    assert!(
        left_of(&kept, "a") < left_of(&hung, "a"),
        "kept {kept:?} hung {hung:?}"
    );
}

/// Two inline boxes with an opportunity between them, in a zero-width block, go on separate lines.
/// The available width is zero, not one: the 1px box fits nothing and breaks before itself.
#[test]
fn zero_width_block_breaks_before_a_box_that_fits_nothing() {
    let html = "<p style=\"width:0px\"><span style=\"display:inline-block;width:0px;height:1px\"></span><span style=\"display:inline-block;width:1px;height:1px\"></span></p>";
    let rects = rich_rects(html);
    let y_of = |el: usize| {
        rects
            .iter()
            .find(|r| r.el_idx == el)
            .map(|r| r.y)
            .expect("box")
    };
    // The paragraph is element 0 and the two boxes are elements 1 and 2 in document order.
    assert_ne!(y_of(1), y_of(2));
}

/// A negative available width is zero: the breaks are those of a zero-width line, and nothing
/// panics.
#[test]
fn negative_available_width_breaks_like_zero() {
    let atom = |w: i64| {
        InlineAtom::Replaced(ReplacedBox {
            w,
            h: 1,
            kind: ReplacedKind::Image,
            style: ReplacedStyle::default(),
            el_idx: None,
            rich: None,
            path: BoxChain::default(),
        })
    };
    let atoms = [atom(0), atom(1)];
    let zero = super::inline::soft_breaks(&atoms, 0);
    assert_eq!(super::inline::soft_breaks(&atoms, -5), zero);
    assert_eq!(zero, [false, true]);
}

/// Without white space in the source, a tag boundary is no word space: `foo<span>bar</span>` draws
/// `bar` flush against `foo`, as one word.
#[test]
fn tag_boundary_without_source_space_draws_no_space() {
    let runs = run_geometry("<p>foo<span>bar</span></p>", 800);
    let texts: Vec<&str> = runs.iter().map(|r| r.3.as_str()).collect();
    assert_eq!(texts, ["foo", "bar"]);
    let (foo, bar) = (&runs[0], &runs[1]);
    assert_eq!(bar.0, foo.0 + foo.1);
    assert_eq!(foo.2, bar.2);
}

/// The same glued words do not break apart at a narrow width: no opportunity lies between them.
#[test]
fn tag_boundary_without_source_space_never_breaks() {
    let runs = text_runs("<p>foo<span>bar</span></p>", 1);
    assert_eq!(baseline_of(&runs, "foo"), baseline_of(&runs, "bar"));
}

/// A source space at a tag boundary is a word space, and it breaks at a narrow width.
#[test]
fn tag_boundary_with_source_space_breaks_at_a_narrow_width() {
    let runs = text_runs("<p>a <span>b</span></p>", 1);
    assert_ne!(baseline_of(&runs, "a"), baseline_of(&runs, "b"));
}

/// A space between two tags is kept as a word space, even though the text node holding it is
/// only white space.
#[test]
fn space_between_two_tags_is_kept_at_a_narrow_width() {
    let runs = text_runs("<p><b>a</b> <i>b</i></p>", 1);
    assert_ne!(baseline_of(&runs, "a"), baseline_of(&runs, "b"));
}

/// The source space after a superscript is drawn: `x<sup>2</sup> y` keeps its word space, and
/// the superscript sits raised on its own baseline.
#[test]
fn source_space_after_a_superscript_is_drawn() {
    let runs = run_geometry("<p>x<sup>2</sup> y</p>", 800);
    let texts: Vec<&str> = runs.iter().map(|r| r.3.as_str()).collect();
    assert_eq!(texts, ["x", "2", "y"]);
    let (sup, y) = (&runs[1], &runs[2]);
    assert!(y.0 > sup.0 + sup.1, "the source space before `y` is drawn");
    assert_eq!(runs[0].2, y.2);
    assert_ne!(sup.2, y.2);
}

/// A button label collapses its white space the way text does: a no-break space stays inside the
/// label.
#[test]
fn button_label_keeps_its_no_break_space() {
    let ops = ops_for("<button>10&nbsp;km</button>", 800);
    let labels: Vec<String> = text_lines(&ops).into_iter().map(|t| t.2).collect();
    assert!(labels.contains(&"10\u{a0}km".to_string()), "{labels:?}");
}

/// The left edge of the run whose text is `word` in rich mode, which must be drawn once.
pub(super) fn x_of(runs: &[(i64, i64, i64, String)], word: &str) -> i64 {
    let hits: Vec<i64> = runs.iter().filter(|r| r.3 == word).map(|r| r.0).collect();
    assert_eq!(
        hits.len(),
        1,
        "`{word}` drawn {} times in {runs:?}",
        hits.len()
    );
    hits[0]
}

/// A newline right after the start tag of `pre` is not content (HTML tree construction): the
/// block starts at the same baseline as one written on the start tag's line, and a second
/// newline is an empty line.
#[test]
fn pre_drops_a_newline_right_after_its_start_tag() {
    let with = text_runs("<pre>\nab</pre>", 800);
    let without = text_runs("<pre>ab</pre>", 800);
    assert_eq!(baseline_of(&with, "ab"), baseline_of(&without, "ab"));
    let second = text_runs("<pre>\n\nab</pre>", 800);
    assert!(baseline_of(&second, "ab") > baseline_of(&without, "ab"));
}

/// A newline between two inline boxes in `pre` is a segment break: the second box starts a new
/// line, and it is not the collapsed space it is under `normal`.
#[test]
fn pre_keeps_a_newline_between_tags_as_a_segment_break() {
    let runs = text_runs("<pre><span>a</span>\n<span>b</span></pre>", 800);
    assert_ne!(baseline_of(&runs, "a"), baseline_of(&runs, "b"));
}

/// Under `pre` and `pre-wrap` every space of the source between two tags is drawn, as it is inside
/// one text node: `<span>a</span>   <span>b</span>` spaces `b` like `a   b`.
#[test]
fn pre_and_pre_wrap_keep_every_space_between_tags() {
    for ws in ["pre", "pre-wrap"] {
        let tagged = run_geometry(
            &format!("<p style=\"white-space:{ws}\"><span>a</span>   <span>b</span></p>"),
            800,
        );
        let plain = run_geometry(&format!("<p style=\"white-space:{ws}\">a   b</p>"), 800);
        assert_eq!(
            x_of(&tagged, "b") - x_of(&tagged, "a"),
            x_of(&plain, "b") - x_of(&plain, "a"),
            "{ws}: {tagged:?} vs {plain:?}"
        );
    }
}

/// Under `normal` the whitespace-only text between two tags is one word space, however many
/// characters of white space the source holds, newlines included.
#[test]
fn normal_collapses_whitespace_between_tags_to_one_space() {
    let folded = run_geometry("<p><span>a</span>\n   <span>b</span></p>", 800);
    let single = run_geometry("<p><span>a</span> <span>b</span></p>", 800);
    assert_eq!(x_of(&folded, "b"), x_of(&single, "b"));
}

/// A tab in `pre` advances to the next multiple of eight space advances from the line start:
/// after `a` it lands where eight spaces do.
#[test]
fn pre_tab_advances_to_the_next_tab_stop() {
    let tab = run_geometry("<pre>a\tb</pre>", 800);
    let eight = run_geometry("<pre>        b</pre>", 800);
    assert_eq!(x_of(&tab, "b"), x_of(&eight, "b"));
}

/// The tab stops of a line count from the start of the line box, across text nodes: a tab after
/// `ab` and `c` in two boxes lands where the same tab does after `abc` in one text node.
#[test]
fn pre_tab_stop_counts_columns_across_text_nodes() {
    let split = run_geometry("<pre>ab<span>c\td</span></pre>", 800);
    let whole = run_geometry("<pre>abc\td</pre>", 800);
    assert_eq!(x_of(&split, "d"), x_of(&whole, "d"));
}

/// Legacy layout (no rich environment) keeps a no-break space inside its word at any width.
#[test]
fn legacy_no_break_space_stays_inside_its_word() {
    let ops = ops_for("<p>10&nbsp;km</p>", 1);
    let texts: Vec<String> = text_lines(&ops).into_iter().map(|t| t.2).collect();
    assert_eq!(texts, ["10\u{a0}km"]);
}

/// Legacy layout keeps a subscript on the line of its base: no break opportunity lies between a
/// number and a letter (UAX #14 LB23).
#[test]
fn legacy_glued_subscript_stays_on_its_line() {
    let ops = ops_for("<p>H<sub>2</sub>O</p>", 1);
    let lines = text_lines(&ops);
    let y_of = |word: &str| {
        lines
            .iter()
            .find(|t| t.2 == word)
            .map(|t| t.1)
            .unwrap_or_else(|| panic!("no `{word}` in {lines:?}"))
    };
    assert_eq!(y_of("H"), y_of("O"));
}
