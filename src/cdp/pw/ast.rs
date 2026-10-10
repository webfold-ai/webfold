//! Syntax tree of the interpreted JavaScript subset.

use std::rc::Rc;

#[derive(Debug, Clone)]
pub(super) enum Expr {
    Num(f64),
    Str(Rc<str>),
    Bool(bool),
    Null,
    Undefined,
    This,
    Ident(Rc<str>),
    Template(Vec<Rc<str>>, Vec<Expr>),
    Regex(Rc<str>, Rc<str>),
    Array(Vec<ArrayItem>),
    Object(Vec<PropDef>),
    Func(Rc<FuncDef>),
    Unary(&'static str, Box<Expr>),
    Update {
        inc: bool,
        prefix: bool,
        target: Box<Expr>,
    },
    Binary(&'static str, Box<Expr>, Box<Expr>),
    Logical(&'static str, Box<Expr>, Box<Expr>),
    Assign {
        op: &'static str,
        target: Box<Pat>,
        value: Box<Expr>,
    },
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
    Call {
        callee: Box<Expr>,
        args: Vec<ArrayItem>,
        optional: bool,
    },
    New(Box<Expr>, Vec<ArrayItem>),
    Member {
        obj: Box<Expr>,
        prop: Box<Expr>,
        /// `a.b` (the property is a literal name) versus `a[b]`.
        computed: bool,
        optional: bool,
    },
    Seq(Vec<Expr>),
    Await(Box<Expr>),
    /// `yield expr` / `yield* expr` (generators run eagerly).
    Yield(Option<Box<Expr>>, bool),
}

#[derive(Debug, Clone)]
pub(super) enum ArrayItem {
    Item(Expr),
    Spread(Expr),
    Hole,
}

#[derive(Debug, Clone)]
pub(super) enum PropKey {
    Name(Rc<str>),
    Computed(Expr),
}

#[derive(Debug, Clone)]
pub(super) enum PropDef {
    KeyValue(PropKey, Expr),
    Spread(Expr),
}

#[derive(Debug)]
pub(super) struct FuncDef {
    pub name: Option<Rc<str>>,
    pub params: Vec<(Pat, Option<Expr>)>,
    pub rest: Option<Pat>,
    pub body: Body,
    pub arrow: bool,
    pub generator: bool,
}

#[derive(Debug)]
pub(super) enum Body {
    Expr(Expr),
    Block(Vec<Stmt>),
}

#[derive(Debug, Clone)]
pub(super) enum Pat {
    Ident(Rc<str>),
    Object(Vec<ObjPatProp>, Option<Rc<str>>),
    Array(Vec<Option<(Pat, Option<Expr>)>>, Option<Box<Pat>>),
    /// An assignment target that is not a binding (`a.b`, `a[b]`).
    Target(Expr),
}

#[derive(Debug, Clone)]
pub(super) struct ObjPatProp {
    pub key: PropKey,
    pub pat: Pat,
    pub default: Option<Expr>,
}

#[derive(Debug, Clone)]
pub(super) enum Stmt {
    Var(Vec<(Pat, Option<Expr>)>),
    Expr(Expr),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    For {
        init: Option<Box<Stmt>>,
        test: Option<Expr>,
        update: Option<Expr>,
        body: Box<Stmt>,
    },
    ForOf {
        pat: Pat,
        iter: Expr,
        body: Box<Stmt>,
        is_in: bool,
    },
    While(Expr, Box<Stmt>),
    DoWhile(Box<Stmt>, Expr),
    Return(Option<Expr>),
    Break,
    Continue,
    Throw(Expr),
    Try {
        block: Vec<Stmt>,
        param: Option<Pat>,
        handler: Option<Vec<Stmt>>,
        finalizer: Option<Vec<Stmt>>,
    },
    Switch(Expr, Vec<(Option<Expr>, Vec<Stmt>)>),
    Block(Vec<Stmt>),
    FuncDecl(Rc<str>, Rc<FuncDef>),
    Empty,
}
