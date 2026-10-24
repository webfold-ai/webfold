use webfold::{render, to_blocks};

fn markdown(html: &str, base: &str) -> String {
    render(&to_blocks(html, base), None, 1).0
}

#[cfg(feature = "native")]
mod native {
    use super::markdown;

    fn payload(value: serde_json::Value) -> String {
        let json = value.to_string().replace('<', "\\u003c");
        format!("<script id='data' type='application/json'>{json}</script>")
    }

    fn page(content: &str) -> String {
        payload(serde_json::json!({"title":"Declared page", "content":content}))
    }

    #[test]
    fn frozen_privacy_page_retains_ordered_body_instead_of_footer() {
        let html = include_str!("../tests/fixtures/review/live-pages/static/page-187/input.html");
        let md = markdown(html, "https://www.rugsusa.com/pages/privacy-policy");
        let terms = [
            "# Privacy Policy",
            "Effective Date: April 24, 2026",
            "This Privacy Policy summarizes what information we collect and how we use and share it.",
            "**Information We Collect**",
            "**How We Collect Information**",
            "**How We Use Collected Information**",
            "**Your Privacy Choices**",
            "**Children’s Privacy**",
            "**Contact Us**",
            "**U.S. Privacy Rights**",
            "CA Shine the Light Request",
            "Submit a request regarding your personal data",
        ];
        let positions: Vec<_> = terms
            .iter()
            .map(|term| md.find(term).unwrap_or_else(|| panic!("missing {term}")))
            .collect();
        assert!(positions.windows(2).all(|p| p[0] < p[1]));
        assert!(md.contains("[privacy@rugsusa.com](mailto:privacy@rugsusa.com)"));
        assert!(!md.contains("Sign up today to be first in line"));
        assert_eq!(md.matches("# Privacy Policy").count(), 1);
    }

    #[test]
    fn page_html_uses_real_headings_links_and_literal_code() {
        let html = page("<h1>Body title</h1><p>Read <a href='../target'>the target</a>.</p><pre><code>\n  one\n    two\n\n</code></pre><h2>End</h2>");
        assert_eq!(markdown(&html, "https://example.test/docs/page"), "# Body title\n\nRead [the target](https://example.test/target).\n\n```\n\n  one\n    two\n\n```\n\n## End");
    }

    #[test]
    fn page_body_inherits_first_outer_base() {
        let html = format!(
            "<base href='https://assets.test/dir/'><base href='https://later.test/'>{}",
            page("<base href='https://nested.test/'><p><a href='file'>Link</a></p>")
        );
        assert_eq!(
            markdown(&html, "https://example.test/page"),
            "[Link](https://assets.test/dir/file)"
        );
    }

    #[test]
    fn hidden_nav_template_and_hidden_script_payloads_stay_excluded() {
        let data = page("<p>Payload secret</p>");
        for html in [
            format!("<nav>{data}</nav>"),
            format!("<template>{data}</template>"),
            format!("<div hidden>{data}</div>"),
            format!("<div style='display:none'>{data}</div>"),
            data.replace("id='data'", "id='data' hidden"),
        ] {
            assert_eq!(markdown(&html, "https://example.test/"), "");
        }
    }

    #[test]
    fn nested_payloads_and_jsonld_do_not_reenter() {
        let inner = page("<p>Nested page secret</p>");
        let body = format!("<p>Outer body</p>{inner}<script type='application/ld+json'>{{\"headline\":\"Nested metadata secret\"}}</script>");
        assert_eq!(
            markdown(&page(&body), "https://example.test/"),
            "Outer body"
        );
    }

    #[test]
    fn body_exclusions_remain_active_after_decoding() {
        let data = page("<nav>Navigation secret</nav><div hidden>Hidden secret</div><template>Template secret</template><script>Executable secret</script><p>Visible body</p>");
        assert_eq!(markdown(&data, "https://example.test/"), "Visible body");
    }

    #[test]
    fn unrelated_invalid_or_metadata_only_json_never_supplies_text() {
        for value in [
            serde_json::json!({"title":"Metadata secret"}),
            serde_json::json!({"title":"Metadata secret","content":""}),
            serde_json::json!({"title":"Metadata secret","content":"not an HTML body"}),
            serde_json::json!({"title":"Metadata secret","content":{"html":"<p>State secret</p>"}}),
            serde_json::json!({"title":"Metadata secret","content":"<p>State secret</p>","user":{"name":"State"}}),
            serde_json::json!({"title":"Metadata secret","content":"<p>State secret</p>","noTitleDisplay":"false"}),
        ] {
            assert_eq!(markdown(&payload(value), "https://example.test/"), "");
        }
        assert_eq!(
            markdown(
                "<script id='data' type='application/json'>{invalid}</script>",
                "https://example.test/"
            ),
            ""
        );
    }

    #[test]
    fn correct_marker_and_json_mime_are_required() {
        let data = page("<p>Payload secret</p>");
        for html in [
            data.replace("id='data'", "id='settings'"),
            data.replace("application/json", "text/javascript"),
            data.replace("id='data'", "id='DATA'"),
            data.replace("{", "window.state = {"),
        ] {
            assert_eq!(markdown(&html, "https://example.test/"), "");
        }
    }

    #[test]
    fn substantial_visible_body_does_not_add_page_payload() {
        let visible = "Visible ".repeat(60);
        let html = format!("<p>{visible}</p>{}", page("<p>Fallback secret</p>"));
        assert_eq!(markdown(&html, "https://example.test/"), visible.trim());
    }
}

#[cfg(not(feature = "native"))]
#[test]
fn page_html_payload_is_not_a_no_default_feature() {
    assert_eq!(
        markdown(
            r#"<script id='data' type='application/json'>{"title":"Metadata secret","content":"<p>Payload secret</p>"}</script>"#,
            "https://example.test/"
        ),
        ""
    );
}
