//! Rich-mode replaced elements: form controls, images and media placeholders.
//!
//! Controls are laid out as ordinary boxes (padding + border + background resolved through the
//! same UA-then-author pipeline as every other element, so `style="border-radius:8px"` or a
//! `<style>` rule reaches them) around deterministic inner content: value / placeholder text,
//! a checkmark, a radio dot, a select chevron. Nothing here reads fonts, clocks or the host.

use super::ops::{BorderStyle, Color, Ink, PaintOp};
use super::rich::ObjectFit;
use super::text::{measure_run, Inh, RunInfo};
use super::{
    box_background_ops, box_radius, control_size_with, resolve_url, BoxChain, Cx, Display,
    InlineAtom, ReplacedBox, ReplacedKind, ReplacedStyle, Resolved, TextCtx,
};
use std::rc::Rc;

#[derive(Debug, Clone)]
pub(super) enum RichKind {
    /// Text-like input: the shown string, whether it is the placeholder, and whether an
    /// `autofocus` caret should follow it.
    Text {
        shown: String,
        placeholder: bool,
        caret: bool,
    },
    Check {
        checked: bool,
    },
    Radio {
        checked: bool,
    },
    Range {
        frac: f32,
    },
    Button {
        label: String,
    },
    Select {
        label: String,
    },
    TextArea {
        lines: Vec<String>,
        placeholder: bool,
    },
    Image {
        src: Option<String>,
        intrinsic: Option<(u32, u32)>,
        fit: ObjectFit,
    },
    /// `<video>`, `<canvas>`, `<iframe>`, ...: a labelled grey box.
    Media {
        label: String,
    },
    #[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
    Nothing,
}

#[derive(Debug, Clone)]
pub(super) struct RichReplaced {
    pub res: Rc<Resolved>,
    pub kind: RichKind,
    /// Distance from the top of the border box to the text baseline.
    pub base_off: i64,
    pub run: RunInfo,
    pub borders: [(i64, BorderStyle, Ink); 4],
    pub pad: (i64, i64, i64, i64),
    pub disabled: bool,
}

fn zero_atom(el_idx: usize, path: &BoxChain) -> InlineAtom {
    InlineAtom::Replaced(ReplacedBox {
        w: 0,
        h: 0,
        kind: ReplacedKind::Image,
        style: ReplacedStyle::default(),
        el_idx: Some(el_idx),
        rich: None,
        path: path.clone(),
    })
}

fn attr_i64(el: &crate::dom::Element, name: &str) -> Option<i64> {
    el.attr(name)
        .and_then(|v| v.trim().parse::<i64>().ok())
        .filter(|v| *v > 0)
}

/// Build the inline atom for a replaced element in rich mode.
pub(super) fn rich_replaced_atom(
    cx: &mut Cx,
    el_idx: usize,
    tag: &str,
    tc: &TextCtx,
) -> InlineAtom {
    let Some(env) = cx.rich else {
        return zero_atom(el_idx, &tc.chain);
    };
    let doc = cx.doc;
    let Some(el) = doc.elements.get(el_idx) else {
        return zero_atom(el_idx, &tc.chain);
    };
    let res = cx.resolve(el_idx, cx.inline_w, &tc.inh);
    if res.display == Display::None {
        return zero_atom(el_idx, &tc.chain);
    }
    let own: &Inh = &res.own;
    let run = measure_run(env, own, " ");
    let line_h = run.asc + run.desc;
    let ty = el
        .attr("type")
        .map(str::to_ascii_lowercase)
        .unwrap_or_else(|| "text".to_string());
    let disabled = el.attr("disabled").is_some();
    let pad = res.style.padding.resolve((0, 0, 0, 0));
    let borders = res.rich.resolved_borders(own.ink());
    let (pt, pr, pb, pl) = pad;
    let extra_w = pl + pr + borders[1].0 + borders[3].0;
    let extra_h = pt + pb + borders[0].0 + borders[2].0;
    let text_of = |s: &str| measure_run(env, own, s).w;

    // (intrinsic border-box w, h, kind, baseline offset)
    let (iw, ih, kind, base): (i64, i64, RichKind, i64);
    match tag {
        "input" => match ty.as_str() {
            "hidden" => return zero_atom(el_idx, &tc.chain),
            "checkbox" | "radio" => {
                let checked = el.attr("checked").is_some();
                iw = 13;
                ih = 13;
                kind = if ty == "radio" {
                    RichKind::Radio { checked }
                } else {
                    RichKind::Check { checked }
                };
                base = 13;
            }
            "submit" | "reset" | "button" => {
                let label =
                    el.attr("value")
                        .map(str::to_string)
                        .unwrap_or_else(|| match ty.as_str() {
                            "submit" => "Submit".to_string(),
                            "reset" => "Reset".to_string(),
                            _ => String::new(),
                        });
                iw = text_of(&label) + extra_w;
                ih = line_h + extra_h;
                base = borders[0].0 + pt + run.asc;
                kind = RichKind::Button { label };
            }
            "image" => {
                let src = el.attr("src").map(|s| resolve_url(&doc.base_uri, s));
                let intr = src.as_deref().and_then(|u| env.images.intrinsic_size(u));
                let (w, h) = intr.map_or((0, 0), |(a, b)| (a as i64, b as i64));
                iw = w + extra_w;
                ih = h + extra_h;
                base = ih;
                kind = RichKind::Image {
                    src,
                    intrinsic: intr,
                    fit: res.rich.object_fit,
                };
            }
            "range" => {
                let min = el
                    .attr("min")
                    .and_then(|v| v.parse::<f32>().ok())
                    .unwrap_or(0.0);
                let max = el
                    .attr("max")
                    .and_then(|v| v.parse::<f32>().ok())
                    .unwrap_or(100.0);
                let val = el
                    .attr("value")
                    .and_then(|v| v.parse::<f32>().ok())
                    .unwrap_or((min + max) / 2.0);
                let frac = if max > min {
                    ((val - min) / (max - min)).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                iw = 129;
                ih = 16;
                base = 16;
                kind = RichKind::Range { frac };
            }
            _ => {
                let value = el.attr("value").unwrap_or("");
                let (shown, placeholder) = if value.is_empty() {
                    (el.attr("placeholder").unwrap_or("").to_string(), true)
                } else if ty == "password" {
                    ("\u{2022}".repeat(value.chars().count()), false)
                } else {
                    (value.to_string(), false)
                };
                let cols = attr_i64(el, "size").unwrap_or(20);
                iw = (cols * 7 + 13).max(30) + extra_w - 10;
                ih = line_h + extra_h;
                base = borders[0].0 + pt + run.asc;
                kind = RichKind::Text {
                    caret: cx_caret(cx, el),
                    shown,
                    placeholder,
                };
            }
        },
        "button" => {
            let text = doc.inner_text(el_idx);
            let label = super::inline::split_doc_ws(&text).join(" ");
            iw = text_of(&label) + extra_w;
            ih = line_h + extra_h;
            base = borders[0].0 + pt + run.asc;
            kind = RichKind::Button { label };
        }
        "select" => {
            let mut options: Vec<(String, bool)> = Vec::new();
            doc.walk_children(el_idx, &mut |i, e| {
                if e.tag_name.eq_ignore_ascii_case("option") {
                    let text = doc.inner_text(i);
                    let t = super::inline::split_doc_ws(&text).join(" ");
                    options.push((t, e.attr("selected").is_some()));
                }
            });
            let label = options
                .iter()
                .find(|(_, s)| *s)
                .or_else(|| options.first())
                .map(|(t, _)| t.clone())
                .unwrap_or_default();
            let widest = options.iter().map(|(t, _)| text_of(t)).max().unwrap_or(0);
            iw = (widest + extra_w + 20).max(40);
            ih = line_h + extra_h;
            base = borders[0].0 + pt + run.asc;
            kind = RichKind::Select { label };
        }
        "textarea" => {
            let raw = doc.inner_text(el_idx);
            let (text, placeholder) = if raw.trim().is_empty() {
                (el.attr("placeholder").unwrap_or("").to_string(), true)
            } else {
                (raw, false)
            };
            let cols = attr_i64(el, "cols").unwrap_or(20);
            let rows = attr_i64(el, "rows").unwrap_or(2);
            iw = cols * 7 + 15 + extra_w;
            ih = rows * line_h + extra_h;
            base = borders[0].0 + pt + run.asc;
            let lines: Vec<String> = text.lines().map(str::to_string).collect();
            kind = RichKind::TextArea { lines, placeholder };
        }
        "img" => {
            let src = el.attr("src").map(|s| resolve_url(&doc.base_uri, s));
            let intr = src.as_deref().and_then(|u| env.images.intrinsic_size(u));
            let dw = res.style.width.or_else(|| attr_i64(el, "width"));
            let dh = res.style.height.or_else(|| attr_i64(el, "height"));
            let (w, h) = match (dw, dh, intr) {
                (Some(w), Some(h), _) => (w, h),
                (Some(w), None, Some((a, b))) if a > 0 => {
                    (w, (w * b as i64 + a as i64 / 2) / a as i64)
                }
                (None, Some(h), Some((a, b))) if b > 0 => {
                    ((h * a as i64 + b as i64 / 2) / b as i64, h)
                }
                (Some(w), None, _) => (w, 0),
                (None, Some(h), _) => (0, h),
                (None, None, Some((a, b))) => (a as i64, b as i64),
                (None, None, None) => (0, 0),
            };
            iw = w + extra_w;
            ih = h + extra_h;
            base = ih;
            kind = RichKind::Image {
                src,
                intrinsic: intr,
                fit: res.rich.object_fit,
            };
        }
        "svg" => {
            let w = attr_i64(el, "width").or(res.style.width).unwrap_or(300);
            let h = attr_i64(el, "height").or(res.style.height).unwrap_or(150);
            let markup = doc.outer_html(el_idx);
            let markup = if markup.contains("xmlns") {
                markup
            } else {
                markup.replacen("<svg", "<svg xmlns=\"http://www.w3.org/2000/svg\"", 1)
            };
            iw = w + extra_w;
            ih = h + extra_h;
            base = ih;
            kind = RichKind::Image {
                src: Some(format!("data:image/svg+xml;utf8,{markup}")),
                intrinsic: Some((w as u32, h as u32)),
                fit: ObjectFit::Fill,
            };
        }
        other => {
            let (dw, dh) = if other == "audio" {
                (300, 54)
            } else {
                (300, 150)
            };
            iw = dw + extra_w;
            ih = dh + extra_h;
            base = ih;
            kind = RichKind::Media {
                label: other.to_string(),
            };
        }
    }
    // Declared sizes (width/height/min-/max-, box-sizing, `<input type=image>` attributes).
    let (w, h) = if matches!(kind, RichKind::Check { .. } | RichKind::Radio { .. }) {
        // Checkboxes/radios have a fixed intrinsic box; only an explicit CSS size changes it.
        control_size_with(el, &res.style, tag, (0, 0), iw, ih)
    } else if matches!(kind, RichKind::Image { .. }) && !matches!(tag, "input") {
        // `<img>`: a declared size is already folded into the intrinsic one above.
        control_size_with(
            el,
            &super::BoxStyle::default(),
            tag,
            (extra_w, extra_h),
            iw,
            ih,
        )
    } else {
        control_size_with(el, &res.style, tag, (extra_w, extra_h), iw, ih)
    };
    let base_off = base.clamp(0, h.max(0));
    InlineAtom::Replaced(ReplacedBox {
        w,
        h,
        kind: ReplacedKind::Image,
        style: ReplacedStyle::default(),
        el_idx: Some(el_idx),
        path: tc.chain.clone(),
        rich: Some(RichReplaced {
            res,
            kind,
            base_off,
            run,
            borders,
            pad,
            disabled,
        }),
    })
}

fn cx_caret(cx: &Cx, el: &crate::dom::Element) -> bool {
    cx.rich.is_some_and(|e| e.caret) && el.attr("autofocus").is_some()
}

fn ink_rgb(r: u8, g: u8, b: u8) -> Ink {
    Ink::Custom(Color(r, g, b))
}

/// Paint a replaced box at `(x, y)` (its border-box top-left).
pub(super) fn emit_replaced(cx: &mut Cx, r: &ReplacedBox, x: i64, y: i64) {
    let Some(rr) = r.rich.as_ref() else {
        super::push_replaced_ops(r, x, y, &mut cx.ops);
        return;
    };
    if r.w <= 0 || r.h <= 0 || rr.res.own.hidden {
        return;
    }
    let env = match cx.rich {
        Some(e) => e,
        None => return,
    };
    let res = &rr.res;
    let (pt, pr, pb, pl) = rr.pad;
    let (bt, br, bb, bl) = (
        rr.borders[0].0,
        rr.borders[1].0,
        rr.borders[2].0,
        rr.borders[3].0,
    );
    let ink = if rr.disabled {
        ink_rgb(109, 109, 109)
    } else {
        res.own.ink()
    };
    let (cxl, cyt) = (x + bl + pl, y + bt + pt);
    let (cw, ch) = (
        (r.w - bl - br - pl - pr).max(0),
        (r.h - bt - bb - pt - pb).max(0),
    );
    let radius = box_radius(&res.style, &res.rich, r.w, r.h);
    let has_box = !matches!(
        rr.kind,
        RichKind::Check { .. }
            | RichKind::Radio { .. }
            | RichKind::Range { .. }
            | RichKind::Nothing
    );
    if has_box {
        let mut ops = box_background_ops(
            cx,
            res,
            usize::MAX,
            (x, y, r.w, r.h),
            radius,
            rr.pad,
            (bl, bt, br, bb),
        );
        if rr.disabled && res.style.background.is_none() {
            ops.insert(
                0,
                PaintOp::FillRect {
                    x,
                    y,
                    w: r.w,
                    h: r.h,
                    ink: ink_rgb(239, 239, 239),
                    radius,
                },
            );
        }
        cx.ops.extend(ops);
        if rr.borders.iter().any(|b| b.0 > 0) {
            cx.ops.push(PaintOp::Border {
                x,
                y,
                w: r.w,
                h: r.h,
                radius,
                widths: [bt, br, bb, bl],
                colors: [
                    rr.borders[0].2,
                    rr.borders[1].2,
                    rr.borders[2].2,
                    rr.borders[3].2,
                ],
                styles: [
                    rr.borders[0].1,
                    rr.borders[1].1,
                    rr.borders[2].1,
                    rr.borders[3].1,
                ],
            });
        }
        let focused = r.el_idx.is_some() && super::style::focused_element() == r.el_idx;
        if let Some(op) =
            super::outline_op(&res.rich, &res.style, &res.own, focused, (x, y, r.w, r.h))
        {
            cx.outlined.extend(r.el_idx);
            cx.ops.push(op);
        }
    }
    let run = rr.run;
    let baseline = cyt + run.asc;
    let text_op = |s: &str, tx: i64, base: i64, ink: Ink| {
        let m = measure_run(env, &res.own, s);
        PaintOp::Run {
            x: tx,
            baseline: base,
            w: m.w,
            s: s.to_string(),
            px: m.px,
            face: m.face,
            ink,
            letter_spacing: m.ls,
        }
    };
    let clip = |cx: &mut Cx| {
        cx.ops.push(PaintOp::PushClip {
            x: cxl,
            y: cyt,
            w: cw,
            h: ch,
            radius: 0,
        });
    };
    match &rr.kind {
        RichKind::Text {
            shown,
            placeholder,
            caret,
        } => {
            let col = if *placeholder {
                ink_rgb(117, 117, 117)
            } else {
                ink
            };
            clip(cx);
            if !shown.is_empty() {
                cx.ops.push(text_op(shown, cxl, baseline, col));
            }
            if *caret {
                let tw = if *placeholder {
                    0
                } else {
                    measure_run(env, &res.own, shown).w
                };
                cx.ops.push(PaintOp::FillRect {
                    x: cxl + tw,
                    y: baseline - run.asc,
                    w: 1,
                    h: run.asc + run.desc,
                    ink,
                    radius: 0,
                });
            }
            cx.ops.push(PaintOp::PopClip);
        }
        RichKind::Button { label } => {
            let tw = measure_run(env, &res.own, label).w;
            let tx = cxl + ((cw - tw) / 2).max(0);
            let by = cyt + ((ch - (run.asc + run.desc)) / 2).max(0) + run.asc;
            clip(cx);
            if !label.is_empty() {
                cx.ops.push(text_op(label, tx, by, ink));
            }
            cx.ops.push(PaintOp::PopClip);
        }
        RichKind::Select { label } => {
            clip(cx);
            if !label.is_empty() {
                cx.ops.push(text_op(label, cxl, baseline, ink));
            }
            cx.ops.push(PaintOp::PopClip);
            let (ax, ay) = ((x + r.w - 14) as f32, (y + r.h / 2) as f32);
            cx.ops.push(PaintOp::Polyline {
                pts: vec![(ax, ay - 2.0), (ax + 4.0, ay + 2.0), (ax + 8.0, ay - 2.0)],
                width: 1.6,
                ink,
            });
        }
        RichKind::TextArea { lines, placeholder } => {
            let col = if *placeholder {
                ink_rgb(117, 117, 117)
            } else {
                ink
            };
            clip(cx);
            let lh = run.asc + run.desc;
            for (i, l) in lines.iter().enumerate() {
                if !l.is_empty() {
                    cx.ops.push(text_op(l, cxl, baseline + lh * i as i64, col));
                }
            }
            cx.ops.push(PaintOp::PopClip);
        }
        RichKind::Check { checked } => {
            let accent = ink_rgb(0, 117, 255);
            let edge = if rr.disabled {
                ink_rgb(200, 200, 200)
            } else {
                ink_rgb(118, 118, 118)
            };
            if *checked {
                cx.ops.push(PaintOp::FillRect {
                    x,
                    y,
                    w: r.w,
                    h: r.h,
                    ink: accent,
                    radius: 2,
                });
                let (fx, fy) = (x as f32, y as f32);
                let k = r.w as f32 / 13.0;
                cx.ops.push(PaintOp::Polyline {
                    pts: vec![
                        (fx + 3.0 * k, fy + 7.0 * k),
                        (fx + 5.5 * k, fy + 9.5 * k),
                        (fx + 10.0 * k, fy + 4.0 * k),
                    ],
                    width: 1.8,
                    ink: ink_rgb(255, 255, 255),
                });
            } else {
                cx.ops.push(PaintOp::FillRect {
                    x,
                    y,
                    w: r.w,
                    h: r.h,
                    ink: ink_rgb(255, 255, 255),
                    radius: 2,
                });
                cx.ops.push(PaintOp::StrokeRect {
                    x,
                    y,
                    w: r.w,
                    h: r.h,
                    ink: edge,
                    radius: 2,
                });
            }
        }
        RichKind::Radio { checked } => {
            let accent = ink_rgb(0, 117, 255);
            let rad = r.w.min(r.h) / 2;
            cx.ops.push(PaintOp::FillRect {
                x,
                y,
                w: r.w,
                h: r.h,
                ink: ink_rgb(255, 255, 255),
                radius: rad,
            });
            cx.ops.push(PaintOp::StrokeRect {
                x,
                y,
                w: r.w,
                h: r.h,
                ink: if *checked {
                    accent
                } else {
                    ink_rgb(118, 118, 118)
                },
                radius: rad,
            });
            if *checked {
                let d = (r.w * 7 / 13).max(2);
                cx.ops.push(PaintOp::FillRect {
                    x: x + (r.w - d) / 2,
                    y: y + (r.h - d) / 2,
                    w: d,
                    h: d,
                    ink: accent,
                    radius: d / 2,
                });
            }
        }
        RichKind::Range { frac } => {
            let ty = y + r.h / 2;
            cx.ops.push(PaintOp::FillRect {
                x,
                y: ty - 2,
                w: r.w,
                h: 4,
                ink: ink_rgb(179, 179, 179),
                radius: 2,
            });
            let kx = x + ((r.w - 16) as f32 * frac).round() as i64;
            cx.ops.push(PaintOp::FillRect {
                x: kx,
                y: y,
                w: 16,
                h: 16,
                ink: ink_rgb(0, 117, 255),
                radius: 8,
            });
        }
        RichKind::Image {
            src,
            intrinsic,
            fit,
        } => {
            if cw > 0 && ch > 0 {
                if let Some(src) = src {
                    let tile = image_tile((cxl, cyt, cw, ch), *intrinsic, *fit);
                    cx.ops.push(PaintOp::Image {
                        x: cxl,
                        y: cyt,
                        w: cw,
                        h: ch,
                        radius,
                        src: src.clone(),
                        tile,
                        repeat_x: false,
                        repeat_y: false,
                        alt: true,
                    });
                } else {
                    cx.ops.push(PaintOp::FillRect {
                        x: cxl,
                        y: cyt,
                        w: cw,
                        h: ch,
                        ink: ink_rgb(238, 238, 238),
                        radius,
                    });
                }
            }
        }
        RichKind::Media { label } => {
            cx.ops.push(PaintOp::FillRect {
                x: cxl,
                y: cyt,
                w: cw,
                h: ch,
                ink: ink_rgb(224, 224, 224),
                radius: 0,
            });
            let tw = measure_run(env, &res.own, label).w;
            clip(cx);
            cx.ops.push(text_op(
                label,
                cxl + ((cw - tw) / 2).max(0),
                cyt + ch / 2 + run.asc / 2,
                ink_rgb(90, 90, 90),
            ));
            cx.ops.push(PaintOp::PopClip);
        }
        RichKind::Nothing => {}
    }
}

/// The tile rectangle for an `<img>`'s `object-fit`.
fn image_tile(
    (x, y, w, h): (i64, i64, i64, i64),
    intrinsic: Option<(u32, u32)>,
    fit: ObjectFit,
) -> (i64, i64, i64, i64) {
    let Some((iw, ih)) = intrinsic.filter(|(a, b)| *a > 0 && *b > 0) else {
        return (x, y, w, h);
    };
    let (iw, ih) = (iw as f32, ih as f32);
    let (fw, fh) = (w as f32, h as f32);
    let (tw, th) = match fit {
        ObjectFit::Fill => (fw, fh),
        ObjectFit::Contain => {
            let s = (fw / iw).min(fh / ih);
            (iw * s, ih * s)
        }
        ObjectFit::Cover => {
            let s = (fw / iw).max(fh / ih);
            (iw * s, ih * s)
        }
        ObjectFit::None => (iw, ih),
        ObjectFit::ScaleDown => {
            let s = (fw / iw).min(fh / ih).min(1.0);
            (iw * s, ih * s)
        }
    };
    (
        x + ((fw - tw) / 2.0).round() as i64,
        y + ((fh - th) / 2.0).round() as i64,
        (tw.round() as i64).max(1),
        (th.round() as i64).max(1),
    )
}
