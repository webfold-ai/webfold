//! Evidence from complete OpenAPI JSON only. Never invoke described operations,
//! resolve remote references or equate documentation with a live transaction.
use serde_json::Value;
use std::collections::BTreeSet;

fn resolve<'a>(root: &'a Value, mut v: &'a Value) -> Option<&'a Value> {
    for _ in 0..12 {
        match v.get("$ref") {
            None => return Some(v),
            Some(r) => v = root.pointer(r.as_str()?.strip_prefix('#')?)?,
        }
    }
    None
}

fn header(v: &Value, name: &str) -> bool {
    v["headers"]
        .as_object()
        .is_some_and(|h| h.keys().any(|k| k.eq_ignore_ascii_case(name)))
}

fn text(v: &Value) -> bool {
    v.as_str().is_some_and(|s| !s.trim().is_empty())
}

fn typed(root: &Value, v: &Value) -> bool {
    resolve(root, v).is_some_and(|s| {
        text(&s["type"])
            || s["properties"].is_object()
            || ["oneOf", "anyOf", "allOf", "enum"]
                .iter()
                .any(|k| s[*k].as_array().is_some_and(|a| !a.is_empty()))
    })
}

pub(super) fn issues(root: &Value) -> BTreeSet<&'static str> {
    let mut result = BTreeSet::new();
    let mut ids = BTreeSet::new();
    if !root["openapi"]
        .as_str()
        .is_some_and(|v| v.starts_with("3."))
    {
        return result;
    }
    let Some(paths) = root["paths"].as_object() else {
        return result;
    };
    for (path, item) in paths {
        for method in [
            "get", "post", "put", "patch", "delete", "head", "options", "trace",
        ] {
            let op = &item[method];
            if !op.is_object() {
                continue;
            }
            let mut invalid = !text(&op["operationId"])
                || !ids.insert(op["operationId"].as_str())
                || !(text(&op["description"]) || text(&op["summary"]));
            let mut keyed = false;
            for p in [&item["parameters"], &op["parameters"]]
                .into_iter()
                .filter_map(Value::as_array)
                .flatten()
            {
                let Some(p) = resolve(root, p) else { continue };
                invalid |=
                    !text(&p["name"]) || (!typed(root, &p["schema"]) && !p["content"].is_object());
                keyed |= p["in"] == "header"
                    && p["name"]
                        .as_str()
                        .is_some_and(|s| s.eq_ignore_ascii_case("idempotency-key"));
            }
            // A genuine zero-argument operation needs no placeholder parameter.
            if let Some(body) = op.get("requestBody").and_then(|v| resolve(root, v)) {
                invalid |= !body["content"].as_object().is_some_and(|c| {
                    !c.is_empty() && c.values().all(|v| typed(root, &v["schema"]))
                });
            }
            if invalid {
                result.insert("AGENT_FUNCTION_SCHEMA");
            }
            let mcp = method == "post" && path.trim_end_matches('/').ends_with("/mcp");
            if matches!(method, "post" | "patch") && !mcp && op["x-read-only"] != true && !keyed {
                result.insert("AGENT_REPLAY_REVIEW");
            }
            let responses = &op["responses"];
            if let Some(job) = responses.get("202").and_then(|v| resolve(root, v)) {
                let ack = mcp
                    && job.get("content").is_none()
                    && (job["x-mcp-notification-ack"] == true
                        || job["description"]
                            .as_str()
                            .is_some_and(|s| s.to_ascii_lowercase().contains("notification")));
                let schema = &job["content"]["application/json"]["schema"];
                let props = resolve(root, schema).map(|s| &s["properties"]);
                let has =
                    |name: &str| props.is_some_and(|p| p.get(name).is_some_and(|v| typed(root, v)));
                if !ack
                    && !(header(job, "location")
                        || header(job, "operation-location")
                        || has("status_url")
                        || has("poll_url")
                        || job["links"].get("status").is_some())
                {
                    result.insert("AGENT_ASYNC_TRACKING");
                }
            }
            if let Some(throttle) = responses.get("429").and_then(|v| resolve(root, v)) {
                if !header(throttle, "retry-after") {
                    result.insert("AGENT_RATE_LIMIT_REVIEW");
                }
            }
        }
    }
    result
}

pub(crate) fn valid_lists(v: &Value) -> bool {
    [
        "authorization_servers",
        "scopes_supported",
        "bearer_methods_supported",
    ]
    .iter()
    .all(|key| {
        v.get(*key).is_none_or(|list| {
            list.as_array().is_some_and(|items| {
                items.iter().all(|s| {
                    text(s)
                        && (*key != "authorization_servers"
                            || url::Url::parse(s.as_str().unwrap_or("")).is_ok_and(|u| {
                                u.scheme() == "https"
                                    && u.has_host()
                                    && u.username().is_empty()
                                    && u.password().is_none()
                                    && u.fragment().is_none()
                                    && u.query().is_none()
                            }))
                })
            })
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn distinguishes_notification_and_job() {
        let mut doc = json!({"openapi":"3.1.0","paths":{"/api/mcp":{"post":{"operationId":"call","summary":"Call","responses":{"202":{"description":"Notification acknowledged"}}}}}});
        assert!(issues(&doc).is_empty());
        doc["paths"]["/jobs"] = doc["paths"]["/api/mcp"].clone();
        assert_eq!(
            issues(&doc),
            BTreeSet::from([
                "AGENT_ASYNC_TRACKING",
                "AGENT_FUNCTION_SCHEMA",
                "AGENT_REPLAY_REVIEW"
            ])
        );
        doc["paths"]["/jobs"]["post"]["operationId"] = json!("start");
        doc["paths"]["/jobs"]["parameters"] =
            json!([{"name":"idempotency-key","in":"header","schema":{"type":"string"}}]);
        doc["paths"]["/jobs"]["post"]["responses"]["202"]["headers"] =
            json!({"Location":{"schema":{"type":"string"}}});
        assert!(issues(&doc).is_empty());
    }
    #[test]
    fn no_input_and_local_refs() {
        let mut doc = json!({"openapi":"3.0.0","components":{"schemas":{"Query":{"type":"object"}}},"paths":{"/":{"get":{"operationId":"read","summary":"Read","responses":{"429":{"description":"Slow down"}}}}}});
        assert_eq!(issues(&doc), BTreeSet::from(["AGENT_RATE_LIMIT_REVIEW"]));
        let get = &mut doc["paths"]["/"]["get"];
        get["responses"]["429"]["headers"] = json!({"retry-after":{}});
        get["parameters"] =
            json!([{"name":"q","in":"query","schema":{"$ref":"#/components/schemas/Query"}}]);
        assert!(issues(&doc).is_empty());
        doc["components"]["schemas"]["Query"] = json!({});
        assert!(issues(&doc).contains("AGENT_FUNCTION_SCHEMA"));
    }
    #[test]
    fn issuer_and_scope_shapes() {
        assert!(valid_lists(
            &json!({"authorization_servers":["https://auth.example"],"scopes_supported":["read"]})
        ));
        for bad in [
            json!({"scopes_supported":"read"}),
            json!({"authorization_servers":["http://issuer.example"]}),
            json!({"bearer_methods_supported":[false]}),
        ] {
            assert!(!valid_lists(&bad));
        }
    }
}
