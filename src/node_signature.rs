//! Versioned, content-addressed signatures for parsed HTML subtrees.
//!
//! The parser is Webfold's existing arena parser. IDs are positions in that
//! parse, while signatures remain stable when unrelated siblings are inserted.
//! V1 commits to tag, selected stable attributes, normalized text, and ordered
//! child signatures. It deliberately ignores style and event-handler attributes.

#[path = "htmlfold/dom.rs"]
mod arena;

use arena::{NodeData, NodeId};

pub const VERSION: u8 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeSignature {
    pub node_id: NodeId,
    pub tag: String,
    pub digest: [u8; 32],
}

fn field(buffer: &mut Vec<u8>, value: &[u8]) {
    buffer.extend_from_slice(&(value.len() as u64).to_le_bytes());
    buffer.extend_from_slice(value);
}

fn normalized_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// One postorder pass, O(nodes + retained text). Empty, whitespace-only
/// subtrees receive no signature. The parser is best-effort HTML, so malformed
/// HTML may have a different tree from a browser's HTML5 parser.
pub fn signatures(html: &str) -> Vec<NodeSignature> {
    let dom = arena::parse(html);
    let mut hashes: Vec<Option<[u8; 32]>> = vec![None; dom.nodes.len()];
    let mut out = Vec::new();
    for id in (0..dom.nodes.len()).rev() {
        let node = dom.node(id);
        let (tag, attrs) = match &node.data {
            NodeData::Element { tag, attrs } => (tag, attrs),
            _ => continue,
        };
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"webfold-node-signature\0");
        bytes.push(VERSION);
        field(&mut bytes, tag.as_bytes());
        for key in ["id", "class", "role", "aria-label", "data-testid"] {
            if let Some((_, value)) = attrs.iter().find(|(name, _)| name == key) {
                field(&mut bytes, key.as_bytes());
                field(&mut bytes, normalized_text(value).as_bytes());
            }
        }
        let mut has_content = false;
        for child in &node.children {
            match &dom.node(*child).data {
                NodeData::Text(text) => {
                    let text = normalized_text(text);
                    if !text.is_empty() {
                        field(&mut bytes, b"text");
                        field(&mut bytes, text.as_bytes());
                        has_content = true;
                    }
                }
                NodeData::Element { .. } => {
                    if let Some(digest) = hashes[*child] {
                        field(&mut bytes, b"child");
                        field(&mut bytes, &digest);
                        has_content = true;
                    }
                }
                NodeData::Document => {}
            }
        }
        if has_content {
            let digest = apeiron::map::hashtrinity::crypto::blake3::blake3(&bytes);
            hashes[id] = Some(digest);
            out.push(NodeSignature {
                node_id: id,
                tag: tag.clone(),
                digest,
            });
        }
    }
    out.reverse();
    out
}

pub fn hex(digest: &[u8; 32]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for &byte in digest {
        out.push(DIGITS[(byte >> 4) as usize] as char);
        out.push(DIGITS[(byte & 15) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(html: &str) -> [u8; 32] {
        signatures(html)
            .into_iter()
            .find(|n| n.tag == "p")
            .unwrap()
            .digest
    }

    #[test]
    fn unrelated_sibling_and_whitespace_do_not_change_node() {
        assert_eq!(
            p("<main><p class='story'>hello world</p></main>"),
            p("<main><aside>new</aside><p class='story'>hello   world</p></main>")
        );
    }

    #[test]
    fn content_and_identity_change_node() {
        assert_ne!(p("<p id='a'>hello</p>"), p("<p id='a'>goodbye</p>"));
        assert_ne!(p("<p id='a'>hello</p>"), p("<p id='b'>hello</p>"));
    }

    #[test]
    fn empty_subtree_has_no_signature() {
        assert!(signatures("<div><p>   </p></div>").is_empty());
    }
}
