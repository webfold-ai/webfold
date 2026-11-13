//! webfold lift — JS/WASM → Term universalLift decoder.
//!
//! UniversalEncoding.lean: every surface (JS source, WASM bytecode) is `List α →
//! universalLift → Term → fromTerm(substrate)`. There is one ingestion, no per-format
//! parser — the opcodes ARE the alphabet α, mapped to the Term algebra.
//!
//! HashTrinity faces:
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

// §1. JS LEXER — zero-dependency tokenizer (same style as lib.rs HTML parser)

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    // Literals
    Number(i64),
    String(String),
    Template(String), // template literal parts
    Ident(String),
    Keyword(String), // let, const, var, function, return, if, else, for, while, typeof
    // Punctuation
    OpenParen,
    CloseParen,
    OpenBrace,
    CloseBrace,
    OpenBracket,
    CloseBracket,
    Semi,
    Comma,
    Dot,
    QuestionDot, // ?.
    Colon,
    Question, // ?
    Arrow,
    // Operators
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Eq,
    EqEq,
    EqEqEq,
    NotEq,
    NotEqEq,
    Lt,
    Gt,
    LtEq,
    GtEq,
    AndAnd,
    OrOr,
    Not,
    Assign, // =
    // Special
    FatArrow, // =>
    // End of input
    Eof,
}

fn is_js_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_' || c == b'$'
}

fn is_js_ident_continue(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'$'
}

/// Single-byte punctuation/operators with no lookahead.
fn single_byte_token(c: u8) -> Option<Token> {
    Some(match c {
        b'(' => Token::OpenParen,
        b')' => Token::CloseParen,
        b'{' => Token::OpenBrace,
        b'}' => Token::CloseBrace,
        b'[' => Token::OpenBracket,
        b']' => Token::CloseBracket,
        b';' => Token::Semi,
        b',' => Token::Comma,
        b'.' => Token::Dot,
        b':' => Token::Colon,
        b'+' => Token::Plus,
        b'*' => Token::Star,
        b'/' => Token::Slash,
        b'%' => Token::Percent,
        _ => return None,
    })
}

/// Append one Unicode scalar as UTF-8; a value with no `char` (an unpaired surrogate, or a
/// code point escape outside the Unicode range) becomes U+FFFD.
fn push_scalar(out: &mut Vec<u8>, value: u32) {
    match char::from_u32(value) {
        Some(c) => {
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        }
        None => push_replacement(out),
    }
}

/// Append U+FFFD, the replacement character for input that decodes to no scalar.
fn push_replacement(out: &mut Vec<u8>) {
    out.extend_from_slice("\u{fffd}".as_bytes());
}

struct Lexer<'a> {
    src: &'a [u8],
    pos: usize,
}

impl<'a> Lexer<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src: src.as_bytes(),
            pos: 0,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    fn bump(&mut self) {
        if self.pos < self.src.len() {
            self.pos += 1;
        }
    }

    fn skip_whitespace(&mut self) {
        while let Some(c) = self.peek() {
            if c == b'/' && self.src.get(self.pos + 1) == Some(&b'/') {
                // Line comment
                while let Some(c) = self.peek() {
                    if c == b'\n' {
                        break;
                    }
                    self.bump();
                }
            } else if c == b'/' && self.src.get(self.pos + 1) == Some(&b'*') {
                // Block comment
                self.bump();
                self.bump();
                while let Some(c) = self.peek() {
                    if c == b'*' && self.src.get(self.pos + 1) == Some(&b'/') {
                        self.bump();
                        self.bump();
                        break;
                    }
                    self.bump();
                }
            } else if c.is_ascii_whitespace() {
                self.bump();
            } else {
                break;
            }
        }
    }

    fn scan_number(&mut self, first: u8) -> i64 {
        let mut n = (first - b'0') as i64;
        self.bump(); // consume the first digit
        while let Some(c) = self.peek() {
            if c.is_ascii_digit() {
                n = n * 10 + (c - b'0') as i64;
                self.bump();
            } else {
                break;
            }
        }
        n
    }

    /// Scan a quoted string literal into the character sequence JS would produce. Escape
    /// sequences are decoded, and unescaped source bytes are carried through untouched, so a
    /// multi-byte character survives as itself; taking one `char` per source byte instead turned
    /// "café" into "cafÃ©" and dropped a four-hex-digit escape entirely (RT-13).
    fn scan_string(&mut self, q: u8) -> String {
        self.bump(); // skip opening quote
        let mut out: Vec<u8> = Vec::new();
        loop {
            match self.peek() {
                None | Some(b'\n') => break,
                Some(c) if c == q => {
                    self.bump();
                    break;
                }
                Some(b'\\') => {
                    self.bump();
                    if !self.scan_escape(&mut out) {
                        break;
                    }
                }
                Some(c) => {
                    out.push(c);
                    self.bump();
                }
            }
        }
        // Unescaped runs are original source bytes and every decoded escape is a valid scalar,
        // so this is UTF-8 already; the lossy conversion is where an unpaired surrogate escape
        // lands as U+FFFD instead of failing the whole token.
        String::from_utf8_lossy(&out).into_owned()
    }

    /// Consume one escape sequence, the backslash already consumed, appending the character it
    /// denotes. Returns false at end of input.
    fn scan_escape(&mut self, out: &mut Vec<u8>) -> bool {
        let Some(c) = self.peek() else {
            return false;
        };
        self.bump();
        match c {
            b'n' => out.push(b'\n'),
            b't' => out.push(b'\t'),
            b'r' => out.push(b'\r'),
            b'b' => out.push(0x08),
            b'f' => out.push(0x0c),
            b'v' => out.push(0x0b),
            b'0' => out.push(0x00),
            b'x' => match self.hex(2) {
                Some(byte) => out.push(byte),
                None => push_replacement(out),
            },
            b'u' => self.scan_unicode_escape(out),
            // A line continuation denotes no character; every other escaped character, including
            // the quote, the backslash and the solidus, denotes itself.
            b'\n' => {}
            other => out.push(other),
        }
        true
    }

    /// Read `n` hex digits at the cursor as one byte, or `None` if a digit is missing. Digits
    /// read before the failure are consumed.
    fn hex(&mut self, n: usize) -> Option<u8> {
        let mut v: u32 = 0;
        for _ in 0..n {
            let d = self.peek().and_then(|c| (c as char).to_digit(16))?;
            v = v * 16 + d;
            self.bump();
        }
        Some(v as u8)
    }

    /// Consume a four-hex-digit escape, a brace-delimited code point escape, or the surrogate
    /// pair form (two such escapes). An unpaired surrogate has no `char`, so it is appended as
    /// U+FFFD.
    fn scan_unicode_escape(&mut self, out: &mut Vec<u8>) {
        if self.peek() == Some(b'{') {
            self.bump();
            let mut v: u32 = 0;
            let mut digits = 0usize;
            while let Some(d) = self.peek().and_then(|c| (c as char).to_digit(16)) {
                v = v.saturating_mul(16).saturating_add(d);
                digits += 1;
                self.bump();
            }
            if self.peek() == Some(b'}') {
                self.bump();
            }
            if digits == 0 {
                push_replacement(out);
            } else {
                push_scalar(out, v);
            }
            return;
        }
        let Some(hi) = self.hex4() else {
            push_replacement(out);
            return;
        };
        if (0xd800..0xdc00).contains(&hi) {
            // A high surrogate denotes one scalar only when a low half follows as a second
            // escape; the cursor is restored otherwise, so the trailing escapes are scanned on
            // their own rather than swallowed by the failed pair.
            let saved = self.pos;
            if self.peek() == Some(b'\\') {
                self.bump();
                if self.peek() == Some(b'u') {
                    self.bump();
                    if let Some(lo) = self.hex4() {
                        if (0xdc00..0xe000).contains(&lo) {
                            let cp = 0x1_0000 + ((hi - 0xd800) << 10) + (lo - 0xdc00);
                            push_scalar(out, cp);
                            return;
                        }
                    }
                }
            }
            self.pos = saved;
        }
        push_scalar(out, hi);
    }

    /// Read exactly four hex digits as one scalar value, or `None` if a digit is missing.
    fn hex4(&mut self) -> Option<u32> {
        let mut v: u32 = 0;
        for _ in 0..4 {
            let d = self.peek().and_then(|c| (c as char).to_digit(16))?;
            v = v * 16 + d;
            self.bump();
        }
        Some(v)
    }

    fn scan_ident(&mut self) -> String {
        let start = self.pos;
        while let Some(c) = self.peek() {
            if is_js_ident_continue(c) {
                self.bump();
            } else {
                break;
            }
        }
        std::str::from_utf8(&self.src[start..self.pos])
            .unwrap()
            .to_string()
    }

    fn next_token(&mut self) -> Token {
        self.skip_whitespace();
        let c = match self.peek() {
            None => return Token::Eof,
            Some(c) => c,
        };
        if let Some(tok) = single_byte_token(c) {
            self.bump();
            return tok;
        }
        match c {
            b'0'..=b'9' => {
                let n = self.scan_number(c);
                Token::Number(n)
            }
            b'"' | b'\'' => {
                let s = self.scan_string(c);
                Token::String(s)
            }
            b'-' => {
                self.bump();
                if self.peek() == Some(b'>') {
                    self.bump();
                    Token::FatArrow
                } else {
                    Token::Minus
                }
            }
            b'*' => {
                self.bump();
                Token::Star
            }
            b'/' => {
                self.bump();
                Token::Slash
            }
            b'%' => {
                self.bump();
                Token::Percent
            }
            b'!' => {
                self.bump();
                if self.peek() == Some(b'=') {
                    self.bump();
                    if self.peek() == Some(b'=') {
                        self.bump();
                        Token::NotEqEq
                    } else {
                        Token::NotEq
                    }
                } else {
                    Token::Not
                }
            }
            b'=' => {
                self.bump();
                if self.peek() == Some(b'=') {
                    self.bump();
                    if self.peek() == Some(b'=') {
                        self.bump();
                        Token::EqEqEq
                    } else {
                        Token::EqEq
                    }
                } else if self.peek() == Some(b'>') {
                    self.bump();
                    Token::FatArrow
                } else {
                    Token::Assign
                }
            }
            b'<' => {
                self.bump();
                if self.peek() == Some(b'=') {
                    self.bump();
                    Token::LtEq
                } else {
                    Token::Lt
                }
            }
            b'>' => {
                self.bump();
                if self.peek() == Some(b'=') {
                    self.bump();
                    Token::GtEq
                } else {
                    Token::Gt
                }
            }
            b'&' => {
                self.bump();
                if self.peek() == Some(b'&') {
                    self.bump();
                    Token::AndAnd
                } else {
                    Token::Eof
                } // bitwise not used
            }
            b'|' => {
                self.bump();
                if self.peek() == Some(b'|') {
                    self.bump();
                    Token::OrOr
                } else {
                    Token::Eof
                }
            }
            b'`' => {
                self.bump();
                let mut s = String::new();
                while let Some(c) = self.peek() {
                    if c == b'`' {
                        self.bump();
                        break;
                    }
                    s.push(c as char);
                    self.bump();
                }
                Token::Template(s)
            }
            b'?' => {
                self.bump();
                if self.peek() == Some(b'.') {
                    self.bump();
                    Token::QuestionDot
                } else if self.peek() == Some(b'?') {
                    self.bump();
                    // nullish coalescing — treat as question for now
                    Token::Question
                } else {
                    Token::Question
                }
            }
            _ if is_js_ident_start(c) => {
                let ident = self.scan_ident();
                match ident.as_str() {
                    "let" | "const" | "var" | "function" | "return" | "if" | "else" | "for"
                    | "while" | "new" | "this" | "true" | "false" | "null" | "undefined"
                    | "typeof" => Token::Keyword(ident),
                    _ => Token::Ident(ident),
                }
            }
            _ => {
                self.bump();
                Token::Eof
            }
        }
    }
}

// §2. JS AST — minimal node types for the JS subset we lift

#[derive(Debug, Clone)]
pub enum JsExpr {
    Num(i64),
    Str(String),
    Bool(bool),
    Null,
    Ident(String),
    This,
    // a.b
    Member {
        object: Box<JsExpr>,
        property: String,
        optional: bool, // true if via ?.
    },
    // a[b]
    Index {
        object: Box<JsExpr>,
        index: Box<JsExpr>,
        optional: bool,
    },
    // a?.b or a?.(b) — optional chain
    Optional {
        expr: Box<JsExpr>,
    },
    // f(a, b, c)
    Call {
        callee: Box<JsExpr>,
        args: Vec<JsExpr>,
        optional: bool, // true if via ?.()
    },
    // a + b, etc.
    BinOp {
        op: BinOp,
        left: Box<JsExpr>,
        right: Box<JsExpr>,
    },
    // !a, -a, typeof a
    Unary {
        op: UnaryOp,
        arg: Box<JsExpr>,
    },
    // a ? b : c
    Ternary {
        test: Box<JsExpr>,
        consequent: Box<JsExpr>,
        alternate: Box<JsExpr>,
    },
    // a = b
    Assign {
        target: Box<JsExpr>,
        value: Box<JsExpr>,
    },
    // { k: v, ... }
    Object(Vec<(String, JsExpr)>),
    // [a, b, c]
    Array(Vec<JsExpr>),
    // function(x, y) { body }
    Function {
        params: Vec<String>,
        body: Vec<JsStmt>,
    },
    // (params) => expr
    ArrowFunction {
        params: Vec<String>,
        body: Box<JsExpr>,
    },
    // (expr)
    Group(Box<JsExpr>),
    // a `{ stmt; … }` block body (arrow/function block) — statements, eval'd in order.
    Block(Vec<JsStmt>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    EqStrict,
    Neq,
    NeqStrict,
    Lt,
    Gt,
    LtEq,
    GtEq,
    And,
    Or,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
    TypeOf,
}

#[derive(Debug, Clone)]
pub enum JsStmt {
    Expr(JsExpr),
    Block(Vec<JsStmt>),
    Var {
        name: String,
        init: Option<JsExpr>,
    },
    Return(Option<JsExpr>),
    If {
        test: JsExpr,
        consequent: Box<JsStmt>,
        alternate: Option<Box<JsStmt>>,
    },
    For {
        init: Box<JsStmt>,
        test: JsExpr,
        update: JsExpr,
        body: Box<JsStmt>,
    },
    While {
        test: JsExpr,
        body: Box<JsStmt>,
    },
    Assign {
        target: JsExpr,
        value: JsExpr,
    },
}

// §3. JS PARSER — recursive descent, same style as the streaming HTML pass

struct Parser<'a> {
    lexer: Lexer<'a>,
    tok: Token,
    error: Option<String>,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        let mut p = Self {
            lexer: Lexer::new(src),
            tok: Token::Eof,
            error: None,
        };
        p.advance();
        p
    }

    fn advance(&mut self) {
        self.tok = self.lexer.next_token();
    }

    fn expect(&mut self, expected: &Token) -> Result<(), String> {
        if std::mem::discriminant(&self.tok) == std::mem::discriminant(expected) {
            self.advance();
            Ok(())
        } else {
            let error = format!("expected {:?}, got {:?}", expected, self.tok);
            self.error.get_or_insert_with(|| error.clone());
            Err(error)
        }
    }

    fn eat(&mut self, expected: &Token) -> bool {
        if std::mem::discriminant(&self.tok) == std::mem::discriminant(expected) {
            self.advance();
            true
        } else {
            false
        }
    }

    /// Left-associative binary operator fold.
    /// `ops` lists the operator tokens that cancel into the same shape; `next`
    /// is the next precedence level. One combinator replaces the repeated
    /// `parse left; loop { match self.tok { A => ..., B => ... } }` rotor.
    fn parse_left_assoc(
        &mut self,
        ops: &[(Token, BinOp)],
        next: fn(&mut Self) -> JsExpr,
    ) -> JsExpr {
        let mut left = next(self);
        loop {
            let op = ops.iter().find_map(|(t, op)| {
                if std::mem::discriminant(&self.tok) == std::mem::discriminant(t) {
                    Some(*op)
                } else {
                    None
                }
            });
            match op {
                Some(op) => {
                    self.advance();
                    let right = next(self);
                    left = JsExpr::BinOp {
                        op,
                        left: Box::new(left),
                        right: Box::new(right),
                    };
                }
                None => break,
            }
        }
        left
    }

    fn peek_keyword(&self, kw: &str) -> bool {
        matches!(&self.tok, Token::Keyword(k) if k == kw)
    }

    fn parse_program(&mut self) -> Vec<JsStmt> {
        let mut stmts = Vec::new();
        while !matches!(self.tok, Token::Eof | Token::CloseBrace) {
            stmts.push(self.parse_stmt());
        }
        stmts
    }

    /// Parse an arrow body: a `{ … }` statement block (so inner `const`/`return` work) or a
    /// bare expression. This is the fix that lets block-bodied arrows (Playwright's
    /// InjectedScript) reduce instead of misparsing the block as an object literal.
    fn parse_arrow_body(&mut self) -> JsExpr {
        if matches!(self.tok, Token::OpenBrace) {
            self.advance(); // consume `{`
            let mut stmts = Vec::new();
            while !matches!(self.tok, Token::CloseBrace | Token::Eof) {
                stmts.push(self.parse_stmt());
            }
            self.expect(&Token::CloseBrace).ok();
            JsExpr::Block(stmts)
        } else {
            self.parse_expr()
        }
    }

    /// Parse a `{ a, b: rename, c }` object-destructure param into the `"{a,b:rename,c}"` form
    /// `eval_arrow` projects (binding `rename = arg.b`). The `:` rename is the shape Playwright's
    /// InjectedScript uses (`{ info, callbackText: callbackText2, … }`).
    fn parse_destructure(&mut self) -> String {
        self.advance(); // consume `{`
        let mut fields = Vec::new();
        while let Token::Ident(key) = &self.tok {
            let key = key.clone();
            self.advance();
            let entry = if self.eat(&Token::Colon) {
                if let Token::Ident(local) = &self.tok {
                    let l = local.clone();
                    self.advance();
                    format!("{key}:{l}")
                } else {
                    key
                }
            } else {
                key
            };
            fields.push(entry);
            if !self.eat(&Token::Comma) {
                break;
            }
        }
        self.expect(&Token::CloseBrace).ok();
        format!("{{{}}}", fields.join(","))
    }

    fn parse_stmt(&mut self) -> JsStmt {
        match &self.tok {
            Token::Keyword(k) if k == "let" || k == "const" || k == "var" => self.parse_var_stmt(),
            Token::Keyword(k) if k == "return" => {
                self.advance();
                if matches!(self.tok, Token::Semi | Token::CloseBrace) {
                    JsStmt::Return(None)
                } else {
                    let expr = self.parse_expr();
                    JsStmt::Return(Some(expr))
                }
            }
            Token::Keyword(k) if k == "if" => self.parse_if_stmt(),
            Token::Keyword(k) if k == "for" => self.parse_for_stmt(),
            Token::Keyword(k) if k == "while" => self.parse_while_stmt(),
            Token::OpenBrace => {
                self.advance();
                let body = self.parse_program();
                self.expect(&Token::CloseBrace).ok();
                JsStmt::Block(body)
            }
            _ => {
                let expr = self.parse_expr();
                JsStmt::Expr(expr)
            }
        }
    }

    fn parse_var_stmt(&mut self) -> JsStmt {
        self.advance(); // let/const/var
        let name = match &self.tok {
            Token::Ident(s) => {
                let n = s.clone();
                self.advance();
                n
            }
            _ => return JsStmt::Expr(JsExpr::Null),
        };
        let init = if self.eat(&Token::Assign) {
            Some(self.parse_expr())
        } else {
            None
        };
        JsStmt::Var { name, init }
    }

    fn parse_if_stmt(&mut self) -> JsStmt {
        self.advance(); // if
        self.expect(&Token::OpenParen).ok();
        let test = self.parse_expr();
        self.expect(&Token::CloseParen).ok();
        let consequent = Box::new(self.parse_stmt());
        let alternate = if self.peek_keyword("else") {
            self.advance();
            Some(Box::new(self.parse_stmt()))
        } else {
            None
        };
        JsStmt::If {
            test,
            consequent,
            alternate,
        }
    }

    fn parse_for_stmt(&mut self) -> JsStmt {
        self.advance(); // for
        self.expect(&Token::OpenParen).ok();
        let init = Box::new(
            if matches!(&self.tok, Token::Keyword(k) if k == "let" || k == "var") {
                self.parse_var_stmt()
            } else {
                let expr = self.parse_expr();
                JsStmt::Expr(expr)
            },
        );
        let test = if matches!(self.tok, Token::Semi) {
            JsExpr::Bool(true)
        } else {
            self.parse_expr()
        };
        self.expect(&Token::Semi).ok();
        let update = if matches!(self.tok, Token::CloseParen) {
            JsExpr::Null
        } else {
            self.parse_expr()
        };
        self.expect(&Token::CloseParen).ok();
        let body = Box::new(self.parse_stmt());
        JsStmt::For {
            init,
            test,
            update,
            body,
        }
    }

    fn parse_while_stmt(&mut self) -> JsStmt {
        self.advance(); // while
        self.expect(&Token::OpenParen).ok();
        let test = self.parse_expr();
        self.expect(&Token::CloseParen).ok();
        let body = Box::new(self.parse_stmt());
        JsStmt::While { test, body }
    }

    // ── Expression parsing (precedence climbing) ──

    fn parse_expr(&mut self) -> JsExpr {
        self.parse_assignment()
    }

    fn parse_assignment(&mut self) -> JsExpr {
        let left = self.parse_ternary();
        if self.eat(&Token::Assign) {
            let right = self.parse_expr();
            JsExpr::Assign {
                target: Box::new(left),
                value: Box::new(right),
            }
        } else {
            left
        }
    }

    fn parse_ternary(&mut self) -> JsExpr {
        let test = self.parse_or();
        if self.eat(&Token::Question) {
            let consequent = self.parse_expr();
            self.expect(&Token::Colon).ok();
            let alternate = self.parse_expr();
            JsExpr::Ternary {
                test: Box::new(test),
                consequent: Box::new(consequent),
                alternate: Box::new(alternate),
            }
        } else {
            test
        }
    }

    fn parse_or(&mut self) -> JsExpr {
        self.parse_left_assoc(&[(Token::OrOr, BinOp::Or)], Self::parse_and)
    }

    fn parse_and(&mut self) -> JsExpr {
        self.parse_left_assoc(&[(Token::AndAnd, BinOp::And)], Self::parse_equality)
    }

    fn parse_equality(&mut self) -> JsExpr {
        self.parse_left_assoc(
            &[
                (Token::EqEq, BinOp::Eq),
                (Token::EqEqEq, BinOp::Eq),
                (Token::NotEq, BinOp::Neq),
                (Token::NotEqEq, BinOp::Neq),
            ],
            Self::parse_relational,
        )
    }

    fn parse_relational(&mut self) -> JsExpr {
        self.parse_left_assoc(
            &[
                (Token::Lt, BinOp::Lt),
                (Token::Gt, BinOp::Gt),
                (Token::LtEq, BinOp::LtEq),
                (Token::GtEq, BinOp::GtEq),
            ],
            Self::parse_additive,
        )
    }

    fn parse_additive(&mut self) -> JsExpr {
        self.parse_left_assoc(
            &[(Token::Plus, BinOp::Add), (Token::Minus, BinOp::Sub)],
            Self::parse_multiplicative,
        )
    }

    fn parse_multiplicative(&mut self) -> JsExpr {
        self.parse_left_assoc(
            &[
                (Token::Star, BinOp::Mul),
                (Token::Slash, BinOp::Div),
                // The lexer produces Percent for `%`; without this binding the token fell
                // through to a `null` expression and `7 % 4` parsed as three statements, so the
                // lifter never saw the operator to refuse (RT-12).
                (Token::Percent, BinOp::Rem),
            ],
            Self::parse_unary,
        )
    }

    fn parse_unary(&mut self) -> JsExpr {
        if self.eat(&Token::Minus) {
            let arg = self.parse_unary();
            JsExpr::Unary {
                op: UnaryOp::Neg,
                arg: Box::new(arg),
            }
        } else if self.eat(&Token::Not) {
            let arg = self.parse_unary();
            JsExpr::Unary {
                op: UnaryOp::Not,
                arg: Box::new(arg),
            }
        } else if self.peek_keyword("typeof") {
            self.advance();
            let arg = self.parse_unary();
            JsExpr::Unary {
                op: UnaryOp::TypeOf,
                arg: Box::new(arg),
            }
        } else {
            self.parse_postfix()
        }
    }

    fn parse_postfix(&mut self) -> JsExpr {
        let mut expr = self.parse_primary();
        loop {
            if self.eat(&Token::Dot) {
                if let Token::Ident(prop) = &self.tok {
                    let p = prop.clone();
                    self.advance();
                    expr = JsExpr::Member {
                        object: Box::new(expr),
                        property: p,
                        optional: false,
                    };
                } else {
                    break;
                }
            } else if self.eat(&Token::QuestionDot) {
                // Optional chaining: a?.b or a?.(args)
                if let Token::Ident(prop) = &self.tok {
                    let p = prop.clone();
                    self.advance();
                    expr = JsExpr::Member {
                        object: Box::new(expr),
                        property: p,
                        optional: true,
                    };
                } else if self.eat(&Token::OpenParen) {
                    let mut args = Vec::new();
                    if !matches!(self.tok, Token::CloseParen) {
                        args.push(self.parse_expr());
                        while self.eat(&Token::Comma) {
                            args.push(self.parse_expr());
                        }
                    }
                    self.expect(&Token::CloseParen).ok();
                    expr = JsExpr::Call {
                        callee: Box::new(expr),
                        args,
                        optional: true,
                    };
                } else {
                    break;
                }
            } else if self.eat(&Token::OpenBracket) {
                let index = self.parse_expr();
                self.expect(&Token::CloseBracket).ok();
                expr = JsExpr::Index {
                    object: Box::new(expr),
                    index: Box::new(index),
                    optional: false,
                };
            } else if self.eat(&Token::OpenParen) {
                let mut args = Vec::new();
                if !matches!(self.tok, Token::CloseParen) {
                    args.push(self.parse_expr());
                    while self.eat(&Token::Comma) {
                        args.push(self.parse_expr());
                    }
                }
                self.expect(&Token::CloseParen).ok();
                expr = JsExpr::Call {
                    callee: Box::new(expr),
                    args,
                    optional: false,
                };
            } else {
                break;
            }
        }
        expr
    }

    fn parse_primary(&mut self) -> JsExpr {
        // `new X(args)` — the constructor IS the application (translation is application). Drop
        // `new`; the following primary + its call postfix is the constructed value.
        if matches!(&self.tok, Token::Ident(s) if s == "new") {
            self.advance();
            return self.parse_primary();
        }
        match &self.tok {
            Token::Number(n) => {
                let v = *n;
                self.advance();
                JsExpr::Num(v)
            }
            Token::String(s) => {
                let v = s.clone();
                self.advance();
                JsExpr::Str(v)
            }
            // a template literal `…${…}…` — treated as its raw string (a log message in the
            // InjectedScript; its value isn't load-bearing for the resolve result).
            Token::Template(s) => {
                let v = s.clone();
                self.advance();
                JsExpr::Str(v)
            }
            Token::Ident(s) => {
                let v = s.clone();
                self.advance();
                JsExpr::Ident(v)
            }
            Token::Keyword(k) => match k.as_str() {
                "true" => {
                    self.advance();
                    JsExpr::Bool(true)
                }
                "false" => {
                    self.advance();
                    JsExpr::Bool(false)
                }
                "null" => {
                    self.advance();
                    JsExpr::Null
                }
                // `undefined` is the identifier (`literal_kind` `u`), kept apart from `null` so a
                // call argument can be sent as `undefined`.
                "undefined" => {
                    self.advance();
                    JsExpr::Ident("undefined".to_string())
                }
                "this" => {
                    self.advance();
                    JsExpr::This
                }
                "function" => self.parse_function(),
                _ => {
                    self.advance();
                    JsExpr::Null
                }
            },
            Token::OpenParen => {
                self.advance();
                // Check for fat arrow: (x, y) => expr
                if matches!(self.tok, Token::CloseParen) {
                    self.advance();
                    if self.eat(&Token::FatArrow) {
                        return JsExpr::ArrowFunction {
                            params: vec![],
                            body: Box::new(self.parse_arrow_body()),
                        };
                    }
                    return JsExpr::Group(Box::new(JsExpr::Null));
                }
                let first = self.parse_expr();
                if self.eat(&Token::Comma) {
                    // multi-param arrow: (a, b, {c}) => …
                    let mut params = vec![];
                    if let JsExpr::Ident(name) = &first {
                        params.push(name.clone());
                    }
                    loop {
                        match &self.tok {
                            Token::Ident(s) => {
                                params.push(s.clone());
                                self.advance();
                            }
                            Token::OpenBrace => {
                                params.push(self.parse_destructure());
                            }
                            _ => break,
                        }
                        if !self.eat(&Token::Comma) {
                            break;
                        }
                    }
                    self.expect(&Token::CloseParen).ok(); // consume `)` before the `=>`
                    if self.eat(&Token::FatArrow) {
                        return JsExpr::ArrowFunction {
                            params,
                            body: Box::new(self.parse_arrow_body()),
                        };
                    }
                    JsExpr::Group(Box::new(first))
                } else if matches!(self.tok, Token::CloseParen) {
                    // `(x) => …` or just `(x)` grouping — consume `)`, then check for `=>`.
                    self.advance();
                    if self.eat(&Token::FatArrow) {
                        let params = if let JsExpr::Ident(name) = &first {
                            vec![name.clone()]
                        } else {
                            vec![]
                        };
                        return JsExpr::ArrowFunction {
                            params,
                            body: Box::new(self.parse_arrow_body()),
                        };
                    }
                    JsExpr::Group(Box::new(first))
                } else if self.eat(&Token::FatArrow) {
                    let params = if let JsExpr::Ident(name) = &first {
                        vec![name.clone()]
                    } else {
                        vec![]
                    };
                    JsExpr::ArrowFunction {
                        params,
                        body: Box::new(self.parse_arrow_body()),
                    }
                } else {
                    self.expect(&Token::CloseParen).ok();
                    JsExpr::Group(Box::new(first))
                }
            }
            Token::OpenBrace => {
                self.advance();
                let mut props = Vec::new();
                while !matches!(self.tok, Token::CloseBrace) {
                    if let Token::Ident(key) = &self.tok {
                        let k = key.clone();
                        self.advance();
                        self.expect(&Token::Colon).ok();
                        let val = self.parse_expr();
                        props.push((k, val));
                        self.eat(&Token::Comma);
                    } else if let Token::String(s) = &self.tok {
                        let k = s.clone();
                        self.advance();
                        self.expect(&Token::Colon).ok();
                        let val = self.parse_expr();
                        props.push((k, val));
                        self.eat(&Token::Comma);
                    } else {
                        break;
                    }
                }
                self.expect(&Token::CloseBrace).ok();
                JsExpr::Object(props)
            }
            Token::OpenBracket => {
                self.advance();
                let mut elems = Vec::new();
                while !matches!(self.tok, Token::CloseBracket | Token::Eof) {
                    elems.push(self.parse_expr());
                    self.eat(&Token::Comma);
                }
                self.expect(&Token::CloseBracket).ok();
                JsExpr::Array(elems)
            }
            _ => {
                self.advance();
                JsExpr::Null
            }
        }
    }

    fn parse_function(&mut self) -> JsExpr {
        self.advance(); // function
        let name = if let Token::Ident(s) = &self.tok {
            let n = s.clone();
            self.advance();
            Some(n)
        } else {
            None
        };
        self.expect(&Token::OpenParen).ok();
        let mut params = Vec::new();
        while let Token::Ident(s) = &self.tok {
            params.push(s.clone());
            self.advance();
            if !self.eat(&Token::Comma) {
                break;
            }
        }
        self.expect(&Token::CloseParen).ok();
        self.expect(&Token::OpenBrace).ok();
        let body = self.parse_program();
        self.expect(&Token::CloseBrace).ok();
        let _ = name;
        JsExpr::Function { params, body }
    }
}

// §4. JS AST → TERM (the universalLift)

/// Lift a JS expression into a Term combinator tree.
/// HashTrinity B Map: scope chain (name → de Bruijn index).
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
