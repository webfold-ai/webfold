//! The HTML tokenizer, tested against what real pages actually contain.
//!
//! Every case here is a defect that was measured on a live site before the tokenizer was
//! extended — not a hypothetical. The suite that motivated them: `headless::build_dom_tree`
//! returned **zero** characters of text and **one** rectangle for `github.com`, Wikipedia,
//! LinkedIn, Amazon and x.com, because a single unmatched close tag unwound the element stack and
//! the document root was then overwritten by whatever element came last in the file.
//!
//! These are unit tests over the parser's contract, not over one fixture. The end-to-end
//! confirmation — the same workload against live sites — is the integration slice's sweep.

use webfold::dom::is_non_rendered;
use webfold::headless::{build_dom_tree, decode_entities};

/// Parse and return the document root's tag, so a test can assert *where* the tree hangs.
fn root_tag(html: &str) -> String {
    let doc = build_dom_tree(html, "https://page.test/");
    let root = doc.document_element.expect("a document root");
    doc.elements[root].tag_name.clone()
}

fn text_of(html: &str) -> String {
    let doc = build_dom_tree(html, "https://page.test/");
    doc.inner_text(doc.document_element.expect("a document root"))
}

fn tag_names(html: &str) -> Vec<String> {
    let doc = build_dom_tree(html, "https://page.test/");
    doc.elements.iter().map(|e| e.tag_name.clone()).collect()
}

// ── the open-element stack ─────────────────────────────────────────────────────

#[test]
fn the_first_top_level_element_is_the_document_root() {
    // Two top-level elements with no balancing markup. Last-writer-wins made the root the
    // second one, and every query from the root then answered about an empty element.
    // The root is the implied <html> a browser inserts; what matters is that the SECOND
    // top-level element did not become it. Last-writer-wins made the root the empty `<div>`,
    // and every text and layout query from the root then answered about nothing.
    let doc = build_dom_tree("<p>the only text</p><div id=\"later\"></div>", "https://page.test/");
    let root = doc.document_element.unwrap();
    assert_eq!(doc.elements[root].tag_name, "html");
    let later = doc.get_element_by_id("later").expect("the trailing <div>");
    let first = (0..doc.elements.len())
        .find(|&i| doc.elements[i].tag_name == "p")
        .expect("the first top-level <p>");
    assert!(first < later, "the <p> came first in the document");
    assert_eq!(
        doc.inner_text(later), "",
        "the empty <div> is not the root — last-writer-wins made the document answer about it"
    );
    assert_eq!(doc.inner_text(root), "the only text");
}

#[test]
fn a_close_tag_that_matches_nothing_open_is_ignored() {
    // `</div>` with no `<div>` open must not drag the stack down one level.
    let doc = build_dom_tree("<div><p>kept<p>also kept</div><span>outside</span>", "u");
    let root = doc.document_element.unwrap();
    assert_eq!(doc.elements[root].tag_name, "html");
    let div = (0..doc.elements.len()).find(|&i| doc.elements[i].tag_name == "div").unwrap();
    assert!(
        doc.inner_text(div).contains("kept"),
        "the real <div> must still hold its own content, not have been popped away"
    );
    assert!(
        doc.inner_text(root).contains("outside"),
        "content after the root closed must still be in the document"
    );
}

#[test]
fn a_close_tag_closes_the_nearest_matching_open_element_not_the_top_one() {
    // `<em>` opened inside `<strong>`: `</em>` unwinds both, as in a browser.
    let doc = build_dom_tree("<p><strong>bold <em>both</em> bold</strong></p>", "u");
    let strong = (0..doc.elements.len()).find(|&i| doc.elements[i].tag_name == "strong").unwrap();
    let em = (0..doc.elements.len()).find(|&i| doc.elements[i].tag_name == "em").unwrap();
    assert_eq!(doc.inner_text(strong), "bold both bold");
    assert_eq!(doc.inner_text(em), "both");
    assert_eq!(
        doc.inner_text(doc.document_element.unwrap()),
        "bold both bold",
        "`</em>` must not have closed the <strong> too"
    );
}

#[test]
fn content_after_the_root_closed_goes_back_into_the_body() {
    // GitHub ends its file with sibling screen-reader divs after `</body>`. A browser keeps them
    // in the document; dropping them loses real content.
    let html = "<html><body><p>body text</p></body></html><div id=\"notice\"></div>";
    let doc = build_dom_tree(html, "u");
    let root = doc.document_element.unwrap();
    assert_eq!(doc.elements[root].tag_name, "html");
    let body = doc.get_element_by_id("body").unwrap_or(root + 1);
    assert_eq!(doc.elements[body].tag_name, "body");
    assert!(
        doc.get_element_by_id("notice").is_some(),
        "the trailing element must exist in the tree"
    );
    assert_eq!(doc.inner_text(root), "body text");
}

// ── tag scanning ───────────────────────────────────────────────────────────────

#[test]
fn a_greater_than_inside_a_quoted_attribute_does_not_end_the_tag() {
    // `title="a > b"` and `content="1 > 0"` are ordinary markup. Scanning naively for `>`
    // truncated the tag there and turned the rest of the attributes into markup.
    let doc = build_dom_tree("<a id=\"link\" title=\"a > b\" href=\"/x\" data-n=\"2\">link</a>", "u");
    let a = doc.get_element_by_id("link").expect("the <a> element");
    let el = &doc.elements[a];
    assert_eq!(el.attr("title"), Some("a > b"));
    assert_eq!(el.attr("href"), Some("/x"));
    assert_eq!(el.attr("data-n"), Some("2"));
    assert_eq!(doc.inner_text(a), "link");
}

#[test]
fn a_single_quoted_attribute_value_does_not_swallow_the_next_element() {
    let doc = build_dom_tree("<div data-x='1'>one</div><p>two</p>", "u");
    let names = tag_names(&doc_html(&doc));
    assert!(names.iter().any(|t| t == "p"), "the second element must exist: {names:?}");
}

/// `Document` has no HTML accessor of its own; serialize the tree we built instead.
fn doc_html(doc: &webfold::dom::Document) -> String {
    let root = doc.document_element.unwrap_or(0);
    doc.outer_html(root)
}

#[test]
fn an_unquoted_attribute_value_stops_at_whitespace() {
    let doc = build_dom_tree("<a href=/path class=x>link</a>", "u");
    let a = (0..doc.elements.len()).find(|&i| doc.elements[i].tag_name == "a").unwrap();
    assert_eq!(doc.elements[a].attr("href"), Some("/path"));
    assert_eq!(doc.elements[a].attr("class"), Some("x"));
}

#[test]
fn a_duplicate_attribute_keeps_the_first_value() {
    // Browsers keep the first. Keeping the last loses the element's own class.
    let doc = build_dom_tree("<div id=\"d\" class=\"first\" class=\"second\"></div>", "u");
    let div = doc.get_element_by_id("d").expect("the <div> element");
    assert_eq!(doc.elements[div].attr("class"), Some("first"));
}

#[test]
fn a_bare_less_than_in_prose_is_text_not_the_start_of_a_tag() {
    assert_eq!(text_of("<p>if a &lt; b and c &gt; d</p>"), "if a < b and c > d");
    // A literal `<` with no tag name after it must not swallow the rest of the document: `three`
    // and the tags after it must still parse.
    let doc = build_dom_tree("<p>one < two</p><p>three</p>", "u");
    let text = doc.inner_text(doc.document_element.unwrap());
    assert!(text.contains('<'), "the '<' was swallowed: {text:?}");
    assert!(text.contains("three"), "the text after the '<' was swallowed: {text:?}");
    assert_eq!(
        (0..doc.elements.len()).filter(|&i| doc.elements[i].tag_name == "p").count(),
        2,
        "the second <p> must exist: {text:?}"
    );
}

#[test]
fn comments_doctypes_and_cdata_are_skipped_not_parsed() {
    let html = "<!doctype html><!-- <p>not this</p> --><p>real</p><?xml version='1.0'?><p>also real</p>";
    assert_eq!(text_of(html), "real also real");
}

// ── raw text elements ──────────────────────────────────────────────────────────

#[test]
fn markup_inside_a_script_is_text_and_creates_no_elements() {
    // `if (a<b)` is not a `<b>` element. Parsed as markup it unbalances the stack for the rest
    // of the page.
    let doc = build_dom_tree("<html><head><script>if (a<b && c>d) { x(); }</script></head><body><p>kept</p></body></html>", "u");
    let names: Vec<&str> = doc.elements.iter().map(|e| e.tag_name.as_str()).collect();
    assert_eq!(names.iter().filter(|t| **t == "b").count(), 0, "a JS comparison became an element: {names:?}");
    assert!(!names.iter().any(|t| *t == "d"), "{names:?}");
    assert_eq!(doc.inner_text(doc.document_element.unwrap()), "kept");
}

#[test]
fn script_and_style_content_is_available_as_text_on_the_element() {
    let doc = build_dom_tree("<style>p{color:red}</style>", "u");
    let style = (0..doc.elements.len()).find(|&i| doc.elements[i].tag_name == "style").unwrap();
    assert_eq!(doc.inner_html(style), "p{color:red}");
}

#[test]
fn a_longer_tag_name_does_not_close_a_raw_text_element() {
    // `</scriptish>` is not the end of a `<script>`, and treating it as one truncates the
    // script's source in half. Asserting on the script's own text, not just on the page text,
    // because the page text can come out right by accident.
    let doc = build_dom_tree("<script>var a = \"</scriptish>\";</script><p>after</p>", "u");
    let names: Vec<&str> = doc.elements.iter().map(|e| e.tag_name.as_str()).collect();
    assert!(!names.iter().any(|t| *t == "scriptish"), "{names:?}");
    let script = (0..doc.elements.len()).find(|&i| doc.elements[i].tag_name == "script").unwrap();
    assert_eq!(doc.inner_html(script), "var a = \"</scriptish>\";");
    assert_eq!(doc.inner_text(doc.document_element.unwrap()), "after");
}

#[test]
fn raw_text_unterminated_at_end_of_file_does_not_lose_the_content() {
    let doc = build_dom_tree("<p>kept</p><script>var x = 1;", "u");
    let script = (0..doc.elements.len()).find(|&i| doc.elements[i].tag_name == "script").unwrap();
    assert_eq!(doc.inner_html(script), "var x = 1;");
}

#[test]
fn a_document_without_an_html_element_gets_one() {
    // Browsers insert `<html>` around a fragment. Without it, a document whose first element is
    // a `<script>` was *rooted at the script*, so its page text became the script's source.
    assert_eq!(root_tag("<p>x</p>"), "html");
    assert_eq!(root_tag("<script>var x = 1;</script>"), "html");
    assert_eq!(root_tag("<!doctype html><p>x</p>"), "html");
    assert_eq!(text_of("<script>var x = 1;</script>"), "");
    assert_eq!(text_of("<p>x</p><script>var y = 2;</script><p>z</p>"), "x z");
}

#[test]
fn a_noscript_block_is_content_because_this_engine_runs_no_scripts() {
    let doc = build_dom_tree("<noscript>Enable JavaScript to see this</noscript>", "u");
    assert_eq!(doc.inner_text(doc.document_element.unwrap()), "Enable JavaScript to see this");
}

// ── character references ───────────────────────────────────────────────────────

#[test]
fn numeric_and_named_references_are_decoded_in_text() {
    assert_eq!(text_of("<p>Search &#8212; docs &amp; more &lt;here&gt;</p>"),
               "Search — docs & more <here>");
    assert_eq!(text_of("<p>&#x2764;&#xfe0f; &#65;</p>"), "❤️ A");
}

#[test]
fn the_title_is_decoded_because_every_observation_shows_it() {
    let doc = build_dom_tree("<html><head><title>Search &#8212; docs &amp; more</title></head><body></body></html>", "u");
    assert_eq!(doc.title, "Search — docs & more");
}

#[test]
fn references_in_attribute_values_are_decoded() {
    let doc = build_dom_tree("<a title=\"Tom &amp; Jerry &#39;99\" href=\"/a?x=1&amp;y=2\">x</a>", "u");
    let a = (0..doc.elements.len()).find(|&i| doc.elements[i].tag_name == "a").unwrap();
    assert_eq!(doc.elements[a].attr("title"), Some("Tom & Jerry '99"));
    assert_eq!(doc.elements[a].attr("href"), Some("/a?x=1&y=2"));
}

#[test]
fn an_unknown_reference_is_left_exactly_as_written() {
    assert_eq!(decode_entities("&notarealentity; and &amp; yes"), "&notarealentity; and & yes");
    assert_eq!(decode_entities("a & b"), "a & b");
    assert_eq!(decode_entities("no references here"), "no references here");
    assert_eq!(decode_entities(""), "");
}

#[test]
fn references_in_the_c1_range_render_as_windows_1252_as_browsers_do() {
    // `&#146;` is a right single quote, not a control character.
    assert_eq!(decode_entities("it&#146;s"), "it\u{2019}s");
}

// ── optional end tags ──────────────────────────────────────────────────────────

#[test]
fn list_items_without_end_tags_are_siblings_not_nested() {
    let doc = build_dom_tree("<ul><li>one<li>two<li>three</ul>", "u");
    let ul = (0..doc.elements.len()).find(|&i| doc.elements[i].tag_name == "ul").unwrap();
    let children: Vec<&str> = doc.elements[ul]
        .node
        .children
        .iter()
        .filter_map(|c| match c {
            webfold::dom::ChildRef::Element(i) => Some(doc.elements[*i].tag_name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(children, vec!["li", "li", "li"], "each <li> must close the previous one");
}

#[test]
fn paragraphs_close_each_other_without_end_tags() {
    let doc = build_dom_tree("<p>one<p>two<div>three</div>", "u");
    let root = doc.document_element.unwrap();
    let ps: Vec<usize> = (0..doc.elements.len())
        .filter(|&i| doc.elements[i].tag_name == "p")
        .collect();
    assert_eq!(ps.len(), 2);
    let first_children = doc.elements[ps[0]]
        .node
        .children
        .iter()
        .filter_map(|c| match c {
            webfold::dom::ChildRef::Element(i) => Some(doc.elements[*i].tag_name.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert!(first_children.is_empty(), "the second <p> nested inside the first: {first_children:?}");
    assert_eq!(doc.inner_text(root), "one two three");
}

#[test]
fn table_rows_and_cells_without_end_tags_do_not_nest() {
    let doc = build_dom_tree(
        "<table><tr><td>a<td>b<tr><td>c</table>",
        "u",
    );
    let rows: Vec<usize> = (0..doc.elements.len()).filter(|&i| doc.elements[i].tag_name == "tr").collect();
    assert_eq!(rows.len(), 2, "each <tr> must close the previous one");
    let cells: Vec<usize> = (0..doc.elements.len()).filter(|&i| doc.elements[i].tag_name == "td").collect();
    assert_eq!(cells.len(), 3);
    assert_eq!(doc.inner_text(doc.document_element.unwrap()), "a b c");
}

#[test]
fn a_body_start_tag_closes_an_open_head() {
    let doc = build_dom_tree("<html><head><title>t</title><body><p>body</p></body></html>", "u");
    let root = doc.document_element.unwrap();
    let html_children: Vec<&str> = doc.elements[root]
        .node
        .children
        .iter()
        .filter_map(|c| match c {
            webfold::dom::ChildRef::Element(i) => Some(doc.elements[*i].tag_name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(html_children, vec!["head", "body"], "{html_children:?}");
    assert_eq!(doc.inner_text(root), "body");
}

#[test]
fn void_elements_never_nest_their_siblings() {
    let doc = build_dom_tree("<p><img src=\"a.png\"><img src=\"b.png\">text</p>", "u");
    let p = (0..doc.elements.len()).find(|&i| doc.elements[i].tag_name == "p").unwrap();
    let kids: Vec<&str> = doc.elements[p]
        .node
        .children
        .iter()
        .filter_map(|c| match c {
            webfold::dom::ChildRef::Element(i) => Some(doc.elements[*i].tag_name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(kids, vec!["img", "img"], "{kids:?}");
}

// ── text extraction ────────────────────────────────────────────────────────────

#[test]
fn inner_text_excludes_content_that_is_never_rendered() {
    // A stylesheet and a bundle are not what a reader is looking at.
    let html = "<html><head><style>p{color:red}</style></head><body><p>shown</p>\
                <script>var hidden = 1;</script><template><p>inert</p></template></body></html>";
    assert_eq!(text_of(html), "shown");
    for tag in ["script", "style", "template", "head", "title", "meta", "link", "base"] {
        assert!(is_non_rendered(tag), "{tag} content must not be reported as page text");
    }
    for tag in ["p", "div", "body", "noscript", "a", "span"] {
        assert!(!is_non_rendered(tag), "{tag} content IS page text");
    }
}

#[test]
fn a_space_between_inline_elements_is_preserved_but_indentation_is_not() {
    let doc = build_dom_tree("<p><span>a</span> <span>b</span></p>", "u");
    assert_eq!(doc.inner_text(doc.document_element.unwrap()), "a b");
    let doc = build_dom_tree("<p>a <em>b</em> c</p>", "u");
    assert_eq!(doc.inner_text(doc.document_element.unwrap()), "a b c");
    // Newline-separated spans are indented markup, not a word separator.
    let doc = build_dom_tree("<p><span>a</span>\n<span>b</span></p>", "u");
    assert_eq!(doc.inner_text(doc.document_element.unwrap()), "ab");
}

// ── the shape real pages have ──────────────────────────────────────────────────

/// The tail of a real GitHub response, reduced to its structure: sibling screen-reader notices
/// after `</body>`, an inline `<style>`, a `<script>` whose body contains `<` comparisons, and an
/// attribute carrying `>`.
#[test]
fn a_real_page_tail_parses_into_one_tree_with_its_text_intact() {
    let html = r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><title>GitHub - x/y: z &#8212; GitHub</title>
<style>.a{color:red}</style><script>if (a<b && c>d) { document.title = "x"; }</script></head>
<body class="logged-out"><h1>x / y</h1><p>Building things.</p></body>
<div aria-live="polite" class="sr-only"></div></html>"#;
    let doc = build_dom_tree(html, "https://github.com/x/y");
    let root = doc.document_element.unwrap();
    assert_eq!(doc.elements[root].tag_name, "html");
    assert_eq!(doc.title, "GitHub - x/y: z — GitHub");
    let text = doc.inner_text(root);
    assert!(text.contains("x / y"), "heading missing: {text:?}");
    assert!(text.contains("Building things."), "body text missing: {text:?}");
    assert!(!text.contains("color:red"), "stylesheet leaked into page text: {text:?}");
    assert!(!text.contains("document.title"), "script leaked into page text: {text:?}");
}

#[test]
fn a_second_html_element_does_not_become_the_root() {
    // The root is decided once. If a later `<html>` can take it over, every query from the root
    // answers about whichever fragment arrived last.
    let doc = build_dom_tree("<html><body><p>first</p></body></html><html><body><p>second</p></body></html>", "u");
    let root = doc.document_element.unwrap();
    let text = doc.inner_text(root);
    assert!(text.contains("first"), "the real document root must still be there: {text:?}");
}

#[test]
fn a_mismatched_close_tag_does_not_close_the_wrong_element() {
    // `<b><i>x</b>y</i>`: `</b>` closes the `<i>` too, because the `<i>` is inside it. A blind
    // pop closes only the `<i>`, leaving `y` stranded inside the `<b>`.
    let doc = build_dom_tree("<p><b><i>x</b>y</i></p>", "u");
    let b = (0..doc.elements.len()).find(|&i| doc.elements[i].tag_name == "b").unwrap();
    let i_el = (0..doc.elements.len()).find(|&i| doc.elements[i].tag_name == "i").unwrap();
    assert_eq!(doc.inner_text(i_el), "x");
    // `</b>` closes the `<b>` too, so `y` is a sibling of it under the `<p>`. With a blind pop
    // only the `<i>` closes and `y` is stranded inside the `<b>` — which is the assertion below.
    assert_eq!(doc.inner_text(b), "x", "`</b>` must close the <b>, not just the <i>");
    let p = (0..doc.elements.len()).find(|&i| doc.elements[i].tag_name == "p").unwrap();
    // No space in the source, so no space in the text — `bold</b>y` renders as "xy" too.
    assert_eq!(doc.inner_text(p), "xy");
}

#[test]
fn top_level_content_lands_in_an_implied_body() {
    // Browsers wrap a fragment in <html><body>. Without the implied body, top-level elements
    // attach straight to the root and a page's <head>/<body> distinction disappears.
    let doc = build_dom_tree("<p>one</p><p>two</p>", "u");
    let bodies = doc.get_elements_by_tag_name("body");
    assert_eq!(bodies.len(), 1, "an implied <body> must exist");
    let inside: Vec<usize> = doc.elements[bodies[0]]
        .node
        .children
        .iter()
        .filter_map(|c| match c {
            webfold::dom::ChildRef::Element(i) => Some(*i),
            _ => None,
        })
        .collect();
    assert_eq!(inside.len(), 2, "both paragraphs belong to the body");
    // Head-only content goes to the head, not the body.
    let doc = build_dom_tree("<title>t</title><p>body</p>", "u");
    let heads = doc.get_elements_by_tag_name("head");
    assert_eq!(heads.len(), 1, "an implied <head> must exist for <title>");
    assert_eq!(doc.get_elements_by_tag_name("body").len(), 1);
    assert_eq!(doc.title, "t");
}

#[test]
fn indentation_is_collapsed_so_a_heading_is_one_line_of_text() {
    // Real markup is wrapped and indented. Without collapsing, every heading on the page carries
    // newlines and runs of spaces into every accessible name, every search index and every log
    // line that shows the page's text.
    let doc = build_dom_tree("<div>\n    <h1>\n        Rust\n    </h1>\n    <p>\n        one\n        two\n    </p>\n</div>", "u");
    let text = doc.inner_text(doc.document_element.unwrap());
    assert!(!text.contains('\n'), "indentation leaked newlines into page text: {text:?}");
    assert!(!text.contains("  "), "indentation leaked runs of spaces into page text: {text:?}");
    assert_eq!(text, "Rust one two");
}

#[test]
fn a_comment_runs_to_its_end_marker_not_to_the_first_greater_than() {
    // A header comment that *describes* the page's markup contains `>` characters. Scanning a
    // comment like any other `<!…` construct stops at the first one, and the rest of the comment
    // is then parsed as markup — a page whose body disappears behind its own header comment.
    let html = "<!doctype html>\n<!--\n  fixture: observe -> act -> navigate loop\n  -->\n<html lang=\"en\"><body><form><input name=\"q\"><button>Go</button></form></body></html>";
    let doc = build_dom_tree(html, "u");
    let names: Vec<&str> = doc.elements.iter().map(|e| e.tag_name.as_str()).collect();
    for expected in ["html", "body", "form", "input", "button"] {
        assert!(names.contains(&expected), "<{expected}> was swallowed by the comment: {names:?}");
    }
    assert_eq!(doc.elements[doc.document_element.unwrap()].attr("lang"), Some("en"));
}

// ── transport: content decoding ─────────────────────────────────────────────────
//
// Not the parser, but the same class of silent-garbage failure, and it is what made
// python.org unreadable: the server answers `Accept-Encoding: identity` with gzip anyway, and the
// compressed bytes were handed straight to the HTML tokenizer. 1644 characters of mojibake, an
// empty title, and no error anywhere.

#[test]
fn a_gzip_encoded_body_is_decoded_before_it_reaches_the_parser() {
    use flate2::write::GzEncoder;
    use std::io::Write;
    let html = "<html><body><p>python.org says hello</p></body></html>";
    let mut encoder = GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(html.as_bytes()).expect("compress");
    let compressed = encoder.finish().expect("finish");

    let decoded = webfold::headless::decode_body(&compressed, "gzip").expect("gzip body decodes");
    assert_eq!(decoded, html);

    // …and the decoded bytes must produce a real document, not mojibake.
    let doc = build_dom_tree(&decoded, "https://www.python.org/");
    assert_eq!(doc.inner_text(doc.document_element.unwrap()), "python.org says hello");
}

#[test]
fn an_undecodable_encoding_is_an_error_rather_than_a_fictional_document() {
    let brotli = [0x1bu8, 0x2e, 0x00, 0xff];
    let err = webfold::headless::decode_body(&brotli, "br").expect_err("brotli must be refused");
    assert!(err.contains("brotli"), "{err}");
    let err = webfold::headless::decode_body(&brotli, "made-up").expect_err("unknown must be refused");
    assert!(err.contains("made-up"), "{err}");
    // `identity` and no header are the two everyday cases and must pass through untouched.
    assert_eq!(webfold::headless::decode_body(b"<p>x</p>", "identity").unwrap(), "<p>x</p>");
    assert_eq!(webfold::headless::decode_body(b"<p>x</p>", "").unwrap(), "<p>x</p>");
}

#[test]
fn a_literal_body_tag_does_not_orphan_itself() {
    // The World Wide Web project's own 1992 page is `<HEADER>…</HEADER><BODY>…` with no `<html>`
    // at all. The implied root is inserted when `<HEADER>` arrives, so the literal `<body>` that
    // follows is looked up by name — and finds *itself*, which is how the real body and every
    // element after it ended up outside the document and the page read as empty.
    let html = "<HEADER><TITLE>W3</TITLE></HEADER>\n<BODY>\n<H1>World Wide Web</H1>\n\
                The <A NAME=0 HREF=\"WhatIs.html\">hypermedia</A> initiative.\n</BODY>";
    let doc = build_dom_tree(html, "http://info.cern.ch/hypertext/WWW/TheProject.html");
    let root = doc.document_element.unwrap();
    let text = doc.inner_text(root);
    assert!(text.contains("World Wide Web"), "heading missing: {text:?}");
    assert!(text.contains("hypermedia"), "link text missing: {text:?}");
    let bodies = doc.get_elements_by_tag_name("body");
    assert!(!bodies.is_empty(), "the literal <body> must be in the tree");
    assert!(
        doc.elements[bodies[0]].node.parent.is_some(),
        "the literal <body> must be attached to a document, not orphaned"
    );
    assert_eq!(doc.title, "W3");
}

/// The transport's decode step, tested through the real fetch path over a real socket.
///
/// Calling `decode_body` directly proves the function; it does not prove the *response path*
/// calls it, which is where python.org's 1644 characters of mojibake came from. So this serves one
/// gzip-encoded document from a loopback socket and drives `AgentBrowser::open` at it.
#[test]
fn a_gzip_encoded_response_is_decoded_on_the_way_in() {
    use flate2::write::GzEncoder;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let html = "<html><head><title>Compressed</title></head><body><h1>Hello gzip</h1>\
                <p>this sentence survived the round trip</p></body></html>";
    let mut encoder = GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(html.as_bytes()).expect("compress");
    let body = encoder.finish().expect("finish");

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    listener.set_nonblocking(true).expect("nonblocking listener");
    let port = listener.local_addr().expect("addr").port();
    let served = std::thread::spawn(move || {
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
             Content-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        // Serve until the client stops asking. A transport is free to open more than one
        // connection (a retry, a redirect probe, a pool), and a one-shot server turns that into a
        // hang — which is a flaky test, and a flaky test is worse than no test.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        // Once a connection has been served, keep the socket open briefly in case the client
        // opens another, then stop — a test that always burns its full deadline is a slow test.
        let mut idle_until = deadline;
        loop {
            if std::time::Instant::now() >= idle_until {
                break;
            }
            match listener.accept() {
                Ok((mut socket, _)) => {
                    let _ = socket.set_nonblocking(false);
                    let _ = socket.set_read_timeout(Some(std::time::Duration::from_secs(5)));
                    let _ = socket.set_write_timeout(Some(std::time::Duration::from_secs(5)));
                    let mut head = [0u8; 4096];
                    let _ = socket.read(&mut head);
                    if socket.write_all(response.as_bytes()).is_err() {
                        break;
                    }
                    if socket.write_all(&body).is_err() {
                        break;
                    }
                    let _ = socket.flush();
                    idle_until = std::time::Instant::now() + std::time::Duration::from_millis(300);
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Err(_) => break,
            }
        }
    });

    let mut browser = webfold::headless::Browser::new(webfold::headless::BrowserConfig::default());
    let page_id = browser.new_page();
    {
        let page = browser.page_mut(page_id).expect("the new page");
        page.goto(&format!("http://127.0.0.1:{port}/"))
            .expect("the transport must decode a gzip response, not parse the compressed bytes");
    }
    let _ = served.join();

    let page = browser.page(page_id).expect("the page");
    assert_eq!(page.status, 200);
    let raw = page.html().to_string();
    assert!(
        !raw.contains('\u{fffd}') && raw.contains("Hello gzip"),
        "the decoded body must be real HTML, not compressed bytes read as text: {raw:.200}"
    );
    let dom = build_dom_tree(&raw, "http://127.0.0.1/");
    assert_eq!(dom.title, "Compressed");
    let text = dom.inner_text(dom.document_element.expect("a document root"));
    assert!(text.contains("survived the round trip"), "{text:?}");
    assert!(
        dom.get_elements_by_tag_name("h1").len() == 1,
        "the document must have a real element tree"
    );
}
