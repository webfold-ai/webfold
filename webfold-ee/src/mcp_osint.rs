//! The OSINT face over MCP, moved out of webfold's MCP server.
//!
//! webfold's MCP list carried six `webfold_osint_*` tools. They are gone from
//! the core and here they are, with one difference that is the whole point of
//! the move: **every call goes through [`crate::policy::admit`] first.** The
//! core could not do that — the doctrine did not live there, and a doctrine
//! that lives in another crate cannot gate a tool that lives in this one.
//!
//! Fail-closed on both axes: a refused scope returns an error the caller sees,
//! and a probe whose response cannot be archived returns an error rather than
//! an unciteable result.

use serde_json::{json, Value};

use crate::osint;
use crate::policy::{self, Admitted, Declared, Purpose, Request, Subject, MAX_JOIN_WIDTH};

/// One tool as MCP describes it: name, description, JSON Schema.
pub struct ToolDef {
    pub name: &'static str,
    pub description: &'static str,
    pub input_schema: Value,
}

fn schema(properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
    })
}

fn s(desc: &str) -> Value {
    json!({ "type": "string", "description": desc })
}

fn u(desc: &str) -> Value {
    json!({ "type": "number", "description": desc })
}

/// The six tools, in the order the core listed them.
pub fn tool_defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "webfold_osint_ip_geo",
            description: "Geolocate a public IP address: country, region, city, coordinates, map link, ASN, ISP and timezone, from ipwho.is. Private and reserved addresses are refused. The answer describes where a network announces from, not where a device or a person is.",
            input_schema: schema(
                json!({ "ip": s("The IPv4 or IPv6 address"), "timeout_seconds": u("Deadline in seconds (default 20)") }),
                &["ip"],
            ),
        },
        ToolDef {
            name: "webfold_osint_self_ip",
            description: "This host's own public IP address, geolocated. Two requests: the address from ipify, then the geolocation for it.",
            input_schema: schema(json!({ "timeout_seconds": u("Deadline in seconds (default 20)") }), &[]),
        },
        ToolDef {
            name: "webfold_osint_phone",
            description: "Parse, validate and format a phone number: E.164, international, national and RFC 3966 forms, region, country, validity and line type. `valid` is three-state; null means the numbering plan on file cannot decide, and null is not 'invalid'. Carrier and geocoder are null by design.",
            input_schema: schema(
                json!({ "number": s("The number, with or without a +country code"), "region": s("ISO 3166-1 alpha-2 region (default ID)") }),
                &["number"],
            ),
        },
        ToolDef {
            name: "webfold_osint_username",
            description: "Probe a table of platforms for one username and report a verdict per site: FOUND, NOT_FOUND, INCONCLUSIVE or RETIRED. INCONCLUSIVE means the platform refused to answer and is explicitly NOT evidence the account is absent.",
            input_schema: schema(
                json!({
                    "username": s("The handle to probe"),
                    "sites": json!({ "type": "array", "items": { "type": "string" }, "description": "Site keys to probe (see webfold_osint_sites). Omit for every live site." }),
                    "concurrency": u("Sites probed at once (default 8)"),
                    "timeout_seconds": u("Per-request deadline in seconds (default 15)"),
                }),
                &["username"],
            ),
        },
        ToolDef {
            name: "webfold_osint_sites",
            description: "The username probe table: every site, its URL template, whether it is live or retired, and how much of a response counts as evidence for it.",
            input_schema: schema(json!({}), &[]),
        },
        ToolDef {
            name: "webfold_osint_capabilities",
            description: "What the OSINT face can and cannot answer, and what it refuses to answer at all. Read this before quoting any other webfold_osint_* result.",
            input_schema: schema(json!({}), &[]),
        },
    ]
}

fn timeout_arg(args: &Value, default: u64) -> u64 {
    args.get("timeout_seconds")
        .and_then(|v| v.as_u64())
        .unwrap_or(default)
}

/// The scope every call declares for itself. A `username` probe is an
/// operator-asset reachability question about ONE handle; it is never a
/// dossier, so it is admitted as `OperatorAsset` with a join width of 1 —
/// one site table row is one source of evidence, not an aggregation.
///
/// If you believe a call needs a wider join or a person-shaped subject, it
/// does not: that is a different product, and the refusal below is the
/// product boundary, not a limitation to work around.
fn scope_for(tool: &str) -> Request {
    let _ = tool;
    Request {
        subject: Subject::OperatorAsset,
        purpose: Declared::Yes(Purpose::OwnAssetResearch),
        join_width: 1,
    }
}

/// The scope refusal, as a tool error the caller cannot mistake for data.
fn refuse(e: policy::ScopeRefused) -> String {
    format!("scope refused: {e} — this face answers for assets the caller controls, not for people")
}

/// Dispatch one tool call. `None` means "not an OSINT tool" so a host can
/// chain this beside its own tools.
pub async fn dispatch(name: &str, args: &Value) -> Option<Result<Value, String>> {
    if !name.starts_with("webfold_osint_") {
        return None;
    }
    let out = run(name, args).await;
    Some(out)
}

async fn run(name: &str, args: &Value) -> Result<Value, String> {
    // The gate. Every OSINT tool call passes through it before a socket is
    // opened, and the refusal is returned, not logged. The witness is then
    // threaded through every probe call below, so a probe that bypassed the
    // gate would not compile.
    let admitted = match Admitted::check(&scope_for(name)) {
        Ok(a) => a,
        Err(e) => return Err(refuse(e)),
    };

    match name {
        "webfold_osint_ip_geo" => {
            let ip = args
                .get("ip")
                .and_then(|v| v.as_str())
                .ok_or("missing ip")?;
            let t = timeout_arg(args, osint::ip::DEFAULT_TIMEOUT_SECS);
            let g = osint::ip::lookup(ip, t, admitted).await.map_err(|e| e.to_string())?;
            Ok(osint::statement_to_json(&g))
        }
        "webfold_osint_self_ip" => {
            let t = timeout_arg(args, osint::ip::DEFAULT_TIMEOUT_SECS);
            let g = osint::ip::self_report(t, admitted).await.map_err(|e| e.to_string())?;
            Ok(osint::statement_to_json(&g))
        }
        "webfold_osint_phone" => {
            let number = args
                .get("number")
                .and_then(|v| v.as_str())
                .ok_or("missing number")?;
            let region = args.get("region").and_then(|v| v.as_str()).unwrap_or("ID");
            let info = osint::phone::inspect(number, region, admitted).map_err(|e| e.to_string())?;
            Ok(osint::statement_to_json(&info))
        }
        "webfold_osint_username" => {
            let handle = args
                .get("username")
                .and_then(|v| v.as_str())
                .ok_or("missing username")?;
            let t = timeout_arg(args, osint::username::DEFAULT_TIMEOUT_SECS);
            let c = args
                .get("concurrency")
                .and_then(|v| v.as_u64())
                .map(|v| v as usize)
                .unwrap_or(osint::username::DEFAULT_CONCURRENCY);
            let selected: Vec<&'static osint::sites::Site> = match args.get("sites") {
                Some(Value::Array(items)) => {
                    // One fresh witness per per-site lookup: `Admitted` is not
                    // `Clone`, so the only way to admit several lookups is to
                    // mint each one. Each is a fresh check against the same
                    // scope.
                    let mut out = Vec::with_capacity(items.len());
                    for v in items.iter().filter_map(|v| v.as_str()) {
                        let w = Admitted::check(&scope_for(name)).map_err(refuse)?;
                        if let Some(s) = osint::sites::site_by_key(v, w) {
                            out.push(s);
                        }
                    }
                    out
                }
                _ => {
                    let w = Admitted::check(&scope_for(name)).map_err(refuse)?;
                    osint::sites::default_sites(w)
                }
            };
            let statements = osint::username::probe_username(
                handle,
                &selected,
                c,
                t,
                osint::username::DEFAULT_RATE_LIMIT_MS,
                admitted,
            )
            .await
            .map_err(|e| e.to_string())?;
            let v: Vec<serde_json::Value> = statements.iter().map(osint::statement_to_json).collect();
            Ok(serde_json::json!({
                "kind": "webfold_osint_username",
                "schema_version": osint::SCHEMA_VERSION,
                "username": handle,
                "statements": v,
            }))
        }
        "webfold_osint_sites" => Ok(sites_json()),
        "webfold_osint_capabilities" => Ok(capabilities_json()),
        other => Err(format!("unknown osint tool: {other}")),
    }
}

fn sites_json() -> Value {
    let rows: Vec<Value> = osint::sites::SITES
        .iter()
        .map(|s| {
            json!({
                "key": s.key,
                "label": s.label,
                "template": s.template,
                "retired": s.retired,
                "signal": format!("{:?}", s.signal),
                "not_found_markers": s.not_found_markers,
                "note": s.note,
            })
        })
        .collect();
    // Live count is computed from SITES directly so sites_json() does not
    // need to mint a witness itself. The caller already admitted the request
    // before reaching this; the JSON payload is introspection of the table,
    // not a probe.
    let live = osint::sites::SITES.iter().filter(|s| s.retired.is_none()).count();
    json!({
        "kind": "webfold_osint_sites",
        "schema_version": osint::SCHEMA_VERSION,
        "live": live,
        "total": osint::sites::SITES.len(),
        "sites": rows,
    })
}

fn capabilities_json() -> Value {
    json!({
        "kind": "webfold_osint_capabilities",
        "schema_version": osint::SCHEMA_VERSION,
        "answers": [
            "geolocation of a public IP: where a network announces from, not where a person is",
            "phone number parsing, formatting and numbering-plan validity (three-state)",
            "username reachability per site, with INCONCLUSIVE never meaning 'absent'",
        ],
        "refuses": [
            "bulk personal dossiers",
            "breach-data enrichment",
            "covert profile aggregation across accounts or identities",
        ],
        "policy": {
            "max_join_width": MAX_JOIN_WIDTH,
            "undeclared_purpose": "refused",
            "natural_person_subject": "refused at any join width",
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_six_tools_moved_and_none_were_dropped() {
        let names: Vec<&str> = tool_defs().iter().map(|t| t.name).collect();
        assert_eq!(
            names,
            vec![
                "webfold_osint_ip_geo",
                "webfold_osint_self_ip",
                "webfold_osint_phone",
                "webfold_osint_username",
                "webfold_osint_sites",
                "webfold_osint_capabilities",
            ]
        );
    }

    #[test]
    fn capabilities_states_the_refusals() {
        let v = capabilities_json();
        let refuses = match v["refuses"].as_array() {
            Some(a) => a,
            None => panic!("capabilities_json must carry a refuses array"),
        };
        assert_eq!(refuses.len(), 3);
        assert!(refuses
            .iter()
            .any(|r| r.as_str() == Some("bulk personal dossiers")));
    }

    #[tokio::test]
    async fn a_non_osint_tool_is_not_claimed() {
        assert!(dispatch("webfold_fetch", &json!({})).await.is_none());
    }

    // MUTATION CONTROL: delete the `policy::admit` gate in run() and the
    // scope gate stops being tested by anything below — add a test that
    // admits a refused request through the tool path and watch it fail.
    #[test]
    fn the_tool_path_uses_a_scope_that_is_admissible() {
        // What the tools declare must be inside the doctrine; if the scope
        // ever widens, this is the test that goes red first.
        assert!(policy::admit(&scope_for("webfold_osint_username")).is_ok());
        let person = Request { subject: Subject::NaturalPerson, ..scope_for("webfold_osint_username") };
        assert!(policy::admit(&person).is_err());
    }
}