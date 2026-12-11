//! The legacy-JavaScript signatures: core-js polyfill modules and Babel transform helpers, and the
//! bytes each is estimated to cost. Lighthouse 13.6.0 detects these with its full table (about 260
//! polyfills, from `polyfill-module-data.json` and `polyfill-graph-data.json`) and with regular
//! expressions. This is the compact subset of the most common ones, matched by substring, so the
//! estimate for a script is lower than Lighthouse's when a polyfill is not listed here.
//!
//! The polyfill byte estimates are the summed sizes of each polyfill's core-js modules in the graph
//! data. Lighthouse counts each module once across all polyfills; this table does not, so the sum
//! can run over for scripts that match several polyfills that share modules. The total is capped
//! at Lighthouse's `maxSize` for the graph.

/// A core-js polyfill: the module ids its bundles name, and the bytes those modules cost.
pub(super) struct Polyfill {
    pub name: &'static str,
    pub modules: &'static [&'static str],
    pub bytes: u64,
}

/// The polyfills in the table, with their core-js modules and graph sizes.
pub(super) const POLYFILLS: &[Polyfill] = &[
    Polyfill {
        name: "Array.from",
        modules: &["es.array.from"],
        bytes: 35_636,
    },
    Polyfill {
        name: "Array.prototype.at",
        modules: &["es.array.at", "esnext.array.at"],
        bytes: 30_193,
    },
    Polyfill {
        name: "Array.prototype.flat",
        modules: &["es.array.flat"],
        bytes: 32_120,
    },
    Polyfill {
        name: "Object.assign",
        modules: &["es.object.assign"],
        bytes: 28_206,
    },
    Polyfill {
        name: "Object.entries",
        modules: &["es.object.entries"],
        bytes: 28_562,
    },
    Polyfill {
        name: "Object.values",
        modules: &["es.object.values"],
        bytes: 28_557,
    },
    Polyfill {
        name: "Object.fromEntries",
        modules: &["es.object.from-entries"],
        bytes: 31_645,
    },
    Polyfill {
        name: "Object.getOwnPropertyDescriptors",
        modules: &["es.object.get-own-property-descriptors"],
        bytes: 27_340,
    },
    Polyfill {
        name: "Reflect.ownKeys",
        modules: &["es.reflect.own-keys"],
        bytes: 26_319,
    },
    Polyfill {
        name: "String.prototype.includes",
        modules: &["es.string.includes"],
        bytes: 28_863,
    },
    Polyfill {
        name: "String.prototype.trimEnd",
        modules: &["es.string.trim-end"],
        bytes: 29_173,
    },
];

/// The cap on the summed polyfill estimate (`graph.maxSize` in Lighthouse's graph data).
pub(super) const MAX_POLYFILL_BYTES: u64 = 163_427;

/// One match: the signature's name and where its first occurrence starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Found {
    pub name: &'static str,
    pub line: u32,
    pub column: u32,
}

/// What a script matched, and the bytes the matches are estimated to waste.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Detection {
    pub matches: Vec<Found>,
    pub estimated_bytes: u64,
}

/// Babel's class helper message and its per-call estimate.
const CLASSES_MESSAGE: &str = "Cannot call a class as a function";
const CLASS_CHECK: &str = "_classCallCheck";
/// Babel's regenerator runtime, and its per-use estimate.
const REGENERATOR_MESSAGES: [&str; 2] = ["Generator is already running", "regeneratorRuntime"];
const REGENERATOR_USE_BYTES: u64 = 80;
/// Babel's spread helper message, its base estimate and its per-use estimate.
const SPREAD_MESSAGE: &str = "Invalid attempt to spread non-iterable instance";
const SPREAD_BASE_BYTES: u64 = 1169;
const SPREAD_CALL: &str = ".apply(void 0,";
const SPREAD_HELPER: &str = "_toConsumableArray";

/// Detects the signatures in one script's source and estimates the bytes they waste.
pub(super) fn detect(content: &str) -> Detection {
    let mut matches = Vec::new();
    let mut estimated = 0_u64;

    let mut polyfill_bytes = 0_u64;
    for polyfill in POLYFILLS {
        let first = polyfill
            .modules
            .iter()
            .flat_map(|m| [format!("\"{m}\""), format!("\"{m}.js\"")])
            .filter_map(|needle| content.find(&needle))
            .min();
        if let Some(pos) = first {
            matches.push(found(content, pos, polyfill.name));
            polyfill_bytes += polyfill.bytes;
        }
    }
    estimated += polyfill_bytes.min(MAX_POLYFILL_BYTES);

    if let Some(pos) = content.find(CLASSES_MESSAGE) {
        matches.push(found(content, pos, "@babel/plugin-transform-classes"));
        // Lighthouse counts the helper call as `_classCallCheck()`, two characters longer.
        let uses = content.matches(CLASS_CHECK).count() as i64;
        let bytes = 1000 + (uses - 1) * (CLASS_CHECK.len() as i64 + 2);
        estimated += bytes.max(0) as u64;
    }
    if let Some(pos) = REGENERATOR_MESSAGES
        .iter()
        .filter_map(|m| content.find(m))
        .min()
    {
        matches.push(found(content, pos, "@babel/plugin-transform-regenerator"));
        estimated += regenerator_uses(content) * REGENERATOR_USE_BYTES;
    }
    if let Some(pos) = content.find(SPREAD_MESSAGE) {
        matches.push(found(content, pos, "@babel/plugin-transform-spread"));
        estimated += SPREAD_BASE_BYTES + spread_uses(content) * (SPREAD_HELPER.len() as u64 + 2);
    }

    Detection {
        matches,
        estimated_bytes: estimated,
    }
}

fn found(content: &str, pos: usize, name: &'static str) -> Found {
    let before = &content[..pos];
    let line = before.matches('\n').count();
    let line_start = before.rfind('\n').map_or(0, |i| i + 1);
    Found {
        name,
        line: line as u32,
        column: (pos - line_start) as u32,
    }
}

/// Uses of the regenerator runtime: `regeneratorRuntime`, an optional `(` and `)`, then `.wrap` or
/// `.awrap`.
fn regenerator_uses(content: &str) -> u64 {
    const NAME: &str = "regeneratorRuntime";
    let mut uses = 0_u64;
    for (pos, _) in content.match_indices(NAME) {
        let mut rest = &content[pos + NAME.len()..];
        rest = rest.strip_prefix('(').unwrap_or(rest);
        rest = rest.strip_prefix(')').unwrap_or(rest);
        if let Some(after_dot) = rest.strip_prefix('.') {
            let after_a = after_dot.strip_prefix('a').unwrap_or(after_dot);
            if after_a.starts_with("wrap") {
                uses += 1;
            }
        }
    }
    uses
}

/// Calls of the spread helper: `.apply(void 0,`, one optional space, then `_toConsumableArray`.
fn spread_uses(content: &str) -> u64 {
    let mut uses = 0_u64;
    for (pos, _) in content.match_indices(SPREAD_CALL) {
        let mut rest = &content[pos + SPREAD_CALL.len()..];
        rest = rest.strip_prefix(' ').unwrap_or(rest);
        if rest.starts_with(SPREAD_HELPER) {
            uses += 1;
        }
    }
    uses
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_core_js_module_id_is_a_polyfill_match() {
        let source = r#"var a = e("es.array.from"); b(e, "es.object.assign.js");"#;
        let d = detect(source);
        let names: Vec<&str> = d.matches.iter().map(|m| m.name).collect();
        assert_eq!(names, ["Array.from", "Object.assign"]);
        assert_eq!(d.estimated_bytes, 35_636 + 28_206);
    }

    #[test]
    fn a_plain_script_matches_nothing() {
        let d = detect("function add(a, b) { return a + b; }");
        assert!(d.matches.is_empty());
        assert_eq!(d.estimated_bytes, 0);
    }

    #[test]
    fn babel_class_helper_is_estimated_from_its_uses() {
        let source = "throw new TypeError(\"Cannot call a class as a function\"); _classCallCheck(this, A); _classCallCheck(this, B);";
        let d = detect(source);
        assert_eq!(d.matches[0].name, "@babel/plugin-transform-classes");
        // 1000 + (2 - 1) * 17 (`_classCallCheck()`)
        assert_eq!(d.estimated_bytes, 1017);
    }

    #[test]
    fn regenerator_and_spread_count_their_calls() {
        let regen = "regeneratorRuntime().wrap(function(){}); regeneratorRuntime.awrap(x); regeneratorRuntime.x;";
        assert_eq!(regenerator_uses(regen), 2);
        let spread = "Invalid attempt to spread non-iterable instance; a.apply(void 0, _toConsumableArray(b)); c.apply(void 0,_toConsumableArray(d));";
        assert_eq!(spread_uses(spread), 2);
        let d = detect(spread);
        assert_eq!(d.matches[0].name, "@babel/plugin-transform-spread");
        assert_eq!(d.estimated_bytes, 1169 + 2 * 20);
    }

    #[test]
    fn match_position_is_line_and_column() {
        let d = detect("var x;\n  var y = e(\"es.object.values\");");
        assert_eq!(d.matches[0].line, 1);
        assert_eq!(d.matches[0].column, 12);
    }
}
