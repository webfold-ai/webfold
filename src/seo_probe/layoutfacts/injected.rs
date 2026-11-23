//! Layout shifts from content that a page's script inserted after the served document was laid out.
//!
//! The served layout and the layout after the scripts ran are matched element by element. An element is matched by its
//! `id` when it has one, else by its stable CSS path (`a11y::css_path`, which carries the index of each step among its
//! siblings). An element present in both layouts whose mobile box moved is a shift. Its cause is the element the script
//! inserted that sits above it at the mobile viewport: the nearest inserted box whose bottom is at or above the moved
//! element's top after the script ran. The shifts of one inserted element are one shift, scored as the layout-shift
//! metric scores a frame: impact (the share of the viewport covered by the moved boxes) times distance (the largest move
//! over the viewport height, capped at 1).

use super::{ElementFact, InjectedShift, Rect};

/// The key an element is matched by between the two layouts.
fn key(e: &ElementFact) -> String {
    match &e.id {
        Some(id) if !id.is_empty() => format!("#{id}"),
        _ => e.selector.clone(),
    }
}

/// True when `inner` is a descendant of `outer` by selector: its path starts with `outer` and a step separator.
fn is_within(inner: &str, outer: &str) -> bool {
    inner.len() > outer.len()
        && inner.starts_with(outer)
        && inner[outer.len()..].starts_with([' ', '>'])
}

/// The layout shifts caused by the content the script inserted. One shift per inserted element that moved something:
/// its impact is the share of the mobile viewport covered by the moved boxes, before and after (the union of their
/// vertical extents, clipped to the viewport), and its distance is the largest move over the viewport height. The
/// score is impact times distance, counted once per shift as the layout-shift metric counts a frame's shift. Pure.
pub(super) fn injected_shifts(
    served: &[ElementFact],
    rendered: &[ElementFact],
    viewport_h: f64,
) -> Vec<InjectedShift> {
    let served_by_key: std::collections::HashMap<String, &ElementFact> =
        served.iter().map(|e| (key(e), e)).collect();
    let rendered_keys: std::collections::HashSet<String> = rendered.iter().map(key).collect();
    // Elements the script inserted: laid out now, and not in the served document.
    let inserted: Vec<(&ElementFact, Rect)> = rendered
        .iter()
        .filter(|e| !served_by_key.contains_key(&key(e)))
        .filter_map(|e| e.mobile.map(|r| (e, r)))
        .collect();
    // Each moved element with the index of the inserted element it is attributed to.
    let mut groups: Vec<(usize, Vec<(&ElementFact, Rect, Rect)>)> = Vec::new();
    for moved in rendered {
        let k = key(moved);
        let (Some(before_el), Some(after)) = (served_by_key.get(&k), moved.mobile) else {
            continue;
        };
        let Some(before) = before_el.mobile else {
            continue;
        };
        if !rendered_keys.contains(&k) || (before.x == after.x && before.y == after.y) {
            continue;
        }
        // Content the script inserted moves with its own parent, not as a shift of its own.
        if inserted
            .iter()
            .any(|(ins, _)| is_within(&moved.selector, &ins.selector))
        {
            continue;
        }
        // The cause: the inserted box above the moved element's new position, nearest first.
        let cause = inserted
            .iter()
            .enumerate()
            .filter(|(_, (ins, r))| {
                !is_within(&ins.selector, &moved.selector) && r.y + r.h <= after.y
            })
            .max_by_key(|(_, (_, r))| r.y + r.h)
            .map(|(i, _)| i);
        let Some(cause) = cause else {
            continue;
        };
        match groups.iter_mut().find(|(c, _)| *c == cause) {
            Some((_, members)) => members.push((moved, before, after)),
            None => groups.push((cause, vec![(moved, before, after)])),
        }
    }
    let mut out = Vec::new();
    for (cause, members) in groups {
        let (ins, _) = &inserted[cause];
        // Impact: the union of the moved boxes' vertical extents, before and after, clipped to the viewport.
        let mut spans: Vec<(f64, f64)> = Vec::new();
        let mut max_move = 0.0_f64;
        for (_, before, after) in &members {
            for r in [before, after] {
                let top = (r.y as f64).clamp(0.0, viewport_h);
                let bottom = ((r.y + r.h) as f64).clamp(0.0, viewport_h);
                if bottom > top {
                    spans.push((top, bottom));
                }
            }
            let dx = (after.x - before.x).abs() as f64;
            let dy = (after.y - before.y).abs() as f64;
            max_move = max_move.max(dx.max(dy));
        }
        let covered = union_length(&mut spans);
        let impact = (covered / viewport_h).clamp(0.0, 1.0);
        let distance = (max_move / viewport_h).min(1.0);
        let score = impact * distance;
        if score <= 0.0 {
            continue;
        }
        out.push(InjectedShift {
            inserted: ins.selector.clone(),
            moved: members.iter().map(|(m, _, _)| m.selector.clone()).collect(),
            max_move_px: max_move,
            impact,
            distance,
            score,
        });
    }
    out
}

/// Total length covered by a set of intervals (their union).
fn union_length(spans: &mut [(f64, f64)]) -> f64 {
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut total = 0.0;
    let mut current: Option<(f64, f64)> = None;
    for &(a, b) in spans.iter() {
        match current {
            Some((s, e)) if a <= e => current = Some((s, e.max(b))),
            Some((s, e)) => {
                total += e - s;
                current = Some((a, b));
            }
            None => current = Some((a, b)),
        }
    }
    if let Some((s, e)) = current {
        total += e - s;
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(selector: &str, id: Option<&str>, mobile: Option<Rect>) -> ElementFact {
        ElementFact {
            selector: selector.to_string(),
            id: id.map(str::to_string),
            mobile,
            ..ElementFact::default()
        }
    }

    fn rect(x: i64, y: i64, w: i64, h: i64) -> Option<Rect> {
        Some(Rect { x, y, w, h })
    }

    #[test]
    fn a_banner_inserted_above_text_shifts_the_text_and_is_the_cause() {
        // Served: the text starts at y=0. After the script: a 100 px banner sits above it and the text moved down.
        let served = vec![el("main > p", None, rect(0, 0, 390, 200))];
        let rendered = vec![
            el("div.banner", Some("top"), rect(0, 0, 390, 100)),
            el("main > p", None, rect(0, 100, 390, 200)),
        ];
        let shifts = injected_shifts(&served, &rendered, 844.0);
        assert_eq!(shifts.len(), 1, "{shifts:?}");
        assert_eq!(shifts[0].inserted, "div.banner");
        assert_eq!(shifts[0].moved, vec!["main > p".to_string()]);
        // The union of the text's boxes before (0..200) and after (100..300) covers 300 px of the 844 px viewport;
        // the move is 100 px.
        let impact = 300.0 / 844.0;
        let distance = 100.0 / 844.0;
        assert!(
            (shifts[0].impact - impact).abs() < 1e-9,
            "{}",
            shifts[0].impact
        );
        assert!(
            (shifts[0].score - impact * distance).abs() < 1e-9,
            "{}",
            shifts[0].score
        );
    }

    #[test]
    fn an_element_that_did_not_move_is_not_a_shift() {
        let served = vec![el("p", None, rect(0, 10, 390, 20))];
        let rendered = vec![el("p", None, rect(0, 10, 390, 20))];
        assert!(injected_shifts(&served, &rendered, 844.0).is_empty());
    }

    #[test]
    fn a_move_with_nothing_inserted_above_is_not_attributed() {
        // The element moved, but nothing was inserted above it, so there is no cause to name.
        let served = vec![el("p", None, rect(0, 0, 390, 20))];
        let rendered = vec![el("p", None, rect(0, 50, 390, 20))];
        assert!(injected_shifts(&served, &rendered, 844.0).is_empty());
    }

    #[test]
    fn matching_by_id_survives_a_change_in_position_among_siblings() {
        let served = vec![el(
            "div > p:nth-child(2)",
            Some("text"),
            rect(0, 0, 390, 20),
        )];
        let rendered = vec![
            el("div > p:nth-child(1)", Some("ad"), rect(0, 0, 390, 60)),
            el("div > p:nth-child(3)", Some("text"), rect(0, 60, 390, 20)),
        ];
        let shifts = injected_shifts(&served, &rendered, 844.0);
        assert_eq!(shifts.len(), 1);
        assert_eq!(shifts[0].inserted, "div > p:nth-child(1)");
    }

    #[test]
    fn several_moved_elements_under_one_insertion_are_one_shift() {
        // Two paragraphs move under the same banner: one shift, its impact the union of their boxes, not a sum.
        let served = vec![
            el("p.a", None, rect(0, 0, 390, 100)),
            el("p.b", None, rect(0, 100, 390, 100)),
        ];
        let rendered = vec![
            el("div.banner", None, rect(0, 0, 390, 100)),
            el("p.a", None, rect(0, 100, 390, 100)),
            el("p.b", None, rect(0, 200, 390, 100)),
        ];
        let shifts = injected_shifts(&served, &rendered, 844.0);
        assert_eq!(shifts.len(), 1, "{shifts:?}");
        assert_eq!(shifts[0].moved.len(), 2);
        // The moved boxes, before and after, cover 0..300 together: 300 px, not the 400 px a per-element sum gives.
        assert!(
            (shifts[0].impact - 300.0 / 844.0).abs() < 1e-9,
            "{}",
            shifts[0].impact
        );
    }

    #[test]
    fn content_inside_the_inserted_element_is_not_its_own_shift() {
        let served = vec![el("main > p", None, rect(0, 0, 390, 20))];
        let rendered = vec![
            el("div.banner", None, rect(0, 0, 390, 100)),
            el("div.banner > p", None, rect(0, 10, 390, 20)),
        ];
        assert!(injected_shifts(&served, &rendered, 844.0).is_empty());
    }
}
