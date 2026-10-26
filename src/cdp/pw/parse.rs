//! Recursive-descent parser for the interpreted JavaScript subset.

use super::lex::{tokenize, Tok, Token};
use super::value::*;
use std::rc::Rc;

pub(super) struct Parser {
    toks: Vec<Token>,
    /// The source characters the tokens' offsets index into.
    src: Vec<char>,
    pos: usize,
    depth: usize,
}

type P<T> = Result<T, String>;

const MAX_DEPTH: usize = 200;

pub(super) fn parse_program(src: &str) -> P<Vec<Stmt>> {
    let mut p = Parser::new(src)?;
    let mut out = Vec::new();
    while !p.at_eof() {
        out.push(p.statement()?);
    }
    Ok(out)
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
        Ok(Parser {
            toks: tokenize(src)?,
            src: src.chars().collect(),
            pos: 0,
            depth: 0,
        })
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

    fn expect(&mut self, p: &str) -> P<()> {
        if self.eat(p) {
            Ok(())
        } else {
            Err(format!("expected `{p}`, found {:?}", self.peek()))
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
        if self.depth > MAX_DEPTH {
            return Err("expression nests too deeply".into());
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
            Err(format!("expected `;`, found {:?}", self.peek()))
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
        let r = self.statement_inner();
        self.leave();
        r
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
        match kw.as_str() {
            "var" | "let" | "const" if !matches!(self.peek_at(1), Tok::Punct("=" | "." | "(")) => {
                self.pos += 1;
                let d = self.var_decls()?;
                self.semicolon()?;
                Ok(Stmt::Var(d))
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
            "break" => {
                self.pos += 1;
                self.semicolon()?;
                Ok(Stmt::Break)
            }
            "continue" => {
                self.pos += 1;
                self.semicolon()?;
                Ok(Stmt::Continue)
            }
            "throw" => {
                self.pos += 1;
                let e = self.expression()?;
                self.semicolon()?;
                Ok(Stmt::Throw(e))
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
        self.expect("(")?;
        let mut init: Option<Box<Stmt>> = None;
        if !self.is(";") {
            if self.is_kw("var") || self.is_kw("let") || self.is_kw("const") {
                self.pos += 1;
                let pat = self.pattern()?;
                if self.is_kw("of") || self.is_kw("in") {
                    let is_in = self.is_kw("in");
                    self.pos += 1;
                    let iter = self.expression()?;
                    self.expect(")")?;
                    let body = Box::new(self.statement()?);
                    return Ok(Stmt::ForOf {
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
                init = Some(Box::new(Stmt::Var(decls)));
            } else {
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
        let body = Body::Block(self.block()?);
        let source = self.source_from(first);
        Ok(Rc::new(FuncDef {
            name,
            params,
            rest,
            body,
            arrow: false,
            generator,
            is_async,
            source,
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
        let body = if self.is("{") {
            Body::Block(self.block()?)
        } else {
            Body::Expr(self.assignment()?)
        };
        let is_async = matches!(&self.toks[first].tok, Tok::Ident(k) if k == "async");
        let source = self.source_from(first);
        Ok(Expr::Func(Rc::new(FuncDef {
            name: None,
            params,
            rest,
            body,
            arrow: true,
            generator: false,
            is_async,
            source,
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
            let rhs = self.binary(if right { prec } else { prec + 1 })?;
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
                    if !matches!(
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
                return Err("new.target is not supported".into());
            }
            let mut callee = self.primary()?;
            loop {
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
        loop {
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
            } else if let Tok::Template(strs, exprs) = self.peek().clone() {
                // tagged templates are not supported
                let _ = (strs, exprs);
                return Err("tagged template literals are not supported".into());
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
            Tok::Str(s) => Ok(Expr::Str(s.into())),
            Tok::Template(s, e) => self.template(s, e),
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
                "class" => Err("classes are not supported".into()),
                _ => Ok(Expr::Ident(id.into())),
            },
            other => Err(format!("unexpected token {other:?}")),
        }
    }

    fn object_literal(&mut self) -> P<Expr> {
        let mut props = Vec::new();
        while !self.is("}") {
            if self.eat("...") {
                props.push(PropDef::Spread(self.assignment()?));
            } else {
                // getters/setters and method shorthand
                if (self.is_kw("get") || self.is_kw("set") || self.is_kw("async"))
                    && !matches!(self.peek_at(1), Tok::Punct("," | ":" | "}" | "("))
                {
                    return Err("accessor properties are not supported".into());
                }
                let shorthand = match (self.peek().clone(), self.peek_at(1)) {
                    (Tok::Ident(n), Tok::Punct("," | "}")) => Some(n),
                    _ => None,
                };
                let key = self.prop_key()?;
                if self.eat(":") {
                    props.push(PropDef::KeyValue(key, self.assignment()?));
                } else if self.is("(") {
                    // a method's source is its parameter list and body, as a function expression
                    let first = self.pos;
                    let (params, rest) = self.params()?;
                    let body = Body::Block(self.block()?);
                    let source: Rc<str> = format!("function {}", self.source_from(first)).into();
                    // methods do not bind their own name inside the body
                    let name = None;
                    props.push(PropDef::KeyValue(
                        key,
                        Expr::Func(Rc::new(FuncDef {
                            name,
                            params,
                            rest,
                            body,
                            arrow: false,
                            generator: false,
                            is_async: false,
                            source,
                        })),
                    ));
                } else if let Some(n) = shorthand {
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
}

fn expr_to_pat(e: Expr) -> P<Pat> {
    match e {
        Expr::Ident(n) => Ok(Pat::Ident(n)),
        m @ Expr::Member { .. } => Ok(Pat::Target(m)),
        _ => Err("unsupported assignment target".into()),
    }
}
