//! Deterministic UI, Accessibility, Security, and API contract invariant validator.
//!
//! Deterministic regex checks over HTML: image alt text, form labels, duplicate ids, heading
//! order, `target=_blank` without `rel`, inline event handlers, `lang`, and a contrast helper.
//! No LLM calls. This is a small subset of WCAG, not an equivalent of an LLM-driven agent such
//! as Hercules; see CLAIMS.md for what is and is not claimed.

use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Severity of an invariant violation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViolationSeverity {
    Critical,
    Warning,
    Info,
}

/// A specific invariant violation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InvariantViolation {
    pub rule: String,
    pub severity: ViolationSeverity,
    pub description: String,
    pub snippet: Option<String>,
    pub selector: Option<String>,
}

/// The result of an audit run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditReport {
    pub total_checks: usize,
    pub passed_checks: usize,
    pub violations: Vec<InvariantViolation>,
    pub duration_micros: u64,
    pub score: f32,
}

/// Compute relative luminance for sRGB color channel per WCAG 2.1 specs.
pub fn channel_luminance(c: u8) -> f32 {
    let v = c as f32 / 255.0;
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// Compute relative luminance for an sRGB color.
pub fn relative_luminance(r: u8, g: u8, b: u8) -> f32 {
    0.2126 * channel_luminance(r) + 0.7152 * channel_luminance(g) + 0.0722 * channel_luminance(b)
}

/// Compute WCAG contrast ratio between two colors (returns ratio between 1.0 and 21.0).
pub fn contrast_ratio(fg: (u8, u8, u8), bg: (u8, u8, u8)) -> f32 {
    let l1 = relative_luminance(fg.0, fg.1, fg.2);
    let l2 = relative_luminance(bg.0, bg.1, bg.2);
    let lighter = l1.max(l2);
    let darker = l1.min(l2);
    (lighter + 0.05) / (darker + 0.05)
}

/// Audits HTML content for WCAG, semantic, and security invariants.
pub fn audit_html(html: &str) -> AuditReport {
    let start = std::time::Instant::now();
    let mut violations = Vec::new();
    let mut total_checks = 0;
    let mut passed_checks = 0;

    // 1. Image alt attribute verification
    total_checks += 1;
    let img_regex = Regex::new(r"(?i)<img\b([^>]*)>").unwrap();
    let alt_regex = Regex::new(r#"(?i)\balt\s*=\s*["']([^"']*)["']"#).unwrap();
    let mut missing_alt_count = 0;

    for cap in img_regex.captures_iter(html) {
        let attrs = cap.get(1).map_or("", |m| m.as_str());
        if !alt_regex.is_match(attrs) {
            missing_alt_count += 1;
            violations.push(InvariantViolation {
                rule: "WCAG-1.1.1".into(),
                severity: ViolationSeverity::Critical,
                description: "Image missing 'alt' text attribute".into(),
                snippet: Some(cap.get(0).map_or("", |m| m.as_str()).to_string()),
                selector: Some("img".into()),
            });
        }
    }
    if missing_alt_count == 0 {
        passed_checks += 1;
    }

    // 2. Form input label association
    total_checks += 1;
    let input_regex = Regex::new(r#"(?i)<input\b([^>]*)>"#).unwrap();
    let id_regex = Regex::new(r#"(?i)\bid\s*=\s*["']([^"']+)["']"#).unwrap();
    let aria_label_regex = Regex::new(r#"(?i)\baria-label\s*=\s*["']([^"']+)["']"#).unwrap();
    let type_regex = Regex::new(r#"(?i)\btype\s*=\s*["']([^"']+)["']"#).unwrap();

    let mut unlabelled_input_count = 0;
    for cap in input_regex.captures_iter(html) {
        let attrs = cap.get(1).map_or("", |m| m.as_str());
        let input_type = type_regex
            .captures(attrs)
            .and_then(|c| c.get(1))
            .map_or("text", |m| m.as_str());

        // Hidden, submit, and button types do not require explicit label
        if input_type == "hidden" || input_type == "submit" || input_type == "button" {
            continue;
        }

        let has_aria_label = aria_label_regex.is_match(attrs);
        let has_id_for_label = if let Some(id_cap) = id_regex.captures(attrs) {
            let id = id_cap.get(1).unwrap().as_str();
            let label_for_pattern = format!(
                r#"(?i)<label\b[^>]*\bfor\s*=\s*["']{}["']"#,
                regex::escape(id)
            );
            Regex::new(&label_for_pattern)
                .map(|r| r.is_match(html))
                .unwrap_or(false)
        } else {
            false
        };

        if !has_aria_label && !has_id_for_label {
            unlabelled_input_count += 1;
            violations.push(InvariantViolation {
                rule: "WCAG-1.3.1".into(),
                severity: ViolationSeverity::Critical,
                description: format!(
                    "Form input (type='{}') missing label or aria-label",
                    input_type
                ),
                snippet: Some(cap.get(0).map_or("", |m| m.as_str()).to_string()),
                selector: Some(format!("input[type='{}']", input_type)),
            });
        }
    }
    if unlabelled_input_count == 0 {
        passed_checks += 1;
    }

    // 3. Duplicate DOM IDs
    total_checks += 1;
    let mut seen_ids = HashSet::new();
    let mut duplicate_ids = 0;
    let any_id_regex = Regex::new(r#"(?i)\bid\s*=\s*["']([^"']+)["']"#).unwrap();
    for cap in any_id_regex.captures_iter(html) {
        let id = cap.get(1).unwrap().as_str();
        if !seen_ids.insert(id.to_string()) {
            duplicate_ids += 1;
            violations.push(InvariantViolation {
                rule: "WCAG-4.1.1".into(),
                severity: ViolationSeverity::Critical,
                description: format!("Duplicate DOM ID attribute: '{}'", id),
                snippet: None,
                selector: Some(format!("#{}", id)),
            });
        }
    }
    if duplicate_ids == 0 {
        passed_checks += 1;
    }

    // 4. Heading hierarchy progression
    total_checks += 1;
    let heading_regex = Regex::new(r#"(?i)<(h[1-6])\b"#).unwrap();
    let mut last_heading_level = 0;
    let mut heading_jump = false;
    for cap in heading_regex.captures_iter(html) {
        let tag = cap.get(1).unwrap().as_str().to_lowercase();
        let level: u32 = tag[1..].parse().unwrap_or(1);
        if (last_heading_level > 0 && level > last_heading_level + 1)
            || (last_heading_level == 0 && level > 1)
        {
            heading_jump = true;
            violations.push(InvariantViolation {
                rule: "WCAG-2.4.6".into(),
                severity: ViolationSeverity::Warning,
                description: if last_heading_level == 0 {
                    format!("First heading on page is h{} (expected h1)", level)
                } else {
                    format!(
                        "Skipped heading level: h{} followed by h{}",
                        last_heading_level, level
                    )
                },
                snippet: None,
                selector: Some(tag),
            });
        }
        last_heading_level = level;
    }
    if !heading_jump {
        passed_checks += 1;
    }

    // 5. External links without rel="noopener"
    total_checks += 1;
    let link_target_regex =
        Regex::new(r#"(?i)<a\b[^>]*\btarget\s*=\s*["']_blank["'][^>]*>"#).unwrap();
    let rel_regex = Regex::new(r#"(?i)\brel\s*=\s*["']([^"']+)["']"#).unwrap();
    let mut insecure_target_count = 0;
    for cap in link_target_regex.captures_iter(html) {
        let tag = cap.get(0).unwrap().as_str();
        let safe = if let Some(rel_cap) = rel_regex.captures(tag) {
            let rel = rel_cap.get(1).unwrap().as_str().to_lowercase();
            rel.contains("noopener") || rel.contains("noreferrer")
        } else {
            false
        };
        if !safe {
            insecure_target_count += 1;
            violations.push(InvariantViolation {
                rule: "SEC-REVERSE-TABNABBING".into(),
                severity: ViolationSeverity::Warning,
                description: "Link with target='_blank' missing rel='noopener noreferrer'".into(),
                snippet: Some(tag.to_string()),
                selector: Some("a[target='_blank']".into()),
            });
        }
    }
    if insecure_target_count == 0 {
        passed_checks += 1;
    }

    // 6. Inline script injection vulnerabilities
    total_checks += 1;
    let inline_event_regex = Regex::new(r#"(?i)\s(on[a-z]{3,12})\s*=\s*["'][^"']*["']"#).unwrap();
    let mut inline_event_count = 0;
    for cap in inline_event_regex.captures_iter(html) {
        let event = cap.get(1).unwrap().as_str();
        inline_event_count += 1;
        violations.push(InvariantViolation {
            rule: "SEC-CSP-INLINE-EVENT".into(),
            severity: ViolationSeverity::Warning,
            description: format!("Unsafe inline event handler detected: '{}'", event),
            snippet: Some(cap.get(0).unwrap().as_str().to_string()),
            selector: None,
        });
    }
    if inline_event_count == 0 {
        passed_checks += 1;
    }

    // 7. HTML lang attribute (WCAG 3.1.1)
    total_checks += 1;
    let html_tag_regex = Regex::new(r#"(?i)<html\b([^>]*)>"#).unwrap();
    let lang_attr_regex = Regex::new(r#"(?i)\blang\s*=\s*["']([^"']+)["']"#).unwrap();
    let mut missing_lang = false;
    if let Some(cap) = html_tag_regex.captures(html) {
        let attrs = cap.get(1).map_or("", |m| m.as_str());
        if !lang_attr_regex.is_match(attrs) {
            missing_lang = true;
            violations.push(InvariantViolation {
                rule: "WCAG-3.1.1".into(),
                severity: ViolationSeverity::Critical,
                description: "<html> element missing valid 'lang' attribute".into(),
                snippet: Some(cap.get(0).unwrap().as_str().to_string()),
                selector: Some("html".into()),
            });
        }
    }
    if !missing_lang {
        passed_checks += 1;
    }

    // 8. Button accessible name (WCAG 4.1.2)
    total_checks += 1;
    let button_regex = Regex::new(r#"(?is)<button\b([^>]*)>(.*?)</button>"#).unwrap();
    let aria_label_re = Regex::new(r#"(?i)\baria-label\s*=\s*["']([^"']+)["']"#).unwrap();
    let mut unlabelled_button_count = 0;
    for cap in button_regex.captures_iter(html) {
        let attrs = cap.get(1).map_or("", |m| m.as_str());
        let body = cap.get(2).map_or("", |m| m.as_str()).trim();
        let has_label = aria_label_re.is_match(attrs) || !body.is_empty();
        if !has_label {
            unlabelled_button_count += 1;
            violations.push(InvariantViolation {
                rule: "WCAG-4.1.2".into(),
                severity: ViolationSeverity::Critical,
                description: "Button missing discernible accessible name or text".into(),
                snippet: Some(cap.get(0).unwrap().as_str().to_string()),
                selector: Some("button".into()),
            });
        }
    }
    if unlabelled_button_count == 0 {
        passed_checks += 1;
    }

    let score = if total_checks > 0 {
        (passed_checks as f32 / total_checks as f32) * 100.0
    } else {
        100.0
    };

    AuditReport {
        total_checks,
        passed_checks,
        violations,
        duration_micros: start.elapsed().as_micros() as u64,
        score,
    }
}
