//! `webfold dns` — bulk DNS and mail-policy audit with CSV or JSON reports.
//!
//! Included by `src/main.rs` as a binary module (`#[path = "dns/cli.rs"]`), the same way
//! `cli/report.rs` is. It is not part of the library surface.

use std::fs;
use std::io::Read;
use std::net::{IpAddr, SocketAddr};

use webfold::dns::analysis::{analyse_headers, parse_dmarc_aggregate};
use webfold::dns::audit::{audit_at, audit_many, domain_inputs, normalize_domain, AuditOptions};
use webfold::dns::gen::{
    bimi_record, dmarc_record, spf_record, split_txt, zone_txt, DmarcOptions, SpfOptions,
};
use webfold::dns::keys::dkim_key_at;
use webfold::dns::mail::{caa_lookup_at, CaaStatus};
use webfold::dns::probes::{
    bimi_at, bimi_logo_check, blacklist_at, dane_at, dnssec_at, fake_email_syntax, kind_from_name,
    lookalike_at, lookup_at, parse_bimi, propagation_at, ptr_at, subdomains_at,
};
use webfold::dns::report::{to_csv, to_json};
use webfold::dns::smtp::{primary_hosts, probe_mx, SmtpOutcome};
use webfold::dns::spf_expand::count_at;
use webfold::dns::system_resolver;

const USAGE: &str = "\
webfold dns — DNS and mail-policy audit for one or many domains

USAGE:
    webfold dns [<domain>...] [--file <path>|-] [--format csv|json] [--out <path>]
                [--concurrency <n>] [--resolver <ip[:port]>] [--dkim-selector <name>]...
                [--no-smtp] [--no-mta-sts-policy]

Each domain gets A, AAAA, MX, TXT, NS, SPF (with its all-qualifier and lookup count), DMARC,
CAA (RFC 8659 tree climb), DKIM (common selectors), MTA-STS (DNS record and HTTPS policy),
TLS-RPT, and STARTTLS probes of the two primary MX hosts on port 25.
A record that does not exist is reported as missing. A lookup that failed is reported as
unavailable and listed in lookup_errors. The two are never merged. Port 25 blocked on your
network shows as unreachable, not as a finding about the domain.

OPTIONS:
    --file <path>          domain list: one per line, or CSV with the domain in the first column.
                           '#' lines and a 'domain' header row are skipped. '-' reads stdin.
    --format <fmt>         csv (default, spreadsheet-ready) or json (full TXT, MX, SPF, DKIM,
                           MTA-STS and SMTP detail)
    --out <path>           write the report to a file instead of stdout
    --concurrency <n>      domains audited in parallel, 1-64 (default 8)
    --resolver <addr>      resolver to query, as ip or ip:port (default: first nameserver in
                           /etc/resolv.conf, else 1.1.1.1). Use this for an internal DNS server.
    --dkim-selector <name> also check this DKIM selector. Repeatable. The built-in list is always
                           checked. DKIM selectors cannot be discovered, so not_found means
                           not among the selectors checked.
    --no-smtp              skip the port-25 STARTTLS probes
    --no-mta-sts-policy    skip the HTTPS fetch of MTA-STS policy files
    --rdap                 add registration data (registrar, dates, status) from RDAP. Public
                           RDAP services rate-limit by IP (RDAP.org: 10 requests per 10 seconds),
                           so this slows a batch to about one domain per second per registry.

Exit status: 0 when the report is written (lookup errors and invalid input are listed in the
report, not treated as failure), 1 on a file or write error, 2 on bad usage.
";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Csv,
    Json,
}

pub fn run_dns(args: &[String]) -> i32 {
    if let Some(name) = args.get(2).map(String::as_str) {
        if TOOLS.contains(&name) {
            return run_tool(name, &args[3..]);
        }
    }
    let mut domains: Vec<String> = Vec::new();
    let mut file: Option<String> = None;
    let mut format = Format::Csv;
    let mut out: Option<String> = None;
    let mut concurrency = 8usize;
    let mut resolver: Option<SocketAddr> = None;
    let mut extra_dkim: Vec<String> = Vec::new();
    let mut smtp = true;
    let mut mta_sts_policy = true;
    let mut rdap = false;

    let mut i = 2; // args[0] is the binary, args[1] is "dns"
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-h" | "--help" => {
                print!("{USAGE}");
                return 0;
            }
            "--no-smtp" => {
                smtp = false;
                i += 1;
            }
            "--no-mta-sts-policy" => {
                mta_sts_policy = false;
                i += 1;
            }
            "--rdap" => {
                rdap = true;
                i += 1;
            }
            "--file" | "--format" | "--out" | "--concurrency" | "--resolver"
            | "--dkim-selector" => {
                let Some(value) = args.get(i + 1) else {
                    eprintln!("webfold dns: {arg} needs a value");
                    return 2;
                };
                match arg {
                    "--file" => file = Some(value.clone()),
                    "--format" => {
                        format = match value.as_str() {
                            "csv" => Format::Csv,
                            "json" => Format::Json,
                            other => {
                                eprintln!(
                                    "webfold dns: unknown format {other:?} (use csv or json)"
                                );
                                return 2;
                            }
                        }
                    }
                    "--out" => out = Some(value.clone()),
                    "--dkim-selector" => extra_dkim.push(value.clone()),
                    "--concurrency" => match value.parse::<usize>() {
                        Ok(n) if (1..=64).contains(&n) => concurrency = n,
                        _ => {
                            eprintln!("webfold dns: --concurrency must be a number from 1 to 64");
                            return 2;
                        }
                    },
                    _ => match parse_resolver(value) {
                        Ok(addr) => resolver = Some(addr),
                        Err(e) => {
                            eprintln!("webfold dns: {e}");
                            return 2;
                        }
                    },
                }
                i += 2;
            }
            flag if flag.starts_with("--") => {
                eprintln!("webfold dns: unknown option {flag}\n\n{USAGE}");
                return 2;
            }
            _ => {
                domains.push(arg.to_string());
                i += 1;
            }
        }
    }

    if let Some(path) = file {
        let text = if path == "-" {
            let mut buf = String::new();
            if let Err(e) = std::io::stdin().read_to_string(&mut buf) {
                eprintln!("webfold dns: cannot read stdin: {e}");
                return 1;
            }
            buf
        } else {
            match fs::read_to_string(&path) {
                Ok(text) => text,
                Err(e) => {
                    eprintln!("webfold dns: cannot read {path}: {e}");
                    return 1;
                }
            }
        };
        domains.extend(domain_inputs(&text));
    }

    if domains.is_empty() {
        eprint!("{USAGE}");
        return 2;
    }

    let server = resolver.unwrap_or_else(system_resolver);
    let rt = match tokio::runtime::Runtime::new() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("webfold dns: cannot start async runtime: {e}");
            return 1;
        }
    };
    let mut dkim_selectors = AuditOptions::default().dkim_selectors;
    for selector in extra_dkim {
        if !dkim_selectors.contains(&selector) {
            dkim_selectors.push(selector);
        }
    }
    let opts = AuditOptions {
        dkim_selectors,
        smtp,
        mta_sts_policy,
        rdap,
    };
    let rows = rt.block_on(audit_many(server, domains, concurrency, opts));

    let invalid = rows.iter().filter(|row| row.result.is_err()).count();
    let with_lookup_errors = rows
        .iter()
        .filter(|row| matches!(&row.result, Ok(audit) if !audit.lookup_errors().is_empty()))
        .count();
    eprintln!(
        "webfold dns: {} audited via {server}, {with_lookup_errors} with lookup errors, {invalid} invalid input",
        rows.len() - invalid
    );

    let text = match format {
        Format::Csv => to_csv(&rows),
        Format::Json => match serde_json::to_string_pretty(&to_json(&rows)) {
            Ok(json) => format!("{json}\n"),
            Err(e) => {
                eprintln!("webfold dns: cannot serialise JSON: {e}");
                return 1;
            }
        },
    };
    match out {
        Some(path) => {
            if let Err(e) = fs::write(&path, text) {
                eprintln!("webfold dns: cannot write {path}: {e}");
                return 1;
            }
        }
        None => print!("{text}"),
    }
    0
}

// ── Single-purpose tools ────────────────────────────────────────────────────

const TOOLS: &[&str] = &[
    "lookup",
    "ptr",
    "soa",
    "caa",
    "dane",
    "dnssec",
    "dmarc-generate",
    "spf-generate",
    "bimi-generate",
    "bimi-check",
    "bimi-validate",
    "split-txt",
    "dkim-key",
    "dmarc-report",
    "headers",
    "spf-count",
    "lookalike",
    "subdomains",
    "blacklist",
    "propagation",
    "fake-email",
    "smtp-test",
    "deliverability",
    "whois",
    "tools",
];

const TOOLS_USAGE: &str = "\
webfold dns tools. Tools that query DNS accept --resolver <ip[:port]>.

  lookup <type> <name>           raw records: A AAAA MX TXT NS SOA CAA PTR DS DNSKEY TLSA
  ptr <ip>                       reverse name, with forward confirmation
  soa <domain>                   SOA record
  caa <domain>                   CAA record, with RFC 8659 tree climb
  dane <domain>                  TLSA records for the two primary MX hosts (port 25)
  dnssec <domain>                DS and DNSKEY presence (the chain of trust is not validated)
  dmarc-generate --policy P [--subdomain-policy P] [--rua mailto:A]... [--ruf mailto:A]...
                 [--pct N] [--adkim r|s] [--aspf r|s] [--fo OPTS]
  spf-generate [--ip4 A[/N]]... [--ip6 A[/N]]... [--include D]... [--a] [--mx]
               [--all -all|~all|?all|+all]
  bimi-generate --logo https://.../logo.svg [--vmc https://...]
  bimi-check <domain>            default._bimi record, and the logo it points to
  bimi-validate <logo-url>       fetch an SVG logo: Tiny-PS subset and 32 KB limit
  split-txt <text>...            split TXT into 255-byte zone-file chunks
  dkim-key <domain> <selector>   key size and strength from the DKIM record
  dmarc-report <file|->          read a DMARC aggregate (rua) XML report
  headers <file|->               analyse a raw email's headers
  spf-count <domain>             SPF lookups counted through includes (RFC 7208 limit of 10)
  lookalike <domain>             typosquat candidates that resolve (fixed candidate list)
  subdomains <domain>            common subdomain labels that resolve (fixed list)
  blacklist <ip|domain>          DNSBL checks: Spamhaus, SpamCop, Barracuda, SORBS
  propagation <name> <type>      the same query answered by four public resolvers
  fake-email <address>           syntax, and whether the domain can receive mail
  smtp-test <host>               STARTTLS probe of one host on port 25
  deliverability <domain>        audit, plus PTR and DNSBL checks on the primary MX hosts
  whois <domain>                 registration data over RDAP (rate-limited per registry), falling
                                 back to port-43 WHOIS. IP WHOIS is not implemented.
";

fn run_tool(name: &str, rest: &[String]) -> i32 {
    if name == "tools" || rest.iter().any(|a| a == "-h" || a == "--help") {
        print!("{TOOLS_USAGE}");
        return 0;
    }
    let (server, rest) = match take_resolver(rest) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("webfold dns {name}: {e}");
            return 2;
        }
    };
    let rt = match tokio::runtime::Runtime::new() {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("webfold dns: cannot start async runtime: {e}");
            return 1;
        }
    };
    let result = match name {
        "lookup" => tool_lookup(&rt, server, &rest),
        "ptr" => tool_ptr(&rt, server, &rest),
        "soa" => tool_lookup_fixed(&rt, server, &rest, "SOA"),
        "caa" => tool_caa(&rt, server, &rest),
        "dane" => tool_dane(&rt, server, &rest),
        "dnssec" => tool_dnssec(&rt, server, &rest),
        "dmarc-generate" => tool_dmarc_generate(&rest),
        "spf-generate" => tool_spf_generate(&rest),
        "bimi-generate" => tool_bimi_generate(&rest),
        "bimi-check" => tool_bimi_check(&rt, server, &rest),
        "bimi-validate" => tool_bimi_validate(&rt, &rest),
        "split-txt" => tool_split_txt(&rest),
        "dkim-key" => tool_dkim_key(&rt, server, &rest),
        "dmarc-report" => tool_dmarc_report(&rest),
        "headers" => tool_headers(&rest),
        "spf-count" => tool_spf_count(&rt, server, &rest),
        "lookalike" => tool_lookalike(&rt, server, &rest),
        "subdomains" => tool_subdomains(&rt, server, &rest),
        "blacklist" => tool_blacklist(&rt, server, &rest),
        "propagation" => tool_propagation(&rt, &rest),
        "fake-email" => tool_fake_email(&rt, server, &rest),
        "smtp-test" => tool_smtp_test(&rt, &rest),
        "deliverability" => tool_deliverability(&rt, server, &rest),
        "whois" => tool_whois(&rt, &rest),
        other => Err(format!("unknown tool {other}")),
    };
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("webfold dns {name}: {e}");
            2
        }
    }
}

/// Splits `--resolver <addr>` out of the arguments. Everything else is passed on unchanged.
fn take_resolver(args: &[String]) -> Result<(SocketAddr, Vec<String>), String> {
    let mut server = None;
    let mut rest = Vec::new();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--resolver" {
            let value = args.get(i + 1).ok_or("--resolver needs a value")?;
            server = Some(parse_resolver(value)?);
            i += 2;
        } else {
            rest.push(args[i].clone());
            i += 1;
        }
    }
    Ok((server.unwrap_or_else(system_resolver), rest))
}

/// Arguments that are not flags, and not the value of one of `value_flags`.
fn positionals(args: &[String], value_flags: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if value_flags.contains(&a.as_str()) {
            i += 2;
        } else if a.starts_with("--") {
            i += 1;
        } else {
            out.push(a.clone());
            i += 1;
        }
    }
    out
}

/// Every value given for a repeatable flag.
fn flag_values(args: &[String], name: &str) -> Vec<String> {
    args.windows(2)
        .filter(|w| w[0] == name)
        .map(|w| w[1].clone())
        .collect()
}

fn flag_value(args: &[String], name: &str) -> Option<String> {
    flag_values(args, name).into_iter().next()
}

fn flag_present(args: &[String], name: &str) -> bool {
    args.iter().any(|a| a == name)
}

fn need<'a>(pos: &'a [String], index: usize, what: &str) -> Result<&'a str, String> {
    pos.get(index)
        .map(String::as_str)
        .ok_or_else(|| format!("missing {what}"))
}

/// Reads a file, or stdin when the path is `-`.
fn read_input(path: &str) -> Result<String, String> {
    if path == "-" {
        let mut buf = String::new();
        std::io::stdin()
            .read_to_string(&mut buf)
            .map_err(|e| format!("cannot read stdin: {e}"))?;
        Ok(buf)
    } else {
        fs::read_to_string(path).map_err(|e| format!("cannot read {path}: {e}"))
    }
}

fn tool_lookup(
    rt: &tokio::runtime::Runtime,
    server: SocketAddr,
    rest: &[String],
) -> Result<i32, String> {
    let pos = positionals(rest, &[]);
    let kind_name = need(&pos, 0, "record type")?;
    let kind =
        kind_from_name(kind_name).ok_or_else(|| format!("unknown record type {kind_name}"))?;
    let name = need(&pos, 1, "name")?;
    match rt.block_on(lookup_at(server, name, kind)) {
        Ok(records) if records.is_empty() => println!("no {kind_name} records for {name}"),
        Ok(records) => records.iter().for_each(|r| println!("{r}")),
        Err(e) => {
            println!("lookup failed: {e}");
            return Ok(1);
        }
    }
    Ok(0)
}

fn tool_lookup_fixed(
    rt: &tokio::runtime::Runtime,
    server: SocketAddr,
    rest: &[String],
    kind: &str,
) -> Result<i32, String> {
    let mut args = vec![kind.to_string()];
    args.extend(rest.iter().cloned());
    tool_lookup(rt, server, &args)
}

fn tool_ptr(
    rt: &tokio::runtime::Runtime,
    server: SocketAddr,
    rest: &[String],
) -> Result<i32, String> {
    let pos = positionals(rest, &[]);
    let ip: IpAddr = need(&pos, 0, "IP address")?
        .parse()
        .map_err(|_| "not an IP address".to_string())?;
    let report = rt.block_on(ptr_at(server, ip));
    if let Some(e) = &report.error {
        println!("PTR lookup failed: {e}");
        return Ok(1);
    }
    if report.names.is_empty() {
        println!("{ip}: no PTR record");
    } else {
        println!("{ip}: PTR {}", report.names.join(", "));
        println!(
            "forward-confirmed: {}",
            if report.forward_confirmed {
                "yes (a PTR name resolves back to this address)"
            } else {
                "no (no PTR name resolves back to this address)"
            }
        );
    }
    Ok(0)
}

fn tool_caa(
    rt: &tokio::runtime::Runtime,
    server: SocketAddr,
    rest: &[String],
) -> Result<i32, String> {
    let pos = positionals(rest, &[]);
    let domain = normalize_domain(need(&pos, 0, "domain")?)?;
    match rt.block_on(caa_lookup_at(server, &domain)) {
        CaaStatus::Found { at, records } => {
            println!("CAA at {at}:");
            for r in records {
                println!("  flags={} {} {}", r.flags, r.tag, r.value);
            }
        }
        CaaStatus::Missing => println!("no CAA record at {domain} or any parent"),
        CaaStatus::Unavailable(e) => {
            println!("CAA lookup failed: {e}");
            return Ok(1);
        }
    }
    Ok(0)
}

fn tool_dane(
    rt: &tokio::runtime::Runtime,
    server: SocketAddr,
    rest: &[String],
) -> Result<i32, String> {
    let pos = positionals(rest, &[]);
    let domain = normalize_domain(need(&pos, 0, "domain")?)?;
    let hosts = match rt.block_on(dane_at(server, &domain)) {
        Ok(hosts) => hosts,
        Err(e) => {
            println!("DANE check failed: {e}");
            return Ok(1);
        }
    };
    if hosts.is_empty() {
        println!("no MX hosts for {domain}");
    }
    for h in hosts {
        match h.tlsa {
            Ok(records) if records.is_empty() => {
                println!("{}: no TLSA record at _25._tcp.{}", h.host, h.host)
            }
            Ok(records) => {
                for r in records {
                    println!("{}: TLSA {r}", h.host);
                }
            }
            Err(e) => println!("{}: TLSA lookup failed: {e}", h.host),
        }
    }
    println!(
        "note: DANE only takes effect when the TLSA records are DNSSEC-validated. This tool reads them but does not validate."
    );
    Ok(0)
}

fn tool_dnssec(
    rt: &tokio::runtime::Runtime,
    server: SocketAddr,
    rest: &[String],
) -> Result<i32, String> {
    let pos = positionals(rest, &[]);
    let domain = normalize_domain(need(&pos, 0, "domain")?)?;
    let report = rt.block_on(dnssec_at(server, &domain));
    let describe = |r: &Result<Vec<String>, String>| match r {
        Ok(v) if v.is_empty() => "none".to_string(),
        Ok(v) => format!("{} record(s)", v.len()),
        Err(e) => format!("lookup failed: {e}"),
    };
    println!("DS (parent):     {}", describe(&report.ds));
    println!("DNSKEY (zone):   {}", describe(&report.dnskey));
    let verdict = match (&report.ds, &report.dnskey) {
        (Ok(ds), Ok(keys)) if !ds.is_empty() && !keys.is_empty() => {
            "signed: DS and DNSKEY are both published (chain of trust not validated)"
        }
        (Ok(ds), Ok(keys)) if ds.is_empty() && keys.is_empty() => "unsigned: no DS and no DNSKEY",
        (Ok(ds), Ok(_)) if !ds.is_empty() => "broken: DS is published but the zone has no DNSKEY",
        (Ok(_), Ok(_)) => "not chained: DNSKEY is published but the parent has no DS",
        _ => "unknown: a lookup failed",
    };
    println!("verdict: {verdict}");
    Ok(0)
}

fn tool_dmarc_generate(rest: &[String]) -> Result<i32, String> {
    let policy =
        flag_value(rest, "--policy").ok_or("--policy is required (none, quarantine or reject)")?;
    let opts = DmarcOptions {
        policy,
        subdomain_policy: flag_value(rest, "--subdomain-policy"),
        rua: flag_values(rest, "--rua"),
        ruf: flag_values(rest, "--ruf"),
        pct: flag_value(rest, "--pct")
            .map(|v| {
                v.parse::<u8>()
                    .map_err(|_| format!("--pct {v} is not a number"))
            })
            .transpose()?,
        adkim: flag_value(rest, "--adkim").and_then(|v| v.chars().next()),
        aspf: flag_value(rest, "--aspf").and_then(|v| v.chars().next()),
        fo: flag_value(rest, "--fo"),
    };
    let g = dmarc_record(&opts)?;
    println!("TXT record at _dmarc.<your-domain>:");
    println!("{}", g.record);
    for w in g.warnings {
        println!("warning: {w}");
    }
    Ok(0)
}

fn tool_spf_generate(rest: &[String]) -> Result<i32, String> {
    let opts = SpfOptions {
        ip4: flag_values(rest, "--ip4"),
        ip6: flag_values(rest, "--ip6"),
        include: flag_values(rest, "--include"),
        a: flag_present(rest, "--a"),
        mx: flag_present(rest, "--mx"),
        all: flag_value(rest, "--all").unwrap_or_else(|| "-all".to_string()),
    };
    let g = spf_record(&opts)?;
    println!("TXT record at <your-domain>:");
    println!("{}", g.record);
    for w in g.warnings {
        println!("warning: {w}");
    }
    Ok(0)
}

fn tool_bimi_generate(rest: &[String]) -> Result<i32, String> {
    let logo = flag_value(rest, "--logo").ok_or("--logo is required")?;
    let g = bimi_record(&logo, flag_value(rest, "--vmc").as_deref())?;
    println!("TXT record at default._bimi.<your-domain>:");
    println!("{}", g.record);
    for w in g.warnings {
        println!("note: {w}");
    }
    Ok(0)
}

fn print_logo(rt: &tokio::runtime::Runtime, url: &str) {
    match rt.block_on(bimi_logo_check(url)) {
        Ok(check) if check.findings.is_empty() => {
            println!(
                "logo {url}: {} bytes; no findings from the Tiny-PS subset or size limit",
                check.bytes
            )
        }
        Ok(check) => {
            println!("logo {url}: {} bytes", check.bytes);
            for f in check.findings {
                println!("  finding: {f}");
            }
        }
        Err(e) => println!("logo {url}: could not be fetched: {e}"),
    }
}

fn tool_bimi_check(
    rt: &tokio::runtime::Runtime,
    server: SocketAddr,
    rest: &[String],
) -> Result<i32, String> {
    let pos = positionals(rest, &[]);
    let domain = normalize_domain(need(&pos, 0, "domain")?)?;
    match rt.block_on(bimi_at(server, &domain)) {
        Ok(None) => println!("no BIMI record at default._bimi.{domain}"),
        Ok(Some(record)) => {
            println!("record: {record}");
            match parse_bimi(&record) {
                Ok(parsed) if parsed.logo.is_empty() => println!("logo: opt-out (empty l=)"),
                Ok(parsed) => {
                    println!("logo: {}", parsed.logo);
                    println!("vmc: {}", parsed.vmc.as_deref().unwrap_or("none"));
                    print_logo(rt, &parsed.logo);
                }
                Err(e) => println!("invalid BIMI record: {e}"),
            }
        }
        Err(e) => {
            println!("BIMI lookup failed: {e}");
            return Ok(1);
        }
    }
    Ok(0)
}

fn tool_bimi_validate(rt: &tokio::runtime::Runtime, rest: &[String]) -> Result<i32, String> {
    let pos = positionals(rest, &[]);
    let url = need(&pos, 0, "logo URL")?;
    print_logo(rt, url);
    Ok(0)
}

fn tool_split_txt(rest: &[String]) -> Result<i32, String> {
    let text = positionals(rest, &[]).join(" ");
    if text.is_empty() {
        return Err("missing text".to_string());
    }
    let chunks = split_txt(&text);
    println!("{}", zone_txt(&chunks));
    println!("{} chunk(s), each at most 255 bytes", chunks.len());
    Ok(0)
}

fn tool_dkim_key(
    rt: &tokio::runtime::Runtime,
    server: SocketAddr,
    rest: &[String],
) -> Result<i32, String> {
    let pos = positionals(rest, &[]);
    let domain = normalize_domain(need(&pos, 0, "domain")?)?;
    let selector = need(&pos, 1, "selector")?;
    match rt.block_on(dkim_key_at(server, &domain, selector)) {
        Ok(None) => println!("no DKIM record at {selector}._domainkey.{domain}"),
        Ok(Some(k)) => println!(
            "{}: {} bits, {}. {}",
            k.algorithm, k.bits, k.strength, k.note
        ),
        Err(e) => println!("cannot read the key at {selector}._domainkey.{domain}: {e}"),
    }
    Ok(0)
}

fn tool_dmarc_report(rest: &[String]) -> Result<i32, String> {
    let pos = positionals(rest, &[]);
    let text = read_input(need(&pos, 0, "report file or -")?)?;
    let s = parse_dmarc_aggregate(&text)?;
    println!("reporter: {}", s.reporter.as_deref().unwrap_or("unknown"));
    println!("report id: {}", s.report_id.as_deref().unwrap_or("unknown"));
    println!("domain: {}", s.domain.as_deref().unwrap_or("unknown"));
    println!(
        "messages: {} total, {} DMARC pass, {} DMARC fail",
        s.messages, s.dmarc_pass, s.dmarc_fail
    );
    println!(
        "{:<18} {:>7}  {:<10} {:<5} {:<5} from",
        "source_ip", "count", "disposition", "dkim", "spf"
    );
    for r in &s.rows {
        println!(
            "{:<18} {:>7}  {:<10} {:<5} {:<5} {}",
            r.source_ip, r.count, r.disposition, r.dkim, r.spf, r.header_from
        );
    }
    Ok(0)
}

fn tool_headers(rest: &[String]) -> Result<i32, String> {
    let pos = positionals(rest, &[]);
    let text = read_input(need(&pos, 0, "message file or -")?)?;
    let r = analyse_headers(&text);
    let show = |v: &Option<String>| v.clone().unwrap_or_else(|| "missing".to_string());
    println!("from: {}", show(&r.from));
    println!("reply-to: {}", show(&r.reply_to));
    println!("subject: {}", show(&r.subject));
    println!("date: {}", show(&r.date));
    println!("message-id: {}", show(&r.message_id));
    println!(
        "spf: {}  dkim: {}  dmarc: {}",
        show(&r.spf),
        show(&r.dkim),
        show(&r.dmarc)
    );
    println!("hops: {}", r.received.len());
    for (i, hop) in r.received.iter().enumerate() {
        let short: String = hop.chars().take(160).collect();
        println!("  {}. {short}", i + 1);
    }
    for sig in &r.dkim_signatures {
        println!(
            "dkim-signature: d={} s={} a={}",
            sig.domain, sig.selector, sig.algorithm
        );
    }
    if r.findings.is_empty() {
        println!("findings: none");
    } else {
        for f in &r.findings {
            println!("finding: {f}");
        }
    }
    Ok(0)
}

fn tool_spf_count(
    rt: &tokio::runtime::Runtime,
    server: SocketAddr,
    rest: &[String],
) -> Result<i32, String> {
    let pos = positionals(rest, &[]);
    let domain = normalize_domain(need(&pos, 0, "domain")?)?;
    let r = rt.block_on(count_at(server, &domain));
    println!("verdict: {}", r.verdict);
    println!(
        "DNS lookups: {} (limit 10), void lookups: {} (limit 2)",
        r.lookups, r.void_lookups
    );
    println!("counted for every term in every reached record, so this is a worst case");
    for line in &r.trace {
        println!("{line}");
    }
    for e in &r.errors {
        println!("error: {e}");
    }
    Ok(0)
}

fn tool_lookalike(
    rt: &tokio::runtime::Runtime,
    server: SocketAddr,
    rest: &[String],
) -> Result<i32, String> {
    let pos = positionals(rest, &[]);
    let domain = normalize_domain(need(&pos, 0, "domain")?)?;
    let r = rt.block_on(lookalike_at(server, &domain));
    println!(
        "{} candidates checked, {} resolve, {} lookups failed",
        r.checked,
        r.resolving.len(),
        r.errors
    );
    println!("a resolving name is a warning sign, not proof of abuse");
    for (name, addresses) in &r.resolving {
        println!("{name}: {}", addresses.join(", "));
    }
    Ok(0)
}

fn tool_subdomains(
    rt: &tokio::runtime::Runtime,
    server: SocketAddr,
    rest: &[String],
) -> Result<i32, String> {
    let pos = positionals(rest, &[]);
    let domain = normalize_domain(need(&pos, 0, "domain")?)?;
    let (hits, errors) = rt.block_on(subdomains_at(server, &domain));
    println!(
        "{} of {} common labels resolve; {errors} lookups failed",
        hits.len(),
        webfold::dns::probes::SUBDOMAIN_LABELS.len()
    );
    println!("fixed label list; this does not find subdomains that are not on it");
    for h in hits {
        println!("{}: {}", h.name, h.addresses.join(", "));
    }
    Ok(0)
}

fn tool_blacklist(
    rt: &tokio::runtime::Runtime,
    server: SocketAddr,
    rest: &[String],
) -> Result<i32, String> {
    let pos = positionals(rest, &[]);
    let target = need(&pos, 0, "IP address or domain")?;
    let ips: Vec<std::net::Ipv4Addr> = match target.parse::<std::net::Ipv4Addr>() {
        Ok(ip) => vec![ip],
        Err(_) => {
            let domain = normalize_domain(target)?;
            rt.block_on(lookup_at(server, &domain, webfold::dns::RecordType::A))?
                .iter()
                .filter_map(|a| a.parse().ok())
                .collect()
        }
    };
    if ips.is_empty() {
        println!("no IPv4 addresses to check");
        return Ok(0);
    }
    for ip in ips {
        for r in rt.block_on(blacklist_at(server, ip)) {
            match r.outcome {
                webfold::dns::probes::DnsblOutcome::Clear => println!("{ip}: clear on {}", r.zone),
                webfold::dns::probes::DnsblOutcome::Listed(codes) => {
                    println!("{ip}: LISTED on {} ({})", r.zone, codes.join(", "))
                }
                webfold::dns::probes::DnsblOutcome::Error(e) => {
                    println!("{ip}: {} could not answer: {e}", r.zone)
                }
            }
        }
    }
    Ok(0)
}

fn tool_propagation(rt: &tokio::runtime::Runtime, rest: &[String]) -> Result<i32, String> {
    let pos = positionals(rest, &[]);
    let name = need(&pos, 0, "name")?;
    let kind_name = need(&pos, 1, "record type")?;
    let kind =
        kind_from_name(kind_name).ok_or_else(|| format!("unknown record type {kind_name}"))?;
    let results = rt.block_on(propagation_at(name, kind));
    for (label, result) in &results {
        match result {
            Ok(v) if v.is_empty() => println!("{label}: none"),
            Ok(v) => println!("{label}: {}", v.join(", ")),
            Err(e) => println!("{label}: error: {e}"),
        }
    }
    use webfold::dns::observations::{summarize, Agreement};
    match summarize(&results)? {
        Agreement::Agreed { records, answered, configured } => {
            println!("observed agreement: {answered}/{configured} resolvers, {} distinct records", records.len());
            if records.is_empty() {
                println!("empty observed answer set; not proof of domain absence");
            }
        }
        Agreement::Divergent { answered, configured } => {
            println!("divergent observations: {answered}/{configured} answered; may reflect legitimate DNS variation");
        }
        Agreement::Insufficient { answered, configured } => {
            println!("insufficient evidence: {answered}/{configured} answered");
        }
    }
    Ok(0)
}

fn tool_fake_email(
    rt: &tokio::runtime::Runtime,
    server: SocketAddr,
    rest: &[String],
) -> Result<i32, String> {
    let pos = positionals(rest, &[]);
    let address = need(&pos, 0, "email address")?;
    let (_, domain) = match fake_email_syntax(address) {
        Ok(parts) => parts,
        Err(e) => {
            println!("invalid address: {e}");
            return Ok(1);
        }
    };
    let mx = rt.block_on(lookup_at(server, &domain, webfold::dns::RecordType::Mx))?;
    if !mx.is_empty() {
        println!("syntax ok; {domain} accepts mail (MX {})", mx.join(", "));
    } else {
        let a = rt.block_on(lookup_at(server, &domain, webfold::dns::RecordType::A))?;
        if a.is_empty() {
            println!("syntax ok; {domain} has no MX or A record, so it cannot receive mail");
        } else {
            println!("syntax ok; {domain} has no MX, so mail falls back to its A record");
        }
    }
    println!("note: the mailbox itself is not verified");
    Ok(0)
}

fn tool_smtp_test(rt: &tokio::runtime::Runtime, rest: &[String]) -> Result<i32, String> {
    let pos = positionals(rest, &[]);
    let host = need(&pos, 0, "host")?;
    let probe = rt.block_on(probe_mx(host, 0));
    match probe.outcome {
        SmtpOutcome::Verified => {
            println!("{host}: STARTTLS offered and the certificate verified for {host}")
        }
        SmtpOutcome::NoStarttls => println!("{host}: STARTTLS not offered"),
        SmtpOutcome::TlsFailed(e) => {
            println!("{host}: STARTTLS offered but TLS did not verify: {e}")
        }
        SmtpOutcome::Unreachable(e) => println!("{host}: unreachable on port 25: {e}"),
        SmtpOutcome::Protocol(e) => println!("{host}: protocol error: {e}"),
    }
    Ok(0)
}

fn spf_text(spf: &webfold::dns::audit::SpfStatus) -> String {
    use webfold::dns::audit::SpfStatus;
    match spf {
        SpfStatus::Missing => "missing".to_string(),
        SpfStatus::Found(record) => format!("found ({record})"),
        SpfStatus::Multiple(n) => format!("{n} records (invalid)"),
        SpfStatus::Unavailable(e) => format!("unavailable: {e}"),
    }
}

fn dmarc_text(dmarc: &webfold::dns::audit::DmarcStatus) -> String {
    use webfold::dns::audit::DmarcStatus;
    match dmarc {
        DmarcStatus::Missing => "missing".to_string(),
        DmarcStatus::Found(rec) => format!(
            "found (p={}, sp={})",
            rec.policy,
            rec.subdomain_policy.as_deref().unwrap_or("unset")
        ),
        DmarcStatus::Invalid(reason) => format!("invalid: {reason}"),
        DmarcStatus::Unavailable(e) => format!("unavailable: {e}"),
    }
}

fn txt_text(status: &webfold::dns::mail::TxtStatus) -> String {
    use webfold::dns::mail::TxtStatus;
    match status {
        TxtStatus::Missing => "missing".to_string(),
        TxtStatus::Found(record) => format!("found ({record})"),
        TxtStatus::Invalid(reason) => format!("invalid: {reason}"),
        TxtStatus::Unavailable(e) => format!("unavailable: {e}"),
    }
}

fn tool_deliverability(
    rt: &tokio::runtime::Runtime,
    server: SocketAddr,
    rest: &[String],
) -> Result<i32, String> {
    let pos = positionals(rest, &[]);
    let domain = normalize_domain(need(&pos, 0, "domain")?)?;
    let audit = rt.block_on(audit_at(server, &domain, &AuditOptions::default()));
    println!("deliverability for {domain}");
    println!("spf: {}", spf_text(&audit.spf));
    println!("dmarc: {}", dmarc_text(&audit.dmarc));
    println!("dkim: {} key(s) found", audit.dkim.found.len());
    println!("mta-sts: {}", txt_text(&audit.mta_sts));
    println!("tls-rpt: {}", txt_text(&audit.tls_rpt));
    let mut issues = audit.notes().len();
    for note in audit.notes() {
        println!("finding: {note}");
    }
    if let Some(probes) = &audit.smtp {
        for p in probes {
            println!("smtp {}: {}", p.host, p.outcome.label());
        }
    }
    for (_, host) in primary_hosts(&audit.dns.mx, 2) {
        let ips = rt.block_on(lookup_at(server, &host, webfold::dns::RecordType::A))?;
        for ip in ips
            .iter()
            .filter_map(|a| a.parse::<std::net::IpAddr>().ok())
        {
            let ptr = rt.block_on(ptr_at(server, ip));
            if ptr.names.is_empty() || !ptr.forward_confirmed {
                issues += 1;
                println!("mx {host} ({ip}): no forward-confirmed PTR");
            } else {
                println!("mx {host} ({ip}): PTR {}", ptr.names.join(", "));
            }
            if let std::net::IpAddr::V4(v4) = ip {
                for r in rt.block_on(blacklist_at(server, v4)) {
                    if let webfold::dns::probes::DnsblOutcome::Listed(codes) = r.outcome {
                        issues += 1;
                        println!(
                            "mx {host} ({ip}): LISTED on {} ({})",
                            r.zone,
                            codes.join(", ")
                        );
                    }
                }
            }
        }
    }
    println!("issues found: {issues}");
    Ok(0)
}

fn tool_whois(rt: &tokio::runtime::Runtime, rest: &[String]) -> Result<i32, String> {
    let pos = positionals(rest, &[]);
    let target = need(&pos, 0, "domain")?;
    if target.parse::<IpAddr>().is_ok() {
        return Err(
            "IP WHOIS is not implemented; use an RDAP service for IP addresses".to_string(),
        );
    }
    let domain = normalize_domain(target)?;

    // RDAP first: structured JSON from the registry, and the same source a bulk --rdap run uses.
    match rt.block_on(webfold::whois::rdap_domain(&domain)) {
        Ok(d) => {
            println!("source: RDAP");
            println!("registrar: {}", d.registrar.as_deref().unwrap_or("unknown"));
            println!(
                "registered: {}",
                d.registered.as_deref().unwrap_or("unknown")
            );
            println!("expires: {}", d.expires.as_deref().unwrap_or("unknown"));
            println!(
                "last changed: {}",
                d.last_changed.as_deref().unwrap_or("unknown")
            );
            for ns in &d.nameservers {
                println!("name server: {ns}");
            }
            for s in &d.status {
                println!("status: {s}");
            }
            return Ok(0);
        }
        Err(rdap_error) => {
            println!("RDAP unavailable ({rdap_error}); falling back to port-43 WHOIS");
        }
    }

    // Port-43 WHOIS fallback for TLDs without an RDAP server in the IANA bootstrap.
    let r = match rt.block_on(webfold::whois::lookup(&domain)) {
        Ok(r) => r,
        Err(e) => {
            println!("WHOIS lookup failed: {e}");
            return Ok(1);
        }
    };
    println!("source: port 43");
    println!("registrar: {}", r.registrar.as_deref().unwrap_or("unknown"));
    println!(
        "created: {}",
        r.creation_date.as_deref().unwrap_or("unknown")
    );
    println!("expires: {}", r.expiry_date.as_deref().unwrap_or("unknown"));
    for ns in &r.name_servers {
        println!("name server: {ns}");
    }
    for s in &r.status {
        println!("status: {s}");
    }
    Ok(0)
}

/// `ip` (port 53 implied) or `ip:port`, IPv6 literals included.
fn parse_resolver(value: &str) -> Result<SocketAddr, String> {
    if let Ok(addr) = value.parse::<SocketAddr>() {
        return Ok(addr);
    }
    value
        .parse::<IpAddr>()
        .map(|ip| SocketAddr::new(ip, 53))
        .map_err(|_| format!("--resolver {value:?} is not an IP address or ip:port"))
}
