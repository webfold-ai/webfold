use webfold::{render, to_blocks};

fn markdown(html: &str) -> String {
    render(
        &to_blocks(html, "https://www.sttark.com/blog/page"),
        None,
        1,
    )
    .0
}

#[cfg(feature = "native")]
fn page(nodes: serde_json::Value) -> String {
    let value = serde_json::json!({"version":1,"status":"active","is_published":true,"page_type":"post","content":{"version":1,"nodes":nodes}});
    // HTML raw-text ends on literal </script>, even inside a JavaScript string.
    let json = value.to_string().replace('<', "\\u003c");
    format!("<script>window.CMS_PAGE = {json};</script>")
}

#[cfg(feature = "native")]
#[test]
fn frozen_cms_article_keeps_ordered_sections_links_and_images() {
    let md = markdown(include_str!(
        "../tests/fixtures/review/live-pages/static/page-16/input.html"
    ));
    let mut tail = md.as_str();
    for literal in [
        "# What is die cutting in custom packaging?",
        "A versatile process used extensively in the packaging industry",
        "## The Basics of Die Cutting",
        "### What is a Die?",
        "## Types of Die Cutting",
        "## Die Cut Stickers and Labels",
        "## Die Cutting for Folding Cartons",
    ] {
        let at = tail
            .find(literal)
            .unwrap_or_else(|| panic!("missing ordered article literal: {literal}"));
        tail = &tail[at + literal.len()..];
    }
    assert!(
        md.contains("[roll labels](https://www.sttark.com/labels/label-types/custom-roll-labels)")
    );
    assert!(md.contains("![metal die on rotary die cutting machine](https://www.sttark.com/uploads/2024/07/die-cutting-blog-header.jpg)"));
    assert!(!md.contains("window.CMS_SESSION"));
}

#[cfg(feature = "native")]
#[test]
fn typed_children_remain_literal_ordered_and_respect_hidden_regions() {
    let html = page(serde_json::json!([
        {"type":"p","children":["Before <script>literal</script> & ",{"type":"a","props":{"href":"/next"},"children":["Next"]}," after."]},
        {"type":"div","props":{"hidden":true},"children":["Hidden secret"]},
        {"type":"nav","children":["Navigation secret"]}
    ]));
    assert_eq!(
        markdown(&html),
        "Before <script>literal</script> & [Next](https://www.sttark.com/next) after."
    );
}

#[cfg(feature = "native")]
#[test]
fn comments_strings_expressions_and_unknown_schemas_are_not_page_data() {
    let valid = page(serde_json::json!([{"type":"p","children":["Article secret"]}]));
    let script = valid
        .strip_prefix("<script>")
        .unwrap()
        .strip_suffix("</script>")
        .unwrap();
    for html in [
        format!("<script>// {script}</script>"),
        format!("<script>/* {script} */</script>"),
        format!("<script>const text = `{script}`;</script>"),
        valid
            .replace(" = {", " = makePage({")
            .replace(";</script>", ");</script>"),
        valid.replace("\"version\":1", "\"version\":2"),
        page(serde_json::json!([{"type":"UnknownComponent","children":["Article secret"]}])),
        format!("<nav>{valid}</nav>"),
        format!("<div hidden>{valid}</div>"),
        valid.replace("<script>", "<script src='/external.js'>"),
        page(
            serde_json::json!([{"type":"div","props":{"style":{"display":"none"}},"children":["Article secret"]}]),
        ),
    ] {
        assert!(
            markdown(&html).is_empty(),
            "unsupported/hidden payload leaked: {html}"
        );
    }
}

#[cfg(feature = "native")]
#[test]
fn script_and_escaped_output_caps_refuse_without_partial_text() {
    let huge = page(serde_json::json!([{"type":"p","children":["x".repeat(4 * 1024 * 1024)]}]));
    assert!(markdown(&huge).is_empty());
    let amplified =
        page(serde_json::json!([{"type":"p","children":["&".repeat(2 * 1024 * 1024)]}]));
    assert!(markdown(&amplified).is_empty());
}

#[cfg(feature = "native")]
#[test]
fn deep_or_oversized_trees_refuse_the_whole_payload() {
    let mut node = serde_json::json!("Article secret");
    for _ in 0..33 {
        node = serde_json::json!({"type":"div","children":[node]});
    }
    assert!(markdown(&page(serde_json::json!([node]))).is_empty());
    let many: Vec<_> = (0..10_001)
        .map(|_| serde_json::json!({"type":"p","children":["x"]}))
        .collect();
    assert!(markdown(&page(serde_json::json!(many))).is_empty());
}

#[cfg(not(feature = "native"))]
#[test]
fn cms_tree_recovery_is_explicitly_unavailable_without_native_json() {
    assert!(markdown(include_str!(
        "../tests/fixtures/review/live-pages/static/page-16/input.html"
    ))
    .is_empty());
}

#[cfg(feature = "native")]
#[test]
fn empty_and_boolean_external_script_attributes_exclude_inline_bodies() {
    let valid = page(serde_json::json!([{"type":"p","children":["Article secret"]}]));
    for open in ["<script src=''>", "<script src>", "<script SRC=''>"] {
        assert!(
            markdown(&valid.replace("<script>", open)).is_empty(),
            "inline body admitted by {open}"
        );
    }
}

#[cfg(feature = "native")]
#[test]
fn nested_template_literal_text_does_not_become_a_page_assignment() {
    let valid = page(serde_json::json!([{"type":"p","children":["Article secret"]}]));
    let script = valid
        .strip_prefix("<script>")
        .unwrap()
        .strip_suffix("</script>")
        .unwrap();
    let html = format!("<script>const text = `prefix ${{`; {script}`}} suffix`;</script>");
    assert!(markdown(&html).is_empty());
}

#[cfg(feature = "native")]
#[test]
fn cms_assignments_require_a_javascript_script_type() {
    let valid = page(serde_json::json!([{"type":"p","children":["Article body"]}]));
    for typ in ["application/json", "text/plain", "application/ld+json"] {
        assert!(markdown(&valid.replace("<script>", &format!("<script type='{typ}'>"))).is_empty());
    }
    for typ in ["text/javascript", "application/javascript", "module"] {
        assert_eq!(
            markdown(&valid.replace("<script>", &format!("<script type='{typ}'>"))),
            "Article body"
        );
    }
}

#[cfg(feature = "native")]
#[test]
fn html_open_comment_does_not_authorise_a_literal_assignment() {
    let valid = page(serde_json::json!([{"type":"p","children":["Comment secret"]}]));
    let script = valid.strip_prefix("<script>").unwrap();
    for prefix in ["<!-- ; ", "\n  <!-- ; "] {
        assert!(markdown(&format!("<script>{prefix}{script}")).is_empty());
    }
}

#[cfg(feature = "native")]
#[test]
fn html_close_comment_does_not_authorise_a_literal_assignment() {
    let valid = page(serde_json::json!([{"type":"p","children":["Comment secret"]}]));
    let script = valid.strip_prefix("<script>").unwrap();
    for prefix in ["\n--> ; ", "\r\n  --> ; "] {
        assert!(markdown(&format!("<script>{prefix}{script}")).is_empty());
    }
}

#[cfg(feature = "native")]
#[test]
fn quoted_legacy_markers_do_not_refuse_a_real_assignment() {
    let valid = page(serde_json::json!([{"type":"p","children":["Article body"]}]));
    let script = valid.strip_prefix("<script>").unwrap();
    assert_eq!(
        markdown(&format!("<script>const text = '<!-- ; -->'; {script}")),
        "Article body"
    );
}
