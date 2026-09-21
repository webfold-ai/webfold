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

fn wasm_instances() -> &'static std::sync::Mutex<std::collections::HashMap<String, crate::wasm::Instance>> {
    static REGISTRY: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, crate::wasm::Instance>>> =
        std::sync::OnceLock::new();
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
    let (kind, val) = s.split_once(':').ok_or_else(|| format!("bad wasm value {s:?}: expected \"type:value\""))?;
    match kind {
        "i32" => val.parse().map(crate::wasm::WasmValue::I32).map_err(|e| e.to_string()),
        "i64" => val.parse().map(crate::wasm::WasmValue::I64).map_err(|e| e.to_string()),
        "f32" => val.parse().map(crate::wasm::WasmValue::F32).map_err(|e| e.to_string()),
        "f64" => val.parse().map(crate::wasm::WasmValue::F64).map_err(|e| e.to_string()),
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
fn wasm_instantiate(args: &[String]) -> Result<String, String> {
    let hex = args.first().ok_or("wasm.instantiate requires module bytes (hex-encoded)")?;
    let bytes = hex_decode(hex)?;
    let module = crate::wasm::Module::parse(&bytes)?;
    let instance = crate::wasm::Instance::instantiate(module, std::collections::HashMap::new())?;
    let handle = next_wasm_handle();
    wasm_instances().lock().unwrap().insert(handle.clone(), instance);
    Ok(handle)
}

/// `args[0]` = instance handle from `wasm.instantiate`, `args[1]` = exported function name
/// (default `_start`), `args[2..]` = `"type:value"`-encoded arguments. Returns the call's
/// results in the same `"type:value"` shape, comma-joined (empty string for a no-return call).
fn wasm_call(args: &[String]) -> Result<String, String> {
    let handle = args.first().ok_or("wasm.call requires an instance handle")?;
    let func = args.get(1).map(String::as_str).unwrap_or("_start");
    let call_args = args[2.min(args.len())..]
        .iter()
        .map(|s| parse_wasm_value(s))
        .collect::<Result<Vec<_>, _>>()?;

    let mut instances = wasm_instances().lock().unwrap();
    let instance = instances
        .get_mut(handle)
        .ok_or_else(|| format!("unknown wasm instance: {handle}"))?;
    let results = instance.call(func, &call_args)?;
    Ok(results.into_iter().map(wasm_value_to_string).collect::<Vec<_>>().join(","))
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
        module.iter().map(|b| format!("{b:02x}")).collect::<String>()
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
        assert_eq!(result, "i32:42", "17 + 25 must actually execute, not echo a placeholder");
    }

    #[test]
    fn wasm_call_on_unknown_handle_is_an_error_not_a_placeholder_string() {
        let mut table = SyscallTable::new();
        register_defaults(&mut table);
        let result = table.invoke("wasm.call", &["wasm_inst_999".into(), "add".into()], "about:blank");
        assert!(result.is_err(), "an unregistered handle must fail, not silently format a string");
    }

    #[test]
    fn wasm_instantiate_rejects_malformed_hex() {
        let mut table = SyscallTable::new();
        register_defaults(&mut table);
        let result = table.invoke("wasm.instantiate", &["not hex".into()], "about:blank");
        assert!(result.is_err());
    }
}
