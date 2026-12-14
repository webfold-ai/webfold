use super::*;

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

pub(super) struct Parser<'a> {
    lexer: Lexer<'a>,
    pub(super) tok: Token,
    pub(super) error: Option<String>,
}

impl<'a> Parser<'a> {
    pub(super) fn new(src: &'a str) -> Self {
        let mut p = Self {
            lexer: Lexer::new(src),
            tok: Token::Eof,
            error: None,
        };
        p.advance();
        p
    }

    pub(super) fn advance(&mut self) {
        self.tok = self.lexer.next_token();
    }

    pub(super) fn expect(&mut self, expected: &Token) -> Result<(), String> {
        if std::mem::discriminant(&self.tok) == std::mem::discriminant(expected) {
            self.advance();
            Ok(())
        } else {
            let error = format!("expected {:?}, got {:?}", expected, self.tok);
            self.error.get_or_insert_with(|| error.clone());
            Err(error)
        }
    }

    pub(super) fn eat(&mut self, expected: &Token) -> bool {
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
    pub(super) fn parse_left_assoc(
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

    pub(super) fn peek_keyword(&self, kw: &str) -> bool {
        matches!(&self.tok, Token::Keyword(k) if k == kw)
    }

    pub(super) fn parse_program(&mut self) -> Vec<JsStmt> {
        let mut stmts = Vec::new();
        while !matches!(self.tok, Token::Eof | Token::CloseBrace) {
            stmts.push(self.parse_stmt());
        }
        stmts
    }

    /// Parse an arrow body: a `{ … }` statement block (so inner `const`/`return` work) or a
    /// bare expression. This is the fix that lets block-bodied arrows (Playwright's
    /// InjectedScript) reduce instead of misparsing the block as an object literal.
    pub(super) fn parse_arrow_body(&mut self) -> JsExpr {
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
    pub(super) fn parse_destructure(&mut self) -> String {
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

    pub(super) fn parse_stmt(&mut self) -> JsStmt {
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

    pub(super) fn parse_var_stmt(&mut self) -> JsStmt {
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

    pub(super) fn parse_if_stmt(&mut self) -> JsStmt {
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

    pub(super) fn parse_for_stmt(&mut self) -> JsStmt {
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

    pub(super) fn parse_while_stmt(&mut self) -> JsStmt {
        self.advance(); // while
        self.expect(&Token::OpenParen).ok();
        let test = self.parse_expr();
        self.expect(&Token::CloseParen).ok();
        let body = Box::new(self.parse_stmt());
        JsStmt::While { test, body }
    }

    // ── Expression parsing (precedence climbing) ──

    pub(super) fn parse_expr(&mut self) -> JsExpr {
        self.parse_assignment()
    }

    pub(super) fn parse_assignment(&mut self) -> JsExpr {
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

    pub(super) fn parse_ternary(&mut self) -> JsExpr {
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

    pub(super) fn parse_or(&mut self) -> JsExpr {
        self.parse_left_assoc(&[(Token::OrOr, BinOp::Or)], Self::parse_and)
    }

    pub(super) fn parse_and(&mut self) -> JsExpr {
        self.parse_left_assoc(&[(Token::AndAnd, BinOp::And)], Self::parse_equality)
    }

    pub(super) fn parse_equality(&mut self) -> JsExpr {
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

    pub(super) fn parse_relational(&mut self) -> JsExpr {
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

    pub(super) fn parse_additive(&mut self) -> JsExpr {
        self.parse_left_assoc(
            &[(Token::Plus, BinOp::Add), (Token::Minus, BinOp::Sub)],
            Self::parse_multiplicative,
        )
    }

    pub(super) fn parse_multiplicative(&mut self) -> JsExpr {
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

    pub(super) fn parse_unary(&mut self) -> JsExpr {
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

    pub(super) fn parse_postfix(&mut self) -> JsExpr {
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

    pub(super) fn parse_primary(&mut self) -> JsExpr {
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

    pub(super) fn parse_function(&mut self) -> JsExpr {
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
