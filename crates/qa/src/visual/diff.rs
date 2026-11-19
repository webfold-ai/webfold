//! Pure-Rust visual regression differ.
//!
//! Implements pixelmatch-style perceptual colour distance (YIQ) with a 3x3 anti-aliasing
//! filter that discounts font-rendering jitter, plus ignore regions (rectangles and mask
//! images), an explicit size-mismatch policy, connected-component clustering of differences
//! into [`ChangedRegion`]s, optional SSIM and CIEDE2000 metrics, and deterministic diff
//! images (byte-identical across runs).
//!
//! The original entry points [`compare_images`] / [`compare_files`] and the four-field
//! [`DiffConfig`] are unchanged; the new capabilities live behind [`DiffOptions`] and
//! [`compare_images_with`].

use super::color::{blend_on_white, ciede2000, srgb_to_lab};
use super::regions::{cluster, ChangedRegion};
use super::ssim::ssim_map;
use image::{ImageBuffer, Rgba, RgbaImage};
use std::borrow::Cow;
use std::path::Path;

/// Configuration for image comparison.
#[derive(Debug, Clone)]
pub struct DiffConfig {
    /// Color difference threshold on the normalised YIQ scale (delta / 255^2), 0.0 = exact match.
    /// Default: 0.1. This is NOT pixelmatch's scale: pixelmatch's default 0.1 is about 0.0054
    /// here, see [`pixelmatch_threshold`].
    pub threshold: f32,
    /// Maximum allowed percentage of different pixels before failing (0.0 to 1.0). Default: 0.0002 (0.02%).
    pub max_diff_percentage: f32,
    /// Whether to enable anti-aliasing detection and filtering. Default: true.
    pub detect_antialiasing: bool,
    /// Highlight color for differing pixels (RGBA). Default: [255, 0, 128, 255] (Magenta).
    pub diff_color: [u8; 4],
}

impl Default for DiffConfig {
    fn default() -> Self {
        Self {
            threshold: 0.1,
            max_diff_percentage: 0.0002,
            detect_antialiasing: true,
            diff_color: [255, 0, 128, 255],
        }
    }
}

/// Converts a pixelmatch-style threshold (the `threshold` option of pixelmatch/odiff-style tools,
/// default 0.1) to this crate's [`DiffConfig::threshold`] scale.
///
/// pixelmatch flags a pixel when its unnormalised YIQ delta exceeds `35215 * t^2`; this crate
/// divides the delta by `255^2` before comparing, so the equivalent value is
/// `35215 * t^2 / 255^2`. The two scales are *not* the same number: a raw
/// `DiffConfig::threshold` of 0.1 is about 18 times more lenient than pixelmatch's 0.1
/// (which corresponds to roughly 0.0054 here).
pub fn pixelmatch_threshold(t: f32) -> f32 {
    35215.0 * t * t / (255.0 * 255.0)
}

/// What to do when baseline and current have different dimensions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeMismatchPolicy {
    /// Return [`DiffError::SizeMismatch`]. The strictest choice.
    Fail,
    /// Compare on the larger canvas; the missing area counts as transparent (blended to white),
    /// so any content there is a difference. This is the historical behaviour of
    /// [`compare_images`] and the default.
    #[default]
    PadToLargest,
    /// Compare only the overlapping top-left area.
    CropToSmallest,
    /// Resize `current` to the baseline's dimensions (Triangle filter) and compare there.
    ResizeCurrent,
}

/// An axis-aligned pixel rectangle. Parts outside the canvas are clipped; zero-sized
/// rectangles ignore nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// Which optional metrics to compute alongside the YIQ comparison.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MetricsConfig {
    /// Global and per-region SSIM on luminance (7x7 uniform window).
    pub ssim: bool,
    /// Mean and maximum CIEDE2000 over all compared, non-ignored pixels.
    pub ciede2000: bool,
}

/// Full comparison options. [`DiffConfig`] is kept as the embedded base so existing callers
/// are unaffected.
#[derive(Debug, Clone)]
pub struct DiffOptions {
    pub config: DiffConfig,
    pub size_policy: SizeMismatchPolicy,
    /// Rectangles (in canvas coordinates) whose pixels never count as differences.
    pub ignore_rects: Vec<Rect>,
    /// Optional ignore mask. It must have the canvas dimensions. A mask pixel ignores the
    /// corresponding pixel when its alpha is at least 128 and its colour is not pure black;
    /// transparent pixels and opaque black pixels keep the pixel compared.
    pub ignore_mask: Option<RgbaImage>,
    /// Differing regions whose bounding boxes are separated by at most this many empty pixels
    /// are merged into one [`ChangedRegion`]. Default 8.
    pub region_merge_distance: u32,
    pub metrics: MetricsConfig,
}

impl Default for DiffOptions {
    fn default() -> Self {
        Self::from(DiffConfig::default())
    }
}

impl From<DiffConfig> for DiffOptions {
    fn from(config: DiffConfig) -> Self {
        Self {
            config,
            size_policy: SizeMismatchPolicy::PadToLargest,
            ignore_rects: Vec::new(),
            ignore_mask: None,
            region_merge_distance: 8,
            metrics: MetricsConfig::default(),
        }
    }
}

/// Typed failures of [`compare_images_with`].
#[derive(Debug, thiserror::Error)]
pub enum DiffError {
    #[error(
        "image size mismatch: baseline {}x{} vs current {}x{} (policy: fail)",
        baseline.0, baseline.1, current.0, current.1
    )]
    SizeMismatch {
        baseline: (u32, u32),
        current: (u32, u32),
    },
    #[error(
        "ignore mask is {}x{} but the comparison canvas is {}x{}",
        mask.0, mask.1, canvas.0, canvas.1
    )]
    MaskSizeMismatch {
        mask: (u32, u32),
        canvas: (u32, u32),
    },
    #[error("cannot compare an empty (zero-sized) image")]
    EmptyImage,
    #[error("image error: {0}")]
    Image(#[from] image::ImageError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

/// The result of comparing two images.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct DiffResult {
    /// Total pixels analyzed (the comparison canvas area, ignored pixels included).
    pub total_pixels: usize,
    /// Number of differing pixels.
    pub diff_pixels: usize,
    /// Percentage of differing pixels (0.0 to 100.0), over the non-ignored pixels.
    pub diff_percentage: f32,
    /// Number of differing pixels attributed to anti-aliasing and ignored.
    pub antialiasing_pixels_ignored: usize,
    /// Whether the comparison passed within threshold.
    pub passed: bool,
    /// Execution duration in microseconds.
    pub duration_micros: u64,
    /// BLAKE3 fingerprint of the baseline image.
    pub baseline_blake3: String,
    /// BLAKE3 fingerprint of the comparison image.
    pub current_blake3: String,
    /// Pixels excluded by ignore rectangles / mask.
    #[serde(default)]
    pub ignored_pixels: usize,
    /// Clusters of differing pixels, sorted by (y, x).
    #[serde(default)]
    pub regions: Vec<ChangedRegion>,
    /// Original baseline dimensions (width, height).
    #[serde(default)]
    pub baseline_size: (u32, u32),
    /// Original current dimensions (width, height).
    #[serde(default)]
    pub current_size: (u32, u32),
    /// Canvas the comparison ran on (width, height), after the size policy.
    #[serde(default)]
    pub canvas_size: (u32, u32),
    /// Global SSIM, when requested.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssim: Option<f64>,
    /// Mean CIEDE2000 over non-ignored pixels, when requested.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ciede2000_mean: Option<f64>,
    /// Maximum CIEDE2000 over non-ignored pixels, when requested.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ciede2000_max: Option<f64>,
}

/// Compute perceptual YIQ color distance between two RGBA pixels.
// The YIQ coefficients are the published pixelmatch constants; truncating them would change results.
#[allow(clippy::excessive_precision)]
#[inline(always)]
fn color_delta(p1: Rgba<u8>, p2: Rgba<u8>) -> f32 {
    let r1 = p1[0] as f32;
    let g1 = p1[1] as f32;
    let b1 = p1[2] as f32;
    let a1 = p1[3] as f32 / 255.0;

    let r2 = p2[0] as f32;
    let g2 = p2[1] as f32;
    let b2 = p2[2] as f32;
    let a2 = p2[3] as f32 / 255.0;

    // Alpha blend with opaque white background if translucent
    let r1_blended = r1 * a1 + 255.0 * (1.0 - a1);
    let g1_blended = g1 * a1 + 255.0 * (1.0 - a1);
    let b1_blended = b1 * a1 + 255.0 * (1.0 - a1);

    let r2_blended = r2 * a2 + 255.0 * (1.0 - a2);
    let g2_blended = g2 * a2 + 255.0 * (1.0 - a2);
    let b2_blended = b2 * a2 + 255.0 * (1.0 - a2);

    // Convert RGB to YIQ color space (luminance Y, in-phase I, quadrature Q)
    let y1 = r1_blended * 0.29889531 + g1_blended * 0.58662247 + b1_blended * 0.11448223;
    let i1 = r1_blended * 0.59597799 - g1_blended * 0.27417610 - b1_blended * 0.32180189;
    let q1 = r1_blended * 0.21147017 - g1_blended * 0.52261711 + b1_blended * 0.31114694;

    let y2 = r2_blended * 0.29889531 + g2_blended * 0.58662247 + b2_blended * 0.11448223;
    let i2 = r2_blended * 0.59597799 - g2_blended * 0.27417610 - b2_blended * 0.32180189;
    let q2 = r2_blended * 0.21147017 - g2_blended * 0.52261711 + b2_blended * 0.31114694;

    let delta_y = y1 - y2;
    let delta_i = i1 - i2;
    let delta_q = q1 - q2;

    // Perceptual distance formula
    (0.5053 * delta_y * delta_y + 0.299 * delta_i * delta_i + 0.1957 * delta_q * delta_q)
        / (255.0 * 255.0)
}

/// Checks if a pixel at (x, y) is an intermediate anti-aliased edge pixel.
fn is_antialiased(img: &RgbaImage, x: u32, y: u32, width: u32, height: u32) -> bool {
    let x0 = if x > 0 { x - 1 } else { 0 };
    let y0 = if y > 0 { y - 1 } else { 0 };
    let x1 = if x + 1 < width { x + 1 } else { width - 1 };
    let y1 = if y + 1 < height { y + 1 } else { height - 1 };

    let center = img.get_pixel(x, y);
    let center_y =
        (center[0] as f32 * 0.299 + center[1] as f32 * 0.587 + center[2] as f32 * 0.114) / 255.0;

    let mut min_y = 1.0f32;
    let mut max_y = 0.0f32;
    let mut neighbor_count = 0;

    for ny in y0..=y1 {
        for nx in x0..=x1 {
            if nx == x && ny == y {
                continue;
            }
            let neighbor = img.get_pixel(nx, ny);
            let ny_lum = (neighbor[0] as f32 * 0.299
                + neighbor[1] as f32 * 0.587
                + neighbor[2] as f32 * 0.114)
                / 255.0;
            if ny_lum < min_y {
                min_y = ny_lum;
            }
            if ny_lum > max_y {
                max_y = ny_lum;
            }
            neighbor_count += 1;
        }
    }

    if neighbor_count < 3 || (max_y - min_y) < 0.20 {
        return false;
    }

    // Anti-aliasing signature: pixel is strictly an intermediate blend between high and low neighbors
    center_y >= min_y + 0.05 && center_y <= max_y - 0.05
}

const TRANSPARENT: Rgba<u8> = Rgba([0, 0, 0, 0]);

#[inline]
fn px(img: &RgbaImage, x: u32, y: u32) -> Rgba<u8> {
    if x < img.width() && y < img.height() {
        *img.get_pixel(x, y)
    } else {
        TRANSPARENT
    }
}

fn luma_of(p: Rgba<u8>) -> f64 {
    let [r, g, b] = blend_on_white(p);
    0.299 * r + 0.587 * g + 0.114 * b
}

fn mask_ignores(p: &Rgba<u8>) -> bool {
    p[3] >= 128 && (p[0] != 0 || p[1] != 0 || p[2] != 0)
}

fn encode_diff_image(img: &RgbaImage, path: &Path) -> Result<Vec<u8>, DiffError> {
    let format = image::ImageFormat::from_path(path).unwrap_or(image::ImageFormat::Png);
    let mut buf = std::io::Cursor::new(Vec::new());
    if format == image::ImageFormat::Jpeg {
        image::DynamicImage::ImageRgba8(img.clone())
            .to_rgb8()
            .write_to(&mut buf, format)?;
    } else {
        img.write_to(&mut buf, format)?;
    }
    Ok(buf.into_inner())
}

/// Compares two images with full options. See [`DiffOptions`] for the available features.
///
/// Determinism: for the same inputs and options the result (apart from `duration_micros`) and
/// the diff image bytes are identical on every run.
pub fn compare_images_with(
    base: &RgbaImage,
    current: &RgbaImage,
    opts: &DiffOptions,
    diff_out_path: Option<&Path>,
) -> Result<DiffResult, DiffError> {
    let start = std::time::Instant::now();
    let config = &opts.config;

    let (w1, h1) = base.dimensions();
    let (w2, h2) = current.dimensions();
    if w1 == 0 || h1 == 0 || w2 == 0 || h2 == 0 {
        return Err(DiffError::EmptyImage);
    }

    // Apply the size policy: pick the canvas and (for resize) the effective current image.
    let baseline_blake3 = blake3::hash(base.as_raw()).to_hex().to_string();
    let current_blake3 = blake3::hash(current.as_raw()).to_hex().to_string();
    let size_differs = (w1, h1) != (w2, h2);
    let (width, height, current): (u32, u32, Cow<'_, RgbaImage>) = if !size_differs {
        (w1, h1, Cow::Borrowed(current))
    } else {
        match opts.size_policy {
            SizeMismatchPolicy::Fail => {
                return Err(DiffError::SizeMismatch {
                    baseline: (w1, h1),
                    current: (w2, h2),
                })
            }
            SizeMismatchPolicy::PadToLargest => (w1.max(w2), h1.max(h2), Cow::Borrowed(current)),
            SizeMismatchPolicy::CropToSmallest => (w1.min(w2), h1.min(h2), Cow::Borrowed(current)),
            SizeMismatchPolicy::ResizeCurrent => (
                w1,
                h1,
                Cow::Owned(image::imageops::resize(
                    current,
                    w1,
                    h1,
                    image::imageops::FilterType::Triangle,
                )),
            ),
        }
    };
    let current: &RgbaImage = &current;
    let (cw, ch) = current.dimensions();
    let total_pixels = width as usize * height as usize;

    // Ignore map.
    let mut ignored: Option<Vec<bool>> = None;
    let mut ignored_pixels = 0usize;
    if !opts.ignore_rects.is_empty() || opts.ignore_mask.is_some() {
        let mut map = vec![false; total_pixels];
        for r in &opts.ignore_rects {
            let x1 = r.x.saturating_add(r.w).min(width);
            let y1 = r.y.saturating_add(r.h).min(height);
            for y in r.y.min(height)..y1 {
                for x in r.x.min(width)..x1 {
                    map[y as usize * width as usize + x as usize] = true;
                }
            }
        }
        if let Some(mask) = &opts.ignore_mask {
            if mask.dimensions() != (width, height) {
                return Err(DiffError::MaskSizeMismatch {
                    mask: mask.dimensions(),
                    canvas: (width, height),
                });
            }
            for (x, y, p) in mask.enumerate_pixels() {
                if mask_ignores(p) {
                    map[y as usize * width as usize + x as usize] = true;
                }
            }
        }
        ignored_pixels = map.iter().filter(|b| **b).count();
        ignored = Some(map);
    }

    let identical_inputs = !size_differs && baseline_blake3 == current_blake3;
    let want_ssim = opts.metrics.ssim;
    let want_de = opts.metrics.ciede2000;

    // Fast path: identical bytes and nothing to render or measure beyond constants.
    if identical_inputs && diff_out_path.is_none() {
        return Ok(DiffResult {
            total_pixels,
            diff_pixels: 0,
            diff_percentage: 0.0,
            antialiasing_pixels_ignored: 0,
            passed: true,
            duration_micros: start.elapsed().as_micros() as u64,
            baseline_blake3,
            current_blake3,
            ignored_pixels,
            regions: Vec::new(),
            baseline_size: (w1, h1),
            current_size: (w2, h2),
            canvas_size: (width, height),
            ssim: want_ssim.then_some(1.0),
            ciede2000_mean: want_de.then_some(0.0),
            ciede2000_max: want_de.then_some(0.0),
        });
    }

    let (wz, hz) = (width as usize, height as usize);
    let mut diff_pixels = 0usize;
    let mut aa_ignored = 0usize;
    let mut diff_mask = vec![false; total_pixels];
    let mut diff_image: Option<RgbaImage> = diff_out_path.map(|_| ImageBuffer::new(width, height));
    let diff_color = Rgba(config.diff_color);

    // Optional metric accumulators.
    let mut de_sum = 0.0f64;
    let mut de_max = 0.0f64;
    let mut de_count = 0usize;
    let mut gray_a: Vec<f64> = Vec::new();
    let mut gray_b: Vec<f64> = Vec::new();
    if want_ssim {
        gray_a.reserve(total_pixels);
        gray_b.reserve(total_pixels);
    }

    // When nothing needs a per-pixel side effect (no ignore map, metrics or diff image), rows
    // that are byte-identical in both images are skipped with one slice comparison.
    let row_skip = !want_ssim
        && !want_de
        && ignored.is_none()
        && diff_image.is_none()
        && config.threshold >= 0.0;
    let (base_raw, cur_raw) = (base.as_raw(), current.as_raw());

    for y in 0..height {
        if row_skip && y < h1 && y < ch && width <= w1 && width <= cw {
            let n = width as usize * 4;
            let a = y as usize * w1 as usize * 4;
            let b = y as usize * cw as usize * 4;
            if base_raw[a..a + n] == cur_raw[b..b + n] {
                continue;
            }
        }
        for x in 0..width {
            let idx = y as usize * wz + x as usize;
            let p1 = px(base, x, y);
            let p2 = px(current, x, y);

            if ignored.as_ref().is_some_and(|m| m[idx]) {
                if let Some(img) = diff_image.as_mut() {
                    // Ignored area: current pixel tinted blue.
                    img.put_pixel(
                        x,
                        y,
                        Rgba([p2[0] / 4, p2[1] / 4, (p2[2] / 4).saturating_add(120), 255]),
                    );
                }
                if want_ssim {
                    // Identical on both sides so ignored pixels score 1.0.
                    let l = luma_of(p1);
                    gray_a.push(l);
                    gray_b.push(l);
                }
                continue;
            }

            if want_ssim {
                gray_a.push(luma_of(p1));
                gray_b.push(luma_of(p2));
            }
            if want_de {
                let d = if p1 == p2 {
                    0.0
                } else {
                    ciede2000(
                        srgb_to_lab(blend_on_white(p1)),
                        srgb_to_lab(blend_on_white(p2)),
                    )
                };
                de_sum += d;
                if d > de_max {
                    de_max = d;
                }
                de_count += 1;
            }

            // Identical pixels cannot differ (delta is 0); skip the colour maths, as pixelmatch
            // does. A negative threshold would flag even identical pixels, so keep the full path
            // for that degenerate configuration.
            if p1 == p2 && config.threshold >= 0.0 {
                if let Some(img) = diff_image.as_mut() {
                    img.put_pixel(x, y, Rgba([p2[0] / 3, p2[1] / 3, p2[2] / 3, 255]));
                }
                continue;
            }

            let delta = color_delta(p1, p2);
            if delta > config.threshold {
                let is_aa = config.detect_antialiasing
                    && ((x < w1 && y < h1 && is_antialiased(base, x, y, w1, h1))
                        || (x < cw && y < ch && is_antialiased(current, x, y, cw, ch)));
                if is_aa {
                    aa_ignored += 1;
                    if let Some(img) = diff_image.as_mut() {
                        // Anti-aliasing variation rendered in faint yellow
                        img.put_pixel(x, y, Rgba([255, 255, 0, 100]));
                    }
                } else {
                    diff_pixels += 1;
                    diff_mask[idx] = true;
                    if let Some(img) = diff_image.as_mut() {
                        img.put_pixel(x, y, diff_color);
                    }
                }
            } else if let Some(img) = diff_image.as_mut() {
                // Dim down matching background
                img.put_pixel(x, y, Rgba([p2[0] / 3, p2[1] / 3, p2[2] / 3, 255]));
            }
        }
    }

    let mut regions = cluster(&diff_mask, width, height, opts.region_merge_distance);

    let mut ssim_global = None;
    if want_ssim {
        let map = ssim_map(&gray_a, &gray_b, wz, hz);
        ssim_global = Some(map.mean());
        for r in &mut regions {
            r.ssim = Some(map.mean_over(r.x as usize, r.y as usize, r.w as usize, r.h as usize));
        }
    }

    if let (Some(img), Some(out_path)) = (diff_image, diff_out_path) {
        let bytes = encode_diff_image(&img, out_path)?;
        crate::fsutil::write_atomic(out_path, &bytes)?;
    }

    let compared = total_pixels - ignored_pixels;
    let diff_percentage = if compared == 0 {
        0.0
    } else {
        (diff_pixels as f32 / compared as f32) * 100.0
    };
    let max_diff_percent = config.max_diff_percentage * 100.0;
    let passed = diff_percentage <= max_diff_percent;

    Ok(DiffResult {
        total_pixels,
        diff_pixels,
        diff_percentage,
        antialiasing_pixels_ignored: aa_ignored,
        passed,
        duration_micros: start.elapsed().as_micros() as u64,
        baseline_blake3,
        current_blake3,
        ignored_pixels,
        regions,
        baseline_size: (w1, h1),
        current_size: (w2, h2),
        canvas_size: (width, height),
        ssim: ssim_global,
        ciede2000_mean: want_de.then(|| {
            if de_count == 0 {
                0.0
            } else {
                de_sum / de_count as f64
            }
        }),
        ciede2000_max: want_de.then_some(de_max),
    })
}

/// Compares two images loaded in memory and optionally writes a visual diff image.
///
/// Source-compatible entry point: equivalent to [`compare_images_with`] using
/// [`SizeMismatchPolicy::PadToLargest`] and no ignore regions or extra metrics.
pub fn compare_images(
    base: &RgbaImage,
    current: &RgbaImage,
    config: &DiffConfig,
    diff_out_path: Option<&Path>,
) -> anyhow::Result<DiffResult> {
    Ok(compare_images_with(
        base,
        current,
        &DiffOptions::from(config.clone()),
        diff_out_path,
    )?)
}

/// Compares two images on disk by path.
pub fn compare_files(
    baseline_path: &Path,
    current_path: &Path,
    config: &DiffConfig,
    diff_out_path: Option<&Path>,
) -> anyhow::Result<DiffResult> {
    let base_img = image::open(baseline_path)?.to_rgba8();
    let current_img = image::open(current_path)?.to_rgba8();
    compare_images(&base_img, &current_img, config, diff_out_path)
}

/// Like [`compare_files`] but with full options.
pub fn compare_files_with(
    baseline_path: &Path,
    current_path: &Path,
    opts: &DiffOptions,
    diff_out_path: Option<&Path>,
) -> Result<DiffResult, DiffError> {
    let base_img = image::open(baseline_path)?.to_rgba8();
    let current_img = image::open(current_path)?.to_rgba8();
    compare_images_with(&base_img, &current_img, opts, diff_out_path)
}

/// Loads an ignore-mask image from disk (see [`DiffOptions::ignore_mask`] for semantics).
pub fn load_mask(path: &Path) -> Result<RgbaImage, DiffError> {
    Ok(image::open(path)?.to_rgba8())
}
