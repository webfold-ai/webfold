//! webfold-seo-bench: benchmark-only. It audits a local fixture site with the same pipeline as
//! `webfold seo-audit`, and it permits loopback destinations so a site on 127.0.0.1 can be audited.
//! It is never shipped in release packaging: it is not listed in deploy/packaging/, the Nix flake, or
//! the deb/rpm asset lists. The shipped `webfold` binary keeps refusing loopback.
//!
//! Arguments are the same as `webfold seo-audit`, minus the loopback flag (which is implicit):
//!
//!     webfold-seo-bench <url> [--max-pages N] [--json] [--no-render] [--no-api-probes]
//!                       [--offline-extras] [--out FILE] [--fail-under N]
//!     webfold-seo-bench lighthouse <url> [--output json] [--form-factor mobile|desktop] ...
//!
//! The `lighthouse` form takes the `webfold lighthouse` arguments (see that command's help).

// The audit code is shared with the CLI by path. This binary calls only `run_audit`, so the
// rest of the module is unused here.
#[allow(dead_code)]
#[path = "../cli/seo_audit.rs"]
mod seo_audit;

// `lighthouse` routes to the Lighthouse command, which is shared with the shipped CLI by path too.
#[allow(dead_code)]
#[path = "../cli/lighthouse.rs"]
mod lighthouse_cli;

use webfold::fetch::hop_guard::{set_destination_policy, DestinationPolicy};

fn main() {
    // Benchmark-only: this process may reach loopback. Only this binary sets the policy.
    set_destination_policy(DestinationPolicy { loopback: true });
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("lighthouse") {
        std::process::exit(lighthouse_cli::run(
            &args[1..],
            "webfold-seo-bench lighthouse",
        ));
    }
    std::process::exit(seo_audit::run_audit(&args, "webfold-seo-bench"));
}

#[cfg(test)]
mod tests {
    use super::seo_audit::{parse_args, Parsed};

    fn s(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    #[test]
    fn bench_accepts_the_seo_audit_arguments() {
        let Ok(Parsed::Run(a)) = parse_args(&s(&[
            "http://127.0.0.1:18765/",
            "--max-pages",
            "5",
            "--json",
            "--no-render",
            "--no-api-probes",
            "--offline-extras",
            "--out",
            "/tmp/r.json",
            "--fail-under",
            "60",
        ])) else {
            panic!("bench arguments should parse");
        };
        assert_eq!(a.url, "http://127.0.0.1:18765/");
        assert_eq!(a.max_pages, 5);
        assert!(a.json && !a.render && !a.api_probes && !a.live_network);
        assert_eq!(a.fail_under, Some(60));
    }

    #[test]
    fn bench_defaults_and_help() {
        let Ok(Parsed::Run(a)) = parse_args(&s(&["http://127.0.0.1:1/"])) else {
            panic!("a bare URL should parse");
        };
        assert_eq!(a.max_pages, 50);
        assert!(a.render && a.api_probes && a.live_network && !a.json);
        assert_eq!(parse_args(&s(&["--help"])), Ok(Parsed::Help));
    }

    #[test]
    fn bench_has_no_loopback_flag_of_its_own() {
        assert!(parse_args(&s(&["http://127.0.0.1:1/", "--allow-loopback"])).is_err());
    }
}
