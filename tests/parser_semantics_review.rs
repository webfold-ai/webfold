use webfold::{render, to_blocks};

fn markdown(html: &str) -> String {
    render(&to_blocks(html, "https://example.test/"), None, 1).0
}

#[test]
fn less_than_followed_by_non_tag_start_is_literal_text() {
    assert_eq!(markdown("<p>2 < 3 and 4 > 1</p>"), "2 < 3 and 4 > 1");
    assert_eq!(markdown("<p>α < β and <3</p>"), "α < β and <3");
    assert_eq!(markdown("<p>Trailing <</p>"), "Trailing <");
    assert_eq!(markdown("<div hidden>2 < 3</div><p>Visible</p>"), "Visible");
}

#[test]
fn slash_does_not_self_close_html_raw_text_elements() {
    for html in [
        "<script/>SECRET</script><p>Visible</p>",
        "<style/>SECRET</style><p>Visible</p>",
        "<script />SECRET</scripture>MORE</script><p>Visible</p>",
    ] {
        assert_eq!(markdown(html), "Visible");
    }
}

#[test]
fn hydration_body_does_not_inherit_headline_markers() {
    assert_eq!(
        markdown(
            r#"<script type="application/ld+json">{"headline":"Title","articleBody":"Body"}</script>"#
        ),
        "# Title\n\nBody"
    );
}

#[cfg(feature = "native")]
#[test]
fn jsonld_description_and_body_are_distinct_plain_blocks() {
    assert_eq!(
        markdown(
            r#"<script type="application/ld+json">{"headline":"Title","description":"Description","articleBody":"Body"}</script>"#
        ),
        "# Title\n\nDescription\n\nBody"
    );
}
