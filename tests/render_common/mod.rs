//! Shared helpers for the `render_*` integration tests.
#![allow(dead_code)]

use sha2::{Digest, Sha256};
use webfold::render::{
    render_page_with_images, ImageSource, MemoryImages, RenderError, RenderOptions, Screenshot,
};

pub fn doc(html: &str) -> webfold::dom::Document {
    webfold::headless::build_dom_tree(html, "http://test.example/dir/page.html")
}

/// Wrap a body fragment in a zero-margin page.
pub fn page(body: &str) -> String {
    format!("<html><head><style>body{{margin:0}}</style></head><body>{body}</body></html>")
}

pub fn opts(w: u32, h: u32) -> RenderOptions {
    RenderOptions {
        viewport_w: w,
        viewport_h: h,
        ..RenderOptions::default()
    }
}

pub fn try_render(
    html: &str,
    images: &dyn ImageSource,
    o: &RenderOptions,
) -> Result<Screenshot, RenderError> {
    render_page_with_images(&doc(html), None, images, o)
}

pub fn render(html: &str, o: &RenderOptions) -> Screenshot {
    try_render(html, &MemoryImages::default(), o).expect("render should succeed")
}

/// A decoded screenshot.
pub struct Img {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

impl Img {
    pub fn px(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * self.w + x) * 4;
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }

    /// Number of pixels in the rectangle that differ from `bg` by more than `tol` in any
    /// colour channel.
    pub fn count_not(
        &self,
        x0: usize,
        y0: usize,
        x1: usize,
        y1: usize,
        bg: [u8; 3],
        tol: u8,
    ) -> usize {
        let mut n = 0;
        for y in y0..y1.min(self.h) {
            for x in x0..x1.min(self.w) {
                let p = self.px(x, y);
                if (0..3).any(|c| p[c].abs_diff(bg[c]) > tol) {
                    n += 1;
                }
            }
        }
        n
    }
}

pub fn decode_png(bytes: &[u8]) -> Img {
    let d = transcode::png::decode(bytes).expect("valid PNG");
    Img {
        w: d.width as usize,
        h: d.height as usize,
        rgba: d.pixels,
    }
}

pub fn shot(html: &str, o: &RenderOptions) -> Img {
    decode_png(&render(html, o).bytes)
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let d = Sha256::digest(bytes);
    d.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn near(a: [u8; 4], b: [u8; 3], tol: u8) -> bool {
    (0..3).all(|c| a[c].abs_diff(b[c]) <= tol)
}
