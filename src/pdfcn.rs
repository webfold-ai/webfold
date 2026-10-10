//! Native PDF document templates and components.
//!
//! `pdfcn` is the Bedrock implementation of the useful PDFcn boundary: a small
//! indentation language, data-driven composition, print components, and PDF
//! bytes without a browser process. The template is translated once into HTML
//! and lowered through [`crate::htmlfold`]; there is no second HTML parser,
//! JavaScript runtime, or network fetch in the render path. The translation
//! seam follows `yoneda_translation_is_application`.

use std::{
    fmt,
    path::{Component, Path, PathBuf},
};

use serde_json::{Map, Value};

/// A template attribute value. Expressions are kept separate from literals
/// until a render context is available.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PdfAttrValue {
    /// A quoted or unquoted template literal; `{{ path }}` spans are resolved
    /// when the node is rendered.
    Literal(String),
    /// A complete `{{ expression }}` binding.
    Expr(String),
}

/// One attribute in a [`PdfNode`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfAttr {
    /// Attribute name, such as `title`, `class`, or `rows`.
    pub name: String,
    /// Literal or expression value.
    pub value: PdfAttrValue,
}

/// The parsed PDFcn document tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PdfNode {
    /// A lowercase tag (`%p`, `.grid`, or `#summary`).
    Element {
        /// HTML tag name.
        tag: String,
        /// Optional `#id` suffix.
        id: Option<String>,
        /// Dot-suffix classes.
        classes: Vec<String>,
        /// Parsed attributes.
        attrs: Vec<PdfAttr>,
        /// Nested nodes.
        children: Vec<PdfNode>,
    },
    /// An uppercase registered component (`%InvoiceTable`, `%Card`, ...).
    Component {
        /// Registry name.
        name: String,
        /// Component attributes.
        attrs: Vec<PdfAttr>,
        /// Nested nodes.
        children: Vec<PdfNode>,
    },
    /// Plain text, including unresolved `{{ expression }}` spans.
    Text(String),
    /// `- for item in items`.
    For {
        /// Binding name.
        binding: String,
        /// Iterable expression.
        iterable: String,
        /// Loop body.
        body: Vec<PdfNode>,
    },
    /// `- if` / `- elif` / `- else`.
    If {
        /// Condition/body branches in source order.
        branches: Vec<(String, Vec<PdfNode>)>,
        /// Optional fallback body.
        else_body: Option<Vec<PdfNode>>,
    },
    /// `- include "partial.haml"`.
    Include {
        /// Partial name supplied to a [`PartialLoader`].
        path: String,
    },
    /// `- set name = expression`.
    Set {
        /// Binding name.
        name: String,
        /// Value expression.
        expr: String,
    },
}

/// A parsed template ready to render repeatedly with different JSON data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfTemplate {
    /// Root nodes in source order.
    pub nodes: Vec<PdfNode>,
}

impl PdfTemplate {
    /// Parse an indentation-based PDFcn template.
    pub fn parse(source: &str) -> Result<Self, TemplateError> {
        let mut lines = Vec::new();
        for (index, raw) in source.lines().enumerate() {
            if raw.trim().is_empty() {
                continue;
            }
            let leading = raw.len() - raw.trim_start_matches([' ', '\t']).len();
            if raw[..leading].contains('\t') {
                return Err(TemplateError::Tabs { line: index + 1 });
            }
            let content = raw.trim_start_matches(' ');
            lines.push((raw.len() - content.len(), index + 1, content.trim_end()));
        }
        let indent = lines.first().map_or(0, |line| line.0);
        let mut cursor = Cursor {
            lines: &lines,
            pos: 0,
        };
        Ok(Self {
            nodes: cursor.parse_siblings(indent)?,
        })
    }
}

/// Parse failures with source line numbers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TemplateError {
    /// Tabs are rejected so indentation has one unambiguous meaning.
    Tabs { line: usize },
    /// A child was indented without a parent at the expected level.
    UnexpectedIndent {
        /// Source line.
        line: usize,
        /// Expected indentation.
        expected: usize,
        /// Actual indentation.
        found: usize,
    },
    /// A line could not be parsed.
    Malformed { line: usize, message: String },
    /// A directive is not part of the supported template language.
    UnknownDirective { line: usize, keyword: String },
}

impl fmt::Display for TemplateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Tabs { line } => write!(f, "line {line}: indentation must use spaces"),
            Self::UnexpectedIndent {
                line,
                expected,
                found,
            } => write!(
                f,
                "line {line}: unexpected indentation (expected {expected}, found {found})"
            ),
            Self::Malformed { line, message } => write!(f, "line {line}: {message}"),
            Self::UnknownDirective { line, keyword } => {
                write!(f, "line {line}: unknown directive '- {keyword}'")
            }
        }
    }
}

impl std::error::Error for TemplateError {}

struct Cursor<'a> {
    lines: &'a [(usize, usize, &'a str)],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn peek_indent(&self) -> Option<usize> {
        self.lines.get(self.pos).map(|line| line.0)
    }

    fn parse_siblings(&mut self, indent: usize) -> Result<Vec<PdfNode>, TemplateError> {
        let mut nodes = Vec::new();
        while let Some(current) = self.peek_indent() {
            if current < indent {
                break;
            }
            let (found, line, content) = self.lines[self.pos];
            if found > indent {
                return Err(TemplateError::UnexpectedIndent {
                    line,
                    expected: indent,
                    found,
                });
            }
            self.pos += 1;
            nodes.push(self.parse_node(content, indent, line)?);
        }
        Ok(nodes)
    }

    fn parse_children(&mut self, parent_indent: usize) -> Result<Vec<PdfNode>, TemplateError> {
        match self.peek_indent() {
            Some(indent) if indent > parent_indent => self.parse_siblings(indent),
            _ => Ok(Vec::new()),
        }
    }

    fn parse_node(
        &mut self,
        content: &str,
        indent: usize,
        line: usize,
    ) -> Result<PdfNode, TemplateError> {
        if let Some(rest) = content.strip_prefix("- ") {
            let (keyword, tail) = rest.split_once(' ').unwrap_or((rest, ""));
            return match keyword {
                "for" => {
                    let Some((binding, iterable)) = tail.split_once(" in ") else {
                        return Err(TemplateError::Malformed {
                            line,
                            message: "expected '- for <name> in <expression>'".to_string(),
                        });
                    };
                    Ok(PdfNode::For {
                        binding: binding.trim().to_string(),
                        iterable: iterable.trim().to_string(),
                        body: self.parse_children(indent)?,
                    })
                }
                "if" => {
                    let mut branches =
                        vec![(tail.trim().to_string(), self.parse_children(indent)?)];
                    let mut else_body = None;
                    while let Some((next_indent, next_line, next_content)) =
                        self.lines.get(self.pos).copied()
                    {
                        if next_indent != indent {
                            break;
                        }
                        let Some(directive) = next_content.strip_prefix("- ") else {
                            break;
                        };
                        let (next_keyword, next_tail) =
                            directive.split_once(' ').unwrap_or((directive, ""));
                        match next_keyword {
                            "elif" => {
                                self.pos += 1;
                                branches.push((
                                    next_tail.trim().to_string(),
                                    self.parse_children(indent)?,
                                ));
                            }
                            "else" => {
                                self.pos += 1;
                                else_body = Some(self.parse_children(indent)?);
                                break;
                            }
                            _ => {
                                let _ = next_line;
                                break;
                            }
                        }
                        let _ = next_line;
                    }
                    Ok(PdfNode::If {
                        branches,
                        else_body,
                    })
                }
                "include" => Ok(PdfNode::Include {
                    path: tail.trim().trim_matches('"').to_string(),
                }),
                "set" => {
                    let Some((name, expr)) = tail.split_once('=') else {
                        return Err(TemplateError::Malformed {
                            line,
                            message: "expected '- set <name> = <expression>'".to_string(),
                        });
                    };
                    Ok(PdfNode::Set {
                        name: name.trim().to_string(),
                        expr: expr.trim().to_string(),
                    })
                }
                _ => Err(TemplateError::UnknownDirective {
                    line,
                    keyword: keyword.to_string(),
                }),
            };
        }

        if content.starts_with('%') || content.starts_with('.') || content.starts_with('#') {
            let parsed = parse_tag(content, line)?;
            let mut children = self.parse_children(indent)?;
            if !parsed.inline.is_empty() {
                children.insert(0, PdfNode::Text(parsed.inline));
            }
            if parsed.tag.chars().next().is_some_and(char::is_uppercase) {
                Ok(PdfNode::Component {
                    name: parsed.tag,
                    attrs: parsed.attrs,
                    children,
                })
            } else {
                Ok(PdfNode::Element {
                    tag: parsed.tag,
                    id: parsed.id,
                    classes: parsed.classes,
                    attrs: parsed.attrs,
                    children,
                })
            }
        } else {
            Ok(PdfNode::Text(content.to_string()))
        }
    }
}

struct ParsedTag {
    tag: String,
    id: Option<String>,
    classes: Vec<String>,
    attrs: Vec<PdfAttr>,
    inline: String,
}

fn parse_tag(source: &str, line: usize) -> Result<ParsedTag, TemplateError> {
    let mut rest = source;
    let mut tag = "div".to_string();
    if let Some(after) = rest.strip_prefix('%') {
        let end = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == ':'))
            .unwrap_or(after.len());
        if end == 0 {
            return Err(TemplateError::Malformed {
                line,
                message: "tag name is missing after '%'".to_string(),
            });
        }
        tag = after[..end].to_string();
        rest = &after[end..];
    }
    let mut id = None;
    let mut classes = Vec::new();
    loop {
        let Some(after) = rest.strip_prefix('.') else {
            if let Some(after) = rest.strip_prefix('#') {
                let end = after
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
                    .unwrap_or(after.len());
                if end == 0 {
                    return Err(TemplateError::Malformed {
                        line,
                        message: "id is missing after '#'".to_string(),
                    });
                }
                id = Some(after[..end].to_string());
                rest = &after[end..];
                continue;
            }
            break;
        };
        let end = after
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '_'))
            .unwrap_or(after.len());
        if end == 0 {
            return Err(TemplateError::Malformed {
                line,
                message: "class name is missing after '.'".to_string(),
            });
        }
        classes.push(after[..end].to_string());
        rest = &after[end..];
    }
    let (attrs, after_attrs) = if rest.starts_with('(') {
        let end = matching_paren(rest).ok_or_else(|| TemplateError::Malformed {
            line,
            message: "unterminated attribute list".to_string(),
        })?;
        (parse_attrs(&rest[1..end], line)?, &rest[end + 1..])
    } else {
        (Vec::new(), rest)
    };
    Ok(ParsedTag {
        tag,
        id,
        classes,
        attrs,
        inline: after_attrs.trim().to_string(),
    })
}

fn matching_paren(source: &str) -> Option<usize> {
    let mut quote = None;
    let mut depth = 0usize;
    for (index, ch) in source.char_indices() {
        match (quote, ch) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(ch),
            (None, '(') => depth += 1,
            (None, ')') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_attrs(source: &str, line: usize) -> Result<Vec<PdfAttr>, TemplateError> {
    let mut attrs = Vec::new();
    let mut cursor = 0usize;
    while cursor < source.len() {
        while cursor < source.len()
            && (source.as_bytes()[cursor].is_ascii_whitespace()
                || source.as_bytes()[cursor] == b',')
        {
            cursor += 1;
        }
        if cursor >= source.len() {
            break;
        }
        let name_start = cursor;
        while cursor < source.len()
            && !source.as_bytes()[cursor].is_ascii_whitespace()
            && source.as_bytes()[cursor] != b'='
            && source.as_bytes()[cursor] != b','
        {
            cursor += 1;
        }
        let name = source[name_start..cursor].trim();
        if name.is_empty() {
            return Err(TemplateError::Malformed {
                line,
                message: "attribute name is missing".to_string(),
            });
        }
        while cursor < source.len() && source.as_bytes()[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        let value = if cursor < source.len() && source.as_bytes()[cursor] == b'=' {
            cursor += 1;
            while cursor < source.len() && source.as_bytes()[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if source[cursor..].starts_with("{{") {
                let end = source[cursor + 2..]
                    .find("}}")
                    .map(|index| cursor + 2 + index)
                    .ok_or_else(|| TemplateError::Malformed {
                        line,
                        message: "unterminated attribute expression".to_string(),
                    })?;
                let expr = source[cursor + 2..end].trim().to_string();
                cursor = end + 2;
                PdfAttrValue::Expr(expr)
            } else if source.as_bytes().get(cursor) == Some(&b'"')
                || source.as_bytes().get(cursor) == Some(&b'\'')
            {
                let quote = source.as_bytes()[cursor] as char;
                cursor += 1;
                let value_start = cursor;
                while cursor < source.len() && source.as_bytes()[cursor] as char != quote {
                    cursor += 1;
                }
                if cursor >= source.len() {
                    return Err(TemplateError::Malformed {
                        line,
                        message: "unterminated quoted attribute".to_string(),
                    });
                }
                let value = source[value_start..cursor].to_string();
                cursor += 1;
                PdfAttrValue::Literal(value)
            } else {
                let value_start = cursor;
                while cursor < source.len()
                    && !source.as_bytes()[cursor].is_ascii_whitespace()
                    && source.as_bytes()[cursor] != b','
                {
                    cursor += 1;
                }
                PdfAttrValue::Literal(source[value_start..cursor].to_string())
            }
        } else {
            PdfAttrValue::Literal("true".to_string())
        };
        attrs.push(PdfAttr {
            name: name.to_string(),
            value,
        });
    }
    Ok(attrs)
}

/// A partial resolver. It has no filesystem semantics by default, which keeps
/// server renders local and makes the data boundary explicit.
pub trait PartialLoader {
    /// Load and parse one named partial.
    fn load(&self, path: &str) -> Result<PdfTemplate, RenderError>;
}

/// A loader that rejects includes.
pub struct NoPartials;

impl PartialLoader for NoPartials {
    fn load(&self, path: &str) -> Result<PdfTemplate, RenderError> {
        Err(RenderError::PartialNotFound(path.to_string()))
    }
}

/// A filesystem partial loader for trusted local builds and the `pdffold`
/// command. Relative normal paths are resolved below `base_dir`; absolute
/// paths, `..`, and symlink escapes are rejected. The public render function
/// still defaults to [`NoPartials`], so rendering untrusted input never gains
/// implicit filesystem access.
pub struct FsPartials {
    base_dir: PathBuf,
}

impl FsPartials {
    /// Create a loader rooted at `base_dir`.
    pub fn new(base_dir: impl Into<PathBuf>) -> Self {
        Self {
            base_dir: base_dir.into(),
        }
    }

    fn resolve(&self, path: &str) -> Option<PathBuf> {
        let relative = Path::new(path);
        if relative.as_os_str().is_empty()
            || relative
                .components()
                .any(|component| !matches!(component, Component::Normal(_)))
        {
            return None;
        }
        let base = self.base_dir.canonicalize().ok()?;
        let full = base.join(relative).canonicalize().ok()?;
        if full.starts_with(&base) {
            Some(full)
        } else {
            None
        }
    }
}

impl PartialLoader for FsPartials {
    fn load(&self, path: &str) -> Result<PdfTemplate, RenderError> {
        let full = self
            .resolve(path)
            .ok_or_else(|| RenderError::PartialNotFound(path.to_string()))?;
        let source = std::fs::read_to_string(&full)
            .map_err(|_| RenderError::PartialNotFound(path.to_string()))?;
        PdfTemplate::parse(&source).map_err(RenderError::Template)
    }
}

/// An in-memory partial registry for trusted application bundles.
#[derive(Clone, Debug, Default)]
pub struct Partials {
    entries: Vec<(String, PdfTemplate)>,
}

impl Partials {
    /// Parse and add a partial under `path`.
    pub fn insert(&mut self, path: impl Into<String>, source: &str) -> Result<(), TemplateError> {
        self.entries
            .push((path.into(), PdfTemplate::parse(source)?));
        Ok(())
    }
}

impl PartialLoader for Partials {
    fn load(&self, path: &str) -> Result<PdfTemplate, RenderError> {
        self.entries
            .iter()
            .find(|(name, _)| name == path)
            .map(|(_, template)| template.clone())
            .ok_or_else(|| RenderError::PartialNotFound(path.to_string()))
    }
}

/// Errors produced after parsing, while resolving data or lowering to PDF.
#[derive(Debug)]
pub enum RenderError {
    /// The template could not be parsed.
    Template(TemplateError),
    /// An expression could not be resolved.
    Expression(String),
    /// A `- for` expression did not produce an array.
    NotIterable(String),
    /// An include was not available from the supplied loader.
    PartialNotFound(String),
    /// The HTML/PDF substrate rejected the document.
    Pdf(String),
    /// A component whose meaning is entirely interactive was used in a
    /// static document.
    InteractiveOnly { component: String },
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Template(error) => error.fmt(f),
            Self::Expression(error) => write!(f, "expression error: {error}"),
            Self::NotIterable(expr) => write!(f, "'{expr}' did not evaluate to an array"),
            Self::PartialNotFound(path) => write!(f, "partial '{path}' was not found"),
            Self::Pdf(error) => write!(f, "PDF render error: {error}"),
            Self::InteractiveOnly { component } => write!(
                f,
                "{component}: interactive-only, unsupported in static PDF output"
            ),
        }
    }
}

impl std::error::Error for RenderError {}

impl From<TemplateError> for RenderError {
    fn from(error: TemplateError) -> Self {
        Self::Template(error)
    }
}

/// Options for the native PDF lowering path.
#[derive(Clone, Debug, Default)]
pub struct PdfRenderOptions {
    /// Base directory for caller-supplied relative images.
    pub base_dir: Option<PathBuf>,
    /// Optional TTF/OTF bytes to embed and subset.
    pub font_bytes: Option<Vec<u8>>,
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_some_and(|value| value != 0.0),
        Value::String(value) => !value.is_empty(),
        Value::Array(value) => !value.is_empty(),
        Value::Object(value) => !value.is_empty(),
    }
}

fn display_value(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::Bool(value) => value.to_string(),
        Value::Number(value) => value.to_string(),
        Value::String(value) => value.clone(),
        other => other.to_string(),
    }
}

fn lookup_path<'a>(context: &'a Value, expression: &str) -> Option<&'a Value> {
    let mut current = context;
    for part in expression.split('.') {
        let mut name = part;
        while let Some(start) = name.find('[') {
            let end = name[start..].find(']')? + start;
            if start > 0 {
                current = current.get(&name[..start])?;
            }
            let index = name[start + 1..end].parse::<usize>().ok()?;
            current = current.get(index)?;
            name = &name[end + 1..];
        }
        if !name.is_empty() {
            current = current.get(name)?;
        }
    }
    Some(current)
}

fn eval_expr(context: &Value, raw: &str) -> Result<Value, RenderError> {
    let expression = raw.trim();
    for operator in [" or ", " and "] {
        if let Some((left, right)) = expression.split_once(operator) {
            let left = eval_expr(context, left)?;
            let right = eval_expr(context, right)?;
            return Ok(Value::Bool(if operator.trim() == "or" {
                truthy(&left) || truthy(&right)
            } else {
                truthy(&left) && truthy(&right)
            }));
        }
    }
    if let Some(rest) = expression.strip_prefix("not ") {
        return Ok(Value::Bool(!truthy(&eval_expr(context, rest)?)));
    }
    for operator in ["!=", ">=", "<=", "==", ">", "<"] {
        if let Some((left, right)) = expression.split_once(operator) {
            let left = eval_expr(context, left)?;
            let right = eval_expr(context, right)?;
            let result = match operator {
                "==" => left == right,
                "!=" => left != right,
                ">" | "<" | ">=" | "<=" => {
                    let (Some(left), Some(right)) = (left.as_f64(), right.as_f64()) else {
                        return Err(RenderError::Expression(
                            "ordered comparisons require numbers".to_string(),
                        ));
                    };
                    match operator {
                        ">" => left > right,
                        "<" => left < right,
                        ">=" => left >= right,
                        _ => left <= right,
                    }
                }
                _ => false,
            };
            return Ok(Value::Bool(result));
        }
    }
    if expression == "true" {
        return Ok(Value::Bool(true));
    }
    if expression == "false" {
        return Ok(Value::Bool(false));
    }
    if expression == "null" {
        return Ok(Value::Null);
    }
    if let Some(string) = expression
        .strip_prefix('"')
        .and_then(|value| value.strip_suffix('"'))
        .or_else(|| {
            expression
                .strip_prefix('\'')
                .and_then(|value| value.strip_suffix('\''))
        })
    {
        return Ok(Value::String(string.to_string()));
    }
    if let Ok(number) = expression.parse::<f64>() {
        return serde_json::Number::from_f64(number)
            .map(Value::Number)
            .ok_or_else(|| RenderError::Expression(expression.to_string()));
    }
    if let Some(length_expr) = expression.strip_suffix("|length") {
        let value = eval_expr(context, length_expr.trim())?;
        return Ok(Value::Number(serde_json::Number::from(match value {
            Value::Array(items) => items.len() as u64,
            Value::Object(items) => items.len() as u64,
            Value::String(value) => value.chars().count() as u64,
            _ => 0,
        })));
    }
    lookup_path(context, expression)
        .cloned()
        .ok_or_else(|| RenderError::Expression(expression.to_string()))
}

fn interpolate(context: &Value, source: &str) -> Result<String, RenderError> {
    let mut output = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(start) = rest.find("{{") {
        output.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let end = after
            .find("}}")
            .ok_or_else(|| RenderError::Expression("unterminated '{{'".to_string()))?;
        output.push_str(&display_value(&eval_expr(context, &after[..end])?));
        rest = &after[end + 2..];
    }
    output.push_str(rest);
    Ok(output)
}

fn attr_value(context: &Value, attr: &PdfAttr) -> Result<String, RenderError> {
    match &attr.value {
        PdfAttrValue::Literal(value) => interpolate(context, value),
        PdfAttrValue::Expr(expression) => Ok(display_value(&eval_expr(context, expression)?)),
    }
}

fn find_attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn escape_html(source: &str) -> String {
    let mut output = String::with_capacity(source.len());
    for ch in source.chars() {
        match ch {
            '&' => output.push_str("&amp;"),
            '<' => output.push_str("&lt;"),
            '>' => output.push_str("&gt;"),
            '"' => output.push_str("&quot;"),
            '\'' => output.push_str("&#39;"),
            _ => output.push(ch),
        }
    }
    output
}

fn json_attr(attrs: &[(String, String)], name: &str) -> Option<Value> {
    serde_json::from_str(find_attr(attrs, name)?).ok()
}

fn cell_text(value: &Value) -> String {
    escape_html(&display_value(value))
}

fn numeric_values(value: Option<Value>) -> Vec<f64> {
    value
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .map(|value| {
            value
                .as_f64()
                .filter(|value| value.is_finite())
                .unwrap_or(0.0)
                .max(0.0)
        })
        .collect()
}

fn string_values(value: Option<Value>) -> Vec<String> {
    value
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default()
        .into_iter()
        .map(|value| escape_html(&display_value(&value)))
        .collect()
}

fn render_invoice_table(attrs: &[(String, String)]) -> String {
    let rows = json_attr(attrs, "rows")
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default();
    let columns = json_attr(attrs, "columns")
        .and_then(|value| value.as_array().cloned())
        .map(|columns| {
            columns
                .into_iter()
                .filter_map(|column| {
                    Some((
                        column.get("key")?.as_str()?.to_string(),
                        column
                            .get("label")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                    ))
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_else(|| {
            rows.first()
                .and_then(Value::as_object)
                .map(|object| {
                    object
                        .keys()
                        .map(|key| (key.clone(), key.clone()))
                        .collect()
                })
                .unwrap_or_default()
        });
    let mut html = String::from("<table class=\"pdfcn-invoice-table w-full\"><thead><tr>");
    for (_, label) in &columns {
        html.push_str("<th>");
        html.push_str(&escape_html(label));
        html.push_str("</th>");
    }
    html.push_str("</tr></thead><tbody>");
    for row in &rows {
        html.push_str("<tr>");
        for (key, _) in &columns {
            html.push_str("<td>");
            html.push_str(&row.get(key).map_or_else(String::new, cell_text));
            html.push_str("</td>");
        }
        html.push_str("</tr>");
    }
    html.push_str("</tbody></table>");
    html
}

fn render_bar_chart(attrs: &[(String, String)], line: bool) -> String {
    let values = numeric_values(json_attr(attrs, "values"));
    let labels = string_values(json_attr(attrs, "labels").or_else(|| json_attr(attrs, "xlabels")));
    let max = values.iter().copied().fold(1e-12, f64::max);
    let mut html = String::from("<table class=\"pdfcn-chart\"><tbody>");
    for (index, value) in values.iter().enumerate() {
        let label = labels
            .get(index)
            .cloned()
            .unwrap_or_else(|| index.to_string());
        let width = (value / max * 260.0).max(if *value > 0.0 { 1.0 } else { 0.0 });
        let color = if line { "#2563eb" } else { "#16a34a" };
        html.push_str(&format!(
            "<tr><td style=\"width:{width:.1}pt;background-color:{color}\">{label}: {value:.2}</td></tr>"
        ));
    }
    html.push_str("</tbody></table>");
    html
}

fn render_static_field(attrs: &[(String, String)], children: &str, multiline: bool) -> String {
    let class = escape_html(find_attr(attrs, "class").unwrap_or_default());
    let label = find_attr(attrs, "label").unwrap_or_default();
    let value = find_attr(attrs, "value").unwrap_or_default();
    let value = if value.is_empty() {
        children.to_string()
    } else {
        escape_html(value)
    };
    let label = if label.is_empty() {
        String::new()
    } else {
        format!("<strong>{}</strong>", escape_html(label))
    };
    let field_class = if multiline {
        "pdfcn-field-multiline"
    } else {
        "pdfcn-field-singleline"
    };
    format!(
        "<p class=\"pdfcn-field {field_class} {class}\">{label} <span class=\"pdfcn-field-value\">{value}</span></p>"
    )
}

fn render_qr_fallback(attrs: &[(String, String)]) -> String {
    format!(
        "<p class=\"pdfcn-qr-fallback\">QR code: {}</p>",
        escape_html(find_attr(attrs, "value").unwrap_or_default())
    )
}

fn is_interactive_only(name: &str) -> bool {
    matches!(
        name,
        "Dialog"
            | "AlertDialog"
            | "Sheet"
            | "Drawer"
            | "Popover"
            | "Tooltip"
            | "HoverCard"
            | "DropdownMenu"
            | "ContextMenu"
            | "Menubar"
            | "NavigationMenu"
            | "Command"
            | "Combobox"
            | "Sonner"
            | "Toast"
            | "Resizable"
            | "ScrollArea"
            | "Sidebar"
            | "Form"
    )
}

fn render_component(name: &str, attrs: &[(String, String)], children: &str) -> String {
    let class = find_attr(attrs, "class").unwrap_or_default();
    match name {
        "DocumentLayout" => format!(
            "<main class=\"pdfcn-document pdfcn-document-{} {}\">{children}</main>",
            escape_html(find_attr(attrs, "size").unwrap_or("a4")),
            escape_html(class)
        ),
        "Header" => format!(
            "<header class=\"pdfcn-header {}\"><h1>{}</h1><p>{}</p>{children}</header>",
            escape_html(class),
            escape_html(find_attr(attrs, "title").unwrap_or_default()),
            escape_html(find_attr(attrs, "subtitle").unwrap_or_default())
        ),
        "Card" => format!(
            "<section class=\"pdfcn-card {}\"><h2>{}</h2><div class=\"pdfcn-card-body\">{children}</div></section>",
            escape_html(class),
            escape_html(find_attr(attrs, "title").unwrap_or_default())
        ),
        "Table" => format!(
            "<table class=\"pdfcn-table {}\">{children}</table>",
            escape_html(class)
        ),
        "Grid" => format!(
            "<div class=\"pdfcn-grid {}\">{children}</div>",
            escape_html(class)
        ),
        "Badge" => format!(
            "<p class=\"pdfcn-badge pdfcn-badge-{} {}\">{} {children}</p>",
            escape_html(find_attr(attrs, "variant").unwrap_or("default")),
            escape_html(class),
            escape_html(find_attr(attrs, "label").unwrap_or_default())
        ),
        "Separator" => "<p class=\"pdfcn-separator\">────────────────────</p>".to_string(),
        "SignatureBlock" => format!(
            "<p class=\"pdfcn-signature\">______________________________<br/>{}<br/>{}</p>",
            escape_html(find_attr(attrs, "name").unwrap_or_default()),
            escape_html(find_attr(attrs, "label").unwrap_or("Signature"))
        ),
        "InvoiceTable" => render_invoice_table(attrs),
        "Alert" => format!(
            "<p class=\"pdfcn-alert {}\"><strong>{}</strong> {children}</p>",
            escape_html(class),
            escape_html(find_attr(attrs, "title").unwrap_or("Notice"))
        ),
        "Avatar" => format!(
            "<p class=\"pdfcn-avatar {}\">[{}] {}</p>",
            escape_html(class),
            escape_html(find_attr(attrs, "alt").or_else(|| find_attr(attrs, "name")).unwrap_or("avatar")),
            children
        ),
        "Progress" => format!(
            "<p class=\"pdfcn-progress {}\">{}: {}%</p>",
            escape_html(class),
            escape_html(find_attr(attrs, "label").unwrap_or("Progress")),
            escape_html(find_attr(attrs, "value").unwrap_or("0"))
        ),
        "Breadcrumb" => {
            let items = string_values(json_attr(attrs, "items"));
            format!("<p class=\"pdfcn-breadcrumb {}\">{}</p>", escape_html(class), items.join(" &rsaquo; "))
        }
        "Pagination" => format!(
            "<p class=\"pdfcn-pagination {}\">Page {} of {}</p>",
            escape_html(class),
            escape_html(find_attr(attrs, "current").unwrap_or("1")),
            escape_html(find_attr(attrs, "total").unwrap_or("1"))
        ),
        "Input" => render_static_field(attrs, children, false),
        "Textarea" => render_static_field(attrs, children, true),
        "Select" => render_static_field(attrs, children, false),
        "Label" => format!(
            "<p class=\"pdfcn-label {}\"><strong>{}</strong> {children}</p>",
            escape_html(class),
            escape_html(find_attr(attrs, "text").or_else(|| find_attr(attrs, "label")).unwrap_or_default())
        ),
        "Checkbox" => format!(
            "<p class=\"pdfcn-checkbox {}\">[{}] {}</p>",
            escape_html(class),
            if matches!(find_attr(attrs, "checked"), Some("true" | "1")) { "x" } else { " " },
            escape_html(find_attr(attrs, "label").unwrap_or_default())
        ),
        "RadioItem" => format!(
            "<p class=\"pdfcn-radio {}\">({}) {}</p>",
            escape_html(class),
            if matches!(find_attr(attrs, "checked"), Some("true" | "1")) { "x" } else { " " },
            escape_html(find_attr(attrs, "label").unwrap_or_default())
        ),
        "QRCode" => render_qr_fallback(attrs),
        "PageFooter" => format!(
            "<p class=\"pdfcn-page-footer {}\">{}</p>",
            escape_html(class),
            escape_html(find_attr(attrs, "text").unwrap_or_default())
        ),
        "BarChart" | "LineChart" | "StackedBarChart" => {
            render_bar_chart(attrs, name == "LineChart")
        }
        "PieChart" => {
            let values = numeric_values(json_attr(attrs, "values"));
            let labels = string_values(json_attr(attrs, "labels"));
            let mut html = String::from("<table class=\"pdfcn-chart pdfcn-pie-chart\"><tbody>");
            let total = values.iter().sum::<f64>().max(1e-12);
            for (index, value) in values.iter().enumerate() {
                html.push_str(&format!(
                    "<tr><td>{}</td><td>{value:.2} ({:.1}%)</td></tr>",
                    labels.get(index).cloned().unwrap_or_else(|| index.to_string()),
                    value / total * 100.0
                ));
            }
            html.push_str("</tbody></table>");
            html
        }
        "Sparkline" => {
            let values = numeric_values(json_attr(attrs, "values"));
            let summary = values
                .iter()
                .map(|value| format!("{value:.2}"))
                .collect::<Vec<_>>()
                .join(" · ");
            format!("<p class=\"pdfcn-sparkline {}\">{summary}</p>", escape_html(class))
        }
        "Barcode" => format!(
            "<p class=\"pdfcn-barcode {}\">{} barcode: {}</p>",
            escape_html(class),
            escape_html(find_attr(attrs, "scheme").unwrap_or("code128")),
            escape_html(find_attr(attrs, "value").unwrap_or_default())
        ),
        "Vector" => format!(
            "<p class=\"pdfcn-vector {}\">Vector asset: {} ({})</p>",
            escape_html(class),
            escape_html(find_attr(attrs, "src").or_else(|| find_attr(attrs, "id")).unwrap_or_default()),
            escape_html(find_attr(attrs, "alt").unwrap_or("vector asset"))
        ),
        _ => format!("<section class=\"pdfcn-unknown\"><p>Unsupported component: {}</p>{children}</section>", escape_html(name)),
    }
}

fn render_nodes(
    nodes: &[PdfNode],
    context: &mut Value,
    loader: &dyn PartialLoader,
) -> Result<String, RenderError> {
    let mut html = String::new();
    for node in nodes {
        match node {
            PdfNode::Text(text) => html.push_str(&escape_html(&interpolate(context, text)?)),
            PdfNode::Element {
                tag,
                id,
                classes,
                attrs,
                children,
            } => {
                let mut rendered_attrs = Vec::new();
                if let Some(id) = id {
                    rendered_attrs.push(("id".to_string(), id.clone()));
                }
                if !classes.is_empty() {
                    rendered_attrs.push(("class".to_string(), classes.join(" ")));
                }
                for attr in attrs {
                    rendered_attrs.push((attr.name.clone(), attr_value(context, attr)?));
                }
                html.push('<');
                html.push_str(tag);
                for (name, value) in &rendered_attrs {
                    html.push(' ');
                    html.push_str(&escape_html(name));
                    html.push_str("=\"");
                    html.push_str(&escape_html(value));
                    html.push('"');
                }
                html.push('>');
                html.push_str(&render_nodes(children, context, loader)?);
                if !matches!(
                    tag.as_str(),
                    "br" | "hr" | "img" | "input" | "meta" | "link"
                ) {
                    html.push_str("</");
                    html.push_str(tag);
                    html.push('>');
                }
            }
            PdfNode::Component {
                name,
                attrs,
                children,
            } => {
                if is_interactive_only(name) {
                    return Err(RenderError::InteractiveOnly {
                        component: name.clone(),
                    });
                }
                let rendered_attrs = attrs
                    .iter()
                    .map(|attr| Ok((attr.name.clone(), attr_value(context, attr)?)))
                    .collect::<Result<Vec<_>, RenderError>>()?;
                let child_html = render_nodes(children, context, loader)?;
                html.push_str(&render_component(name, &rendered_attrs, &child_html));
            }
            PdfNode::For {
                binding,
                iterable,
                body,
            } => {
                let items = eval_expr(context, iterable)?;
                let Value::Array(items) = items else {
                    return Err(RenderError::NotIterable(iterable.clone()));
                };
                let length = items.len();
                for (index, item) in items.into_iter().enumerate() {
                    let mut child = with_binding(context, binding, item);
                    if let Some(object) = child.as_object_mut() {
                        object.insert(
                            "loop".to_string(),
                            serde_json::json!({
                                "index0": index,
                                "index1": index + 1,
                                "first": index == 0,
                                "last": index + 1 == length,
                                "length": length
                            }),
                        );
                    }
                    html.push_str(&render_nodes(body, &mut child, loader)?);
                }
            }
            PdfNode::If {
                branches,
                else_body,
            } => {
                let mut matched = false;
                for (condition, body) in branches {
                    if truthy(&eval_expr(context, condition)?) {
                        html.push_str(&render_nodes(body, context, loader)?);
                        matched = true;
                        break;
                    }
                }
                if !matched {
                    if let Some(body) = else_body {
                        html.push_str(&render_nodes(body, context, loader)?);
                    }
                }
            }
            PdfNode::Include { path } => {
                let partial = loader.load(path)?;
                html.push_str(&render_nodes(&partial.nodes, context, loader)?);
            }
            PdfNode::Set { name, expr } => {
                let value = eval_expr(context, expr)?;
                if let Value::Object(object) = context {
                    object.insert(name.clone(), value);
                }
            }
        }
    }
    Ok(html)
}

fn with_binding(context: &Value, binding: &str, value: Value) -> Value {
    match context {
        Value::Object(object) => {
            let mut merged = object.clone();
            merged.insert(binding.to_string(), value);
            Value::Object(merged)
        }
        _ => {
            let mut object = Map::new();
            object.insert(binding.to_string(), value);
            Value::Object(object)
        }
    }
}

/// Render a parsed template to HTML without invoking the PDF substrate.
pub fn render_html_template(
    template: &PdfTemplate,
    data: &Value,
    loader: &dyn PartialLoader,
) -> Result<String, RenderError> {
    let mut context = data.clone();
    render_nodes(&template.nodes, &mut context, loader)
}

/// Parse and render a PDFcn template to PDF bytes using the existing native
/// HTML→PDF engine.
pub fn render_template(
    source: &str,
    data: &Value,
    options: &PdfRenderOptions,
) -> Result<Vec<u8>, RenderError> {
    render_template_with_loader(source, data, &NoPartials, options)
}

/// Like [`render_template`], with an explicit in-memory partial loader.
pub fn render_template_with_loader(
    source: &str,
    data: &Value,
    loader: &dyn PartialLoader,
    options: &PdfRenderOptions,
) -> Result<Vec<u8>, RenderError> {
    let template = PdfTemplate::parse(source)?;
    let body = render_html_template(&template, data, loader)?;
    let html = format!("<!doctype html><html><body>{body}</body></html>");
    let base_dir = options.base_dir.as_deref();
    match &options.font_bytes {
        Some(font) => crate::htmlfold::emit::render_html_with_font(&html, font.clone(), base_dir),
        None => crate::htmlfold::emit::render_html(&html, base_dir),
    }
    .map_err(RenderError::Pdf)
}

/// Render an already-produced HTML document through the same native PDF
/// substrate. This is useful when the caller owns another frontend.
pub fn render_html_document(
    html: &str,
    options: &PdfRenderOptions,
) -> Result<Vec<u8>, RenderError> {
    let base_dir = options.base_dir.as_deref();
    match &options.font_bytes {
        Some(font) => crate::htmlfold::emit::render_html_with_font(html, font.clone(), base_dir),
        None => crate::htmlfold::emit::render_html(html, base_dir),
    }
    .map_err(RenderError::Pdf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_components_control_flow_and_attributes() {
        let template = PdfTemplate::parse(
            "%DocumentLayout(size=\"a4\")\n  %Card(title=\"{{ title }}\")\n    - for item in items\n      %p.item {{ loop.index1 }} {{ item.name }}\n",
        )
        .unwrap();
        assert_eq!(template.nodes.len(), 1);
        assert!(matches!(template.nodes[0], PdfNode::Component { .. }));
    }

    #[test]
    fn renders_escaped_data_and_in_memory_partial() {
        let mut partials = Partials::default();
        partials
            .insert("footer.haml", "%p {{ company.name }}")
            .unwrap();
        let template = PdfTemplate::parse(
            "%DocumentLayout\n  %Header(title=\"Report\")\n  - if paid\n    %Badge(label=\"Paid\")\n  - else\n    %Badge(label=\"Open\")\n  - include \"footer.haml\"\n",
        )
        .unwrap();
        let html = render_html_template(
            &template,
            &serde_json::json!({
                "paid": true,
                "company": { "name": "A < B" }
            }),
            &partials,
        )
        .unwrap();
        assert!(html.contains("Paid"));
        assert!(!html.contains("Open"));
        assert!(html.contains("A &lt; B"));
    }

    #[test]
    fn invoice_table_is_data_driven() {
        let template =
            PdfTemplate::parse("%InvoiceTable(rows={{ rows }} columns={{ columns }})").unwrap();
        let html = render_html_template(
            &template,
            &serde_json::json!({
                "rows": [{ "item": "Widget", "qty": 2 }],
                "columns": [{ "key": "item", "label": "Item" }, { "key": "qty", "label": "Qty" }]
            }),
            &NoPartials,
        )
        .unwrap();
        assert!(html.contains("<th>Item</th>"));
        assert!(html.contains("<td>Widget</td>"));
        assert!(html.contains("<td>2</td>"));
    }

    #[test]
    fn static_form_components_preserve_values_without_interactive_controls() {
        let template = PdfTemplate::parse(
            "%Input(label=\"Name\" value={{ name }})\n%Checkbox(label=\"Paid\" checked={{ paid }})\n%QRCode(value={{ reference }})\n",
        )
        .unwrap();
        let html = render_html_template(
            &template,
            &serde_json::json!({
                "name": "Ada < Lovelace",
                "paid": true,
                "reference": "INV-1042"
            }),
            &NoPartials,
        )
        .unwrap();
        assert!(html.contains("Ada &lt; Lovelace"));
        assert!(html.contains("[x] Paid"));
        assert!(html.contains("QR code: INV-1042"));
    }

    #[test]
    fn interactive_components_fail_closed() {
        let error = render_template(
            "%Dialog\n  %p Never silently print an interactive control",
            &Value::Null,
            &PdfRenderOptions::default(),
        )
        .unwrap_err();
        assert!(matches!(
            error,
            RenderError::InteractiveOnly { ref component } if component == "Dialog"
        ));
    }

    #[test]
    fn filesystem_partials_reject_escape_paths() {
        let loader = FsPartials::new(".");
        let error = loader.load("../outside.haml").unwrap_err();
        assert!(matches!(error, RenderError::PartialNotFound(path) if path == "../outside.haml"));
    }

    #[test]
    fn native_render_produces_pdf_bytes() {
        let bytes = render_template(
            "%DocumentLayout\n  %Header(title=\"Invoice\")\n  %p Total: {{ total }}",
            &serde_json::json!({ "total": "$42.00" }),
            &PdfRenderOptions::default(),
        )
        .unwrap();
        assert!(bytes.starts_with(b"%PDF-"));
        assert!(bytes.windows(6).any(|window| window == b"%%EOF\n"));
    }
}
