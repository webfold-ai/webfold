//! webfold lift — JS/WASM → Term universalLift decoder.
//!
//! UniversalEncoding.lean: every surface (JS source, WASM bytecode) is `List α →
//! universalLift → Term → fromTerm(substrate)`. There is one ingestion, no per-format
//! parser — the opcodes ARE the alphabet α, mapped to the Term algebra.
//!
//! apeiron faces:
//!   NB (Set)     = reserved keywords (presence check for identifier disambiguation)
//!   B  (Map)     = scope: name → de Bruijn index (replace on entry)
//!   Stream buffer                = JS expression sequence → combinator composition chain
//!   4th (Graph)  = AST adjacency (parent/child in parsing), consumed by lift
use crate::substrate::{PrimOp, Term};

const DOM_SEP: &str = "\x1f";

/// Marks the trailing part of a DOM call payload: one letter per argument giving its literal kind
/// (see `literal_kind`). It is not an argument; the engine strips it before the call.
pub const ARG_KINDS_MARK: char = '\u{1e}';

/// Marks the trailing part of a binding call that carries each argument's structure, encoded by
/// `encode_args` (the engine evaluates it for the binding protocol; see `cdp_hooks`).
pub const ARG_NODES_MARK: char = '\u{1d}';

/// The structure of a call argument, as far as the binding protocol needs its value: a literal,
/// a name or member path read as the page reads it, a `+` of two arguments, an object or an array
/// of those. The engine evaluates it at run time, so a local or a concatenation has its value.
#[derive(Clone, Debug, PartialEq)]
pub enum ArgNode {
    Str(String),
    /// A number, as its text (`-0`, `1e3`, `NaN`, `Infinity`, `-Infinity`).
    Num(String),
    Bool(bool),
    Null,
    Undefined,
    /// A function or an arrow function.
    Function,
    /// A name or a member path, read as the page's text is read (`local:N`, a global path).
    Text(String),
    Add(Box<ArgNode>, Box<ArgNode>),
    Object(Vec<(String, ArgNode)>),
    Array(Vec<ArgNode>),
}

/// The structure of an argument, or `None` for an argument the lifter cannot evaluate (a call, an
/// unlowered member chain, a fractional literal). Such a call is refused at run time.
fn arg_node(
    expr: &JsExpr,
    scope: &apeiron::map::hashtrinity::Table<String, usize>,
) -> Option<ArgNode> {
    match expr {
        JsExpr::Str(s) => Some(ArgNode::Str(s.clone())),
        JsExpr::Num(n) => Some(ArgNode::Num(n.to_string())),
        JsExpr::Bool(b) => Some(ArgNode::Bool(*b)),
        JsExpr::Null => Some(ArgNode::Null),
        JsExpr::Ident(s) if s == "undefined" && scope.get(s).is_none() => Some(ArgNode::Undefined),
        JsExpr::Ident(s) => Some(ArgNode::Text(
            scope
                .get(s)
                .map_or_else(|| s.clone(), |idx| format!("local:{idx}")),
        )),
        JsExpr::Unary {
            op: UnaryOp::Neg,
            arg,
        } => match arg.as_ref() {
            JsExpr::Num(n) => Some(ArgNode::Num(format!("-{n}"))),
            JsExpr::Ident(s) if s == "Infinity" && scope.get(s).is_none() => {
                Some(ArgNode::Num("-Infinity".to_string()))
            }
            _ => None,
        },
        JsExpr::Group(e) => arg_node(e, scope),
        JsExpr::Function { .. } | JsExpr::ArrowFunction { .. } => Some(ArgNode::Function),
        JsExpr::Object(entries) => entries
            .iter()
            .map(|(k, v)| Some((k.clone(), arg_node(v, scope)?)))
            .collect::<Option<Vec<_>>>()
            .map(ArgNode::Object),
        JsExpr::Array(elems) => elems
            .iter()
            .map(|e| arg_node(e, scope))
            .collect::<Option<Vec<_>>>()
            .map(ArgNode::Array),
        JsExpr::BinOp {
            op: BinOp::Add,
            left,
            right,
        } => Some(ArgNode::Add(
            Box::new(arg_node(left, scope)?),
            Box::new(arg_node(right, scope)?),
        )),
        JsExpr::Member { .. } | JsExpr::Index { .. } => {
            dom_path_scoped(expr, scope).map(ArgNode::Text)
        }
        _ => None,
    }
}

fn push_len_text(out: &mut String, text: &str) {
    out.push_str(&format!("{}:{text}", text.len()));
}

fn encode_node(node: &ArgNode, out: &mut String) {
    match node {
        ArgNode::Str(s) => {
            out.push('s');
            push_len_text(out, s);
        }
        ArgNode::Num(t) => {
            out.push('n');
            push_len_text(out, t);
        }
        ArgNode::Text(t) => {
            out.push('x');
            push_len_text(out, t);
        }
        ArgNode::Bool(true) => out.push('T'),
        ArgNode::Bool(false) => out.push('F'),
        ArgNode::Null => out.push('z'),
        ArgNode::Undefined => out.push('u'),
        ArgNode::Function => out.push('g'),
        ArgNode::Add(a, b) => {
            out.push('+');
            encode_node(a, out);
            encode_node(b, out);
        }
        ArgNode::Object(entries) => {
            out.push_str(&format!("o{}:", entries.len()));
            for (key, value) in entries {
                push_len_text(out, key);
                encode_node(value, out);
            }
        }
        ArgNode::Array(items) => {
            out.push_str(&format!("a{}:", items.len()));
            for item in items {
                encode_node(item, out);
            }
        }
    }
}

/// The text of a binding call's argument structures, or `None` when a string would collide with
/// the payload's separators.
fn encode_args(nodes: &[ArgNode]) -> Option<String> {
    let mut out = String::new();
    for node in nodes {
        encode_node(node, &mut out);
    }
    (!out.contains([ARG_KINDS_MARK, ARG_NODES_MARK]) && !out.contains(DOM_SEP)).then_some(out)
}

/// Reads `count` argument structures written by `encode_args`; `None` if the text is malformed.
pub fn decode_args(text: &str, count: usize) -> Option<Vec<ArgNode>> {
    let mut reader = NodeReader { rest: text };
    let nodes = (0..count)
        .map(|_| reader.node())
        .collect::<Option<Vec<_>>>()?;
    reader.rest.is_empty().then_some(nodes)
}

struct NodeReader<'a> {
    rest: &'a str,
}

impl NodeReader<'_> {
    fn take(&mut self) -> Option<char> {
        let c = self.rest.chars().next()?;
        self.rest = &self.rest[c.len_utf8()..];
        Some(c)
    }

    /// A decimal count followed by `:`.
    fn count(&mut self) -> Option<usize> {
        let end = self.rest.find(|c: char| !c.is_ascii_digit())?;
        let n = self.rest[..end].parse().ok()?;
        self.rest = self.rest[end..].strip_prefix(':')?;
        Some(n)
    }

    /// A length in bytes, `:`, then that many bytes of text.
    fn len_text(&mut self) -> Option<String> {
        let n = self.count()?;
        let text = self.rest.get(..n)?.to_string();
        self.rest = &self.rest[n..];
        Some(text)
    }

    fn node(&mut self) -> Option<ArgNode> {
        Some(match self.take()? {
            's' => ArgNode::Str(self.len_text()?),
            'n' => ArgNode::Num(self.len_text()?),
            'x' => ArgNode::Text(self.len_text()?),
            'T' => ArgNode::Bool(true),
            'F' => ArgNode::Bool(false),
            'z' => ArgNode::Null,
            'u' => ArgNode::Undefined,
            'g' => ArgNode::Function,
            '+' => {
                let a = self.node()?;
                let b = self.node()?;
                ArgNode::Add(Box::new(a), Box::new(b))
            }
            'o' => {
                let count = self.count()?;
                let mut entries = Vec::new();
                for _ in 0..count {
                    let key = self.len_text()?;
                    entries.push((key, self.node()?));
                }
                ArgNode::Object(entries)
            }
            'a' => {
                let count = self.count()?;
                let mut items = Vec::new();
                for _ in 0..count {
                    items.push(self.node()?);
                }
                ArgNode::Array(items)
            }
            _ => return None,
        })
    }
}

/// The index of a local named by a plain `local:N` text (no accessor).
pub fn plain_local(text: &str) -> Option<usize> {
    text.strip_prefix("local:")?.parse().ok()
}

/// The structure of a `const`/`let`/`var` initializer whose value is fixed by the initializer: a
/// literal, or a plain read of other locals (locals are never reassigned). `None` for an
/// initializer that reads a page value, which can change after the declaration.
pub fn literal_local(
    expr: &JsExpr,
    scope: &apeiron::map::hashtrinity::Table<String, usize>,
) -> Option<ArgNode> {
    fn fixed(node: &ArgNode) -> bool {
        match node {
            ArgNode::Text(text) => plain_local(text).is_some(),
            ArgNode::Add(a, b) => fixed(a) && fixed(b),
            ArgNode::Object(entries) => entries.iter().all(|(_, v)| fixed(v)),
            ArgNode::Array(items) => items.iter().all(fixed),
            _ => true,
        }
    }
    arg_node(expr, scope).filter(fixed)
}

/// Whether a call's callee may name a page binding: a free identifier, or `window.` or
/// `globalThis.` followed by one name. Host and DOM APIs keep their own call paths.
fn is_binding_candidate(
    callee: &JsExpr,
    path: &str,
    scope: &apeiron::map::hashtrinity::Table<String, usize>,
) -> bool {
    match callee {
        JsExpr::Ident(name) => {
            scope.get(name).is_none() && !is_host_path(name) && !is_dom_path(name)
        }
        JsExpr::Member { object, .. } => {
            matches!(object.as_ref(), JsExpr::Ident(root)
                if (root == "window" || root == "globalThis") && scope.get(root).is_none())
                && !is_host_path(path)
        }
        _ => false,
    }
}

/// The `DomCall` term of a binding candidate. Each argument has its text (as a DOM argument) and
/// its structure. If an argument has no structure the call is refused: its arguments are empty and
/// every kind letter is `r`, which the engine turns into a thrown error on a binding route.
fn binding_call_term(
    path: String,
    args: &[JsExpr],
    scope: &apeiron::map::hashtrinity::Table<String, usize>,
) -> Term {
    let nodes: Option<Vec<ArgNode>> = args.iter().map(|arg| arg_node(arg, scope)).collect();
    let mut parts = vec![path];
    match nodes.as_deref().and_then(encode_args) {
        Some(encoded) => {
            parts.extend(
                args.iter()
                    .map(|arg| dom_arg_scoped(arg, scope).unwrap_or_default()),
            );
            parts.push(format!(
                "{ARG_KINDS_MARK}{}",
                args.iter().map(literal_kind).collect::<String>()
            ));
            parts.push(format!("{ARG_NODES_MARK}{encoded}"));
        }
        None => {
            parts.extend(args.iter().map(|_| String::new()));
            parts.push(format!("{ARG_KINDS_MARK}{}", "r".repeat(args.len())));
        }
    }
    Term::App(
        Box::new(Term::Prim(PrimOp::DomCall)),
        Box::new(Term::Str(parts.join(DOM_SEP))),
    )
}

/// The literal kind of a call argument: `s` a string literal, `n` a number, `b` a boolean, `z`
/// null, `u` undefined; any other argument is `x` and its kind is read from its value.
fn literal_kind(expr: &JsExpr) -> char {
    match expr {
        JsExpr::Str(_) => 's',
        JsExpr::Num(_) => 'n',
        JsExpr::Bool(_) => 'b',
        JsExpr::Null => 'z',
        JsExpr::Ident(s) if s == "undefined" => 'u',
        JsExpr::Group(e) => literal_kind(e),
        _ => 'x',
    }
}
/// Prefix of a `DomGet` payload meaning `typeof <path>`, resolved when the term runs.
pub(crate) const TYPEOF_DOM_PREFIX: &str = "typeof ";

mod lexer;
mod parser;
pub use lexer::Token;
use lexer::*;
use parser::*;
pub use parser::{BinOp, JsExpr, JsStmt, UnaryOp};

// §4. JS AST → TERM (the universalLift)

/// Lift a JS expression into a Term combinator tree.
/// apeiron B Map: scope chain (name → de Bruijn index).
pub fn lift_js(js: &str) -> Result<Term, String> {
    let stmts = parse_js(js)?;
    let mut scope: apeiron::map::hashtrinity::Table<String, usize> =
        apeiron::map::hashtrinity::Table::new();
    let mut next_idx = 0;

    let term = lift_stmts(&stmts, &mut scope, &mut next_idx)?;
    Ok(term)
}

fn lift_stmts(
    stmts: &[JsStmt],
    scope: &mut apeiron::map::hashtrinity::Table<String, usize>,
    next: &mut usize,
) -> Result<Term, String> {
    if stmts.is_empty() {
        return Ok(Term::Num(0));
    }
    // Compose statements as App chains: each is a `λ_.next(prev)`
    // For single statements, just lift the expression
    if stmts.len() == 1 {
        lift_stmt(&stmts[0], scope, next)
    } else {
        let mut result = lift_stmt(&stmts[0], scope, next)?;
        for stmt in &stmts[1..] {
            let next_term = lift_stmt(stmt, scope, next)?;
            result = Term::App(
                Box::new(Term::S),
                Box::new(Term::App(
                    Box::new(Term::K),
                    Box::new(Term::App(Box::new(next_term), Box::new(result))),
                )),
            );
        }
        Ok(result)
    }
}

fn lift_stmt(
    stmt: &JsStmt,
    scope: &mut apeiron::map::hashtrinity::Table<String, usize>,
    next: &mut usize,
) -> Result<Term, String> {
    match stmt {
        JsStmt::Expr(e) => lift_expr(e, scope, next),
        JsStmt::Block(stmts) => lift_stmts(stmts, scope, next),
        JsStmt::Var { name, init } => {
            let val = match init {
                Some(e) => lift_expr(e, scope, next)?,
                None => Term::Num(0),
            };
            // Bind: assign de Bruijn index and extend scope
            let idx = *next;
            *next += 1;
            scope.put(name.clone(), idx);
            // Var binding = λ. body with var inserted — simplified:
            // We'll use a direct sequence: (λx. body) val
            Ok(Term::App(
                Box::new(Term::S),
                Box::new(Term::App(
                    Box::new(Term::K),
                    Box::new(Term::App(Box::new(Term::Var(idx)), Box::new(val))),
                )),
            ))
        }
        JsStmt::Return(Some(e)) => lift_expr(e, scope, next),
        JsStmt::Return(None) => Ok(Term::Num(0)),
        JsStmt::If {
            test,
            consequent,
            alternate,
        } => {
            let test_t = lift_expr(test, scope, next)?;
            let cons_t = lift_stmt(consequent, scope, next)?;
            match alternate {
                Some(alt) => {
                    let _alt_t = lift_stmt(alt, scope, next)?;
                    // If = test(cons, alt) as SKI: S (K cons) (K alt) test → test cons alt
                    // Simplified: apply test as boolean selector
                    Ok(Term::App(
                        Box::new(Term::App(
                            Box::new(Term::App(
                                Box::new(Term::Prim(PrimOp::Eq)),
                                Box::new(Term::Num(1)),
                            )),
                            Box::new(test_t),
                        )),
                        Box::new(Term::App(Box::new(Term::K), Box::new(Term::K))),
                    ))
                    // Real impl would use a proper if-then-else combinator
                }
                None => Ok(cons_t),
            }
        }
        JsStmt::For {
            init,
            test,
            update,
            body,
        } => {
            // Simplified: for(init; test; update) body → lift init then run body while test
            // In SKI, we approximate: init, then recursive application
            let init_t = lift_stmt(init, scope, next)?;
            let _body_t = lift_stmt(body, scope, next)?;
            let _update_t = lift_expr(update, scope, next)?;
            let _test_t = lift_expr(test, scope, next)?;
            // For now: just the init term (loop collapse in fold.rs)
            Ok(init_t)
        }
        JsStmt::While { test: _, body } => {
            // Simplified: while loop → just the body (loop collapse in fold.rs)
            lift_stmt(body, scope, next)
        }
        JsStmt::Assign { target, value } => {
            let val_t = lift_expr(value, scope, next)?;
            if let JsExpr::Ident(name) = target {
                if scope.get(name).is_some() {
                    return Err(assign_local_refusal(name));
                }
            }
            Ok(val_t)
        }
    }
}

fn lift_expr(
    expr: &JsExpr,
    scope: &mut apeiron::map::hashtrinity::Table<String, usize>,
    next: &mut usize,
) -> Result<Term, String> {
    match expr {
        JsExpr::Num(n) => Ok(Term::Num(*n)),
        JsExpr::Str(s) => Ok(Term::Str(s.clone())),
        JsExpr::Bool(b) => Ok(Term::Num(if *b { 1 } else { 0 })),
        JsExpr::Null => Ok(Term::Num(0)),
        JsExpr::This => Ok(Term::Var(0)), // `this` is the first binding
        JsExpr::Ident(name) => {
            if let Some(&idx) = scope.get(name) {
                Ok(Term::Var(idx))
            } else if name == "undefined" {
                // The value `undefined` lowers as it always did, to the same term as `null`.
                Ok(Term::Num(0))
            } else {
                // Unknown identifier — emit as a string (for DOM APIs etc.)
                Ok(Term::Str(name.clone()))
            }
        }
        JsExpr::Member {
            object,
            property,
            optional,
        } => {
            if let Some(path) = dom_path_scoped(expr, scope) {
                if !optional {
                    return Ok(Term::App(
                        Box::new(Term::Prim(PrimOp::DomGet)),
                        Box::new(Term::Str(path)),
                    ));
                }
                // Optional chain — wrap in a DomGet that returns null on miss
                return Ok(Term::App(
                    Box::new(Term::Prim(PrimOp::DomGet)),
                    Box::new(Term::Str(path)),
                ));
            }
            let _obj_t = lift_expr(object, scope, next)?;
            Ok(Term::Str(format!("<prop:{}>", property)))
        }
        JsExpr::Index {
            object,
            index,
            optional: _,
        } => {
            let obj_t = lift_expr(object, scope, next)?;
            let idx_t = lift_expr(index, scope, next)?;
            if let Some(path) = dom_path_scoped(object, scope) {
                let key = literal_arg(index).unwrap_or_else(|| format!("{idx_t:?}"));
                return Ok(Term::App(
                    Box::new(Term::Prim(PrimOp::DomGet)),
                    Box::new(Term::Str(format!("{path}[{key}]"))),
                ));
            }
            Ok(Term::App(
                Box::new(Term::App(
                    Box::new(Term::Prim(PrimOp::DomCall)),
                    Box::new(idx_t),
                )),
                Box::new(obj_t),
            ))
        }
        JsExpr::Call {
            callee,
            args,
            optional: _,
        } => {
            let callee_t = lift_expr(callee, scope, next)?;
            if let Some(path) = dom_path_scoped(callee, scope) {
                // A call that may name a page binding (`Runtime.addBinding`, or a function
                // Playwright exposed) is always routed as a DOM call, so the engine decides at run
                // time (`MoliSpec.Binding.route`) whatever its arguments are.
                if is_binding_candidate(callee, &path, scope) {
                    return Ok(binding_call_term(path, args, scope));
                }
                if is_dom_path(&path) || is_host_path(&path) {
                    let arguments = args
                        .iter()
                        .map(|arg| dom_arg_scoped(arg, scope))
                        .collect::<Option<Vec<_>>>()
                        .ok_or_else(|| "unsupported DOM call argument".to_string())?;
                    return Ok(dom_call_term(path, arguments, args));
                }
            }

            // Non-DOM host calls remain ordinary primitives.
            if let JsExpr::Member {
                object, property, ..
            } = callee.as_ref()
            {
                let prim = match property.as_str() {
                    "log" => Some(PrimOp::Log),
                    "fetch" => Some(PrimOp::Fetch),
                    _ => None,
                };
                if let Some(op) = prim {
                    let obj_t = lift_expr(object, scope, next)?;
                    let _ = obj_t; // the object context — used for dispatch
                                   // Apply prim to first arg
                    return match args.first() {
                        Some(arg) => {
                            let arg_t = lift_expr(arg, scope, next)?;
                            Ok(Term::App(Box::new(Term::Prim(op)), Box::new(arg_t)))
                        }
                        None => Ok(Term::Prim(op)),
                    };
                }
            }
            // General call: build apply chain
            let mut term = callee_t;
            for arg in args {
                let arg_t = lift_expr(arg, scope, next)?;
                term = Term::App(Box::new(term), Box::new(arg_t));
            }
            Ok(term)
        }
        JsExpr::BinOp { op, left, right } => {
            // Only operators whose JS meaning the Term algebra reproduces exactly are lifted.
            // PrimOp carries no remainder, no negated comparison, no non-strict order and no
            // short-circuiting, so a remainder used to lift as Div and an inequality as Eq — a
            // term that computes something else, silently. Those operators are refused here
            // instead (RT-12). The one rewrite kept is `a > b`, exactly `a < b` with the
            // operands swapped.
            if !matches!(
                op,
                BinOp::Add
                    | BinOp::Sub
                    | BinOp::Mul
                    | BinOp::Div
                    | BinOp::Eq
                    | BinOp::EqStrict
                    | BinOp::Lt
                    | BinOp::Gt
            ) {
                return Err(format!(
                    "unsupported operator {}: no faithful representation in the Term algebra",
                    bin_op_source(*op)
                ));
            }
            let left_t = lift_expr(left, scope, next)?;
            let right_t = lift_expr(right, scope, next)?;
            let prim = match op {
                BinOp::Add => PrimOp::Add,
                BinOp::Sub => PrimOp::Sub,
                BinOp::Mul => PrimOp::Mul,
                BinOp::Div => PrimOp::Div,
                BinOp::Eq | BinOp::EqStrict => PrimOp::Eq,
                BinOp::Lt | BinOp::Gt => PrimOp::Lt,
                _ => unreachable!("operators without a faithful primitive were refused above"),
            };
            if *op == BinOp::Gt {
                // a > b → b < a
                Ok(Term::App(
                    Box::new(Term::App(Box::new(Term::Prim(prim)), Box::new(right_t))),
                    Box::new(left_t),
                ))
            } else {
                Ok(Term::App(
                    Box::new(Term::App(Box::new(Term::Prim(prim)), Box::new(left_t))),
                    Box::new(right_t),
                ))
            }
        }
        JsExpr::Unary { op, arg } => {
            let arg_t = lift_expr(arg, scope, next)?;
            match op {
                UnaryOp::Neg => Ok(Term::App(
                    Box::new(Term::App(
                        Box::new(Term::Prim(PrimOp::Sub)),
                        Box::new(Term::Num(0)),
                    )),
                    Box::new(arg_t),
                )),
                UnaryOp::Not => {
                    // !a = eq(a, 0)
                    Ok(Term::App(
                        Box::new(Term::App(Box::new(Term::Prim(PrimOp::Eq)), Box::new(arg_t))),
                        Box::new(Term::Num(0)),
                    ))
                }
                UnaryOp::TypeOf => {
                    // `typeof <free identifier>` is decided when the term runs, as a page binding
                    // (`typeof` of a binding is "function", `MoliSpec.Binding.route`).
                    if let JsExpr::Ident(name) = arg.as_ref() {
                        if name == "undefined" && scope.get(name).is_none() {
                            return Ok(Term::Str("undefined".to_string()));
                        }
                        if scope.get(name).is_none() {
                            return Ok(Term::App(
                                Box::new(Term::Prim(PrimOp::DomGet)),
                                Box::new(Term::Str(format!("{TYPEOF_DOM_PREFIX}{name}"))),
                            ));
                        }
                    }
                    // `typeof <dom path>` is decided when the term runs: a page binding or a
                    // global that is not set yet cannot be told apart at lift time.
                    if let Term::App(f, x) = &arg_t {
                        if let (Term::Prim(PrimOp::DomGet), Term::Str(path)) =
                            (f.as_ref(), x.as_ref())
                        {
                            if !path.starts_with("local:") {
                                return Ok(Term::App(
                                    Box::new(Term::Prim(PrimOp::DomGet)),
                                    Box::new(Term::Str(format!("{TYPEOF_DOM_PREFIX}{path}"))),
                                ));
                            }
                        }
                    }
                    // typeof a — approximated by the term's constructor at lift time
                    Ok(Term::Str(match &arg_t {
                        Term::Num(_) => "number".to_string(),
                        Term::Str(_) => "string".to_string(),
                        Term::Prim(PrimOp::DomGet)
                        | Term::Prim(PrimOp::DomSet)
                        | Term::Prim(PrimOp::DomCall) => "string".to_string(),
                        Term::Prim(_) => "function".to_string(),
                        Term::App(f, _)
                            if matches!(
                                f.as_ref(),
                                Term::Prim(
                                    PrimOp::DomGet | PrimOp::DomCall | PrimOp::Log | PrimOp::Fetch
                                )
                            ) =>
                        {
                            "string".to_string()
                        }
                        _ => "undefined".to_string(),
                    }))
                }
            }
        }
        JsExpr::Assign { target, value } => {
            let val_t = lift_expr(value, scope, next)?;
            // Refuse a rebinding ahead of the DOM branch, because `dom_path_scoped` maps a bound
            // name to `local:<idx>` and `is_dom_path` admits a `local:` prefix: a rebinding would
            // otherwise leave as `DomSet`, and `PrimOp::DomSet` reduces to
            // `Term::Str("<dom:set:…>")` without writing the locals stack — the next read of the
            // name still sees the old value, under a host-write term.
            if let JsExpr::Ident(name) = target.as_ref() {
                if scope.get(name).is_some() {
                    return Err(assign_local_refusal(name));
                }
            }
            if let Some(path) = dom_path_scoped(target, scope) {
                if is_dom_path(&path) {
                    let text = dom_arg_scoped(value, scope)
                        .ok_or_else(|| format!("unsupported DOM assignment value for {path}"))?;
                    // The value's structure travels with the text (as a call's arguments do), so a
                    // page global keeps the kind the page computes for it.
                    let mut parts = vec![path, text];
                    if let Some(node) = arg_node(value, scope) {
                        if let Some(encoded) = encode_args(std::slice::from_ref(&node)) {
                            parts.push(format!("{ARG_NODES_MARK}{encoded}"));
                        }
                    }
                    return Ok(Term::App(
                        Box::new(Term::Prim(PrimOp::DomSet)),
                        Box::new(Term::Str(parts.join(DOM_SEP))),
                    ));
                }
            }
            Ok(val_t)
        }
        JsExpr::Object(entries) => {
            // Object literal → string pairs for now
            let mut parts: Vec<String> = Vec::new();
            for (k, v) in entries {
                let v_str = format!("{:?}", lift_expr(v, scope, next).unwrap_or(Term::Num(0)));
                parts.push(format!("{}:{}", k, v_str));
            }
            Ok(Term::Str(parts.join(",")))
        }
        JsExpr::Array(elems) => {
            let mut terms = Vec::new();
            for e in elems {
                terms.push(lift_expr(e, scope, next)?);
            }
            // Array as comma-separated string for now
            Ok(Term::Str(format!("[{}]", terms.len())))
        }
        JsExpr::Function { params, body } => {
            // Allocate de Bruijn indices for params
            let base = *next;
            *next += params.len();
            for (i, p) in params.iter().enumerate() {
                scope.put(p.clone(), base + i);
            }
            let body_t = lift_stmts(body, scope, next)?;
            // For now, just return the body (closure modeling deferred)
            Ok(body_t)
        }
        JsExpr::ArrowFunction { params, body } => {
            let base = *next;
            *next += params.len();
            for (i, p) in params.iter().enumerate() {
                scope.put(p.clone(), base + i);
            }
            let body_t = lift_expr(body, scope, next)?;
            Ok(body_t)
        }
        JsExpr::Group(e) => lift_expr(e, scope, next),
        JsExpr::Block(stmts) => lift_stmts(stmts, scope, next),
        JsExpr::Ternary { .. } => Err(ternary_refusal()),
        JsExpr::Optional { expr } => lift_expr(expr, scope, next),
    }
}

/// Diagnostic for `test ? consequent : alternate`.
///
/// `Term` is `Var | K | S | I | Iota | App | Num | Str | Prim`, and this lifter's booleans are
/// numbers: `Bool(b)` is `Num 1`/`Num 0` and `!a` is `Eq(a, 0)`. A selector therefore needs a
/// `Num` head to choose between two branches, and the substrate cannot do that — a `Num`/`Str`
/// in function position is a stuck redex (`cannot apply function to …`,
/// `src/substrate.rs`) — and no `PrimOp` takes a test with both branches. `App(App(test, cons),
/// alt)` is a Church selector over a *Church* boolean, which this lifter never produces. Lifting
/// the consequent alone answered `1` for `false ? 1 : 2`, a term computing a different value than
/// the source (RT-12). A faithful encoding needs a primitive and an evaluator arm, i.e. an edit to
/// `src/substrate.rs`, which this module does not own; refuse until one exists.
fn ternary_refusal() -> String {
    "unsupported conditional `test ? consequent : alternate`: no faithful representation in the \
     Term algebra"
        .to_string()
}

/// Diagnostic for assigning to a name the scope already binds.
///
/// A rebinding has no faithful representation in the Term algebra as it stands, and the two routes
/// it used to take both dropped the update:
///
/// * Returning the value — as `K val`, or bare — computes the assignment's result and never the
///   update, so a later read of the name sees the old value.
/// * Routing it through `dom_path_scoped`/`is_dom_path`, which admit a `local:<idx>` prefix,
///   emits `DomSet("local:<idx>…")`; `PrimOp::DomSet` reduces to `Term::Str("<dom:set:…>")` and
///   the substring `local:` appears nowhere in `src/substrate.rs`, so no locals slot is written.
///
/// `Ident` reads `Term::Var(idx)`, resolved by `get_local`, whose only writer is `set_local` on
/// the host binding path — no `Term` writes it. `PrimOp::Store` is the nearest candidate and is a
/// no-op: it takes no slot and returns its argument as a `Str`. Re-`put`ting the name at lift time
/// does not help either, since the index is what `Ident` reads and the slot holds the
/// pre-assignment value at run time. Both shapes compute something else, silently (RT-12). A
/// faithful update needs a primitive that writes the locals stack, i.e. an edit to
/// `src/substrate.rs`; refuse until one exists.
///
/// Assignment to an unbound name is not this clause: that creates a global rather than rebinding
/// a local, and it is not a lost update.
fn assign_local_refusal(name: &str) -> String {
    format!(
        "unsupported assignment to local `{name}`: no faithful representation in the Term algebra"
    )
}

fn literal_arg(expr: &JsExpr) -> Option<String> {
    match expr {
        JsExpr::Str(s) => Some(s.clone()),
        JsExpr::Num(n) => Some(n.to_string()),
        JsExpr::Bool(b) => Some(if *b { "true" } else { "false" }.to_string()),
        JsExpr::Null => Some("null".to_string()),
        // The text of `undefined` stays `null`; its kind is the argument's literal kind.
        JsExpr::Ident(s) if s == "undefined" => Some("null".to_string()),
        JsExpr::Ident(s) => Some(s.clone()),
        JsExpr::Group(e) => literal_arg(e),
        _ => None,
    }
}

/// The `DomCall` term of a call: the callee path, the lowered arguments, then the literal kind of
/// each argument (one letter per argument, after [`ARG_KINDS_MARK`]).
fn dom_call_term(path: String, arguments: Vec<String>, args: &[JsExpr]) -> Term {
    let mut parts = vec![path];
    parts.extend(arguments);
    parts.push(format!(
        "{ARG_KINDS_MARK}{}",
        args.iter().map(literal_kind).collect::<String>()
    ));
    Term::App(
        Box::new(Term::Prim(PrimOp::DomCall)),
        Box::new(Term::Str(parts.join(DOM_SEP))),
    )
}

fn dom_arg_scoped(
    expr: &JsExpr,
    scope: &apeiron::map::hashtrinity::Table<String, usize>,
) -> Option<String> {
    match expr {
        JsExpr::Ident(s) if s == "undefined" && scope.get(s).is_none() => Some("null".to_string()),
        JsExpr::Ident(s) => scope
            .get(s)
            .map(|idx| format!("local:{idx}"))
            .or_else(|| Some(s.clone())),
        // A DOM setter needs its actual string value, while a callback is serialized by
        // `js_expr_source` below. Keep literal concatenation in the setter path so `innerHTML =
        // "..." + "..."` is one value, not source text treated as HTML.
        JsExpr::BinOp { op: BinOp::Add, .. } => literal_string_concat(expr),
        JsExpr::Function { params, body } => js_stmts_source(body).map(|b| with_params(params, b)),
        JsExpr::ArrowFunction { params, body } => {
            js_expr_source(body).map(|b| with_params(params, b))
        }
        // History/storage APIs accept object and array state arguments. Their
        // value is not inspected by the DOM dispatcher, but it must still be a
        // serializable argument so a call such as pushState({}, "", url)
        // reaches the engine instead of failing during lifting.
        JsExpr::Object(_) | JsExpr::Array(_) => js_expr_source(expr),
        // A negative literal keeps its sign in the text: `-0` is a value of its own, and
        // `-Infinity` is a name.
        JsExpr::Unary {
            op: UnaryOp::Neg,
            arg,
        } => match arg.as_ref() {
            JsExpr::Num(n) => Some(format!("-{n}")),
            JsExpr::Ident(s) if s == "Infinity" && scope.get(s).is_none() => {
                Some("-Infinity".to_string())
            }
            _ => None,
        },
        JsExpr::Group(e) => dom_arg_scoped(e, scope),
        // member/index access as a call arg (e.g. `info.parsed`) → its `local:`/dom path,
        // so the callee can resolve the bound record (not a debug string of the AST).
        JsExpr::Member { .. } => dom_path_scoped(expr, scope),
        _ => literal_arg(expr),
    }
}

/// Marker that prefixes a serialized callback whose function declares parameters:
/// `\u{2}p1,p2\u{2}<body>`. The page runtime binds the first parameter to the event object
/// when it runs an event listener, so `function (e) { … e.key … }` can read the event.
pub const CALLBACK_PARAMS_MARK: char = '\u{2}';

fn with_params(params: &[String], body: String) -> String {
    if params.is_empty() {
        body
    } else {
        format!(
            "{CALLBACK_PARAMS_MARK}{}{CALLBACK_PARAMS_MARK}{body}",
            params.join(",")
        )
    }
}

fn literal_string_concat(expr: &JsExpr) -> Option<String> {
    match expr {
        JsExpr::Str(value) => Some(value.clone()),
        JsExpr::Num(n) => Some(n.to_string()),
        JsExpr::Bool(b) => Some(b.to_string()),
        JsExpr::Null => Some("null".to_string()),
        JsExpr::Ident(s) => Some(s.clone()),
        JsExpr::Member { .. } => {
            let mut parts = Vec::new();
            let mut cur = expr;
            while let JsExpr::Member {
                object, property, ..
            } = cur
            {
                parts.push(property.clone());
                cur = object.as_ref();
            }
            if let JsExpr::Ident(root) = cur {
                parts.push(root.clone());
                parts.reverse();
                Some(parts.join("."))
            } else {
                None
            }
        }
        JsExpr::Group(value) => literal_string_concat(value),
        JsExpr::BinOp {
            op: BinOp::Add,
            left,
            right,
        } => Some(format!(
            "{}{}",
            literal_string_concat(left)?,
            literal_string_concat(right)?
        )),
        _ => None,
    }
}

fn js_stmts_source(stmts: &[JsStmt]) -> Option<String> {
    stmts
        .iter()
        .map(js_stmt_source)
        .collect::<Option<Vec<_>>>()
        .map(|parts| parts.join(";"))
}

fn js_stmt_source(stmt: &JsStmt) -> Option<String> {
    match stmt {
        JsStmt::Expr(e) => js_expr_source(e),
        JsStmt::Assign { target, value } => Some(format!(
            "{} = {}",
            js_expr_source(target)?,
            js_expr_source(value)?
        )),
        JsStmt::Return(Some(e)) => js_expr_source(e),
        JsStmt::Block(stmts) => js_stmts_source(stmts),
        _ => None,
    }
}

fn js_expr_source(expr: &JsExpr) -> Option<String> {
    match expr {
        JsExpr::Num(n) => Some(n.to_string()),
        JsExpr::Str(s) => Some(format!(
            "\"{}\"",
            s.replace('\\', "\\\\").replace('"', "\\\"")
        )),
        JsExpr::Bool(b) => Some(if *b { "true" } else { "false" }.to_string()),
        JsExpr::Null => Some("null".to_string()),
        JsExpr::Ident(s) => Some(s.clone()),
        JsExpr::This => Some("this".to_string()),
        JsExpr::Member {
            object, property, ..
        } => Some(format!("{}.{}", js_expr_source(object)?, property)),
        JsExpr::Index { object, index, .. } => Some(format!(
            "{}[{}]",
            js_expr_source(object)?,
            js_expr_source(index)?
        )),
        JsExpr::Call { callee, args, .. } => {
            let args = args
                .iter()
                .map(js_expr_source)
                .collect::<Option<Vec<_>>>()?
                .join(",");
            Some(format!("{}({args})", js_expr_source(callee)?))
        }
        JsExpr::BinOp { op, left, right } => Some(format!(
            "{} {} {}",
            js_expr_source(left)?,
            bin_op_source(*op),
            js_expr_source(right)?
        )),
        JsExpr::Assign { target, value } => Some(format!(
            "{} = {}",
            js_expr_source(target)?,
            js_expr_source(value)?
        )),
        JsExpr::Group(e) => js_expr_source(e),
        JsExpr::Ternary {
            test,
            consequent,
            alternate,
        } => Some(format!(
            "{} ? {} : {}",
            js_expr_source(test)?,
            js_expr_source(consequent)?,
            js_expr_source(alternate)?
        )),
        JsExpr::Optional { expr } => Some(format!("{}?()", js_expr_source(expr)?)),
        JsExpr::Object(fields) => Some(format!(
            "{{{}}}",
            fields
                .iter()
                .map(|(key, value)| Some(format!("{}:{}", key, js_expr_source(value)?)))
                .collect::<Option<Vec<_>>>()?
                .join(",")
        )),
        JsExpr::Array(items) => Some(format!(
            "[{}]",
            items
                .iter()
                .map(js_expr_source)
                .collect::<Option<Vec<_>>>()?
                .join(",")
        )),
        // Event/timer callbacks keep their body as source text so the engine's
        // event rotor can lift and execute it when the event fires.  Returning
        // the statement sequence here is intentional: the callback runner
        // expects the body, not another function wrapper.
        JsExpr::Block(stmts) => js_stmts_source(stmts),
        JsExpr::Unary {
            op: UnaryOp::TypeOf,
            arg,
        } => Some(format!("typeof {}", js_expr_source(arg)?)),
        // Arrow function in source position: render its body as source text. Used by stealth
        // injection like `Object.defineProperty(navigator,'webdriver',{get:()=>undefined})` where
        // the getter body is `undefined`. The body may itself be another JsExpr; recurse.
        JsExpr::ArrowFunction { body, .. } => js_expr_source(body),
        JsExpr::Function { body, .. } => js_stmts_source(body),
        _ => None,
    }
}

fn bin_op_source(op: BinOp) -> &'static str {
    match op {
        BinOp::Add => "+",
        BinOp::Sub => "-",
        BinOp::Mul => "*",
        BinOp::Div => "/",
        BinOp::Rem => "%",
        BinOp::Eq => "==",
        BinOp::EqStrict => "===",
        BinOp::Neq => "!=",
        BinOp::NeqStrict => "!==",
        BinOp::Lt => "<",
        BinOp::Gt => ">",
        BinOp::LtEq => "<=",
        BinOp::GtEq => ">=",
        BinOp::And => "&&",
        BinOp::Or => "||",
    }
}

fn dom_path_scoped(
    expr: &JsExpr,
    scope: &apeiron::map::hashtrinity::Table<String, usize>,
) -> Option<String> {
    match expr {
        JsExpr::Ident(name) => scope
            .get(name)
            .map(|idx| format!("local:{idx}"))
            .or_else(|| Some(name.clone())),
        JsExpr::This => Some("this".to_string()),
        JsExpr::Member {
            object, property, ..
        } => {
            let base = dom_path_scoped(object, scope)?;
            Some(format!("{base}.{property}"))
        }
        // `window.navigator[''].constructor.prototype.querySelector` and similar
        // indexed-member chains are common in stealth-injection scripts. Render the
        // index with the same `dom_arg_scoped` rule so a quoted string, an identifier,
        // or a member access all reduce to one segment.
        JsExpr::Index { object, index, .. } => {
            let base = dom_path_scoped(object, scope)?;
            let idx = dom_arg_scoped(index, scope)?;
            Some(format!("{base}[{idx}]"))
        }
        JsExpr::Call { callee, args, .. } => {
            let callee_path = dom_path_scoped(callee, scope)?;
            let args = args
                .iter()
                .map(|arg| dom_arg_scoped(arg, scope))
                .collect::<Option<Vec<_>>>()?
                .join(",");
            Some(format!("{callee_path}({args})"))
        }
        JsExpr::Group(e) => dom_path_scoped(e, scope),
        _ => None,
    }
}

fn is_dom_path(path: &str) -> bool {
    matches!(
        path.split(['.', '(', '[']).next().unwrap_or(""),
        "document"
            | "navigator"
            | "screen"
            | "location"
            | "window"
            | "globalThis"
            | "chrome"
            | "history"
            | "localStorage"
            | "sessionStorage"
            // Object.* static methods — stealth-injection calls `Object.defineProperty`
            // to redefine `navigator.webdriver` / `navigator.platform` etc.; without this
            // the call lifts as an apply-chain that the substrate can't execute.
            | "Object"
    ) || path.starts_with("local:")
        || path.starts_with("node:")
}

fn is_host_path(path: &str) -> bool {
    matches!(
        path,
        "setTimeout"
            | "clearTimeout"
            | "requestAnimationFrame"
            | "cancelAnimationFrame"
            | "window.setTimeout"
            | "window.clearTimeout"
            | "window.requestAnimationFrame"
            | "window.cancelAnimationFrame"
            | "alert"
            | "confirm"
            | "prompt"
    )
}

// §5. WASM BYTECODE → TERM (stub — full decoder follows the same universalLift)

/// Lift a WASM binary module into a Term combinator tree.
///
/// No decoder exists yet. [`crate::wasm`] interprets a module's own instruction set and returns
/// runtime values; it does not build `Term` combinators. This function used to answer
/// `Ok(Term::I)` for every input, so no caller could tell a lifted module from a no-op, and
/// [`detect_and_lift`] reported success for any bytes starting with the WASM magic. It refuses
/// instead, naming the missing decoder (RT-14).
pub fn lift_wasm(_wasm: &[u8]) -> Result<Term, String> {
    Err("wasm lifting is not implemented: no wasm-to-Term decoder exists".to_string())
}

/// Convenience function: detect if input is WASM binary or JS source.
pub fn detect_and_lift(input: &[u8]) -> Result<Term, String> {
    if input.starts_with(&[0x00, b'a', b's', b'm']) {
        // WASM binary — full header check
        lift_wasm(input)
    } else if let Ok(src) = std::str::from_utf8(input) {
        lift_js(src)
    } else {
        Err("cannot detect input format".into())
    }
}

/// Parse the supported JS fragment, rejecting malformed delimiters before evaluation.
pub fn parse_js(js: &str) -> Result<Vec<JsStmt>, String> {
    let mut parser = Parser::new(js);
    let stmts = parser.parse_program();
    if !matches!(parser.tok, Token::Eof) {
        parser
            .error
            .get_or_insert_with(|| "unexpected closing delimiter".to_string());
    }
    match parser.error {
        Some(error) => Err(error),
        None => Ok(stmts),
    }
}

/// Lift a single statement into a Term, using the given scope and index counter.
pub fn lift_statement(
    stmt: &JsStmt,
    scope: &mut apeiron::map::hashtrinity::Table<String, usize>,
    next: &mut usize,
) -> Result<Term, String> {
    lift_stmt(stmt, scope, next)
}

/// Lift a single expression into a Term, using the given scope and index counter.
pub fn lift_expression(
    expr: &JsExpr,
    scope: &mut apeiron::map::hashtrinity::Table<String, usize>,
    next: &mut usize,
) -> Result<Term, String> {
    lift_expr(expr, scope, next)
}

#[cfg(test)]
#[path = "lift/tests.rs"]
mod tests;
