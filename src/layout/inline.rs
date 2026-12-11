//! The inline formatting context: atoms, word wrap, baseline alignment and decorations.

use super::bidi;
use super::float;
use super::linebreak;
use super::*;
use crate::html_extract::algebra;
use std::borrow::Cow;

pub(super) fn atom_size(a: &InlineAtom) -> (i64, i64) {
    match a {
        InlineAtom::Word(w) => match &w.rt {
            Some(rt) => (rt.w, rt.asc + rt.desc),
            None => (text_width(&w.s, w.scale), GLYPH_HEIGHT_UNITS * w.scale),
        },
        InlineAtom::Space { scale, rt, .. } => match rt {
            Some(rt) => (rt.w, rt.asc + rt.desc),
            None => (glyph_advance(*scale), GLYPH_HEIGHT_UNITS * scale),
        },
        InlineAtom::Break(_) => (0, 0),
        InlineAtom::Replaced(r) => (r.w, r.h),
        InlineAtom::Box(b) => (b.w, b.h),
    }
}

/// A tag boundary (element-to-element, text-to-element, element-to-text) is a word space only
/// where the source had document white space there: `space` is that node's
/// [`Node::space_before`]. `foo<b>bar</b>` has no space, `a <b>b</b>` has one (CSS Text 3
/// section 4). Nothing is inserted before a space or a forced break.
pub(super) fn ensure_boundary_space(
    cx: &mut Cx,
    tc: &TextCtx,
    atoms: &mut Vec<InlineAtom>,
    space: bool,
) {
    if !space {
        return;
    }
    if let Some(last) = atoms.last() {
        if !matches!(last, InlineAtom::Space { .. } | InlineAtom::Break(_)) {
            if cx.rich.is_some() {
                atoms.push(tc.space_atom(cx));
            } else {
                let scale = match last {
                    InlineAtom::Word(w) => w.scale,
                    _ => 2,
                };
                atoms.push(InlineAtom::Space {
                    scale,
                    rt: None,
                    ink: tc.ink,
                    path: tc.chain.clone(),
                });
            }
        }
    }
}

/// The white space before an element or a replaced box. Under a white-space value that keeps
/// spaces or segment breaks, the whitespace-only text the DOM builder dropped before it
/// (`Node::ws_before`) is laid out as source text; otherwise one word space where the source had
/// white space (`Node::space_before`).
pub(super) fn element_boundary(
    cx: &mut Cx,
    tc: &TextCtx,
    atoms: &mut Vec<InlineAtom>,
    node: &crate::dom::Node,
) {
    if cx.rich.is_some() && !node.ws_before.is_empty() && tc.inh.ws.keeps_newlines() {
        push_text(cx, &node.ws_before, node.space_before, tc, None, atoms);
    } else {
        ensure_boundary_space(cx, tc, atoms, node.space_before);
    }
}

/// The pieces a word of wrapping text is cut into: its UAX #14 break opportunities, so the line
/// breaker can wrap inside it. Text that does not wrap stays one piece.
fn wrap_pieces(ws: WhiteSpace, word: &str) -> Vec<&str> {
    if algebra::ws_wraps(ws.code()) {
        linebreak::break_pieces(word)
    } else {
        vec![word]
    }
}

/// The words of `text` cut at its document white space (`css_doc_white_space`: U+0020, U+0009,
/// U+000A, U+000D; no-break spaces and the other Unicode spaces are not white space here). Empty
/// pieces are dropped.
pub(super) fn split_doc_ws(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (i, c) in text.char_indices() {
        if algebra::css_doc_white_space(c as u32) {
            if let Some(s) = start.take() {
                out.push(&text[s..i]);
            }
        } else if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        out.push(&text[s..]);
    }
    out
}

/// The width a tab of preserved white space takes at the end of `atoms`: it advances to the next
/// tab stop, a multiple of eight space advances (CSS Text 3 `tab-size: 8`), measured from the
/// start of the line box. The line starts after the last forced break in `atoms`. A tab sits
/// exactly on a stop, it advances a full eight spaces, as a space does in monospace text.
fn tab_atom(cx: &mut Cx, tc: &TextCtx, atoms: &[InlineAtom]) -> InlineAtom {
    let mut tab = tc.space_atom(cx);
    if let InlineAtom::Space { rt: Some(rt), .. } = &mut tab {
        let stop = 8 * rt.w.max(0);
        if stop > 0 {
            let column: i64 = atoms
                .iter()
                .rev()
                .take_while(|a| !matches!(a, InlineAtom::Break(_)))
                .map(|a| atom_size(a).0)
                .sum();
            rt.w = stop - column.rem_euclid(stop);
        }
    }
    tab
}

/// The source text of a text node: its value with the document white space the DOM builder
/// dropped or trimmed around it put back (`Node::ws_before`, `ws_lead`, `ws_trail`).
pub(super) fn source_text(node: &crate::dom::Node) -> Cow<'_, str> {
    if node.ws_before.is_empty() && node.ws_lead.is_empty() && node.ws_trail.is_empty() {
        Cow::Borrowed(&node.node_value)
    } else {
        Cow::Owned(format!(
            "{}{}{}{}",
            node.ws_before, node.ws_lead, node.node_value, node.ws_trail
        ))
    }
}

/// Whether `s` starts with a document white space character (CSS Text 3 section 4).
fn starts_with_doc_ws(s: &str) -> bool {
    s.starts_with(|c: char| algebra::css_doc_white_space(c as u32))
}

/// The atoms of a text node. `text` is its source text ([`source_text`]) and `space_before` its
/// [`Node::space_before`]. A white-space value that collapses spaces trims them at the line
/// ends; the others keep the source spaces, which already carry the space before the text.
/// `owner`: see [`Word::owner`] — the innermost enclosing inline element's index, or `None`
/// for a block element's own direct text.
pub(super) fn push_text(
    cx: &mut Cx,
    text: &str,
    space_before: bool,
    tc: &TextCtx,
    owner: Option<usize>,
    atoms: &mut Vec<InlineAtom>,
) {
    let Some(env) = cx.rich else {
        let words: Vec<&str> = split_doc_ws(text);
        if words.is_empty() {
            return;
        }
        ensure_boundary_space(cx, tc, atoms, space_before);
        for (i, w) in words.iter().enumerate() {
            if i > 0 {
                atoms.push(tc.space_atom(cx));
            }
            atoms.push(InlineAtom::Word(Word {
                s: (*w).to_string(),
                ink: tc.ink,
                scale: tc.scale,
                owner,
                rt: None,
                path: tc.chain.clone(),
            }));
        }
        return;
    };
    let t = transform_text(text, tc.inh.tt);
    let ink = tc.inh.ink();
    let word = |s: &str| {
        InlineAtom::Word(Word {
            s: s.to_string(),
            ink,
            scale: 0,
            owner,
            rt: Some(measure_run(env, &tc.inh, s)),
            path: tc.chain.clone(),
        })
    };
    let ws = tc.inh.ws;
    if ws.keeps_newlines() {
        // Each line between segment breaks: `pre-line` collapses its spaces and tabs, the other
        // values keep them as space atoms (tabs advance to tab stops first).
        for (i, raw) in t.split('\n').enumerate() {
            if i > 0 {
                atoms.push(tc.break_atom(cx));
            }
            if raw.is_empty() {
                continue;
            }
            let collapses = algebra::ws_collapses(ws.code());
            if i == 0 {
                // The kept spaces of the source text are the space before it.
                let kept_in_text = !collapses && starts_with_doc_ws(raw);
                ensure_boundary_space(cx, tc, atoms, space_before && !kept_in_text);
            }
            if collapses {
                for (k, w) in split_doc_ws(raw).iter().enumerate() {
                    if k > 0 {
                        atoms.push(tc.space_atom(cx));
                    }
                    for piece in wrap_pieces(ws, w) {
                        atoms.push(word(piece));
                    }
                }
            } else {
                // Each space is a space atom, each tab a space atom as wide as its tab stop
                // (`tab_atom`), and the runs between them are words.
                let mut word_start = 0;
                for (pos, c) in raw.char_indices() {
                    if c != ' ' && c != '\t' {
                        continue;
                    }
                    for sub in wrap_pieces(ws, &raw[word_start..pos]) {
                        if !sub.is_empty() {
                            atoms.push(word(sub));
                        }
                    }
                    word_start = pos + 1;
                    let gap = if c == ' ' {
                        tc.space_atom(cx)
                    } else {
                        tab_atom(cx, tc, atoms)
                    };
                    atoms.push(gap);
                }
                for sub in wrap_pieces(ws, &raw[word_start..]) {
                    if !sub.is_empty() {
                        atoms.push(word(sub));
                    }
                }
            }
        }
    } else {
        let words: Vec<&str> = split_doc_ws(&t);
        if words.is_empty() {
            return;
        }
        ensure_boundary_space(cx, tc, atoms, space_before);
        for (i, w) in words.iter().enumerate() {
            if i > 0 {
                atoms.push(tc.space_atom(cx));
            }
            for piece in wrap_pieces(ws, w) {
                atoms.push(word(piece));
            }
        }
    }
}

/// The text context for an inline element's children.
pub(super) fn child_text_ctx(cx: &mut Cx, idx: usize, tag: &str, tc: &TextCtx) -> TextCtx {
    if cx.rich.is_some() {
        let r = cx.resolve(idx, cx.inline_w, &tc.inh);
        TextCtx {
            inh: r.own.clone(),
            ink: r.own.ink(),
            scale: 0,
            chain: push_box(&tc.chain, idx, r.own.ws),
        }
    } else {
        TextCtx {
            inh: tc.inh.clone(),
            ink: if tag == "a" { Ink::Link } else { tc.ink },
            scale: tc.scale,
            chain: push_box(&tc.chain, idx, tc.inh.ws),
        }
    }
}

/// Nested inline content of `children`, flattened into atoms, word-wrap
/// ready. Recurses through inline elements (span/a/b/...), treats `<br>` as a
/// forced break, and drops anything under a `Display::None` subtree. A
/// block-level tag nested *inside* inline content (invalid HTML, e.g. a
/// stray `<div>` inside a `<span>`) is folded in as inline content too,
/// rather than dropped or crashed on.
pub(super) fn collect_inline(
    cx: &mut Cx,
    children: &[ChildRef],
    tc: &TextCtx,
    owner: Option<usize>,
    atoms: &mut Vec<InlineAtom>,
    floats: &mut Vec<float::PendingFloat>,
) {
    let doc = cx.doc;
    for cref in children {
        match *cref {
            ChildRef::Text(idx) => {
                if let Some(node) = doc.nodes.get(idx) {
                    push_text(cx, &source_text(node), node.space_before, tc, owner, atoms);
                }
            }
            ChildRef::Element(idx) => {
                let Some(el) = doc.elements.get(idx) else {
                    continue;
                };
                let tag = el.tag_name.to_ascii_lowercase();
                let disp = cx.display_of(idx, &tag, cx.inline_w, &tc.inh);
                // A float nested in inline content, replaced (`<a><img float>`) or not, is taken
                // out of the run and placed with it, from the atom it precedes (9.5: a float is
                // never inline), as `layout_children` does before it matches on the display.
                if cx.rich.is_some() && disp != Display::None && tag != "br" {
                    let r = cx.resolve(idx, cx.inline_w, &tc.inh);
                    let code = float::float_code(r.rich.float_code, false);
                    if code != 0 {
                        floats.push(float::PendingFloat {
                            atom: atoms.len(),
                            el: idx,
                            left: code == 1,
                            clear: float::clear_code(r.rich.clear_code),
                            inh: tc.inh.clone(),
                        });
                        continue;
                    }
                }
                match disp {
                    Display::None => {}
                    Display::Replaced => {
                        element_boundary(cx, tc, atoms, &el.node);
                        atoms.push(replaced_atom(cx, idx, &tag, tc));
                    }
                    Display::Block | Display::Inline => {
                        if tag == "br" {
                            atoms.push(tc.break_atom(cx));
                            continue;
                        }
                        if cx.rich.is_some()
                            && cx.resolve(idx, cx.inline_w, &tc.inh).rich.inline_block
                        {
                            element_boundary(cx, tc, atoms, &el.node);
                            let a = inline_block_atom(cx, idx, tc);
                            atoms.push(a);
                            continue;
                        }
                        let child = child_text_ctx(cx, idx, &tag, tc);
                        element_boundary(cx, tc, atoms, &el.node);
                        collect_inline(cx, &el.node.children, &child, Some(idx), atoms, floats);
                    }
                }
            }
        }
    }
}

pub(super) fn replaced_atom(cx: &mut Cx, el_idx: usize, tag: &str, tc: &TextCtx) -> InlineAtom {
    if cx.rich.is_some() {
        return controls::rich_replaced_atom(cx, el_idx, tag, tc);
    }
    let doc = cx.doc;
    let scale = tc.scale;
    let Some(el) = doc.elements.get(el_idx) else {
        return InlineAtom::Replaced(ReplacedBox {
            w: 0,
            h: 0,
            kind: ReplacedKind::Image,
            style: ReplacedStyle::default(),
            el_idx: None,
            rich: None,
            path: tc.chain.clone(),
        });
    };
    let box_h = GLYPH_HEIGHT_UNITS * scale + LINE_GAP;
    // Resolved once (cascade + this element's own inline style — see `resolve_style`), reused
    // for both geometry (img's width/height) and paint (background/border-color/color/
    // border-radius on any replaced kind) — see `ReplacedStyle`. This is the same
    // one-off carve-out `img` already had for its own `style` attribute, extended to the full
    // cascade so a `<style>button{background:...}</style>` rule reaches a `<button>` too.
    let (own_style, _) = super::style::resolve_layout_style(doc, el_idx, &cx.sheet, &tc.inh.vars);
    let rstyle = ReplacedStyle::from_box_style(&own_style);
    let mk = |w: i64, h: i64, kind: ReplacedKind, style: ReplacedStyle| {
        InlineAtom::Replaced(ReplacedBox {
            w,
            h,
            kind,
            style,
            el_idx: Some(el_idx),
            rich: None,
            path: tc.chain.clone(),
        })
    };
    match tag {
        "input" | "select" | "textarea" => {
            let value = el.attr("value").unwrap_or("").to_string();
            let (w, h) = control_size(el, &own_style, tag, 140, box_h);
            mk(w, h, ReplacedKind::Input { value }, rstyle)
        }
        "button" => {
            let text = own_text(doc, el_idx);
            let (w, h) = control_size(el, &own_style, tag, text_width(&text, scale) + 8, box_h);
            mk(w, h, ReplacedKind::Button { text, scale }, rstyle)
        }
        "img" => {
            let w = own_style
                .width
                .or_else(|| el.attr("width").and_then(|v| v.parse().ok()));
            let h = own_style
                .height
                .or_else(|| el.attr("height").and_then(|v| v.parse().ok()));
            match (w, h) {
                (Some(w), Some(h)) if w > 0 && h > 0 => mk(w, h, ReplacedKind::Image, rstyle),
                // No declared size — an honest zero-box rather than an invented one. Still
                // carries `el_idx` (the element existed): a zero-size `ElementRect` is a real,
                // meaningful geometry answer ("this image has no target-size hit area at all"),
                // distinct from the element never appearing in the geometry map.
                _ => mk(0, 0, ReplacedKind::Image, ReplacedStyle::default()),
            }
        }
        _ => mk(0, 0, ReplacedKind::Image, ReplacedStyle::default()),
    }
}

/// Direct text children only (not recursive) — used for `<button>` labels,
/// which show their own text without walking into nested markup the way
/// `collect_inline` does for real inline flow.
pub(super) fn own_text(doc: &Document, el_idx: usize) -> String {
    let mut out = String::new();
    if let Some(el) = doc.elements.get(el_idx) {
        for child in &el.node.children {
            if let ChildRef::Text(idx) = child {
                if let Some(node) = doc.nodes.get(*idx) {
                    out.push_str(&node.node_value);
                    out.push(' ');
                }
            }
        }
    }
    split_doc_ws(&out).join(" ")
}

/// Greedy line-breaking over `atoms` within `content_w`, emitting `PaintOp`s
/// starting at `(x, y)`. Returns the total height consumed.
/// `geo`: accumulates [`ElementRect`]s for inline elements (via `Word`'s/`Replaced`'s owner) as a
/// side effect of placement — this is the only place word/replaced-box positions are actually
/// known, so it's also the only place their rects can be recorded.
pub(super) fn layout_inline_legacy(
    atoms: &[InlineAtom],
    x: i64,
    y: i64,
    content_w: i64,
    ops: &mut Vec<PaintOp>,
    geo: &mut HashMap<usize, ElementRect>,
) -> i64 {
    let breaks = soft_breaks(atoms, content_w);
    let lines: Vec<Vec<&InlineAtom>> = split_lines(atoms, &breaks)
        .into_iter()
        .map(|(idx, _)| idx.into_iter().map(|i| &atoms[i]).collect())
        .collect();

    let mut cy = y;
    let mut total = 0i64;
    for line in &lines {
        let mut line: Vec<&InlineAtom> = line.clone();
        while line.last().is_some_and(|a| hangs_at_line_end(a)) {
            line.pop();
        }
        if line.is_empty() {
            continue;
        }
        let line_h = line
            .iter()
            .map(|a| atom_size(a).1)
            .max()
            .unwrap_or(GLYPH_HEIGHT_UNITS * 2);
        let mut cx = x;
        for atom in &line {
            match atom {
                InlineAtom::Word(wd) => {
                    let w = text_width(&wd.s, wd.scale);
                    ops.push(PaintOp::Text {
                        x: cx,
                        y: cy,
                        s: wd.s.clone(),
                        scale: wd.scale,
                        ink: wd.ink,
                    });
                    if let Some(owner_idx) = wd.owner {
                        merge_rect(geo, owner_idx, cx, cy, w, line_h);
                    }
                    cx += w;
                }
                InlineAtom::Space { scale, .. } => cx += glyph_advance(*scale),
                InlineAtom::Replaced(r) => {
                    push_replaced_ops(r, cx, cy, ops);
                    if let Some(el_idx) = r.el_idx {
                        merge_rect(geo, el_idx, cx, cy, r.w, r.h);
                    }
                    cx += r.w;
                }
                InlineAtom::Break(_) | InlineAtom::Box(_) => {}
            }
        }
        let h = line_h + LINE_GAP;
        cy += h;
        total += h;
    }
    total
}

/// Whether `atom` is a space that collapses (its `white-space` collapses spaces).
fn is_collapsible_space(atom: &InlineAtom) -> bool {
    matches!(atom, InlineAtom::Space { path, .. } if algebra::ws_collapses(box_ws(path).code()))
}

/// Whether `atom` is a space that hangs past the end of its line (CSS Text 3 section 4.1.3):
/// `break-spaces` keeps its spaces as content, every other value hangs them.
pub(super) fn hangs_at_line_end(atom: &InlineAtom) -> bool {
    matches!(atom, InlineAtom::Space { .. })
        && atom_ws_code(atom).is_some_and(algebra::ws_end_spaces_hang)
}

/// The lines of `atoms`: the indices of each line's atoms, and the height of the forced break that
/// ends it (0 when a soft break or the end of the paragraph does). A line ends before each forced
/// break and before each soft break; a collapsible space that would open a line is dropped.
pub(super) fn split_lines(atoms: &[InlineAtom], breaks: &[bool]) -> Vec<(Vec<usize>, i64)> {
    let mut lines: Vec<(Vec<usize>, i64)> = vec![(Vec::new(), 0)];
    for (ai, atom) in atoms.iter().enumerate() {
        if let InlineAtom::Break(h) = atom {
            if let Some(l) = lines.last_mut() {
                l.1 = *h;
            }
            lines.push((Vec::new(), 0));
            continue;
        }
        if breaks[ai] && lines.last().is_some_and(|l| !l.0.is_empty()) {
            lines.push((Vec::new(), 0));
        }
        if is_collapsible_space(atom) && lines.last().is_some_and(|l| l.0.is_empty()) {
            continue;
        }
        if let Some(l) = lines.last_mut() {
            l.0.push(ai);
        }
    }
    lines
}

/// The `white-space` of the box an atom sits in, as the kernels' code.
fn atom_ws_code(atom: &InlineAtom) -> Option<u8> {
    let chain = match atom {
        InlineAtom::Word(w) => &w.path,
        InlineAtom::Space { path, .. } => path,
        InlineAtom::Replaced(r) => &r.path,
        InlineAtom::Box(b) => &b.path,
        InlineAtom::Break(_) => return None,
    };
    Some(box_ws(chain).code())
}

/// The boxes of an atom, for the opportunity governed by two atoms' common box. `None` for a
/// forced break.
fn atom_path(atom: &InlineAtom) -> Option<&BoxChain> {
    match atom {
        InlineAtom::Word(w) => Some(&w.path),
        InlineAtom::Space { path, .. } => Some(path),
        InlineAtom::Replaced(r) => Some(&r.path),
        InlineAtom::Box(b) => Some(&b.path),
        InlineAtom::Break(_) => None,
    }
}

/// The soft break decisions of `atoms` (the atoms of one block, in logical order) on lines `avail`
/// wide (never below zero). Entry `i` is true where a new line starts before atom `i`. Forced
/// breaks sit between the runs that are decided separately, and are never true themselves.
///
/// Each atom gets an opportunity before it and a hang flag. A space has no opportunity before it
/// (UAX #14 LB7) and hangs unless its `white-space` is `break-spaces`. Otherwise UAX #14 decides
/// whether a break is allowed at the atom's start, and the `white-space` of the box that governs
/// it decides whether a soft wrap happens there: the box of the space before it, after a space,
/// else the innermost box holding both atoms (CSS Text 3 section 5.1). Segment widths come from
/// the right-to-left scan of `line_seg_step`, the decisions from the left-to-right one of
/// `line_break_before` and `line_advance` (first fit).
pub(super) fn soft_breaks(atoms: &[InlineAtom], avail: i64) -> Vec<bool> {
    let avail = avail.max(0) as u64;
    let mut out = vec![false; atoms.len()];
    let mut start = 0;
    while start < atoms.len() {
        if matches!(atoms[start], InlineAtom::Break(_)) {
            start += 1;
            continue;
        }
        let end = atoms[start..]
            .iter()
            .position(|a| matches!(a, InlineAtom::Break(_)))
            .map_or(atoms.len(), |p| start + p);
        run_breaks(&atoms[start..end], avail, &mut out[start..end]);
        start = end;
    }
    out
}

/// [`soft_breaks`] for one run of atoms with no forced break in it.
fn run_breaks(run: &[InlineAtom], avail: u64, out: &mut [bool]) {
    let n = run.len();
    // The logical text of the run, for UAX #14: a space is U+0020, every atomic inline the
    // object replacement character, which UAX #14 breaks on both sides (LB20).
    let mut text = String::new();
    let mut starts = Vec::with_capacity(n);
    for atom in run {
        starts.push(text.len());
        match atom {
            InlineAtom::Word(w) => text.push_str(&w.s),
            InlineAtom::Space { .. } => text.push(' '),
            _ => text.push('\u{FFFC}'),
        }
    }
    let uax14 = linebreak::break_positions(&text);
    let mut opp = vec![false; n];
    let mut hang = vec![false; n];
    let mut width = vec![0u64; n];
    for i in 0..n {
        width[i] = atom_size(&run[i]).0.max(0) as u64;
        // A collapsible space that opens the line is removed, so it takes no room (see
        // `split_lines`).
        if i == 0 && is_collapsible_space(&run[0]) {
            width[0] = 0;
        }
        if let InlineAtom::Space { .. } = run[i] {
            hang[i] = algebra::ws_end_spaces_hang(atom_ws_code(&run[i]).unwrap_or(0));
        }
        if i > 0 {
            let (Some(left), Some(right)) = (atom_path(&run[i - 1]), atom_path(&run[i])) else {
                continue;
            };
            let after_space = matches!(run[i - 1], InlineAtom::Space { .. });
            // The box of the space governs the opportunity after it (CSS Text 3 section 5.1).
            let gov = if after_space {
                box_ws(left)
            } else {
                governing_ws(left, right)
            };
            // `break-spaces` has an opportunity after every preserved space, including between
            // two spaces, where UAX #14 (LB7) has none (CSS Text 3 section 3). Code 5 is
            // `break-spaces`.
            let break_after_space = after_space && gov.code() == 5;
            let at_opportunity = break_after_space || uax14.binary_search(&starts[i]).is_ok();
            opp[i] = algebra::soft_wrap(gov.code(), at_opportunity);
        }
    }
    // Right to left: the width of the segment that starts at each atom.
    let mut seg = vec![(0u64, false); n];
    for i in (0..n).rev() {
        let rest = if i + 1 < n && !opp[i + 1] {
            seg[i + 1]
        } else {
            (0, false)
        };
        seg[i] = algebra::line_seg_step(width[i], hang[i], rest.0, rest.1);
    }
    // Left to right: first fit.
    let mut line_empty = true;
    let mut line_w = 0u64;
    for i in 0..n {
        let broke = algebra::line_break_before(line_empty, opp[i], line_w, seg[i].0, avail);
        out[i] = broke;
        line_w = algebra::line_advance(broke, line_w, width[i]);
        line_empty = false;
    }
}

/// Rich-mode inline formatting: greedy wrap, baseline alignment, `text-align`, underline /
/// line-through rects. Blank lines made by `<br><br>` keep their height.
/// Ascent and descent of a line of rich atoms; the line box is their sum.
pub(super) fn line_metrics(line: &[Cow<InlineAtom>]) -> (i64, i64) {
    let mut asc = 0i64;
    let mut desc = 0i64;
    for a in line {
        let (a_asc, a_desc) = match a.as_ref() {
            InlineAtom::Word(w) => w.rt.map_or((0, 0), |r| (r.asc, r.desc)),
            InlineAtom::Space { rt, .. } => rt.map_or((0, 0), |r| (r.asc, r.desc)),
            InlineAtom::Replaced(r) => {
                let b = r.rich.as_ref().map_or(r.h, |rr| rr.base_off).clamp(0, r.h);
                (b, r.h - b)
            }
            InlineAtom::Box(b) => (b.base_off.clamp(0, b.h), b.h - b.base_off.clamp(0, b.h)),
            InlineAtom::Break(_) => (0, 0),
        };
        asc = asc.max(a_asc);
        desc = desc.max(a_desc);
    }
    (asc, desc)
}

/// Paints one line of rich atoms on the baseline `baseline`, laid from `left` across `width` and
/// aligned by `align`. Updates the line statistics (`max_line`, `last_baseline`).
pub(super) fn paint_rich_line(
    cx: &mut Cx,
    line: &[Cow<InlineAtom>],
    baseline: i64,
    left: i64,
    width: i64,
    align: Align,
) {
    cx.last_baseline = Some(baseline);
    cx.last_baseline = Some(baseline);
    let natural_w: i64 = line.iter().map(|a| atom_size(a.as_ref()).0).sum();
    cx.max_line = cx.max_line.max(natural_w);
    let off = match align {
        Align::Left => 0,
        Align::Center => ((width - natural_w) / 2).max(0),
        Align::Right => (width - natural_w).max(0),
    };
    let mut px = left + off;
    for atom in line {
        match atom.as_ref() {
            InlineAtom::Word(wd) => {
                let Some(rt) = wd.rt else { continue };
                let visible = !matches!(wd.ink, Ink::Rgba(_, 0));
                if visible {
                    cx.ops.push(PaintOp::Run {
                        x: px,
                        baseline: baseline - rt.shift,
                        w: rt.w,
                        s: wd.s.clone(),
                        px: rt.px,
                        face: rt.face,
                        ink: wd.ink,
                        letter_spacing: rt.ls,
                    });
                    push_decorations(&mut cx.ops, px, baseline - rt.shift, rt.w, &rt, wd.ink);
                }
                if let Some(owner_idx) = wd.owner {
                    merge_rect(
                        &mut cx.geo,
                        owner_idx,
                        px,
                        baseline - rt.shift - rt.asc,
                        rt.w,
                        rt.asc + rt.desc,
                    );
                }
                px += rt.w;
            }
            InlineAtom::Space { rt, ink, .. } => {
                if let Some(rt) = rt {
                    if rt.deco != 0 && !matches!(ink, Ink::Rgba(_, 0)) {
                        push_decorations(&mut cx.ops, px, baseline - rt.shift, rt.w, rt, *ink);
                    }
                    px += rt.w;
                }
            }
            InlineAtom::Replaced(r) => {
                let b = r.rich.as_ref().map_or(r.h, |rr| rr.base_off).clamp(0, r.h);
                let ry = baseline - b;
                controls::emit_replaced(cx, r, px, ry);
                cx.ext_add(px + r.w, ry + r.h);
                if let Some(el_idx) = r.el_idx {
                    merge_rect(&mut cx.geo, el_idx, px, ry, r.w, r.h);
                }
                px += r.w;
            }
            InlineAtom::Box(b) => {
                let by = baseline - b.base_off.clamp(0, b.h);
                for op in &b.ops {
                    let mut op = op.clone();
                    op.shift(px, by);
                    cx.ops.push(op);
                }
                for r in &b.rects {
                    merge_rect(&mut cx.geo, r.el_idx, r.x + px, r.y + by, r.w, r.h);
                }
                cx.ext_add(px + b.w, by + b.h);
                px += b.w;
            }
            InlineAtom::Break(_) => {}
        }
    }
}

pub(super) fn layout_inline_rich(
    cx: &mut Cx,
    atoms: &[InlineAtom],
    x: i64,
    y: i64,
    content_w: i64,
    inh: &Inh,
) -> i64 {
    let breaks = soft_breaks(atoms, content_w);
    let lines = split_lines(atoms, &breaks);
    let last_idx = lines.len().saturating_sub(1);
    // UAX #9 over the whole block: one paragraph, left-to-right base direction.
    let (para_text, ranges) = bidi::paragraph_text(atoms);
    let info = unicode_bidi::BidiInfo::new(&para_text, Some(unicode_bidi::Level::ltr()));
    let rtl = info.levels.iter().any(|l| algebra::bidi_is_rtl(l.number()));
    let mut cy = y;
    for (li, (line_idx, break_h)) in lines.iter().enumerate() {
        let mut line_idx: Vec<usize> = line_idx.clone();
        while line_idx
            .last()
            .is_some_and(|&ai| hangs_at_line_end(&atoms[ai]))
        {
            line_idx.pop();
        }
        if line_idx.is_empty() {
            // A blank line produced by a `<br>` (not the empty tail after the last break).
            if li != last_idx {
                cy += *break_h;
            }
            continue;
        }
        // The line's atoms in display order (bidi-reordered when the block has right-to-left text).
        let line: Vec<Cow<InlineAtom>> = match cx.rich {
            Some(env) if rtl => {
                bidi::visual_line(atoms, &para_text, &info, &ranges, &line_idx, env)
            }
            _ => line_idx
                .iter()
                .map(|&ai| Cow::Borrowed(&atoms[ai]))
                .collect(),
        };
        let (asc, desc) = line_metrics(&line);
        let baseline = cy + asc;
        paint_rich_line(cx, &line, baseline, x, content_w, inh.align);
        cy += asc + desc;
    }
    cy - y
}

/// Underline / overline / line-through rects for a run `w` wide at pen `x`.
pub(super) fn push_decorations(
    ops: &mut Vec<PaintOp>,
    x: i64,
    baseline: i64,
    w: i64,
    rt: &RunInfo,
    ink: Ink,
) {
    if rt.deco == 0 || w <= 0 {
        return;
    }
    let thick = (rt.px / 14).max(1);
    let mut rect = |y: i64| {
        ops.push(PaintOp::FillRect {
            x,
            y,
            w,
            h: thick,
            ink,
            radius: 0,
        });
    };
    if rt.deco & rich::DECO_UNDERLINE != 0 {
        rect(baseline + (rt.px / 8).max(1));
    }
    if rt.deco & rich::DECO_OVERLINE != 0 {
        rect(baseline - rt.asc);
    }
    if rt.deco & rich::DECO_LINE_THROUGH != 0 {
        rect(baseline - (rt.px * 3 / 10).max(1));
    }
}

pub(super) fn push_replaced_ops(r: &ReplacedBox, x: i64, y: i64, ops: &mut Vec<PaintOp>) {
    let bg = |default: Ink| r.style.bg.map(Ink::Custom).unwrap_or(default);
    let border = |default: Ink| r.style.border_color.map(Ink::Custom).unwrap_or(default);
    let text = |default: Ink| r.style.text_color.map(Ink::Custom).unwrap_or(default);
    let radius = r.style.radius;
    match &r.kind {
        ReplacedKind::Input { value } => {
            ops.push(PaintOp::FillRect {
                x,
                y,
                w: r.w,
                h: r.h,
                ink: bg(Ink::Paper),
                radius,
            });
            ops.push(PaintOp::StrokeRect {
                x,
                y,
                w: r.w,
                h: r.h,
                ink: border(Ink::ControlBorder),
                radius,
            });
            ops.push(PaintOp::Text {
                x: x + 4,
                y: y + 3,
                s: value.clone(),
                scale: 2,
                ink: text(Ink::Text),
            });
        }
        ReplacedKind::Button { text: label, scale } => {
            ops.push(PaintOp::FillRect {
                x,
                y,
                w: r.w,
                h: r.h,
                ink: bg(Ink::ControlFill),
                radius,
            });
            ops.push(PaintOp::StrokeRect {
                x,
                y,
                w: r.w,
                h: r.h,
                ink: border(Ink::ControlBorder),
                radius,
            });
            // Centered in the border box; for the intrinsic size (`text_width + 8` x
            // `7 * scale + 6`) this is exactly the historical (+4, +3) offset.
            let tw = text_width(label, *scale);
            ops.push(PaintOp::Text {
                x: x + ((r.w - tw) / 2).max(0),
                y: y + ((r.h - GLYPH_HEIGHT_UNITS * scale) / 2).max(0),
                s: label.clone(),
                scale: *scale,
                ink: text(Ink::Text),
            });
        }
        ReplacedKind::Image => {
            if r.w > 0 && r.h > 0 {
                ops.push(PaintOp::FillRect {
                    x,
                    y,
                    w: r.w,
                    h: r.h,
                    ink: bg(Ink::ControlFill),
                    radius,
                });
                ops.push(PaintOp::StrokeRect {
                    x,
                    y,
                    w: r.w,
                    h: r.h,
                    ink: border(Ink::ControlBorder),
                    radius,
                });
            }
        }
    }
}

/// Lay an `inline-block` out as a single atom: a trial layout measures its max-content width
/// (unless `width` is declared), then the final layout runs at that width. Everything is
/// produced relative to the margin-box origin and shifted into place when the line is placed.
pub(super) fn inline_block_atom(cx: &mut Cx, idx: usize, tc: &TextCtx) -> InlineAtom {
    let avail = cx.inline_w;
    let r = cx.resolve(idx, avail, &tc.inh);
    let (_, pr, _, pl) = r.style.padding.resolve((0, 0, 0, 0));
    let borders = r.rich.resolved_borders(r.own.ink());
    let (_, mr, _, ml) = r.style.margin.resolve((0, 0, 0, 0));
    let extra = pl + pr + borders[1].0 + borders[3].0 + ml + mr;
    let explicit = r.style.width.is_some();
    let inh = tc.inh.clone();
    let run = |cx: &mut Cx, w: i64| {
        let saved_ops = std::mem::take(&mut cx.ops);
        let saved_geo = std::mem::take(&mut cx.geo);
        let saved_max = std::mem::replace(&mut cx.max_line, 0);
        let saved_base = cx.last_baseline.take();
        let saved_w = cx.inline_w;
        cx.z_stack.push(Vec::new());
        cx.ext_stack.push((0, 0));
        let h = layout_block(cx, idx, 0, 0, w, &inh);
        cx.ext_stack.pop();
        let items = cx.z_stack.pop().unwrap_or_default();
        cx.splice_z(items, None);
        cx.inline_w = saved_w;
        let ops = std::mem::replace(&mut cx.ops, saved_ops);
        let geo = std::mem::replace(&mut cx.geo, saved_geo);
        let fit = std::mem::replace(&mut cx.max_line, saved_max);
        let base = std::mem::replace(&mut cx.last_baseline, saved_base);
        (ops, geo, h, base, fit)
    };
    let (mut ops, mut geo, mut h, mut base, fit) = run(cx, avail);
    if !explicit {
        let want = (fit + extra).min(avail).max(0);
        if want < avail {
            let again = run(cx, want);
            ops = again.0;
            geo = again.1;
            h = again.2;
            base = again.3;
        }
    }
    let mut rects: Vec<ElementRect> = geo.into_values().collect();
    rects.sort_by_key(|r| r.el_idx);
    let w = rects
        .iter()
        .find(|r| r.el_idx == idx)
        .map_or(0, |r| r.w + ml + mr);
    InlineAtom::Box(Box::new(BoxAtom {
        w,
        h,
        base_off: base.unwrap_or(h),
        ops,
        rects,
        path: tc.chain.clone(),
    }))
}
