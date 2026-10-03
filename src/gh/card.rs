//! Badge and card SVG generation.
//!
//! Ported from ghfind's `/api/badge/[user]`, `/api/card/[user]` and
//! `/api/card/mini/[user]` endpoints. These are the portable half of ghfind's
//! presentation surface: given a [`Scoring`], emit the SVG. No database, no
//! session, no origin — which is exactly why they belong in a web engine and
//! the rest of ghfind does not.
//!
//! ## Escaping
//!
//! Every interpolated value goes through [`xml_escape`]. A GitHub username can
//! contain characters that would otherwise break the document, and a card
//! served from someone's README is rendered by someone else's browser — an
//! unescaped `<` in a label is an injection into a page the user trusts.
//!
//! ## Geometry
//!
//! The badge is laid out at a fixed 7px-per-character advance with a 10px
//! horizontal pad, which is what shields.io does and what every README already
//! renders at the right size. Nothing here measures glyphs; a card that is 2px
//! too wide is a cosmetic difference, whereas a card that overflows the viewBox
//! is clipped text.

use super::{Scoring, Tier};

/// Hex fill for a tier band.
///
/// Ours, not upstream's — ghfind assigns these per-surface and does not export
/// them as a contract. Kept in one place so a badge and a card showing the same
/// score cannot drift apart.
pub fn tier_color(tier: Tier) -> &'static str {
    match tier {
        Tier::God => "#8957e5",
        Tier::Elite => "#3fb950",
        Tier::Solid => "#58a6ff",
        Tier::Npc => "#8b949e",
        Tier::Trash => "#f85149",
    }
}

/// Label colour, chosen for contrast against [`tier_color`].
pub fn tier_text_color(tier: Tier) -> &'static str {
    match tier {
        Tier::God | Tier::Trash => "#ffffff",
        _ => "#0d1117",
    }
}

/// Escape a string for inclusion in XML character data or an attribute value.
pub fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

/// Truncate to `max` characters, appending an ellipsis when cut.
///
/// Character-based, not byte-based, so a multi-byte name is never split
/// mid-codepoint into invalid UTF-8 in the output.
fn clip(s: &str, max: usize) -> String {
    let mut out: String = s.chars().take(max).collect();
    if s.chars().count() > max {
        out.push('…');
    }
    out
}

/// Width in px for `text` at the badge's advance width, plus its padding.
fn badge_width(text: &str) -> usize {
    // 7px per character is the shields.io advance at 11px font size.
    let chars = text.chars().count();
    chars * 7 + 20
}

/// The score badge: `score · tier` on the tier's colour.
///
/// The form that goes in a README: one line, self-describing, no state.
pub fn score_badge(username: &str, s: &Scoring) -> String {
    let left = clip(username, 32);
    let right = format!("{} · {}", format_score(s.final_score), s.tier.key());
    let w_left = badge_width(&left);
    let w_right = badge_width(&right);
    let total = w_left + w_right;
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{total}" height="20" role="img" aria-label="{alt}">
  <title>{alt}</title>
  <linearGradient id="s" x2="0" y2="100%">
    <stop offset="0" stop-color="#fff" stop-opacity=".7"/>
    <stop offset=".1" stop-color="#aaa" stop-opacity=".1"/>
    <stop offset=".9" stop-opacity=".3"/>
    <stop offset="1" stop-opacity=".5"/>
  </linearGradient>
  <clipPath id="r"><rect width="{total}" height="20" rx="3" fill="#fff"/></clipPath>
  <g clip-path="url(#r)">
    <rect width="{w_left}" height="20" fill="#555"/>
    <rect x="{w_left}" width="{w_right}" height="20" fill="{fill}"/>
    <rect width="{total}" height="20" fill="url(#s)"/>
  </g>
  <g fill="#fff" text-anchor="middle" font-family="Verdana,DejaVu Sans,sans-serif" font-size="11">
    <text x="{x_left}" y="14">{left_esc}</text>
    <text x="{x_right}" y="14" fill="{fg}">{right_esc}</text>
  </g>
</svg>"##,
        alt = xml_escape(&format!("{left}: {right}")),
        // Widths are computed from the raw string (escaping only adds
        // characters); the rendered text is the escaped form. A GitHub login
        // with a `<` in it must not be able to open an element in a README
        // someone else renders.
        left_esc = xml_escape(&left),
        right_esc = xml_escape(&right),
        fill = tier_color(s.tier),
        fg = tier_text_color(s.tier),
        x_left = w_left / 2,
        x_right = w_left + w_right / 2,
    )
}

/// The full profile card.
pub fn card(username: &str, s: &Scoring, sub_scores: &super::SubScores) -> String {
    let max = super::SUBSCORE_MAX;
    let rows = [
        ("Account maturity", sub_scores.account_maturity, max.account_maturity),
        ("Original project quality", sub_scores.original_project_quality, max.original_project_quality),
        ("Contribution quality", sub_scores.contribution_quality, max.contribution_quality),
        ("Ecosystem impact", sub_scores.ecosystem_impact, max.ecosystem_impact),
        ("Community influence", sub_scores.community_influence, max.community_influence),
        ("Activity authenticity", sub_scores.activity_authenticity, max.activity_authenticity),
    ];
    const W: usize = 420;
    const ROW_H: usize = 22;
    const TOP: usize = 76;
    let height = TOP + rows.len() * ROW_H + 52;

    let mut body = String::new();
    for (i, (label, value, ceiling)) in rows.iter().enumerate() {
        let y = TOP + i * ROW_H;
        let frac = if *ceiling > 0.0 { (*value / *ceiling).clamp(0.0, 1.0) } else { 0.0 };
        let bar_w = (frac * 300.0).round() as usize;
        body.push_str(&format!(
            r##"  <text x="20" y="{ty}" class="lbl">{label}</text>
  <rect x="230" y="{by}" width="300" height="10" rx="5" fill="#21262d"/>
  <rect x="230" y="{by}" width="{bar_w}" height="10" rx="5" fill="{fill}"/>
  <text x="410" y="{ty}" class="val" text-anchor="end">{value}</text>
"##,
            ty = y + 10,
            by = y + 2,
            label = xml_escape(label),
            fill = tier_color(s.tier),
            value = format!("{value:.1}"),
        ));
    }

    let flags = if s.red_flags.is_empty() {
        "<text x=\"20\" y=\"{y}\" class=\"note\">No penalizing red flags</text>".replace("{y}", &(height - 24).to_string())
    } else {
        let names: Vec<String> = s.red_flags.iter().map(|f| f.flag.clone()).collect();
        format!(
            "<text x=\"20\" y=\"{}\" class=\"note\">{} red flag{}: {}</text>",
            height - 24,
            names.len(),
            if names.len() == 1 { "" } else { "s" },
            xml_escape(&clip(&names.join(", "), 64))
        )
    };

    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{height}" viewBox="0 0 {W} {height}" role="img" aria-label="{alt}">
  <style>
    .bg {{ fill:#0d1117 }}
    .name {{ fill:#e6edf3; font:600 18px Verdana,sans-serif }}
    .score {{ fill:{fill}; font:700 28px Verdana,sans-serif }}
    .tier {{ fill:#8b949e; font:12px Verdana,sans-serif }}
    .lbl {{ fill:#8b949e; font:11px Verdana,sans-serif }}
    .val {{ fill:#e6edf3; font:600 11px Verdana,sans-serif }}
    .note {{ fill:#8b949e; font:10px Verdana,sans-serif }}
    text {{ font-family: Verdana,DejaVu Sans,sans-serif }}
  </style>
  <rect class="bg" width="{W}" height="{height}" rx="8"/>
  <rect x="0" y="0" width="{W}" height="4" rx="2" fill="{fill}"/>
  <text x="20" y="32" class="name">{username}</text>
  <text x="20" y="62" class="score">{score}</text>
  <text x="{sx}" y="62" class="tier">{tier}</text>
{body}{flags}
</svg>"##,
        alt = xml_escape(&format!("{username} score {}/100", s.final_score)),
        fill = tier_color(s.tier),
        username = xml_escape(&clip(username, 28)),
        score = format_score(s.final_score),
        sx = 60 + (format_score(s.final_score).len() * 18),
        tier = xml_escape(&clip(s.tier.label(), 40)),
    )
}

/// A compact one-line card, for a README where a full card will not fit.
pub fn mini_card(username: &str, s: &Scoring) -> String {
    let score = format_score(s.final_score);
    const W: usize = 200;
    const H: usize = 28;
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{W}" height="{H}" viewBox="0 0 {W} {H}" role="img" aria-label="{alt}">
  <rect width="{W}" height="{H}" rx="6" fill="#0d1117"/>
  <rect x="0" y="0" width="4" height="{H}" rx="2" fill="{fill}"/>
  <text x="14" y="18" fill="#e6edf3" font-family="Verdana,sans-serif" font-size="12">{username}</text>
  <text x="{sx}" y="18" fill="{fill}" font-family="Verdana,sans-serif" font-size="12" font-weight="700" text-anchor="end">{score}</text>
</svg>"##,
        alt = xml_escape(&format!("{username} {score} · {}", s.tier.label())),
        fill = tier_color(s.tier),
        username = xml_escape(&clip(username, 12)),
        sx = W - 12,
    )
}

/// Render a score the way a badge should: no trailing `.0`.
pub fn format_score(v: f64) -> String {
    if (v - v.round()).abs() < 0.005 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.2}")
    }
}

/// `greenhouse score_user` → the JSON body an MCP client receives.
///
/// Shape mirrors the upstream tool response so a client can consume either
/// without branching on which server answered.
pub fn score_response(username: &str, s: &Scoring) -> serde_json::Value {
    serde_json::json!({
        "username": username,
        "final_score": s.final_score,
        "tier": s.tier.key(),
        "tier_label": s.tier_label,
        "tier_token": s.tier.upstream_token(),
        "base_score": s.base_score,
        "total_penalty": s.total_penalty,
        "sub_scores": s.sub_scores,
        "red_flags": s.red_flags,
        "risk": {
            "version": s.risk_assessment.version,
            "score": s.risk_assessment.risk_score,
            "level": s.risk_assessment.level.as_str(),
            "confidence": s.risk_assessment.confidence,
            "coverage": s.risk_assessment.coverage,
            "signal_count": s.risk_assessment.signals.len(),
        },
    })
}
