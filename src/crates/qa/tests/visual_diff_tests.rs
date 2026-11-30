//! Tests for the extended visual differ: ignore regions, size policies, regions, metrics,
//! deterministic output.

use image::{ImageBuffer, Rgba, RgbaImage};
use webfold_qa::visual::diff::{
    compare_images, compare_images_with, DiffConfig, DiffError, DiffOptions, MetricsConfig, Rect,
    SizeMismatchPolicy,
};

const WHITE: Rgba<u8> = Rgba([255, 255, 255, 255]);

fn solid(w: u32, h: u32, c: Rgba<u8>) -> RgbaImage {
    ImageBuffer::from_pixel(w, h, c)
}

fn paint(img: &mut RgbaImage, x0: u32, y0: u32, w: u32, h: u32, c: Rgba<u8>) {
    for y in y0..y0 + h {
        for x in x0..x0 + w {
            img.put_pixel(x, y, c);
        }
    }
}

fn strict() -> DiffOptions {
    DiffOptions::from(DiffConfig {
        max_diff_percentage: 0.0,
        ..DiffConfig::default()
    })
}

#[test]
fn ignore_rect_hides_a_change_inside_it_but_not_outside() {
    let base = solid(40, 40, WHITE);
    let mut cur = base.clone();
    paint(&mut cur, 5, 5, 10, 10, Rgba([0, 0, 0, 255]));

    let without = compare_images_with(&base, &cur, &strict(), None).unwrap();
    assert!(!without.passed);
    assert_eq!(without.diff_pixels, 100);

    let mut opts = strict();
    opts.ignore_rects = vec![Rect {
        x: 0,
        y: 0,
        w: 20,
        h: 20,
    }];
    let with = compare_images_with(&base, &cur, &opts, None).unwrap();
    assert!(with.passed, "change fully inside the ignored rect");
    assert_eq!(with.diff_pixels, 0);
    assert_eq!(with.ignored_pixels, 400);
    assert!(with.regions.is_empty());

    // A rect that misses the change must not hide it.
    opts.ignore_rects = vec![Rect {
        x: 25,
        y: 25,
        w: 10,
        h: 10,
    }];
    let miss = compare_images_with(&base, &cur, &opts, None).unwrap();
    assert!(!miss.passed);
    assert_eq!(miss.diff_pixels, 100);
}

#[test]
fn ignore_rect_partially_overlapping_hides_only_the_overlap() {
    let base = solid(40, 40, WHITE);
    let mut cur = base.clone();
    paint(&mut cur, 10, 10, 10, 10, Rgba([0, 0, 0, 255]));
    let mut opts = strict();
    opts.ignore_rects = vec![Rect {
        x: 0,
        y: 0,
        w: 15,
        h: 40,
    }];
    let r = compare_images_with(&base, &cur, &opts, None).unwrap();
    assert_eq!(r.diff_pixels, 50, "x in 15..20 remains, 5 cols x 10 rows");
}

#[test]
fn ignore_rect_outside_or_zero_sized_is_harmless() {
    let base = solid(10, 10, WHITE);
    let mut cur = base.clone();
    paint(&mut cur, 2, 2, 2, 2, Rgba([0, 0, 0, 255]));
    let mut opts = strict();
    opts.ignore_rects = vec![
        Rect {
            x: 100,
            y: 100,
            w: 5,
            h: 5,
        },
        Rect {
            x: 2,
            y: 2,
            w: 0,
            h: 9,
        },
        Rect {
            x: u32::MAX,
            y: u32::MAX,
            w: u32::MAX,
            h: u32::MAX,
        },
    ];
    let r = compare_images_with(&base, &cur, &opts, None).unwrap();
    assert_eq!(r.ignored_pixels, 0);
    assert_eq!(r.diff_pixels, 4);
}

#[test]
fn ignore_mask_semantics() {
    let base = solid(20, 20, WHITE);
    let mut cur = base.clone();
    paint(&mut cur, 0, 0, 10, 10, Rgba([0, 0, 0, 255]));

    // Opaque non-black mask pixels ignore.
    let mut mask = solid(20, 20, Rgba([0, 0, 0, 0]));
    paint(&mut mask, 0, 0, 10, 10, Rgba([255, 0, 0, 255]));
    let mut opts = strict();
    opts.ignore_mask = Some(mask);
    let r = compare_images_with(&base, &cur, &opts, None).unwrap();
    assert!(r.passed);
    assert_eq!(r.ignored_pixels, 100);

    // Fully transparent mask ignores nothing.
    opts.ignore_mask = Some(solid(20, 20, Rgba([255, 255, 255, 0])));
    let r = compare_images_with(&base, &cur, &opts, None).unwrap();
    assert!(!r.passed);
    assert_eq!(r.ignored_pixels, 0);

    // Opaque black means "keep".
    opts.ignore_mask = Some(solid(20, 20, Rgba([0, 0, 0, 255])));
    let r = compare_images_with(&base, &cur, &opts, None).unwrap();
    assert!(!r.passed);
    assert_eq!(r.ignored_pixels, 0);
}

#[test]
fn ignore_mask_with_wrong_size_is_a_typed_error() {
    let base = solid(20, 20, WHITE);
    let mut opts = strict();
    opts.ignore_mask = Some(solid(10, 20, Rgba([255, 255, 255, 255])));
    match compare_images_with(&base, &base, &opts, None) {
        Err(DiffError::MaskSizeMismatch { mask, canvas }) => {
            assert_eq!(mask, (10, 20));
            assert_eq!(canvas, (20, 20));
        }
        other => panic!("expected MaskSizeMismatch, got {other:?}"),
    }
}

#[test]
fn ignored_pixels_are_excluded_from_the_percentage_denominator() {
    let base = solid(10, 10, WHITE);
    let cur = solid(10, 10, Rgba([0, 0, 0, 255]));
    let mut opts = strict();
    opts.ignore_rects = vec![Rect {
        x: 0,
        y: 0,
        w: 10,
        h: 5,
    }];
    let r = compare_images_with(&base, &cur, &opts, None).unwrap();
    assert_eq!(r.total_pixels, 100);
    assert_eq!(r.diff_pixels, 50);
    assert!(
        (r.diff_percentage - 100.0).abs() < 1e-4,
        "{}",
        r.diff_percentage
    );

    // Everything ignored: nothing to compare, passes, no NaN.
    opts.ignore_rects = vec![Rect {
        x: 0,
        y: 0,
        w: 10,
        h: 10,
    }];
    let r = compare_images_with(&base, &cur, &opts, None).unwrap();
    assert!(r.passed);
    assert_eq!(r.diff_percentage, 0.0);
}

#[test]
fn size_policy_fail_returns_typed_error_with_both_sizes() {
    let a = solid(10, 8, WHITE);
    let b = solid(12, 8, WHITE);
    let mut opts = strict();
    opts.size_policy = SizeMismatchPolicy::Fail;
    match compare_images_with(&a, &b, &opts, None) {
        Err(DiffError::SizeMismatch { baseline, current }) => {
            assert_eq!(baseline, (10, 8));
            assert_eq!(current, (12, 8));
        }
        other => panic!("expected SizeMismatch, got {other:?}"),
    }
    // Same size still works under Fail.
    assert!(compare_images_with(&a, &a, &opts, None).unwrap().passed);
}

#[test]
fn size_policy_pad_treats_missing_area_as_a_difference() {
    let a = solid(10, 10, Rgba([0, 0, 0, 255]));
    let b = solid(20, 10, Rgba([0, 0, 0, 255]));
    let mut opts = strict();
    opts.size_policy = SizeMismatchPolicy::PadToLargest;
    let r = compare_images_with(&a, &b, &opts, None).unwrap();
    assert!(!r.passed);
    assert_eq!(r.canvas_size, (20, 10));
    assert_eq!(
        r.diff_pixels, 100,
        "the 10x10 black area missing in the baseline"
    );
    assert_eq!(r.regions.len(), 1);
    assert_eq!((r.regions[0].x, r.regions[0].w), (10, 10));
}

#[test]
fn legacy_compare_images_still_pads_without_erroring() {
    let a = solid(10, 10, WHITE);
    let b = solid(10, 14, WHITE);
    let r = compare_images(&a, &b, &DiffConfig::default(), None).unwrap();
    assert_eq!(r.total_pixels, 140);
}

#[test]
fn size_policy_crop_compares_only_the_overlap() {
    let a = solid(10, 10, WHITE);
    let mut b = solid(30, 30, WHITE);
    paint(&mut b, 15, 15, 5, 5, Rgba([0, 0, 0, 255])); // outside the overlap
    let mut opts = strict();
    opts.size_policy = SizeMismatchPolicy::CropToSmallest;
    let r = compare_images_with(&a, &b, &opts, None).unwrap();
    assert!(r.passed);
    assert_eq!(r.canvas_size, (10, 10));
    assert_eq!(r.total_pixels, 100);

    // A change inside the overlap is still caught.
    paint(&mut b, 2, 2, 3, 3, Rgba([0, 0, 0, 255]));
    let r = compare_images_with(&a, &b, &opts, None).unwrap();
    assert!(!r.passed);
    assert_eq!(r.diff_pixels, 9);
}

#[test]
fn size_policy_resize_scales_current_to_the_baseline() {
    let a = solid(10, 10, Rgba([40, 80, 120, 255]));
    let b = solid(30, 20, Rgba([40, 80, 120, 255]));
    let mut opts = strict();
    opts.size_policy = SizeMismatchPolicy::ResizeCurrent;
    let r = compare_images_with(&a, &b, &opts, None).unwrap();
    assert!(r.passed, "flat colour survives resizing: {r:?}");
    assert_eq!(r.canvas_size, (10, 10));
    assert_eq!(r.current_size, (30, 20));
    // current_blake3 fingerprints the image as supplied.
    assert_eq!(
        r.current_blake3,
        blake3::hash(b.as_raw()).to_hex().to_string()
    );

    let c = solid(30, 20, Rgba([200, 10, 10, 255]));
    let r = compare_images_with(&a, &c, &opts, None).unwrap();
    assert!(!r.passed);
    assert_eq!(r.diff_pixels, 100);
}

#[test]
fn empty_image_is_a_typed_error() {
    let a = solid(10, 10, WHITE);
    let empty = RgbaImage::new(0, 0);
    assert!(matches!(
        compare_images_with(&a, &empty, &strict(), None),
        Err(DiffError::EmptyImage)
    ));
    assert!(matches!(
        compare_images_with(&empty, &a, &strict(), None),
        Err(DiffError::EmptyImage)
    ));
}

#[test]
fn regions_cluster_distinct_changes_and_merge_by_distance() {
    let base = solid(100, 40, WHITE);
    let mut cur = base.clone();
    paint(&mut cur, 5, 5, 6, 6, Rgba([0, 0, 0, 255])); // 36 px
    paint(&mut cur, 20, 5, 4, 4, Rgba([0, 0, 0, 255])); // 16 px, gap of 9 from the first
    paint(&mut cur, 80, 30, 3, 3, Rgba([0, 0, 0, 255])); // 9 px, far away

    let mut opts = strict();
    opts.region_merge_distance = 0;
    let r = compare_images_with(&base, &cur, &opts, None).unwrap();
    assert_eq!(r.regions.len(), 3);
    assert_eq!(
        r.regions.iter().map(|r| r.pixels).sum::<usize>(),
        r.diff_pixels
    );
    assert_eq!(
        (
            r.regions[0].x,
            r.regions[0].y,
            r.regions[0].w,
            r.regions[0].h,
            r.regions[0].pixels
        ),
        (5, 5, 6, 6, 36)
    );

    opts.region_merge_distance = 8; // gap is 9: still separate
    assert_eq!(
        compare_images_with(&base, &cur, &opts, None)
            .unwrap()
            .regions
            .len(),
        3
    );

    opts.region_merge_distance = 9; // gap is 9: merged
    let r = compare_images_with(&base, &cur, &opts, None).unwrap();
    assert_eq!(r.regions.len(), 2);
    assert_eq!(
        (
            r.regions[0].x,
            r.regions[0].y,
            r.regions[0].w,
            r.regions[0].h,
            r.regions[0].pixels
        ),
        (5, 5, 19, 6, 52)
    );

    opts.region_merge_distance = 200;
    assert_eq!(
        compare_images_with(&base, &cur, &opts, None)
            .unwrap()
            .regions
            .len(),
        1
    );
}

#[test]
fn identical_images_have_no_regions() {
    let a = solid(30, 30, WHITE);
    let r = compare_images_with(&a, &a, &strict(), None).unwrap();
    assert!(r.passed && r.regions.is_empty());
}

#[test]
fn ssim_and_ciede2000_are_off_by_default_and_exact_on_identical() {
    let a = solid(30, 30, Rgba([10, 200, 90, 255]));
    let r = compare_images_with(&a, &a, &strict(), None).unwrap();
    assert!(r.ssim.is_none() && r.ciede2000_mean.is_none() && r.ciede2000_max.is_none());

    let mut opts = strict();
    opts.metrics = MetricsConfig {
        ssim: true,
        ciede2000: true,
    };
    let r = compare_images_with(&a, &a, &opts, None).unwrap();
    assert_eq!(r.ssim, Some(1.0));
    assert_eq!(r.ciede2000_mean, Some(0.0));
    assert_eq!(r.ciede2000_max, Some(0.0));
}

fn gradient(w: u32, h: u32) -> RgbaImage {
    ImageBuffer::from_fn(w, h, |x, y| {
        let v = ((x * 255) / w.max(1)) as u8;
        Rgba([v, (y * 255 / h.max(1)) as u8, 128, 255])
    })
}

#[test]
fn metrics_detect_a_local_change_globally_and_per_region() {
    let base = gradient(64, 64);
    let mut cur = base.clone();
    paint(&mut cur, 20, 20, 12, 12, Rgba([255, 255, 255, 255]));
    let mut opts = strict();
    opts.metrics = MetricsConfig {
        ssim: true,
        ciede2000: true,
    };
    let r = compare_images_with(&base, &cur, &opts, None).unwrap();
    let global = r.ssim.unwrap();
    assert!(global < 1.0 && global > 0.5, "global ssim {global}");
    assert!(!r.regions.is_empty());
    let region_ssim = r.regions[0].ssim.unwrap();
    assert!(
        region_ssim < global,
        "region {region_ssim} vs global {global}"
    );
    let (mean, max) = (r.ciede2000_mean.unwrap(), r.ciede2000_max.unwrap());
    assert!(mean > 0.0 && max > mean, "mean {mean} max {max}");
    assert!(max < 101.0);
}

#[test]
fn ssim_ignores_ignored_pixels() {
    let base = gradient(64, 64);
    let mut cur = base.clone();
    paint(&mut cur, 20, 20, 12, 12, Rgba([255, 255, 255, 255]));
    let mut opts = strict();
    opts.metrics = MetricsConfig {
        ssim: true,
        ciede2000: true,
    };
    opts.ignore_rects = vec![Rect {
        x: 16,
        y: 16,
        w: 24,
        h: 24,
    }];
    let r = compare_images_with(&base, &cur, &opts, None).unwrap();
    assert!((r.ssim.unwrap() - 1.0).abs() < 1e-9);
    assert_eq!(r.ciede2000_max, Some(0.0));
    assert!(r.passed);
}

#[test]
fn diff_image_is_byte_identical_across_runs_and_leaves_no_temp_files() {
    let base = gradient(64, 48);
    let mut cur = base.clone();
    paint(&mut cur, 10, 10, 20, 20, Rgba([255, 0, 0, 255]));
    let dir = tempfile::tempdir().unwrap();
    let mut opts = strict();
    opts.ignore_rects = vec![Rect {
        x: 50,
        y: 0,
        w: 14,
        h: 10,
    }];
    opts.metrics = MetricsConfig {
        ssim: true,
        ciede2000: true,
    };
    let mut outputs = Vec::new();
    let mut results = Vec::new();
    for i in 0..3 {
        let p = dir.path().join(format!("out{i}/diff.png"));
        let r = compare_images_with(&base, &cur, &opts, Some(&p)).unwrap();
        outputs.push(std::fs::read(&p).unwrap());
        let mut v = serde_json::to_value(&r).unwrap();
        v.as_object_mut().unwrap().remove("duration_micros");
        results.push(v);
        let entries: Vec<_> = std::fs::read_dir(p.parent().unwrap()).unwrap().collect();
        assert_eq!(entries.len(), 1, "only the final file may remain");
    }
    assert!(outputs[0].len() > 100);
    assert_eq!(outputs[0], outputs[1]);
    assert_eq!(outputs[1], outputs[2]);
    assert_eq!(results[0], results[1]);
    assert_eq!(results[1], results[2]);
    // And the image decodes to the canvas size.
    let img = image::load_from_memory(&outputs[0]).unwrap();
    assert_eq!((img.width(), img.height()), (64, 48));
}

#[test]
fn identical_images_still_write_a_requested_diff_image() {
    let a = solid(8, 8, WHITE);
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("same.png");
    let r = compare_images_with(&a, &a, &strict(), Some(&p)).unwrap();
    assert!(r.passed);
    assert!(
        p.exists(),
        "a stale diff from a previous run must be replaced"
    );
}

#[test]
fn old_json_without_new_fields_still_deserialises() {
    let old = r#"{"total_pixels":4,"diff_pixels":0,"diff_percentage":0.0,
        "antialiasing_pixels_ignored":0,"passed":true,"duration_micros":1,
        "baseline_blake3":"a","current_blake3":"a"}"#;
    let r: webfold_qa::DiffResult = serde_json::from_str(old).unwrap();
    assert!(r.regions.is_empty() && r.ssim.is_none() && r.ignored_pixels == 0);
}

#[test]
fn pixelmatch_threshold_conversion_matches_the_documented_formula() {
    use webfold_qa::visual::pixelmatch_threshold;
    assert_eq!(pixelmatch_threshold(0.0), 0.0);
    assert!((pixelmatch_threshold(0.1) - 0.005416).abs() < 1e-5);
    assert!((pixelmatch_threshold(1.0) - 0.54154).abs() < 1e-4);
}

#[test]
fn raw_threshold_is_far_more_lenient_than_the_pixelmatch_scale() {
    // Green (34,136,34) -> black is an obvious change. With the crate's raw 0.1 it is below the
    // threshold; with the pixelmatch-equivalent 0.1 it is detected.
    let base = solid(20, 20, Rgba([34, 136, 34, 255]));
    let cur = solid(20, 20, Rgba([0, 0, 0, 255]));
    let raw = DiffOptions::from(DiffConfig {
        threshold: 0.1,
        max_diff_percentage: 0.0,
        ..DiffConfig::default()
    });
    assert!(compare_images_with(&base, &cur, &raw, None).unwrap().passed);
    let pm = DiffOptions::from(DiffConfig {
        threshold: webfold_qa::visual::pixelmatch_threshold(0.1),
        max_diff_percentage: 0.0,
        ..DiffConfig::default()
    });
    assert!(!compare_images_with(&base, &cur, &pm, None).unwrap().passed);
}

/// Reference values computed with scikit-image 0.26.0 (`structural_similarity(a, b,
/// data_range=255)`: 7x7 uniform window, sample covariance) on the luminance plane
/// `0.299 R + 0.587 G + 0.114 B` of the same two images. Script and command:
/// `bench/reference/ssim_reference.py`.
#[test]
fn ssim_matches_scikit_image_reference_values() {
    let base = gradient(64, 64);
    let mut cur = base.clone();
    paint(&mut cur, 20, 20, 12, 12, Rgba([255, 255, 255, 255]));
    let mut opts = strict();
    opts.metrics = MetricsConfig {
        ssim: true,
        ciede2000: false,
    };
    let r = compare_images_with(&base, &cur, &opts, None).unwrap();
    let global = r.ssim.unwrap();
    assert!(
        (global - 0.910_400_993_674_843).abs() < 1e-9,
        "global SSIM {global}"
    );
    assert_eq!(r.regions.len(), 1);
    let (x, y, w, h) = (
        r.regions[0].x,
        r.regions[0].y,
        r.regions[0].w,
        r.regions[0].h,
    );
    assert_eq!((x, y, w, h), (20, 20, 12, 12));
    let region = r.regions[0].ssim.unwrap();
    assert!(
        (region - 0.069_718_959_019_122_13).abs() < 1e-9,
        "region SSIM {region}"
    );
}

fn pm_strict() -> DiffOptions {
    DiffOptions::from(DiffConfig {
        threshold: webfold_qa::visual::pixelmatch_threshold(0.1),
        max_diff_percentage: 0.0,
        ..DiffConfig::default()
    })
}

#[test]
fn row_and_pixel_shortcuts_do_not_change_results() {
    // Without a diff image / metrics / ignore map, identical rows are skipped wholesale. Asking
    // for a diff image forces the per-pixel path; both must agree on everything but timing.
    let base = gradient(80, 60);
    let mut cur = base.clone();
    paint(&mut cur, 10, 10, 20, 20, Rgba([0, 0, 0, 255]));
    paint(&mut cur, 50, 40, 5, 5, Rgba([250, 250, 250, 255]));
    let fast = compare_images_with(&base, &cur, &pm_strict(), None).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let slow =
        compare_images_with(&base, &cur, &pm_strict(), Some(&dir.path().join("d.png"))).unwrap();
    assert!(fast.diff_pixels > 300);
    assert_eq!(fast.diff_pixels, slow.diff_pixels);
    assert_eq!(
        fast.antialiasing_pixels_ignored,
        slow.antialiasing_pixels_ignored
    );
    assert_eq!(fast.regions, slow.regions);
    assert_eq!(fast.passed, slow.passed);
    assert_eq!(
        fast.regions.iter().map(|g| g.pixels).sum::<usize>(),
        fast.diff_pixels
    );
}
