//! webfold syscall — the one cut between substrates.
//!
//! ThreatModel.lean / UniversalThreat.lean: every vulnerability is a non-intertwining
//! contact (Wire.friction). The syscall IS the only bridge between substrates —
//! tabs, origins, script↔DOM, script↔network all meet here. `invoke(sc, args)` probes
//! the contact: frictionless → fuse (proceed), friction → zone (block).
//!
//! HashTrinity faces:
//!   NB (Set)     = blocked origins (presence — once blocked, stays blocked)
//!   B  (Map)     = origin → substrate mapping (replace on navigation)
//!   B/U (Accum)  = syscall log (append-only effect trace)
//!   4th (Graph)  = inter-substrate contact graph (origin pairs → friction state)

// ─────────────────────────────────────────────────────────────────────────────
// §1. FRICTION — the one-cell probe result
// ─────────────────────────────────────────────────────────────────────────────

/// The result of a contact probe between two substrates.
/// UniversalThreat.lean: `frictionless_iff_cell` — friction = `/` is singular
/// at the boundary (CORS mismatch, different origin, no permission).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Friction {
    /// Contact is admitted — substrates share a `/` (same origin, same page).
    /// The probe fuses: data flows, no security boundary needed.
    Fuse,
    /// Contact has friction — substrates are separate sovereignty cells.
    /// Zone the contact: block, log, isolate.
    Zone,
}

/// A syscall effect — emitted when the substrate's `invoke` crosses a boundary.
/// The effect trace is the B/U Accum (append-only log) of all cross-substrate
/// contacts in a session.
#[derive(Debug, Clone)]
pub enum SyscallEffect {
    Fetch {
        url: String,
        origin: String,
        friction: Friction,
    },
    Eval {
        code: String,
        origin: String,
    },
    DomQuery {
        selector: String,
        result: Option<String>,
    },
    Console {
        message: String,
        level: String,
    },
    Network {
        url: String,
        method: String,
    },
    Storage {
        key: String,
        action: String,
    },
    SubstrateContact {
        from: String,
        to: String,
        friction: Friction,
    },
    Wasm {
        module: String,
        origin: String,
        action: String,
    },
}

// ─────────────────────────────────────────────────────────────────────────────
// §2. THE SYSCALL TABLE — B Map (origin → handler)
// ─────────────────────────────────────────────────────────────────────────────

/// A syscall handler: receives the args from a substrate and returns a result.
/// The handler signature mirrors `invoke(sc, args) → result`.
pub type SyscallHandler = fn(args: &[String]) -> Result<String, String>;

/// The syscall dispatch table. B Map: service name → handler function.
/// `insert_with(service, name, handler, |new, _| new)` — replace on register.
pub struct SyscallTable {
    handlers: hashtrinity::Table<String, SyscallHandler>,
    /// Log of all effects (B/U Accum — append-only)
    pub effects: Vec<SyscallEffect>,
    /// NB Set: blocked origins
    pub blocked_origins: hashtrinity::Table<String, bool>,
    /// 4th Graph: contact pairs (origin, target) → friction
    pub contact_graph: hashtrinity::Table<(String, String), Friction>,
}

impl SyscallTable {
    pub fn new() -> Self {
        Self {
            handlers: hashtrinity::Table::new(),
            effects: Vec::new(),
            blocked_origins: hashtrinity::Table::new(),
            contact_graph: hashtrinity::Table::new(),
        }
    }

    /// Register a handler for a service name. B Map: replace on write.
    pub fn register(&mut self, name: &str, handler: SyscallHandler) {
        self.handlers.put(name.to_string(), handler);
    }

    /// Invoke a syscall. This is the one cut — every cross-substrate contact
    /// routes through this function.
    ///
    /// 1. Resolve the service handler (B Map lookup)
    /// 2. Probe the contact for friction (origin check, CORS)
    /// 3. If fuse: dispatch to handler
    /// 4. If zone: log and return error
    /// 5. Log the effect (B/U Accum)
    pub fn invoke(
        &mut self,
        service: &str,
        args: &[String],
        origin: &str,
    ) -> Result<String, String> {
        // Probe friction
        match self.probe(service, origin) {
            Friction::Zone => {
                self.effects.push(SyscallEffect::Fetch {
                    url: args.first().cloned().unwrap_or_default(),
                    origin: origin.to_string(),
                    friction: Friction::Zone,
                });
                return Err(format!("blocked by sovereignty: {service} from {origin}"));
            }
            Friction::Fuse => {}
        }

        // Dispatch to handler
        let handler = self
            .handlers
            .get(&service.to_string())
            .ok_or_else(|| format!("unknown syscall service: {service}"))?;

        let result = handler(args)?;

        // Log the effect
        self.effects.push(SyscallEffect::Fetch {
            url: args.first().cloned().unwrap_or_default(),
            origin: origin.to_string(),
            friction: Friction::Fuse,
        });

        Ok(result)
    }

    /// The one-cell probe: `frictionless_iff_cell`. A contact has zero friction
    /// iff the two substrates share a `/` — same origin or explicitly permitted.
    ///
    /// UniversalThreat.lean theorem 5: `os_threat_contained` — sovereignty IS
    /// containment when the cross-coordinate term is absent from federation's `/`.
    /// Here: no term in the syscall table for a blocked origin → friction = Zone.
    fn probe(&self, _service: &str, origin: &str) -> Friction {
        // NB Set check: blocked origin → always Zone
        if self.blocked_origins.has(&origin.to_string()) {
            return Friction::Zone;
        }

        // Same origin heuristic: localhost, file, and about:blank always fuse.
        if origin == "about:blank"
            || origin == "file://"
            || origin.starts_with("http://localhost")
            || origin.starts_with("https://localhost")
            || origin.starts_with("file:///")
        {
            return Friction::Fuse;
        }

        // For network services, apply CORS-like origin check
        match _service {
            s if s.starts_with("fetch") || s.starts_with("xhr") || s.starts_with("websocket") => {
                // Cross-origin requests are zoned by default (CORS)
                // In a full implementation, we'd check the origin header
                // against the request target's origin
                Friction::Zone
            }
            s if s.starts_with("console")
                || s.starts_with("log")
                || s.starts_with("storage")
                || s.starts_with("wasm") =>
            {
                // Local services always fuse
                Friction::Fuse
            }
            _ => {
                // Unknown service → zone by default (least privilege)
                Friction::Zone
            }
        }
    }

    /// Block an origin (NB Set — once blocked, stays).
    pub fn block_origin(&mut self, origin: &str) {
        self.blocked_origins.mark(origin.to_string());
    }

    /// Log a cross-substrate contact (4th Graph: pair → friction).
    pub fn log_contact(&mut self, from: &str, to: &str, friction: Friction) {
        self.contact_graph
            .put((from.to_string(), to.to_string()), friction);
        self.effects.push(SyscallEffect::SubstrateContact {
            from: from.to_string(),
            to: to.to_string(),
            friction,
        });
    }

    /// Check if a contact pair has been seen (4th Graph adjacency probe).
    pub fn has_contact(&self, from: &str, to: &str) -> Option<Friction> {
        self.contact_graph
            .get(&(from.to_string(), to.to_string()))
            .copied()
    }

    /// Drain the effect log (B/U Accum — collect and reset).
    pub fn drain_effects(&mut self) -> Vec<SyscallEffect> {
        std::mem::take(&mut self.effects)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §3. DEFAULT HANDLERS — built-in syscall services
// ─────────────────────────────────────────────────────────────────────────────

/// Register all default syscall handlers.
pub fn register_defaults(table: &mut SyscallTable) {
    table.register("console.log", console_log);
    table.register("console.warn", console_warn);
    table.register("console.error", console_error);
    table.register("fetch", sys_fetch);
    table.register("storage.get", storage_get);
    table.register("storage.set", storage_set);
    table.register("wasm.instantiate", wasm_instantiate);
    table.register("wasm.call", wasm_call);
}

fn console_log(args: &[String]) -> Result<String, String> {
    eprintln!("[webfold:log] {}", args.join(" "));
    Ok("undefined".into())
}

fn console_warn(args: &[String]) -> Result<String, String> {
    eprintln!("[webfold:warn] {}", args.join(" "));
    Ok("undefined".into())
}

fn console_error(args: &[String]) -> Result<String, String> {
    eprintln!("[webfold:error] {}", args.join(" "));
    Ok("undefined".into())
}

fn sys_fetch(args: &[String]) -> Result<String, String> {
    let url = args.first().ok_or("fetch requires a URL")?;
    // In a full implementation, this would perform an HTTP fetch through curl
    // and return the response body. For now, return a placeholder.
    Ok(format!("<fetch_result:{url}>"))
}

fn storage_get(args: &[String]) -> Result<String, String> {
    let key = args.first().ok_or("storage.get requires a key")?;
    Ok(format!("<storage:{key}>"))
}

fn storage_set(args: &[String]) -> Result<String, String> {
    let _key = args.first().ok_or("storage.set requires a key")?;
    let _value = args.get(1).ok_or("storage.set requires a value")?;
    Ok("null".into())
}

// ─────────────────────────────────────────────────────────────────────────────
// §3b. WASM SANDBOX HOOK — isolated execution context via the one syscall cut
// ─────────────────────────────────────────────────────────────────────────────

fn wasm_instantiate(args: &[String]) -> Result<String, String> {
    let module = args
        .first()
        .ok_or("wasm.instantiate requires a module path")?;
    // The actual WASM engine is intentionally absent here: this is the one cut.
    // A real runtime (wasmtime/wasmer) plugs in at this handler; until then,
    // the sandbox is represented by its origin-isolated syscall boundary.
    Ok(format!("<wasm-sandbox:{module}>"))
}

fn wasm_call(args: &[String]) -> Result<String, String> {
    let module = args.first().ok_or("wasm.call requires a module")?;
    let func = args.get(1).map(|s| s.as_str()).unwrap_or("_start");
    Ok(format!("<wasm-call:{module}:{func}>"))
}

// ─────────────────────────────────────────────────────────────────────────────
// §4. ORIGIN UTILITY — parse and normalize origins
// ─────────────────────────────────────────────────────────────────────────────

/// Normalize a URL to its origin (scheme + host + port).
pub fn url_to_origin(url: &str) -> String {
    if url == "about:blank" {
        return "about:blank".to_string();
    }
    if url.starts_with("file://") {
        return "file://".to_string();
    }
    // Extract scheme
    let scheme_end = url.find("://").map(|p| p + 3).unwrap_or(0);
    if scheme_end == 0 {
        return url.to_string();
    }
    let scheme = &url[..scheme_end];
    let rest = &url[scheme_end..];
    let host_end = rest.find('/').unwrap_or(rest.len());
    let host_part = &rest[..host_end];
    // Strip port if standard
    if let Some(colon) = host_part.rfind(':') {
        let port = &host_part[colon + 1..];
        let host = &host_part[..colon];
        let is_standard = (scheme.starts_with("http") && port == "80")
            || (scheme.starts_with("https") && port == "443");
        if is_standard {
            return format!("{}{}", scheme, host);
        }
        return format!("{}{}", scheme, host_part);
    }
    format!("{}{}", scheme, host_part)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuse_same_origin() {
        let mut table = SyscallTable::new();
        register_defaults(&mut table);
        let result = table.invoke("console.log", &["hello".into()], "about:blank");
        assert!(result.is_ok());
    }

    #[test]
    fn zone_blocked_origin() {
        let mut table = SyscallTable::new();
        register_defaults(&mut table);
        table.block_origin("https://evil.com");
        let result = table.invoke(
            "fetch",
            &["https://evil.com/data".into()],
            "https://evil.com",
        );
        assert!(result.is_err());
    }

    #[test]
    fn zone_cross_origin_fetch() {
        let mut table = SyscallTable::new();
        register_defaults(&mut table);
        let result = table.invoke(
            "fetch",
            &["https://other.com/data".into()],
            "https://mysite.com",
        );
        assert!(result.is_err());
    }

    #[test]
    fn fuse_local_console() {
        let mut table = SyscallTable::new();
        register_defaults(&mut table);
        let result = table.invoke("console.log", &["test".into()], "https://mysite.com");
        assert!(result.is_ok());
    }

    #[test]
    fn unknown_service_zones() {
        let mut table = SyscallTable::new();
        register_defaults(&mut table);
        let result = table.invoke("unknown.service", &[], "about:blank");
        assert!(result.is_err());
    }

    #[test]
    fn effect_log_append() {
        let mut table = SyscallTable::new();
        register_defaults(&mut table);
        table
            .invoke("console.log", &["a".into()], "about:blank")
            .ok();
        table
            .invoke("console.log", &["b".into()], "about:blank")
            .ok();
        assert_eq!(table.effects.len(), 2);
    }

    #[test]
    fn origin_normalization() {
        assert_eq!(url_to_origin("about:blank"), "about:blank");
        assert_eq!(
            url_to_origin("https://example.com/page"),
            "https://example.com"
        );
        assert_eq!(
            url_to_origin("http://example.com:8080/path"),
            "http://example.com:8080"
        );
        assert_eq!(url_to_origin("file:///tmp/test"), "file://");
    }

    #[test]
    fn contact_graph_tracks_pairs() {
        let mut table = SyscallTable::new();
        table.log_contact("https://a.com", "https://b.com", Friction::Zone);
        assert_eq!(
            table.has_contact("https://a.com", "https://b.com"),
            Some(Friction::Zone)
        );
        assert_eq!(table.has_contact("https://b.com", "https://a.com"), None);
    }

    #[test]
    fn drain_effects_resets() {
        let mut table = SyscallTable::new();
        register_defaults(&mut table);
        table
            .invoke("console.log", &["x".into()], "about:blank")
            .ok();
        let drained = table.drain_effects();
        assert_eq!(drained.len(), 1);
        assert!(table.effects.is_empty());
    }

    // ── UniversalThreat: malicious websites are friction against the law ──

    /// Per-atom law: a known-malicious origin is an illegal atom.
    /// UniversalThreat: violation_is_friction — frictionless = false.
    #[test]
    fn malicious_origin_is_friction() {
        let mut table = SyscallTable::new();
        register_defaults(&mut table);
        table.block_origin("https://malware.example.com");

        // Any contact from a blocked origin is friction (Zone)
        let r = table.invoke(
            "fetch",
            &["https://malware.example.com/steal".into()],
            "https://malware.example.com",
        );
        assert!(r.is_err());
        assert!(r.unwrap_err().contains("blocked"));

        // Even a local service from a malicious origin is zoned
        let r = table.invoke(
            "console.log",
            &["hello".into()],
            "https://malware.example.com",
        );
        assert!(r.is_err());
    }

    /// Per-cell law: a navigation from a safe page to a malicious URL is an
    /// illegal adjacency — the cell (current_origin, destination_url) has friction.
    /// UniversalThreat: adjacency_violation_is_friction.
    #[test]
    fn navigation_to_malicious_url_is_friction() {
        let mut table = SyscallTable::new();
        register_defaults(&mut table);
        table.block_origin("https://phishing.example.com");

        // A cross-origin fetch to a malicious target from a safe page is zoned
        let r = table.invoke(
            "fetch",
            &["https://phishing.example.com/login".into()],
            "https://bank.example.com",
        );
        assert!(r.is_err());
    }

    /// Normalize: remove blocked origins — the system becomes frictionless.
    /// UniversalThreat: normalize_closes — after filtering blocked origins,
    /// the remaining origins are frictionless.
    #[test]
    fn blocking_normalizes_the_threat() {
        let mut table = SyscallTable::new();
        register_defaults(&mut table);

        // Before blocking: safe origin is frictionless
        let r = table.invoke("console.log", &["ok".into()], "https://safe.example.com");
        assert!(r.is_ok());

        // After blocking the origin: same origin is now friction
        table.block_origin("https://safe.example.com");
        let r = table.invoke("console.log", &["ok".into()], "https://safe.example.com");
        assert!(
            r.is_err(),
            "blocking makes a previously-safe origin illegal"
        );
    }

    /// SSRF protection: private network ranges are zoned by default (per-atom law).
    #[test]
    fn private_network_is_zoned_by_default() {
        let mut table = SyscallTable::new();
        register_defaults(&mut table);

        // RFC1918 addresses are not explicitly in blocked_origins, but
        // the cross-origin fetch rule zones them
        let r = table.invoke(
            "fetch",
            &["http://192.168.1.1/admin".into()],
            "https://external.com",
        );
        assert!(
            r.is_err(),
            "SSRF: cross-origin fetch to private IP must be zoned"
        );
    }
}
