//! robots.txt, read two ways: `validate` checks each line (the `robots-txt` audit), and `Rules`
//! answers whether a path may be crawled for a user agent (the `is-crawlable` audit).
//!
//! The line rules follow Lighthouse's `robots-txt.js`: a directive from a fixed list, a valid
//! sitemap URL, a user-agent with a value, paths that start with `/` or `*`, `$` only at the end,
//! and allow or disallow only after a user-agent line. The matching follows the common robots
//! rules: the group that names the agent (or `*`), the longest matching path, and allow winning a
//! tie. Messages are this crate's own.

/// Directives a robots.txt may use without an error (`DIRECTIVE_SAFELIST` in the source).
const KNOWN_DIRECTIVES: &[&str] = &[
    "user-agent",
    "disallow",
    "allow",
    "sitemap",
    "crawl-delay",
    "clean-param",
    "host",
    "request-rate",
    "visit-time",
    "noindex",
    "content-signal",
    "license",
    "agentmap",
];

/// One line the validator rejects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Problem {
    /// 1-based line number.
    pub line_no: usize,
    /// The line as written.
    pub line: String,
    pub message: &'static str,
}

/// The lines of a robots.txt body, split the way the source splits them: CRLF, CR or LF.
fn lines(content: &str) -> Vec<String> {
    let normalised = content.replace("\r\n", "\n").replace('\r', "\n");
    normalised.split('\n').map(str::to_string).collect()
}

/// Checks every line of `content` and returns the problems, in line order.
pub(super) fn validate(content: &str) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut in_group = false;
    for (index, line) in lines(content).iter().enumerate() {
        let parsed = match parse_line(line) {
            Ok(parsed) => parsed,
            Err(message) => {
                problems.push(Problem {
                    line_no: index + 1,
                    line: line.to_string(),
                    message,
                });
                continue;
            }
        };
        let Some((name, _)) = parsed else {
            continue;
        };
        if name == "user-agent" {
            in_group = true;
        } else if (name == "allow" || name == "disallow") && !in_group {
            problems.push(Problem {
                line_no: index + 1,
                line: line.to_string(),
                message: "allow or disallow appears before any user-agent line",
            });
        }
    }
    problems
}

/// A directive's name (lower-cased) and value, or `None` for a blank or comment-only line.
/// `Err` names the rule the line breaks.
fn parse_line(line: &str) -> Result<Option<(String, String)>, &'static str> {
    let without_comment = match line.find('#') {
        Some(at) => &line[..at],
        None => line,
    };
    let trimmed = without_comment.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let Some(colon) = trimmed.find(':') else {
        return Err("line has no colon, so it is not a directive");
    };
    let name = trimmed[..colon].trim().to_lowercase();
    let value = trimmed[colon + 1..].trim().to_string();
    verify(&name, &value)?;
    Ok(Some((name, value)))
}

/// The value rules for one directive.
fn verify(name: &str, value: &str) -> Result<(), &'static str> {
    if !KNOWN_DIRECTIVES.contains(&name) {
        return Err("directive is not one this audit recognises");
    }
    if name == "sitemap" {
        let url = url::Url::parse(value).map_err(|_| "sitemap value is not an absolute URL")?;
        if !matches!(url.scheme(), "https" | "http" | "ftp") {
            return Err("sitemap URL must use http, https or ftp");
        }
    }
    if name == "user-agent" && value.is_empty() {
        return Err("user-agent line has no value");
    }
    if name == "allow" || name == "disallow" {
        if !value.is_empty() && !value.starts_with('/') && !value.starts_with('*') {
            return Err("path must be empty or start with / or *");
        }
        if let Some(at) = value.find('$') {
            if at != value.len() - 1 {
                return Err("$ may only be the last character of a path");
            }
        }
    }
    Ok(())
}

/// The rules of one group: the agents it names and its allow and disallow lines.
#[derive(Debug, Clone, Default)]
struct Group {
    /// Lower-cased user-agent names.
    agents: Vec<String>,
    /// `(allow, pattern, 1-based line)`, in order.
    rules: Vec<(bool, String, usize)>,
}

/// The parsed groups of a robots.txt, for matching paths.
#[derive(Debug, Clone, Default)]
pub(super) struct Rules {
    groups: Vec<Group>,
}

impl Rules {
    /// Parses `content`. Lines that break the syntax rules are skipped, as the matcher has no use
    /// for them; `validate` reports them.
    pub(super) fn parse(content: &str) -> Self {
        let mut groups: Vec<Group> = Vec::new();
        let mut previous_was_agent = false;
        for (index, line) in lines(content).iter().enumerate() {
            let Ok(Some((name, value))) = parse_line(line) else {
                continue;
            };
            match name.as_str() {
                "user-agent" => {
                    if !previous_was_agent || groups.is_empty() {
                        groups.push(Group::default());
                    }
                    if let Some(group) = groups.last_mut() {
                        group.agents.push(value.to_lowercase());
                    }
                    previous_was_agent = true;
                    continue;
                }
                "allow" | "disallow" => {
                    // An empty path matches nothing, so it is no rule.
                    if let Some(group) = groups.last_mut().filter(|_| !value.is_empty()) {
                        group.rules.push((name == "allow", value, index + 1));
                    }
                }
                _ => {}
            }
            previous_was_agent = false;
        }
        Self { groups }
    }

    /// Whether `path` (path and query) may be crawled by `agent` (`None` is the generic agent),
    /// and the 1-based line of the rule that decided it, when a rule did.
    pub(super) fn decide(&self, path: &str, agent: Option<&str>) -> (bool, Option<usize>) {
        let named: Option<String> = agent.map(str::to_lowercase);
        let named_groups: Vec<&Group> = match &named {
            Some(name) => self
                .groups
                .iter()
                .filter(|g| g.agents.iter().any(|a| a == name))
                .collect(),
            None => Vec::new(),
        };
        let groups: Vec<&Group> = if named_groups.is_empty() {
            self.groups
                .iter()
                .filter(|g| g.agents.iter().any(|a| a == "*"))
                .collect()
        } else {
            named_groups
        };
        let mut best: Option<(usize, bool, usize)> = None;
        for group in groups {
            for (allow, pattern, line) in &group.rules {
                if !pattern_matches(pattern, path) {
                    continue;
                }
                let length = pattern.len();
                let better = match best {
                    None => true,
                    Some((best_len, best_allow, _)) => {
                        length > best_len || (length == best_len && *allow && !best_allow)
                    }
                };
                if better {
                    best = Some((length, *allow, *line));
                }
            }
        }
        match best {
            Some((_, allow, line)) => (allow, Some(line)),
            None => (true, None),
        }
    }
}

/// Whether a robots path pattern matches the start of `path`: `*` matches any run of characters,
/// and a trailing `$` requires the match to reach the end.
fn pattern_matches(pattern: &str, path: &str) -> bool {
    let (body, anchored) = match pattern.strip_suffix('$') {
        Some(body) => (body, true),
        None => (pattern, false),
    };
    let text: Vec<char> = path.chars().collect();
    // `reached[j]`: the pattern so far matches exactly the first `j` characters of the path.
    let mut reached = vec![false; text.len() + 1];
    reached[0] = true;
    for pc in body.chars() {
        let mut next = vec![false; text.len() + 1];
        if pc == '*' {
            let mut seen = false;
            for (j, slot) in next.iter_mut().enumerate() {
                seen |= reached[j];
                *slot = seen;
            }
        } else {
            for (j, &tc) in text.iter().enumerate() {
                next[j + 1] = reached[j] && tc == pc;
            }
        }
        reached = next;
    }
    if anchored {
        reached[text.len()]
    } else {
        reached.iter().any(|&b| b)
    }
}
