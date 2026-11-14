use super::*;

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

pub(super) fn is_js_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_' || c == b'$'
}

pub(super) fn is_js_ident_continue(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'$'
}

/// Single-byte punctuation/operators with no lookahead.
pub(super) fn single_byte_token(c: u8) -> Option<Token> {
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
pub(super) fn push_scalar(out: &mut Vec<u8>, value: u32) {
    match char::from_u32(value) {
        Some(c) => {
            let mut buf = [0u8; 4];
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        }
        None => push_replacement(out),
    }
}

/// Append U+FFFD, the replacement character for input that decodes to no scalar.
pub(super) fn push_replacement(out: &mut Vec<u8>) {
    out.extend_from_slice("\u{fffd}".as_bytes());
}

pub(super) struct Lexer<'a> {
    src: &'a [u8],
    pos: usize,
}

impl<'a> Lexer<'a> {
    pub(super) fn new(src: &'a str) -> Self {
        Self {
            src: src.as_bytes(),
            pos: 0,
        }
    }

    pub(super) fn peek(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    pub(super) fn bump(&mut self) {
        if self.pos < self.src.len() {
            self.pos += 1;
        }
    }

    pub(super) fn skip_whitespace(&mut self) {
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

    pub(super) fn scan_number(&mut self, first: u8) -> i64 {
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
    pub(super) fn scan_string(&mut self, q: u8) -> String {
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
    pub(super) fn scan_escape(&mut self, out: &mut Vec<u8>) -> bool {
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
    pub(super) fn hex(&mut self, n: usize) -> Option<u8> {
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
    pub(super) fn scan_unicode_escape(&mut self, out: &mut Vec<u8>) {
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
    pub(super) fn hex4(&mut self) -> Option<u32> {
        let mut v: u32 = 0;
        for _ in 0..4 {
            let d = self.peek().and_then(|c| (c as char).to_digit(16))?;
            v = v * 16 + d;
            self.bump();
        }
        Some(v)
    }

    pub(super) fn scan_ident(&mut self) -> String {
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

    pub(super) fn next_token(&mut self) -> Token {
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
