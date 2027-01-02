//! webfold's accessibility rules in axe-core's shape: the rules Lighthouse's accessibility
//! category reads, with axe's rule ids. This file owns `AxeCx`, `RuleDef` and `run`.
//!
//! Lighthouse runs axe-core inside Chrome. Here every rule is a Rust function over webfold's own
//! document, cascade, accessible-name computation and layout. A rule that needs a fact webfold
//! cannot compute returns `Outcome::Incomplete` with the reason; it never passes by default.
//!
//! One owner per file: `aria.rs` (ARIA rules), `names.rs` (names and labels), `structure.rs`
//! (lists, tables, headings, landmarks, language, document) and `visual.rs` (colour, target size,
//! meta tags, media). Each exports `RULES`.
//!
//! **The version this port tracks is axe-core 4.14.0** — the version Lighthouse 13.6.0 depends
//! on — and every rule's `impact` and `tags` are axe-core 4.14.0's, in axe's order. The rule
//! ids, impacts and tags are not written here by hand: `rule_ids.json` is the committed list,
//! generated from axe-core's own rule descriptors (`lib/rules/<file>.json` at the tag `v4.14.0`)
//! by `tools/axe_rule_list.py`, and the tests at the bottom of this file hold the port to it —
//! the count, the id set, and every rule's impact and tags.

use super::artifacts::{Accessibility, AxeNode, AxeRuleResult};
use crate::css::Stylesheet;
use crate::dom::Document;
use crate::layout::ElementRect;

pub mod aria;
pub mod names;
pub mod structure;
pub mod techniques;
pub mod visual;

/// What a rule may read.
pub struct AxeCx<'a> {
    pub doc: &'a Document,
    /// The merged author stylesheet (linked, inline and `style` attributes resolve through it).
    pub sheet: &'a Stylesheet,
    /// Element boxes at the emulated viewport. Empty when layout did not run.
    pub rects: &'a [ElementRect],
    pub viewport_width: i64,
    pub viewport_height: i64,
}

/// What a rule decided.
#[derive(Debug, Clone)]
pub enum Outcome {
    /// Nothing on the page for the rule to test.
    NotApplicable,
    Pass,
    /// At least one node breaks the rule.
    Violation(Vec<AxeNode>),
    /// The rule could not decide for these nodes (the explanation says why).
    Incomplete(Vec<AxeNode>),
}

/// One rule: axe's id, impact and tags, and the function that checks it.
pub struct RuleDef {
    pub id: &'static str,
    /// `minor`, `moderate`, `serious` or `critical`, as axe-core 4.14.0 assigns it.
    pub impact: &'static str,
    pub tags: &'static [&'static str],
    pub check: fn(&AxeCx<'_>) -> Outcome,
}

/// Every rule definition.
pub fn rules() -> Vec<&'static RuleDef> {
    aria::RULES
        .iter()
        .chain(names::RULES)
        .chain(structure::RULES)
        .chain(visual::RULES)
        .collect()
}

/// Run every rule and sort the outcomes into axe's four lists.
pub fn run(cx: &AxeCx<'_>) -> Accessibility {
    let mut out = Accessibility {
        version: "webfold-axe/1".to_string(),
        ..Accessibility::default()
    };
    for rule in rules() {
        match (rule.check)(cx) {
            Outcome::NotApplicable => out.not_applicable.push(rule.id.to_string()),
            Outcome::Pass => out.passes.push(rule.id.to_string()),
            Outcome::Violation(nodes) => out.violations.push(result(rule, nodes)),
            Outcome::Incomplete(nodes) => out.incomplete.push(result(rule, nodes)),
        }
    }
    out.technique_observations = techniques::run(cx);
    out
}

fn result(rule: &RuleDef, nodes: Vec<AxeNode>) -> AxeRuleResult {
    AxeRuleResult {
        id: rule.id.to_string(),
        impact: Some(rule.impact),
        tags: rule.tags.to_vec(),
        help: String::new(),
        nodes,
    }
}

#[cfg(test)]
mod rule_list_tests {
    //! The port against the committed list of axe-core's rules.
    //!
    //! `rule_ids.json` is generated from axe-core 4.14.0's own rule descriptors by
    //! `tools/axe_rule_list.py`; the tests here hold the port to it. Three things are checked:
    //! the rule count, the id set in both directions (a rule axe-core does not ship is as much a
    //! bug as a rule the port forgot), and every rule's impact and tags.

    use super::rules;
    use std::collections::BTreeSet;

    /// The committed list: axe-core's ids, impacts and tags.
    const AXE_RULE_LIST: &str = include_str!("rule_ids.json");

    /// How many rules axe-core 4.14.0 ships.
    const EXPECTED_RULE_COUNT: usize = 105;

    /// The axe-core version the port tracks, and the tag the list is read from.
    const AXE_VERSION: &str = "4.14.0";
    const AXE_TAG: &str = "v4.14.0";

    /// A JSON value, as much of RFC 8259 as the committed rule list uses. The port's core has no
    /// JSON dependency, and the committed list is a file this repository generates itself, so the
    /// test reads it with a reader of its own.
    #[derive(Debug)]
    enum Json {
        /// A string.
        Str(String),
        /// A number, kept as its text.
        Number(String),
        /// An array.
        Array(Vec<Json>),
        /// An object.
        Object(Vec<(String, Json)>),
        /// A literal the committed rule list does not use (`true`, `false`, `null`).
        Literal,
    }

    impl Json {
        /// The value of `key`, when this is an object that has one.
        fn get(&self, key: &str) -> Option<&Json> {
            match self {
                Json::Object(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
                _ => None,
            }
        }

        /// This value as a string.
        fn as_str(&self) -> Option<&str> {
            match self {
                Json::Str(text) => Some(text),
                _ => None,
            }
        }

        /// This value as an array.
        fn as_array(&self) -> Option<&[Json]> {
            match self {
                Json::Array(items) => Some(items),
                _ => None,
            }
        }

        /// This value as a number.
        fn as_number(&self) -> Option<f64> {
            match self {
                Json::Number(text) => text.parse().ok(),
                _ => None,
            }
        }
    }

    /// A reader for the committed rule list.
    struct Parser<'a> {
        bytes: &'a [u8],
        pos: usize,
    }

    impl<'a> Parser<'a> {
        fn new(text: &'a str) -> Self {
            Parser {
                bytes: text.as_bytes(),
                pos: 0,
            }
        }

        /// The whole document.
        fn parse(mut self) -> Json {
            let value = self.value();
            self.whitespace();
            assert_eq!(
                self.pos,
                self.bytes.len(),
                "the committed rule list has text after the document"
            );
            value
        }

        fn whitespace(&mut self) {
            while let Some(b) = self.peek() {
                if b == b' ' || b == b'\t' || b == b'\n' || b == b'\r' {
                    self.pos += 1;
                } else {
                    break;
                }
            }
        }

        fn peek(&self) -> Option<u8> {
            self.bytes.get(self.pos).copied()
        }

        fn next(&mut self) -> u8 {
            let byte = self
                .peek()
                .unwrap_or_else(|| panic!("the committed rule list ends early"));
            self.pos += 1;
            byte
        }

        fn expect(&mut self, want: u8) {
            let byte = self.next();
            assert_eq!(
                byte,
                want,
                "expected {:?} at byte {} of the committed rule list",
                want as char,
                self.pos - 1
            );
        }

        fn literal(&mut self, word: &str) {
            for want in word.bytes() {
                self.expect(want);
            }
        }

        fn value(&mut self) -> Json {
            self.whitespace();
            match self.peek() {
                Some(b'{') => self.object(),
                Some(b'[') => self.array(),
                Some(b'"') => Json::Str(self.string()),
                Some(b't') => {
                    self.literal("true");
                    Json::Literal
                }
                Some(b'f') => {
                    self.literal("false");
                    Json::Literal
                }
                Some(b'n') => {
                    self.literal("null");
                    Json::Literal
                }
                Some(_) => self.number(),
                None => panic!("the committed rule list is empty"),
            }
        }

        fn object(&mut self) -> Json {
            self.expect(b'{');
            let mut fields = Vec::new();
            self.whitespace();
            if self.peek() == Some(b'}') {
                self.pos += 1;
                return Json::Object(fields);
            }
            loop {
                self.whitespace();
                let key = self.string();
                self.whitespace();
                self.expect(b':');
                let value = self.value();
                fields.push((key, value));
                self.whitespace();
                match self.next() {
                    b',' => continue,
                    b'}' => break,
                    other => panic!("unexpected {:?} in an object", other as char),
                }
            }
            Json::Object(fields)
        }

        fn array(&mut self) -> Json {
            self.expect(b'[');
            let mut items = Vec::new();
            self.whitespace();
            if self.peek() == Some(b']') {
                self.pos += 1;
                return Json::Array(items);
            }
            loop {
                let value = self.value();
                items.push(value);
                self.whitespace();
                match self.next() {
                    b',' => continue,
                    b']' => break,
                    other => panic!("unexpected {:?} in an array", other as char),
                }
            }
            Json::Array(items)
        }

        fn string(&mut self) -> String {
            self.expect(b'"');
            let mut text = String::new();
            loop {
                let byte = self.next();
                match byte {
                    b'"' => break,
                    b'\\' => {
                        let escape = self.next();
                        match escape {
                            b'"' => text.push('"'),
                            b'\\' => text.push('\\'),
                            b'/' => text.push('/'),
                            b'b' => text.push('\u{8}'),
                            b'f' => text.push('\u{c}'),
                            b'n' => text.push('\n'),
                            b'r' => text.push('\r'),
                            b't' => text.push('\t'),
                            b'u' => {
                                let hex: String = (0..4).map(|_| self.next() as char).collect();
                                let code = u32::from_str_radix(&hex, 16).expect("a bad \\u escape");
                                text.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                            }
                            other => panic!("unknown escape \\{}", other as char),
                        }
                    }
                    other => text.push(other as char),
                }
            }
            text
        }

        fn number(&mut self) -> Json {
            let start = self.pos;
            while let Some(byte) = self.peek() {
                if byte.is_ascii_digit() || matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E') {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            let text =
                std::str::from_utf8(&self.bytes[start..self.pos]).expect("a number in UTF-8");
            Json::Number(text.to_string())
        }
    }

    /// One rule as the committed list states it.
    struct AxeRule {
        id: String,
        impact: String,
        tags: Vec<String>,
    }

    /// The committed list, parsed.
    fn committed() -> Json {
        Parser::new(AXE_RULE_LIST).parse()
    }

    /// The rules in the committed list.
    fn axe_rules() -> Vec<AxeRule> {
        committed()
            .get("rules")
            .and_then(Json::as_array)
            .expect("the committed rule list has no rules")
            .iter()
            .map(|rule| AxeRule {
                id: rule
                    .get("id")
                    .and_then(Json::as_str)
                    .expect("a rule without an id")
                    .to_string(),
                impact: rule
                    .get("impact")
                    .and_then(Json::as_str)
                    .expect("a rule without an impact")
                    .to_string(),
                tags: rule
                    .get("tags")
                    .and_then(Json::as_array)
                    .expect("a rule without tags")
                    .iter()
                    .map(|tag| {
                        tag.as_str()
                            .expect("a tag that is not a string")
                            .to_string()
                    })
                    .collect(),
            })
            .collect()
    }

    /// The committed list says which axe-core it was read from.
    #[test]
    fn the_committed_list_is_axe_core_4_14_0() {
        let root = committed();
        let provenance = root
            .get("provenance")
            .expect("the committed list has no provenance");
        assert_eq!(
            provenance.get("version").and_then(Json::as_str),
            Some(AXE_VERSION),
            "the committed rule list is not axe-core {AXE_VERSION}'s"
        );
        assert_eq!(
            provenance.get("tag").and_then(Json::as_str),
            Some(AXE_TAG),
            "the committed rule list is not read from the tag {AXE_TAG}"
        );
        let rules = axe_rules();
        assert_eq!(
            rules.len(),
            EXPECTED_RULE_COUNT,
            "the committed rule list holds {} rules, not {}",
            rules.len(),
            EXPECTED_RULE_COUNT
        );
        assert_eq!(
            root.get("count").and_then(Json::as_number),
            Some(EXPECTED_RULE_COUNT as f64),
            "the committed rule list does not count {} rules",
            EXPECTED_RULE_COUNT
        );
        let unique: BTreeSet<&str> = rules.iter().map(|rule| rule.id.as_str()).collect();
        assert_eq!(
            unique.len(),
            rules.len(),
            "the committed rule list repeats a rule id"
        );
    }

    /// The port registers every rule axe-core ships, exactly once, and nothing else.
    #[test]
    fn the_port_registers_every_axe_core_rule() {
        let axe = axe_rules();
        let port = rules();
        let port_ids: Vec<&str> = port.iter().map(|rule| rule.id).collect();

        assert_eq!(
            port_ids.len(),
            EXPECTED_RULE_COUNT,
            "the port registers {} rules, not {EXPECTED_RULE_COUNT}",
            port_ids.len()
        );

        let missing: Vec<&str> = axe
            .iter()
            .filter(|rule| !port_ids.contains(&rule.id.as_str()))
            .map(|rule| rule.id.as_str())
            .collect();
        assert!(
            missing.is_empty(),
            "the port does not register {} of axe-core's rules: {}",
            missing.len(),
            missing.join(", ")
        );

        let extra: Vec<&str> = port_ids
            .iter()
            .filter(|id| !axe.iter().any(|rule| rule.id == **id))
            .copied()
            .collect();
        assert!(
            extra.is_empty(),
            "the port registers {} rules axe-core does not ship: {}",
            extra.len(),
            extra.join(", ")
        );

        let mut seen = BTreeSet::new();
        let repeated: Vec<&str> = port_ids
            .iter()
            .filter(|id| !seen.insert(**id))
            .copied()
            .collect();
        assert!(
            repeated.is_empty(),
            "the port registers {} rules more than once: {}",
            repeated.len(),
            repeated.join(", ")
        );
    }

    /// Every rule carries axe-core's impact and tags, in axe's order. This is the check that
    /// catches a rule left on a stale version's metadata.
    #[test]
    fn every_rule_carries_axe_cores_impact_and_tags() {
        let port = rules();
        for axe_rule in axe_rules() {
            let rule = port
                .iter()
                .find(|rule| rule.id == axe_rule.id)
                .unwrap_or_else(|| panic!("the port does not register {}", axe_rule.id));
            assert_eq!(
                rule.impact, axe_rule.impact,
                "the rule {} has the impact {}, axe-core {} gives it {}",
                axe_rule.id, rule.impact, AXE_VERSION, axe_rule.impact
            );
            let tags: Vec<&str> = rule.tags.to_vec();
            let expected: Vec<&str> = axe_rule.tags.iter().map(|tag| tag.as_str()).collect();
            assert_eq!(
                tags, expected,
                "the rule {} has the tags {:?}, axe-core {} gives it {:?}",
                axe_rule.id, tags, AXE_VERSION, expected
            );
        }
    }
}
