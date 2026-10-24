use webfold::{render, to_blocks};
fn markdown(html: &str, url: &str) -> String {
    render(&to_blocks(html, url), None, 1).0
}

#[cfg(feature = "native")]
mod native {
    use super::markdown;
    use serde_json::{json, Value};
    use sha2::{Digest, Sha256};
    const URL: &str = "https://www.facebook.com/public-page/photos/source-story/7/";
    const LABEL: &str =
        "CometMediaViewerContextSectionActionWrapper_media$defer$media-viewer-context-section";
    fn story() -> Value {
        json!({"id":"story7","comet_sections":{"metadata":[{"story":{"id":"story7","unpublished_content_type":"PUBLISHED"}},{"story":{"id":"story7","privacy_scope":{"icon_image":{"name":"everyone"},"description":"Public"}}}]}})
    }
    fn data() -> Value {
        json!({"__isMedia":"Photo","id":"7","message":{"text":"First literal body\n\nSecond body"},"message_preferred_body":{"text":"First literal body\n\nSecond body"},"container_story":story(),"creation_story":story(),"privacy_scope":{"privacy_scope_renderer":{"privacy_row_input":{"base_state":"EVERYONE","allow":[],"deny":[],"privacy_targeting":null},"scope_for_exposure":{"icon_image":{"name":"everyone"}},"entry_point_renderer":{"source":{"scope":{"description":"Public"}}}}},"actors":[{"name":"Actor field secret"}],"comments":[{"body":"Comment field secret"}],"tracking":"Tracking field secret"})
    }
    fn result(d: Value) -> Value {
        json!({"label":LABEL,"path":["currMedia"],"data":d,"extensions":{"is_final":false}})
    }
    fn envelope(r: Value) -> Value {
        json!({"require":[["ScheduledServerJS","handle",null,[{"__bbox":{"require":[["RelayPrefetchedStreamCache","next",[],["adp_CometPhotoRootContentQueryRelayPreloader_fixture",{"__bbox":{"complete":false,"result":r}}]] ]}}]]]})
    }
    fn raw_page(r: Value) -> String {
        format!(
            "<script type=application/json data-sjs>{}</script>",
            envelope(r).to_string().replace('<', "\\u003c")
        )
    }
    fn page(d: Value) -> String {
        raw_page(result(d))
    }
    fn refused(d: Value) {
        assert!(markdown(&page(d), URL).is_empty());
    }

    #[test]
    fn frozen_public_photo_matches_complete_literal_source_body() {
        let source = include_str!("../tests/fixtures/review/live-pages/static/page-710/input.html");
        assert_eq!(
            format!("{:x}", Sha256::digest(source.as_bytes())),
            "3898b2d61544dcaae6c2a57170c5e13a8151c6dca43e5165a652933691b65cf1"
        );
        let bytes = source.as_bytes().get(510736..533386).unwrap();
        let v: Value = serde_json::from_slice(bytes).unwrap();
        let text = v
            .pointer("/require/0/3/0/__bbox/require/7/3/1/__bbox/result/data/message/text")
            .unwrap()
            .as_str()
            .unwrap();
        assert_eq!(text.len(), 226);
        assert_eq!(
            format!("{:x}", Sha256::digest(text.as_bytes())),
            "bddd39711f3bb391430b5d9bbe182bac2fa1de6af2d5fca08e1e8c4c5ad9cf4b"
        );
        // The slug does not supply authority; the numeric photo identity does.
        let tracker: Value = serde_json::from_str(include_str!(
            "../tests/fixtures/review/repairs/empty-wave3/original58.json"
        ))
        .unwrap();
        let row = tracker["rows"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == "710")
            .unwrap();
        let md = markdown(source, row["url"].as_str().unwrap());
        assert_eq!(md, text);
    }
    #[test]
    fn literal_multilingual_body_is_ordered_without_other_state_fields() {
        let mut d = data();
        let text = "Before <script>literal</script> & π\n\n最後";
        d["message"]["text"] = json!(text);
        d["message_preferred_body"]["text"] = json!(text);
        assert_eq!(markdown(&page(d), URL), text);
        let mut padded = envelope(result(data()));
        padded["require"][0][3]
            .as_array_mut()
            .unwrap()
            .extend([json!({"__bbox":null}), json!({"__bbox":null})]);
        assert_eq!(
            markdown(
                &format!("<script type=application/json data-sjs>{padded}</script>"),
                URL
            ),
            "First literal body\n\nSecond body"
        );
        padded["require"][0][3][1] = json!({"__bbox":{"private":"Ignored secret"}});
        assert!(markdown(
            &format!("<script type=application/json data-sjs>{padded}</script>"),
            URL
        )
        .is_empty());
    }
    #[test]
    fn original_photo_identity_is_independent_of_html_base() {
        let html = page(data());
        assert_eq!(
            markdown(
                &html,
                &URL.replace("www.facebook.com/", "www.facebook.com:443/")
            ),
            "First literal body\n\nSecond body"
        );
        for url in [
            "https://www.facebook.com/public-page/photos/source-story/8/",
            "https://evil.test/public-page/photos/source-story/7/",
            "http://www.facebook.com/public-page/photos/source-story/7/",
            "https://www.facebook.com.evil.test/public-page/photos/source-story/7/",
            "https://www.facebook.com/public-page/photos/source-story/7/?comment_id=1",
            "https://user@www.facebook.com/public-page/photos/source-story/7/",
            "https://www.facebook.com:444/public-page/photos/source-story/7/",
            "https://www.facebook.com:4430/public-page/photos/source-story/7/",
        ] {
            assert!(markdown(&html, url).is_empty(), "{url}");
        }
        assert!(markdown(&format!("<base href='{URL}'>{html}"), "https://evil.test/").is_empty());
        let mut d = data();
        d["id"] = json!("8");
        refused(d);
        let mut d = data();
        d["__isMedia"] = json!("Video");
        refused(d);
    }
    #[test]
    fn public_photo_scope_requires_unrestricted_explicit_fields() {
        let paths = [
            "/privacy_scope/privacy_scope_renderer/privacy_row_input/base_state",
            "/privacy_scope/privacy_scope_renderer/privacy_row_input/allow",
            "/privacy_scope/privacy_scope_renderer/privacy_row_input/deny",
            "/privacy_scope/privacy_scope_renderer/privacy_row_input/privacy_targeting",
            "/privacy_scope/privacy_scope_renderer/scope_for_exposure/icon_image/name",
            "/privacy_scope/privacy_scope_renderer/entry_point_renderer/source/scope/description",
        ];
        let changes = [
            json!("FRIENDS"),
            json!(["selected"]),
            json!(["excluded"]),
            json!({"country":"XX"}),
            json!("friends"),
            json!("Friends"),
        ];
        for (path, change) in paths.into_iter().zip(changes) {
            let mut d = data();
            *d.pointer_mut(path).unwrap() = change;
            refused(d);
        }
        let mut d = data();
        d["privacy_scope"]["privacy_scope_renderer"]["privacy_row_input"]
            .as_object_mut()
            .unwrap()
            .remove("privacy_targeting");
        refused(d);
    }
    #[test]
    fn publication_and_story_identity_join_refuse_mismatches() {
        for name in ["container_story", "creation_story"] {
            for (path, value) in [
                ("/id", json!("other")),
                ("/comet_sections/metadata/0/story/id", json!("other")),
                ("/comet_sections/metadata/1/story/id", json!("other")),
                (
                    "/comet_sections/metadata/0/story/unpublished_content_type",
                    json!("DRAFT"),
                ),
                (
                    "/comet_sections/metadata/1/story/privacy_scope/description",
                    json!("Friends"),
                ),
                (
                    "/comet_sections/metadata/1/story/privacy_scope/icon_image/name",
                    json!("friends"),
                ),
            ] {
                let mut d = data();
                *d[name].pointer_mut(path).unwrap() = value;
                refused(d);
            }
        }
    }
    #[test]
    fn complete_duplicate_body_is_required_and_bounded() {
        for text in ["", "   ", &"x".repeat(32769)] {
            let mut d = data();
            d["message"]["text"] = json!(text);
            d["message_preferred_body"]["text"] = json!(text);
            refused(d);
        }
        let mut d = data();
        d["message_preferred_body"]["text"] = json!("Different body");
        refused(d);
        let mut d = data();
        d.as_object_mut().unwrap().remove("message");
        refused(d);
    }
    #[test]
    fn only_non_body_save_flow_errors_are_admissible() {
        let mut r = result(data());
        r["errors"] = json!([{"path":["currMedia","container_story","save_info","save_flow"]}]);
        assert_eq!(
            markdown(&raw_page(r), URL),
            "First literal body\n\nSecond body"
        );
        for path in [
            json!(["currMedia", "message"]),
            json!(["currMedia", "privacy_scope"]),
            json!(["currMedia", "container_story", "comet_sections"]),
            json!(["currMedia", "creation_story", "save_info", "other"]),
            json!([]),
        ] {
            let mut r = result(data());
            r["errors"] = json!([{"path":path}]);
            assert!(markdown(&raw_page(r), URL).is_empty());
        }
    }
    #[test]
    fn malformed_duplicate_and_resource_bound_state_refuses() {
        let valid = envelope(result(data())).to_string();
        let duplicate = valid.replace("\"id\":\"7\"", "\"id\":\"private\",\"id\":\"7\"");
        for raw in [
            duplicate,
            format!("{valid} trailing"),
            format!("/*comment*/{valid}"),
            format!("window.state={valid}"),
            valid[..valid.len() - 1].to_string(),
            format!("{}{}", " ".repeat(1024 * 1024), valid),
        ] {
            assert!(markdown(
                &format!("<script type=application/json data-sjs>{raw}</script>"),
                URL
            )
            .is_empty());
        }
        let mut v = envelope(result(data()));
        let mut deep = json!(0);
        for _ in 0..33 {
            deep = json!([deep]);
        }
        v["extra"] = deep;
        assert!(markdown(
            &format!("<script type=application/json data-sjs>{v}</script>"),
            URL
        )
        .is_empty());
        let mut v = envelope(result(data()));
        v["extra"] = json!(vec![0; 50001]);
        assert!(markdown(
            &format!("<script type=application/json data-sjs>{v}</script>"),
            URL
        )
        .is_empty());
        let mut v = envelope(result(data()));
        v["require"][0][3][0]["__bbox"]["require"][0][3][0] = json!("OtherQuery");
        assert!(markdown(
            &format!("<script type=application/json data-sjs>{v}</script>"),
            URL
        )
        .is_empty());
    }
    #[test]
    fn hidden_navigation_templates_external_scripts_and_wrong_mime_refuse() {
        let valid = page(data());
        assert_eq!(
            markdown(&valid.replace("data-sjs", "id=__NEXT_DATA__ data-sjs"), URL),
            "First literal body\n\nSecond body"
        );
        let mut private = data();
        private["privacy_scope"]["privacy_scope_renderer"]["privacy_row_input"]["base_state"] =
            json!("FRIENDS");
        let mut mixed = envelope(result(private));
        mixed["props"] = json!({"pageProps":{"content":"Framework fallback secret"}});
        assert!(markdown(
            &format!("<script id=__NEXT_DATA__ type=application/json data-sjs>{mixed}</script>"),
            URL
        )
        .is_empty());
        for html in [
            format!("<div hidden>{valid}</div>"),
            format!("<nav>{valid}</nav>"),
            format!("<template>{valid}</template>"),
            valid.replace("data-sjs", "src data-sjs"),
            valid.replace("data-sjs", "src='' data-sjs"),
            valid.replace("application/json", "text/javascript"),
            valid.replace("data-sjs", ""),
            format!("<!-- {valid} -->"),
        ] {
            assert!(
                markdown(&html, URL).is_empty(),
                "rejected source became visible"
            );
        }
    }
}
#[cfg(not(feature = "native"))]
#[test]
fn literal_photo_state_is_explicitly_unsupported_without_native() {
    let source = include_str!("../tests/fixtures/review/live-pages/static/page-710/input.html");
    assert!(markdown(
        source,
        "https://facebook.com/schlussgang/photos/source-story/2255824521157442/"
    )
    .is_empty());
    assert!(markdown(r#"<script id=__NEXT_DATA__ type=application/json data-sjs>{"props":{"pageProps":{"content":"Framework fallback secret"}}}</script>"#, "https://example.test/").is_empty());
    assert_eq!(
        markdown("<p>Ordinary visible content</p>", "https://example.test/"),
        "Ordinary visible content"
    );
}
