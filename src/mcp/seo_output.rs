use super::*;

pub(super) fn seo_to_json(a: &seo::SeoAnalysis) -> JsonValue {
    let signals: Vec<JsonValue> = a
        .signals
        .iter()
        .map(|s| {
            JsonValue::Object(vec![
                (
                    "severity".to_string(),
                    JsonValue::String(format!("{:?}", s.severity)),
                ),
                ("code".to_string(), JsonValue::String(s.code.to_string())),
                ("message".to_string(), JsonValue::String(s.message.clone())),
            ])
        })
        .collect();

    let headings: Vec<JsonValue> = a
        .headings
        .iter()
        .map(|h| {
            JsonValue::Object(vec![
                ("level".to_string(), JsonValue::Number(h.level as f64)),
                ("text".to_string(), JsonValue::String(h.text.clone())),
            ])
        })
        .collect();

    let json_ld: Vec<JsonValue> = a
        .json_ld
        .iter()
        .map(|j| {
            JsonValue::Object(vec![
                ("type".to_string(), JsonValue::String(j.type_name.clone())),
                ("raw".to_string(), JsonValue::String(j.raw.clone())),
            ])
        })
        .collect();

    let og: JsonValue = JsonValue::Object(
        a.og.iter()
            .map(|(k, v)| (k.clone(), JsonValue::String(v.clone())))
            .collect(),
    );

    let twitter: JsonValue = JsonValue::Object(
        a.twitter
            .iter()
            .map(|(k, v)| (k.clone(), JsonValue::String(v.clone())))
            .collect(),
    );

    let social = JsonValue::Object(vec![
        (
            "twitter".to_string(),
            JsonValue::Array(
                a.social_handles
                    .twitter
                    .iter()
                    .map(|s| JsonValue::String(s.clone()))
                    .collect(),
            ),
        ),
        (
            "github".to_string(),
            JsonValue::Array(
                a.social_handles
                    .github
                    .iter()
                    .map(|s| JsonValue::String(s.clone()))
                    .collect(),
            ),
        ),
        (
            "linkedin".to_string(),
            JsonValue::Array(
                a.social_handles
                    .linkedin
                    .iter()
                    .map(|s| JsonValue::String(s.clone()))
                    .collect(),
            ),
        ),
        (
            "facebook".to_string(),
            JsonValue::Array(
                a.social_handles
                    .facebook
                    .iter()
                    .map(|s| JsonValue::String(s.clone()))
                    .collect(),
            ),
        ),
        (
            "instagram".to_string(),
            JsonValue::Array(
                a.social_handles
                    .instagram
                    .iter()
                    .map(|s| JsonValue::String(s.clone()))
                    .collect(),
            ),
        ),
        (
            "youtube".to_string(),
            JsonValue::Array(
                a.social_handles
                    .youtube
                    .iter()
                    .map(|s| JsonValue::String(s.clone()))
                    .collect(),
            ),
        ),
        (
            "tiktok".to_string(),
            JsonValue::Array(
                a.social_handles
                    .tiktok
                    .iter()
                    .map(|s| JsonValue::String(s.clone()))
                    .collect(),
            ),
        ),
    ]);

    JsonValue::Object(vec![
        ("url".to_string(), JsonValue::String(a.url.clone())),
        (
            "resolved_url".to_string(),
            JsonValue::String(a.resolved_url.clone()),
        ),
        ("title".to_string(), JsonValue::String(a.title.clone())),
        (
            "meta_description".to_string(),
            JsonValue::String(a.meta_description.clone()),
        ),
        ("headings".to_string(), JsonValue::Array(headings)),
        ("og".to_string(), og),
        ("twitter".to_string(), twitter),
        ("json_ld".to_string(), JsonValue::Array(json_ld)),
        (
            "robots".to_string(),
            a.robots
                .as_ref()
                .map(|s| JsonValue::String(s.clone()))
                .unwrap_or(JsonValue::Null),
        ),
        (
            "canonical".to_string(),
            a.canonical
                .as_ref()
                .map(|s| JsonValue::String(s.clone()))
                .unwrap_or(JsonValue::Null),
        ),
        (
            "word_count".to_string(),
            JsonValue::Number(a.word_count as f64),
        ),
        (
            "internal_links".to_string(),
            JsonValue::Number(a.internal_links as f64),
        ),
        (
            "external_links".to_string(),
            JsonValue::Number(a.external_links as f64),
        ),
        (
            "emails".to_string(),
            JsonValue::Array(
                a.emails
                    .iter()
                    .map(|e| JsonValue::String(e.clone()))
                    .collect(),
            ),
        ),
        (
            "phones".to_string(),
            JsonValue::Array(
                a.phones
                    .iter()
                    .map(|p| JsonValue::String(p.clone()))
                    .collect(),
            ),
        ),
        ("social_handles".to_string(), social),
        ("signals".to_string(), JsonValue::Array(signals)),
    ])
}
