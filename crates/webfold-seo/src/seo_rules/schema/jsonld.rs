//! JSON-LD blocks for the schema rules, read through the shared reader in
//! `crate::dataset::markup`, which finds `application/ld+json` in any attribute order and quoting.
//! This file applies the family's own limits: at most `MAX_BLOCKS` blocks, and blocks over
//! `MAX_BLOCK_BYTES` are skipped (not reported as invalid).

use crate::dataset::markup::jsonld_blocks;
use crate::seo_audit::CrawledPage;
use serde_json::Value;

/// Blocks read per document. Later blocks are skipped.
pub const MAX_BLOCKS: usize = 64;
/// A block larger than this is skipped, not reported as invalid JSON.
pub const MAX_BLOCK_BYTES: usize = 256 * 1024;

/// One JSON-LD block.
pub struct Block {
    /// The block text, trimmed. Empty for a block that did not parse.
    pub raw: String,
    /// The parsed value, or the parser's message when the block is not JSON.
    pub parsed: Result<Value, String>,
}

/// The blocks of one HTML document.
#[derive(Default)]
pub struct Blocks {
    pub blocks: Vec<Block>,
    /// Blocks skipped for size or count. These are not invalid and are not reported as such.
    pub skipped: usize,
}

/// The JSON-LD blocks of `html`.
pub fn blocks(html: &str) -> Blocks {
    let mut out = Blocks::default();
    for found in jsonld_blocks(html) {
        let raw = match found {
            Ok(raw) => raw,
            Err(_) => {
                out.skipped += 1;
                continue;
            }
        };
        if out.blocks.len() >= MAX_BLOCKS || raw.len() > MAX_BLOCK_BYTES {
            out.skipped += 1;
            continue;
        }
        let parsed = serde_json::from_str::<Value>(&raw).map_err(|e| e.to_string());
        out.blocks.push(Block { raw, parsed });
    }
    out
}

/// The blocks the crawl recorded for a page, for pages whose HTML holds none (the crawl's own
/// extraction is narrower, so this is only a fallback).
pub fn recorded(page: &CrawledPage) -> Blocks {
    let mut out = Blocks::default();
    for b in page.analysis.json_ld.iter().take(MAX_BLOCKS) {
        let raw = b.raw.trim().to_string();
        let parsed = serde_json::from_str::<Value>(&raw).map_err(|e| e.to_string());
        out.blocks.push(Block { raw, parsed });
    }
    out.skipped = page.analysis.json_ld.len().saturating_sub(MAX_BLOCKS);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_blocks_in_any_quoting_and_case() {
        let html = r#"<SCRIPT TYPE=application/ld+json>{"@type":"Thing"}</SCRIPT>
            <script type='application/ld+json'>{"@type":"Other"}</script>"#;
        let b = blocks(html);
        assert_eq!(b.blocks.len(), 2);
        assert!(b.blocks.iter().all(|x| x.parsed.is_ok()));
    }

    #[test]
    fn caps_count_and_size_without_reporting_invalid() {
        let mut html = String::new();
        for _ in 0..(MAX_BLOCKS + 3) {
            html.push_str(r#"<script type="application/ld+json">{"@type":"Thing"}</script>"#);
        }
        let big = format!(
            r#"<script type="application/ld+json">{{"@type":"Thing","x":"{}"}}</script>"#,
            "a".repeat(MAX_BLOCK_BYTES + 10)
        );
        html.push_str(&big);
        let b = blocks(&html);
        assert_eq!(b.blocks.len(), MAX_BLOCKS);
        assert_eq!(b.skipped, 4);
        assert!(b.blocks.iter().all(|x| x.parsed.is_ok()));
    }

    #[test]
    fn invalid_json_is_kept_as_an_error() {
        let b = blocks(r#"<script type="application/ld+json">{"@type":</script>"#);
        assert_eq!(b.blocks.len(), 1);
        assert!(b.blocks[0].parsed.is_err());
    }
}
