//! DOM context for each emitted block, collected on request.
//!
//! The streaming scanner emits blocks of Markdown with no memory of where they sat in the page.
//! Single-page main-content selection needs that: the same sentence is content inside
//! `<article class="post-body">` and chrome inside `<div class="related-posts">`. A `CtxTracker`
//! mirrors the open/close stream, keeps one frame per open element, and snapshots the ancestors'
//! tag flags and hashed class/id sub-tokens when a block is flushed. It is off (`None`) unless a
//! caller asks for context, so the default conversion path pays one branch per tag.

use super::super::{attr_val, eqi};

/// Ancestor-tag flags in `BlockCtx::flags`.
pub mod flag {
    pub const ARTICLE: u32 = 1 << 0;
    pub const MAIN: u32 = 1 << 1;
    pub const LIST_ITEM: u32 = 1 << 2;
    pub const TABLE: u32 = 1 << 3;
    pub const BLOCKQUOTE: u32 = 1 << 4;
    pub const HEADING: u32 = 1 << 5;
    pub const PRE: u32 = 1 << 6;
    pub const PARAGRAPH: u32 = 1 << 7;
    pub const SECTION: u32 = 1 << 8;
    pub const FIGURE: u32 = 1 << 9;
    pub const ITEMPROP_BODY: u32 = 1 << 10;
    pub const ROLE_MAIN: u32 = 1 << 11;
}

/// Context of one emitted block. `near` holds the class/id sub-token bins of the four closest
/// open elements, `far` those of every open element; each bin is one of 64 FNV buckets.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BlockCtx {
    pub near: u64,
    pub far: u64,
    pub flags: u32,
    pub depth: u16,
}

struct Frame {
    tag: Vec<u8>,
    bins: u64,
    flags: u32,
}

#[derive(Default)]
pub(in crate::html_extract) struct CtxTracker {
    frames: Vec<Frame>,
}

#[inline]
fn bin(token: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &c in token {
        h ^= c as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    1u64 << (h % 64)
}

/// Bins of the alphabetic sub-tokens of a class list or id (split on non-alphanumerics, ASCII
/// lower-cased, length 3..=24, digits-only tokens skipped).
fn token_bins(value: &str) -> u64 {
    let mut bins = 0u64;
    let mut buf = [0u8; 24];
    let mut n = 0usize;
    let flush = |buf: &[u8; 24], n: usize, bins: &mut u64| {
        if (3..=24).contains(&n) && buf[..n].iter().any(u8::is_ascii_alphabetic) {
            *bins |= bin(&buf[..n]);
        }
    };
    for &c in value.as_bytes() {
        if c.is_ascii_alphanumeric() {
            if n < 24 {
                buf[n] = c.to_ascii_lowercase();
            }
            n += 1;
        } else {
            flush(&buf, n.min(25), &mut bins);
            n = 0;
        }
    }
    flush(&buf, n.min(25), &mut bins);
    bins
}

impl CtxTracker {
    pub(in crate::html_extract) fn open(&mut self, tag: &[u8], attrs: &[u8], self_close: bool) {
        if self_close || super::super::is_void_tag(tag) {
            return;
        }
        let mut flags = 0u32;
        let t = |name: &[u8]| eqi(tag, name);
        if t(b"article") {
            flags |= flag::ARTICLE;
        }
        if t(b"main") {
            flags |= flag::MAIN;
        }
        if t(b"li") || t(b"dd") || t(b"dt") {
            flags |= flag::LIST_ITEM;
        }
        if t(b"table") || t(b"td") || t(b"th") {
            flags |= flag::TABLE;
        }
        if t(b"blockquote") {
            flags |= flag::BLOCKQUOTE;
        }
        if tag.len() == 2 && tag[0].eq_ignore_ascii_case(&b'h') && (b'1'..=b'6').contains(&tag[1]) {
            flags |= flag::HEADING;
        }
        if t(b"pre") {
            flags |= flag::PRE;
        }
        if t(b"p") {
            flags |= flag::PARAGRAPH;
        }
        if t(b"section") {
            flags |= flag::SECTION;
        }
        if t(b"figure") {
            flags |= flag::FIGURE;
        }
        let mut bins = 0u64;
        if !attrs.is_empty() {
            bins |= token_bins(&attr_val(attrs, b"class"));
            bins |= token_bins(&attr_val(attrs, b"id"));
            let itemprop = attr_val(attrs, b"itemprop");
            if itemprop.eq_ignore_ascii_case("articleBody") {
                flags |= flag::ITEMPROP_BODY;
            }
            if attr_val(attrs, b"role").eq_ignore_ascii_case("main") {
                flags |= flag::ROLE_MAIN;
            }
        }
        self.frames.push(Frame {
            tag: tag.to_ascii_lowercase(),
            bins,
            flags,
        });
    }

    pub(in crate::html_extract) fn close(&mut self, tag: &[u8]) {
        if let Some(pos) = self.frames.iter().rposition(|f| eqi(&f.tag, tag)) {
            self.frames.truncate(pos);
        }
    }

    pub(in crate::html_extract) fn snapshot(&self) -> BlockCtx {
        let mut ctx = BlockCtx {
            depth: self.frames.len().min(u16::MAX as usize) as u16,
            ..BlockCtx::default()
        };
        for (i, f) in self.frames.iter().rev().enumerate() {
            ctx.far |= f.bins;
            if i < 4 {
                ctx.near |= f.bins;
            }
            ctx.flags |= f.flags;
        }
        ctx
    }
}

/// Hydrated blocks carry no DOM ancestry; pad so `ctxs[i]` still belongs to `blocks[i]`.
pub(in crate::html_extract) fn pad(ctxs: &mut Vec<BlockCtx>, collecting: bool, blocks: usize) {
    if collecting {
        ctxs.resize(blocks, BlockCtx::default());
    }
}

/// Tokenise HTML into blocks plus, for each block, the DOM context it was emitted from
/// (`ctxs[i]` belongs to `blocks[i]`). Same blocks as `to_blocks`, by construction.
pub fn to_blocks_with_ctx(html: &str, base: &str) -> (Vec<super::super::Block>, Vec<BlockCtx>) {
    to_blocks_with_ctx_options(html, base, &super::super::ExtractionOptions::default())
}

/// [`to_blocks_with_ctx`] with an explicit extraction policy: `IncludeNonControlText` keeps the text of an
/// ordinary form (its controls stay excluded), for pages whose content is wrapped in a form.
pub fn to_blocks_with_ctx_options(
    html: &str,
    base: &str,
    options: &super::super::ExtractionOptions,
) -> (Vec<super::super::Block>, Vec<BlockCtx>) {
    let effective_base = super::super::scan::effective_base(html, base);
    super::super::scan_blocks_collect(
        html,
        &effective_base,
        base,
        true,
        options.aria_hidden,
        options.form_content,
        true,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_reports_ancestor_flags_and_near_far_bins() {
        let mut t = CtxTracker::default();
        t.open(b"article", b" class=\"post-body\"", false);
        t.open(b"div", b" class=\"comments\"", false);
        t.open(b"p", b"", false);
        let c = t.snapshot();
        assert!(c.flags & flag::ARTICLE != 0 && c.flags & flag::PARAGRAPH != 0);
        assert_eq!(c.depth, 3);
        assert!(c.near & bin(b"comments") != 0);
        assert!(c.far & bin(b"post") != 0 && c.far & bin(b"body") != 0);
        t.close(b"div");
        let c = t.snapshot();
        assert!(c.far & bin(b"comments") == 0);
        assert_eq!(c.depth, 1);
    }

    #[test]
    fn short_and_numeric_tokens_are_ignored() {
        assert_eq!(token_bins("a b 1234 xy"), 0);
        assert_ne!(token_bins("sidebar"), 0);
    }
}

#[cfg(test)]
mod alignment_tests {
    use super::*;
    use crate::html_extract::to_blocks;

    #[test]
    fn ctx_collection_does_not_change_the_blocks_and_stays_aligned() {
        let html = r#"<html><body><nav>skip me</nav><article class="post"><h1>Title</h1>
            <p>First paragraph of body text.</p><div class="related-posts"><p>Read this too</p></div>
            </article><footer>fine print</footer></body></html>"#;
        let plain = to_blocks(html, "");
        let (with, ctxs) = to_blocks_with_ctx(html, "");
        assert_eq!(plain.len(), with.len());
        assert_eq!(with.len(), ctxs.len());
        for (a, b) in plain.iter().zip(&with) {
            assert_eq!((&a.md, a.sig, &a.links), (&b.md, b.sig, &b.links));
        }
        let related = with
            .iter()
            .position(|b| b.md.contains("Read this too"))
            .unwrap();
        assert!(ctxs[related].flags & flag::ARTICLE != 0);
        assert!(ctxs[related].near != 0);
    }
}

#[cfg(test)]
mod web_component_tests {
    use crate::html_extract::to_blocks;

    #[test]
    fn declarative_shadow_dom_content_is_extracted_and_plain_templates_stay_inert() {
        let html = r#"<body><my-card><template shadowrootmode="open"><h2>Shadow heading</h2><p>Inside the shadow root.</p></template><span slot="x">Slotted light text</span></my-card><template id="t"><p>Inert template body</p></template></body>"#;
        let md: String = to_blocks(html, "")
            .iter()
            .map(|b| b.md.clone())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            md.contains("Shadow heading") && md.contains("Inside the shadow root."),
            "{md}"
        );
        assert!(md.contains("Slotted light text"));
        assert!(!md.contains("Inert template body"), "{md}");
    }
}
