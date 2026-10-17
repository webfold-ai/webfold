//! Grid end to end: HTML through the rich layout (`grid.rs`), checked against the boxes laid out.

use super::{rich_box, rich_rects};

#[test]
fn grid_auto_fill_minmax_lays_out_three_columns_in_350px() {
    // `minmax(100px, 1fr)` repeated by auto-fill with a 10px gap: three 110px columns in 350px.
    let html = r#"<html><body><div style="display:grid;grid-template-columns:repeat(auto-fill,minmax(100px,1fr));gap:10px;width:350px"><div style="height:20px"></div><div style="height:20px"></div><div style="height:20px"></div><div style="height:20px"></div></div></body></html>"#;
    let rects = rich_rects(html);
    let b: Vec<_> = (1..=4).map(|n| rich_box(&rects, html, "div", n)).collect();
    assert_eq!((b[0].0, b[0].2), (8, 110), "first item {:?}", b[0]);
    assert_eq!((b[1].0, b[1].2), (128, 110), "second item {:?}", b[1]);
    assert_eq!((b[2].0, b[2].2), (248, 110), "third item {:?}", b[2]);
    // The fourth item starts the second row: one 20px row and the 10px row gap lower, in the first column.
    assert_eq!((b[3].0, b[3].1 - b[0].1), (8, 30), "fourth item {:?}", b[3]);
}

#[test]
fn grid_auto_fill_counts_the_fixed_track_before_it() {
    // 200px, then auto-fill of 100px tracks in 500px: 200px plus three 100px tracks.
    let html = r#"<html><body><div style="display:grid;grid-template-columns:200px repeat(auto-fill,100px);width:500px"><div style="height:20px"></div><div style="height:20px"></div><div style="height:20px"></div><div style="height:20px"></div><div style="height:20px"></div></div></body></html>"#;
    let rects = rich_rects(html);
    let b: Vec<_> = (1..=5).map(|n| rich_box(&rects, html, "div", n)).collect();
    assert_eq!((b[0].0, b[0].2), (8, 200), "fixed track {:?}", b[0]);
    assert_eq!((b[1].0, b[1].2), (208, 100), "first repetition {:?}", b[1]);
    assert_eq!((b[2].0, b[2].2), (308, 100), "second repetition {:?}", b[2]);
    assert_eq!((b[3].0, b[3].2), (408, 100), "third repetition {:?}", b[3]);
    // The fifth item wraps into the second row, in the first column.
    assert_eq!(b[4].0, 8, "fifth item {:?}", b[4]);
}

#[test]
fn grid_oversized_placement_is_clamped_and_its_items_are_laid_out() {
    // Spans of 4e9 and 3e6 tracks and a line of -2e9 are clamped to the track limit, so the
    // placement finishes at once and each item is still laid out with its own height. The third item
    // has a definite row so that no auto-placed item needs a track past the limit.
    let html = r#"<html><body><div style="display:grid;grid-template-columns:100px 100px;width:300px"><div style="grid-column:1 / span 4000000000;height:20px"></div><div style="grid-row:1 / span 3000000;height:20px"></div><div style="grid-column:-2000000000;grid-row:1;height:20px"></div></div></body></html>"#;
    let start = std::time::Instant::now();
    let rects = rich_rects(html);
    assert!(
        start.elapsed() < std::time::Duration::from_secs(10),
        "oversized placement took {:?}",
        start.elapsed()
    );
    for n in 1..=3 {
        let b = rich_box(&rects, html, "div", n);
        assert_eq!(b.3, 20, "item {n} lost its height: {b:?}");
    }
}

#[test]
fn grid_huge_fr_factors_share_the_space_evenly() {
    // Five 1000fr tracks: their factors sum past u32::MAX, so they are scaled by one divisor
    // before the fr kernels take them. Each track still takes a fifth of the 500px.
    let html = r#"<html><body><div style="display:grid;grid-template-columns:repeat(5,1000fr);width:500px"><div style="height:20px"></div><div style="height:20px"></div><div style="height:20px"></div><div style="height:20px"></div><div style="height:20px"></div></div></body></html>"#;
    let rects = rich_rects(html);
    let b: Vec<_> = (1..=5).map(|n| rich_box(&rects, html, "div", n)).collect();
    for (k, item) in b.iter().enumerate() {
        assert_eq!(
            (item.0, item.2),
            (8 + 100 * k as i64, 100),
            "column {k} {item:?}"
        );
    }
}

#[test]
fn grid_huge_percentage_track_and_gap_lay_out_without_overflow() {
    // A percentage far past the u32 range is saturated, so the product with the 300px container
    // cannot overflow. Both items keep their height and the layout completes.
    let html = r#"<html><body><div style="display:grid;grid-template-columns:400000000000% 100px;column-gap:400000000000%;width:300px"><div style="height:20px"></div><div style="height:20px"></div></div></body></html>"#;
    let rects = rich_rects(html);
    for n in 1..=2 {
        let b = rich_box(&rects, html, "div", n);
        assert_eq!(b.3, 20, "item {n} lost its height: {b:?}");
    }
}
