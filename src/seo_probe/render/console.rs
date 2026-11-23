//! Console calls and script failures, read from the runtime's own records.
//!
//! The runtime reports a thrown value as `Name: message` (`TypeError: ...`). A script the runtime cannot
//! parse, or a feature it lacks, is reported without an error name. Only the first kind is a page exception:
//! the second is a gap in webfold, so it goes to `unsupported_features` and never to `js_errors`.

use super::facts::ConsoleEntry;
use crate::cdp::Js;

/// Error names the runtime reports for a thrown error value.
const ERROR_NAMES: [&str; 8] = [
    "Error",
    "TypeError",
    "ReferenceError",
    "RangeError",
    "SyntaxError",
    "EvalError",
    "URIError",
    "AggregateError",
];

/// What a failed script evaluation means.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Failure {
    /// The page threw. The text is `Name: message`.
    Exception(String),
    /// The runtime could not run the code. Not a page error.
    Unsupported(String),
}

/// Sort a failure text from the runtime into a page exception or a runtime gap.
pub(super) fn classify(message: &str) -> Failure {
    // Timer callbacks and event handlers report a throw as `Uncaught <text>`.
    let text = message.strip_prefix("Uncaught ").unwrap_or(message);
    match text.split_once(": ") {
        Some((name, _)) if ERROR_NAMES.contains(&name) => Failure::Exception(text.to_string()),
        _ => Failure::Unsupported(message.to_string()),
    }
}

/// The console entry for one console call, given the runtime's level name and its arguments.
pub(super) fn console_entry(level: &str, args: &[Js], url: Option<&str>) -> ConsoleEntry {
    let (level, source) = match level {
        "error" => ("error", "console.error"),
        "warning" | "warn" => ("warning", "console.warn"),
        "info" => ("info", "console.log"),
        "debug" => ("debug", "console.log"),
        _ => ("log", "console.log"),
    };
    ConsoleEntry {
        level: level.to_string(),
        source: source.to_string(),
        text: args.iter().map(js_text).collect::<Vec<_>>().join(" "),
        url: url.map(str::to_string),
        line: None,
    }
}

/// The exception entry for an uncaught failure.
pub(super) fn exception_entry(text: &str, url: Option<&str>) -> ConsoleEntry {
    ConsoleEntry {
        level: "error".to_string(),
        source: "exception".to_string(),
        text: text.to_string(),
        url: url.map(str::to_string),
        line: None,
    }
}

/// A script value as the text a console line shows.
pub(super) fn js_text(value: &Js) -> String {
    match value {
        Js::Undef => "undefined".to_string(),
        Js::Null => "null".to_string(),
        Js::Bool(b) => b.to_string(),
        Js::Num(n) => {
            if n.is_nan() {
                "NaN".to_string()
            } else if n.fract() == 0.0 && n.abs() < 1e21 {
                format!("{n:.0}")
            } else {
                n.to_string()
            }
        }
        Js::BigInt(s) => format!("{s}n"),
        Js::Str(s) => s.clone(),
        Js::Array(items) | Js::Set(items) => {
            let inner: Vec<String> = items.iter().map(js_text).collect();
            format!("[{}]", inner.join(", "))
        }
        Js::Typed(name, items) => {
            let inner: Vec<String> = items.iter().map(js_text).collect();
            format!("{name}({})", inner.join(", "))
        }
        Js::Object(fields) => {
            let inner: Vec<String> = fields
                .iter()
                .map(|(k, v)| format!("{k}: {}", js_text(v)))
                .collect();
            format!("{{{}}}", inner.join(", "))
        }
        Js::Map(pairs) => {
            let inner: Vec<String> = pairs
                .iter()
                .map(|(k, v)| format!("{} => {}", js_text(k), js_text(v)))
                .collect();
            format!("Map({})", inner.join(", "))
        }
        Js::Error { name, message } => format!("{name}: {message}"),
        Js::Element(_) => "[object HTMLElement]".to_string(),
        Js::Text(_) => "[object Text]".to_string(),
        Js::Document => "[object HTMLDocument]".to_string(),
        Js::Window => "[object Window]".to_string(),
        Js::Func => "function".to_string(),
        Js::Promise => "[object Promise]".to_string(),
        Js::Ref(_) | Js::HandleRef(_) => "[circular]".to_string(),
        Js::Injected | Js::Utility | Js::PuppeteerUtil | Js::Opaque => {
            "[object Object]".to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_errors_are_exceptions_and_unnamed_text_is_a_gap() {
        assert_eq!(
            classify("TypeError: Cannot read properties of null"),
            Failure::Exception("TypeError: Cannot read properties of null".to_string())
        );
        assert_eq!(
            classify("Uncaught RangeError: too deep"),
            Failure::Exception("RangeError: too deep".to_string())
        );
        assert_eq!(
            classify("cannot parse function: unexpected token"),
            Failure::Unsupported("cannot parse function: unexpected token".to_string())
        );
        assert_eq!(
            classify("setting `domain` on Document"),
            Failure::Unsupported("setting `domain` on Document".to_string())
        );
    }

    #[test]
    fn console_levels_map_to_sources() {
        let e = console_entry("error", &[Js::Str("bad".into())], None);
        assert_eq!(
            (e.level.as_str(), e.source.as_str()),
            ("error", "console.error")
        );
        let w = console_entry("warning", &[Js::Str("w".into())], None);
        assert_eq!(
            (w.level.as_str(), w.source.as_str()),
            ("warning", "console.warn")
        );
        let l = console_entry("log", &[Js::Str("hi".into()), Js::Num(2.0)], None);
        assert_eq!(
            (l.level.as_str(), l.source.as_str(), l.text.as_str()),
            ("log", "console.log", "hi 2")
        );
    }
}
