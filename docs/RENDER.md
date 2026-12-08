# Renderer: deterministic screenshots

`webfold::render::render_page` turns a `Document` into a PNG/JPEG using webfold's own layout
and paint code. **Claim scope: stable webfold-rendered regression** — the same document, options
and image bytes give the same PNG bytes, in-process, across threads, and (by construction, see
below) across hosts. It is *not* a claim of matching Chrome, and nothing here is a browser
engine: no grid/floats/tables-as-tables, no JavaScript layout, no web fonts. Flexbox is laid out
in rich mode (see below).

Evidence grades follow `AGENTS.md` §3. `tested` = an automated test ran and passed on this
tree; `anchor` = a design argument, not a proof.

## API (for the CDP `Page.*` handlers)

```rust
use webfold::render::{render_page, render_page_with_images, layout_metrics,
    RenderOptions, Clip, Background, Stabilize, RenderLimits, ScreenshotFormat,
    Rgba, ImageSource, MemoryImages, NoImages, RenderError, Screenshot, LayoutMetrics};

pub fn render_page(doc: &Document, sheet: Option<&css::Stylesheet>, opts: &RenderOptions)
    -> Result<Screenshot, RenderError>;
pub fn render_page_with_images(doc, sheet, images: &dyn ImageSource, opts) -> Result<Screenshot, RenderError>;
pub fn layout_metrics(doc, sheet, images: &dyn ImageSource, opts) -> Result<LayoutMetrics, RenderError>;

pub struct RenderOptions {
    pub viewport_w: u32, pub viewport_h: u32,   // layout viewport, CSS px (default 1920x1080)
    pub device_scale_factor: f32,               // CSS px -> device px, (0, 8], default 1
    pub full_page: bool,                        // grow to the content size
    pub clip: Option<Clip>,                     // CSS px, page coordinates
    pub scale: f32,                             // extra output scale (CDP clip.scale), default 1
    pub background: Background,                 // Opaque(Rgba) | Transparent
    pub format: ScreenshotFormat,               // Png | Jpeg
    pub quality: Option<u8>,                    // JPEG 0..=100
    pub stabilize: Stabilize,                   // caret / scrollbars / animations / text positioning
    pub limits: RenderLimits,                   // max_dimension 16384, max_pixels 64 Mpx
}
pub struct Screenshot { pub bytes: Vec<u8>, pub format: ScreenshotFormat,
    pub pixel_width: u32, pub pixel_height: u32,        // actual output size
    pub content_width: u32, pub content_height: u32,    // true content size, CSS px
    pub captured: Clip,                                 // CSS rect that was captured
    pub image_errors: Vec<(String, String)> }           // images that failed to load/decode
pub struct LayoutMetrics { pub layout_viewport: (u32, u32),
    pub visual_viewport: (f64, f64, f64, f64), pub content_size: (u32, u32) }
```

`sheet` is an *extra* author stylesheet that sorts before everything the document carries: its
`<style>` blocks and the fetched text of its `<link rel=stylesheet>` elements, collected in
document order by `css::collected_css`. `ImageSource::fetch(url)` receives
absolute URLs (resolved against `Document::base_uri`) and returns encoded bytes; `data:` URLs
never reach it.

### Wiring `Page.captureScreenshot`

| CDP parameter | `RenderOptions` |
|---|---|
| `format`, `quality` | `format` (`png`/`jpeg`), `quality` |
| `clip {x,y,width,height,scale}` | `clip: Some(Clip{x,y,width,height})`, `scale` |
| `captureBeyondViewport: true` (with no `clip`) | `full_page: true` |
| `fromSurface` | no effect (there is no compositor surface) |
| `optimizeForSpeed` | no effect (encoder is fixed so output stays deterministic) |
| transparent page (`Emulation.setDefaultBackgroundColorOverride` alpha 0) | `background: Background::Transparent` |
| `Emulation.setDeviceMetricsOverride {width,height,deviceScaleFactor}` | `viewport_w/h`, `device_scale_factor` |

Result: `data = base64(screenshot.bytes)`. `RenderError::ContentTooLarge` should map to a CDP
error (`-32000`); `InvalidOptions`/`EmptyCapture` to `-32602`.

### Wiring `Page.getLayoutMetrics`

Call `layout_metrics(doc, sheet, images, &opts)` with the same options as the screenshot (so the
two agree): `contentSize = {x:0,y:0,width:m.content_size.0,height:m.content_size.1}`,
`layoutViewport`/`visualViewport` from `m.layout_viewport` / `m.visual_viewport`
(`pageX=pageY=0`, `scale=1`). `cssContentSize`/`cssLayoutViewport` are the same numbers.

The legacy bitmap-font geometry (`layout::layout_page_with_geometry`, used by the a11y checks) is
unchanged; `layout::layout_content_size(doc, w, h)` gives its content size.

## Pipeline

`layout::layout_with` (rich mode) -> `Vec<PaintOp>` + element rects + content extent ->
`render::paint::Painter` (ordered, integer/IEEE arithmetic) -> `Canvas` (premultiplied RGBA8) ->
`transcode::png::encode`. Modules: `render/{font,fontbook}` (TrueType reader, bundled fonts),
`render/shapes` (rounded rects, gradients, blur), `render/images`, `render/svg`, `render/webp`,
`render/paint`, `render/page`; `layout/{style,rich,cx,inline,controls,text,ops}`.

## Painting coverage (rich mode)

border-radius (uniform, circular, anti-aliased, `%`), per-side borders (width/colour,
solid/dashed/dotted; `double` etc. draw solid), `linear-gradient`/`radial-gradient`/`repeating-*`
(angles, corner keywords, px/% stops, premultiplied interpolation), `box-shadow` (outer + inset,
blur, spread, multiple), `opacity` (group compositing), `overflow` clipping (rounded), `z-index`
stacking contexts, `position: relative|absolute|fixed`, text decoration, `text-align`,
`text-transform`, `letter-spacing`, `white-space: pre`, list markers, form controls (text,
password, checkbox, radio, range, button, select, textarea), `<img>`/`background-image`
(PNG, JPEG, GIF first frame, WebP **lossless**, SVG subset; `background-size/position/repeat`,
`object-fit`), inline `<svg>`, `display: inline-block` (shrink-to-fit), `<tr>` as an equal-width
row, `<details>` closed state, sibling margin collapsing, `%`/`em`/`rem`/`vw`/`vh` lengths,
`min-/max-` sizes, `box-sizing`, `display: flex` and `inline-flex` (`src/layout/flex.rs`, rich
mode only): row and column with `-reverse`, `flex-wrap` (including `wrap-reverse`), `flex-flow`,
`justify-content`, `align-items`/`align-self`/`align-content`, `flex-grow`/`flex-shrink`/
`flex-basis`/`flex`, `order`, `gap`/`row-gap`/`column-gap`. Simplifications: `baseline` alignment
behaves as `flex-start`, `auto` margins are honoured on the main axis of rows only, and intrinsic
sizes come from the measured content (text widths and boxes with a declared width), not from a
separate intrinsic-size pass. The fixtures in `tests/layout_reference/` gate this against Chromium
within 0.5px (`cargo run --example layout_reference`).

Known gaps (each is a visible difference from a browser): grid, floats, real table
layout (columns are equal-width per row), `calc()`, CSS variables, `@media`, pseudo-classes and
pseudo-elements (`css.rs` scope), `!important` precedence, elliptical or per-corner radii,
`background-size` on gradients, kerning/ligatures/complex scripts/bidi, WebP lossy/animated,
JPEG progressive support is whatever `transcode` provides, SVG text/filters/clip-paths/even-odd,
parent/first-child margin collapsing, `position: sticky` (treated as relative), a space is
inserted at every element/text boundary because the DOM builder trims text nodes.

## Determinism policy

- **Fonts** (`render/fontbook.rs` module docs): only the twelve bundled Liberation subsets
  (`THIRD-PARTY-NOTICES.md`); `font-family` is resolved against a fixed alias table; unknown
  names are skipped; an exhausted list is Serif; missing glyphs are the font's `.notdef`.
  No host font is ever read. `bundled-fonts` is a cargo feature (default on); without it
  `render_page` returns `RenderError::FontsUnavailable`.
- **Arithmetic:** the paint path uses integers and IEEE-754 `+ - * /`, `sqrt`, `floor`, `ceil`,
  `min`, `max`; sine/cosine/atan are hand-written polynomials. A test scans the sources for
  `libm`-backed calls, host I/O, clocks and RNG.
- **Sub-pixel positioning:** layout is in whole CSS px (fractional lengths are rounded);
  glyph origins are quantised to quarter pixels (`TextPositioning::Quarter`, default) or whole
  pixels (`WholePixel`).
- **Caret, scrollbars, animations** (`Stabilize`): caret and scrollbars are hidden by default;
  CSS animations render the settled end state (`AnimationMode::Settled`: `fill-mode:
  forwards|both` keeps the last keyframe, finite animations otherwise revert to the base style,
  infinite ones show the base style) or the t = 0 frame (`Initial`). Transitions never run.
  There is no clock-dependent paint (`Date` is never read).
- **Encoders:** PNG is `transcode`'s own deflate (no libm). **JPEG output is not covered by the
  cross-host claim**: `transcode`'s JPEG DCT tables are built with `f32::cos` at runtime. Use
  PNG for regression baselines.

### Evidence

| Claim | Grade | Where |
|---|---|---|
| Identical bytes on repeat renders, 9 fixture cases | tested | `tests/render_determinism.rs` |
| 1 thread == 8 concurrent threads | tested | same |
| Golden SHA-256 per fixture (x86_64 Linux) | tested | `examples/fixtures/render/golden.txt` |
| No host fonts / clock / libm in the paint path | tested (source scan + behavioural) | same |
| Same bytes on other hosts/architectures | anchor (not run) | design above |
| WebP lossless / GIF decode bit-exact vs libwebp / Pillow | tested | `src/render/images.rs` tests |

Regenerate goldens after an intentional change:
`cargo run --example render_golden > examples/fixtures/render/golden.txt` (add `-- --png DIR` to eyeball).
