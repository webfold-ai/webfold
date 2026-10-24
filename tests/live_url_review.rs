use webfold::{links, render, resolve, to_blocks};

const PAGE: &str = "https://news.mingpao.com/pns/article/20250615/item/";

fn targets(html: &str, page: &str) -> Vec<String> {
    links(&to_blocks(html, page))
}

#[test]
fn declared_base_controls_links_and_images_on_the_real_path() {
    let html = "<base href='https://news.mingpao.com/htm/'>\
                <p><a href='../php/login1.php'>Login</a>\
                <img src='../image/photo.jpg' alt='Photo'></p>";
    let blocks = to_blocks(html, PAGE);
    assert_eq!(links(&blocks), ["https://news.mingpao.com/php/login1.php"]);
    assert!(render(&blocks, None, 1)
        .0
        .contains("![Photo](https://news.mingpao.com/image/photo.jpg)"));
}

#[test]
fn relative_paths_remove_literal_dot_segments_and_preserve_suffixes() {
    let base = "https://example.test/a/b/page?old=1#old";
    for (href, expected) in [
        ("../c", "https://example.test/a/c"),
        (
            "./c/../d?new=2#part",
            "https://example.test/a/b/d?new=2#part",
        ),
        ("../../../c", "https://example.test/c"),
        ("/a/./b/../", "https://example.test/a/"),
        ("../..", "https://example.test/"),
        ("/a//b/../c", "https://example.test/a//c"),
        ("%2e%2e/c", "https://example.test/a/b/%2e%2e/c"),
        ("?new=/../x#f", "https://example.test/a/b/page?new=/../x#f"),
    ] {
        assert_eq!(resolve(base, href), expected, "reference: {href}");
    }
}

#[test]
fn relative_reference_normal_and_abnormal_examples_keep_path_semantics() {
    let base = "http://a/b/c/d;p?q";
    for (href, expected) in [
        ("g", "http://a/b/c/g"),
        ("./g", "http://a/b/c/g"),
        ("g/", "http://a/b/c/g/"),
        (";x", "http://a/b/c/;x"),
        ("g;x?y#s", "http://a/b/c/g;x?y#s"),
        (".", "http://a/b/c/"),
        ("..", "http://a/b/"),
        ("../../g", "http://a/g"),
        ("../../../g", "http://a/g"),
        ("/../g", "http://a/g"),
        ("g..", "http://a/b/c/g.."),
        ("./../g", "http://a/b/g"),
        ("g/./h", "http://a/b/c/g/h"),
        ("g/../h", "http://a/b/c/h"),
        ("g;x=1/../y", "http://a/b/c/y"),
        ("g?y/../x", "http://a/b/c/g?y/../x"),
        ("g#s/../x", "http://a/b/c/g#s/../x"),
    ] {
        assert_eq!(resolve(base, href), expected, "reference: {href}");
    }
}

#[test]
fn bases_inside_raw_text_and_incomplete_markup_do_not_take_authority() {
    for html in [
        "<script>value</scripted><base href='https://wrong.test/'></script>",
        "<script/><base href='https://wrong.test/'></script>",
        "<title><base href='https://wrong.test/'></title>",
        "<iframe><base href='https://wrong.test/'></iframe>",
        "<!-- <base href='https://wrong.test/'>",
        "<div title=\"<base href='https://wrong.test/'>",
    ] {
        let html = format!("{html}<p><a href='target'>Target</a></p>");
        // Extraction may drop raw-text or unterminated markup content, but
        // these regions cannot grant authority to a counterfeit base.
        let result = targets(&html, "https://example.test/a/page");
        assert!(!result.iter().any(|target| target.contains("wrong.test")));
    }
    assert_eq!(
        targets(
            "<base href><base href='https://later.test/'><a href='target'>Target</a>",
            "https://example.test/a/page"
        ),
        ["https://example.test/a/target"]
    );
    assert_eq!(
        targets(
            "< <base href='https://real.test/dir/'><a href='target'>Target</a>",
            "https://example.test/a/page"
        ),
        ["https://real.test/dir/target"]
    );
}

#[test]
fn first_base_href_wins_without_matching_attributes_comments_or_raw_text() {
    let html = "<!-- <base href='https://wrong.test/'> -->\
                <script>const value = '<base href=\"https://wrong.test/\">';</script>\
                <style>/* <base href='https://wrong.test/'> */</style>\
                <div title=\"<base href='https://wrong.test/'>\"></div>\
                <textarea><base href='https://wrong.test/'></textarea>\
                <template><base href='https://wrong.test/'></template>\
                <base target='_blank'><BASE HREF='../assets/?x=1&amp;y=2'>\
                <base href='https://later.test/'>\
                <p><a href='photo'>Photo</a></p>";
    assert_eq!(
        targets(html, "https://example.test/a/b/page"),
        ["https://example.test/a/assets/photo"]
    );
}

#[test]
fn empty_invalid_and_unsupported_first_bases_lock_the_page_fallback() {
    for first in [
        "",
        "http://",
        "https://bad host/",
        "https://bad{host}/",
        "https://example.test:+80/",
        "https://%zz/",
        "javascript:void(0)",
        "data:text/plain,x",
    ] {
        let html = format!(
            "<base href='{first}'><base href='https://later.test/'><a href='../target'>Target</a>"
        );
        assert_eq!(
            targets(&html, "https://example.test/a/page"),
            ["https://example.test/target"]
        );
    }
}

#[test]
fn protocol_relative_query_and_fragment_bases_resolve_against_the_page() {
    for (base, expected) in [
        ("//cdn.test/assets/", "https://cdn.test/target"),
        ("?new=2", "https://example.test/target"),
        ("#section", "https://example.test/target"),
    ] {
        let html = format!("<base href='{base}'><a href='../target'>Target</a>");
        assert_eq!(
            targets(&html, "https://example.test/a/page?old=1#old"),
            [expected]
        );
    }
}

#[test]
fn explicit_schemes_fragments_and_protocol_relative_targets_keep_the_contract() {
    for href in [
        "",
        "#local",
        "//cdn.test/a/../b",
        "HTTP://other.test/a/../b",
        "data:text/plain,x",
        "blob:https://other.test/id",
        "file:///tmp/item",
        "javascript:void(0)",
        "mailto:address@example.test",
        "tel:+123456789",
    ] {
        assert_eq!(resolve("https://example.test/a/page", href), href);
    }
}

#[test]
fn saved_news_dom_uses_the_declared_base_for_its_login_link() {
    let path = std::env::var_os("WEBFOLD_REVIEW_NEWS_HTML")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/review/live-pages/visual-v4/0079/rendered.html")
        });
    assert!(path.is_file(), "required saved news DOM fixture must exist");
    let html = std::fs::read_to_string(path).expect("saved news DOM must be readable");
    assert!(html.contains("<base href=\"https://news.mingpao.com/htm/\">"));
    let targets = targets(&html, PAGE);
    assert!(
        targets
            .iter()
            .any(|target| target.starts_with("https://news.mingpao.com/php/login1.php?")),
        "declared base must govern the saved login target"
    );
    assert!(!targets
        .iter()
        .any(|target| target.contains("/item/../php/login1.php")));
}
