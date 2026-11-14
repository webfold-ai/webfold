//! Stateless local DOM and screenshot operations over the shared native parser/renderer.
use serde_json::json;

pub fn dom(html: &str) -> serde_json::Value {
    let document = webfold::dom::parser::build_dom_tree(html, "https://worker.invalid/");
    json!({"html": document.serialize_html(), "elements": document.elements.len(),
        "title": document.title, "scripts_executed": false})
}

pub fn screenshot(html: &str) -> Result<Vec<u8>, String> {
    if html.len() > 64 * 1024 {
        return Err("screenshot input exceeds 64 KiB".into());
    }
    let document = webfold::dom::parser::build_dom_tree(html, "https://worker.invalid/");
    let options = webfold::render::RenderOptions {
        viewport_w: 320,
        viewport_h: 240,
        ..Default::default()
    };
    webfold::render::render_page(&document, None, &options)
        .map(|image| image.bytes)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_parser_preserves_dom_and_style() {
        let value = dom("<html><head><title>Worker</title><style>p {color:red}</style></head><body><p>Hello</p></body></html>");
        assert_eq!(value["title"], "Worker");
        assert!(value["html"].as_str().unwrap().contains("color:red"));
        assert!(value["html"].as_str().unwrap().contains("Hello"));
    }

    #[test]
    fn native_renderer_produces_png_and_obeys_css_inside_portable_core() {
        let first =
            screenshot("<html><body style='background:red'><p>Hello</p></body></html>").unwrap();
        let second =
            screenshot("<html><body style='background:blue'><p>Hello</p></body></html>").unwrap();
        assert!(first.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(first != second, "CSS must affect the rendered pixels");
        assert!(screenshot(&"x".repeat(64 * 1024 + 1)).is_err());
    }
}
