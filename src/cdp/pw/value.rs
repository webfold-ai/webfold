//! Runtime values of the interpreted JavaScript subset.
//!
//! `ArrayBuffer`, typed arrays and `DataView` are `Kind::ArrayBuffer`, `Kind::Typed` and `Kind::DataView`; their bytes live
//! in `bytes.rs` (one store per buffer, shared by every view), and their methods in `typed_array.rs` and `array_buffer.rs`.

use super::bigint::BigInt;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone)]
pub(super) enum V {
    Undef,
    Null,
    Bool(bool),
    Num(f64),
    /// A `bigint` primitive.
    BigInt(Rc<BigInt>),
    Str(Rc<str>),
    Obj(Rc<Obj>),
}

pub(super) struct Obj {
    /// Own data or accessor properties defined without `configurable: true` (`Object.defineProperty`).
    pub nonconfig: RefCell<Vec<Rc<str>>>,
    /// Own data properties that are not writable (`Object.defineProperty` without `writable`, and the
    /// builtin prototypes' read-only members).
    pub readonly: RefCell<Vec<Rc<str>>>,
    pub kind: RefCell<Kind>,
    pub props: RefCell<Vec<(Rc<str>, V)>>,
    /// Index of `props` by name, for an object with many (see `hindex.rs`).
    pub pidx: super::hindex::PropSlot,
    /// Index of the entries of a Map or Set by key.
    pub kidx: super::hindex::KeySlot,
    /// `[[Prototype]]` when it is an object; `None` is `Object.prototype` (or `null` for `Object.create(null)`).
    pub proto: RefCell<Option<V>>,
    /// Properties defined with a getter and/or setter.
    pub accessors: RefCell<Vec<Accessor>>,
    /// Own data properties that are not enumerable (`Object.defineProperty`, class members).
    pub nonenum: RefCell<Vec<Rc<str>>>,
    /// `FROZEN`, `SEALED`, `NO_EXT`.
    pub flags: std::cell::Cell<u8>,
}

pub(super) struct Accessor {
    pub key: Rc<str>,
    pub get: Option<V>,
    pub set: Option<V>,
    pub enumerable: bool,
}

pub(super) const FROZEN: u8 = 1;
pub(super) const SEALED: u8 = 2;
pub(super) const NO_EXT: u8 = 4;
/// An array that is a DOM collection (`document.forms`, `form.elements`): it has `namedItem` and `item`, and its
/// elements are also named by their `id` and `name`.
pub(super) const COLLECTION: u8 = 8;

/// A host object: something backed by the page rather than by script.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Host {
    Document,
    Window,
    Element(usize),
    TextNode(usize),
    /// The stand-in for Playwright's `InjectedScript`.
    Injected,
    /// `injected.utils`.
    InjectedUtils,
    /// Puppeteer's injected utility object.
    PuppeteerUtil,
    Style(usize),
    ClassList(usize),
    Console,
    Location,
    /// `navigator`: its own properties are `modelContext`, the rest read through the window.
    Navigator,
    /// `navigator.modelContext`: the WebMCP imperative tool registry of the page.
    ModelContext,
    /// A global namespace or constructor (`Math`, `Object`, `Set`, ...).
    Global(&'static str),
    /// `setupHitTargetInterceptor` result: `stop()` reports the verdict.
    HitInterceptor,
    Selection,
    /// `X.prototype` of a built-in constructor: where its methods are found.
    Proto(&'static str),
    /// `localStorage` (true) or `sessionStorage` (false).
    Storage(bool),
    /// A window, document or element of another page (an `<iframe>`'s document, or the page that holds it).
    Remote(u64, Rc<Host>),
    /// `el.dataset`: live view of the element's `data-*` attributes.
    Dataset(usize),
    History,
    Performance,
}

pub(super) struct Closure {
    pub def: Rc<FuncDef>,
    pub scope: super::eval::ScopeRef,
    pub this: V,
    /// The object `super.x` looks in the prototype of (a class's prototype, or the class itself for statics).
    pub home: Option<V>,
    /// Set on a class's constructor.
    pub class: Option<Rc<ClassInfo>>,
}

pub(super) struct ClassInfo {
    pub parent: Option<V>,
    pub fields: RefCell<Vec<FieldDef>>,
    pub scope: super::eval::ScopeRef,
}

pub(super) struct FieldDef {
    pub key: Rc<str>,
    pub init: Option<Expr>,
}

pub(super) enum Kind {
    Plain,
    Array(Vec<V>),
    Func(Closure),
    /// A builtin method taken as a value: `this.name(...)`.
    Bound(V, Rc<str>),
    Set(Vec<V>),
    Map(Vec<(V, V)>),
    Error,
    Regex(Rc<super::jsre::JsRegex>, Rc<str>),
    Promise(V),
    Host(Host),
    /// A symbol: its id and description. Used as a property key it becomes the string `@@<id>`.
    Symbol(u64, Rc<str>),
    /// `fn.bind(this, ...args)`.
    BoundFn(V, V, Vec<V>),
    /// `new Proxy(target, handler)`.
    Proxy(V, V),
    /// An `ArrayBuffer`: the bytes every view over it shares (see `bytes.rs`).
    ArrayBuffer(super::bytes::ByteStore),
    /// A typed array (`Uint8Array` and the rest): an element-typed view over an `ArrayBuffer`.
    Typed(super::bytes::View),
    /// A `DataView`: a byte-typed window over an `ArrayBuffer` (its `elem` is `U8`, `len` counts bytes).
    DataView(super::bytes::View),
    /// A suspended generator body or async function: the coroutine its frames live on (see `coro.rs`).
    Coro(Rc<super::coro::CoCell>),
}

// ───────────────────────── freeing deep structures ─────────────────────────
//
// A page can build a structure a million levels deep (`for (...) a = [a]`). Freeing it the ordinary way recurses once per
// level on the native stack of whatever thread drops it, and a server thread has 2 MiB. So `Obj` and `Scope` free their
// fields themselves, counting the levels of drop in progress: up to `DROP_LEVELS` the fields are dropped right here
// (the common case: one thread-local read and write), past it the objects and scopes they hold go on a per-thread list
// that the outermost drop empties in a loop, so the native recursion is `DROP_LEVELS` deep however deep the structure.

/// Levels of `Drop` that recurse natively before the rest is deferred.
const DROP_LEVELS: u32 = 64;

pub(super) enum Doomed {
    V(V),
    Scope(super::eval::ScopeRef),
}

thread_local! {
    /// Levels of `Obj`/`Scope` drop in progress on this thread (1 while the list is being emptied).
    static DROP_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static DOOMED: RefCell<Vec<Doomed>> = const { RefCell::new(Vec::new()) };
}

/// Enter a drop: `Some(depth)` to drop the fields here, `None` when too deep (the caller defers them instead).
#[inline]
pub(super) fn drop_enter() -> Option<u32> {
    DROP_DEPTH
        .try_with(|d| {
            let n = d.get();
            (n < DROP_LEVELS).then(|| {
                d.set(n + 1);
                n
            })
        })
        .ok()
        .flatten()
}

/// Leave a drop entered at depth `n`; the outermost one empties the list.
#[inline]
pub(super) fn drop_leave(n: u32) {
    let _ = DROP_DEPTH.try_with(|d| d.set(n));
    if n == 0 {
        drain_doomed();
    }
}

/// Put what a too-deep drop holds on the list.
pub(super) fn defer_values(items: impl IntoIterator<Item = Doomed>) {
    let _ = DOOMED.try_with(|q| q.borrow_mut().extend(items));
}

fn drain_doomed() {
    // quick exit: nothing was deferred
    if DOOMED.try_with(|q| q.borrow().is_empty()).unwrap_or(true) {
        return;
    }
    let _ = DROP_DEPTH.try_with(|d| d.set(1));
    while let Ok(Some(next)) = DOOMED.try_with(|q| q.borrow_mut().pop()) {
        drop(next);
    }
    let _ = DROP_DEPTH.try_with(|d| d.set(0));
}

impl Drop for Obj {
    fn drop(&mut self) {
        let Some(level) = drop_enter() else {
            // too deep to recurse: everything this object holds goes on the list
            let mut held = Vec::new();
            for (_, v) in std::mem::take(self.props.get_mut()) {
                held.push(Doomed::V(v));
            }
            for a in std::mem::take(self.accessors.get_mut()) {
                held.extend([a.get, a.set].into_iter().flatten().map(Doomed::V));
            }
            held.extend(self.proto.get_mut().take().map(Doomed::V));
            match std::mem::replace(self.kind.get_mut(), Kind::Plain) {
                Kind::Array(items) | Kind::Set(items) => held.extend(items.into_iter().map(Doomed::V)),
                Kind::Map(pairs) => held.extend(pairs.into_iter().flat_map(|(k, v)| [Doomed::V(k), Doomed::V(v)])),
                Kind::Func(c) => {
                    held.push(Doomed::V(c.this));
                    held.extend(c.home.map(Doomed::V));
                    held.push(Doomed::Scope(c.scope));
                }
                Kind::Bound(v, _) | Kind::Promise(v) => held.push(Doomed::V(v)),
                Kind::BoundFn(f, t, args) => {
                    held.push(Doomed::V(f));
                    held.push(Doomed::V(t));
                    held.extend(args.into_iter().map(Doomed::V));
                }
                Kind::Proxy(t, h) => {
                    held.push(Doomed::V(t));
                    held.push(Doomed::V(h));
                }
                _ => {}
            }
            defer_values(held);
            return;
        };
        drop(std::mem::take(self.props.get_mut()));
        drop(std::mem::take(self.accessors.get_mut()));
        drop(self.proto.get_mut().take());
        drop(std::mem::replace(self.kind.get_mut(), Kind::Plain));
        drop_leave(level);
    }
}

impl Obj {
    /// Replace the value of an own, writable data property of a plain object where it is; the value comes back when the
    /// write is anything else (a missing key, a frozen or sealed object, a read-only property, `__proto__`).
    pub(super) fn replace_plain_own(&self, key: &str, v: V) -> Result<(), V> {
        if self.flags.get() & (FROZEN | SEALED | NO_EXT) != 0 || key == "__proto__" || !matches!(&*self.kind.borrow(), Kind::Plain) || !self.readonly.borrow().is_empty() {
            return Err(v);
        }
        let mut props = self.props.borrow_mut();
        match super::hindex::find_prop_pos(&self.pidx, &props, key) {
            Some(i) => {
                props[i].1 = v;
                Ok(())
            }
            None => Err(v),
        }
    }

    pub(super) fn new(kind: Kind) -> Rc<Obj> {
        Rc::new(Obj {
            nonconfig: RefCell::new(Vec::new()),
            readonly: RefCell::new(Vec::new()),
            kind: RefCell::new(kind),
            props: RefCell::new(Vec::new()),
            pidx: RefCell::new(None),
            kidx: RefCell::new(None),
            proto: RefCell::new(None),
            accessors: RefCell::new(Vec::new()),
            nonenum: RefCell::new(Vec::new()),
            flags: std::cell::Cell::new(0),
        })
    }
}

impl V {
    pub(super) fn str(s: &str) -> V {
        V::Str(Rc::from(s))
    }

    pub(super) fn object(props: Vec<(&str, V)>) -> V {
        let o = Obj::new(Kind::Plain);
        *o.props.borrow_mut() = props.into_iter().map(|(k, v)| (Rc::from(k), v)).collect();
        V::Obj(o)
    }

    pub(super) fn array(items: Vec<V>) -> V {
        V::Obj(Obj::new(Kind::Array(items)))
    }

    pub(super) fn host(h: Host) -> V {
        V::Obj(Obj::new(Kind::Host(h)))
    }

    pub(super) fn is_nullish(&self) -> bool {
        matches!(self, V::Undef | V::Null)
    }

    pub(super) fn truthy(&self) -> bool {
        match self {
            V::Undef | V::Null => false,
            V::Bool(b) => *b,
            V::Num(n) => *n != 0.0 && !n.is_nan(),
            V::BigInt(b) => !b.is_zero(),
            V::Str(s) => !s.is_empty(),
            V::Obj(_) => true,
        }
    }

    pub(super) fn host_kind(&self) -> Option<Host> {
        match self {
            V::Obj(o) => match &*o.kind.borrow() {
                Kind::Host(h) => Some(h.clone()),
                _ => None,
            },
            _ => None,
        }
    }

    pub(super) fn element(&self) -> Option<usize> {
        match self.host_kind() {
            Some(Host::Element(i)) => Some(i),
            _ => None,
        }
    }

    pub(super) fn is_function(&self) -> bool {
        match self {
            V::Obj(o) => matches!(
                &*o.kind.borrow(),
                Kind::Func(_) | Kind::Bound(..) | Kind::BoundFn(..)
            ) || matches!(&*o.kind.borrow(), Kind::Host(Host::Proto("Function")))
                || matches!(&*o.kind.borrow(), Kind::Host(Host::Global(g)) if !matches!(*g, "Math" | "JSON" | "Reflect" | "Intl" | "crypto" | "CSS" | "customElements" | "NodeFilter" | "indexedDB")) || matches!(&*o.kind.borrow(), Kind::Proxy(t, _) if t.is_function()),
            _ => false,
        }
    }

    pub(super) fn same_obj(&self, other: &V) -> bool {
        matches!((self, other), (V::Obj(a), V::Obj(b)) if Rc::ptr_eq(a, b))
    }

    pub(super) fn is_array(&self) -> bool {
        match self {
            V::Obj(o) => match &*o.kind.borrow() {
                Kind::Array(_) | Kind::Host(Host::Proto("Array")) => true,
                Kind::Proxy(t, _) => t.is_array(),
                _ => false,
            },
            _ => false,
        }
    }

    /// Whether this is a DOM collection (see `COLLECTION`).
    pub(super) fn is_collection(&self) -> bool {
        matches!(self, V::Obj(o) if o.flags.get() & COLLECTION != 0)
    }

    pub(super) fn array_items(&self) -> Option<Vec<V>> {
        match self {
            V::Obj(o) => match &*o.kind.borrow() {
                Kind::Array(a) => Some(a.clone()),
                // a typed array's elements, read from its buffer (a copy; writes go through `typed_array.rs`)
                Kind::Typed(view) => Some(view.items()),
                Kind::Proxy(t, _) => t.array_items(),
                _ => None,
            },
            _ => None,
        }
    }

    pub(super) fn remove_own(&self, name: &str) {
        if let V::Obj(o) = self {
            o.remove_prop(name);
        }
    }

    /// An own data property of a plain object (no inherited or host properties).
    pub(super) fn own(&self, name: &str) -> Option<V> {
        match self {
            V::Obj(o) => o.get_own(name),
            _ => None,
        }
    }

    pub(super) fn set_own(&self, name: &str, v: V) {
        if let V::Obj(o) = self {
            o.put_own(name, v);
        }
    }

    pub(super) fn type_of(&self) -> &'static str {
        match self {
            V::Undef => "undefined",
            V::Null => "object",
            V::Bool(_) => "boolean",
            V::Num(_) => "number",
            V::BigInt(_) => "bigint",
            V::Str(_) => "string",
            V::Obj(_) if self.is_function() => "function",
            V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Symbol(..)) => "symbol",
            V::Obj(_) => "object",
        }
    }
}

pub(super) fn num_to_string(n: f64) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if n == 0.0 {
        return "0".into();
    }
    // ECMAScript switches to exponent form at 1e21 and below 1e-6; inside that range Rust's Display gives the
    // shortest round-trip digits (2^64 is "18446744073709552000", not the exact integer)
    let abs = n.abs();
    if abs >= 1e21 || abs < 1e-6 {
        let s = format!("{n:e}");
        let (mantissa, exp) = s.split_once('e').unwrap_or((&s, "0"));
        let sign = if exp.starts_with('-') { "-" } else { "+" };
        return format!("{mantissa}e{sign}{}", exp.trim_start_matches('-'));
    }
    format!("{n}")
}

pub(super) fn strict_eq(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::Undef, V::Undef) | (V::Null, V::Null) => true,
        (V::Bool(x), V::Bool(y)) => x == y,
        (V::Num(x), V::Num(y)) => x == y,
        (V::BigInt(x), V::BigInt(y)) => x == y,
        (V::Str(x), V::Str(y)) => x == y,
        (V::Obj(x), V::Obj(y)) => {
            if Rc::ptr_eq(x, y) {
                return true;
            }
            match (&*x.kind.borrow(), &*y.kind.borrow()) {
                (Kind::Host(h1), Kind::Host(h2)) => h1 == h2,
                // a native taken from the same holder under the same name is one function (`Array.from === Array.from`)
                (Kind::Bound(h1, n1), Kind::Bound(h2, n2)) => n1 == n2 && strict_eq(h1, h2),
                _ => false,
            }
        }
        _ => false,
    }
}

/// SameValueZero, used by `includes`, `Set` and `Map`.
pub(super) fn same_value_zero(a: &V, b: &V) -> bool {
    match (a, b) {
        (V::Num(x), V::Num(y)) if x.is_nan() && y.is_nan() => true,
        _ => strict_eq(a, b),
    }
}

pub(super) fn to_number_str(s: &str) -> f64 {
    let t = s.trim();
    if t.is_empty() {
        return 0.0;
    }
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return u64::from_str_radix(h, 16).map_or(f64::NAN, |n| n as f64);
    }
    match t {
        "Infinity" | "+Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        _ => {
            if t.chars().any(|c| c.is_alphabetic() && c != 'e' && c != 'E') {
                f64::NAN
            } else {
                t.parse::<f64>().unwrap_or(f64::NAN)
            }
        }
    }
}

// ───────────────────────── syntax tree of the interpreted subset ─────────────────────────

/// An identifier in the source, with the place its binding was found last time (see `Scope::lookup_id`).
#[derive(Debug, Clone)]
pub(super) struct Ident {
    pub name: Rc<str>,
    /// `hops << 16 | index` of the binding found by the last lookup (`u32::MAX`: none yet): how many scopes up, and
    /// which slot of that scope's frame. Only a hint: it is checked against the name before it is used.
    pub slot: std::cell::Cell<u32>,
}

impl Ident {
    pub(super) const UNRESOLVED: u32 = u32::MAX;

    pub(super) fn new(name: Rc<str>) -> Ident {
        Ident { name, slot: std::cell::Cell::new(Self::UNRESOLVED) }
    }
}

impl std::fmt::Display for Ident {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.name)
    }
}

impl std::ops::Deref for Ident {
    type Target = str;
    fn deref(&self) -> &str {
        &self.name
    }
}

#[derive(Debug, Clone)]
pub(super) enum Expr {
    Num(f64),
    /// A BigInt literal.
    BigInt(Rc<BigInt>),
    Str(Rc<str>),
    Bool(bool),
    Null,
    Undefined,
    This,
    Ident(Ident),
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
    Class(Rc<ClassDef>),
    /// `super(...)` in a derived constructor.
    SuperCall(Vec<ArrayItem>),
    /// `super.x` / `super[x]`.
    SuperMember { prop: Box<Expr>, computed: bool },
    NewTarget,
    /// ``tag`a${b}c` ``: the tag is called with the cooked strings (and their `raw`) and the values.
    TaggedTemplate { tag: Box<Expr>, cooked: Vec<Rc<str>>, raw: Vec<Rc<str>>, exprs: Vec<Expr> },
}

#[derive(Debug)]
pub(super) struct ClassDef {
    /// The class's source text, `class … { … }`.
    pub source: Rc<str>,
    pub name: Option<Rc<str>>,
    pub parent: Option<Expr>,
    pub ctor: Option<Rc<FuncDef>>,
    pub members: Vec<ClassMember>,
}

#[derive(Debug)]
pub(super) struct ClassMember {
    pub key: PropKey,
    pub is_static: bool,
    pub kind: MemberKind,
}

#[derive(Debug)]
pub(super) enum MemberKind {
    Method(Rc<FuncDef>),
    Getter(Rc<FuncDef>),
    Setter(Rc<FuncDef>),
    Field(Option<Expr>),
    StaticBlock(Vec<Stmt>),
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
    Accessor { key: PropKey, get: Option<Rc<FuncDef>>, set: Option<Rc<FuncDef>> },
}

#[derive(Debug)]
pub(super) struct FuncDef {
    pub name: Option<Rc<str>>,
    pub params: Vec<(Pat, Option<Expr>)>,
    pub rest: Option<Pat>,
    pub body: Body,
    pub arrow: bool,
    pub generator: bool,
    pub is_async: bool,
    /// A method, getter or arrow: not a constructor, and it has no `prototype`.
    pub no_ctor: bool,
    /// The function's source text as a standalone expression (`function (…) {…}` or an arrow),
    /// so it can be parsed and called again after the call that created it has ended.
    pub source: Rc<str>,
    /// The body mentions `arguments`: only then does a call build the `arguments` object.
    pub uses_arguments: bool,
    /// The names `var` declares in the body, collected on the first call (every call used to walk the whole body).
    pub hoisted: std::cell::OnceCell<Vec<Rc<str>>>,
    /// Strict-mode code (`'use strict'`, a class body, or nested in either).
    pub strict: bool,
}

#[derive(Debug)]
pub(super) enum Body {
    Expr(Expr),
    Block(Vec<Stmt>),
}

#[derive(Debug, Clone)]
pub(super) enum Pat {
    Ident(Ident),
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
    /// `var` (true) is function-scoped; `let`/`const` (false) are block-scoped.
    Var(Vec<(Pat, Option<Expr>)>, bool),
    Expr(Expr),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    For {
        init: Option<Box<Stmt>>,
        test: Option<Expr>,
        update: Option<Expr>,
        body: Box<Stmt>,
    },
    ForOf {
        is_await: bool,
        pat: Pat,
        iter: Expr,
        body: Box<Stmt>,
        is_in: bool,
    },
    While(Expr, Box<Stmt>),
    DoWhile(Box<Stmt>, Expr),
    Return(Option<Expr>),
    Break(Option<Rc<str>>),
    Continue(Option<Rc<str>>),
    Labeled(Rc<str>, Box<Stmt>),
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
    ClassDecl(Rc<str>, Rc<ClassDef>),
    Empty,
    /// `debugger;`: a pause for an attached debugger, otherwise nothing.
    Debugger,
    /// A statement and where it is: `(script tag, 0-based line)`, only in scripts parsed for a debugger.
    At(u32, u32, Box<Stmt>),
}
