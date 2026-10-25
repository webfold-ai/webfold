//! A reader for the JavaScript *literal* subset that SSR frameworks serialise state with (Solid's
//! seroval output): objects with bare or quoted keys, arrays, strings, numbers, `!0`/`!1`,
//! `null`/`undefined`/`void 0`, parentheses, and the `$R[n]=value` / `$R[n]` cross-reference
//! pair. Nothing is evaluated: a function, a `new`, a call or any identifier outside that list
//! makes the whole expression unreadable (`None`), never a guess.

use serde_json::{Map, Value};

const MAX_DEPTH: usize = 64;
const MAX_REFS: usize = 100_000;

pub(super) struct Parser<'a> {
    s: &'a [u8],
    at: usize,
    refs: Vec<Option<Value>>,
    steps: usize,
}

impl<'a> Parser<'a> {
    pub(super) fn new(text: &'a str) -> Self {
        Self {
            s: text.as_bytes(),
            at: 0,
            refs: Vec::new(),
            steps: 0,
        }
    }

    /// Parse one expression starting at byte `at`; `None` if it is not within the subset.
    pub(super) fn expression_at(&mut self, at: usize) -> Option<Value> {
        self.at = at;
        self.value(0)
    }

    fn ws(&mut self) {
        while self.s.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    fn eat(&mut self, c: u8) -> bool {
        self.ws();
        if self.s.get(self.at) == Some(&c) {
            self.at += 1;
            true
        } else {
            false
        }
    }

    fn word(&mut self) -> &'a str {
        let start = self.at;
        while self
            .s
            .get(self.at)
            .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$'))
        {
            self.at += 1;
        }
        std::str::from_utf8(&self.s[start..self.at]).unwrap_or("")
    }

    fn value(&mut self, depth: usize) -> Option<Value> {
        self.steps += 1;
        if depth > MAX_DEPTH || self.steps > 2_000_000 {
            return None;
        }
        self.ws();
        match *self.s.get(self.at)? {
            b'(' => {
                self.at += 1;
                let v = self.value(depth + 1)?;
                self.eat(b')').then_some(v)
            }
            b'{' => self.object(depth),
            b'[' => self.array(depth),
            b'"' | b'\'' => self.string().map(Value::String),
            b'!' => {
                self.at += 1;
                match self.s.get(self.at)? {
                    b'0' => {
                        self.at += 1;
                        Some(Value::Bool(true))
                    }
                    b'1' => {
                        self.at += 1;
                        Some(Value::Bool(false))
                    }
                    _ => None,
                }
            }
            b'-' | b'0'..=b'9' => self.number(),
            _ => self.identifier(depth),
        }
    }

    fn number(&mut self) -> Option<Value> {
        let start = self.at;
        if self.s.get(self.at) == Some(&b'-') {
            self.at += 1;
        }
        while self
            .s
            .get(self.at)
            .is_some_and(|c| c.is_ascii_digit() || matches!(c, b'.' | b'e' | b'E' | b'+' | b'-'))
        {
            self.at += 1;
        }
        let text = std::str::from_utf8(&self.s[start..self.at]).ok()?;
        serde_json::from_str::<Value>(text)
            .ok()
            .filter(Value::is_number)
    }

    fn identifier(&mut self, depth: usize) -> Option<Value> {
        let w = self.word();
        match w {
            "true" => Some(Value::Bool(true)),
            "false" => Some(Value::Bool(false)),
            "null" | "undefined" => Some(Value::Null),
            "void" => {
                self.ws();
                (self.word() == "0").then_some(Value::Null)
            }
            "$R" => {
                if !self.eat(b'[') {
                    return None;
                }
                let start = self.at;
                while self.s.get(self.at).is_some_and(u8::is_ascii_digit) {
                    self.at += 1;
                }
                let index: usize = std::str::from_utf8(&self.s[start..self.at])
                    .ok()?
                    .parse()
                    .ok()?;
                if index >= MAX_REFS || !self.eat(b']') {
                    return None;
                }
                self.ws();
                // `$R[n]=expr` defines; a bare `$R[n]` reads back
                if self.s.get(self.at) == Some(&b'=') && self.s.get(self.at + 1) != Some(&b'=') {
                    self.at += 1;
                    let v = self.value(depth + 1)?;
                    if self.refs.len() <= index {
                        self.refs.resize(index + 1, None);
                    }
                    self.refs[index] = Some(v.clone());
                    Some(v)
                } else {
                    self.refs.get(index).cloned().flatten()
                }
            }
            _ => None,
        }
    }

    fn string(&mut self) -> Option<String> {
        let quote = *self.s.get(self.at)?;
        self.at += 1;
        let mut out = Vec::new();
        loop {
            let c = *self.s.get(self.at)?;
            self.at += 1;
            if c == quote {
                return String::from_utf8(out).ok();
            }
            if c != b'\\' {
                out.push(c);
                continue;
            }
            let e = *self.s.get(self.at)?;
            self.at += 1;
            match e {
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b't' => out.push(b'\t'),
                b'b' => out.push(8),
                b'f' => out.push(12),
                b'0' => out.push(0),
                b'x' | b'u' => {
                    let digits = if e == b'x' { 2 } else { 4 };
                    let hex = std::str::from_utf8(self.s.get(self.at..self.at + digits)?).ok()?;
                    let mut code = u32::from_str_radix(hex, 16).ok()?;
                    self.at += digits;
                    // a UTF-16 surrogate pair is written as two \u escapes
                    if (0xD800..0xDC00).contains(&code)
                        && self.s.get(self.at..self.at + 2) == Some(b"\\u")
                    {
                        let low =
                            std::str::from_utf8(self.s.get(self.at + 2..self.at + 6)?).ok()?;
                        let low = u32::from_str_radix(low, 16).ok()?;
                        if (0xDC00..0xE000).contains(&low) {
                            code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                            self.at += 6;
                        }
                    }
                    let ch = char::from_u32(code).unwrap_or('\u{FFFD}');
                    let mut buf = [0u8; 4];
                    out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                }
                other => out.push(other),
            }
        }
    }

    fn array(&mut self, depth: usize) -> Option<Value> {
        self.at += 1;
        let mut items = Vec::new();
        loop {
            if self.eat(b']') {
                return Some(Value::Array(items));
            }
            items.push(self.value(depth + 1)?);
            if !self.eat(b',') && !self.eat_peek(b']') {
                return None;
            }
        }
    }

    fn eat_peek(&mut self, c: u8) -> bool {
        self.ws();
        self.s.get(self.at) == Some(&c)
    }

    fn object(&mut self, depth: usize) -> Option<Value> {
        self.at += 1;
        let mut map = Map::new();
        loop {
            if self.eat(b'}') {
                return Some(Value::Object(map));
            }
            self.ws();
            let key = match self.s.get(self.at)? {
                b'"' | b'\'' => self.string()?,
                _ => {
                    let w = self.word();
                    if w.is_empty() {
                        return None;
                    }
                    w.to_string()
                }
            };
            if !self.eat(b':') {
                return None;
            }
            map.insert(key, self.value(depth + 1)?);
            if !self.eat(b',') && !self.eat_peek(b'}') {
                return None;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(s: &str) -> Option<Value> {
        Parser::new(s).expression_at(0)
    }

    #[test]
    fn reads_the_literal_subset_seroval_emits() {
        assert_eq!(
            parse(r#"{a:1,"b-c":"x\ny",d:[!0,!1,null,void 0,-2.5e1],e:{}}"#),
            Some(json!({"a":1,"b-c":"x\ny","d":[true,false,null,null,-25.0],"e":{}}))
        );
        assert_eq!(
            parse(
                r#"($R[3]={frontmatter:$R[4]={title:"Overview",tags:$R[5]=["a","b"]},again:$R[5]})"#
            ),
            Some(json!({"frontmatter":{"title":"Overview","tags":["a","b"]},"again":["a","b"]}))
        );
        assert_eq!(parse(r#""é😀\x41""#), Some(json!("é😀A")));
        assert_eq!(parse("[1,2,]"), Some(json!([1, 2])));
    }

    #[test]
    fn anything_that_would_need_evaluation_is_refused() {
        for bad in [
            "()=>{return 1}",
            "new Promise((r,t)=>{})",
            "f(1)",
            "{a:b}",
            "{a:1 b:2}",
            "$R[1]",
            "[1,2",
            r#""unterminated"#,
            "{a:$R[1]=()=>{}}",
            "!2",
            "",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn depth_and_reference_bounds_hold() {
        let deep = format!("{}1{}", "[".repeat(200), "]".repeat(200));
        assert_eq!(parse(&deep), None);
        assert_eq!(parse("$R[999999999]=1"), None);
    }
}
