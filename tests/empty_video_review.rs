#[cfg(feature = "native")]
mod native {
    use serde_json::{json, Value};
    use webfold::{render, to_blocks};

    const URL: &str = "https://www.youtube.com/watch?v=ToYyqJo2kWk&lc=Ugy2xbbwpCuDZTRXdy54AaABAg";
    const DESCRIPTION: &str = "First complete description line.\n\n00:00 Start\n01:40 Next\nFinal complete description line.";

    fn markdown(html: &str, url: &str) -> String {
        render(&to_blocks(html, url), None, 1).0
    }

    fn response(description: &str) -> Value {
        json!({
            "playabilityStatus":{"status":"OK"},
            "videoDetails":{
                "videoId":"ToYyqJo2kWk", "isPrivate":false,
                "isCrawlable":true, "shortDescription":description,
                "title":"Title filler forbidden"
            },
            "responseContext":{"tracking":"Tracking secret forbidden"},
            "captions":{"text":"Caption secret forbidden"},
            "comments":{"text":"Comment secret forbidden"}
        })
    }

    fn script(value: &Value) -> String {
        format!(
            "var ytInitialPlayerResponse = {};",
            value.to_string().replace('<', "\\u003c")
        )
    }

    fn page(value: &Value) -> String {
        format!("<script>{}</script>", script(value))
    }

    #[test]
    fn frozen_video_preserves_entire_description_and_timestamp_order() {
        let html = include_str!("../tests/fixtures/review/live-pages/static/page-455/input.html");
        // Independent reference read from the frozen source, without the helper.
        let literal = html.split_once("var ytInitialPlayerResponse = ").unwrap().1;
        let value: Value = serde_json::Deserializer::from_str(literal)
            .into_iter::<Value>()
            .next()
            .unwrap()
            .unwrap();
        let description = value["videoDetails"]["shortDescription"].as_str().unwrap();
        assert_eq!(description.len(), 2425);
        assert_eq!(description.lines().count(), 43);
        let md = markdown(html, URL);
        assert_eq!(
            md.split_whitespace().collect::<Vec<_>>(),
            description.split_whitespace().collect::<Vec<_>>()
        );
        let timestamps = [
            "00:00", "01:40", "03:19", "22:18", "23:12", "24:32", "25:53", "28:29", "34:23",
            "45:30", "46:40", "48:29",
        ];
        let mut tail = md.as_str();
        for timestamp in timestamps {
            let at = tail
                .find(timestamp)
                .unwrap_or_else(|| panic!("missing ordered timestamp {timestamp}"));
            tail = &tail[at + timestamp.len()..];
        }
    }

    #[test]
    fn typed_description_only_ignores_other_fields_and_keeps_literal_text() {
        let md = markdown(&page(&response(DESCRIPTION)), URL);
        assert_eq!(
            md.split_whitespace().collect::<Vec<_>>(),
            DESCRIPTION.split_whitespace().collect::<Vec<_>>()
        );
        for excluded in [
            "Title filler",
            "Tracking secret",
            "Caption secret",
            "Comment secret",
        ] {
            assert!(!md.contains(excluded));
        }
        let text = "Before <b>literal</b> & <script>window.CMS_PAGE = {}; </script> after.";
        assert_eq!(markdown(&page(&response(text)), URL), text);
        for assignment in ["ytInitialPlayerResponse", "window.ytInitialPlayerResponse"] {
            let html =
                page(&response(DESCRIPTION)).replace("var ytInitialPlayerResponse", assignment);
            assert!(markdown(&html, URL).contains("Final complete description line."));
        }
    }

    #[test]
    fn only_matching_public_playable_video_is_admitted() {
        let original = response(DESCRIPTION);
        for (field, value) in [
            ("videoId", json!("OtherVideo1")),
            ("isPrivate", json!(true)),
            ("isCrawlable", json!(false)),
            ("isPrivate", json!("false")),
            ("shortDescription", json!("")),
            ("shortDescription", json!("  \n  ")),
            ("shortDescription", json!(42)),
        ] {
            let mut invalid = original.clone();
            invalid["videoDetails"][field] = value;
            assert!(
                markdown(&page(&invalid), URL).is_empty(),
                "invalid field {field}"
            );
        }
        for status in [
            "LOGIN_REQUIRED",
            "UNPLAYABLE",
            "ERROR",
            "LIVE_STREAM_OFFLINE",
            "",
        ] {
            let mut invalid = original.clone();
            invalid["playabilityStatus"]["status"] = json!(status);
            assert!(
                markdown(&page(&invalid), URL).is_empty(),
                "invalid state {status}"
            );
        }
        for field in ["videoId", "isPrivate", "isCrawlable", "shortDescription"] {
            let mut invalid = original.clone();
            invalid["videoDetails"]
                .as_object_mut()
                .unwrap()
                .remove(field);
            assert!(
                markdown(&page(&invalid), URL).is_empty(),
                "missing field {field}"
            );
        }
    }

    #[test]
    fn requested_outer_url_overrides_declared_base_for_identity() {
        let html = page(&response(DESCRIPTION));
        for url in [
            "https://www.youtube.com/watch?v=OtherVideo1",
            "https://www.youtube.com/watch?v=ToYyqJo2kWk&v=OtherVideo1",
            "https://www.youtube.com/watch?v=ToYyqJo2kWk&v=ToYyqJo2kWk",
            "https://www.youtube.com/watch?v=%54oYyqJo2kWk",
            "https://www.youtube.com/watch?v=short",
            "https://www.youtube.com/watch?lc=ToYyqJo2kWk",
            "https://www.youtube.com.evil.example/watch?v=ToYyqJo2kWk",
            "https://www.youtube.com@evil.example/watch?v=ToYyqJo2kWk",
            "http://www.youtube.com/watch?v=ToYyqJo2kWk",
        ] {
            assert!(markdown(&html, url).is_empty(), "unsupported URL {url}");
        }
        let poisoned = format!("<base href='https://www.youtube.com/watch?v=OtherVideo1'>{html}");
        assert!(markdown(&poisoned, URL).contains("Final complete description line."));
        let forged = format!("<base href='{URL}'>{html}");
        assert!(markdown(&forged, "https://other.example/").is_empty());
    }

    #[test]
    fn comments_strings_nested_and_nonliteral_assignments_are_refused() {
        let valid = script(&response(DESCRIPTION));
        for invalid in [
            format!("// {valid}"),
            format!("/* {valid} */"),
            format!("<!--\n{valid}"),
            format!("-->\n{valid}"),
            format!("const text = `{valid}`;"),
            format!("const text = {};", json!(valid)),
            format!("function ignored() {{ {valid} }}"),
            format!("if (false) {{ {valid} }}"),
            format!("other(); {valid}"),
            valid
                .replace(" = {", " = makePlayer({")
                .replace("};", "});"),
            valid.replace(" = {", " = ({").replace("};", "});"),
            valid.replace("Response =", "Response =="),
            valid.replace("Response =", "ResponseSuffix ="),
            format!("{valid} {valid}"),
            format!("{valid} arbitrary();"),
            valid.replace(
                "\"isPrivate\":false",
                "\"isPrivate\":false,\"isPrivate\":false",
            ),
            valid[..valid.len() - 2].to_owned(),
            format!("{valid} /* unterminated"),
        ] {
            assert!(markdown(&format!("<script>{invalid}</script>"), URL).is_empty());
        }
        let commented = format!("<script>/* before */\n{valid} // after</script>");
        assert!(markdown(&commented, URL).contains("Final complete description line."));
    }

    #[test]
    fn inline_script_and_visible_content_authority_are_required() {
        let html = page(&response(DESCRIPTION));
        for invalid in [
            html.replace("<script>", "<script src='/external.js'>"),
            html.replace("<script>", "<script src=''>"),
            html.replace("<script>", "<script src>"),
            html.replace("<script>", "<script type='application/json'>"),
            html.replace("<script>", "<script hidden>"),
            format!("<nav>{html}</nav>"),
            format!("<template>{html}</template>"),
            format!("<div aria-hidden='true'>{html}</div>"),
            format!("<div style='display:none'>{html}</div>"),
        ] {
            assert!(markdown(&invalid, URL).is_empty());
        }
    }

    #[test]
    fn script_description_and_escaped_output_bounds_refuse_whole_payload() {
        let original = response(DESCRIPTION);
        let padded = format!(
            "<script>{}{} </script>",
            script(&original),
            " ".repeat(1024 * 1024)
        );
        assert!(markdown(&padded, URL).is_empty());
        for description in ["x".repeat(32 * 1024 + 1), "&".repeat(27 * 1024)] {
            assert!(markdown(&page(&response(&description)), URL).is_empty());
        }
        assert_eq!(
            markdown(&page(&response("boundary accepted")), URL),
            "boundary accepted"
        );
    }
}

#[cfg(not(feature = "native"))]
#[test]
fn video_description_is_not_recovered_without_native_feature() {
    let html = r#"<script>var ytInitialPlayerResponse = {"playabilityStatus":{"status":"OK"},"videoDetails":{"videoId":"ToYyqJo2kWk","isPrivate":false,"isCrawlable":true,"shortDescription":"Native-only description"}};</script>"#;
    assert!(webfold::to_blocks(html, "https://www.youtube.com/watch?v=ToYyqJo2kWk").is_empty());
}
