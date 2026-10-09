use std::panic::{catch_unwind, AssertUnwindSafe};

use webfold::fold::{fold_collapse, fold_residual};
use webfold::substrate::{PrimOp, System, Term, Value};

fn divide(a: i64, b: i64) -> Term {
    divide_terms(Term::Num(a), Term::Num(b))
}

fn divide_terms(dividend: Term, divisor: Term) -> Term {
    let partial = Term::App(Box::new(Term::Prim(PrimOp::Div)), Box::new(dividend));
    Term::App(Box::new(partial), Box::new(divisor))
}

fn subtract(a: i64, b: i64) -> Term {
    let partial = Term::App(Box::new(Term::Prim(PrimOp::Sub)), Box::new(Term::Num(a)));
    Term::App(Box::new(partial), Box::new(Term::Num(b)))
}

fn eval(term: &Term) -> Result<Value, String> {
    System::new(1024, "https://test/").eval(term)
}

#[test]
fn division_returns_the_normal_quotient_at_runtime_and_after_folding() {
    let term = divide(-21, 4);
    assert_eq!(eval(&term), Ok(Value::Num(-5)));
    assert_eq!(
        eval(&fold_collapse(&term)),
        Ok(Value::Num(-5)),
        "folded: {:?}",
        fold_collapse(&term)
    );
    assert_eq!(fold_collapse(&term), Term::Num(-5));
}

#[test]
fn division_by_zero_is_a_runtime_error_after_constant_folding() {
    let term = divide(7, 0);
    assert_eq!(
        fold_collapse(&term),
        term,
        "invalid constant division must not fold"
    );
    let folded = fold_residual(&term);
    assert_eq!(
        folded, term,
        "invalid constant division must remain for runtime"
    );
    assert!(eval(&folded).is_err());
}

#[test]
fn folded_denominator_zero_remains_a_runtime_error_in_the_residual() {
    let term = divide_terms(Term::Num(7), subtract(2, 2));
    assert!(eval(&fold_collapse(&term)).is_err());
    let residual = fold_residual(&term);
    assert!(
        eval(&residual).is_err(),
        "folding a denominator to zero must retain the runtime error"
    );
}

#[test]
fn signed_division_overflow_returns_an_error_instead_of_panicking() {
    let term = divide(i64::MIN, -1);
    let result = catch_unwind(AssertUnwindSafe(|| eval(&term)));
    assert!(
        matches!(result, Ok(Err(_))),
        "division overflow must return Err"
    );
}

#[test]
fn folded_signed_division_overflow_remains_for_runtime_error() {
    let term = divide(i64::MIN, -1);
    assert_eq!(
        fold_collapse(&term),
        term,
        "overflowing division must not fold"
    );
    let residual = fold_residual(&term);
    assert_eq!(
        residual, term,
        "overflowing division must remain for runtime"
    );
    assert!(eval(&residual).is_err());
}

#[test]
fn folded_denominator_minus_one_preserves_signed_overflow_in_the_residual() {
    let term = divide_terms(Term::Num(i64::MIN), divide(-2, 2));
    assert!(eval(&fold_collapse(&term)).is_err());
    let residual = fold_residual(&term);
    assert!(
        eval(&residual).is_err(),
        "folding the denominator to minus one must retain the overflow error"
    );
}
