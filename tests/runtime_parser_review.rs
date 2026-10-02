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

// ── D1 runtime adapter: page operations dispatch through the acquisition coordinator ──

use webfold::acquisition::coordinator::{
    select_execution, ExecutionOutcome, ExecutionPlan, ExecutionSupport, Refusal, RuntimeOperation,
};

const ADAPTER_URL: &str = "https://fixture.test/app";
const ADAPTER_HTML: &str = "<html><body><div id=\"panel\">empty</div></body></html>";

/// One page with a mutable target, through the real `Engine`.
fn adapter_page() -> (webfold::engine::Engine, u64) {
    let mut engine = webfold::engine::Engine::new();
    let page = engine.new_page(ADAPTER_URL);
    engine
        .set_page_html(page, ADAPTER_HTML, ADAPTER_URL)
        .expect("fixture document installs");
    (engine, page)
}

/// The class list of the `#panel` element, read back from the page's document.
fn panel_classes(engine: &webfold::engine::Engine, page: u64) -> Vec<String> {
    let document = engine.page_document(page).expect("page document");
    let index = document
        .get_element_by_id("panel")
        .expect("#panel is present");
    let mut classes: Vec<String> = document.elements[index]
        .class_list
        .iter()
        .cloned()
        .collect();
    classes.sort();
    classes
}

#[cfg(feature = "native")]
#[tokio::test]
async fn supported_dom_mutations_dispatch_under_the_selected_execution_plan() {
    let (mut engine, page) = adapter_page();

    // A supported mutation: a dynamic document change the runtime implements.
    let assigned = engine
        .evaluate_async(
            page,
            "document.getElementById('panel').innerHTML = '<b>Rendered</b>'",
        )
        .await
        .expect("the supported mutation executes");
    assert_eq!(
        engine.take_execution(page),
        Some(ExecutionOutcome::Executed {
            operation: RuntimeOperation::DomMutation
        }),
        "a supported mutation bypassed the coordinator selection"
    );
    assert_eq!(
        engine.last_execution(page).map(ExecutionOutcome::name),
        None,
        "taking the outcome must clear the page's record"
    );
    assert_eq!(
        engine.query(page, "#panel").as_deref(),
        Some("Rendered"),
        "the coordinator's executed plan did not apply the mutation: {assigned:?}"
    );

    // A second supported mutation, a class-list call rather than an assignment.
    engine
        .evaluate_async(
            page,
            "document.getElementById('panel').classList.add('visible')",
        )
        .await
        .expect("the supported node action executes");
    assert_eq!(
        engine.take_execution(page),
        Some(ExecutionOutcome::Executed {
            operation: RuntimeOperation::DomMutation
        }),
        "a supported node action bypassed the coordinator selection"
    );
    assert_eq!(panel_classes(&engine, page), ["visible"]);

    // An implemented invocation the coordinator still names.
    engine
        .evaluate_async(page, "setTimeout(function(){}, 5)")
        .await
        .expect("the implemented invocation executes");
    assert_eq!(
        engine.take_execution(page),
        Some(ExecutionOutcome::Executed {
            operation: RuntimeOperation::DomInvocation
        }),
        "an implemented invocation bypassed the coordinator selection"
    );
}

#[cfg(feature = "native")]
#[tokio::test]
async fn unsupported_page_execution_stays_observable_as_a_named_refusal() {
    let (mut engine, page) = adapter_page();

    let value = engine
        .evaluate_async(
            page,
            "document.getElementById('panel').widgets.summarise(1)",
        )
        .await
        .expect("an unsupported call returns the runtime's null, not a failure");
    assert_eq!(value, webfold::substrate::Value::Null);
    assert_eq!(
        engine.last_execution(page),
        Some(&ExecutionOutcome::Refused {
            operation: RuntimeOperation::DomInvocation,
            refusal: Refusal::UnsupportedOperation,
        }),
        "unsupported execution was not observable as a named refusal"
    );
    let outcome = engine
        .take_execution(page)
        .expect("one recorded outcome for the refused request");
    assert_eq!(
        outcome.name(),
        "refused_unsupported_operation_dom_invocation"
    );
    assert_eq!(outcome.refusal(), Some(Refusal::UnsupportedOperation));
    // The refused request changed nothing.
    assert_eq!(engine.query(page, "#panel").as_deref(), Some("empty"));
    assert!(panel_classes(&engine, page).is_empty());
}

#[test]
fn the_coordinator_selects_one_execution_plan_per_support() {
    use RuntimeOperation::{DomInvocation, DomMutation};
    for operation in [DomMutation, DomInvocation] {
        assert_eq!(
            select_execution(operation, ExecutionSupport::Supported),
            ExecutionPlan::Execute(operation),
            "a supported operation must execute"
        );
        assert_eq!(
            select_execution(operation, ExecutionSupport::Unsupported),
            ExecutionPlan::Refuse {
                operation,
                refusal: Refusal::UnsupportedOperation,
            },
            "an unsupported operation must carry its named refusal"
        );
    }
    assert_eq!(
        ExecutionOutcome::Refused {
            operation: DomMutation,
            refusal: Refusal::UnsupportedOperation,
        }
        .refusal(),
        Some(Refusal::UnsupportedOperation)
    );
    assert_eq!(
        ExecutionOutcome::Executed {
            operation: DomMutation
        }
        .refusal(),
        None
    );
}
