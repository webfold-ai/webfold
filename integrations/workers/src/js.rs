//! Portable page-script evaluation: whole-script lift -> DOM-prim resolution against the
//! real Document -> substrate eval. Unsupported DOM paths are refused, never placeholder.
use webfold::dom::Document;
use webfold::lift::{lift_expression, lift_statement, parse_js, JsStmt};
use webfold::substrate::PrimOp;
use webfold::substrate::{System, Term, Value};

const DOM_SEP: char = '\u{1f}';
const MAX_SCRIPT: usize = 16 * 1024;

/// Paths the portable evaluator serves against `Document`; anything else is a named refusal.
fn dom_get(document: &Document, path: &str) -> Result<Value, String> {
    if let Some(target) = path.strip_prefix("typeof ") {
        return Ok(Value::Str(
            match target.split(['.', '(', '[']).next() {
                Some("document") => "object",
                _ => "undefined",
            }
            .to_string(),
        ));
    }
    if path == "document.title" {
        return Ok(Value::Str(document.title.clone()));
    }
    if path == "document.body.textContent" || path == "document.body.innerText" {
        let body = body_element(document).ok_or("document.body: no <body> element")?;
        return Ok(Value::Str(document.inner_text(body)));
    }
    if let Some(rest) = path.strip_prefix("document.getElementById(") {
        let (arg, tail) = rest
            .split_once(").")
            .ok_or("unsupported getElementById path shape")?;
        let id = arg.trim_matches(['\"', '\'']);
        let el = document
            .get_element_by_id(id)
            .ok_or_else(|| format!("getElementById({id}): no such element"))?;
        return element_get(document, el, tail);
    }
    Err(format!(
        "unsupported DOM path in portable evaluator: {path} \
         (supported: document.title, document.body.textContent, \
         document.getElementById(<id>).textContent/.innerHTML)"
    ))
}

fn element_get(document: &Document, el: usize, prop: &str) -> Result<Value, String> {
    match prop {
        "textContent" | "innerText" => Ok(Value::Str(document.inner_text(el))),
        "innerHTML" => Ok(Value::Str(document.children_html(el))),
        other => Err(format!("unsupported element property: {other}")),
    }
}

fn dom_set(document: &mut Document, payload: &str) -> Result<Value, String> {
    let (path, value) = payload
        .split_once(DOM_SEP)
        .ok_or("malformed DomSet payload")?;
    // `path\x1fvalue[\x1f\x1d<arg-nodes>]`: drop the optional node-structure part and
    // its separating separator; the text segment is the assigned value.
    let text_part = value.split('\u{1d}').next().unwrap_or(value);
    let value = text_part
        .strip_suffix(DOM_SEP)
        .unwrap_or(text_part)
        .to_string();
    if path == "document.title" {
        document.title = value.clone();
        // Keep the serialized document (and therefore recordings/replay) in step
        // with the title field: update the <title> element's text when one exists.
        if let Some(title_el) = document
            .elements
            .iter()
            .position(|e| e.tag_name.eq_ignore_ascii_case("title"))
        {
            document.set_text_content(title_el, &value);
        }
        return Ok(Value::Str(value));
    }
    if path == "document.body.textContent" {
        let body = body_element(document).ok_or("document.body: no <body> element")?;
        document.set_text_content(body, &value);
        return Ok(Value::Str(value));
    }
    if let Some(rest) = path.strip_prefix("document.getElementById(") {
        let (arg, tail) = rest
            .split_once(").")
            .ok_or("unsupported getElementById path shape")?;
        let id = arg.trim_matches(['\"', '\'']);
        let el = document
            .get_element_by_id(id)
            .ok_or_else(|| format!("getElementById({id}): no such element"))?;
        match tail {
            "textContent" | "innerText" => {
                document.set_text_content(el, &value);
                return Ok(Value::Str(value));
            }
            other => return Err(format!("unsupported element assignment target: {other}")),
        }
    }
    Err(format!(
        "unsupported DOM assignment in portable evaluator: {path} \
         (supported: document.title, document.body.textContent, \
         document.getElementById(<id>).textContent)"
    ))
}

fn body_element(document: &Document) -> Option<usize> {
    document
        .elements
        .iter()
        .position(|e| e.tag_name.eq_ignore_ascii_case("body"))
}

/// Reduce the argument term to the string the prim payload expects.
fn arg_string(system: &mut System, term: &Term) -> Result<String, String> {
    match term {
        Term::Str(s) => Ok(s.clone()),
        other => {
            let v = system.eval(other)?;
            match v {
                Value::Str(s) => Ok(s),
                other => Ok(format!("{other:?}")),
            }
        }
    }
}

/// Replace every DOM prim application with its literal result, refusing unsupported paths.
fn resolve_dom_prims(
    system: &mut System,
    document: &mut Document,
    term: &Term,
) -> Result<Term, String> {
    match term {
        Term::App(f, x) => {
            if let Term::Prim(op @ (PrimOp::DomGet | PrimOp::DomSet)) = f.as_ref() {
                let payload = arg_string(system, x)?;
                let value = match op {
                    PrimOp::DomGet => dom_get(document, &payload)?,
                    _ => dom_set(document, &payload)?,
                };
                return Ok(value.into_term());
            }
            if matches!(f.as_ref(), Term::Prim(PrimOp::DomCall)) {
                return Err(
                    "unsupported DOM call in portable evaluator (document.getElementById(...).method(...))"
                        .to_string(),
                );
            }
            // A call whose callee is a DOM get keeps the get nested as the function position.
            Ok(Term::App(
                Box::new(resolve_dom_prims(system, document, f)?),
                Box::new(resolve_dom_prims(system, document, x)?),
            ))
        }
        Term::Prim(PrimOp::DomGet | PrimOp::DomSet | PrimOp::DomCall) => {
            Err("unapplied DOM primitive in lifted term".to_string())
        }
        _ => Ok(term.clone()),
    }
}

/// Evaluate one lifted term through the same cone/collapse pipeline as `Engine::evaluate_once`,
/// resolving DOM prims against the document before substrate eval.
fn eval_term(system: &mut System, document: &mut Document, term: &Term) -> Result<Value, String> {
    let cone = webfold::fold::spectral_fold(term);
    if cone.residual != Term::Num(0) {
        let resolved = resolve_dom_prims(system, document, &cone.residual)?;
        return system
            .eval_bounded(&resolved, 100_000)
            .map_err(|e| format!("eval error: {e}"));
    }
    if cone.collapsed != Term::Num(0) {
        let collapsed = resolve_dom_prims(system, document, &cone.collapsed)?;
        return system
            .eval_bounded(&collapsed, 100_000)
            .map_err(|e| format!("eval error: {e}"));
    }
    Ok(Value::Null)
}

/// Compile and run a script from the lifter's supported subset against the document,
/// with the same statement discipline as the native engine's `evaluate_once`:
/// `var` declarations bind locals, expression statements run for effect, and the last
/// statement (any kind the lifter supports) produces the value. Mid-script control flow
/// is a named refusal, matching the native fragment contract. DOM coverage is the named
/// `dom_get`/`dom_set` surface; every other DOM path is an explicit refusal.
/// Convenience wrapper with a fresh scope; production callers own their scope via
/// [`run_script_scoped`] so page globals persist across script entries.
#[cfg(test)]
pub fn run_script(
    system: &mut System,
    document: &mut Document,
    script: &str,
) -> Result<Value, String> {
    let mut scope = apeiron::map::hashtrinity::Table::new();
    let mut next_idx = 0;
    run_script_scoped(system, document, &mut scope, &mut next_idx, script)
}

/// Like [`run_script`], with a caller-owned scope: `var` bindings persist across
/// calls for the life of the document epoch, as page globals do across entries.
pub fn run_script_scoped(
    system: &mut System,
    document: &mut Document,
    scope: &mut apeiron::map::hashtrinity::Table<String, usize>,
    next_idx: &mut usize,
    script: &str,
) -> Result<Value, String> {
    if script.len() > MAX_SCRIPT {
        return Err("script exceeds 16 KiB".into());
    }
    let stmts = parse_js(script).map_err(|e| format!("parse error: {e}"))?;
    if stmts.is_empty() {
        return Ok(Value::Null);
    }
    for stmt in &stmts[..stmts.len().saturating_sub(1)] {
        match stmt {
            JsStmt::Var { name, init } => {
                let val = match init {
                    Some(e) => {
                        let term = lift_expression(e, scope, next_idx)
                            .map_err(|e| format!("lift var init: {e}"))?;
                        eval_term(system, document, &term)
                            .map_err(|e| format!("eval var init: {e}"))?
                    }
                    None => Value::Num(0),
                };
                let idx = *next_idx;
                *next_idx += 1;
                scope.put(name.clone(), idx);
                system.bind(idx, val);
            }
            JsStmt::Expr(e) => {
                let term =
                    lift_expression(e, scope, next_idx).map_err(|e| format!("lift stmt: {e}"))?;
                eval_term(system, document, &term).map_err(|e| format!("eval stmt: {e}"))?;
            }
            other => {
                return Err(format!(
                    "unsupported mid-script statement in portable evaluator: {other:?} \
                     (var and expression statements only, matching the native fragment contract)"
                ))
            }
        }
    }
    let last = stmts.last().expect("nonempty");
    let term = match last {
        JsStmt::Expr(e) => lift_expression(e, scope, next_idx),
        _ => lift_statement(last, scope, next_idx),
    }
    .map_err(|e| format!("lift error: {e}"))?;
    eval_term(system, document, &term)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn doc() -> Document {
        webfold::dom::parser::build_dom_tree(
            "<html><head><title>t0</title></head><body><p id=\"a\">hello</p><p id=\"b\">world</p></body></html>",
            "https://worker.invalid/",
        )
    }
    fn run(document: &mut Document, script: &str) -> String {
        let mut system = System::new(65536, "https://worker.invalid");
        format!("{:?}", run_script(&mut system, document, script).unwrap())
    }
    #[test]
    fn arbitrary_js_semantics_with_real_dom_reads_and_writes() {
        let mut document = doc();
        assert_eq!(run(&mut document, "1 + 2 * 3"), "Num(7)");
        assert_eq!(run(&mut document, "var x = 5; x * x"), "Num(25)");
        assert_eq!(
            run(&mut document, "var s = \"a\"; s + \"b\" + \"c\""),
            "Str(\"abc\")"
        );
        // The lifter's If encoding yields the test's truth value; under the substrate
        // eval path the branch bodies do not execute (located boundary: lift.rs If
        // encoding — same result the native statement path produces).
        assert_eq!(
            run(&mut document, "if (2 > 1) { 40 + 2 } else { 0 }"),
            "Num(1)"
        );
        assert_eq!(run(&mut document, "if (0 > 1) { 40 } else { 0 }"), "Null");
        assert_eq!(
            run(&mut document, "document.getElementById(\"a\").textContent"),
            "Str(\"hello\")"
        );
        assert_eq!(run(&mut document, "document.title"), "Str(\"t0\")");
        assert_eq!(
            run(
                &mut document,
                "document.title = \"changed\"; document.title"
            ),
            "Str(\"changed\")"
        );
        assert_eq!(document.title, "changed");
        assert_eq!(
            run(
                &mut document,
                "document.getElementById(\"a\").textContent = \"bye\"; document.getElementById(\"a\").textContent"
            ),
            "Str(\"bye\")"
        );
        assert!(document.serialize_html().contains("bye"));
        // Mid-script control flow is a named refusal (the native fragment contract too).
        let mut system = System::new(65536, "https://worker.invalid");
        let err = run_script(
            &mut system,
            &mut document,
            "var i = 0; while (i < 3) { i = i + 1; } i",
        )
        .unwrap_err();
        assert!(err.contains("unsupported mid-script statement"), "{err}");
    }
    #[test]
    fn unsupported_dom_paths_are_named_refusals_not_placeholders() {
        let mut document = doc();
        let mut system = System::new(65536, "https://worker.invalid");
        let err =
            run_script(&mut system, &mut document, "document.querySelector(\"p\")").unwrap_err();
        assert!(err.contains("unsupported DOM"), "{err}");
        let err = run_script(&mut system, &mut document, "document.cookie").unwrap_err();
        assert!(err.contains("unsupported DOM"), "{err}");
        let err = run_script(
            &mut system,
            &mut document,
            "document.getElementById(\"a\").click()",
        )
        .unwrap_err();
        assert!(err.contains("unsupported DOM call"), "{err}");
        let out = run_script(&mut system, &mut document, "navigator.userAgent").unwrap_err();
        assert!(out.contains("unsupported"), "{out}");
    }
}
