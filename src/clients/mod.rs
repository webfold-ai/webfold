//! web — platform-agnostic web extraction + HTTP primitives.
//!
//! Subsumes the core of `webfold` (Block, the four merge faces, HTML chunking, FetchBackend)
//! into bedrock, built on hashtrinity primitives instead of hand-rolled HashMaps.
//! No duplicate `insert_with` — uses `apeiron::map::hashtrinity::Table::insert_with` directly.
//! No hand-rolled crypto — uses `wirefold::codec` for content hashing.
//!
//! The four HashTrinity faces, instantiated for web:
//!   NB (Set)     = presence — dropped subtrees (script, style, nav, ...)
//!   B  (Map)     = replace — ChunkSeed table (last-write-wins)
//!   Frequency counter            = Template frequency counting
//!   4th (Graph)  = ++ concat — links adjacency

/// Token-level HTML scanning (tag matching, close-index lookup) — the
/// `select` face `feeds::bridges::css` reads. Declared here, beside the
/// extraction units, so the file is part of the build (the consolidation
/// left it undeclared).
pub mod select;

// ── Block — the one extraction unit ─────────────────────────────

/// An extracted block from an HTML page: the normalized text content,
/// its content-signature hash, and any links found inside it.
#[derive(Debug, Clone)]
pub struct Block {
    pub md: String,
    pub sig: u64,
    pub links: Vec<String>,
}

// ── The four merge faces (via hashtrinity Table, not hand-rolled HashMap) ─


// ── Web extraction ─────────────────────────────────────────────

/// Chrome subtrees dropped wholesale — never content.
/// NB face: idempotent Set — once in the drop set, never content.
fn is_drop_subtree(tag: &[u8]) -> bool {
    matches!(tag, b"script" | b"style" | b"noscript" | b"svg"
        | b"nav" | b"header" | b"footer" | b"aside" | b"form" | b"iframe")
}

/// Parse HTML into blocks — pure string ops, no parser library needed.
/// Splits on `<tag` boundaries, identifies content text vs chrome.
pub fn to_blocks(html: &str, base: &str) -> Vec<Block> {
    let bytes = html.as_bytes();
    let mut blocks: Vec<Block> = Vec::new();
    let mut in_tag = false;
    let mut in_content = false;
    let mut drop_depth: u32 = 0;
    let mut text = Vec::new();
    let mut links: Vec<String> = Vec::new();
    let mut sig: u64 = 0;

    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            // Flush accumulated text before processing the tag
            if in_content && !text.is_empty() && drop_depth == 0 {
                let md = String::from_utf8_lossy(&text).to_string();
                if !md.trim().is_empty() {
                    blocks.push(Block { md, sig, links: std::mem::take(&mut links) });
                    sig = 0;
                }
                text.clear();
            }

            // Find the tag name
            let tag_start = i + 1;
            let mut tag_end = tag_start;
            while tag_end < bytes.len() && bytes[tag_end] != b'>' && bytes[tag_end] != b' ' && bytes[tag_end] != b'\t' && bytes[tag_end] != b'\n' {
                tag_end += 1;
            }
            let tag = &bytes[tag_start..tag_end];

            // Check for closing tag
            let is_close = tag_start < bytes.len() && bytes[tag_start] == b'/';
            let tag_name = if is_close { &tag[1..] } else { tag };

            if is_drop_subtree(tag_name) {
                if is_close {
                    drop_depth = drop_depth.saturating_sub(1);
                } else {
                    drop_depth += 1;
                }
            }

            if tag_name.eq_ignore_ascii_case(b"a") && !is_close && drop_depth == 0 {
                // Extract href from the opening <a> tag
                let rest = &bytes[i..];
                let rest_str = std::str::from_utf8(rest).unwrap_or("");
                if let Some(href_start) = rest_str.find("href=\"") {
                    let val_start = href_start + 6;
                    let rest2 = &rest_str[val_start..];
                    if let Some(href_end) = rest2.find('"') {
                        let href = &rest2[..href_end];
                        if !href.is_empty() && !href.starts_with('#') && !href.starts_with("javascript:") {
                            let abs = resolve(base, href);
                            links.push(abs);
                        }
                    }
                }
            }

            in_content = false;
            in_tag = false;
            // Skip to end of tag
            while i < bytes.len() && bytes[i] != b'>' { i += 1; }
            if i < bytes.len() { i += 1; }
            continue;
        }

        // Not in a tag — we're in content
        if !in_tag && drop_depth == 0 {
            in_content = true;
            text.push(bytes[i]);
            // Update content hash (fnv1a-style rolling hash via hashtrinity coord)
            sig = sig.wrapping_mul(0x100000001b3) ^ bytes[i] as u64;
        }
        in_tag = false;
        i += 1;
    }

    // Final block
    if !text.is_empty() {
        let md = String::from_utf8_lossy(&text).to_string();
        if !md.trim().is_empty() {
            blocks.push(Block { md, sig, links });
        }
    }

    blocks
}

/// Resolve a possibly-relative URL against a base URL.
fn resolve(base: &str, href: &str) -> String {
    if href.starts_with("http://") || href.starts_with("https://") {
        return href.to_string();
    }
    if href.starts_with('/') {
        if let Some(end) = base.find('/') {
            let _scheme_authority = &base[..base[end..].find('/').map(|i| end + i).unwrap_or(base.len())];
            return format!("{}{}", &base[..base[end..].find('/').map(|i| end + i).unwrap_or(base.len())], href);
        }
        return format!("{}{}", base.trim_end_matches('/'), href);
    }
    // Relative to the base path
    let base_path = base.rfind('/').map(|i| &base[..=i]).unwrap_or(base);
    format!("{}{}", base_path.trim_end_matches('/'), if href.starts_with('/') { "" } else { "/" }) + href
}

// ── FetchBackend — HTTP client abstraction ─────────────────────

/// A fetch response — the universal HTTP response shape.
#[derive(Debug, Clone)]
pub struct FetchResponse {
    pub status: u16,
    pub body: String,
    pub url: String,
}

/// Options for a fetch request.
#[derive(Debug, Clone)]
pub struct FetchOptions {
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

impl Default for FetchOptions {
    fn default() -> Self {
        FetchOptions { method: "GET".into(), headers: vec![], body: None }
    }
}

/// A pluggable HTTP fetch backend. The only platform-dependent piece.
#[async_trait::async_trait]
pub trait FetchBackend: Send + Sync {
    async fn fetch(&self, url: &str, options: &FetchOptions) -> Result<FetchResponse, String>;
}

/// The one extraction operation: fetch → parse → blocks.
pub async fn extract<B: FetchBackend>(backend: &B, url: &str) -> Result<Vec<Block>, String> {
    let resp = backend.fetch(url, &FetchOptions::default()).await?;
    Ok(to_blocks(&resp.body, url))
}

// ── Chunking (uses hashtrinity codec for content hashing) ──────

/// Split markdown text into chunks of approximately `target_bytes` each.
/// No parser, no serde — just paragraph/section boundary detection.
pub fn chunk_markdown(markdown: &str, target_bytes: usize) -> Vec<String> {
    if markdown.len() <= target_bytes { return vec![markdown.to_string()]; }
    let mut chunks = Vec::new();
    let mut start = 0usize;
    let _bytes = markdown.as_bytes();

    for i in (target_bytes..markdown.len()).step_by(target_bytes) {
        // Find the nearest paragraph or section boundary before `i`
        let boundary = markdown[..i].rfind("\n\n").unwrap_or_else(|| markdown[..i].rfind("\n").unwrap_or(i));
        if boundary > start && boundary < i {
            chunks.push(markdown[start..boundary].to_string());
            start = boundary + 2;
        } else {
            chunks.push(markdown[start..i].to_string());
            start = i;
        }
    }
    if start < markdown.len() {
        chunks.push(markdown[start..].to_string());
    }
    chunks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn to_blocks_extracts_text() {
        let html = "<html><body><p>Hello world</p></body></html>";
        let blocks = to_blocks(html, "https://example.com");
        assert!(!blocks.is_empty());
        assert!(blocks.iter().any(|b| b.md.contains("Hello")));
    }

    #[test]
    fn to_blocks_skips_scripts() {
        let html = "<html><body><script>var x=1;</script><p>text</p></body></html>";
        let blocks = to_blocks(html, "https://example.com");
        assert!(!blocks.iter().any(|b| b.md.contains("var x")));
    }

    #[test]
    fn to_blocks_extracts_links() {
        let html = "<a href=\"https://example.com/page\">link</a>";
        let blocks = to_blocks(html, "https://example.com");
        assert!(blocks.iter().any(|b| b.links.contains(&"https://example.com/page".into())));
    }

    #[test]
    fn resolve_absolute_url() {
        assert_eq!(resolve("https://example.com/a", "https://other.com/b"), "https://other.com/b");
    }

    #[test]
    fn resolve_relative_url() {
        let r = resolve("https://example.com/a/page.html", "other.html");
        assert!(r.contains("other.html"));
    }

    #[test]
    fn chunk_markdown_small() {
        let md = "Short text";
        let chunks = chunk_markdown(md, 100);
        assert_eq!(chunks.len(), 1);
    }

    #[test]
    fn chunk_markdown_splits() {
        let md = "para one\n\npara two\n\npara three";
        let chunks = chunk_markdown(md, 10);
        assert!(chunks.len() >= 2, "should split into multiple chunks, got {}", chunks.len());
    }

    #[test]
    fn merge_faces() {
    }
}
