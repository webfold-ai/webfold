//! Natural image sizes from the image facts, handed to layout as the intrinsic size of each `<img>`.
//!
//! Rich layout asks an `ImageSizer` for an image's natural size and uses it when the element has no
//! declared size. The legacy layout reads only `width` and `height` attributes, so for it the sizes
//! are written onto the copy of the document that is laid out.

use crate::dom::Document;
use crate::layout::{resolve_url, ImageSizer};
use crate::seo_probe::linkscan::ImageFact;
use std::collections::HashMap;

/// Natural `(width, height)` by absolute URL. Only images whose decoder read both dimensions are kept.
#[derive(Default)]
pub(super) struct NaturalSizes {
    sizes: HashMap<String, (u32, u32)>,
}

impl NaturalSizes {
    pub(super) fn new(images: &[ImageFact]) -> Self {
        let mut sizes = HashMap::new();
        for img in images {
            if let (Some(w), Some(h)) = (img.natural_width, img.natural_height) {
                if w > 0 && h > 0 {
                    sizes.entry(img.url.clone()).or_insert((w, h));
                }
            }
        }
        NaturalSizes { sizes }
    }

    pub(super) fn get(&self, url: &str) -> Option<(u32, u32)> {
        self.sizes.get(url).copied()
    }
}

impl ImageSizer for NaturalSizes {
    fn intrinsic_size(&self, url: &str) -> Option<(u32, u32)> {
        self.get(url)
    }
}

/// Gives each `<img>` of `order` whose resolved `src` has a natural size that size, and returns how
/// many images got one. With `legacy` set (no rich environment), an image with neither `width` nor
/// `height` also gets both as attributes on the document it is laid out from (`doc` is that copy).
pub(super) fn apply(
    doc: &mut Document,
    order: &[usize],
    natural: &NaturalSizes,
    legacy: bool,
) -> usize {
    let base = doc.base_uri.clone();
    let mut applied = 0;
    for &idx in order {
        let Some(el) = doc.elements.get(idx) else {
            continue;
        };
        if !el.tag_name.eq_ignore_ascii_case("img") {
            continue;
        }
        let Some(src) = el.attr("src") else {
            continue;
        };
        let url = resolve_url(&base, src);
        let Some((w, h)) = natural.get(&url) else {
            continue;
        };
        applied += 1;
        let inject = legacy && el.attr("width").is_none() && el.attr("height").is_none();
        if inject {
            doc.set_attribute(idx, "width", Some(&w.to_string()));
            doc.set_attribute(idx, "height", Some(&h.to_string()));
        }
    }
    applied
}
