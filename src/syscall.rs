//! webfold syscall — inter-substrate boundary and mediation layer.
//!
//! Mediates interactions between execution contexts — tabs, origins, script↔DOM,
//! and script↔network. Probes contacts to allow valid same-origin flows
//! or enforce isolation across security boundaries.
//!
//! Data structures:
//!   Presence set / HashSet     = blocked origins (presence-based security filter)
//!   Key-value map / Table      = service name → handler dispatch
//!   Append-only log            = syscall effect trace
//!   Contact graph              = inter-origin communication tracking

// ─────────────────────────────────────────────────────────────────────────────
// §1. SECURITY PROBE RESULT
// ─────────────────────────────────────────────────────────────────────────────

/// The result of an origin security check between caller and target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Friction {
    /// Contact is admitted (same origin, permitted access).
    Fuse,
    /// Contact is restricted or blocked (cross-origin violation, untrusted source).
    Zone,
}

/// A syscall effect — emitted when a boundary call crosses execution contexts.
/// The effect trace is an append-only log of cross-boundary calls in a session.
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

/// A syscall handler: receives the calling origin and the args from a substrate, and returns a
/// result. The handler signature mirrors `invoke(sc, args) → result`, plus the origin it is
/// being invoked for — a handler that mints or reuses per-origin state (`wasm.instantiate` /
/// `wasm.call`) cannot enforce origin ownership without it.
pub type SyscallHandler = fn(args: &[String], origin: &str) -> Result<String, String>;

/// The syscall dispatch table: service name → handler function.
pub struct SyscallTable {
    handlers: apeiron::map::hashtrinity::Table<String, SyscallHandler>,
    /// Log of all effects (append-only log)
    pub effects: Vec<SyscallEffect>,
    /// Blocked origins presence set
    pub blocked_origins: apeiron::map::hashtrinity::Table<String, bool>,
    /// Contact pairs (origin, target) → security status
    pub contact_graph: apeiron::map::hashtrinity::Table<(String, String), Friction>,
}

impl SyscallTable {
    pub fn new() -> Self {
        Self {
            handlers: apeiron::map::hashtrinity::Table::new(),
            effects: Vec::new(),
            blocked_origins: apeiron::map::hashtrinity::Table::new(),
            contact_graph: apeiron::map::hashtrinity::Table::new(),
        }
    }

    /// Register a handler for a service name.
    pub fn register(&mut self, name: &str, handler: SyscallHandler) {
        self.handlers.put(name.to_string(), handler);
    }

    /// Invoke a syscall. Mediates cross-boundary calls.
    ///
    /// 1. Resolve the service handler via table lookup
    /// 2. Probe origin permissions and CORS rules
    /// 3. If permitted (Fuse): dispatch to handler
    /// 4. If blocked (Zone): log and return error
    /// 5. Record the effect in the append-only log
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

        let result = handler(args, origin)?;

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
        // Blocked origin check: blocked origin → always Zone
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

    /// Block an origin (presence set — once blocked, stays blocked).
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

    /// Check if a contact pair has been recorded in the contact graph.
    pub fn has_contact(&self, from: &str, to: &str) -> Option<Friction> {
        self.contact_graph
            .get(&(from.to_string(), to.to_string()))
            .copied()
    }

    /// Drain the effect log (collect and reset).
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

fn console_log(args: &[String], _origin: &str) -> Result<String, String> {
    eprintln!("[webfold:log] {}", args.join(" "));
    Ok("undefined".into())
}

fn console_warn(args: &[String], _origin: &str) -> Result<String, String> {
    eprintln!("[webfold:warn] {}", args.join(" "));
    Ok("undefined".into())
}

fn console_error(args: &[String], _origin: &str) -> Result<String, String> {
    eprintln!("[webfold:error] {}", args.join(" "));
    Ok("undefined".into())
}

fn sys_fetch(args: &[String], _origin: &str) -> Result<String, String> {
    let url = args.first().ok_or("fetch requires a URL")?;
    // In a full implementation, this would perform an HTTP fetch through curl
    // and return the response body. For now, return a placeholder.
    Ok(format!("<fetch_result:{url}>"))
}

fn storage_get(args: &[String], _origin: &str) -> Result<String, String> {
    let key = args.first().ok_or("storage.get requires a key")?;
    Ok(format!("<storage:{key}>"))
}

fn storage_set(args: &[String], _origin: &str) -> Result<String, String> {
    let _key = args.first().ok_or("storage.set requires a key")?;
    let _value = args.get(1).ok_or("storage.set requires a value")?;
    Ok("null".into())
}

// ─────────────────────────────────────────────────────────────────────────────
// §3b. WASM SANDBOX HOOK — isolated execution context via the one syscall cut
//
// `crate::wasm` is a real, hand-rolled WASM interpreter (`Module::parse` +
// `Instance::instantiate`/`.call`) — it was sitting unused here, with these two
// handlers still returning `<wasm-sandbox:...>`/`<wasm-call:...>` placeholder
// strings regardless of what module or function was named. That's the gap this
// closes: `wasm.instantiate`/`wasm.call` now actually parse and execute real
// WASM bytecode instead of describing a sandbox that was never wired to one.
//
// Module bytes travel through this syscall's `&[String]` args as hex — the
// syscall table is string-typed everywhere else (console/storage/fetch above),
// and WASM bytecode isn't valid UTF-8 in general, so it can't go through as a
// plain string; hex avoids pulling in a base64 crate for one call site (this
// module's own "zero new external dependencies" principle, see
// docs/EXTRACTION-PIPELINE.md §6). Instances are kept in a process-lifetime
// registry keyed by a minted handle, mirroring the handle pattern the rest of
// this codebase already uses for staleness-checked cross-call references.
//
// What this does NOT close: nothing on the `engine.rs`/`lift.rs` side yet
// hex-encodes a real fetched WASM binary and calls `wasm.instantiate` with it
// — `Engine::wasm_sandbox` still takes a bare `&str` "module" identifier, not
// bytes. That's a separate, unverified change (it touches how `fetch()` +
// `WebAssembly.instantiate()` compose in the JS engine) and isn't done here.
// This closes the half that was a guaranteed no-op regardless of what fed it.
// ─────────────────────────────────────────────────────────────────────────────

/// A WASM instance plus the origin that created it. The handle is only a capability for the
/// origin that minted it: without the owner recorded here, any origin in the process could
/// call any instance by handle.
struct OwnedInstance {
    origin: String,
    instance: crate::wasm::Instance,
}

fn wasm_instances() -> &'static std::sync::Mutex<std::collections::HashMap<String, OwnedInstance>> {
    static REGISTRY: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, OwnedInstance>>,
    > = std::sync::OnceLock::new();
    REGISTRY.get_or_init(|| std::sync::Mutex::new(std::collections::HashMap::new()))
}

fn next_wasm_handle() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("wasm_inst_{n}")
}

fn hex_decode(s: &str) -> Result<Vec<u8>, String> {
    let s = s.trim();
    if s.len() % 2 != 0 {
        return Err("hex module bytes: odd length".to_string());
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(|e| format!("hex module bytes: {e}")))
        .collect()
}

/// `"i32:5"` / `"i64:-1"` / `"f32:1.5"` / `"f64:2.25"` — the same shape `wasm_value_to_string`
/// produces, so a `wasm.call` result can round-trip back in as a later call's argument.
fn parse_wasm_value(s: &str) -> Result<crate::wasm::WasmValue, String> {
    let (kind, val) = s
        .split_once(':')
        .ok_or_else(|| format!("bad wasm value {s:?}: expected \"type:value\""))?;
    match kind {
        "i32" => val
            .parse()
            .map(crate::wasm::WasmValue::I32)
            .map_err(|e| e.to_string()),
        "i64" => val
            .parse()
            .map(crate::wasm::WasmValue::I64)
            .map_err(|e| e.to_string()),
        "f32" => val
            .parse()
            .map(crate::wasm::WasmValue::F32)
            .map_err(|e| e.to_string()),
        "f64" => val
            .parse()
            .map(crate::wasm::WasmValue::F64)
            .map_err(|e| e.to_string()),
        other => Err(format!("bad wasm value type {other:?}")),
    }
}

fn wasm_value_to_string(v: crate::wasm::WasmValue) -> String {
    match v {
        crate::wasm::WasmValue::I32(n) => format!("i32:{n}"),
        crate::wasm::WasmValue::I64(n) => format!("i64:{n}"),
        crate::wasm::WasmValue::F32(n) => format!("f32:{n}"),
        crate::wasm::WasmValue::F64(n) => format!("f64:{n}"),
    }
}

/// `args[0]` = hex-encoded WASM module bytes. Parses and instantiates the module (no host
/// imports resolved yet — a module that declares imports still instantiates, per `Instance::
/// instantiate`'s own contract, but a CALL into one fails at call time, not here) and returns
/// an opaque handle for `wasm_call` to address it by.
fn wasm_instantiate(args: &[String], origin: &str) -> Result<String, String> {
    let hex = args
        .first()
        .ok_or("wasm.instantiate requires module bytes (hex-encoded)")?;
    let bytes = hex_decode(hex)?;
    let module = crate::wasm::Module::parse(&bytes)?;
    let instance = crate::wasm::Instance::instantiate(module, std::collections::HashMap::new())?;
    let handle = next_wasm_handle();
    wasm_instances().lock().unwrap().insert(
        handle.clone(),
        OwnedInstance {
            // Normalized, for the same reason as the caller's side: the recorded owner is an
            // origin, not a URL spelling.
            origin: url_to_origin(origin),
            instance,
        },
    );
    Ok(handle)
}

/// `args[0]` = instance handle from `wasm.instantiate`, `args[1]` = exported function name
/// (default `_start`), `args[2..]` = `"type:value"`-encoded arguments. Returns the call's
/// results in the same `"type:value"` shape, comma-joined (empty string for a no-return call).
fn wasm_call(args: &[String], origin: &str) -> Result<String, String> {
    let handle = args
        .first()
        .ok_or("wasm.call requires an instance handle")?;
    let func = args.get(1).map(String::as_str).unwrap_or("_start");
    let call_args = args[2.min(args.len())..]
        .iter()
        .map(|s| parse_wasm_value(s))
        .collect::<Result<Vec<_>, _>>()?;

    let mut instances = wasm_instances().lock().unwrap();
    let owned = instances
        .get_mut(handle)
        .ok_or_else(|| format!("unknown wasm instance: {handle}"))?;
    // The handle is a capability scoped to the origin that minted it. Comparing the recorded
    // owner against the invoking origin is what stops a page at b.test from driving an
    // instance a.test instantiated; without it the registry is process-global and any origin
    // that learns a handle name can call it.
    //
    // Both sides are normalized first: `invoke`'s origin argument is a page URL at some call
    // sites and a bare origin at others, so comparing the raw strings would refuse the same
    // origin written two ways ("https://site.test/" vs "https://site.test"). Ownership is a
    // property of the origin, not of its spelling.
    let caller_origin = url_to_origin(origin);
    if owned.origin != caller_origin {
        return Err(format!(
            "wasm instance {handle} belongs to origin {}, not {caller_origin}",
            owned.origin
        ));
    }
    let results = owned.instance.call(func, &call_args)?;
    Ok(results
        .into_iter()
        .map(wasm_value_to_string)
        .collect::<Vec<_>>()
        .join(","))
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
    // Split the scheme from the authority. The scheme is compared WITHOUT its `://` delimiter:
    // the previous slice kept the delimiter, so the default-port test below compared a
    // `scheme` that still ended in `://` and never matched.
    let sep = url.find("://").unwrap_or(0);
    if sep == 0 {
        return url.to_string();
    }
    let scheme = &url[..sep];
    let rest = &url[sep + 3..];
    // Authority ends at the first `/`, `?` or `#` — a query or fragment before any path
    // (`https://host?x=1`) otherwise leaked into the host and the port test.
    let host_end = rest
        .find(|c| c == '/' || c == '?' || c == '#')
        .unwrap_or(rest.len());
    let mut host_part = &rest[..host_end];
    // Userinfo is not part of an origin (RFC 6454 §2.2): `https://u:p@host` and `https://host`
    // are one origin, and carrying credentials into the origin key splits one origin in two.
    if let Some(at) = host_part.rfind('@') {
        host_part = &host_part[at + 1..];
    }
    // Strip a default port. Exact scheme match, not `starts_with`: "https".starts_with("http")
    // is true, so a prefix test folded `https://host:80` into `https://host`, erasing a
    // non-default port and letting the page's origin alias a different host's origin. The
    // default is 80 for http and 443 for https, and neither is default for the other scheme.
    // The colon is searched only outside a bracketed IPv6 literal, whose colons are part of the
    // host (`[::1]:443` is host `[::1]`, not host `[:` with port `1]:443`).
    let port_sep = match host_part.rfind(']') {
        Some(close) => host_part[close + 1..].find(':').map(|i| close + 1 + i),
        None => host_part.rfind(':'),
    };
    if let Some(colon) = port_sep {
        let port = &host_part[colon + 1..];
        let host = &host_part[..colon];
        let is_standard =
            (scheme == "http" && port == "80") || (scheme == "https" && port == "443");
        if is_standard {
            return format!("{scheme}://{host}");
        }
        return format!("{scheme}://{host_part}");
    }
    format!("{scheme}://{host_part}")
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

    /// RT-26: the default-port test compared a `scheme` slice that still carried its `://`
    /// delimiter, so it never matched, and the prefix form `"https".starts_with("http")` was
    /// true — either way a non-default port was erased and the page's origin aliased another
    /// host's origin. Every scheme/port pair is pinned here, including the two that were wrong.
    #[test]
    fn default_port_is_stripped_only_for_its_own_scheme() {
        // 443 is default for https and must go; 80 is NOT, and must stay.
        assert_eq!(
            url_to_origin("https://site.test:443/x"),
            "https://site.test"
        );
        assert_eq!(
            url_to_origin("https://site.test:80/x"),
            "https://site.test:80"
        );
        // 80 is default for http and must go; 443 is NOT, and must stay.
        assert_eq!(url_to_origin("http://site.test:80/x"), "http://site.test");
        assert_eq!(
            url_to_origin("http://site.test:443/x"),
            "http://site.test:443"
        );
        // A non-default port on either scheme survives.
        assert_eq!(
            url_to_origin("https://site.test:8443/x?q=1#f"),
            "https://site.test:8443"
        );
    }

    /// RT-26: the authority ends at the first `/`, `?` or `#`, and userinfo is not part of an
    /// origin (RFC 6454 §2.2) — `https://u:p@host` and `https://host` are ONE origin, so
    /// keeping credentials in the key split one origin into two.
    #[test]
    fn origin_drops_userinfo_and_query_and_keeps_ipv6_brackets() {
        assert_eq!(
            url_to_origin("https://user:pw@site.test:8080/x"),
            "https://site.test:8080"
        );
        assert_eq!(
            url_to_origin("https://user@site.test:443/x"),
            "https://site.test"
        );
        // No path: a query directly after the host is not part of the authority.
        assert_eq!(url_to_origin("https://site.test?x=1"), "https://site.test");
        // IPv6 literal: the colons inside `[...]` are the host's, not a port separator.
        assert_eq!(url_to_origin("https://[::1]:8080/x"), "https://[::1]:8080");
        assert_eq!(url_to_origin("https://[::1]:443/x"), "https://[::1]");
        assert_eq!(url_to_origin("https://[::1]/x"), "https://[::1]");
    }

    /// RT-26 through the real caller, not the helper in isolation: `Engine::new_page` keys the
    /// page and its `System` by this origin, and `location.origin` reads it back. Two URLs that
    /// must be distinct origins have to stay distinct through that path.
    #[cfg(feature = "native")]
    #[test]
    fn engine_page_origin_keeps_non_default_port_distinct() {
        use crate::engine::Engine;
        let mut engine = Engine::new();
        let a = engine.new_page("https://site.test:80/x");
        let b = engine.new_page("https://site.test/x");
        let origin_a = format!("{:?}", engine.evaluate(a, "location.origin"));
        let origin_b = format!("{:?}", engine.evaluate(b, "location.origin"));
        assert_eq!(
            origin_a, "Ok(Str(\"https://site.test:80\"))",
            "got {origin_a}"
        );
        assert_eq!(origin_b, "Ok(Str(\"https://site.test\"))", "got {origin_b}");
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

    // ── wasm.instantiate / wasm.call: real execution, not the old placeholder strings ──

    fn leb_u32_test(mut v: u32, out: &mut Vec<u8>) {
        loop {
            let byte = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                out.push(byte);
                break;
            }
            out.push(byte | 0x80);
        }
    }

    fn section_test(id: u8, content: Vec<u8>) -> Vec<u8> {
        let mut out = vec![id];
        leb_u32_test(content.len() as u32, &mut out);
        out.extend(content);
        out
    }

    /// A minimal valid module: `(func (param i32 i32) (result i32) local.get 0; local.get 1;
    /// i32.add)`, exported as `"add"` — the same construction `wasm.rs`'s own `one_func_module`
    /// test helper uses, inlined here rather than exported from that module's `#[cfg(test)]`
    /// scope just for this one cross-module test.
    fn add_module_hex() -> String {
        const I32: u8 = 0x7F;
        let mut module = b"\0asm\x01\x00\x00\x00".to_vec();
        // 1 type: (func (param i32 i32) (result i32)) — 0x60 tag, 2 params, 1 result.
        module.extend(section_test(1, vec![1u8, 0x60, 2, I32, I32, 1, I32]));
        module.extend(section_test(3, vec![1, 0]));
        module.extend(section_test(7, {
            let mut c = vec![1u8];
            let name = "add";
            leb_u32_test(name.len() as u32, &mut c);
            c.extend_from_slice(name.as_bytes());
            c.push(0x00); // func export kind
            leb_u32_test(0, &mut c);
            c
        }));
        module.extend(section_test(10, {
            let code = [0x20u8, 0x00, 0x20, 0x01, 0x6A, 0x0B]; // local.get 0; local.get 1; i32.add
            let mut body = vec![0u8]; // 0 local-decl groups
            body.extend_from_slice(&code);
            let mut c = vec![1u8];
            leb_u32_test(body.len() as u32, &mut c);
            c.extend(body);
            c
        }));
        module
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    }

    #[test]
    fn wasm_instantiate_then_call_executes_real_bytecode() {
        let mut table = SyscallTable::new();
        register_defaults(&mut table);

        let handle = table
            .invoke("wasm.instantiate", &[add_module_hex()], "about:blank")
            .expect("instantiate succeeds on a well-formed module");
        assert!(handle.starts_with("wasm_inst_"), "got {handle:?}");

        let result = table
            .invoke(
                "wasm.call",
                &[handle, "add".into(), "i32:17".into(), "i32:25".into()],
                "about:blank",
            )
            .expect("call succeeds");
        assert_eq!(
            result, "i32:42",
            "17 + 25 must actually execute, not echo a placeholder"
        );
    }

    #[test]
    fn wasm_call_on_unknown_handle_is_an_error_not_a_placeholder_string() {
        let mut table = SyscallTable::new();
        register_defaults(&mut table);
        let result = table.invoke(
            "wasm.call",
            &["wasm_inst_999".into(), "add".into()],
            "about:blank",
        );
        assert!(
            result.is_err(),
            "an unregistered handle must fail, not silently format a string"
        );
    }

    #[test]
    fn wasm_instantiate_rejects_malformed_hex() {
        let mut table = SyscallTable::new();
        register_defaults(&mut table);
        let result = table.invoke("wasm.instantiate", &["not hex".into()], "about:blank");
        assert!(result.is_err());
    }

    /// RT-05: the handle registry is process-global, and before this fix it recorded no owner,
    /// so a page at one origin could drive an instance another origin had instantiated. Same
    /// origin still works — the check is ownership, not a ban on calling.
    #[test]
    fn wasm_handle_is_owned_by_its_instantiating_origin() {
        let mut table = SyscallTable::new();
        register_defaults(&mut table);
        let origin = "https://owner.test/";
        let handle = table
            .invoke("wasm.instantiate", &[add_module_hex()], origin)
            .expect("instantiate at owner.test");

        let same_origin = table.invoke(
            "wasm.call",
            &[
                handle.clone(),
                "add".into(),
                "i32:17".into(),
                "i32:25".into(),
            ],
            origin,
        );
        assert_eq!(
            same_origin.as_deref(),
            Ok("i32:42"),
            "the owning origin must still be able to call its own instance"
        );

        let other_origin = table.invoke(
            "wasm.call",
            &[handle, "add".into(), "i32:1".into(), "i32:1".into()],
            "https://attacker.test/",
        );
        assert!(
            other_origin.is_err(),
            "a handle from owner.test must not be callable from attacker.test, got {other_origin:?}"
        );
    }

    /// RT-05 through the real caller: `Engine::wasm_sandbox` mints the handle under the page's
    /// own origin, and the call is a second `invoke` under a different page's origin. The API in
    /// isolation would pass; the engine path is where the handle leaks.
    #[cfg(feature = "native")]
    #[test]
    fn engine_wasm_handle_does_not_cross_origins() {
        use crate::engine::Engine;
        let mut engine = Engine::new();
        let a = engine.new_page("https://a.test/");
        let handle = engine
            .wasm_sandbox(a, &add_module_hex())
            .expect("instantiate at a.test");

        let crossed = engine.syscalls.invoke(
            "wasm.call",
            &[handle, "add".into(), "i32:3".into(), "i32:4".into()],
            "https://b.test/",
        );
        assert!(
            crossed.is_err(),
            "an instance created at a.test must not be drivable from b.test, got {crossed:?}"
        );
    }
}
