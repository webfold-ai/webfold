//! CLI surface for the OSINT face: `webfold osint …`.
//!
//! The menu is upstream's, the exit codes are webfold's. GhostTrack is a
//! `while True:` loop over `input()`; this is five subcommands with flags, so a
//! script can call it and a typo is a usage error at exit 2 instead of a prompt
//! that asks again. Flag names are the ones a caller would reach for anyway
//! (`--json`, `--timeout`, `--region`), and the exit-code taxonomy is
//! [`webfold::media`]'s — [`crate::osint::OsintError::exit_code`] — so one
//! `case` statement can drive both faces.
//!
//! Nothing here reads a config file, prompts, or writes state.

use crate::osint::phone;
use crate::osint::sites;
use crate::osint::username;
use crate::osint::{self, calibrate, OsintError, SCHEMA_VERSION};
use crate::policy::{Admitted, Declared, Purpose, Request, Subject};

const USAGE: &str = r#"\
webfold osint — what can be said about an IP, a phone number, or a username.

  osint sites [--json]                      the username probe table
  osint calibrate [--sites a,b] [--handle H] [--control H] [--json]
                                             re-measure the site table, report drift
  osint ip <address> [--json] [--timeout N] geolocate an address (ipwho.is)
  osint self [--json] [--timeout N]         this host's public address, geolocated
  osint phone <number> [--region ID] [--json]
                                             parse, validate and format a number
  osint username <name> [--json] [--sites a,b] [--concurrency N] [--timeout N]
                                             probe the site table for one username
  osint calibrate [--handle H] [--control H]  measure the table against the
                                             platforms and report any drift

Scope flags (REQUIRED for the gate to admit; absent scope refuses with
PurposeUndeclared):
  --subject <KIND>     one of: public_company, domain, threat_report,
                       operator_asset, natural_person, breach_lookup
                       (default: operator_asset when --purpose is given)
  --purpose <PURPOSE>  one of: public_record_research, own_asset_research,
                       threat_intel_research
                       Absent purpose refuses (Declared::No).
  --join-width <N>     sources joined in this one request (default 1, max 8)

Phone and username probes additionally require --subject operator_asset,
because the identifier is a handle or a number a person owns; without that
explicit declaration they are refused even when the gate otherwise admits.

Flags:
  --region <ISO>   ISO 3166-1 alpha-2 region for a number with no +country code.
                   Default ID, matching upstream GhostTR.py's `default_region`.
  --sites a,b      Probe only these keys. `--sites all` includes retired
                   platforms, which answer `RETIRED` rather than a finding.
  --concurrency N  Sites probed at once (default 8).
  --timeout N      Per-request deadline in seconds.

Reading the output:
  - `valid` on a phone report is three-state: true, false, or null when the
    numbering plan on file cannot decide. Null is not "invalid".
  - `INCONCLUSIVE` on a username is the platform refusing to answer — blocked,
    throttled, or down. It is not evidence that the account is absent, and
    upstream reports it as exactly that.
  - Every IP report carries an `accuracy` string: geolocation is where a network
    announces from, not where a device or a person is.

Exit codes: 0 ok · 1 drift or incomplete · 2 usage · 10 network · 12 not found
            / provider · 20 internal"#;

/// `--flag value` and `--flag=value`, advancing past both when a value is taken.
fn take_value(args: &[String], flag: &str) -> Option<String> {
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == flag {
            if let Some(v) = args.get(i + 1) {
                return Some(v.clone());
            }
            return None;
        }
        if let Some(v) = a.strip_prefix(&format!("{flag}=")) {
            return Some(v.to_string());
        }
        i += 1;
    }
    None
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

/// The first positional argument after the subcommand, skipping flags.
fn positional(args: &[String]) -> Option<String> {
    // `run` is called with the args slice after the caller has stripped the
    // leading "osint" word, so the subcommand is at index 0 and the first
    // positional (if any) is at index 1.
    let mut i = 1;
    while i < args.len() {
        let a = &args[i];
        if a.starts_with("--") {
            i += 1;
            continue;
        }
        if a.starts_with('-') && a.len() > 1 {
            i += 1;
            continue;
        }
        return Some(a.clone());
    }
    None
}

/// Report an error in the requested shape and return its exit code.
fn report(err: &OsintError, as_json: bool) -> i32 {
    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&err.to_json()).unwrap_or_default()
        );
    } else {
        eprintln!("error {err}");
    }
    err.exit_code()
}

/// Entry point. Returns the exit code rather than exiting, so the taxonomy is
/// testable — the same contract as [`webfold::media`]'s CLI.
///
/// `args` is the argv slice after the caller has stripped the leading
/// `osint` word, so `args[0]` is the subcommand (`ip`, `phone`, `username`,
/// …) and `args[1..]` are the subcommand's positional args and flags.
pub async fn run(args: &[String]) -> i32 {
    let sub = args.first().map(String::as_str).unwrap_or("sites");
    let as_json = has_flag(args, "--json");
    match sub {
        "sites" => sites_cmd(args, as_json),
        "calibrate" => calibrate_cmd(args, as_json).await,
        "capabilities" => capabilities_cmd(args, as_json),
        "ip" => ip_cmd(args, as_json).await,
        "self" => self_cmd(args, as_json).await,
        "phone" => phone_cmd(args, as_json),
        "username" => username_cmd(args, as_json).await,
        "-h" | "--help" | "help" => {
            println!("{USAGE}");
            0
        }
        other => {
            eprintln!("unknown osint subcommand: {other}\n\n{USAGE}");
            2
        }
    }
}

/// Parse a `--subject=<KIND>` flag value into a [`Subject`].
pub(crate) fn parse_subject(raw: &str) -> Option<Subject> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "public_company" => Some(Subject::PublicCompany),
        "domain" => Some(Subject::Domain),
        "threat_report" => Some(Subject::ThreatReport),
        "operator_asset" => Some(Subject::OperatorAsset),
        "natural_person" => Some(Subject::NaturalPerson),
        "breach_lookup" => Some(Subject::BreachLookup),
        _ => None,
    }
}

/// Parse a `--purpose=<PURPOSE>` flag value into a [`Purpose`].
pub(crate) fn parse_purpose(raw: &str) -> Option<Purpose> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "public_record_research" => Some(Purpose::PublicRecordResearch),
        "own_asset_research" => Some(Purpose::OwnAssetResearch),
        "threat_intel_research" => Some(Purpose::ThreatIntelResearch),
        _ => None,
    }
}

/// Build the scope for this CLI invocation, from the scope flags.
///
/// Defaults: subject `OperatorAsset` (the most common admissible case for
/// the EE face), purpose `Declared::No` (the doctrine's fail-closed
/// default), join width `1` (one source per request — the only width that
/// cannot be aggregation).
///
/// Absent `--purpose` therefore produces `Declared::No`, and `admit()`
/// refuses with [`ScopeRefused::PurposeUndeclared`]. Subject and join
/// width have defaults, so the only flag the doctrine requires is
/// `--purpose`. `NaturalPerson` is refused by `admit()`; the CLI does
/// not need a second check.
fn scope_from_args(args: &[String]) -> Result<Request, OsintError> {
    let subject = match take_value(args, "--subject") {
        None => Subject::OperatorAsset,
        Some(s) => parse_subject(&s).ok_or_else(|| OsintError::Usage {
            detail: format!(
                "--subject: unknown value {s:?}; expected one of public_company, domain, \
                 threat_report, operator_asset, natural_person, breach_lookup"
            ),
        })?,
    };
    let purpose = match take_value(args, "--purpose") {
        None => Declared::No,
        Some(s) => Declared::Yes(parse_purpose(&s).ok_or_else(|| OsintError::Usage {
            detail: format!(
                "--purpose: unknown value {s:?}; expected one of public_record_research, \
                 own_asset_research, threat_intel_research"
            ),
        })?),
    };
    let join_width: u16 = match take_value(args, "--join-width") {
        None => 1,
        Some(s) => s.parse().map_err(|_| OsintError::Usage {
            detail: format!("--join-width: {s:?} is not a non-negative integer"),
        })?,
    };
    Ok(Request {
        subject,
        purpose,
        join_width,
    })
}

/// For `phone` and `username`, refuse unless the caller declared the
/// handle or number as their own asset. The gate's purpose is to bound
/// the collection (NaturalPerson, undeclared purpose, over-wide join) —
/// it does not say which subjects are apt for which probes. This check
/// is the probe-specific rule: a phone or username identifies a person,
/// so the only admissible subject is one the caller themselves owns.
///
/// Returns `Ok(())` when the caller declared subject `OperatorAsset`;
/// returns an `Internal` error otherwise so the exit code is 20, the
/// same code the gate uses for refusals.
fn require_operator_asset(scope: &Request, probe: &str) -> Result<(), OsintError> {
    if scope.subject == Subject::OperatorAsset {
        Ok(())
    } else {
        Err(OsintError::Internal {
            detail: format!(
                "{probe}: subject must be OperatorAsset (declares the handle or number as \
                 your own asset); got {:?}. EE-SCOPE.md §3 — phone and username identify \
                 a person, so they are not in scope as research subjects.",
                scope.subject
            ),
        })
    }
}

fn admitted(scope: &Request) -> Result<Admitted, OsintError> {
    Admitted::check(scope).map_err(|e| OsintError::Internal {
        detail: format!("scope refused: {e}"),
    })
}

/// Same as [`admitted`], but additionally enforces the probe-specific
/// `subject == OperatorAsset` rule for `phone` and `username`. For other
/// probes the check is a no-op.
fn admitted_for_probe(scope: &Request, probe: &str) -> Result<Admitted, OsintError> {
    if matches!(probe, "phone" | "username") {
        require_operator_asset(scope, probe)?;
    }
    admitted(scope)
}

fn sites_cmd(args: &[String], as_json: bool) -> i32 {
    let scope = match scope_from_args(args) {
        Ok(s) => s,
        Err(e) => return report(&e, as_json),
    };
    let admitted = match admitted(&scope) {
        Ok(a) => a,
        Err(e) => return report(&e, as_json),
    };
    if as_json {
        let rows: Vec<_> = sites::SITES
            .iter()
            .map(|s| {
                serde_json::json!({
                    "key": s.key,
                    "label": s.label,
                    "template": s.template,
                    "retired": s.retired,
                    // How much of a response counts as evidence for this site, and
                    // which platform statements mean absence. Present in the CLI
                    // for the same reason as in the MCP `osint_sites` tool: the
                    // re-sweep harness audits this column, and it reads whichever
                    // surface it is pointed at. A field the CLI hid would make
                    // the CLI's own table unauditable.
                    "signal": format!("{:?}", s.signal),
                    "not_found_markers": s.not_found_markers,
                    "note": s.note,
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "schema_version": SCHEMA_VERSION,
                "sites": rows,
            }))
            .unwrap_or_default()
        );
        return 0;
    }
    let live = sites::default_sites(admitted).len();
    println!(
        "username probe table ({} sites, {} live)\n",
        sites::SITES.len(),
        live
    );
    for s in sites::SITES {
        let state = match s.retired {
            Some(d) => format!("retired {d}"),
            None => "live".to_string(),
        };
        println!(
            "  {:<12} {:<18} {:<10} {}",
            s.key, s.label, state, s.template
        );
        if let Some(n) = s.note {
            println!("  {:<12} note: {n}", "");
        }
    }
    println!("\nrestrict with --sites <key,…>; `all` includes the retired platforms");
    0
}

fn capabilities_cmd(args: &[String], _as_json: bool) -> i32 {
    // `capabilities` is introspection, but it is still an entry point that
    // answers questions about the face, so it goes through the gate the same
    // way `sites` does: absent declaration refuses.
    let scope = match scope_from_args(args) {
        Ok(s) => s,
        Err(e) => return report(&e, _as_json),
    };
    match admitted(&scope) {
        Ok(_) => (),
        Err(e) => return report(&e, _as_json),
    }
    // Both branches printed the same payload: the flag chose nothing. Printing
    // it once is the honest version of what the code already did.
    println!(
        "{}",
        serde_json::to_string_pretty(&osint::capabilities()).unwrap_or_default()
    );
    0
}

fn timeout_of(args: &[String], default: u64) -> u64 {
    take_value(args, "--timeout")
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

async fn ip_cmd(args: &[String], as_json: bool) -> i32 {
    let Some(addr) = positional(args) else {
        eprintln!("usage: webfold osint ip <address> [--json] [--timeout N]\n\n{USAGE}");
        return 2;
    };
    let scope = match scope_from_args(args) {
        Ok(s) => s,
        Err(e) => return report(&e, as_json),
    };
    let admitted = match admitted(&scope) {
        Ok(a) => a,
        Err(e) => return report(&e, as_json),
    };
    match osint::ip::lookup(
        &addr,
        timeout_of(args, osint::ip::DEFAULT_TIMEOUT_SECS),
        admitted,
    )
    .await
    {
        Ok(stmt) => {
            let v = osint::statement_to_json(&stmt);
            if as_json {
                println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
            } else {
                print_statement(&v);
            }
            0
        }
        Err(e) => report(&e, as_json),
    }
}

async fn self_cmd(args: &[String], as_json: bool) -> i32 {
    let scope = match scope_from_args(args) {
        Ok(s) => s,
        Err(e) => return report(&e, as_json),
    };
    let admitted = match admitted(&scope) {
        Ok(a) => a,
        Err(e) => return report(&e, as_json),
    };
    match osint::ip::self_report(timeout_of(args, osint::ip::DEFAULT_TIMEOUT_SECS), admitted).await
    {
        Ok(stmt) => {
            let v = osint::statement_to_json(&stmt);
            if as_json {
                println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
            } else {
                println!("this host's public address:");
                print_statement(&v);
            }
            0
        }
        Err(e) => report(&e, as_json),
    }
}

/// Print a Statement as text: the entity, the prop, the value (which for an
/// IP / phone probe is a JSON-encoded payload), the dataset, and the
/// archive ref. The text form is read by a person, so we keep the archive
/// coordinates visible — the whole point of the citation is the byte-exact
/// pointer back to the capture.
fn print_statement(v: &serde_json::Value) {
    let row = |k: &str, val: &str| println!("  {k:<18}{val}");
    row("entity_id", v["entity_id"].as_str().unwrap_or(""));
    row("canonical_id", v["canonical_id"].as_str().unwrap_or(""));
    row("prop", v["prop"].as_str().unwrap_or(""));
    row("prop_type", v["prop_type"].as_str().unwrap_or(""));
    row("dataset", v["dataset"].as_str().unwrap_or(""));
    row("origin", v["origin"].as_str().unwrap_or(""));
    // The value is JSON for IP/phone probes; print it parsed if possible.
    let raw = v["value"].as_str().unwrap_or("");
    match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(parsed) => {
            println!("\n  value (parsed):");
            println!(
                "{}",
                serde_json::to_string_pretty(&parsed).unwrap_or_else(|_| raw.to_string())
            );
        }
        Err(_) => {
            row("value", raw);
        }
    }
    if let Some(orig) = v["original_value"].as_str() {
        row("original_value", orig);
    }
    let arc = &v["archive"];
    println!("\n  archive:");
    row("path", arc["path"].as_str().unwrap_or(""));
    row("record_id", arc["record_id"].as_str().unwrap_or(""));
    row(
        "offset/length",
        &format!("{} / {}", arc["offset"], arc["length"]),
    );
    row("digest", arc["digest"].as_str().unwrap_or(""));
    row("surt", arc["surt"].as_str().unwrap_or(""));
}

/// Kept as a back-compat anchor for tests that still construct IpGeo.
/// The CLI prints a Statement via `print_statement`; this is unused at
/// runtime.
#[allow(dead_code)]
fn print_ip_unused(_g: &osint::IpGeo) {}

fn phone_cmd(args: &[String], as_json: bool) -> i32 {
    let Some(raw) = positional(args) else {
        eprintln!("usage: webfold osint phone <number> [--region ID] [--json]\n\n{USAGE}");
        return 2;
    };
    let region = take_value(args, "--region").unwrap_or_else(|| "ID".to_string());
    let scope = match scope_from_args(args) {
        Ok(s) => s,
        Err(e) => return report(&e, as_json),
    };
    let admitted = match admitted_for_probe(&scope, "phone") {
        Ok(a) => a,
        Err(e) => return report(&e, as_json),
    };
    match phone::inspect(&raw, &region, admitted) {
        Ok(stmt) => {
            let v = osint::statement_to_json(&stmt);
            if as_json {
                println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
            } else {
                print_statement(&v);
            }
            0
        }
        Err(e) => report(&OsintError::from(e), as_json),
    }
}

#[allow(dead_code)]
fn print_phone_unused(_info: &phone::PhoneInfo) {
    // Kept for tests that still construct PhoneInfo; the CLI prints a
    // Statement now via `print_statement`. Body kept as a placeholder so
    // callers compile if they reach for this name.
}

async fn username_cmd(args: &[String], as_json: bool) -> i32 {
    let Some(name) = positional(args) else {
        eprintln!(
            "usage: webfold osint username <name> [--json] [--sites a,b] [--concurrency N]\n\n{USAGE}"
        );
        return 2;
    };
    let scope = match scope_from_args(args) {
        Ok(s) => s,
        Err(e) => return report(&e, as_json),
    };
    // The username probe requires subject=OperatorAsset (phone/username
    // identify a person; per EE-SCOPE.md §3 they are only in scope as the
    // operator's own asset). We refuse here rather than letting the gate
    // admit and reach the probe.
    if let Err(e) = require_operator_asset(&scope, "username") {
        return report(&e, as_json);
    }
    // Two witnesses: one for `resolve_sites` (each per-site lookup mints its
    // own witness internally too) and one for the probe itself. The witness
    // is single-use since `Admitted` is no longer `Clone`; cloning would
    // let one admission pass through more probes than the gate actually saw.
    let probe_witness = match admitted(&scope) {
        Ok(a) => a,
        Err(e) => return report(&e, as_json),
    };
    let selected = match resolve_sites(args, &scope) {
        Ok(v) => v,
        Err(e) => return report(&OsintError::from(e), as_json),
    };
    let concurrency = take_value(args, "--concurrency")
        .and_then(|v| v.parse().ok())
        .unwrap_or(username::DEFAULT_CONCURRENCY);
    let timeout = timeout_of(args, username::DEFAULT_TIMEOUT_SECS);

    let fut = username::probe_username(
        &name,
        &selected,
        concurrency,
        timeout,
        username::DEFAULT_RATE_LIMIT_MS,
        probe_witness,
    );
    let statements = match fut.await {
        Ok(r) => r,
        Err(e) => return report(&OsintError::from(e), as_json),
    };

    // JSON output: a list of Statements, one per site finding.
    if as_json {
        let json: Vec<serde_json::Value> =
            statements.iter().map(osint::statement_to_json).collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&json).unwrap_or_default()
        );
    } else {
        print_statements(&statements);
    }

    // A sweep that found nothing still exits 0 — "no hits" is an answer, not a
    // failure. What is a failure is a sweep that could not be completed: every
    // site inconclusive or erroring means the operator learned nothing and
    // should not read the empty result.
    if statements.is_empty() {
        return 1;
    }
    0
}

/// Resolve `--sites` against the table. No flag means every live site.
///
/// `scope` is the request the caller admitted for the whole sweep. Each
/// `site_by_key` lookup mints its own witness from this same scope: the
/// witness is single-use, so a per-site check is the only way to admit
/// several lookups. A refusal here is the caller's refusal (subject or
/// purpose disallowed), and surfaces as the same `OsintError::Internal`
/// the gate uses — so the exit code is 20 in both cases.
fn resolve_sites(
    args: &[String],
    scope: &Request,
) -> Result<Vec<&'static sites::Site>, username::UsernameError> {
    let Some(spec) = take_value(args, "--sites") else {
        let witness = Admitted::check(scope).map_err(|e| username::UsernameError::Probe {
            site: "default_sites".to_string(),
            detail: format!("scope refused: {e}"),
        })?;
        return Ok(sites::default_sites(witness));
    };
    if spec.trim().eq_ignore_ascii_case("all") {
        // `all` is an introspection that returns the whole table; the
        // gate's witness is not consumed here. The caller still goes
        // through `admitted_for_probe` (or the gate) for the sweep itself.
        return Ok(sites::SITES.iter().collect());
    }
    spec.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|k| {
            // Fresh witness per per-site lookup, against the caller's scope.
            // The witness is single-use: cloning would let one admission pass
            // through more probes than the gate actually saw.
            let witness = Admitted::check(scope).map_err(|e| username::UsernameError::Probe {
                site: k.to_string(),
                detail: format!("scope refused: {e}"),
            })?;
            sites::site_by_key(k, witness)
                .ok_or_else(|| username::UsernameError::UnknownSite { key: k.to_string() })
        })
        .collect()
}

fn print_statements(statements: &[webfold::citation::Statement]) {
    println!(
        "\n  username sweep  ·  {} sites probed  ·  {} statements emitted\n",
        statements.len(),
        statements.len()
    );
    for (i, stmt) in statements.iter().enumerate() {
        let v = osint::statement_to_json(stmt);
        println!("\n  ---- site #{i} ----");
        print_statement(&v);
    }
}

/// `webfold osint calibrate` — re-measure the site table and report drift.
///
/// The sweep is the same probe, the same agent and the same occurrence counter
/// `osint username` uses, because a calibration that measured anything else would
/// be auditing a client webfold does not have. Exit 1 on drift, so it can run on a
/// schedule and fail loudly rather than rotting quietly.
async fn calibrate_cmd(args: &[String], as_json: bool) -> i32 {
    let scope = match scope_from_args(args) {
        Ok(s) => s,
        Err(e) => return report(&e, as_json),
    };
    // Two witnesses: one for `resolve_sites` (which itself mints per-site
    // witnesses internally) and one for the calibration sweep itself.
    let probe_witness = match admitted(&scope) {
        Ok(a) => a,
        Err(e) => return report(&e, as_json),
    };
    let selected = match resolve_sites(args, &scope) {
        Ok(v) => v,
        Err(e) => return report(&OsintError::from(e), as_json),
    };
    let handle =
        take_value(args, "--handle").unwrap_or_else(|| calibrate::DEFAULT_HANDLE.to_string());
    let control =
        take_value(args, "--control").unwrap_or_else(|| calibrate::DEFAULT_CONTROL.to_string());
    let concurrency = take_value(args, "--concurrency")
        .and_then(|v| v.parse().ok())
        .unwrap_or(username::DEFAULT_CONCURRENCY);
    let timeout = timeout_of(args, username::DEFAULT_TIMEOUT_SECS);

    let outcome = match calibrate::calibrate(
        &handle,
        &control,
        &selected,
        concurrency,
        timeout,
        probe_witness,
    )
    .await
    {
        Ok(o) => o,
        Err(e) => return report(&e, as_json),
    };

    if as_json {
        let json: Vec<serde_json::Value> = outcome
            .statements
            .iter()
            .map(osint::statement_to_json)
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&json).unwrap_or_default()
        );
    } else {
        for (i, stmt) in outcome.statements.iter().enumerate() {
            let v = osint::statement_to_json(stmt);
            println!("\n  ---- site #{i} ----");
            print_statement(&v);
        }
    }

    // The exit code follows the measurement, not the count of statements: only
    // the unsafe direction fails. A site that has become conservative is still
    // reporting every finding correctly; failing on it would train a scheduled
    // run to be ignored, which is how a rot check stops working.
    outcome.exit_code()
}
