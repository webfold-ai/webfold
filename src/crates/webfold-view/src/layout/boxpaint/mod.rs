//! Box decoration and list-marker paint ops, split out of `layout.rs` (file-length gate).

use super::*;

pub(super) fn box_radius(style: &BoxStyle, rich: &RichStyle, bw: i64, bh: i64) -> i64 {
    let r = match rich.radius_pct {
        Some(p) => ((bw.min(bh)) as f32 * p).round() as i64,
        None => style.border_radius,
    };
    r.clamp(0, bw.min(bh).max(0) / 2)
}

/// Shadows, background colour and background layers for a box, bottom-most first.
pub(super) fn box_background_ops(
    cx: &Cx,
    rs: &Resolved,
    el_idx: usize,
    (x, y, w, h): (i64, i64, i64, i64),
    radius: i64,
    (pl, pt, pr, pb): (i64, i64, i64, i64),
    (bl, bt, br, bb): (i64, i64, i64, i64),
) -> Vec<PaintOp> {
    let mut ops = Vec::new();
    let rich = &rs.rich;
    let current = rs.own.color;
    let shadow_ink = |s: &ShadowSpec| {
        let (c, a) = s.color.unwrap_or(current);
        if a == 255 {
            Ink::Custom(c)
        } else {
            Ink::Rgba(c, a)
        }
    };
    for s in rich.shadows.iter().rev().filter(|s| !s.inset) {
        ops.push(PaintOp::Shadow {
            x,
            y,
            w,
            h,
            radius,
            dx: s.dx,
            dy: s.dy,
            blur: s.blur,
            spread: s.spread,
            ink: shadow_ink(s),
            inset: false,
        });
    }
    if let Some(bg) = rs.style.background {
        if cx.propagate_el != Some(el_idx) {
            let a = rich.bg_alpha.unwrap_or(255);
            if a > 0 {
                ops.push(PaintOp::FillRect {
                    x,
                    y,
                    w,
                    h,
                    ink: if a == 255 {
                        Ink::Custom(bg)
                    } else {
                        Ink::Rgba(bg, a)
                    },
                    radius,
                });
            }
        }
    }
    let origin = (x + bl, y + bt, (w - bl - br).max(0), (h - bt - bb).max(0));
    let _ = (pl, pt, pr, pb);
    for layer in rich.bg_layers().into_iter().rev() {
        match layer.image {
            BgImage::Gradient(g) => ops.push(PaintOp::Gradient {
                x,
                y,
                w,
                h,
                radius,
                gradient: g,
            }),
            BgImage::Url(u) => {
                let src = resolve_url(&cx.doc.base_uri, &u);
                let intr = cx
                    .rich
                    .and_then(|e| e.images.intrinsic_size(&src))
                    .map(|(a, b)| (a as f32, b as f32));
                let (ow, oh) = (origin.2 as f32, origin.3 as f32);
                let (iw, ih) = intr.unwrap_or((ow, oh));
                let (tw, th) = bg_tile_size(layer.size, (iw, ih), (ow, oh));
                let tx = origin.0 as f32 + (ow - tw) * layer.pos.0.frac + layer.pos.0.px;
                let ty = origin.1 as f32 + (oh - th) * layer.pos.1.frac + layer.pos.1.px;
                ops.push(PaintOp::Image {
                    x,
                    y,
                    w,
                    h,
                    radius,
                    src,
                    tile: (
                        tx.round() as i64,
                        ty.round() as i64,
                        (tw.round() as i64).max(1),
                        (th.round() as i64).max(1),
                    ),
                    repeat_x: layer.repeat.0,
                    repeat_y: layer.repeat.1,
                    alt: false,
                });
            }
        }
    }
    for s in rich.shadows.iter().rev().filter(|s| s.inset) {
        ops.push(PaintOp::Shadow {
            x: x + bl,
            y: y + bt,
            w: (w - bl - br).max(0),
            h: (h - bt - bb).max(0),
            radius: (radius - bl.max(bt)).max(0),
            dx: s.dx,
            dy: s.dy,
            blur: s.blur,
            spread: s.spread,
            ink: shadow_ink(s),
            inset: true,
        });
    }
    ops
}

/// `(width, height)` of one background tile in px.
pub(super) fn bg_tile_size(size: BgSize, (iw, ih): (f32, f32), (ow, oh): (f32, f32)) -> (f32, f32) {
    let ratio = if ih > 0.0 { iw / ih } else { 1.0 };
    match size {
        BgSize::Auto => (iw, ih),
        BgSize::Cover => {
            let s = (ow / iw.max(1.0)).max(oh / ih.max(1.0));
            (iw * s, ih * s)
        }
        BgSize::Contain => {
            let s = (ow / iw.max(1.0)).min(oh / ih.max(1.0));
            (iw * s, ih * s)
        }
        BgSize::Dims(w, h) => {
            let res = |l: Len, base: f32| match l {
                Len::Px(p) => p,
                Len::Pct(p) => base * p / 100.0,
            };
            match (w, h) {
                (Some(w), Some(h)) => (res(w, ow), res(h, oh)),
                (Some(w), None) => {
                    let tw = res(w, ow);
                    (tw, if ratio > 0.0 { tw / ratio } else { ih })
                }
                (None, Some(h)) => {
                    let th = res(h, oh);
                    (th * ratio, th)
                }
                (None, None) => (iw, ih),
            }
        }
    }
}

/// Marker (bullet / number) paint ops for an `li`.
pub(super) fn list_marker_ops(
    cx: &Cx,
    rs: &Resolved,
    content_x: i64,
    content_y: i64,
    n: Option<(bool, i64)>,
) -> Vec<PaintOp> {
    let Some(env) = cx.rich else {
        return Vec::new();
    };
    if rs.own.hidden {
        return Vec::new();
    }
    let kind = match (n, rs.rich.list_style.unwrap_or(rs.own.list)) {
        (_, ListStyle::None) => return Vec::new(),
        (_, k) => k,
    };
    let ink = rs.own.ink();
    let rt = measure_run(env, &rs.own, " ");
    let px = rt.px;
    let baseline = content_y + rt.asc;
    let value = n.map_or(1, |(_, v)| v);
    let size = ((px as f32 * 0.3).round() as i64).max(4);
    let cxm = content_x - ((px as f32 * 0.75).round() as i64);
    let cym = baseline - (px as f32 * 0.33).round() as i64;
    match kind {
        ListStyle::Disc => vec![PaintOp::FillRect {
            x: cxm - size / 2,
            y: cym - size / 2,
            w: size,
            h: size,
            ink,
            radius: size / 2,
        }],
        ListStyle::Circle => vec![PaintOp::StrokeRect {
            x: cxm - size / 2,
            y: cym - size / 2,
            w: size,
            h: size,
            ink,
            radius: size / 2,
        }],
        ListStyle::Square => vec![PaintOp::FillRect {
            x: cxm - size / 2,
            y: cym - size / 2,
            w: size,
            h: size,
            ink,
            radius: 0,
        }],
        ListStyle::None => Vec::new(),
        other => {
            let label = match other {
                ListStyle::Decimal => format!("{value}."),
                ListStyle::LowerAlpha => format!("{}.", alpha_marker(value, false)),
                ListStyle::UpperAlpha => format!("{}.", alpha_marker(value, true)),
                ListStyle::LowerRoman => format!("{}.", roman_marker(value, false)),
                _ => format!("{}.", roman_marker(value, true)),
            };
            let run = measure_run(env, &rs.own, &label);
            vec![PaintOp::Run {
                x: content_x - run.w - (px as f32 * 0.4).round() as i64,
                baseline,
                w: run.w,
                s: label,
                px: run.px,
                face: run.face,
                ink,
                letter_spacing: run.ls,
            }]
        }
    }
}
