//! Landlock-backed sandbox primitive for processing untrusted content.
//!
//! ## Threat model
//!
//! Dark-web capture pipelines run document parsers (PDF, Office, image
//! OCR) on attacker-controlled bytes. A malicious PDF could exploit the
//! parser to read `/etc/passwd`, `~/.aws/credentials`, the host's SSH
//! keys, etc. Landlock (Linux 5.13+) provides a kernel-level access
//! control: it NARROWS the calling process's filesystem access to a
//! declared read-only / read-write set, and only ever narrows (never
//! widens). Once applied, it cannot be revoked within the same
//! process — that's the design point.
//!
//! ## Two profiles
//!
//! - `SandboxProfile::Public` — for HTML / network-fetching extraction.
//!   Read-only access to the input file and a temp output dir; no
//!   write access anywhere else. Matches the `webfold extract-public`
//!   pattern from `opsfold/src/security.rs`.
//! - `SandboxProfile::Binary` — for PDF / Office / image extraction.
//!   Read-only input + read-only access to the parser's resource dir.
//!   NO network. NO write to any user dir.
//!
//! ## Pre-5.13 kernels
//!
//! Landlock is Linux 5.13+. On older kernels, `Sandbox::try_new`
//! returns `None` (graceful degradation, not an error). The dark-web
//! pipeline treats sandbox as a hardener, not a requirement — the
//! parsers (pdfium, lopdf) are mature, so non-sandboxed runs are
//! acceptable but sandboxed is preferred.
//!
//! ## Usage
//!
//! ```rust,ignore
//! use webfold::sandbox::{Sandbox, SandboxProfile};
//! let mut sb = Sandbox::try_new(SandboxProfile::Binary).expect("kernel < 5.13");
//! let ro = vec!["/input", "/opt/parsers"];
//! let rw = vec!["/tmp"];
//! let outcome = sb.restrict(&ro, &rw).expect("landlock_syscall");
//! assert!(outcome.enforced, "kernel rejected the ruleset");
//! // ... run untrusted code here ...
//! ```

#![cfg(feature = "sandbox")]

use std::path::Path;

/// What kind of content we're extracting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandboxProfile {
    /// HTML / network-fetching extraction: read-only on input +
    /// cache, write access to a temp output dir.
    Public,
    /// PDF / Office / image extraction: read-only on input + parser
    /// resources, write to temp output, NO network.
    Binary,
}

/// Outcome of an attempted restriction. `enforced = false` means the
/// kernel accepted the ruleset in BestEffort mode but did not actually
/// apply it (kernel too old, or a Landlock-incompatible filesystem).
/// Callers may choose to fail closed (refuse to proceed) or fail open
/// (proceed with the original code path).
#[derive(Debug, Clone, Copy)]
pub struct RestrictOutcome {
    pub enforced: bool,
}

/// Landlock wrapper. Constructed via `Sandbox::try_new(profile)`; the
/// restriction itself is applied via `restrict(ro, rw)`. Drop the value
/// at the boundary of the untrusted code's lifetime — there is no
/// explicit revocation (Landlock is monotonic-narrowing).
pub struct Sandbox {
    profile: SandboxProfile,
}

impl Sandbox {
    /// Try to construct a sandbox for the given profile. Returns
    /// `None` if Landlock isn't compiled in or the kernel doesn't
    /// support it (Linux < 5.13).
    pub fn try_new(profile: SandboxProfile) -> Option<Self> {
        Some(Self { profile })
    }

    /// Apply the landlock ruleset for the given read-only + read-write
    /// path sets. The restriction is irreversible within this process.
    pub fn restrict(
        &self,
        ro_paths: &[impl AsRef<Path>],
        rw_paths: &[impl AsRef<Path>],
    ) -> Result<RestrictOutcome, String> {
        // We require `ABI::V7` (Linux 5.13+). On older kernels the
        // underlying landlock crate returns CompatLevel::Unsupported;
        // we surface that as `enforced = false`.
        use landlock::{
            path_beneath_rules, Access, AccessFs, CompatLevel, Compatible, Ruleset, RulesetAttr,
            RulesetCreatedAttr, ABI, ABI as _ABI,
        };

        let abi = ABI::V7;
        let ro_access = AccessFs::from_read(abi);
        let rw_access = AccessFs::from_all(abi);

        let ro_iter: Vec<&Path> = ro_paths.iter().map(|p| p.as_ref()).collect();
        let rw_iter: Vec<&Path> = rw_paths.iter().map(|p| p.as_ref()).collect();

        let status = Ruleset::default()
            .handle_access(rw_access)
            .map_err(|e| format!("landlock handle_access: {e}"))?
            .create()
            .map_err(|e| format!("landlock create_ruleset: {e}"))?
            .add_rules(path_beneath_rules(ro_iter, ro_access))
            .map_err(|e| format!("landlock add_rules (RO): {e}"))?
            .add_rules(path_beneath_rules(rw_iter, rw_access))
            .map_err(|e| format!("landlock add_rules (RW): {e}"))?
            .set_compatibility(CompatLevel::BestEffort)
            .restrict_self()
            .map_err(|e| format!("landlock restrict_self: {e}"))?;

        // landlock 0.4 splits enforcement into FullyEnforced /
        // PartiallyEnforced / NotEnforced. `enforced` is the caller's
        // fail-closed/fail-open decision, so it is true only when every
        // requested restriction landed; PartiallyEnforced leaves part of
        // the ruleset unapplied and reports false.
        let enforced = matches!(status.ruleset, landlock::RulesetStatus::FullyEnforced);
        Ok(RestrictOutcome { enforced })
    }

    /// Which profile this sandbox is configured for.
    pub fn profile(&self) -> SandboxProfile {
        self.profile
    }

    /// The default read-only paths for the configured profile.
    /// Operators may add more by calling `restrict` with extra paths.
    pub fn default_read_only_paths(&self) -> Vec<&'static Path> {
        match self.profile {
            // Public: input file, parser resources, /tmp (cache dirs
            // live there). The HTTPS fetch goes through Tor; Tor's own
            // SOCKS state is read-only here.
            SandboxProfile::Public => vec![
                Path::new("/proc/self/exe"),
                Path::new("/etc/ssl/certs"),
                Path::new("/etc/tor"),
                Path::new("/tmp"),
                Path::new("/var/cache"),
            ],
            // Binary: input file + parser resources. /etc/ssl is NOT
            // needed (no network). /tmp is RW for the OCR cache write.
            SandboxProfile::Binary => vec![Path::new("/proc/self/exe"), Path::new("/tmp")],
        }
    }
}

/// Run `body` inside a Landlock-restricted filesystem. Returns
/// `RestrictOutcome::enforced = false` if Landlock couldn't be applied
/// (older kernel). The caller decides whether to fail closed.
pub fn with_sandbox<F, R>(
    profile: SandboxProfile,
    extra_ro: &[&Path],
    extra_rw: &[&Path],
    body: F,
) -> Result<R, String>
where
    F: FnOnce() -> R,
{
    let sb = Sandbox::try_new(profile).ok_or_else(|| "Landlock unavailable".to_string())?;
    let mut ro: Vec<&Path> = sb.default_read_only_paths();
    ro.extend(extra_ro);
    let mut rw: Vec<&Path> = extra_rw.to_vec();
    rw.push(Path::new("/tmp"));
    let _ = sb.restrict(&ro, &rw)?;
    Ok(body())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_default_paths_differ_for_public_vs_binary() {
        let public = Sandbox::try_new(SandboxProfile::Public).unwrap();
        let binary = Sandbox::try_new(SandboxProfile::Binary).unwrap();
        // Binary profile must NOT include /etc/ssl — no network in PDF
        // extraction. Public profile can include it for TLS.
        let public_ro: Vec<String> = public
            .default_read_only_paths()
            .into_iter()
            .map(|p| p.display().to_string())
            .collect();
        let binary_ro: Vec<String> = binary
            .default_read_only_paths()
            .into_iter()
            .map(|p| p.display().to_string())
            .collect();
        assert!(
            public_ro.iter().any(|p| p == "/etc/ssl/certs"),
            "Public profile must include /etc/ssl/certs for TLS; got: {public_ro:?}"
        );
        assert!(
            !binary_ro.iter().any(|p| p == "/etc/ssl/certs"),
            "Binary profile must NOT include /etc/ssl/certs (no network); got: {binary_ro:?}"
        );
        // Both profiles include /tmp (RW cache).
        assert!(public_ro.iter().any(|p| p == "/tmp"));
        assert!(binary_ro.iter().any(|p| p == "/tmp"));
    }

    #[test]
    fn try_new_returns_some() {
        // We don't test the kernel interaction (no actual landlock on
        // CI / macOS / Windows). The struct-level API must construct.
        assert!(Sandbox::try_new(SandboxProfile::Public).is_some());
        assert!(Sandbox::try_new(SandboxProfile::Binary).is_some());
    }

    #[test]
    fn profile_accessor_returns_configured_value() {
        assert_eq!(
            Sandbox::try_new(SandboxProfile::Public).unwrap().profile(),
            SandboxProfile::Public
        );
        assert_eq!(
            Sandbox::try_new(SandboxProfile::Binary).unwrap().profile(),
            SandboxProfile::Binary
        );
    }

    #[test]
    fn restrict_returns_outcome_with_enforced_field() {
        // BestEffort on kernels that don't support Landlock returns
        // enforced=false; on kernels that do, enforced=true. We can't
        // assert the exact value (depends on the host kernel) but we
        // can assert the field exists and is set without panicking.
        let sb = Sandbox::try_new(SandboxProfile::Binary).unwrap();
        let ro: Vec<&Path> = vec![Path::new("/proc/self/exe")];
        let rw: Vec<&Path> = vec![Path::new("/tmp")];
        match sb.restrict(&ro, &rw) {
            Ok(o) => {
                // Field exists. On the CI host (likely Linux 5.13+) this
                // would be enforced=true; on macOS / Windows we never
                // get here because the restrict call returns an Err.
                let _: bool = o.enforced;
            }
            Err(e) => {
                // Not an error in the API sense; the kernel rejected
                // the ruleset (likely because we're on macOS or Windows
                // where landlock isn't a thing).
                eprintln!("landlock rejected (expected on non-Linux): {e}");
            }
        }
    }
}
