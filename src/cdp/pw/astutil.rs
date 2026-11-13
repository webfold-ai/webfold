//! Helpers over the syntax tree that the evaluator uses: what a block or function declares, a name for an expression.

use super::value::*;
use std::rc::Rc;

/// Does a block declare anything that lives in a scope of its own (`let`, `const`, `class`, a function declaration)?
pub(super) fn block_declares(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| {
        matches!(
            bare(s),
            Stmt::Var(_, false) | Stmt::ClassDecl(..) | Stmt::FuncDecl(..)
        )
    })
}

/// A short source-like name for an expression, for error messages.
pub(super) fn describe_expr(e: &Expr) -> String {
    match e {
        Expr::Ident(n) => n.to_string(),
        Expr::Member {
            obj,
            prop,
            computed: false,
            ..
        } => match &**prop {
            Expr::Str(p) => format!("{}.{p}", describe_expr(obj)),
            _ => describe_expr(obj),
        },
        Expr::Member { obj, .. } => format!("{}[...]", describe_expr(obj)),
        Expr::This => "this".into(),
        Expr::Call { callee, .. } => format!("{}(...)", describe_expr(callee)),
        _ => "expression".into(),
    }
}

pub(super) fn pat_names(p: &Pat, out: &mut Vec<Rc<str>>) {
    match p {
        Pat::Ident(n) => out.push(n.name.clone()),
        Pat::Object(props, rest) => {
            for pr in props {
                pat_names(&pr.pat, out);
            }
            if let Some(r) = rest {
                out.push(r.clone());
            }
        }
        Pat::Array(items, rest) => {
            for it in items.iter().flatten() {
                pat_names(&it.0, out);
            }
            if let Some(r) = rest {
                pat_names(r, out);
            }
        }
        Pat::Target(_) => {}
    }
}

/// The statement under any position wrappers.
pub(super) fn bare(s: &Stmt) -> &Stmt {
    match s {
        Stmt::At(_, _, inner) => bare(inner),
        other => other,
    }
}

/// Names `var` declares anywhere in `stmts`, not looking inside nested functions.
pub(super) fn collect_vars(stmts: &[Stmt], out: &mut Vec<Rc<str>>) {
    for s in stmts {
        match s {
            Stmt::Var(decls, true) => decls.iter().for_each(|(p, _)| pat_names(p, out)),
            Stmt::If(_, a, b) => {
                collect_vars(std::slice::from_ref(a), out);
                if let Some(b) = b {
                    collect_vars(std::slice::from_ref(b), out);
                }
            }
            Stmt::For { init, body, .. } => {
                if let Some(i) = init {
                    collect_vars(std::slice::from_ref(i), out);
                }
                collect_vars(std::slice::from_ref(body), out);
            }
            Stmt::ForOf { body, .. } => collect_vars(std::slice::from_ref(body), out),
            Stmt::While(_, b) | Stmt::DoWhile(b, _) | Stmt::Labeled(_, b) => {
                collect_vars(std::slice::from_ref(b), out)
            }
            Stmt::Try {
                block,
                handler,
                finalizer,
                ..
            } => {
                collect_vars(block, out);
                if let Some(h) = handler {
                    collect_vars(h, out);
                }
                if let Some(f) = finalizer {
                    collect_vars(f, out);
                }
            }
            Stmt::Switch(_, cases) => cases.iter().for_each(|(_, b)| collect_vars(b, out)),
            Stmt::Block(b) => collect_vars(b, out),
            Stmt::At(_, _, b) => collect_vars(std::slice::from_ref(b), out),
            _ => {}
        }
    }
}
