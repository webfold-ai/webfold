//! CSS selectors: parsing, specificity and matching.
//!
//! Supported grammar (anything else makes the *member* selector fail to parse, and the
//! stylesheet records it in `Stylesheet::dropped_selectors` instead of silently mis-matching):
//!   - type, `*`, `.class`, `#id` (with `\` escapes), compounds of those;
//!   - attribute selectors `[a]`, `[a=v]`, `[a~=v]`, `[a|=v]`, `[a^=v]`, `[a$=v]`, `[a*=v]`
//!     with optional `i`/`s` flag;
//!   - combinators: descendant, `>`, `+`, `~` (matched with backtracking, so `div p span`
//!     finds a farther `p` ancestor when the nearest one has no `div` above it);
//!   - pseudo-classes: `:hover :active :focus :focus-visible :focus-within :checked :disabled
//!     :enabled :required :optional :link :any-link :visited :first-child :last-child
//!     :only-child :first-of-type :last-of-type :only-of-type :nth-child() :nth-last-child()
//!     :nth-of-type() :nth-last-of-type() :empty :root :not() :is() :where()`.
//!
//! Also `:has()` (relative selectors). Not supported: pseudo-elements (`::before`), `:nth-child(... of S)`, namespaces,
//! `&` nesting. State pseudo-classes (`:hover`, `:focus`, ...) never match unless the caller
//! supplies a [`MatchState`] that forces them; `:checked`/`:disabled`/`:required` also match
//! from the element's own attributes.

use crate::dom::{ChildRef, Document};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AttrOp {
    Exists,
    Equals,
    Includes,
    DashMatch,
    Prefix,
    Suffix,
    Substring,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttrSelector {
    pub name: String,
    pub op: AttrOp,
    pub value: String,
    pub case_insensitive: bool,
}

/// `An+B` of `:nth-child()`. Position `p` (1-based) matches iff `p = a*n + b` for some `n >= 0`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Nth {
    pub a: i64,
    pub b: i64,
}

impl Nth {
    pub fn matches(&self, pos: i64) -> bool {
        if self.a == 0 {
            return pos == self.b;
        }
        let diff = pos - self.b;
        diff % self.a == 0 && diff / self.a >= 0
    }

    fn parse(s: &str) -> Option<Nth> {
        let t: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        let t = t.to_ascii_lowercase();
        match t.as_str() {
            "odd" => return Some(Nth { a: 2, b: 1 }),
            "even" => return Some(Nth { a: 2, b: 0 }),
            "" => return None,
            _ => {}
        }
        if let Some(npos) = t.find('n') {
            let a_part = &t[..npos];
            let b_part = &t[npos + 1..];
            let a = match a_part {
                "" | "+" => 1,
                "-" => -1,
                other => other.parse::<i64>().ok()?,
            };
            let b = if b_part.is_empty() {
                0
            } else {
                if !(b_part.starts_with('+') || b_part.starts_with('-')) {
                    return None;
                }
                b_part.parse::<i64>().ok()?
            };
            Some(Nth { a, b })
        } else {
            Some(Nth {
                a: 0,
                b: t.parse::<i64>().ok()?,
            })
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PseudoClass {
    Hover,
    Active,
    Focus,
    FocusVisible,
    FocusWithin,
    Checked,
    Disabled,
    Enabled,
    Required,
    Optional,
    AnyLink,
    Visited,
    FirstChild,
    LastChild,
    OnlyChild,
    FirstOfType,
    LastOfType,
    OnlyOfType,
    NthChild(Nth),
    NthLastChild(Nth),
    NthOfType(Nth),
    NthLastOfType(Nth),
    Empty,
    Root,
    Not(Vec<Selector>),
    Is(Vec<Selector>),
    Where(Vec<Selector>),
    /// `:has(> a, + b, c d)`: relative selectors, each a leading combinator and a selector.
    Has(Vec<(Combinator, Selector)>),
    /// `:nth-child(An+B of S)` / `:nth-last-child(An+B of S)`: the position counts only siblings that match `S`.
    NthChildOf(Nth, Vec<Selector>, bool),
    /// `:scope`: the element a query started from.
    Scope,
    /// `:target`: the element the URL fragment names.
    Target,
    Defined,
    ReadOnly,
    ReadWrite,
    PlaceholderShown,
    Default,
    Indeterminate,
    /// Matches nothing a static document can show (`:target`, `:playing`, `:fullscreen`, ...).
    Never,
}

/// One compound selector: all the simple selectors that must match the *same* element.
/// `universal` (`*`) imposes no constraint of its own; it exists so a bare `*` is not confused
/// with an empty/malformed token.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Compound {
    pub type_name: Option<String>,
    /// The type selector as written: an element outside the HTML namespace (SVG, MathML, XML) matches it exactly,
    /// while `type_name` (lower-cased) serves HTML elements and the rule index.
    pub type_raw: Option<String>,
    pub universal: bool,
    pub id: Option<String>,
    pub classes: Vec<String>,
    pub attrs: Vec<AttrSelector>,
    pub pseudos: Vec<PseudoClass>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Combinator {
    /// Space: any ancestor.
    Descendant,
    /// `>`: the immediate parent only.
    Child,
    /// `+`: the immediately preceding element sibling.
    NextSibling,
    /// `~`: any preceding element sibling.
    SubsequentSibling,
}

/// `compounds[0] combinators[0] compounds[1] ... compounds[n]`; the last compound is the subject.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Selector {
    pub compounds: Vec<Compound>,
    pub combinators: Vec<Combinator>,
}

/// CSS specificity `(ids, classes/attributes/pseudo-classes, types)`; derived `Ord` is the
/// spec's lexicographic comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Specificity(pub u32, pub u32, pub u32);

impl Specificity {
    fn add(&mut self, o: Specificity) {
        self.0 += o.0;
        self.1 += o.1;
        self.2 += o.2;
    }
}

fn max_specificity(list: &[Selector]) -> Specificity {
    list.iter()
        .map(Selector::specificity)
        .max()
        .unwrap_or_default()
}

impl Compound {
    pub fn specificity(&self) -> Specificity {
        let mut sp = Specificity::default();
        if self.id.is_some() {
            sp.0 += 1;
        }
        sp.1 += self.classes.len() as u32 + self.attrs.len() as u32;
        if self.type_name.is_some() {
            sp.2 += 1;
        }
        for p in &self.pseudos {
            match p {
                PseudoClass::Where(_) => {}
                PseudoClass::Not(l) | PseudoClass::Is(l) => sp.add(max_specificity(l)),
                PseudoClass::Has(l) => {
                    let sels: Vec<Selector> = l.iter().map(|(_, s)| s.clone()).collect();
                    sp.add(max_specificity(&sels));
                }
                PseudoClass::NthChildOf(_, l, _) => {
                    sp.1 += 1;
                    sp.add(max_specificity(l));
                }
                _ => sp.1 += 1,
            }
        }
        sp
    }
}

impl Selector {
    pub fn specificity(&self) -> Specificity {
        let mut sp = Specificity::default();
        for c in &self.compounds {
            sp.add(c.specificity());
        }
        sp
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Parsing
// ─────────────────────────────────────────────────────────────────────────────

/// Split `s` on top-level occurrences of `sep` (outside `()`, `[]` and quotes).
fn split_top_level(s: &str, sep: u8) -> Vec<&str> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut start = 0;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if let Some(q) = quote {
            if c == b'\\' {
                i += 1;
            } else if c == q {
                quote = None;
            }
        } else {
            match c {
                b'"' | b'\'' => quote = Some(c),
                b'\\' => i += 1,
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth -= 1,
                _ if c == sep && depth == 0 => {
                    out.push(&s[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    out.push(&s[start..]);
    out
}

/// Parse a comma-separated selector list. Members that use unsupported syntax are dropped.
pub fn parse_selector_list(s: &str) -> Vec<Selector> {
    parse_selector_list_checked(s).0
}

/// Like [`parse_selector_list`], also returning the text of every member that was dropped.
pub fn parse_selector_list_checked(s: &str) -> (Vec<Selector>, Vec<String>) {
    let mut ok = Vec::new();
    let mut dropped = Vec::new();
    for member in split_top_level(s, b',') {
        let member = member.trim();
        if member.is_empty() {
            continue;
        }
        match parse_selector(member) {
            Some(sel) => ok.push(sel),
            None => dropped.push(member.to_string()),
        }
    }
    (ok, dropped)
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b >= 0x80
}

/// Read an identifier starting at `*i`, honouring `\` escapes.
fn read_ident(s: &str, i: &mut usize) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::new();
    while *i < b.len() {
        if b[*i] == b'\\' && *i + 1 < b.len() {
            out.push(b[*i + 1]);
            *i += 2;
        } else if is_ident_byte(b[*i]) {
            out.push(b[*i]);
            *i += 1;
        } else {
            break;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_selector(s: &str) -> Option<Selector> {
    let b = s.as_bytes();
    let n = b.len();
    let mut i = 0;
    let mut compounds = Vec::new();
    let mut combinators = Vec::new();
    loop {
        let before_ws = i;
        while i < n && b[i].is_ascii_whitespace() {
            i += 1;
        }
        let saw_ws = i > before_ws;
        if i >= n {
            break;
        }
        if !compounds.is_empty() {
            let comb = match b[i] {
                b'>' => {
                    i += 1;
                    Some(Combinator::Child)
                }
                b'+' => {
                    i += 1;
                    Some(Combinator::NextSibling)
                }
                b'~' => {
                    i += 1;
                    Some(Combinator::SubsequentSibling)
                }
                _ if saw_ws => None,
                _ => return None, // two compounds with no separator is impossible here
            };
            match comb {
                Some(c) => {
                    combinators.push(c);
                    while i < n && b[i].is_ascii_whitespace() {
                        i += 1;
                    }
                    if i >= n {
                        return None; // trailing combinator
                    }
                }
                None => combinators.push(Combinator::Descendant),
            }
        } else if matches!(b[i], b'>' | b'+' | b'~') {
            return None;
        }
        compounds.push(parse_compound(s, &mut i)?);
    }
    if compounds.is_empty() || combinators.len() + 1 != compounds.len() {
        return None;
    }
    Some(Selector {
        compounds,
        combinators,
    })
}

fn parse_compound(s: &str, i: &mut usize) -> Option<Compound> {
    let b = s.as_bytes();
    let n = b.len();
    let mut c = Compound::default();
    let mut any = false;
    if *i < n && b[*i] == b'*' {
        c.universal = true;
        *i += 1;
        any = true;
    } else if *i < n && (b[*i].is_ascii_alphabetic() || b[*i] == b'_' || b[*i] >= 0x80) {
        let name = read_ident(s, i);
        c.type_name = Some(name.to_ascii_lowercase());
        c.type_raw = Some(name);
        any = true;
    }
    while *i < n {
        match b[*i] {
            b'.' => {
                *i += 1;
                let name = read_ident(s, i);
                if name.is_empty() {
                    return None;
                }
                c.classes.push(name);
            }
            b'#' => {
                *i += 1;
                let name = read_ident(s, i);
                if name.is_empty() {
                    return None;
                }
                c.id = Some(name);
            }
            b'[' => {
                let end = find_close(s, *i, b'[', b']')?;
                c.attrs.push(parse_attr(&s[*i + 1..end])?);
                *i = end + 1;
            }
            b':' => {
                if *i + 1 < n && b[*i + 1] == b':' {
                    return None; // pseudo-element
                }
                *i += 1;
                let name = read_ident(s, i).to_ascii_lowercase();
                if name.is_empty() {
                    return None;
                }
                if *i < n && b[*i] == b'(' {
                    let end = find_close(s, *i, b'(', b')')?;
                    let arg = &s[*i + 1..end];
                    c.pseudos.push(parse_functional_pseudo(&name, arg)?);
                    *i = end + 1;
                } else {
                    c.pseudos.push(parse_simple_pseudo(&name)?);
                }
            }
            _ => break,
        }
        any = true;
    }
    if !any {
        return None;
    }
    Some(c)
}

/// Index of the bracket matching the opener at `open_at`, skipping quoted text and nested pairs.
fn find_close(s: &str, open_at: usize, open: u8, close: u8) -> Option<usize> {
    let b = s.as_bytes();
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut i = open_at;
    while i < b.len() {
        let c = b[i];
        if let Some(q) = quote {
            if c == b'\\' {
                i += 1;
            } else if c == q {
                quote = None;
            }
        } else if c == b'"' || c == b'\'' {
            quote = Some(c);
        } else if c == b'\\' {
            i += 1;
        } else if c == open {
            depth += 1;
        } else if c == close {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn parse_attr(inner: &str) -> Option<AttrSelector> {
    let inner = inner.trim();
    let b = inner.as_bytes();
    let mut i = 0;
    while i < b.len() && (is_ident_byte(b[i]) || b[i] == b':' || b[i] == b'\\') {
        i += 1;
    }
    // as written: matched in lower case on an HTML element, exactly on an SVG, MathML or XML one
    let name = inner[..i].to_string();
    if name.is_empty() {
        return None;
    }
    let rest = inner[i..].trim_start();
    if rest.is_empty() {
        return Some(AttrSelector {
            name,
            op: AttrOp::Exists,
            value: String::new(),
            case_insensitive: false,
        });
    }
    let (op, rest) = if let Some(r) = rest.strip_prefix("~=") {
        (AttrOp::Includes, r)
    } else if let Some(r) = rest.strip_prefix("|=") {
        (AttrOp::DashMatch, r)
    } else if let Some(r) = rest.strip_prefix("^=") {
        (AttrOp::Prefix, r)
    } else if let Some(r) = rest.strip_prefix("$=") {
        (AttrOp::Suffix, r)
    } else if let Some(r) = rest.strip_prefix("*=") {
        (AttrOp::Substring, r)
    } else if let Some(r) = rest.strip_prefix('=') {
        (AttrOp::Equals, r)
    } else {
        return None;
    };
    let rest = rest.trim();
    let (value, flag) = if let Some(q) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') {
        let body = &rest[1..];
        let end = body.find(q)?;
        (body[..end].to_string(), body[end + 1..].trim())
    } else {
        match rest.split_once(char::is_whitespace) {
            Some((v, f)) => (v.to_string(), f.trim()),
            None => (rest.to_string(), ""),
        }
    };
    let case_insensitive = match flag.to_ascii_lowercase().as_str() {
        "" | "s" => false,
        "i" => true,
        _ => return None,
    };
    Some(AttrSelector {
        name,
        op,
        value,
        case_insensitive,
    })
}

fn parse_simple_pseudo(name: &str) -> Option<PseudoClass> {
    Some(match name {
        "hover" => PseudoClass::Hover,
        "active" => PseudoClass::Active,
        "focus" => PseudoClass::Focus,
        "focus-visible" => PseudoClass::FocusVisible,
        "focus-within" => PseudoClass::FocusWithin,
        "checked" => PseudoClass::Checked,
        "disabled" => PseudoClass::Disabled,
        "enabled" => PseudoClass::Enabled,
        "required" => PseudoClass::Required,
        "optional" => PseudoClass::Optional,
        "link" | "any-link" => PseudoClass::AnyLink,
        "visited" => PseudoClass::Visited,
        "first-child" => PseudoClass::FirstChild,
        "last-child" => PseudoClass::LastChild,
        "only-child" => PseudoClass::OnlyChild,
        "first-of-type" => PseudoClass::FirstOfType,
        "last-of-type" => PseudoClass::LastOfType,
        "only-of-type" => PseudoClass::OnlyOfType,
        "empty" => PseudoClass::Empty,
        "root" => PseudoClass::Root,
        "scope" => PseudoClass::Scope,
        "defined" => PseudoClass::Defined,
        "read-only" => PseudoClass::ReadOnly,
        "read-write" => PseudoClass::ReadWrite,
        "placeholder-shown" => PseudoClass::PlaceholderShown,
        "default" => PseudoClass::Default,
        "indeterminate" => PseudoClass::Indeterminate,
        "target" => PseudoClass::Target,
        "target-within" | "playing" | "paused" | "fullscreen" | "modal" | "popover-open"
        | "autofill" | "user-invalid" | "user-valid" | "past" | "future" | "current"
        | "local-link" | "host" => PseudoClass::Never,
        "valid" | "in-range" => PseudoClass::Defined,
        "invalid" | "out-of-range" => PseudoClass::Never,
        _ => return None,
    })
}

/// Split `An+B of S` at its top-level ` of `.
fn split_of(arg: &str) -> Option<(&str, &str)> {
    let lower = arg.to_ascii_lowercase();
    let mut depth = 0i32;
    let b = lower.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            _ if depth == 0 && lower[i..].starts_with(" of ") => {
                return Some((&arg[..i], &arg[i + 4..]))
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// One relative selector of `:has()`: an optional leading combinator, then a selector.
fn parse_relative(member: &str) -> Option<(Combinator, Selector)> {
    let m = member.trim();
    let (comb, rest) = match m.as_bytes().first()? {
        b'>' => (Combinator::Child, &m[1..]),
        b'+' => (Combinator::NextSibling, &m[1..]),
        b'~' => (Combinator::SubsequentSibling, &m[1..]),
        _ => (Combinator::Descendant, m),
    };
    Some((comb, parse_selector(rest.trim())?))
}

fn parse_functional_pseudo(name: &str, arg: &str) -> Option<PseudoClass> {
    Some(match name {
        "nth-child" | "nth-last-child" => match split_of(arg) {
            Some((n, sel)) => {
                let (list, dropped) = parse_selector_list_checked(sel);
                if list.is_empty() || !dropped.is_empty() {
                    return None;
                }
                PseudoClass::NthChildOf(Nth::parse(n)?, list, name == "nth-last-child")
            }
            None if name == "nth-child" => PseudoClass::NthChild(Nth::parse(arg)?),
            None => PseudoClass::NthLastChild(Nth::parse(arg)?),
        },
        "has" => {
            let mut rels = Vec::new();
            for m in split_top_level(arg, b',') {
                rels.push(parse_relative(m)?);
            }
            if rels.is_empty() {
                return None;
            }
            PseudoClass::Has(rels)
        }
        "lang" | "dir" => PseudoClass::Defined,
        "nth-of-type" => PseudoClass::NthOfType(Nth::parse(arg)?),
        "nth-last-of-type" => PseudoClass::NthLastOfType(Nth::parse(arg)?),
        "not" => {
            let (list, dropped) = parse_selector_list_checked(arg);
            if list.is_empty() || !dropped.is_empty() {
                return None; // an invalid member invalidates the whole :not()
            }
            PseudoClass::Not(list)
        }
        "is" | "matches" | "-webkit-any" => {
            let list = parse_selector_list(arg); // forgiving: invalid members are dropped
            if list.is_empty() {
                return None;
            }
            PseudoClass::Is(list)
        }
        "where" => {
            let list = parse_selector_list(arg);
            if list.is_empty() {
                return None;
            }
            PseudoClass::Where(list)
        }
        _ => return None,
    })
}

// ─────────────────────────────────────────────────────────────────────────────
// Matching
// ─────────────────────────────────────────────────────────────────────────────

/// Interaction states forced onto one element for style computation.
///
/// `checked` and `disabled` are OR-ed with what the element's attributes already say.
/// `focus_visible` implies `focus`. `hover`/`active` also apply to the target's ancestors and
/// `focus`/`focus_visible` make the ancestors `:focus-within`, matching browsers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StateSet {
    pub hover: bool,
    pub focus: bool,
    pub focus_visible: bool,
    pub active: bool,
    pub checked: bool,
    pub disabled: bool,
}

impl StateSet {
    pub const NONE: StateSet = StateSet {
        hover: false,
        focus: false,
        focus_visible: false,
        active: false,
        checked: false,
        disabled: false,
    };

    /// Keyboard focus: `:focus` and `:focus-visible` both match.
    pub fn keyboard_focus() -> StateSet {
        StateSet {
            focus: true,
            focus_visible: true,
            ..StateSet::NONE
        }
    }

    pub fn is_none(&self) -> bool {
        *self == StateSet::NONE
    }
}

/// Which element the forced [`StateSet`] applies to.
#[derive(Debug, Clone, Copy, Default)]
pub struct MatchState {
    pub target: Option<usize>,
    pub states: StateSet,
    /// The element `:scope` stands for.
    pub scope: Option<usize>,
}

impl MatchState {
    pub const NONE: MatchState = MatchState {
        target: None,
        states: StateSet::NONE,
        scope: None,
    };

    pub fn forced(target: usize, states: StateSet) -> MatchState {
        MatchState {
            target: Some(target),
            states,
            scope: None,
        }
    }
}

fn parent_of(doc: &Document, el: usize) -> Option<usize> {
    doc.elements.get(el).and_then(|e| e.node.parent)
}

fn is_ancestor_or_self(doc: &Document, ancestor: usize, of: usize) -> bool {
    let mut cur = Some(of);
    let mut guard = 0usize;
    while let Some(c) = cur {
        if c == ancestor {
            return true;
        }
        guard += 1;
        if guard > doc.elements.len() {
            return false;
        }
        cur = parent_of(doc, c);
    }
    false
}

/// Element children of `el`'s parent, in order (just `[el]` for a parentless element).
/// Borrow the parent child arena; do not allocate a sibling vector for every
/// selector candidate. The parentless fallback remains the element itself.
fn element_sibling_iter(doc: &Document, el: usize) -> impl DoubleEndedIterator<Item = usize> + '_ {
    let parent = parent_of(doc, el).and_then(|p| doc.elements.get(p));
    parent.into_iter().flat_map(|p| p.node.children.iter()).filter_map(|c| match c {
        ChildRef::Element(i) => Some(*i),
        ChildRef::Text(_) => None,
    }).chain(parent.is_none().then_some(el))
}

fn same_tag(doc: &Document, a: usize, b: usize) -> bool {
    let a = doc.elements.get(a).map_or("", |e| e.tag_name.as_str());
    let b = doc.elements.get(b).map_or("", |e| e.tag_name.as_str());
    a.eq_ignore_ascii_case(b)
}

/// First position (front order, as before) and remaining count when needed.
/// This preserves the result even if a malformed DOM repeats the same edge.
fn sibling_position(mut sibs: impl Iterator<Item=usize>, el: usize, from_end: bool) -> Option<i64> {
    let pos = sibs.position(|s| s == el)?;
    Some(if from_end { (sibs.count() + 1) as i64 } else { (pos + 1) as i64 })
}

fn element_siblings(doc: &Document, el: usize) -> Vec<usize> {
    match parent_of(doc, el).and_then(|p| doc.elements.get(p)) {
        Some(p) => p
            .node
            .children
            .iter()
            .filter_map(|c| match c {
                ChildRef::Element(i) => Some(*i),
                ChildRef::Text(_) => None,
            })
            .collect(),
        None => vec![el],
    }
}

fn tag_of(doc: &Document, el: usize) -> String {
    doc.elements
        .get(el)
        .map(|e| e.tag_name.to_ascii_lowercase())
        .unwrap_or_default()
}

fn is_form_control_tag(tag: &str) -> bool {
    matches!(
        tag,
        "input" | "select" | "textarea" | "button" | "fieldset" | "optgroup" | "option"
    )
}

/// Natively disabled: `disabled` attribute on a form control, or inside a disabled `fieldset`
/// (other than within its first `legend`), or an `option` in a disabled `optgroup`.
pub fn natively_disabled(doc: &Document, el: usize) -> bool {
    let Some(e) = doc.elements.get(el) else {
        return false;
    };
    let tag = e.tag_name.to_ascii_lowercase();
    if !is_form_control_tag(&tag) {
        return false;
    }
    if e.attr("disabled").is_some() {
        return true;
    }
    let mut prev = el;
    let mut cur = parent_of(doc, el);
    while let Some(p) = cur {
        let Some(pe) = doc.elements.get(p) else {
            break;
        };
        let ptag = pe.tag_name.to_ascii_lowercase();
        if pe.attr("disabled").is_some() && (ptag == "fieldset" || ptag == "optgroup") {
            if ptag == "fieldset" {
                // The first legend child of the fieldset is exempt.
                let first_legend = pe.node.children.iter().find_map(|c| match c {
                    ChildRef::Element(i)
                        if doc
                            .elements
                            .get(*i)
                            .is_some_and(|x| x.tag_name.eq_ignore_ascii_case("legend")) =>
                    {
                        Some(*i)
                    }
                    _ => None,
                });
                if first_legend == Some(prev) {
                    prev = p;
                    cur = parent_of(doc, p);
                    continue;
                }
            }
            return true;
        }
        prev = p;
        cur = parent_of(doc, p);
    }
    false
}

fn natively_checked(doc: &Document, el: usize) -> bool {
    let Some(e) = doc.elements.get(el) else {
        return false;
    };
    match e.tag_name.to_ascii_lowercase().as_str() {
        "input" => {
            let ty = e.attr("type").unwrap_or("text").to_ascii_lowercase();
            (ty == "checkbox" || ty == "radio") && e.attr("checked").is_some()
        }
        "option" => e.attr("selected").is_some(),
        _ => false,
    }
}

fn pseudo_matches(doc: &Document, el: usize, p: &PseudoClass, ms: &MatchState) -> bool {
    let target = ms.target;
    let st = ms.states;
    let is_target = target == Some(el);
    let on_path = target.is_some_and(|t| is_ancestor_or_self(doc, el, t));
    match p {
        PseudoClass::Hover => st.hover && on_path,
        PseudoClass::Active => st.active && on_path,
        PseudoClass::Focus => (st.focus || st.focus_visible) && is_target,
        PseudoClass::FocusVisible => st.focus_visible && is_target,
        PseudoClass::FocusWithin => (st.focus || st.focus_visible) && on_path,
        PseudoClass::Checked => natively_checked(doc, el) || (st.checked && is_target),
        PseudoClass::Disabled => natively_disabled(doc, el) || (st.disabled && is_target),
        PseudoClass::Enabled => {
            is_form_control_tag(&tag_of(doc, el))
                && !(natively_disabled(doc, el) || (st.disabled && is_target))
        }
        PseudoClass::Required => {
            matches!(tag_of(doc, el).as_str(), "input" | "select" | "textarea")
                && doc.elements[el].attr("required").is_some()
        }
        PseudoClass::Optional => {
            matches!(tag_of(doc, el).as_str(), "input" | "select" | "textarea")
                && doc.elements[el].attr("required").is_none()
        }
        PseudoClass::AnyLink => {
            matches!(tag_of(doc, el).as_str(), "a" | "area")
                && doc.elements[el].attr("href").is_some()
        }
        PseudoClass::Visited => false,
        PseudoClass::FirstChild => element_sibling_iter(doc, el).next() == Some(el),
        PseudoClass::LastChild => element_sibling_iter(doc, el).next_back() == Some(el),
        PseudoClass::OnlyChild => element_sibling_iter(doc, el).take(2).count() == 1,
        PseudoClass::FirstOfType | PseudoClass::LastOfType | PseudoClass::OnlyOfType => {
            let mut same = element_sibling_iter(doc, el).filter(|s| same_tag(doc, el, *s));
            match p {
                PseudoClass::FirstOfType => same.next() == Some(el),
                PseudoClass::LastOfType => same.next_back() == Some(el),
                _ => same.take(2).count() == 1,
            }
        }
        PseudoClass::NthChild(nth) | PseudoClass::NthLastChild(nth) => {
            sibling_position(element_sibling_iter(doc, el), el, matches!(p, PseudoClass::NthLastChild(_)))
                .is_some_and(|pos| nth.matches(pos))
        }
        PseudoClass::NthOfType(nth) | PseudoClass::NthLastOfType(nth) => {
            let same = element_sibling_iter(doc, el).filter(|s| same_tag(doc, el, *s));
            sibling_position(same, el, matches!(p, PseudoClass::NthLastOfType(_)))
                .is_some_and(|pos| nth.matches(pos))
        }
        PseudoClass::Empty => doc
            .elements
            .get(el)
            .is_some_and(|e| e.node.children.is_empty()),
        PseudoClass::Root => doc.document_element == Some(el) || parent_of(doc, el).is_none(),
        PseudoClass::Scope => match ms.scope {
            Some(sc) => sc == el,
            None => doc.document_element == Some(el) || parent_of(doc, el).is_none(),
        },
        PseudoClass::Target => doc.target.as_deref().is_some_and(|t| {
            let t = t.trim_start_matches('#');
            !t.is_empty()
                && doc.elements.get(el).is_some_and(|e| {
                    e.attr("id") == Some(t)
                        || (e.tag_name.eq_ignore_ascii_case("a") && e.attr("name") == Some(t))
                })
        }),
        PseudoClass::Defined => true,
        PseudoClass::Never => false,
        PseudoClass::ReadOnly | PseudoClass::ReadWrite => {
            let e = &doc.elements[el];
            let tag = tag_of(doc, el);
            let editable_control = (tag == "textarea"
                || (tag == "input"
                    && !matches!(
                        e.attr("type").unwrap_or("text"),
                        "checkbox"
                            | "radio"
                            | "button"
                            | "submit"
                            | "reset"
                            | "image"
                            | "file"
                            | "range"
                            | "color"
                            | "hidden"
                    )))
                && e.attr("readonly").is_none()
                && !natively_disabled(doc, el);
            let editable = editable_control
                || matches!(
                    e.attr("contenteditable"),
                    Some("" | "true" | "plaintext-only")
                );
            if matches!(p, PseudoClass::ReadWrite) {
                editable
            } else {
                !editable
            }
        }
        PseudoClass::PlaceholderShown => {
            let e = &doc.elements[el];
            matches!(tag_of(doc, el).as_str(), "input" | "textarea")
                && e.attr("placeholder").is_some()
                && e.attr("value").unwrap_or("").is_empty()
        }
        PseudoClass::Default => {
            let e = &doc.elements[el];
            matches!(tag_of(doc, el).as_str(), "input" | "option")
                && (e.attr("checked").is_some() || e.attr("selected").is_some())
        }
        PseudoClass::Indeterminate => {
            let e = &doc.elements[el];
            tag_of(doc, el) == "progress" && e.attr("value").is_none()
                || tag_of(doc, el) == "input" && e.attr("indeterminate").is_some()
        }
        PseudoClass::NthChildOf(nth, list, from_end) => {
            if !list.iter().any(|s| selector_matches_with(doc, el, s, ms)) {
                return false;
            }
            let sibs = element_sibling_iter(doc, el).filter(|s| {
                list.iter().any(|sel| selector_matches_with(doc, *s, sel, ms))
            });
            sibling_position(sibs, el, *from_end).is_some_and(|pos| nth.matches(pos))
        }
        PseudoClass::Has(rels) => rels
            .iter()
            .any(|(comb, sel)| has_relative(doc, el, *comb, sel, ms)),
        PseudoClass::Not(list) => !list.iter().any(|s| selector_matches_with(doc, el, s, ms)),
        PseudoClass::Is(list) | PseudoClass::Where(list) => {
            list.iter().any(|s| selector_matches_with(doc, el, s, ms))
        }
    }
}

/// The elements related to `el` by `comb`.
fn related(doc: &Document, el: usize, comb: Combinator) -> Vec<usize> {
    match comb {
        Combinator::Child => doc
            .elements
            .get(el)
            .map(|e| {
                e.node
                    .children
                    .iter()
                    .filter_map(|c| {
                        if let ChildRef::Element(i) = c {
                            Some(*i)
                        } else {
                            None
                        }
                    })
                    .collect()
            })
            .unwrap_or_default(),
        Combinator::Descendant => {
            let mut out = Vec::new();
            doc.walk_children(el, &mut |i, _| out.push(i));
            out
        }
        Combinator::NextSibling | Combinator::SubsequentSibling => {
            let sibs = element_siblings(doc, el);
            match sibs.iter().position(|s| *s == el) {
                Some(pos) => {
                    let after = &sibs[pos + 1..];
                    if comb == Combinator::NextSibling {
                        after.iter().take(1).copied().collect()
                    } else {
                        after.to_vec()
                    }
                }
                None => Vec::new(),
            }
        }
    }
}

/// Does `sel`, read left to right starting from the elements `comb` away from `el`, match something?
fn has_relative(
    doc: &Document,
    el: usize,
    comb: Combinator,
    sel: &Selector,
    ms: &MatchState,
) -> bool {
    fn forward(doc: &Document, at: usize, sel: &Selector, k: usize, ms: &MatchState) -> bool {
        if !compound_matches_with(doc, at, &sel.compounds[k], ms) {
            return false;
        }
        if k + 1 == sel.compounds.len() {
            return true;
        }
        related(doc, at, sel.combinators[k])
            .into_iter()
            .any(|n| forward(doc, n, sel, k + 1, ms))
    }
    if sel.compounds.is_empty() {
        return false;
    }
    related(doc, el, comb)
        .into_iter()
        .any(|c| forward(doc, c, sel, 0, ms))
}

fn attr_matches(doc: &Document, el: usize, a: &AttrSelector) -> bool {
    let Some(e) = doc.elements.get(el) else {
        return false;
    };
    let Some(raw) = (if e.xml {
        e.content_attr(&a.name)
    } else {
        // names are matched case-insensitively in an HTML document, but an SVG element keeps `viewBox`
        e.content_attr(&a.name.to_ascii_lowercase()).or_else(|| {
            e.attrs()
                .find(|(k, _)| k.eq_ignore_ascii_case(&a.name))
                .and_then(|(k, _)| e.content_attr(k))
        })
    }) else {
        return false;
    };
    if a.op == AttrOp::Exists {
        return true;
    }
    let (hay, needle) = if a.case_insensitive {
        (raw.to_ascii_lowercase(), a.value.to_ascii_lowercase())
    } else {
        (raw.to_string(), a.value.clone())
    };
    match a.op {
        AttrOp::Exists => true,
        AttrOp::Equals => hay == needle,
        AttrOp::Includes => !needle.is_empty() && hay.split_whitespace().any(|t| t == needle),
        AttrOp::DashMatch => hay == needle || hay.starts_with(&format!("{needle}-")),
        AttrOp::Prefix => !needle.is_empty() && hay.starts_with(&needle),
        AttrOp::Suffix => !needle.is_empty() && hay.ends_with(&needle),
        AttrOp::Substring => !needle.is_empty() && hay.contains(&needle),
    }
}

fn compound_matches_with(doc: &Document, el_idx: usize, c: &Compound, ms: &MatchState) -> bool {
    let Some(el) = doc.elements.get(el_idx) else {
        return false;
    };
    if let Some(ref t) = c.type_name {
        // an HTML document matches type names case-insensitively whatever the element's namespace (`foreignobject`
        // finds `<foreignObject>`); an XML document is exact
        let ok = if el.xml {
            c.type_raw
                .as_deref()
                .is_some_and(|raw| raw == el.local_name())
        } else {
            el.local_name().eq_ignore_ascii_case(t)
        };
        if !ok {
            return false;
        }
    }
    if let Some(ref id) = c.id {
        if el.id.as_deref() != Some(id.as_str()) {
            return false;
        }
    }
    if !c.classes.iter().all(|class| el.has_class(class)) {
        return false;
    }
    if !c.attrs.iter().all(|a| attr_matches(doc, el_idx, a)) {
        return false;
    }
    c.pseudos.iter().all(|p| pseudo_matches(doc, el_idx, p, ms))
}

fn match_at(doc: &Document, el: usize, sel: &Selector, k: usize, ms: &MatchState) -> bool {
    if !compound_matches_with(doc, el, &sel.compounds[k], ms) {
        return false;
    }
    if k == 0 {
        return true;
    }
    match sel.combinators[k - 1] {
        Combinator::Child => parent_of(doc, el).is_some_and(|p| match_at(doc, p, sel, k - 1, ms)),
        Combinator::Descendant => {
            let mut cur = parent_of(doc, el);
            let mut guard = 0usize;
            while let Some(a) = cur {
                if match_at(doc, a, sel, k - 1, ms) {
                    return true;
                }
                guard += 1;
                if guard > doc.elements.len() {
                    return false;
                }
                cur = parent_of(doc, a);
            }
            false
        }
        Combinator::NextSibling => {
            let sibs = element_siblings(doc, el);
            match sibs.iter().position(|s| *s == el) {
                Some(pos) if pos > 0 => match_at(doc, sibs[pos - 1], sel, k - 1, ms),
                _ => false,
            }
        }
        Combinator::SubsequentSibling => {
            let sibs = element_siblings(doc, el);
            match sibs.iter().position(|s| *s == el) {
                Some(pos) => sibs[..pos]
                    .iter()
                    .any(|s| match_at(doc, *s, sel, k - 1, ms)),
                None => false,
            }
        }
    }
}

/// Does `el_idx` match `sel` while the forced states in `ms` are in effect?
pub fn selector_matches_with(
    doc: &Document,
    el_idx: usize,
    sel: &Selector,
    ms: &MatchState,
) -> bool {
    if sel.compounds.is_empty() {
        return false;
    }
    match_at(doc, el_idx, sel, sel.compounds.len() - 1, ms)
}

/// Does `el_idx` match `sel` with no forced interaction state?
pub fn selector_matches(doc: &Document, el_idx: usize, sel: &Selector) -> bool {
    selector_matches_with(doc, el_idx, sel, &MatchState::NONE)
}

/// A registered custom property: its syntax, whether it inherits and its initial value.
#[derive(Debug, Clone, PartialEq)]
pub struct PropertyDef {
    pub name: String,
    pub syntax: String,
    pub inherits: bool,
    pub initial: Option<String>,
}

/// `document.querySelector` semantics: first document-order match of any member of a
/// (possibly comma-separated) selector list, or `None` if the selector doesn't parse at all
/// or nothing matches. Matches `Document::get_elements_by_tag_name`'s existing convention of
/// not considering the root element itself, only its descendants.
pub fn select_first(doc: &Document, selector: &str) -> Option<usize> {
    let selectors = parse_selector_list(selector);
    if selectors.is_empty() {
        return None;
    }
    let root = doc.document_element?;
    fn find(doc: &Document, parent: usize, selectors: &[Selector]) -> Option<usize> {
        for child in &doc.elements.get(parent)?.node.children {
            if let ChildRef::Element(idx) = *child {
                if doc.elements.get(idx).is_some()
                    && selectors.iter().any(|sel| selector_matches(doc, idx, sel))
                {
                    return Some(idx);
                }
                if let Some(found) = find(doc, idx, selectors) {
                    return Some(found);
                }
            }
        }
        None
    }
    find(doc, root, &selectors)
}

/// `document.querySelectorAll` semantics: every document-order match.
pub fn select_all(doc: &Document, selector: &str) -> Vec<usize> {
    let selectors = parse_selector_list(selector);
    if selectors.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    if let Some(root) = doc.document_element {
        doc.walk_children(root, &mut |idx, _el| {
            if selectors.iter().any(|sel| selector_matches(doc, idx, sel)) {
                out.push(idx);
            }
        });
    }
    out
}

/// True when `classes` contains `wanted` as one whole ASCII-whitespace-separated token,
/// case-insensitively — the same class matching [`selector_matches`] performs.
pub fn has_class(classes: &str, wanted: &str) -> bool {
    classes
        .split_ascii_whitespace()
        .any(|token| token.eq_ignore_ascii_case(wanted))
}

/// Evaluate the bounded child state-toggle selector pattern for one element.
///
/// The pattern is `:not(.show) > .block { display: none }`: the subject is one element,
/// its only tracked ancestor constraint is the immediate parent, and the selector is a
/// child combinator whose left compound is a single `:not()` class. `states` is the
/// caller's finite vocabulary of `(bit, block_class, show_class)`; `parent_shows` is the
/// OR of [`state_shows`] over the parent's class attribute. The element is suppressed
/// when it carries a `block_class` whose paired `show_class` bit the parent lacks.
pub fn state_toggle_hidden(
    element_classes: &str,
    parent_shows: u8,
    states: &[(u8, &str, &str)],
) -> bool {
    states
        .iter()
        .any(|(bit, block, _show)| has_class(element_classes, block) && parent_shows & bit == 0)
}

/// The state bits `classes` carries: bit `i` set when the class list contains the
/// `i`-th state's `show_class`. Used as the parent side of [`state_toggle_hidden`].
pub fn state_shows(classes: &str, states: &[(u8, &str, &str)]) -> u8 {
    states.iter().fold(0, |bits, (bit, _block, show)| {
        if has_class(classes, show) {
            bits | bit
        } else {
            bits
        }
    })
}
