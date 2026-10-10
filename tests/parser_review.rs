//! Regression contracts for the scanner failures retained by the parser review.

use webfold::{links, render, resolve, to_blocks};

fn markdown(html: &str) -> String {
    render(&to_blocks(html, "https://example.test/"), None, 1).0
}

#[test]
fn hidden_subtrees_keep_same_tag_descendants_contained() {
    for html in [
        "<div hidden><div>hidden inner</div>SECRET</div><p>visible</p>",
        "<DIV HIDDEN><Div><div>inner</div>middle</Div>SECRET</DIV><P>visible</P>",
        "<div aria-hidden='true'><div><span>inner</span></div>SECRET</div><p>visible</p>",
        "<div style='display:none'><div></div>SECRET</div><p>visible</p>",
        "<div hidden><br><img src='x'><input><div/>SECRET</div><p>visible</p>",
        "<div hidden><nav></nav><form id='aspnetForm'></form>SECRET</div><p>visible</p>",
        "<div hidden><div></section>inner</div>SECRET</div><p>visible</p>",
        "<form hidden id='aspnetForm'><div>SECRET</div></form><p>visible</p>",
    ] {
        assert_eq!(markdown(html), "visible", "input: {html}");
    }
    assert_eq!(markdown("<p>before</p><div hidden>SECRET"), "before");
    assert_eq!(markdown("<div hidden/><p>visible</p>"), "visible");
    assert_eq!(markdown("<input hidden><p>visible</p>"), "visible");
    assert_eq!(
        markdown("<div data-hidden='true'><p>visible</p></div>"),
        "visible"
    );
}

#[test]
fn tag_terminators_respect_quoted_attribute_values() {
    for html in [
        "<p title=\"a > b\">visible</p>",
        "<p title='a > b'>visible</p>",
        "<p title = \"a > b\" data-value='c > d'>visible</p>",
        "<p title=don't>visible</p>",
        "<p title=a=b>visible</p>",
        "<p title='a / > b'>visible</p>",
    ] {
        assert_eq!(markdown(html), "visible", "input: {html}");
    }
    assert_eq!(
        markdown("<a href='https://example.test/path?x=>'>visible</a>"),
        "[visible](https://example.test/path?x=>)"
    );
    assert_eq!(
        markdown("<p>before</p><p title='unfinished > SECRET"),
        "before"
    );
}

#[test]
fn tag_names_preserve_structure_without_ascii_case_differences() {
    assert_eq!(markdown("<H1>Title</H1><P>Text</P>"), "# Title\n\nText");
    let lower = "<h2>Title</h2><p><strong>Bold</strong> <em>Italic</em> <a href='/path'>Link</a></p><ul><li>Item</li></ul><blockquote><p>Quote</p></blockquote><pre><code>literal</code></pre>";
    let upper = "<H2>Title</H2><P><STRONG>Bold</STRONG> <EM>Italic</EM> <A HREF='/path'>Link</A></P><UL><LI>Item</LI></UL><BLOCKQUOTE><P>Quote</P></BLOCKQUOTE><PRE><CODE>literal</CODE></PRE>";
    assert_eq!(markdown(upper), markdown(lower));
    assert_eq!(
        markdown("<h6>Title</H6><P>Text</p>"),
        "###### Title\n\nText"
    );
    assert_eq!(markdown("<h7>Text</h7>"), "Text");
}

#[test]
fn raw_text_close_requires_a_tag_name_delimiter() {
    for html in [
        "<script>hidden</scripture>SECRET</script><p>visible</p>",
        "<script>hidden</script-x>SECRET</script><p>visible</p>",
        "<script>hidden</script=bad>SECRET</script><p>visible</p>",
        "<style>hidden</stylesheet>SECRET</style><p>visible</p>",
        "<SCRIPT>hidden</SCRIPTURE>SECRET</sCrIpT><P>visible</P>",
        "<script>hidden</script ><p>visible</p>",
        "<script>hidden</script/><p>visible</p>",
        "<script>hidden</script\x0c><p>visible</p>",
    ] {
        assert_eq!(markdown(html), "visible", "input: {html}");
    }
    assert_eq!(
        markdown("<p>before</p><script>SECRET</scripture>tail"),
        "before"
    );
    assert_eq!(markdown("<script>SECRET</script"), "");
}

#[test]
fn hidden_scripts_do_not_supply_hydration_content() {
    for html in [
        r#"<div hidden><script type="application/ld+json">{"headline":"SECRET"}</script></div><p>visible</p>"#,
        r#"<script hidden type="application/ld+json">{"headline":"SECRET"}</script><p>visible</p>"#,
    ] {
        assert_eq!(markdown(html), "visible", "input: {html}");
    }
    assert_eq!(
        markdown(r#"<script type="application/ld+json">{"headline":"Title"}</script>"#),
        "# Title"
    );
}

#[test]
fn relative_references_join_the_base_directory_once() {
    for (base, expected) in [
        ("https://example.test", "https://example.test/path"),
        ("https://example.test/", "https://example.test/path"),
        ("https://example.test/page", "https://example.test/path"),
        ("https://example.test/dir/", "https://example.test/dir/path"),
        (
            "https://example.test/dir/page",
            "https://example.test/dir/path",
        ),
        (
            "https://example.test/page?old=/value#fragment",
            "https://example.test/path",
        ),
        (
            "https://example.test?old=/value",
            "https://example.test/path",
        ),
    ] {
        assert_eq!(resolve(base, "path"), expected, "base: {base}");
        assert_eq!(resolve(base, "/path"), "https://example.test/path");
    }
}

#[test]
fn query_fragment_and_explicit_scheme_references_keep_their_contract() {
    assert_eq!(
        resolve(
            "https://example.test/dir/page?old=1#fragment",
            "?new=2#next"
        ),
        "https://example.test/dir/page?new=2#next"
    );
    assert_eq!(
        resolve("https://example.test/", "?new=2"),
        "https://example.test/?new=2"
    );
    assert_eq!(
        resolve("https://example.test/dir/page", "#fragment"),
        "#fragment"
    );
    assert_eq!(resolve("https://example.test/dir/page", ""), "");
    for reference in [
        "https://other.test/path",
        "HTTP://other.test/path",
        "//cdn.test/path",
        "data:text/html,content",
        "DATA:text/html,content",
        "blob:https://other.test/id",
        "file:///tmp/item",
        "javascript:void(0)",
        "JavaScript:void(0)",
        "mailto:address@example.test",
        "tel:+123456789",
        "about:blank",
        "ftp://other.test/path",
    ] {
        assert_eq!(resolve("https://example.test/", reference), reference);
    }
}

#[test]
fn extraction_links_and_images_use_repaired_relative_references() {
    let blocks = to_blocks(
        "<p><a href='path'>Link</a> <a href='?page=2'>Query</a> <img src='image.png' alt='Image'></p>",
        "https://example.test/",
    );
    assert_eq!(
        render(&blocks, None, 1).0,
        "[Link](https://example.test/path) [Query](https://example.test/?page=2) ![Image](https://example.test/image.png)"
    );
    assert_eq!(
        links(&blocks),
        vec!["https://example.test/path", "https://example.test/?page=2"]
    );
}
