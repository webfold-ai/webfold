use webfold::lift::{lift_js, parse_js};

#[test]
fn unterminated_arrays_calls_and_objects_are_errors() {
    for source in ["[", "[1", "f(", "f(1", "({", "({key: 1", "f({key: [1"] {
        let error = parse_js(source).expect_err(source);
        assert!(error.contains("expected"), "{source:?}: {error}");
        assert!(lift_js(source).is_err(), "lift accepted {source:?}");
    }
}

#[test]
fn malformed_nested_delimiters_are_errors() {
    for source in ["[1)", "f(1]", "({key: 1)", "[f(1]", "}"] {
        assert!(parse_js(source).is_err(), "accepted {source:?}");
    }
}

#[test]
fn complete_arrays_calls_and_objects_remain_admissible() {
    for source in ["[]", "[1, 2]", "f()", "f(1, 2)", "({})", "({key: [1, 2]})"] {
        assert!(!parse_js(source).expect(source).is_empty(), "{source:?}");
        assert!(lift_js(source).is_ok(), "lift rejected {source:?}");
    }
}

#[cfg(feature = "native")]
#[tokio::test]
async fn engine_evaluation_and_callbacks_propagate_parse_errors() {
    let mut engine = webfold::engine::Engine::new();
    let page = engine.new_page("https://fixture.test/");
    engine
        .set_page_html(
            page,
            "<html><body><button id=\"run\" onclick=\"[\">Ready</button></body></html>",
            "https://fixture.test/",
        )
        .unwrap();
    for source in ["[", "f(", "({key: [1"] {
        let error = engine.evaluate_async(page, source).await.expect_err(source);
        assert!(error.contains("parse error:"), "{source:?}: {error}");
    }
    let error = engine
        .eval_arrow_async(page, "() => [", Vec::new())
        .await
        .expect_err("malformed arrow must fail before application");
    assert!(error.contains("parse error:"), "{error}");
    let error = engine
        .evaluate_async(page, "document.getElementById('run').click()")
        .await
        .expect_err("malformed inline callback must fail");
    assert!(error.contains("parse event:"), "{error}");
    assert_eq!(engine.page_text(page).as_deref(), Some("Ready"));
}
