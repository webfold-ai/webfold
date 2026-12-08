//! Recursive-descent parser for the interpreted JavaScript subset.

use super::lex::{tokenize, Tok, Token, SYNTAX_ERROR};
use super::value::*;
use std::rc::Rc;

thread_local! {
    /// The tag statements are positioned with (see [`Stmt::At`]); `0` means they are not.
    static TAG: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Parse with statements carrying their `(tag, line)`.
pub(super) fn with_tag<T>(tag: u32, f: impl FnOnce() -> T) -> T {
    let before = TAG.with(|t| t.replace(tag));
    let out = f();
    TAG.with(|t| t.set(before));
    out
}

pub(super) struct Parser {
    /// Character offsets at which each line starts; empty unless statements are positioned.
    line_starts: Vec<usize>,
    toks: Vec<Token>,
    /// The source characters the tokens' offsets index into.
    src: Vec<char>,
    pos: usize,
    depth: usize,
    /// Parsing strict-mode code (a `'use strict'` body, or a class body, and what is nested in them).
    strict: bool,
    /// Parsing the body of a generator: `yield` is an operator there, even without an operand (`const x = yield;`).
    in_gen: bool,
    /// The page script the text is attributed to (`0`: none), and its byte offsets when it is one.
    script: u32,
    byte_at: Vec<usize>,
    /// Parsing a module: `import` and `export` declarations are collected here instead of being statements.
    module: Option<ModuleInfo>,
}

type P<T> = Result<T, String>;

/// How deeply the parser lets syntax nest (parentheses, array and object literals, blocks, functions, unary and
/// assignment chains): about half as many nested brackets, as every level passes the counter twice. Past it, or when
/// the native stack is nearly used up, the parse stops with a `SyntaxError`.
const MAX_DEPTH: usize = 2000;
/// The longest left-leaning chain the parser builds without recursing (`a+b+c+...`, `a.b.c...`, `f()()()...`): the
/// evaluator and the destructor of the tree recurse down it.
const MAX_CHAIN: usize = 5000;

pub(super) fn parse_program(src: &str) -> P<Vec<Stmt>> {
    let mut p = Parser::new(src)?;
    let mut out = Vec::new();
    while !p.at_eof() {
        out.push(p.statement()?);
    }
    Ok(out)
}

/// Parse `src` as a module: strict code whose `import` and `export` declarations come back as [`ModuleInfo`] and whose
/// statements are the rest (an exported declaration stays, as the plain declaration).
pub(super) fn parse_module(src: &str) -> P<(Vec<Stmt>, ModuleInfo)> {
    let mut p = Parser::new(src)?;
    p.module = Some(ModuleInfo::default());
    p.strict = true;
    let mut out = Vec::new();
    while !p.at_eof() {
        out.push(p.statement()?);
    }
    Ok((out, p.module.take().unwrap_or_default()))
}

/// Parse `src` as one expression (a function expression, an arrow, an IIFE, a literal).
pub(super) fn parse_expression(src: &str) -> P<Expr> {
    let mut p = Parser::new(src)?;
    let e = p.expression()?;
    p.eat(";");
    if !p.at_eof() {
        return Err(format!("unexpected {:?} after expression", p.peek()));
    }
    Ok(e)
}

fn binary_prec(op: &str) -> Option<(u8, bool)> {
    // (precedence, right-associative)
    Some(match op {
        "??" => (1, false),
        "||" => (2, false),
        "&&" => (3, false),
        "|" => (4, false),
        "^" => (5, false),
        "&" => (6, false),
        "==" | "!=" | "===" | "!==" => (7, false),
        "<" | ">" | "<=" | ">=" | "instanceof" | "in" => (8, false),
        "<<" | ">>" | ">>>" => (9, false),
        "+" | "-" => (10, false),
        "*" | "/" | "%" => (11, false),
        "**" => (12, true),
        _ => return None,
    })
}

const ASSIGN_OPS: &[&str] = &[
    "=", "+=", "-=", "*=", "/=", "%=", "**=", "<<=", ">>=", ">>>=", "&=", "|=", "^=", "&&=", "||=",
    "??=",
];

impl Parser {
    fn new(src: &str) -> P<Self> {
        let chars: Vec<char> = src.chars().collect();
        let script = super::coverage::current_script();
        let byte_at = super::coverage::byte_offsets(script, &chars);
        let line_starts = if TAG.with(|t| t.get()) != 0 {
            std::iter::once(0)
                .chain(
                    chars
                        .iter()
                        .enumerate()
                        .filter(|(_, c)| **c == '\n')
                        .map(|(i, _)| i + 1),
                )
                .collect()
        } else {
            Vec::new()
        };
        Ok(Parser {
            line_starts,
            toks: tokenize(src)?,
            src: chars,
            pos: 0,
            depth: 0,
            strict: false,
            in_gen: false,
            script,
            byte_at,
            module: None,
        })
    }

    /// The page script and byte span of a function from token `first` to the cursor; `(0, (0, 0))` outside a page script.
    fn func_origin(&self, first: usize) -> (u32, (usize, usize)) {
        if self.script == 0 {
            return (0, (0, 0));
        }
        let byte = |t: usize| self.byte_at.get(t).copied().unwrap_or(0);
        let start = byte(self.toks.get(first).map_or(0, |t| t.start));
        let last = self.pos.saturating_sub(1).max(first);
        let end = byte(self.toks.get(last).map_or(0, |t| t.end)).max(start);
        super::coverage::record_span((start, end));
        (self.script, (start, end))
    }

    /// The source text from token `first` through the last consumed token.
    fn source_from(&self, first: usize) -> Rc<str> {
        let start = self.toks[first].start;
        let end = self.toks[self.pos.saturating_sub(1).max(first)].end;
        self.src[start..end.max(start)]
            .iter()
            .collect::<String>()
            .into()
    }

    fn peek(&self) -> &Tok {
        &self.toks[self.pos.min(self.toks.len() - 1)].tok
    }

    fn peek_at(&self, n: usize) -> &Tok {
        &self.toks[(self.pos + n).min(self.toks.len() - 1)].tok
    }

    fn nl_before(&self) -> bool {
        self.toks[self.pos.min(self.toks.len() - 1)].nl_before
    }

    fn at_eof(&self) -> bool {
        matches!(self.peek(), Tok::Eof)
    }

    fn next(&mut self) -> Tok {
        let t = self.peek().clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }

    fn is(&self, p: &str) -> bool {
        matches!(self.peek(), Tok::Punct(q) if *q == p)
    }

    fn is_kw(&self, k: &str) -> bool {
        matches!(self.peek(), Tok::Ident(s) if s == k)
    }

    fn eat(&mut self, p: &str) -> bool {
        if self.is(p) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn eat_kw(&mut self, k: &str) -> bool {
        if self.is_kw(k) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    /// A few characters of source around the cursor, for error messages.
    fn ctx(&self) -> String {
        let at = self.toks[self.pos.min(self.toks.len() - 1)].start;
        let from = at.saturating_sub(40);
        let to = (at + 40).min(self.src.len());
        let before: String = self.src[from..at].iter().collect();
        let after: String = self.src[at..to].iter().collect();
        format!(
            " near `{}⟨here⟩{}`",
            before.replace('\n', " "),
            after.replace('\n', " ")
        )
    }

    fn expect(&mut self, p: &str) -> P<()> {
        if self.eat(p) {
            Ok(())
        } else {
            Err(format!(
                "expected `{p}`, found {:?}{}",
                self.peek(),
                self.ctx()
            ))
        }
    }

    fn ident(&mut self) -> P<Rc<str>> {
        match self.next() {
            Tok::Ident(s) => Ok(s.into()),
            other => Err(format!("expected identifier, found {other:?}")),
        }
    }

    fn enter(&mut self) -> P<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH || super::stack::low() {
            return Err(format!(
                "{SYNTAX_ERROR}Maximum nesting depth of the code exceeded"
            ));
        }
        Ok(())
    }

    /// One more link on a chain that grows to the left.
    fn chain(&self, n: usize) -> P<()> {
        if n > MAX_CHAIN {
            return Err(format!("{SYNTAX_ERROR}Expression chain too long"));
        }
        Ok(())
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }

    fn semicolon(&mut self) -> P<()> {
        if self.eat(";") || self.is("}") || self.at_eof() || self.nl_before() {
            Ok(())
        } else {
            Err(format!(
                "expected `;`, found {:?}{}",
                self.peek(),
                self.ctx()
            ))
        }
    }

    // ───────────────────────────── statements ─────────────────────────────

    fn block(&mut self) -> P<Vec<Stmt>> {
        self.expect("{")?;
        let mut out = Vec::new();
        while !self.is("}") {
            if self.at_eof() {
                return Err("unterminated block".into());
            }
            out.push(self.statement()?);
        }
        self.expect("}")?;
        Ok(out)
    }

    fn var_decls(&mut self) -> P<Vec<(Pat, Option<Expr>)>> {
        let mut out = Vec::new();
        loop {
            let pat = self.pattern()?;
            let init = if self.eat("=") {
                Some(self.assignment()?)
            } else {
                None
            };
            out.push((pat, init));
            if !self.eat(",") {
                return Ok(out);
            }
        }
    }

    fn statement(&mut self) -> P<Stmt> {
        self.enter()?;
        let start = self.toks.get(self.pos).map_or(0, |t| t.start);
        let r = self.statement_inner();
        self.leave();
        let tag = TAG.with(|t| t.get());
        match r {
            Ok(s) if tag != 0 && !matches!(s, Stmt::Block(_) | Stmt::Empty) => {
                let line = self
                    .line_starts
                    .partition_point(|&l| l <= start)
                    .saturating_sub(1) as u32;
                Ok(Stmt::At(tag, line, Box::new(s)))
            }
            r => r,
        }
    }

    fn statement_inner(&mut self) -> P<Stmt> {
        if self.is("{") {
            return Ok(Stmt::Block(self.block()?));
        }
        if self.eat(";") {
            return Ok(Stmt::Empty);
        }
        let Tok::Ident(kw) = self.peek().clone() else {
            return self.expr_statement();
        };
        // `label: statement`
        if matches!(self.peek_at(1), Tok::Punct(":"))
            && !matches!(
                kw.as_str(),
                "default" | "case" | "true" | "false" | "null" | "this" | "undefined"
            )
        {
            self.pos += 2;
            let inner = self.statement()?;
            return Ok(Stmt::Labeled(Rc::from(kw.as_str()), Box::new(inner)));
        }
        if self.module.is_some() {
            if kw == "import" && !matches!(self.peek_at(1), Tok::Punct("(" | ".")) {
                self.pos += 1;
                self.import_declaration()?;
                return Ok(Stmt::Empty);
            }
            if kw == "export" {
                self.pos += 1;
                return self.export_declaration();
            }
        }
        match kw.as_str() {
            "var" | "let" | "const" if !matches!(self.peek_at(1), Tok::Punct("=" | "." | "(")) => {
                self.pos += 1;
                let d = self.var_decls()?;
                self.semicolon()?;
                Ok(Stmt::Var(d, kw == "var"))
            }
            "class" => {
                let def = self.class_def()?;
                match &def.name {
                    Some(n) => Ok(Stmt::ClassDecl(n.clone(), def)),
                    None => Err("class declaration needs a name".into()),
                }
            }
            "function" => {
                let f = self.function(false)?;
                match &f.name {
                    Some(n) => Ok(Stmt::FuncDecl(n.clone(), f)),
                    None => Err("function declaration needs a name".into()),
                }
            }
            "async" if matches!(self.peek_at(1), Tok::Ident(s) if s == "function") => {
                self.pos += 1;
                let f = self.function(true)?;
                match &f.name {
                    Some(n) => Ok(Stmt::FuncDecl(n.clone(), f)),
                    None => Err("function declaration needs a name".into()),
                }
            }
            "if" => {
                self.pos += 1;
                self.expect("(")?;
                let c = self.expression()?;
                self.expect(")")?;
                let t = self.statement()?;
                let e = if self.eat_kw("else") {
                    Some(Box::new(self.statement()?))
                } else {
                    None
                };
                Ok(Stmt::If(c, Box::new(t), e))
            }
            "for" => self.for_statement(),
            "while" => {
                self.pos += 1;
                self.expect("(")?;
                let c = self.expression()?;
                self.expect(")")?;
                Ok(Stmt::While(c, Box::new(self.statement()?)))
            }
            "do" => {
                self.pos += 1;
                let body = self.statement()?;
                if !self.eat_kw("while") {
                    return Err("expected `while` after do body".into());
                }
                self.expect("(")?;
                let c = self.expression()?;
                self.expect(")")?;
                self.eat(";");
                Ok(Stmt::DoWhile(Box::new(body), c))
            }
            "return" => {
                self.pos += 1;
                let v = if self.is(";") || self.is("}") || self.at_eof() || self.nl_before() {
                    None
                } else {
                    Some(self.expression()?)
                };
                self.semicolon()?;
                Ok(Stmt::Return(v))
            }
            "break" | "continue" => {
                self.pos += 1;
                let label = match self.peek().clone() {
                    Tok::Ident(l)
                        if !self.nl_before() && !matches!(l.as_str(), "case" | "default") =>
                    {
                        self.pos += 1;
                        Some(Rc::from(l.as_str()))
                    }
                    _ => None,
                };
                self.semicolon()?;
                Ok(if kw == "break" {
                    Stmt::Break(label)
                } else {
                    Stmt::Continue(label)
                })
            }
            "throw" => {
                self.pos += 1;
                let e = self.expression()?;
                self.semicolon()?;
                Ok(Stmt::Throw(e))
            }
            "debugger" => {
                self.pos += 1;
                self.semicolon()?;
                Ok(Stmt::Debugger)
            }
            "try" => self.try_statement(),
            "switch" => self.switch_statement(),
            _ => self.expr_statement(),
        }
    }

    fn expr_statement(&mut self) -> P<Stmt> {
        let e = self.expression()?;
        self.semicolon()?;
        Ok(Stmt::Expr(e))
    }

    fn for_statement(&mut self) -> P<Stmt> {
        self.pos += 1;
        let is_await = self.eat_kw("await");
        self.expect("(")?;
        let mut init: Option<Box<Stmt>> = None;
        if !self.is(";") {
            if self.is_kw("var") || self.is_kw("let") || self.is_kw("const") {
                let is_var = self.is_kw("var");
                self.pos += 1;
                let pat = self.pattern()?;
                if self.is_kw("of") || self.is_kw("in") {
                    let is_in = self.is_kw("in");
                    self.pos += 1;
                    let iter = self.expression()?;
                    self.expect(")")?;
                    let body = Box::new(self.statement()?);
                    return Ok(Stmt::ForOf {
                        is_await,
                        pat,
                        iter,
                        body,
                        is_in,
                    });
                }
                let first_init = if self.eat("=") {
                    Some(self.assignment()?)
                } else {
                    None
                };
                let mut decls = vec![(pat, first_init)];
                if self.eat(",") {
                    decls.extend(self.var_decls()?);
                }
                init = Some(Box::new(Stmt::Var(decls, is_var)));
            } else {
                // `for (x in obj)` / `for (a.b of list)`: an assignment target, not a declaration
                let save = self.pos;
                if let Ok(lhs) = self.call_member() {
                    if self.is_kw("in") || self.is_kw("of") {
                        let is_in = self.is_kw("in");
                        self.pos += 1;
                        let iter = self.expression()?;
                        self.expect(")")?;
                        let body = Box::new(self.statement()?);
                        let pat = expr_to_pat(lhs)?;
                        return Ok(Stmt::ForOf {
                            is_await,
                            pat,
                            iter,
                            body,
                            is_in,
                        });
                    }
                }
                self.pos = save;
                init = Some(Box::new(Stmt::Expr(self.expression()?)));
            }
        }
        self.expect(";")?;
        let test = if self.is(";") {
            None
        } else {
            Some(self.expression()?)
        };
        self.expect(";")?;
        let update = if self.is(")") {
            None
        } else {
            Some(self.expression()?)
        };
        self.expect(")")?;
        let body = Box::new(self.statement()?);
        Ok(Stmt::For {
            init,
            test,
            update,
            body,
        })
    }

    fn try_statement(&mut self) -> P<Stmt> {
        self.pos += 1;
        let block = self.block()?;
        let mut param = None;
        let mut handler = None;
        let mut finalizer = None;
        if self.eat_kw("catch") {
            if self.eat("(") {
                param = Some(self.pattern()?);
                self.expect(")")?;
            }
            handler = Some(self.block()?);
        }
        if self.eat_kw("finally") {
            finalizer = Some(self.block()?);
        }
        if handler.is_none() && finalizer.is_none() {
            return Err("try needs catch or finally".into());
        }
        Ok(Stmt::Try {
            block,
            param,
            handler,
            finalizer,
        })
    }

    fn switch_statement(&mut self) -> P<Stmt> {
        self.pos += 1;
        self.expect("(")?;
        let d = self.expression()?;
        self.expect(")")?;
        self.expect("{")?;
        let mut cases = Vec::new();
        while !self.is("}") {
            let test = if self.eat_kw("default") {
                None
            } else if self.eat_kw("case") {
                Some(self.expression()?)
            } else {
                return Err("expected case or default".into());
            };
            self.expect(":")?;
            let mut body = Vec::new();
            while !self.is("}") && !self.is_kw("case") && !self.is_kw("default") {
                if self.at_eof() {
                    return Err("unterminated switch".into());
                }
                body.push(self.statement()?);
            }
            cases.push((test, body));
        }
        self.expect("}")?;
        Ok(Stmt::Switch(d, cases))
    }

    // ───────────────────────────── patterns ─────────────────────────────

    fn prop_key(&mut self) -> P<PropKey> {
        match self.next() {
            Tok::Ident(s) => Ok(PropKey::Name(s.into())),
            Tok::Str(s) => Ok(PropKey::Name(s.into())),
            Tok::Num(n) => Ok(PropKey::Name(super::value::num_to_string(n).into())),
            Tok::BigInt(s) => Ok(PropKey::Name(s.into())),
            Tok::Punct("[") => {
                let e = self.assignment()?;
                self.expect("]")?;
                Ok(PropKey::Computed(e))
            }
            other => Err(format!("bad property key {other:?}")),
        }
    }

    fn pattern(&mut self) -> P<Pat> {
        self.enter()?;
        let r = self.pattern_inner();
        self.leave();
        r
    }

    fn pattern_inner(&mut self) -> P<Pat> {
        if self.eat("{") {
            let mut props = Vec::new();
            let mut rest = None;
            while !self.is("}") {
                if self.eat("...") {
                    rest = Some(self.ident()?);
                } else {
                    let shorthand = match (self.peek().clone(), self.peek_at(1)) {
                        (Tok::Ident(n), Tok::Punct("," | "}" | "=")) => Some(n),
                        _ => None,
                    };
                    let key = self.prop_key()?;
                    let pat = if self.eat(":") {
                        self.pattern()?
                    } else if let Some(n) = shorthand {
                        Pat::Ident(n.into())
                    } else {
                        return Err("bad object pattern".into());
                    };
                    let default = if self.eat("=") {
                        Some(self.assignment()?)
                    } else {
                        None
                    };
                    props.push(ObjPatProp { key, pat, default });
                }
                if !self.eat(",") {
                    break;
                }
            }
            self.expect("}")?;
            return Ok(Pat::Object(props, rest));
        }
        if self.eat("[") {
            let mut elems = Vec::new();
            let mut rest = None;
            while !self.is("]") {
                if self.is(",") {
                    self.pos += 1;
                    elems.push(None);
                    continue;
                }
                if self.eat("...") {
                    rest = Some(Box::new(self.pattern()?));
                    break;
                }
                let p = self.pattern()?;
                let d = if self.eat("=") {
                    Some(self.assignment()?)
                } else {
                    None
                };
                elems.push(Some((p, d)));
                if !self.eat(",") {
                    break;
                }
            }
            self.expect("]")?;
            return Ok(Pat::Array(elems, rest));
        }
        Ok(Pat::Ident(self.ident()?))
    }

    // ───────────────────────────── functions ─────────────────────────────

    fn params(&mut self) -> P<(Vec<(Pat, Option<Expr>)>, Option<Pat>)> {
        self.expect("(")?;
        let mut params = Vec::new();
        let mut rest = None;
        while !self.is(")") {
            if self.eat("...") {
                rest = Some(self.pattern()?);
                break;
            }
            let p = self.pattern()?;
            let d = if self.eat("=") {
                Some(self.assignment()?)
            } else {
                None
            };
            params.push((p, d));
            if !self.eat(",") {
                break;
            }
        }
        self.expect(")")?;
        Ok((params, rest))
    }

    /// The function body block at the cursor, parsed as strict code when it opens with `'use strict'` or is nested in
    /// strict code. Returns the statements and whether the body is strict.
    fn strict_block(&mut self) -> P<(Vec<Stmt>, bool)> {
        let saved = self.strict;
        if matches!(self.toks.get(self.pos + 1).map(|t| &t.tok), Some(Tok::Str(s)) if s.as_str() == "use strict")
        {
            self.strict = true;
        }
        let parsed = self.block();
        let strict = self.strict;
        self.strict = saved;
        Ok((parsed?, strict))
    }

    fn function(&mut self, is_async: bool) -> P<Rc<FuncDef>> {
        let first = if is_async {
            self.pos.saturating_sub(1)
        } else {
            self.pos
        };
        if !self.eat_kw("function") {
            return Err("expected `function`".into());
        }
        let generator = self.eat("*");
        let name = if let Tok::Ident(_) = self.peek() {
            Some(self.ident()?)
        } else {
            None
        };
        let (params, rest) = self.params()?;
        let was_gen = std::mem::replace(&mut self.in_gen, generator);
        let block = self.strict_block();
        self.in_gen = was_gen;
        let (stmts, strict) = block?;
        let body = Body::Block(stmts);
        let source = self.source_from(first);
        let (script, span) = self.func_origin(first);
        Ok(Rc::new(FuncDef {
            name,
            params,
            rest,
            body,
            arrow: false,
            generator,
            is_async,
            no_ctor: false,
            source,
            strict,
            script,
            span,
        }))
    }

    /// Is the `(` at the cursor the start of an arrow function's parameter list?
    fn arrow_ahead(&self) -> bool {
        let mut depth = 0usize;
        let mut i = self.pos;
        while i < self.toks.len() {
            match &self.toks[i].tok {
                Tok::Punct("(" | "[" | "{") => depth += 1,
                Tok::Punct(")" | "]" | "}") => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return matches!(
                            self.toks.get(i + 1).map(|t| &t.tok),
                            Some(Tok::Punct("=>"))
                        );
                    }
                }
                Tok::Eof => return false,
                _ => {}
            }
            i += 1;
        }
        false
    }

    fn arrow_body(
        &mut self,
        first: usize,
        params: Vec<(Pat, Option<Expr>)>,
        rest: Option<Pat>,
    ) -> P<Expr> {
        self.expect("=>")?;
        let mut strict = self.strict;
        let body = if self.is("{") {
            let (stmts, st) = self.strict_block()?;
            strict = st;
            Body::Block(stmts)
        } else {
            Body::Expr(self.assignment()?)
        };
        let is_async = matches!(&self.toks[first].tok, Tok::Ident(k) if k == "async");
        let source = self.source_from(first);
        let (script, span) = self.func_origin(first);
        Ok(Expr::Func(Rc::new(FuncDef {
            name: None,
            params,
            rest,
            body,
            arrow: true,
            generator: false,
            is_async,
            no_ctor: true,
            source,
            strict,
            script,
            span,
        })))
    }

    // ───────────────────────────── expressions ─────────────────────────────

    pub(super) fn expression(&mut self) -> P<Expr> {
        let first = self.assignment()?;
        if self.is(",") {
            let mut v = vec![first];
            while self.eat(",") {
                v.push(self.assignment()?);
            }
            return Ok(Expr::Seq(v));
        }
        Ok(first)
    }

    fn assignment(&mut self) -> P<Expr> {
        self.enter()?;
        let r = self.assignment_inner();
        self.leave();
        r
    }

    fn assignment_inner(&mut self) -> P<Expr> {
        // arrow functions; an arrow's source starts at its first token (`async`, a name or `(`)
        let first = self.pos;
        if self.is_kw("async") && !self.toks[self.pos + 1].nl_before {
            match self.peek_at(1) {
                Tok::Ident(k) if k != "function" && matches!(self.peek_at(2), Tok::Punct("=>")) => {
                    self.pos += 1;
                    let n = self.ident()?;
                    return self.arrow_body(first, vec![(Pat::Ident(n), None)], None);
                }
                Tok::Punct("(") => {
                    self.pos += 1;
                    if self.arrow_ahead() {
                        let (p, r) = self.params()?;
                        return self.arrow_body(first, p, r);
                    }
                    self.pos -= 1;
                }
                _ => {}
            }
        }
        if let Tok::Ident(n) = self.peek().clone() {
            if matches!(self.peek_at(1), Tok::Punct("=>")) {
                self.pos += 1;
                return self.arrow_body(first, vec![(Pat::Ident(n.into()), None)], None);
            }
        }
        if self.is("(") && self.arrow_ahead() {
            let (p, r) = self.params()?;
            return self.arrow_body(first, p, r);
        }
        let left = self.conditional()?;
        if let Tok::Punct(op) = self.peek().clone() {
            if ASSIGN_OPS.contains(&op) {
                self.pos += 1;
                let target = expr_to_pat(left)?;
                let value = self.assignment()?;
                return Ok(Expr::Assign {
                    op,
                    target: Box::new(target),
                    value: Box::new(value),
                });
            }
        }
        Ok(left)
    }

    fn conditional(&mut self) -> P<Expr> {
        let c = self.binary(0)?;
        if self.eat("?") {
            let a = self.assignment()?;
            self.expect(":")?;
            let b = self.assignment()?;
            return Ok(Expr::Cond(Box::new(c), Box::new(a), Box::new(b)));
        }
        Ok(c)
    }

    fn binary(&mut self, min: u8) -> P<Expr> {
        let mut left = self.unary()?;
        let mut links = 0usize;
        loop {
            let op: &'static str = match self.peek() {
                Tok::Punct(p) => p,
                Tok::Ident(s) if s == "instanceof" => "instanceof",
                Tok::Ident(s) if s == "in" => "in",
                _ => break,
            };
            let Some((prec, right)) = binary_prec(op) else {
                break;
            };
            if prec < min {
                break;
            }
            self.pos += 1;
            links += 1;
            self.chain(links)?;
            self.enter()?;
            let rhs = self.binary(if right { prec } else { prec + 1 });
            self.leave();
            let rhs = rhs?;
            left = if matches!(op, "&&" | "||" | "??") {
                Expr::Logical(op, Box::new(left), Box::new(rhs))
            } else {
                Expr::Binary(op, Box::new(left), Box::new(rhs))
            };
        }
        Ok(left)
    }

    fn unary(&mut self) -> P<Expr> {
        self.enter()?;
        let r = self.unary_inner();
        self.leave();
        r
    }

    fn unary_inner(&mut self) -> P<Expr> {
        if let Tok::Punct(p) = self.peek().clone() {
            match p {
                "!" | "-" | "+" | "~" => {
                    self.pos += 1;
                    return Ok(Expr::Unary(p, Box::new(self.unary()?)));
                }
                "++" | "--" => {
                    self.pos += 1;
                    return Ok(Expr::Update {
                        inc: p == "++",
                        prefix: true,
                        target: Box::new(self.unary()?),
                    });
                }
                _ => {}
            }
        }
        if let Tok::Ident(k) = self.peek().clone() {
            match k.as_str() {
                "typeof" => {
                    self.pos += 1;
                    return Ok(Expr::Unary("typeof", Box::new(self.unary()?)));
                }
                "void" => {
                    self.pos += 1;
                    return Ok(Expr::Unary("void", Box::new(self.unary()?)));
                }
                "delete" => {
                    self.pos += 1;
                    return Ok(Expr::Unary("delete", Box::new(self.unary()?)));
                }
                "await" => {
                    self.pos += 1;
                    return Ok(Expr::Await(Box::new(self.unary()?)));
                }
                "yield"
                    if self.in_gen
                        || !matches!(
                            self.peek_at(1),
                            Tok::Punct("=" | "." | "," | ")" | "]" | "}" | ";" | ":")
                        ) =>
                {
                    self.pos += 1;
                    let delegate = self.eat("*");
                    let ends = self.is(";")
                        || self.is(")")
                        || self.is("}")
                        || self.is("]")
                        || self.is(",")
                        || self.nl_before();
                    let arg = if ends && !delegate {
                        None
                    } else {
                        Some(Box::new(self.assignment()?))
                    };
                    return Ok(Expr::Yield(arg, delegate));
                }
                _ => {}
            }
        }
        let e = self.postfix()?;
        Ok(e)
    }

    fn postfix(&mut self) -> P<Expr> {
        let e = self.call_member()?;
        if !self.nl_before() {
            if let Tok::Punct(p @ ("++" | "--")) = self.peek().clone() {
                self.pos += 1;
                return Ok(Expr::Update {
                    inc: p == "++",
                    prefix: false,
                    target: Box::new(e),
                });
            }
        }
        Ok(e)
    }

    fn args(&mut self) -> P<Vec<ArrayItem>> {
        self.expect("(")?;
        let mut out = Vec::new();
        while !self.is(")") {
            if self.eat("...") {
                out.push(ArrayItem::Spread(self.assignment()?));
            } else {
                out.push(ArrayItem::Item(self.assignment()?));
            }
            if !self.eat(",") {
                break;
            }
        }
        self.expect(")")?;
        Ok(out)
    }

    fn call_member(&mut self) -> P<Expr> {
        let mut e = if self.is_kw("new") {
            self.pos += 1;
            if self.eat(".") {
                self.ident()?;
                return Ok(Expr::NewTarget);
            }
            let mut callee = self.primary()?;
            let mut links = 0usize;
            loop {
                links += 1;
                self.chain(links)?;
                if self.eat(".") {
                    let n = self.ident()?;
                    callee = Expr::Member {
                        obj: Box::new(callee),
                        prop: Box::new(Expr::Str(n)),
                        computed: false,
                        optional: false,
                    };
                } else if self.is("[") {
                    self.pos += 1;
                    let p = self.expression()?;
                    self.expect("]")?;
                    callee = Expr::Member {
                        obj: Box::new(callee),
                        prop: Box::new(p),
                        computed: true,
                        optional: false,
                    };
                } else {
                    break;
                }
            }
            let args = if self.is("(") {
                self.args()?
            } else {
                Vec::new()
            };
            Expr::New(Box::new(callee), args)
        } else {
            self.primary()?
        };
        let mut links = 0usize;
        loop {
            links += 1;
            self.chain(links)?;
            if self.eat(".") {
                let n = self.ident()?;
                e = Expr::Member {
                    obj: Box::new(e),
                    prop: Box::new(Expr::Str(n)),
                    computed: false,
                    optional: false,
                };
            } else if self.eat("?.") {
                if self.is("(") {
                    let args = self.args()?;
                    e = Expr::Call {
                        callee: Box::new(e),
                        args,
                        optional: true,
                    };
                } else if self.eat("[") {
                    let p = self.expression()?;
                    self.expect("]")?;
                    e = Expr::Member {
                        obj: Box::new(e),
                        prop: Box::new(p),
                        computed: true,
                        optional: true,
                    };
                } else {
                    let n = self.ident()?;
                    e = Expr::Member {
                        obj: Box::new(e),
                        prop: Box::new(Expr::Str(n)),
                        computed: false,
                        optional: true,
                    };
                }
            } else if self.is("[") {
                self.pos += 1;
                let p = self.expression()?;
                self.expect("]")?;
                e = Expr::Member {
                    obj: Box::new(e),
                    prop: Box::new(p),
                    computed: true,
                    optional: false,
                };
            } else if self.is("(") {
                let args = self.args()?;
                e = Expr::Call {
                    callee: Box::new(e),
                    args,
                    optional: false,
                };
            } else if let Tok::Template(strs, exprs, raws) = self.peek().clone() {
                self.pos += 1;
                let mut parsed = Vec::new();
                for src in exprs {
                    let mut p = Parser::new(&src)?;
                    p.depth = self.depth;
                    let x = p.expression()?;
                    if !p.at_eof() {
                        return Err("bad template expression".into());
                    }
                    parsed.push(x);
                }
                e = Expr::TaggedTemplate {
                    tag: Box::new(e),
                    cooked: strs.into_iter().map(Rc::from).collect(),
                    raw: raws.into_iter().map(Rc::from).collect(),
                    exprs: parsed,
                };
            } else {
                return Ok(e);
            }
        }
    }

    fn template(&mut self, strs: Vec<String>, exprs: Vec<String>) -> P<Expr> {
        let mut parsed = Vec::new();
        for src in exprs {
            let mut p = Parser::new(&src)?;
            p.depth = self.depth;
            let e = p.expression()?;
            if !p.at_eof() {
                return Err("bad template expression".into());
            }
            parsed.push(e);
        }
        Ok(Expr::Template(
            strs.into_iter().map(Rc::from).collect(),
            parsed,
        ))
    }

    fn primary(&mut self) -> P<Expr> {
        match self.next() {
            Tok::Num(n) => Ok(Expr::Num(n)),
            Tok::BigInt(s) => Ok(Expr::BigInt(Rc::new(
                super::bigint::BigInt::parse(&s, 10).unwrap_or_default(),
            ))),
            Tok::Str(s) => Ok(Expr::Str(s.into())),
            Tok::Template(s, e, _) => self.template(s, e),
            Tok::Regex(b, f) => Ok(Expr::Regex(b.into(), f.into())),
            Tok::Punct("(") => {
                let e = self.expression()?;
                self.expect(")")?;
                Ok(e)
            }
            Tok::Punct("[") => {
                let mut items = Vec::new();
                while !self.is("]") {
                    if self.is(",") {
                        self.pos += 1;
                        items.push(ArrayItem::Hole);
                        continue;
                    }
                    if self.eat("...") {
                        items.push(ArrayItem::Spread(self.assignment()?));
                    } else {
                        items.push(ArrayItem::Item(self.assignment()?));
                    }
                    if !self.eat(",") {
                        break;
                    }
                }
                self.expect("]")?;
                Ok(Expr::Array(items))
            }
            Tok::Punct("{") => self.object_literal(),
            Tok::Ident(id) => match id.as_str() {
                "true" => Ok(Expr::Bool(true)),
                "false" => Ok(Expr::Bool(false)),
                "null" => Ok(Expr::Null),
                "undefined" => Ok(Expr::Undefined),
                "this" => Ok(Expr::This),
                "function" => {
                    self.pos -= 1;
                    Ok(Expr::Func(self.function(false)?))
                }
                "async" if self.is_kw("function") => Ok(Expr::Func(self.function(true)?)),
                "class" => {
                    self.pos -= 1;
                    Ok(Expr::Class(self.class_def()?))
                }
                "import" if self.is("(") => {
                    self.pos += 1;
                    let spec = self.assignment()?;
                    // `import(spec, options)`: the options (import attributes) are read and ignored
                    if self.eat(",") && !self.is(")") {
                        self.assignment()?;
                        self.eat(",");
                    }
                    self.expect(")")?;
                    Ok(Expr::ImportCall(Box::new(spec)))
                }
                "import" if self.is(".") => {
                    self.pos += 1;
                    match self.ident()?.as_ref() {
                        "meta" => Ok(Expr::ImportMeta),
                        other => Err(format!("{SYNTAX_ERROR}unexpected `import.{other}`")),
                    }
                }
                "super" => {
                    if self.is("(") {
                        let args = self.args()?;
                        Ok(Expr::SuperCall(args))
                    } else if self.eat(".") {
                        let n = self.ident()?;
                        Ok(Expr::SuperMember {
                            prop: Box::new(Expr::Str(n)),
                            computed: false,
                        })
                    } else if self.eat("[") {
                        let p = self.expression()?;
                        self.expect("]")?;
                        Ok(Expr::SuperMember {
                            prop: Box::new(p),
                            computed: true,
                        })
                    } else {
                        Err("`super` keyword unexpected here".into())
                    }
                }
                _ => Ok(Expr::Ident(id.into())),
            },
            other => Err(format!("unexpected token {other:?}")),
        }
    }

    /// A method's parameter list and body, as a function definition. `first` is the token the method's source starts at
    /// (its name or modifier); the source kept is `function <params and body>` so the method can be re-parsed alone.
    fn method_def(
        &mut self,
        first: usize,
        is_async: bool,
        generator: bool,
        no_ctor: bool,
    ) -> P<Rc<FuncDef>> {
        let (params, rest) = self.params()?;
        let was_gen = std::mem::replace(&mut self.in_gen, generator);
        let block = self.strict_block();
        self.in_gen = was_gen;
        let (stmts, strict) = block?;
        let body = Body::Block(stmts);
        let text = self.source_from(first);
        let (script, span) = self.func_origin(first);
        let prefix = match (is_async, generator) {
            (true, true) => "async function* ",
            (true, false) => "async function ",
            (false, true) => "function* ",
            (false, false) => "function ",
        };
        // the source from the key on, minus the key itself, would not parse alone: keep params and body
        let body_src = match text.find('(') {
            Some(at) => text[at..].to_string(),
            None => text.to_string(),
        };
        Ok(Rc::new(FuncDef {
            name: None,
            params,
            rest,
            body,
            arrow: false,
            generator,
            is_async,
            no_ctor,
            source: format!("{prefix}{body_src}").into(),
            strict,
            script,
            span,
        }))
    }

    /// Is the identifier at the cursor a modifier (`get`, `set`, `static`, `async`) rather than a member's name? It is a
    /// name when what follows ends the member or starts its parameters or value.
    fn is_modifier(&self, kw: &str) -> bool {
        self.is_kw(kw)
            && !matches!(
                self.peek_at(1),
                Tok::Punct("," | ":" | "}" | "(" | "=" | ";")
            )
    }

    fn object_literal(&mut self) -> P<Expr> {
        let mut props = Vec::new();
        while !self.is("}") {
            if self.eat("...") {
                props.push(PropDef::Spread(self.assignment()?));
            } else {
                let first = self.pos;
                let mut is_async = false;
                let mut accessor: Option<&str> = None;
                if self.is_modifier("async") && !self.toks[self.pos + 1].nl_before {
                    self.pos += 1;
                    is_async = true;
                } else if self.is_modifier("get") {
                    self.pos += 1;
                    accessor = Some("get");
                } else if self.is_modifier("set") {
                    self.pos += 1;
                    accessor = Some("set");
                }
                let generator = self.eat("*");
                let shorthand = match (self.peek().clone(), self.peek_at(1)) {
                    (Tok::Ident(n), Tok::Punct("," | "}" | "=")) => Some(n),
                    _ => None,
                };
                let key = self.prop_key()?;
                if let Some(kind) = accessor {
                    let def = self.method_def(first, false, false, true)?;
                    let (get, set) = if kind == "get" {
                        (Some(def), None)
                    } else {
                        (None, Some(def))
                    };
                    props.push(PropDef::Accessor { key, get, set });
                } else if self.eat(":") {
                    props.push(PropDef::KeyValue(key, self.assignment()?));
                } else if self.is("(") {
                    let def = self.method_def(first, is_async, generator, true)?;
                    props.push(PropDef::KeyValue(key, Expr::Func(def)));
                } else if let Some(n) = shorthand {
                    // `{ a = 1 }` (a destructuring default) is read by the pattern parser, not here
                    props.push(PropDef::KeyValue(key, Expr::Ident(n.into())));
                } else {
                    return Err("bad object literal".into());
                }
            }
            if !self.eat(",") {
                break;
            }
        }
        self.expect("}")?;
        Ok(Expr::Object(props))
    }

    /// `class Name extends Parent { members }` — the cursor is on `class`.
    /// A class is strict code throughout.
    fn class_def(&mut self) -> P<Rc<ClassDef>> {
        let saved = self.strict;
        self.strict = true;
        let parsed = self.class_def_body();
        self.strict = saved;
        parsed
    }

    fn class_def_body(&mut self) -> P<Rc<ClassDef>> {
        let first = self.pos;
        self.pos += 1;
        let name = match self.peek().clone() {
            Tok::Ident(n) if n != "extends" => {
                self.pos += 1;
                Some(Rc::from(n.as_str()))
            }
            _ => None,
        };
        let parent = if self.eat_kw("extends") {
            Some(self.call_member()?)
        } else {
            None
        };
        self.expect("{")?;
        let mut ctor = None;
        let mut members = Vec::new();
        while !self.is("}") {
            if self.eat(";") {
                continue;
            }
            let first = self.pos;
            let mut is_static = false;
            if self.is_modifier("static") {
                self.pos += 1;
                is_static = true;
                if self.is("{") {
                    let body = self.block()?;
                    members.push(ClassMember {
                        key: PropKey::Name(Rc::from("")),
                        is_static: true,
                        kind: MemberKind::StaticBlock(body),
                    });
                    continue;
                }
            }
            let member_first = self.pos;
            let mut is_async = false;
            let mut accessor: Option<&str> = None;
            if self.is_modifier("async") && !self.toks[self.pos + 1].nl_before {
                self.pos += 1;
                is_async = true;
            } else if self.is_modifier("get") {
                self.pos += 1;
                accessor = Some("get");
            } else if self.is_modifier("set") {
                self.pos += 1;
                accessor = Some("set");
            }
            let generator = self.eat("*");
            let key = self.prop_key()?;
            let _ = first;
            if self.is("(") {
                let is_ctor =
                    !is_static && matches!(&key, PropKey::Name(n) if &**n == "constructor");
                let def = self.method_def(member_first, is_async, generator, !is_ctor)?;
                if is_ctor {
                    ctor = Some(def);
                    continue;
                }
                members.push(ClassMember {
                    key,
                    is_static,
                    kind: match accessor {
                        Some("get") => MemberKind::Getter(def),
                        Some(_) => MemberKind::Setter(def),
                        None => MemberKind::Method(def),
                    },
                });
            } else {
                // a field: `name = value;`
                let init = if self.eat("=") {
                    Some(self.assignment()?)
                } else {
                    None
                };
                self.semicolon()?;
                members.push(ClassMember {
                    key,
                    is_static,
                    kind: MemberKind::Field(init),
                });
            }
        }
        self.expect("}")?;
        let source = self.source_from(first);
        Ok(Rc::new(ClassDef {
            source,
            name,
            parent,
            ctor,
            members,
        }))
    }
}

fn expr_to_pat(e: Expr) -> P<Pat> {
    match e {
        Expr::Ident(n) => Ok(Pat::Ident(n)),
        m @ Expr::Member { .. } => Ok(Pat::Target(m)),
        // destructuring assignment: `[a, b] = ...` and `({ a, b: c.d } = ...)`, with `x = default` elements
        Expr::Array(items) => {
            let mut elems = Vec::new();
            let mut rest = None;
            for item in items {
                match item {
                    ArrayItem::Hole => elems.push(None),
                    ArrayItem::Item(e) => elems.push(Some(expr_to_elem(e)?)),
                    ArrayItem::Spread(e) => rest = Some(Box::new(expr_to_pat(e)?)),
                }
            }
            Ok(Pat::Array(elems, rest))
        }
        Expr::Object(props) => {
            let mut out = Vec::new();
            let mut rest = None;
            for prop in props {
                match prop {
                    PropDef::KeyValue(key, value) => {
                        let (pat, default) = expr_to_elem(value)?;
                        out.push(ObjPatProp { key, pat, default });
                    }
                    PropDef::Spread(Expr::Ident(n)) => rest = Some(n),
                    _ => return Err("unsupported assignment target".into()),
                }
            }
            Ok(Pat::Object(out, rest))
        }
        _ => Err("unsupported assignment target".into()),
    }
}

/// An element of a destructuring assignment: a target, or a target with a default (`x = 1`).
fn expr_to_elem(e: Expr) -> P<(Pat, Option<Expr>)> {
    match e {
        Expr::Assign {
            op: "=",
            target,
            value,
        } => Ok((*target, Some(*value))),
        other => Ok((expr_to_pat(other)?, None)),
    }
}

/// `import` and `export` declarations (module code only).
impl Parser {
    fn module_specifier(&mut self) -> P<Rc<str>> {
        match self.next() {
            Tok::Str(s) => {
                let s: Rc<str> = s.into();
                if let Some(m) = self.module.as_mut() {
                    if !m.requests.contains(&s) {
                        m.requests.push(s.clone());
                    }
                }
                Ok(s)
            }
            other => Err(format!(
                "{SYNTAX_ERROR}expected a module specifier string, found {other:?}"
            )),
        }
    }

    /// A name in `{ a as b }`: an identifier or a string.
    fn module_name(&mut self) -> P<Rc<str>> {
        match self.next() {
            Tok::Ident(s) | Tok::Str(s) => Ok(s.into()),
            other => Err(format!("{SYNTAX_ERROR}expected a name, found {other:?}")),
        }
    }

    fn import_declaration(&mut self) -> P<()> {
        // `import "spec";`
        if matches!(self.peek(), Tok::Str(_)) {
            self.module_specifier()?;
            return self.semicolon();
        }
        let mut bindings: Vec<(Rc<str>, ImportKind)> = Vec::new();
        if let Tok::Ident(local) = self.peek().clone() {
            if local != "from" || !matches!(self.peek_at(1), Tok::Str(_)) {
                self.pos += 1;
                bindings.push((local.into(), ImportKind::Named("default".into())));
                self.eat(",");
            }
        }
        if self.eat("*") {
            if !self.eat_kw("as") {
                return Err(format!("{SYNTAX_ERROR}expected `as` after `import *`"));
            }
            bindings.push((self.ident()?, ImportKind::Namespace));
        } else if self.eat("{") {
            while !self.is("}") {
                let imported = self.module_name()?;
                let local = if self.eat_kw("as") {
                    self.ident()?
                } else {
                    imported.clone()
                };
                bindings.push((local, ImportKind::Named(imported)));
                if !self.eat(",") {
                    break;
                }
            }
            self.expect("}")?;
        }
        if !self.eat_kw("from") {
            return Err(format!("{SYNTAX_ERROR}expected `from` in the import"));
        }
        let spec = self.module_specifier()?;
        // import attributes (`with { type: "json" }`) are not supported: reject rather than ignore
        self.semicolon()?;
        if let Some(m) = self.module.as_mut() {
            for (local, kind) in bindings {
                m.imports.push(ImportBinding {
                    spec: spec.clone(),
                    local,
                    kind,
                });
            }
        }
        Ok(())
    }

    fn export_entry(&mut self, e: ExportEntry) {
        if let Some(m) = self.module.as_mut() {
            m.exports.push(e);
        }
    }

    fn export_declaration(&mut self) -> P<Stmt> {
        if self.eat_kw("default") {
            return self.export_default();
        }
        if self.eat("*") {
            let as_name = if self.eat_kw("as") {
                Some(self.module_name()?)
            } else {
                None
            };
            if !self.eat_kw("from") {
                return Err(format!("{SYNTAX_ERROR}expected `from` in the export"));
            }
            let spec = self.module_specifier()?;
            self.semicolon()?;
            self.export_entry(match as_name {
                Some(exported) => ExportEntry::From {
                    exported,
                    spec,
                    imported: "*".into(),
                },
                None => ExportEntry::All { spec },
            });
            return Ok(Stmt::Empty);
        }
        if self.eat("{") {
            let mut names: Vec<(Rc<str>, Rc<str>)> = Vec::new();
            while !self.is("}") {
                let local = self.module_name()?;
                let exported = if self.eat_kw("as") {
                    self.module_name()?
                } else {
                    local.clone()
                };
                names.push((local, exported));
                if !self.eat(",") {
                    break;
                }
            }
            self.expect("}")?;
            if self.eat_kw("from") {
                let spec = self.module_specifier()?;
                for (imported, exported) in names {
                    self.export_entry(ExportEntry::From {
                        exported,
                        spec: spec.clone(),
                        imported,
                    });
                }
            } else {
                for (local, exported) in names {
                    self.export_entry(ExportEntry::Local { exported, local });
                }
            }
            self.semicolon()?;
            return Ok(Stmt::Empty);
        }
        // `export <declaration>`: keep the declaration, export what it declares
        let stmt = self.statement()?;
        let mut names: Vec<Rc<str>> = Vec::new();
        let mut inner = &stmt;
        while let Stmt::At(_, _, s) = inner {
            inner = s;
        }
        match inner {
            Stmt::Var(decls, _) => {
                for (pat, _) in decls {
                    pat_binding_names(pat, &mut names);
                }
            }
            Stmt::FuncDecl(n, _) | Stmt::ClassDecl(n, _) => names.push(n.clone()),
            _ => return Err(format!("{SYNTAX_ERROR}unexpected token after `export`")),
        }
        for n in names {
            self.export_entry(ExportEntry::Local {
                exported: n.clone(),
                local: n,
            });
        }
        Ok(stmt)
    }

    fn export_default(&mut self) -> P<Stmt> {
        // a named function or class declaration is exported under its own name
        let named_decl = match self.peek() {
            Tok::Ident(k) if k == "function" => {
                matches!(self.peek_at(1), Tok::Ident(_))
                    || (matches!(self.peek_at(1), Tok::Punct("*"))
                        && matches!(self.peek_at(2), Tok::Ident(_)))
            }
            Tok::Ident(k) if k == "async" => {
                matches!(self.peek_at(1), Tok::Ident(f) if f == "function")
                    && (matches!(self.peek_at(2), Tok::Ident(_))
                        || (matches!(self.peek_at(2), Tok::Punct("*"))
                            && matches!(self.peek_at(3), Tok::Ident(_))))
            }
            Tok::Ident(k) if k == "class" => {
                matches!(self.peek_at(1), Tok::Ident(n) if n != "extends")
            }
            _ => false,
        };
        if named_decl {
            let stmt = self.statement()?;
            let mut inner = &stmt;
            while let Stmt::At(_, _, s) = inner {
                inner = s;
            }
            let name = match inner {
                Stmt::FuncDecl(n, _) | Stmt::ClassDecl(n, _) => n.clone(),
                _ => return Err(format!("{SYNTAX_ERROR}bad `export default` declaration")),
            };
            self.export_entry(ExportEntry::Local {
                exported: "default".into(),
                local: name,
            });
            return Ok(stmt);
        }
        // anything else is an expression (an anonymous function or class included) bound to `*default*`
        let e = self.assignment()?;
        self.semicolon()?;
        self.export_entry(ExportEntry::Local {
            exported: "default".into(),
            local: "*default*".into(),
        });
        Ok(Stmt::Var(
            vec![(Pat::Ident("*default*".into()), Some(e))],
            false,
        ))
    }
}

fn pat_binding_names(p: &Pat, out: &mut Vec<Rc<str>>) {
    match p {
        Pat::Ident(n) => out.push(n.clone()),
        Pat::Object(props, rest) => {
            for prop in props {
                pat_binding_names(&prop.pat, out);
            }
            if let Some(r) = rest {
                out.push(r.clone());
            }
        }
        Pat::Array(items, rest) => {
            for (pat, _) in items.iter().flatten() {
                pat_binding_names(pat, out);
            }
            if let Some(r) = rest {
                pat_binding_names(r, out);
            }
        }
        Pat::Target(_) => {}
    }
}
