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

use crate::cli_osint::{parse_purpose, parse_subject};
use crate::osint;
use crate::policy::{Admitted, Declared, Request, Subject, MAX_JOIN_WIDTH};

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

/// Properties every gate-bearing tool carries: `subject`, `purpose`,
/// `join_width`. Absent `purpose` refuses (`Declared::No`), absent
/// `subject` defaults to `OperatorAsset`, absent `join_width` defaults
/// to `1`. The doctrine is the contract; the schema just documents it.
fn scope_properties() -> Value {
    json!({
        "subject": json!({
            "type": "string",
            "enum": ["public_company", "domain", "threat_report",
                     "operator_asset", "natural_person", "breach_lookup"],
            "description": "What the request is about. OperatorAsset for the operator's own \
             infrastructure or handles; PublicCompany / Domain / ThreatReport for non-person \
             subjects; NaturalPerson is always refused at any join width.",
        }),
        "purpose": json!({
            "type": "string",
            "enum": ["public_record_research", "own_asset_research", "threat_intel_research"],
            "description": "Why the data is being collected. Absent purpose refuses per \
             policy::ScopeRefused::PurposeUndeclared — the gate's fail-closed default.",
        }),
        "join_width": json!({
            "type": "number",
            "minimum": 0,
            "maximum": 8,
            "description": "How many sources this one request joins across (max 8). \
             join_width > 8 refuses as a bulk personal dossier.",
        }),
    })
}

/// The six tools, in the order the core listed them.
pub fn tool_defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "webfold_osint_ip_geo",
            description: "Geolocate a public IP address: country, region, city, coordinates, map link, ASN, ISP and timezone, from ipwho.is. Private and reserved addresses are refused. The answer describes where a network announces from, not where a device or a person is.",
            input_schema: schema(
                json!(merge(json!({ "ip": s("The IPv4 or IPv6 address"), "timeout_seconds": u("Deadline in seconds (default 20)") }), scope_properties())),
                &["ip"],
            ),
        },
        ToolDef {
            name: "webfold_osint_self_ip",
            description: "This host's own public IP address, geolocated. Two requests: the address from ipify, then the geolocation for it.",
            input_schema: schema(
                json!(merge(json!({ "timeout_seconds": u("Deadline in seconds (default 20)") }), scope_properties())),
                &[],
            ),
        },
        ToolDef {
            name: "webfold_osint_phone",
            description: "Parse, validate and format a phone number: E.164, international, national and RFC 3966 forms, region, country, validity and line type. `valid` is three-state; null means the numbering plan on file cannot decide, and null is not 'invalid'. Carrier and geocoder are null by design. Requires subject=operator_asset (a phone number is a handle a person owns).",
            input_schema: schema(
                json!(merge(json!({ "number": s("The number, with or without a +country code"), "region": s("ISO 3166-1 alpha-2 region (default ID)") }), scope_properties())),
                &["number"],
            ),
        },
        ToolDef {
            name: "webfold_osint_username",
            description: "Probe a table of platforms for one username and report a verdict per site: FOUND, NOT_FOUND, INCONCLUSIVE or RETIRED. INCONCLUSIVE means the platform refused to answer and is explicitly NOT evidence the account is absent. Requires subject=operator_asset (a username is a handle a person owns).",
            input_schema: schema(
                json!(merge(json!({
                    "username": s("The handle to probe"),
                    "sites": json!({ "type": "array", "items": { "type": "string" }, "description": "Site keys to probe (see webfold_osint_sites). Omit for every live site." }),
                    "concurrency": u("Sites probed at once (default 8)"),
                    "timeout_seconds": u("Per-request deadline in seconds (default 15)"),
                }), scope_properties())),
                &["username"],
            ),
        },
        ToolDef {
            name: "webfold_osint_sites",
            description: "The username probe table: every site, its URL template, whether it is live or retired, and how much of a response counts as evidence for it. Introspection still goes through the gate: absent purpose refuses.",
            input_schema: schema(
                json!(scope_properties()),
                &[],
            ),
        },
        ToolDef {
            name: "webfold_osint_capabilities",
            description: "What the OSINT face can and cannot answer, and what it refuses to answer at all. Read this before quoting any other webfold_osint_* result. Introspection still goes through the gate: absent purpose refuses.",
            input_schema: schema(
                json!(scope_properties()),
                &[],
            ),
        },
    ]
}

/// Merge two JSON object values. The right-hand object's keys win on
/// conflict, which is the natural merge for the scope-properties pattern
/// (per-tool properties first, scope properties on top).
fn merge(a: Value, b: Value) -> Value {
    let mut out = a.as_object().cloned().unwrap_or_default();
    if let Some(b) = b.as_object() {
        for (k, v) in b {
            out.insert(k.clone(), v.clone());
        }
    }
    Value::Object(out)
}

fn timeout_arg(args: &Value, default: u64) -> u64 {
    args.get("timeout_seconds")
        .and_then(|v| v.as_u64())
        .unwrap_or(default)
}

/// Build the scope for this tool call from the JSON arguments. Defaults
/// match the CLI: subject `OperatorAsset`, purpose `Declared::No`, join
/// width `1`. Absent `purpose` produces `Declared::No`, and `admit()`
/// refuses with [`crate::policy::ScopeRefused::PurposeUndeclared`].
///
/// The doctrine is the same shape as the CLI's `scope_from_args`; the
/// MCP side reads `subject`/`purpose`/`join_width` from the JSON args
/// instead of from CLI flags. Both faces are bound by the same gate.
fn scope_from_args(args: &Value) -> Result<Request, String> {
    let subject = match args.get("subject").and_then(|v| v.as_str()) {
        None => Subject::OperatorAsset,
        Some(s) => parse_subject(s).ok_or_else(|| {
            format!(
                "unknown subject: {s:?}; expected one of public_company, domain, \
                 threat_report, operator_asset, natural_person, breach_lookup"
            )
        })?,
    };
    let purpose = match args.get("purpose").and_then(|v| v.as_str()) {
        None => Declared::No,
        Some(s) => Declared::Yes(parse_purpose(s).ok_or_else(|| {
            format!(
                "unknown purpose: {s:?}; expected one of public_record_research, \
                 own_asset_research, threat_intel_research"
            )
        })?),
    };
    let join_width: u16 = match args.get("join_width").and_then(|v| v.as_u64()) {
        None => 1,
        Some(n) => n
            .try_into()
            .map_err(|_| format!("join_width {n} does not fit in u16"))?,
    };
    Ok(Request {
        subject,
        purpose,
        join_width,
    })
}

/// The scope refusal, as a tool error the caller cannot mistake for data.
fn refuse(e: crate::policy::ScopeRefused) -> String {
    format!("scope refused: {e} — this face answers for assets the caller controls, not for people")
}

/// The probe-specific rule: `phone` and `username` identify a person, so
/// they are admitted only when the caller declared subject
/// `OperatorAsset`. The gate does not enforce this (it does not know
/// which probe is which), so the rule lives here at the tool boundary.
fn require_operator_asset(scope: &Request, probe: &str) -> Result<(), String> {
    if scope.subject == Subject::OperatorAsset {
        Ok(())
    } else {
        Err(format!(
            "{probe}: subject must be OperatorAsset (declares the handle or number as your \
             own asset); got {:?}. EE-SCOPE.md §3 — phone and username identify a person, so \
             they are not in scope as research subjects.",
            scope.subject
        ))
    }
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
    let scope = scope_from_args(args)?;
    let admitted = match Admitted::check(&scope) {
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
            let g = osint::ip::lookup(ip, t, admitted)
                .await
                .map_err(|e| e.to_string())?;
            Ok(osint::statement_to_json(&g))
        }
        "webfold_osint_self_ip" => {
            let t = timeout_arg(args, osint::ip::DEFAULT_TIMEOUT_SECS);
            let g = osint::ip::self_report(t, admitted)
                .await
                .map_err(|e| e.to_string())?;
            Ok(osint::statement_to_json(&g))
        }
        "webfold_osint_phone" => {
            require_operator_asset(&scope, "webfold_osint_phone")?;
            let number = args
                .get("number")
                .and_then(|v| v.as_str())
                .ok_or("missing number")?;
            let region = args.get("region").and_then(|v| v.as_str()).unwrap_or("ID");
            let info =
                osint::phone::inspect(number, region, admitted).map_err(|e| e.to_string())?;
            Ok(osint::statement_to_json(&info))
        }
        "webfold_osint_username" => {
            require_operator_asset(&scope, "webfold_osint_username")?;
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
                        let w = Admitted::check(&scope).map_err(refuse)?;
                        if let Some(s) = osint::sites::site_by_key(v, w) {
                            out.push(s);
                        }
                    }
                    out
                }
                _ => {
                    let w = Admitted::check(&scope).map_err(refuse)?;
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
            let v: Vec<serde_json::Value> =
                statements.iter().map(osint::statement_to_json).collect();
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
    let live = osint::sites::SITES
        .iter()
        .filter(|s| s.retired.is_none())
        .count();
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
        // The caller supplies the scope via `subject`/`purpose`/`join_width`
        // JSON args (DEFECT 1); a call without `purpose` defaults to
        // `Declared::No`, and `admit()` refuses it. So the path below
        // exercises the doctrine with an explicit declared scope.
        let declared = json!({
            "subject": "operator_asset",
            "purpose": "own_asset_research",
            "join_width": 1,
        });
        let scope = scope_from_args(&declared)
            .unwrap_or_else(|e| panic!("the declared scope must parse: {e}"));
        assert!(crate::policy::admit(&scope).is_ok());
        // And a NaturalPerson subject is refused at any width — the test
        // that goes red if the boundary in policy::admit is ever removed.
        let person = Request {
            subject: Subject::NaturalPerson,
            ..scope
        };
        assert!(crate::policy::admit(&person).is_err());
    }

    // ---------------------------------------------------------------------------
    // DEFECT 1 mutation controls: the new `scope_from_args` is what binds the
    // gate to caller-supplied flags, so a probe that bypasses it must not
    // compile, and a request with the wrong shape must refuse. Each test
    // below names the failure mode it pins.
    // ---------------------------------------------------------------------------

    // The CLI / MCP entry points with NO declaration are refused. The caller
    // supplied no `subject`/`purpose`/`join_width`, so the default `Declared::No`
    // falls into the gate and refuses as `PurposeUndeclared`. Restore the
    // constant `scope_for` and the gate passes unconditionally — this test
    // is the one that goes red.
    #[tokio::test]
    async fn mcp_with_no_declaration_refuses_purpose_undeclared() {
        let out = dispatch("webfold_osint_phone", &json!({"number": "+6281234567890"})).await;
        match out {
            Some(Err(msg)) => assert!(
                msg.contains("purpose undeclared"),
                "absent purpose must refuse as PurposeUndeclared; got: {msg}"
            ),
            Some(Ok(_)) => panic!("absent purpose must refuse; the probe ran"),
            None => panic!("the osint tool must still be claimed here"),
        }
    }

    // `natural_person` is the doctrinal boundary: refused at any join width.
    // This is the second half of `the_tool_path_uses_a_scope_that_is_admissible`
    // (the test above), exercised through the tool path so the gate at the
    // boundary is the load-bearing one, not the in-test helper.
    #[tokio::test]
    async fn mcp_with_subject_natural_person_refuses_covert_aggregation() {
        let args = json!({
            "subject": "natural_person",
            "purpose": "public_record_research",
            "join_width": 1,
            "number": "+6281234567890",
        });
        let out = dispatch("webfold_osint_phone", &args).await;
        match out {
            Some(Err(msg)) => assert!(
                msg.contains("covert profile aggregation") || msg.contains("natural person"),
                "NaturalPerson must refuse; got: {msg}"
            ),
            Some(Ok(_)) => panic!("NaturalPerson must refuse; the probe ran"),
            None => panic!("the osint tool must still be claimed here"),
        }
    }

    // The phone probe with a declared own-asset runs locally (it does not
    // touch the network) and returns a Statement. A successful admit is
    // what "the probe runs" means here.
    #[tokio::test]
    async fn mcp_phone_with_declared_own_asset_admits_and_runs() {
        let args = json!({
            "subject": "operator_asset",
            "purpose": "own_asset_research",
            "join_width": 1,
            "number": "+6281234567890",
        });
        let out = dispatch("webfold_osint_phone", &args).await;
        match out {
            Some(Ok(v)) => {
                assert_eq!(v["prop"].as_str(), Some("phone_parse_report"));
                assert!(
                    v["value"].as_str().unwrap_or("").contains("+6281234567890"),
                    "the report must name the number that was probed"
                );
            }
            Some(Err(msg)) => panic!("declared own-asset must admit; got refusal: {msg}"),
            None => panic!("the osint tool must still be claimed here"),
        }
    }

    // Username probe without an explicit own-asset declaration is refused:
    // the gate runs and the per-tool rule `require_operator_asset` refuses.
    #[tokio::test]
    async fn mcp_username_without_own_asset_refuses() {
        // Subject is set so the gate runs to the next boundary; the
        // per-tool rule then refuses because subject != OperatorAsset.
        let args = json!({
            "subject": "public_company",
            "purpose": "public_record_research",
            "join_width": 1,
            "username": "torvalds",
        });
        let out = dispatch("webfold_osint_username", &args).await;
        match out {
            Some(Err(msg)) => assert!(
                msg.contains("OperatorAsset") || msg.contains("operator_asset"),
                "username probe must refuse without subject=operator_asset; got: {msg}"
            ),
            Some(Ok(_)) => panic!("username probe without own-asset must refuse; the probe ran"),
            None => panic!("the osint tool must still be claimed here"),
        }
    }
}
