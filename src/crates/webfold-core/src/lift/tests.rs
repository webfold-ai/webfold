use super::*;

#[test]
fn lift_number() {
    let term = lift_js("42").unwrap();
    assert_eq!(term, Term::Num(42));
}

#[test]
fn lift_string() {
    let term = lift_js("\"hello\"").unwrap();
    assert_eq!(term, Term::Str("hello".to_string()));
}

#[test]
fn lift_addition() {
    let term = lift_js("1 + 2").unwrap();
    // App(App(Add, 1), 2)
    assert!(matches!(term, Term::App(_, _)));
}

#[test]
fn lift_binary_expression() {
    let term = lift_js("x = 5 + 3").unwrap();
    // Should not error
    let _ = term;
}

#[test]
fn lift_function_call() {
    let term = lift_js("console.log(\"test\")").unwrap();
    // Should map console.log to Log primitive
    match &term {
        Term::App(f, _) => assert!(matches!(f.as_ref(), Term::Prim(PrimOp::Log))),
        _ => panic!("expected App(Prim(Log), _)"),
    }
}

#[test]
fn lift_dom_method() {
    let term = lift_js("document.getElementById(\"main\")").unwrap();
    match &term {
        Term::App(f, _) => assert!(matches!(f.as_ref(), Term::Prim(PrimOp::DomCall))),
        _ => panic!("expected App(Prim(DomCall), _)"),
    }
}

#[test]
fn lift_dom_property_as_path_data() {
    let term = lift_js("navigator.userAgent").unwrap();
    match &term {
        Term::App(f, path) => {
            assert!(matches!(f.as_ref(), Term::Prim(PrimOp::DomGet)));
            assert_eq!(path.as_ref(), &Term::Str("navigator.userAgent".to_string()));
        }
        _ => panic!("expected App(Prim(DomGet), path)"),
    }
}

#[test]
fn lift_timer_as_host_dom_call() {
    let term = lift_js("setTimeout(function(){ document.title = \"ok\" }, 0)").unwrap();
    match &term {
        Term::App(f, path) => {
            assert!(matches!(f.as_ref(), Term::Prim(PrimOp::DomCall)));
            assert!(matches!(path.as_ref(), Term::Str(s) if s.starts_with("setTimeout\x1f")));
        }
        _ => panic!("expected App(Prim(DomCall), path)"),
    }
}

#[test]
fn lift_arrow_function() {
    let term = lift_js("(x) => x + 1").unwrap();
    let _ = term;
}

#[test]
fn lift_conditional() {
    let term = lift_js("if (true) { 42 } else { 0 }").unwrap();
    assert!(matches!(term, Term::App(_, _)));
}

#[test]
fn detect_js_input() {
    let result = detect_and_lift(b"1 + 2");
    assert!(result.is_ok());
}

#[test]
fn lift_boolean() {
    let term = lift_js("true").unwrap();
    assert_eq!(term, Term::Num(1));
    let term = lift_js("false").unwrap();
    assert_eq!(term, Term::Num(0));
}

#[test]
fn lift_null() {
    let term = lift_js("null").unwrap();
    assert_eq!(term, Term::Num(0));
}

#[test]
fn lift_string_concat_in_object() {
    let term = lift_js("({name: \"test\", value: 42})").unwrap();
    assert!(matches!(term, Term::Str(_)));
}

#[test]
fn lift_comparison() {
    let term = lift_js("5 === 5").unwrap();
    assert!(matches!(term, Term::App(_, _)));
}

// ── RT-12 · RT-13 · RT-14 reproduction tests (WEBFOLD-F2-T2) ───────────────────
#[test]
fn r12_operator_without_a_faithful_term_is_refused() {
    for (source, _symbol) in [
        ("7 % 4", "%"),
        ("a != b", "!="),
        ("a !== b", "!=="),
        ("a <= b", "<="),
        ("a >= b", ">="),
        ("a && b", "&&"),
        ("a || b", "||"),
    ] {
        match lift_js(source) {
            Ok(term) => panic!("RT-12: lift_js({source:?}) accepted, producing {term:?}"),
            Err(error) => assert!(
                error.starts_with("unsupported operator"),
                "{source}: unexpected refusal {error:?}"
            ),
        }
    }
}

#[test]
fn r12_faithful_operators_still_lift() {
    for source in [
        "a + b", "a - b", "a * b", "a / b", "a == b", "a === b", "a < b", "a > b",
    ] {
        assert!(lift_js(source).is_ok(), "{source} refused");
    }
    assert_eq!(lift_js("a > b").unwrap(), lift_js("b < a").unwrap());
}

#[test]
fn r13_string_literals_keep_utf8_and_decode_escapes() {
    assert_eq!(
        lift_js("\"caf\u{e9}\"").unwrap(),
        Term::Str("caf\u{e9}".to_string())
    );
    assert_eq!(lift_js("\"\\u0041\"").unwrap(), Term::Str("A".to_string()));
    assert_eq!(
        lift_js("\"\\ud83d\\ude00\"").unwrap(),
        Term::Str("\u{1f600}".to_string())
    );
    assert_eq!(
        lift_js("\"a\\x41\\0\\bb\\fc\\vd\"").unwrap(),
        Term::Str("aA\0\u{8}b\u{c}c\u{b}d".to_string())
    );
    assert_eq!(
        lift_js("\"x\\/y\\\\z\\\"q\\'\"").unwrap(),
        Term::Str("x/y\\z\"q'".to_string())
    );
    assert_eq!(
        lift_js("\"one\\\ntwo\"").unwrap(),
        Term::Str("onetwo".to_string())
    );
    assert_eq!(lift_js("\"\\z\"").unwrap(), Term::Str("z".to_string()));
}

#[test]
fn r14_wasm_lifting_refuses_instead_of_a_placeholder_term() {
    let header = b"\0asm\x01\0\0\0";
    match lift_wasm(header) {
        Ok(term) => panic!("RT-14: lift_wasm returned the placeholder {term:?}"),
        Err(error) => assert!(
            error.starts_with("wasm lifting is not implemented"),
            "unexpected refusal {error:?}"
        ),
    }
    assert!(
        detect_and_lift(header).is_err(),
        "detect_and_lift lifted a wasm binary"
    );
    assert!(
        detect_and_lift(b"1 + 2").is_ok(),
        "detect_and_lift rejected js"
    );
}

#[test]
fn r12_conditional_is_refused_instead_of_lifting_the_consequent() {
    // Every one of these lifted as its consequent before: `false ? 1 : 2` became `Num 1`.
    for source in [
        "false ? 1 : 2",
        "true ? 1 : 2",
        "a ? b : c",
        "1 ? 2 : 3",
        "x > y ? x : y",
        "f() ? g() : h()",
    ] {
        match lift_js(source) {
            Ok(term) => panic!("RT-12: lift_js({source:?}) accepted a conditional as {term:?}"),
            Err(error) => assert!(
                error.starts_with("unsupported conditional"),
                "{source}: unexpected refusal {error:?}"
            ),
        }
    }
    // The refusal names the construct and its cause, so the diagnostic is actionable.
    let error = lift_js("false ? 1 : 2").unwrap_err();
    assert!(error.contains('?'), "no conditional syntax in {error:?}");
    assert!(
        error.contains("no faithful representation in the Term algebra"),
        "no cause in {error:?}"
    );
    // A conditional nested in another expression is refused too, not reached around.
    assert!(lift_js("1 + (a ? b : c)").is_err());
    // Non-vacuity: each branch on its own lifts, so the refusal above is the conditional
    // and not this module rejecting the operands.
    assert_eq!(lift_js("1").unwrap(), Term::Num(1));
    assert!(lift_js("b").is_ok());
    assert!(lift_js("c").is_ok());
    assert!(lift_js("x > y").is_ok());
}

#[test]
fn r12_local_assignment_is_refused_instead_of_returning_the_value() {
    // `x` is bound by `let`, so `x = 2` is a rebinding. The DOM branch came first and
    // `dom_path_scoped` resolves a bound name to `local:<idx>`, which `is_dom_path` admits, so
    // this lifted as `App(Prim(DomSet), Str("local:0␟2"))` — a host-write term that leaves
    // `x` on its old value. With no DOM branch in the way it lifted as `K 2`, the
    // assignment's value, again with no update to the binding `x` reads.
    for source in [
        "let x = 1; x = 2;",
        "let x = 1; x = x + 1;",
        "var x = 1; x = 2;",
    ] {
        match lift_js(source) {
            Ok(term) => {
                panic!("RT-12: lift_js({source:?}) accepted a local assignment as {term:?}")
            }
            Err(error) => assert!(
                error.starts_with("unsupported assignment to local"),
                "{source}: unexpected refusal {error:?}"
            ),
        }
    }
    let error = lift_js("let x = 1; x = 2;").unwrap_err();
    assert!(error.contains("`x`"), "no bound name in {error:?}");
    assert!(
        error.contains("no faithful representation in the Term algebra"),
        "no cause in {error:?}"
    );
    // The statement-level `Assign` carries the same defect and is reachable through the public
    // `JsStmt` enum even though the parser only builds the expression form.
    let mut scope = apeiron::map::hashtrinity::Table::new();
    scope.put("x".to_string(), 0);
    let mut next = 1;
    let stmt = JsStmt::Assign {
        target: JsExpr::Ident("x".to_string()),
        value: JsExpr::Num(2),
    };
    match lift_stmt(&stmt, &mut scope, &mut next) {
        Ok(term) => panic!("RT-12: lift_stmt(Assign) accepted as {term:?}"),
        Err(error) => assert!(
            error.starts_with("unsupported assignment to local"),
            "unexpected refusal {error:?}"
        ),
    }
    // Non-vacuity, in three directions: a DOM assignment is a host effect the substrate
    // models, an unbound name creates a global rather than rebinding a local, and a local
    // read still lifts. Only the lost update is refused.
    assert!(lift_js("document.title = \"ok\"").is_ok());
    assert_eq!(lift_js("x = 5 + 3").unwrap(), lift_js("5 + 3").unwrap());
    assert!(lift_js("let x = 1; x").is_ok());
}

#[test]
fn argument_nodes_round_trip_and_malformed_text_is_refused() {
    let nodes = vec![
        ArgNode::Add(
            Box::new(ArgNode::Str("a:b,c".to_string())),
            Box::new(ArgNode::Num("-0".to_string())),
        ),
        ArgNode::Object(vec![
            ("k".to_string(), ArgNode::Text("local:3.field".to_string())),
            (
                "".to_string(),
                ArgNode::Array(vec![ArgNode::Undefined, ArgNode::Function]),
            ),
        ]),
        ArgNode::Bool(false),
        ArgNode::Null,
    ];
    let text = encode_args(&nodes).expect("plain strings encode");
    assert_eq!(decode_args(&text, nodes.len()), Some(nodes));
    // A string holding a separator cannot be encoded: the call is refused, never split.
    assert_eq!(encode_args(&[ArgNode::Str("x\u{1f}y".to_string())]), None);
    // Truncated, over-long and unknown text is refused.
    assert_eq!(decode_args("s9:short", 1), None);
    assert_eq!(decode_args("z", 2), None);
    assert_eq!(decode_args("zz", 1), None);
    assert_eq!(decode_args("?", 1), None);
}
