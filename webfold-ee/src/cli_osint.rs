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
use crate::osint::username::{self, Verdict};
use crate::osint::{self, calibrate, OsintError, SCHEMA_VERSION};
use crate::policy::{self, Admitted, Declared, Purpose, Request, Subject};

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
    let mut i = 3;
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
        println!("{}", serde_json::to_string_pretty(&err.to_json()).unwrap_or_default());
    } else {
        eprintln!("error {err}");
    }
    err.exit_code()
}

/// Entry point. Returns the exit code rather than exiting, so the taxonomy is
/// testable — the same contract as [`webfold::media`]'s CLI.
pub async fn run(args: &[String]) -> i32 {
    let sub = args.get(2).map(String::as_str).unwrap_or("sites");
    let as_json = has_flag(args, "--json");
    match sub {
        "sites" => sites_cmd(as_json),
        "calibrate" => calibrate_cmd(args, as_json).await,
        "capabilities" => capabilities_cmd(as_json),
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

/// The scope the CLI declares for every probe: an asset the operator
/// controls, one source of evidence, purpose stated. Same shape as the MCP
/// side's, so the doctrine is read in one place: `policy::admit`. Refusal
/// surfaces as an [`OsintError::Internal`] so the failure is distinguishable
/// from a usage error (exit 20, not exit 2).
fn scope_for(sub: &str) -> Request {
    let _ = sub;
    Request {
        subject: Subject::OperatorAsset,
        purpose: Declared::Yes(Purpose::OwnAssetResearch),
        join_width: 1,
    }
}

fn admitted(scope: &Request) -> Result<Admitted, OsintError> {
    Admitted::check(scope).map_err(|e| OsintError::Internal {
        detail: format!("scope refused: {e}"),
    })
}

fn sites_cmd(as_json: bool) -> i32 {
    let scope = scope_for("sites");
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
    let live = sites::default_sites(admitted.clone()).len();
    println!("username probe table ({} sites, {} live)\n", sites::SITES.len(), live);
    for s in sites::SITES {
        let state = match s.retired {
            Some(d) => format!("retired {d}"),
            None => "live".to_string(),
        };
        println!("  {:<12} {:<18} {:<10} {}", s.key, s.label, state, s.template);
        if let Some(n) = s.note {
            println!("  {:<12} note: {n}", "");
        }
    }
    println!("\nrestrict with --sites <key,…>; `all` includes the retired platforms");
    let _ = admitted; // witness consumed: gate ran for this subcommand.
    0
}

fn capabilities_cmd(_as_json: bool) -> i32 {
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
    let scope = scope_for("ip");
    let admitted = match admitted(&scope) {
        Ok(a) => a,
        Err(e) => return report(&e, as_json),
    };
    match osint::ip::lookup(&addr, timeout_of(args, osint::ip::DEFAULT_TIMEOUT_SECS), admitted).await {
        Ok(g) => {
            if as_json {
                println!("{}", serde_json::to_string_pretty(&g).unwrap_or_default());
            } else {
                print_ip(&g);
            }
            0
        }
        Err(e) => report(&e, as_json),
    }
}

async fn self_cmd(args: &[String], as_json: bool) -> i32 {
    let scope = scope_for("self");
    let admitted = match admitted(&scope) {
        Ok(a) => a,
        Err(e) => return report(&e, as_json),
    };
    match osint::ip::self_report(timeout_of(args, osint::ip::DEFAULT_TIMEOUT_SECS), admitted).await {
        Ok(g) => {
            if as_json {
                println!("{}", serde_json::to_string_pretty(&g).unwrap_or_default());
            } else {
                println!("this host's public address:");
                print_ip(&g);
            }
            0
        }
        Err(e) => report(&e, as_json),
    }
}

/// Print an IP report, one field per line, skipping what the provider omitted.
///
/// Skipping the absent fields rather than printing `None` is a deliberate
/// difference from `--json`: the text form is read by a person, and a wall of
/// `None` hides the two or three lines that carry the answer.
fn print_ip(g: &osint::IpGeo) {
    fn row(k: &str, v: Option<impl std::fmt::Display>) {
        if let Some(v) = v {
            println!("  {k:<18}{v}");
        }
    }
    println!("\n  {:<18}{}\n", "IP target", g.ip);
    row("Type", g.ip_type.as_deref());
    row("Continent", g.continent.as_deref());
    row("Country", g.country.as_deref());
    row("Country code", g.country_code.as_deref());
    row("Region", g.region.as_deref());
    row("City", g.city.as_deref());
    if let (Some(lat), Some(lon)) = (g.latitude, g.longitude) {
        println!("  {:<18}{lat}, {lon}", "Coordinates");
    }
    row("Maps", g.maps_url.as_deref());
    row("Postal", g.postal.as_deref());
    row("Calling code", g.calling_code.as_deref());
    row("Capital", g.capital.as_deref());
    row("Borders", g.borders.as_deref());
    row("Flag", g.flag.as_deref());
    row("ASN", g.asn);
    row("Org", g.org.as_deref());
    row("ISP", g.isp.as_deref());
    row("Domain", g.domain.as_deref());
    row("Timezone", g.timezone_id.as_deref());
    row("TZ abbr", g.timezone_abbr.as_deref());
    row("TZ dst", g.timezone_is_dst);
    row("UTC offset", g.timezone_utc_offset.as_deref());
    println!("\n  note: {}", g.accuracy);
}

fn phone_cmd(args: &[String], as_json: bool) -> i32 {
    let Some(raw) = positional(args) else {
        eprintln!("usage: webfold osint phone <number> [--region ID] [--json]\n\n{USAGE}");
        return 2;
    };
    let region = take_value(args, "--region").unwrap_or_else(|| "ID".to_string());
    let scope = scope_for("phone");
    let admitted = match admitted(&scope) {
        Ok(a) => a,
        Err(e) => return report(&e, as_json),
    };
    match phone::inspect(&raw, &region, admitted) {
        Ok(info) => {
            if as_json {
                println!("{}", serde_json::to_string_pretty(&info).unwrap_or_default());
            } else {
                print_phone(&info);
            }
            0
        }
        Err(e) => report(&OsintError::from(e), as_json),
    }
}

fn print_phone(info: &phone::PhoneInfo) {
    println!("\n  {:<18}{}\n", "Number", info.e164);
    let row = |k: &str, v: String| println!("  {k:<18}{v}");
    row("International", info.international.clone());
    row("National", info.national.clone());
    row("RFC 3966", info.rfc3966.clone());
    row("Region", format!("{} ({})", info.country, info.region));
    row("Country code", info.country_code.to_string());
    row("National prefix", info.national_prefix.to_string());
    row("Local number", info.national_significant_number.clone());
    row("Possible", info.possible.to_string());
    row(
        "Valid",
        match info.valid {
            Some(v) => v.to_string(),
            // The third state, named as plainly as the other two. A null here
            // means the numbering plan on file cannot decide — printing it as
            // "false" is the failure this face exists to avoid.
            None => "unknown (plan on file cannot decide)".into(),
        },
    );
    row("Type", info.number_type_label.to_string());
    row(
        "Timezone",
        format!("{} ({:?})", info.timezones.join(", "), info.timezone_precision),
    );
    row("Carrier", info.carrier.unwrap_or("(not implemented)").to_string());
    row("Location", info.location.unwrap_or("(not implemented)").to_string());
    println!("\n  note: {}", info.unimplemented_reason);
}

async fn username_cmd(args: &[String], as_json: bool) -> i32 {
    let Some(name) = positional(args) else {
        eprintln!(
            "usage: webfold osint username <name> [--json] [--sites a,b] [--concurrency N]\n\n{USAGE}"
        );
        return 2;
    };
    let scope = scope_for("username");
    let admitted = match admitted(&scope) {
        Ok(a) => a,
        Err(e) => return report(&e, as_json),
    };
    let selected = match resolve_sites(args, admitted.clone()) {
        Ok(v) => v,
        Err(e) => return report(&OsintError::from(e), as_json),
    };
    let concurrency = take_value(args, "--concurrency")
        .and_then(|v| v.parse().ok())
        .unwrap_or(username::DEFAULT_CONCURRENCY);
    let timeout = timeout_of(args, username::DEFAULT_TIMEOUT_SECS);

    let fut = username::probe_username(&name, &selected, concurrency, timeout, username::DEFAULT_RATE_LIMIT_MS, admitted);
    let report = match fut.await {
        Ok(r) => r,
        Err(e) => return report(&OsintError::from(e), as_json),
    };

    if as_json {
        println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
    } else {
        print_username(&report);
    }

    // A sweep that found nothing still exits 0 — "no hits" is an answer, not a
    // failure. What is a failure is a sweep that could not be completed: every
    // site inconclusive or erroring means the operator learned nothing and
    // should not read the empty result.
    let s = report.summary;
    if s.probed > 0 && s.found == 0 && s.not_found == 0 && s.retired == 0 {
        return 1;
    }
    0
}

/// Resolve `--sites` against the table. No flag means every live site.
fn resolve_sites(
    args: &[String],
    admitted: Admitted,
) -> Result<Vec<&'static sites::Site>, username::UsernameError> {
    let Some(spec) = take_value(args, "--sites") else {
        return Ok(sites::default_sites(admitted));
    };
    if spec.trim().eq_ignore_ascii_case("all") {
        return Ok(sites::SITES.iter().collect());
    }
    let site_scope = scope_for("sites");
    spec.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|k| {
            // Each per-site lookup carries the same scope the caller used to
            // admit the whole sweep, so this would be a doctrinally
            // inconsistent state we want to crash on, not paper over.
            let site_witness = policy::Admitted::check(&site_scope).unwrap_or_else(|e| {
                panic!("site_by_key refused the gate: {e}")
            });
            sites::site_by_key(k, site_witness)
                .ok_or_else(|| username::UsernameError::UnknownSite { key: k.to_string() })
        })
        .collect()
}

fn print_username(report: &username::UsernameReport) {
    let s = report.summary;
    println!(
        "\n  username {}  ·  {} probed  ·  {} found  ·  {} not found  ·  {} inconclusive  ·  {} retired  ·  {}ms\n",
        report.username, s.probed, s.found, s.not_found, s.inconclusive, s.retired, s.elapsed_ms
    );
    for r in &report.results {
        let status = r.status.map(|c| c.to_string()).unwrap_or_else(|| "—".into());
        println!("  [{:>13}] {:<16} {}  {}", r.verdict.label(), r.label, status, r.url);
        if let Some(m) = r.marker {
            println!("  {:>17}platform's own words: {m}", "");
        }
        if let Some(n) = r.note {
            println!("  {:>17}{n}", "");
        }
        if let Some(e) = &r.error {
            println!("  {:>17}{e}", "");
        }
    }
    let inconclusive: Vec<_> = report.results.iter().filter(|r| r.verdict == Verdict::Inconclusive).collect();
    if !inconclusive.is_empty() {
        println!(
            "\n  {} of {} sites did not answer. That is not evidence the account is absent.",
            inconclusive.len(),
            s.probed
        );
    }
    println!();
}

/// `webfold osint calibrate` — re-measure the site table and report drift.
///
/// The sweep is the same probe, the same agent and the same occurrence counter
/// `osint username` uses, because a calibration that measured anything else would
/// be auditing a client webfold does not have. Exit 1 on drift, so it can run on a
/// schedule and fail loudly rather than rotting quietly.
async fn calibrate_cmd(args: &[String], as_json: bool) -> i32 {
    let scope = scope_for("calibrate");
    let admitted = match admitted(&scope) {
        Ok(a) => a,
        Err(e) => return report(&e, as_json),
    };
    let selected = match resolve_sites(args, admitted.clone()) {
        Ok(v) => v,
        Err(e) => return report(&OsintError::from(e), as_json),
    };
    let handle = take_value(args, "--handle").unwrap_or_else(|| calibrate::DEFAULT_HANDLE.to_string());
    let control = take_value(args, "--control").unwrap_or_else(|| calibrate::DEFAULT_CONTROL.to_string());
    let concurrency = take_value(args, "--concurrency")
        .and_then(|v| v.parse().ok())
        .unwrap_or(username::DEFAULT_CONCURRENCY);
    let timeout = timeout_of(args, username::DEFAULT_TIMEOUT_SECS);

    let sweep =
        match calibrate::calibrate(&handle, &control, &selected, concurrency, timeout, admitted).await {
            Ok(r) => r,
            Err(e) => return report(&e, as_json),
        };

    if as_json {
        println!("{}", serde_json::to_string_pretty(&sweep).unwrap_or_default());
    } else {
        print!("{}", calibrate::render(&sweep));
    }

    // Only the unsafe direction fails. A site that has become conservative is still
    // reporting every finding correctly; failing on it would train a scheduled run
    // to be ignored, which is how a rot check stops working.
    if sweep.has_unsafe_drift() {
        let keys: Vec<&str> = sweep.unsafe_drift.iter().map(|d| d.site).collect();
        return report(
            &OsintError::Drift {
                detail: format!(
                    "{} site(s) no longer match their recorded evidence rule: {}",
                    keys.len(),
                    keys.join(", ")
                ),
            },
            as_json,
        );
    }
    if sweep.has_drift() {
        eprintln!(
            "note: {} site(s) are now conservative rather than wrong (exit 0)",
            sweep.safe_drift.len()
        );
    }
    0
}
