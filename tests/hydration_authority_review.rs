use webfold::{render, to_blocks};

fn markdown(script: &str) -> String {
    render(
        &to_blocks(
            &format!("<script>{script}</script>"),
            "https://www.youtube.com/watch?v=ToYyqJo2kWk",
        ),
        None,
        1,
    )
    .0
}

#[cfg(feature = "native")]
#[test]
fn literal_player_fields_do_not_become_framework_code() {
    let mut value = serde_json::json!({
        "playabilityStatus":{"status":"OK"},
        "videoDetails":{"videoId":"ToYyqJo2kWk", "isPrivate":false, "isCrawlable":true,
            "shortDescription":"Public description", "title":"Private title"},
        "responseContext":{"tracking":"__remixContext"},
        "comments":{"text":"Private comment"}
    });
    let script = format!("var ytInitialPlayerResponse = {value};");
    assert_eq!(markdown(&script), "Public description");
    value["videoDetails"]["isPrivate"] = serde_json::json!(true);
    assert!(markdown(&format!("var ytInitialPlayerResponse = {value};")).is_empty());
}

#[test]
fn quoted_or_commented_markers_do_not_authorise_framework_payloads() {
    let payload = r#"self.__next_f.push([1,"{\"title\":\"Private marker\"}"]);"#;
    for script in [
        format!("const example = '{payload}';"),
        format!("// {payload}"),
        format!("/* {payload} */"),
        format!("<!-- ; {payload}"),
        format!("--> ; {payload}"),
    ] {
        assert!(
            markdown(&script).is_empty(),
            "false framework authority: {script}"
        );
    }
}

#[test]
fn unrelated_remix_name_does_not_authorise_another_object() {
    for script in [
        "const __remixContext = false; const data = {\"title\":\"Private marker\"};",
        "function __remixContext() {} const data = {\"title\":\"Private marker\"};",
    ] {
        assert!(
            markdown(script).is_empty(),
            "false Remix authority: {script}"
        );
    }
}

#[test]
fn remix_name_inside_unicode_identifier_is_not_a_marker() {
    let script = "const π__remixContext = false; const data = {\"title\":\"Private marker\"};";
    assert!(
        markdown(script).is_empty(),
        "false Remix authority: {script}"
    );
}

#[cfg(feature = "native")]
#[test]
fn actual_framework_code_remains_admissible() {
    for script in [
        r#"self.__next_f.push([1,"0:{\"title\":\"Public heading\",\"body\":\"Public body\"}"]);"#,
        r#"window.__remixContext = {"title":"Public heading","description":"Public body"};"#,
        r#"var __remixContext = {"title":"Public heading","description":"Public body"};"#,
    ] {
        assert_eq!(markdown(script), "# Public heading\n\nPublic body");
    }
}

#[cfg(not(feature = "native"))]
#[test]
fn literal_remix_assignment_remains_admissible_without_native_json() {
    assert_eq!(
        markdown(
            r#"window.__remixContext = {"title":"Public heading","description":"Public body"};"#
        ),
        "# Public heading\n\nPublic body"
    );
}

#[cfg(feature = "native")]
#[test]
fn foreign_rsc_receivers_and_unrelated_calls_are_not_streams() {
    for script in [
        r#"const π__next_f = {}; π__next_f.push([1,"0:{\"title\":\"Private marker\"}"]);"#,
        r#"other.self.__next_f.push([1,"0:{\"title\":\"Private marker\"}"]);"#,
        r#"const replacement = __next_f.push; other.push([1,"0:{\"title\":\"Private marker\"}"]);"#,
        r#"self.__next_f.push([0]); other.push([1,"0:{\"title\":\"Private marker\"}"]);"#,
    ] {
        assert!(
            markdown(script).is_empty(),
            "foreign RSC authority: {script}"
        );
    }
}

#[cfg(feature = "native")]
#[test]
fn rsc_literal_call_bounds_and_sequence_are_enforced() {
    let body =
        r#"self.__next_f.push([1,"0:{\"title\":\"Public heading\",\"body\":\"Public body\"}"]);"#;
    assert_eq!(
        markdown(&format!("self.__next_f.push([0]); {body}")),
        "# Public heading\n\nPublic body"
    );
    assert!(markdown(&format!("/*{}*/{body}", "x".repeat(4 * 1024 * 1024))).is_empty());
    assert!(markdown(&format!(
        "{}{body}",
        "self.__next_f.push([0]);".repeat(4096)
    ))
    .is_empty());
    assert_eq!(
        markdown(&format!(
            "{}{body}",
            "self.__next_f.push([0]);".repeat(4095)
        )),
        "# Public heading\n\nPublic body"
    );
}

#[cfg(feature = "native")]
#[test]
fn rsc_inner_records_require_a_real_prefix_and_direct_json_payload() {
    for payload in [
        "not-a-stream-record {\"title\":\"Synthetic title\"}",
        "wrong:{\"title\":\"Synthetic title\"}",
        "0:unrelated code {\"title\":\"Synthetic title\"}",
        ":{\"title\":\"Synthetic title\"}",
        "0:{\"title\":\"Synthetic title\"} trailing",
    ] {
        let encoded = serde_json::to_string(payload).unwrap();
        assert!(markdown(&format!("self.__next_f.push([1,{encoded}]);")).is_empty());
    }
}
