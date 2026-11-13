//! A backtracking regular-expression engine with JavaScript semantics: lookahead and lookbehind, backreferences, named
//! groups, lazy quantifiers, the `i`, `m`, `s`, `u` and `y` flags. Positions are character offsets.

use std::collections::HashMap;

#[derive(Debug, Clone)]
enum Node {
    Empty,
    Char(char),
    Any,
    Class(Vec<ClassItem>, bool),
    Seq(Vec<Node>),
    Alt(Vec<Node>),
    Group(Box<Node>, Option<usize>),
    Repeat {
        node: Box<Node>,
        min: usize,
        max: usize,
        greedy: bool,
    },
    Start,
    End,
    WordB(bool),
    BackRef(usize),
    NamedBackRef(String),
    Look {
        node: Box<Node>,
        ahead: bool,
        negate: bool,
    },
}

#[derive(Debug, Clone)]
enum ClassItem {
    Range(char, char),
    Digit(bool),
    Word(bool),
    Space(bool),
    Prop(String, bool),
}

#[derive(Debug)]
pub(super) struct JsRegex {
    root: Node,
    pub(super) groups: usize,
    pub(super) names: Vec<(String, usize)>,
    pub(super) ignore_case: bool,
    pub(super) multiline: bool,
    pub(super) dot_all: bool,
    #[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
    pub(super) unicode: bool,
}

pub(super) type Caps = Vec<Option<(usize, usize)>>;

struct Parser<'a> {
    c: &'a [char],
    i: usize,
    groups: usize,
    names: Vec<(String, usize)>,
    unicode: bool,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }

    fn eat(&mut self, ch: char) -> bool {
        if self.peek() == Some(ch) {
            self.i += 1;
            true
        } else {
            false
        }
    }

    fn alt(&mut self) -> Result<Node, String> {
        let mut alts = vec![self.seq()?];
        while self.eat('|') {
            alts.push(self.seq()?);
        }
        Ok(if alts.len() == 1 {
            alts.pop().unwrap_or(Node::Empty)
        } else {
            Node::Alt(alts)
        })
    }

    fn seq(&mut self) -> Result<Node, String> {
        let mut items = Vec::new();
        while let Some(ch) = self.peek() {
            if ch == '|' || ch == ')' {
                break;
            }
            let atom = self.atom()?;
            let atom = self.quantifier(atom)?;
            items.push(atom);
        }
        Ok(match items.len() {
            0 => Node::Empty,
            1 => items.pop().unwrap_or(Node::Empty),
            _ => Node::Seq(items),
        })
    }

    fn quantifier(&mut self, atom: Node) -> Result<Node, String> {
        let (min, max) = match self.peek() {
            Some('*') => {
                self.i += 1;
                (0, usize::MAX)
            }
            Some('+') => {
                self.i += 1;
                (1, usize::MAX)
            }
            Some('?') => {
                self.i += 1;
                (0, 1)
            }
            Some('{') => {
                let save = self.i;
                self.i += 1;
                let mut n = String::new();
                while let Some(d) = self.peek().filter(char::is_ascii_digit) {
                    n.push(d);
                    self.i += 1;
                }
                if n.is_empty() {
                    self.i = save;
                    return Ok(atom);
                }
                let min: usize = n.parse().map_err(|_| "bad quantifier")?;
                let max = if self.eat(',') {
                    let mut m = String::new();
                    while let Some(d) = self.peek().filter(char::is_ascii_digit) {
                        m.push(d);
                        self.i += 1;
                    }
                    if m.is_empty() {
                        usize::MAX
                    } else {
                        m.parse().map_err(|_| "bad quantifier")?
                    }
                } else {
                    min
                };
                if !self.eat('}') {
                    self.i = save;
                    return Ok(atom);
                }
                (min, max)
            }
            _ => return Ok(atom),
        };
        let greedy = !self.eat('?');
        Ok(Node::Repeat {
            node: Box::new(atom),
            min,
            max,
            greedy,
        })
    }

    fn atom(&mut self) -> Result<Node, String> {
        let ch = self.peek().ok_or("unexpected end")?;
        self.i += 1;
        Ok(match ch {
            '.' => Node::Any,
            '^' => Node::Start,
            '$' => Node::End,
            '(' => {
                if self.eat('?') {
                    if self.eat(':') {
                        let n = self.alt()?;
                        self.close()?;
                        Node::Group(Box::new(n), None)
                    } else if self.eat('=') {
                        let n = self.alt()?;
                        self.close()?;
                        Node::Look {
                            node: Box::new(n),
                            ahead: true,
                            negate: false,
                        }
                    } else if self.eat('!') {
                        let n = self.alt()?;
                        self.close()?;
                        Node::Look {
                            node: Box::new(n),
                            ahead: true,
                            negate: true,
                        }
                    } else if self.eat('<') {
                        if self.eat('=') {
                            let n = self.alt()?;
                            self.close()?;
                            Node::Look {
                                node: Box::new(n),
                                ahead: false,
                                negate: false,
                            }
                        } else if self.eat('!') {
                            let n = self.alt()?;
                            self.close()?;
                            Node::Look {
                                node: Box::new(n),
                                ahead: false,
                                negate: true,
                            }
                        } else {
                            let mut name = String::new();
                            while let Some(c) = self.peek() {
                                self.i += 1;
                                if c == '>' {
                                    break;
                                }
                                name.push(c);
                            }
                            self.groups += 1;
                            let idx = self.groups;
                            self.names.push((name, idx));
                            let n = self.alt()?;
                            self.close()?;
                            Node::Group(Box::new(n), Some(idx))
                        }
                    } else {
                        return Err("invalid group".into());
                    }
                } else {
                    self.groups += 1;
                    let idx = self.groups;
                    let n = self.alt()?;
                    self.close()?;
                    Node::Group(Box::new(n), Some(idx))
                }
            }
            '[' => self.class()?,
            '\\' => self.escape(false)?,
            '*' | '+' | '?' => return Err("nothing to repeat".into()),
            other => Node::Char(other),
        })
    }

    fn close(&mut self) -> Result<(), String> {
        if self.eat(')') {
            Ok(())
        } else {
            Err("unterminated group".into())
        }
    }

    fn hex(&mut self, n: usize) -> Option<u32> {
        let s: String = self.c.get(self.i..self.i + n)?.iter().collect();
        let v = u32::from_str_radix(&s, 16).ok()?;
        self.i += n;
        Some(v)
    }

    /// An escape after `\`; inside a class the assertions and backreferences are literals.
    fn escape(&mut self, in_class: bool) -> Result<Node, String> {
        let ch = self.peek().ok_or("\\ at end of pattern")?;
        self.i += 1;
        Ok(match ch {
            'd' => Node::Class(vec![ClassItem::Digit(true)], false),
            'D' => Node::Class(vec![ClassItem::Digit(false)], false),
            'w' => Node::Class(vec![ClassItem::Word(true)], false),
            'W' => Node::Class(vec![ClassItem::Word(false)], false),
            's' => Node::Class(vec![ClassItem::Space(true)], false),
            'S' => Node::Class(vec![ClassItem::Space(false)], false),
            'b' if !in_class => Node::WordB(true),
            'B' if !in_class => Node::WordB(false),
            'b' => Node::Char('\u{8}'),
            'n' => Node::Char('\n'),
            't' => Node::Char('\t'),
            'r' => Node::Char('\r'),
            'f' => Node::Char('\u{c}'),
            'v' => Node::Char('\u{b}'),
            '0' if !matches!(self.peek(), Some('0'..='9')) => Node::Char('\0'),
            'x' => match self.hex(2) {
                Some(v) => Node::Char(char::from_u32(v).unwrap_or('\u{fffd}')),
                None => Node::Char('x'),
            },
            'u' => {
                if self.peek() == Some('{') {
                    self.i += 1;
                    let mut h = String::new();
                    while let Some(c) = self.peek() {
                        self.i += 1;
                        if c == '}' {
                            break;
                        }
                        h.push(c);
                    }
                    Node::Char(
                        u32::from_str_radix(&h, 16)
                            .ok()
                            .and_then(char::from_u32)
                            .unwrap_or('\u{fffd}'),
                    )
                } else {
                    match self.hex(4) {
                        Some(v) => Node::Char(char::from_u32(v).unwrap_or('\u{fffd}')),
                        None => Node::Char('u'),
                    }
                }
            }
            'c' => match self.peek() {
                Some(l) if l.is_ascii_alphabetic() => {
                    self.i += 1;
                    Node::Char(char::from_u32(u32::from(l) % 32).unwrap_or('\0'))
                }
                _ => Node::Char('c'),
            },
            'p' | 'P' if self.unicode && self.peek() == Some('{') => {
                self.i += 1;
                let mut name = String::new();
                while let Some(c) = self.peek() {
                    self.i += 1;
                    if c == '}' {
                        break;
                    }
                    name.push(c);
                }
                Node::Class(vec![ClassItem::Prop(name, ch == 'p')], false)
            }
            'k' if !in_class && self.peek() == Some('<') => {
                self.i += 1;
                let mut name = String::new();
                while let Some(c) = self.peek() {
                    self.i += 1;
                    if c == '>' {
                        break;
                    }
                    name.push(c);
                }
                Node::NamedBackRef(name)
            }
            d @ '1'..='9' if !in_class => {
                let mut n = d.to_digit(10).unwrap_or(0) as usize;
                while let Some(x) = self.peek().and_then(|c| c.to_digit(10)) {
                    n = n * 10 + x as usize;
                    self.i += 1;
                }
                Node::BackRef(n)
            }
            other => Node::Char(other),
        })
    }

    fn class(&mut self) -> Result<Node, String> {
        let negate = self.eat('^');
        let mut items: Vec<ClassItem> = Vec::new();
        loop {
            let c = self.peek().ok_or("unterminated character class")?;
            if c == ']' {
                self.i += 1;
                break;
            }
            self.i += 1;
            let lo = if c == '\\' {
                match self.escape(true)? {
                    Node::Char(x) => x,
                    Node::Class(mut its, _) => {
                        items.append(&mut its);
                        continue;
                    }
                    _ => continue,
                }
            } else {
                c
            };
            if self.peek() == Some('-') && self.c.get(self.i + 1).is_some_and(|n| *n != ']') {
                self.i += 1;
                let hc = self.peek().ok_or("bad range")?;
                self.i += 1;
                let hi = if hc == '\\' {
                    match self.escape(true)? {
                        Node::Char(x) => x,
                        Node::Class(mut its, _) => {
                            items.push(ClassItem::Range(lo, lo));
                            items.push(ClassItem::Range('-', '-'));
                            items.append(&mut its);
                            continue;
                        }
                        _ => lo,
                    }
                } else {
                    hc
                };
                if hi < lo {
                    return Err("range out of order in character class".into());
                }
                items.push(ClassItem::Range(lo, hi));
            } else {
                items.push(ClassItem::Range(lo, lo));
            }
        }
        Ok(Node::Class(items, negate))
    }
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_space(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

fn is_line_terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

fn prop_matches(name: &str, c: char) -> bool {
    let n = name.split_once('=').map_or(name, |(_, v)| v);
    match n {
        "L" | "Letter" | "Alphabetic" | "Alpha" => c.is_alphabetic(),
        "Lu" | "Uppercase_Letter" | "Uppercase" => c.is_uppercase(),
        "Ll" | "Lowercase_Letter" | "Lowercase" => c.is_lowercase(),
        "N" | "Number" => c.is_numeric(),
        "Nd" | "Decimal_Number" => {
            c.is_ascii_digit() || (c.is_numeric() && c.to_digit(10).is_some())
        }
        "P" | "Punctuation" => {
            c.is_ascii_punctuation()
                && !matches!(c, '$' | '+' | '<' | '=' | '>' | '^' | '`' | '|' | '~')
        }
        "S" | "Symbol" => {
            matches!(c, '$' | '+' | '<' | '=' | '>' | '^' | '`' | '|' | '~')
                || (!c.is_alphanumeric() && !c.is_whitespace() && !c.is_ascii() && !c.is_control())
        }
        "Z" | "Separator" | "White_Space" | "Zs" => c.is_whitespace(),
        "Emoji" | "Emoji_Presentation" | "Extended_Pictographic" => {
            (c as u32) >= 0x1F300 || ((c as u32) >= 0x2600 && (c as u32) <= 0x27BF)
        }
        "ASCII" => c.is_ascii(),
        "Latin" | "Script=Latin" => c.is_alphabetic() && (c as u32) < 0x250,
        "Cyrillic" => (0x400..0x530).contains(&(c as u32)),
        "Greek" => (0x370..0x400).contains(&(c as u32)),
        "Han" => (0x4E00..0xA000).contains(&(c as u32)),
        _ => false,
    }
}

fn fold(c: char) -> char {
    let mut l = c.to_lowercase();
    match (l.next(), l.next()) {
        (Some(x), None) => x,
        _ => c,
    }
}

struct Matcher<'a> {
    re: &'a JsRegex,
    input: &'a [char],
    names: HashMap<&'a str, usize>,
    steps: u64,
}

const MAX_STEPS: u64 = 50_000_000;

impl<'a> Matcher<'a> {
    fn class_has(&self, items: &[ClassItem], negate: bool, c: char) -> bool {
        let ic = self.re.ignore_case;
        let mut hit = false;
        for it in items {
            let h = match it {
                ClassItem::Range(lo, hi) => {
                    (*lo <= c && c <= *hi)
                        || (ic && {
                            let f = fold(c);
                            let u = c.to_uppercase().next().unwrap_or(c);
                            (*lo <= f && f <= *hi) || (*lo <= u && u <= *hi)
                        })
                }
                ClassItem::Digit(pos) => c.is_ascii_digit() == *pos,
                ClassItem::Word(pos) => is_word(c) == *pos,
                ClassItem::Space(pos) => is_space(c) == *pos,
                ClassItem::Prop(n, pos) => prop_matches(n, c) == *pos,
            };
            if h {
                hit = true;
                break;
            }
        }
        hit != negate
    }

    /// Does `node` match exactly one character `c`? (`None` when the node is not a single-character matcher.)
    fn one(&self, node: &Node, c: char) -> Option<bool> {
        Some(match node {
            Node::Char(x) => *x == c || (self.re.ignore_case && fold(*x) == fold(c)),
            Node::Any => self.re.dot_all || !is_line_terminator(c),
            Node::Class(items, neg) => self.class_has(items, *neg, c),
            _ => return None,
        })
    }

    /// Match `node` at `pos`, then call `k` with the position after it; `false` backtracks.
    fn m(
        &mut self,
        node: &Node,
        pos: usize,
        caps: &mut Caps,
        k: &mut dyn FnMut(&mut Self, usize, &mut Caps) -> bool,
    ) -> bool {
        self.steps += 1;
        if self.steps > MAX_STEPS {
            return false;
        }
        // the native stack: matching recurses once per repetition, so a long input can use it up
        if self.steps % 64 == 0 && super::stack::low() {
            self.steps = MAX_STEPS + 1;
            super::budget::note_regex_stack();
            return false;
        }
        // the run's wall-clock deadline, looked at every few thousand steps (see budget.rs)
        if self.steps % super::budget::CHECK_EVERY == 0 && super::budget::thread_deadline_passed() {
            self.steps = MAX_STEPS + 1;
            super::budget::note_regex_timeout();
            return false;
        }
        match node {
            Node::Empty => k(self, pos, caps),
            Node::Char(_) | Node::Any | Node::Class(..) => match self.input.get(pos) {
                Some(&c) if self.one(node, c) == Some(true) => k(self, pos + 1, caps),
                _ => false,
            },
            Node::Seq(items) => self.seq(items, 0, pos, caps, k),
            Node::Alt(alts) => {
                for a in alts {
                    let saved = caps.clone();
                    if self.m(a, pos, caps, k) {
                        return true;
                    }
                    *caps = saved;
                }
                false
            }
            Node::Group(inner, idx) => match idx {
                None => self.m(inner, pos, caps, k),
                Some(i) => {
                    let i = *i;
                    let old = caps[i];
                    let ok = self.m(inner, pos, caps, &mut |me, end, caps| {
                        let prev = caps[i];
                        caps[i] = Some((pos, end));
                        if k(me, end, caps) {
                            return true;
                        }
                        caps[i] = prev;
                        false
                    });
                    if !ok {
                        caps[i] = old;
                    }
                    ok
                }
            },
            Node::Repeat {
                node: inner,
                min,
                max,
                greedy,
            } => self.repeat(inner, *min, *max, *greedy, pos, caps, k),
            Node::Start => {
                let ok = pos == 0 || (self.re.multiline && is_line_terminator(self.input[pos - 1]));
                ok && k(self, pos, caps)
            }
            Node::End => {
                let ok = pos == self.input.len()
                    || (self.re.multiline && is_line_terminator(self.input[pos]));
                ok && k(self, pos, caps)
            }
            Node::WordB(want) => {
                let a = pos > 0 && is_word(self.input[pos - 1]);
                let b = pos < self.input.len() && is_word(self.input[pos]);
                ((a != b) == *want) && k(self, pos, caps)
            }
            Node::BackRef(n) => self.backref(caps.get(*n).copied().flatten(), pos, caps, k),
            Node::NamedBackRef(name) => {
                let idx = self.names.get(name.as_str()).copied().unwrap_or(0);
                self.backref(caps.get(idx).copied().flatten(), pos, caps, k)
            }
            Node::Look {
                node: inner,
                ahead,
                negate,
            } => {
                let saved = caps.clone();
                let matched = if *ahead {
                    self.m(inner, pos, caps, &mut |_, _, _| true)
                } else {
                    // lookbehind: some start at or before `pos` from which `inner` ends exactly at `pos`
                    let mut found = false;
                    for start in (0..=pos).rev() {
                        let mut trial = caps.clone();
                        if self.m(inner, start, &mut trial, &mut |_, end, _| end == pos) {
                            *caps = trial;
                            found = true;
                            break;
                        }
                    }
                    found
                };
                if *negate {
                    *caps = saved;
                    !matched && k(self, pos, caps)
                } else if matched {
                    if k(self, pos, caps) {
                        true
                    } else {
                        *caps = saved;
                        false
                    }
                } else {
                    *caps = saved;
                    false
                }
            }
        }
    }

    fn backref(
        &mut self,
        span: Option<(usize, usize)>,
        pos: usize,
        caps: &mut Caps,
        k: &mut dyn FnMut(&mut Self, usize, &mut Caps) -> bool,
    ) -> bool {
        let Some((s, e)) = span else {
            return k(self, pos, caps);
        };
        let len = e - s;
        if pos + len > self.input.len() {
            return false;
        }
        for i in 0..len {
            let (a, b) = (self.input[s + i], self.input[pos + i]);
            if a != b && !(self.re.ignore_case && fold(a) == fold(b)) {
                return false;
            }
        }
        k(self, pos + len, caps)
    }

    fn seq(
        &mut self,
        items: &[Node],
        i: usize,
        pos: usize,
        caps: &mut Caps,
        k: &mut dyn FnMut(&mut Self, usize, &mut Caps) -> bool,
    ) -> bool {
        if i == items.len() {
            return k(self, pos, caps);
        }
        let (head, _) = items.split_at(i + 1);
        let node = &head[i];
        self.m(node, pos, caps, &mut |me, p, caps| {
            me.seq(items, i + 1, p, caps, k)
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn repeat(
        &mut self,
        inner: &Node,
        min: usize,
        max: usize,
        greedy: bool,
        pos: usize,
        caps: &mut Caps,
        k: &mut dyn FnMut(&mut Self, usize, &mut Caps) -> bool,
    ) -> bool {
        // single-character bodies loop without recursion
        if matches!(inner, Node::Char(_) | Node::Any | Node::Class(..)) {
            let mut n = 0;
            while n < max
                && pos + n < self.input.len()
                && self.one(inner, self.input[pos + n]) == Some(true)
            {
                n += 1;
            }
            if n < min {
                return false;
            }
            if greedy {
                let mut c = n;
                loop {
                    if k(self, pos + c, caps) {
                        return true;
                    }
                    if c == min {
                        return false;
                    }
                    c -= 1;
                }
            }
            for c in min..=n {
                if k(self, pos + c, caps) {
                    return true;
                }
            }
            return false;
        }
        self.repeat_general(inner, min, max, greedy, 0, pos, caps, k)
    }

    #[allow(clippy::too_many_arguments)]
    fn repeat_general(
        &mut self,
        inner: &Node,
        min: usize,
        max: usize,
        greedy: bool,
        count: usize,
        pos: usize,
        caps: &mut Caps,
        k: &mut dyn FnMut(&mut Self, usize, &mut Caps) -> bool,
    ) -> bool {
        let more = |me: &mut Self,
                    caps: &mut Caps,
                    k: &mut dyn FnMut(&mut Self, usize, &mut Caps) -> bool|
         -> bool {
            if count >= max {
                return false;
            }
            let saved = caps.clone();
            let ok = me.m(inner, pos, caps, &mut |me2, p, caps2| {
                // an empty iteration past the minimum makes no progress
                if p == pos && count >= min {
                    return false;
                }
                me2.repeat_general(inner, min, max, greedy, count + 1, p, caps2, k)
            });
            if !ok {
                *caps = saved;
            }
            ok
        };
        if count < min {
            return more(self, caps, k);
        }
        if greedy {
            if more(self, caps, k) {
                return true;
            }
            k(self, pos, caps)
        } else {
            if k(self, pos, caps) {
                return true;
            }
            more(self, caps, k)
        }
    }
}

impl JsRegex {
    pub(super) fn new(src: &str, flags: &str) -> Result<JsRegex, String> {
        let chars: Vec<char> = src.chars().collect();
        let unicode = flags.contains('u') || flags.contains('v');
        let mut p = Parser {
            c: &chars,
            i: 0,
            groups: 0,
            names: Vec::new(),
            unicode,
        };
        let root = p.alt()?;
        if p.i < chars.len() {
            return Err("unmatched ')'".into());
        }
        Ok(JsRegex {
            root,
            groups: p.groups,
            names: p.names,
            ignore_case: flags.contains('i'),
            multiline: flags.contains('m'),
            dot_all: flags.contains('s'),
            unicode,
        })
    }

    /// The first match starting at or after `start` (or exactly at `start` when `sticky`).
    pub(super) fn exec(&self, input: &[char], start: usize, sticky: bool) -> Option<Caps> {
        let names: HashMap<&str, usize> =
            self.names.iter().map(|(n, i)| (n.as_str(), *i)).collect();
        let mut m = Matcher {
            re: self,
            input,
            names,
            steps: 0,
        };
        let last = if sticky { start } else { input.len() };
        for s in start..=last {
            if s > input.len() {
                break;
            }
            let mut caps: Caps = vec![None; self.groups + 1];
            let mut end = None;
            if m.m(&self.root, s, &mut caps, &mut |_, e, _| {
                end = Some(e);
                true
            }) {
                caps[0] = Some((s, end.unwrap_or(s)));
                return Some(caps);
            }
            if m.steps > MAX_STEPS {
                // out of steps (or past the deadline or the stack, which have said so already): not a silent "no match"
                super::budget::note_regex_timeout();
                return None;
            }
        }
        None
    }
}
