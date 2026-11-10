//! `webfold dns` — bulk DNS and mail-policy audit with CSV or JSON reports.
//!
//! Included by `src/main.rs` as a binary module (`#[path = "dns/cli.rs"]`), the same way
//! `cli/report.rs` is. It is not part of the library surface.

use std::fs;
use std::io::Read;
use std::net::{IpAddr, SocketAddr};

use webfold::dns::audit::{audit_many, domain_inputs};
use webfold::dns::report::{to_csv, to_json};
use webfold::dns::system_resolver;

const USAGE: &str = "\
webfold dns — DNS and mail-policy audit for one or many domains

USAGE:
    webfold dns [<domain>...] [--file <path>|-] [--format csv|json] [--out <path>]
                [--concurrency <n>] [--resolver <ip[:port]>]

Each domain gets A, AAAA, MX, TXT, NS, SPF (apex TXT) and DMARC (_dmarc TXT) lookups.
A record that does not exist is reported as missing. A lookup that failed is reported as
unavailable and listed in lookup_errors. The two are never merged.

OPTIONS:
    --file <path>        domain list: one per line, or CSV with the domain in the first column.
                         '#' lines and a 'domain' header row are skipped. '-' reads stdin.
    --format <fmt>       csv (default, spreadsheet-ready) or json (full TXT and MX detail)
    --out <path>         write the report to a file instead of stdout
    --concurrency <n>    domains audited in parallel, 1-64 (default 8)
    --resolver <addr>    resolver to query, as ip or ip:port (default: first nameserver in
                         /etc/resolv.conf, else 1.1.1.1). Use this for an internal DNS server.

Exit status: 0 when the report is written (lookup errors and invalid input are listed in the
report, not treated as failure), 1 on a file or write error, 2 on bad usage.
";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Csv,
    Json,
}

pub fn run_dns(args: &[String]) -> i32 {
    let mut domains: Vec<String> = Vec::new();
    let mut file: Option<String> = None;
    let mut format = Format::Csv;
    let mut out: Option<String> = None;
    let mut concurrency = 8usize;
    let mut resolver: Option<SocketAddr> = None;

    let mut i = 2; // args[0] is the binary, args[1] is "dns"
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-h" | "--help" => {
                print!("{USAGE}");
                return 0;
            }
            "--file" | "--format" | "--out" | "--concurrency" | "--resolver" => {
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
    let rows = rt.block_on(audit_many(server, domains, concurrency));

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
