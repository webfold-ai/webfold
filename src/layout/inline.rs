//! The inline formatting context: atoms, word wrap, baseline alignment and decorations.

use super::bidi;
use super::linebreak;
use super::*;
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

/// A tag boundary (element-to-element, text-to-element, element-to-text)
/// implies a word break in ordinary prose. See the module doc comment for why
/// this is needed (the DOM builder trims text nodes, discarding genuine
/// inter-tag whitespace) and its known trade-off.
pub(super) fn ensure_boundary_space(cx: &mut Cx, tc: &TextCtx, atoms: &mut Vec<InlineAtom>) {
    if std::mem::take(&mut cx.glue) {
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
                });
            }
        }
    }
}

/// The pieces a word of wrapping text is cut into: its UAX #14 break opportunities, so the line
/// breaker can wrap inside it. Text that does not wrap stays one piece.
fn wrap_pieces(ws: WhiteSpace, word: &str) -> Vec<&str> {
    if ws == WhiteSpace::NoWrap {
        vec![word]
    } else {
        linebreak::break_pieces(word)
    }
}

/// `owner`: see [`Word::owner`] — the innermost enclosing inline element's index, or `None`
/// for a block element's own direct text.
pub(super) fn push_text(
    cx: &mut Cx,
    text: &str,
    tc: &TextCtx,
    owner: Option<usize>,
    atoms: &mut Vec<InlineAtom>,
) {
    let Some(env) = cx.rich else {
        let words: Vec<&str> = text.split_whitespace().collect();
        if words.is_empty() {
            return;
        }
        ensure_boundary_space(cx, tc, atoms);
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
        })
    };
    match tc.inh.ws {
        WhiteSpace::Pre | WhiteSpace::PreWrap => {
            let expanded = t.replace('\t', "    ");
            for (i, line) in expanded.split('\n').enumerate() {
                if i > 0 {
                    atoms.push(tc.break_atom(cx));
                } else if !line.is_empty() {
                    ensure_boundary_space(cx, tc, atoms);
                }
                if tc.inh.ws == WhiteSpace::Pre {
                    if !line.is_empty() {
                        atoms.push(word(line));
                    }
                } else {
                    for (k, piece) in line.split(' ').enumerate() {
                        if k > 0 {
                            atoms.push(tc.space_atom(cx));
                        }
                        for sub in linebreak::break_pieces(piece) {
                            atoms.push(word(sub));
                        }
                    }
                }
            }
        }
        _ => {
            let words: Vec<&str> = t.split_whitespace().collect();
            if words.is_empty() {
                return;
            }
            ensure_boundary_space(cx, tc, atoms);
            for (i, w) in words.iter().enumerate() {
                if i > 0 {
                    atoms.push(tc.space_atom(cx));
                }
                for piece in wrap_pieces(tc.inh.ws, w) {
                    atoms.push(word(piece));
                }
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
        }
    } else {
        TextCtx {
            inh: tc.inh.clone(),
            ink: if tag == "a" { Ink::Link } else { tc.ink },
            scale: tc.scale,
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
) {
    let doc = cx.doc;
    for cref in children {
        match *cref {
            ChildRef::Text(idx) => {
                if let Some(node) = doc.nodes.get(idx) {
                    push_text(cx, &node.node_value, tc, owner, atoms);
                }
            }
            ChildRef::Element(idx) => {
                let Some(el) = doc.elements.get(idx) else {
                    continue;
                };
                let tag = el.tag_name.to_ascii_lowercase();
                let disp = cx.display_of(idx, &tag, cx.inline_w, &tc.inh);
                match disp {
                    Display::None => {}
                    Display::Replaced => {
                        ensure_boundary_space(cx, tc, atoms);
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
                            ensure_boundary_space(cx, tc, atoms);
                            let a = inline_block_atom(cx, idx, tc);
                            atoms.push(a);
                            continue;
                        }
                        let child = child_text_ctx(cx, idx, &tag, tc);
                        let glued = matches!(tag.as_str(), "sub" | "sup");
                        if glued {
                            cx.glue = false;
                        } else {
                            ensure_boundary_space(cx, tc, atoms);
                        }
                        collect_inline(cx, &el.node.children, &child, Some(idx), atoms);
                        cx.glue = glued;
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
        });
    };
    let box_h = GLYPH_HEIGHT_UNITS * scale + LINE_GAP;
    // Resolved once (cascade + this element's own inline style — see `resolve_style`), reused
    // for both geometry (img's width/height) and paint (background/border-color/color/
    // border-radius on any replaced kind) — see `ReplacedStyle`. This is the same
    // one-off carve-out `img` already had for its own `style` attribute, extended to the full
    // cascade so a `<style>button{background:...}</style>` rule reaches a `<button>` too.
    let own_style = resolve_style(doc, el_idx, &cx.sheet);
    let rstyle = ReplacedStyle::from_box_style(&own_style);
    let mk = |w: i64, h: i64, kind: ReplacedKind, style: ReplacedStyle| {
        InlineAtom::Replaced(ReplacedBox {
            w,
            h,
            kind,
            style,
            el_idx: Some(el_idx),
            rich: None,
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
    out.split_whitespace().collect::<Vec<_>>().join(" ")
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
    let mut lines: Vec<Vec<&InlineAtom>> = vec![Vec::new()];
    let mut line_w = 0i64;
    for atom in atoms {
        if let InlineAtom::Break(_) = atom {
            lines.push(Vec::new());
            line_w = 0;
            continue;
        }
        let (aw, _) = atom_size(atom);
        let is_space = matches!(atom, InlineAtom::Space { .. });
        let cur_empty = lines.last().is_none_or(|l| l.is_empty());
        if cur_empty && is_space {
            continue; // no leading space on a fresh line
        }
        if line_w + aw > content_w.max(1) && !cur_empty {
            lines.push(Vec::new());
            line_w = 0;
            if is_space {
                continue; // no leading space on the new line either
            }
        }
        if let Some(l) = lines.last_mut() {
            l.push(atom);
        }
        line_w += aw;
    }

    let mut cy = y;
    let mut total = 0i64;
    for line in &lines {
        let mut line: Vec<&InlineAtom> = line.clone();
        while matches!(line.last(), Some(InlineAtom::Space { .. })) {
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

/// Rich-mode inline formatting: greedy wrap, baseline alignment, `text-align`, underline /
/// line-through rects. Blank lines made by `<br><br>` keep their height.
pub(super) fn layout_inline_rich(
    cx: &mut Cx,
    atoms: &[InlineAtom],
    x: i64,
    y: i64,
    content_w: i64,
    inh: &Inh,
) -> i64 {
    let nowrap = inh.ws == WhiteSpace::NoWrap || inh.ws == WhiteSpace::Pre;
    let mut lines: Vec<(Vec<usize>, i64)> = vec![(Vec::new(), 0)];
    let mut line_w = 0i64;
    for (ai, atom) in atoms.iter().enumerate() {
        if let InlineAtom::Break(h) = atom {
            if let Some(l) = lines.last_mut() {
                l.1 = *h;
            }
            lines.push((Vec::new(), 0));
            line_w = 0;
            continue;
        }
        let (aw, _) = atom_size(atom);
        let is_space = matches!(atom, InlineAtom::Space { .. });
        let cur_empty = lines.last().is_none_or(|l| l.0.is_empty());
        if cur_empty && is_space && inh.ws != WhiteSpace::PreWrap {
            continue;
        }
        if !nowrap && line_w + aw > content_w.max(1) && !cur_empty {
            lines.push((Vec::new(), 0));
            line_w = 0;
            if is_space {
                continue;
            }
        }
        if let Some(l) = lines.last_mut() {
            l.0.push(ai);
        }
        line_w += aw;
    }
    let last_idx = lines.len().saturating_sub(1);
    // UAX #9 over the whole block: one paragraph, left-to-right base direction.
    let (para_text, ranges) = bidi::paragraph_text(atoms);
    let info = unicode_bidi::BidiInfo::new(&para_text, Some(unicode_bidi::Level::ltr()));
    let rtl = info.has_rtl();
    let mut cy = y;
    for (li, (line_idx, break_h)) in lines.iter().enumerate() {
        let mut line_idx: Vec<usize> = line_idx.clone();
        while matches!(
            line_idx.last().map(|&ai| &atoms[ai]),
            Some(InlineAtom::Space { .. })
        ) {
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
        let mut asc = 0i64;
        let mut desc = 0i64;
        for a in &line {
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
        let baseline = cy + asc;
        cx.last_baseline = Some(baseline);
        let natural_w: i64 = line.iter().map(|a| atom_size(a.as_ref()).0).sum();
        cx.max_line = cx.max_line.max(natural_w);
        let off = match inh.align {
            Align::Left => 0,
            Align::Center => ((content_w - natural_w) / 2).max(0),
            Align::Right => (content_w - natural_w).max(0),
        };
        let mut px = x + off;
        for atom in &line {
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
    }))
}
