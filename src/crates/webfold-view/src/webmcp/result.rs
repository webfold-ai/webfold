// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.

//! Read JSON-LD responses from a completed destination document.

use crate::dom::Document;

use super::forms::{is_tag, subtree, text_content};

/// Collect parseable JSON-LD scripts under `root` (inclusive) in document order, as a JSON
/// array. Legacy JSON comments are accepted for Chromium compatibility.
pub fn navigation_result(doc: &Document, root: usize) -> String {
    let mut results: Vec<serde_json::Value> = Vec::new();
    for idx in subtree(doc, root) {
        let Some(element) = doc.elements.get(idx) else {
            continue;
        };
        if !is_tag(element, "script") || element.attr("type") != Some("application/ld+json") {
            continue;
        }
        let text = text_content(doc, idx);
        if let Ok(value) = serde_json::from_str(&strip_json_comments(&text)) {
            results.push(value);
        }
    }
    serde_json::to_string(&results).expect("JSON-LD result")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dom::Document;
    use serde_json::json;

    /// Through the real parser: JSON-LD scripts reach the DOM; executable ones do not.
    #[test]
    fn parsed_documents_expose_json_ld() {
        let doc = crate::headless::build_dom_tree(
            "<html><head><script type=\"application/ld+json\">{\"@type\":\"Article\"}</script>\
             <script>var hidden = 1;</script></head><body><p>x</p></body></html>",
            "http://test/",
        );
        let root = doc.document_element.expect("document element");
        let out: serde_json::Value =
            serde_json::from_str(&navigation_result(&doc, root)).expect("result is JSON");
        assert_eq!(out, json!([{"@type": "Article"}]));
        let scripts = doc.elements.iter().filter(|e| is_tag(e, "script")).count();
        assert_eq!(scripts, 1, "only the JSON-LD script is materialized");
    }

    #[test]
    fn json_ld_scripts_are_collected_in_document_order() {
        // Built through the Document API to cover script types and comment handling the
        // parser test above does not.
        let mut doc = Document::new("http://test/");
        let html = doc.create_element("html");
        doc.document_element = Some(html);
        let head = doc.create_element("head");
        doc.append_child(html, head);
        for (script_type, body) in [
            (
                "application/ld+json",
                "{\"@type\":\"Product\", // note\n  \"name\":\"Kettle\"}",
            ),
            ("text/javascript", "var x = 1;"),
            (
                "application/ld+json",
                "{\"url\":\"https://x.test/a//b\" /* c */}",
            ),
            ("application/ld+json", "{not json}"),
        ] {
            let script = doc.create_element("script");
            doc.set_attribute(script, "type", Some(script_type));
            let text = doc.create_text_node(body);
            doc.append_text_child(script, text);
            doc.append_child(head, script);
        }
        let out: serde_json::Value =
            serde_json::from_str(&navigation_result(&doc, html)).expect("result is JSON");
        assert_eq!(
            out,
            json!([
                {"@type": "Product", "name": "Kettle"},
                {"url": "https://x.test/a//b"}
            ])
        );
    }
}

// Chromium's legacy JSON-LD parser accepts comments, but JSON strings must keep literal
// comment markers and escaped quotes. Comment bytes are replaced with spaces, so the
// result stays valid UTF-8. An unterminated block comment yields an empty string.
fn strip_json_comments(text: &str) -> String {
    let mut bytes = text.as_bytes().to_vec();
    let mut index = 0;
    let mut quoted = false;
    while index < bytes.len() {
        match bytes[index] {
            b'\\' if quoted => {
                index += 2;
                continue;
            }
            b'"' => quoted = !quoted,
            b'/' if !quoted && bytes.get(index + 1) == Some(&b'/') => {
                while index < bytes.len() && bytes[index] != b'\n' {
                    bytes[index] = b' ';
                    index += 1;
                }
                continue;
            }
            b'/' if !quoted && bytes.get(index + 1) == Some(&b'*') => {
                bytes[index] = b' ';
                bytes[index + 1] = b' ';
                index += 2;
                while index + 1 < bytes.len() && !(bytes[index] == b'*' && bytes[index + 1] == b'/')
                {
                    bytes[index] = b' ';
                    index += 1;
                }
                if index + 1 >= bytes.len() {
                    return String::new();
                }
                bytes[index] = b' ';
                bytes[index + 1] = b' ';
                index += 2;
                continue;
            }
            _ => {}
        }
        index += 1;
    }
    String::from_utf8(bytes).unwrap_or_default()
}
