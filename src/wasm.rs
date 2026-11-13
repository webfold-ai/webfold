//! wasm — a real WebAssembly (MVP/1.0 core spec) binary decoder + stack-machine interpreter,
//! hand-rolled (no `wasmtime`/`wasmer` dependency — matching this crate's stance everywhere
//! else: bedrock hand-rolls its own HTTP client/server, engine.rs hand-rolls JS execution
//! instead of embedding V8). This is the real implementation behind the `wasm.instantiate` /
//! `wasm.call` syscall cut in syscall.rs, which previously returned placeholder strings, and
//! behind `lift_wasm` in lift.rs, which previously returned `Term::I` (a no-op) for any input.
//!
//! **Scope, stated honestly.** Covered: i32/i64/f32/f64 arithmetic, comparison, and conversion;
//! linear memory (all load/store width+signedness variants); globals; structured control flow
//! (block/loop/if/else/br/br_if/br_table); direct and indirect calls; a single memory and a
//! single funcref table. NOT covered: SIMD (v128), threads/atomics, reference types beyond
//! funcref, exception handling, tail calls, multi-memory, and multi-value block types (a block
//! whose type is a full function signature rather than 0-or-1 results) — these fail at decode
//! or execute time with a clear message, never silently.
//!
//! **Why this exists.** Cloudflare Turnstile's challenge computation is WASM-based; without
//! real WASM execution there is no way to produce a valid response token, regardless of how
//! good the fingerprint/stealth layer is (see stealth.rs) — those are two different problems.
//! This closes the execution half. It does not, by itself, mean a live Turnstile deployment is
//! solved — that also needs the JS-level `WebAssembly.*` call surface wired into lift.rs's
//! parser (not done yet) and a real `fetch()` (syscall.rs's `sys_fetch` is still a placeholder
//! too). Tracked as the next increment, not claimed here.

use crate::substrate::Memory;
// LOOP-EXEMPT: host import resolution needs `get_mut` to call the stored `FnMut` callback by
// mutable reference each time WASM invokes an import — `apeiron::map::hashtrinity::Table` has no `get_mut`
// (see fold/AGENTS.md's own note that this is the sanctioned raw-map case, mirroring
// `headless::Browser`'s `pages`/`contexts` fields and `flaresolverr::SessionStore`).
use std::collections::HashMap; // LOOP-EXEMPT: see the doc comment above
use std::sync::Arc;

const PAGE_SIZE: usize = 65536;

/// Host ceiling on linear memory, in pages: 256 pages = 16 MiB. Applied at instantiate (to the
/// module's declared `min`) and at every `memory.grow`, so a module that declares no maximum
/// still cannot grow without bound. A module declaring more is rejected rather than truncated.
const MAX_MEMORY_PAGES: u32 = 256;

/// Host ceiling on the funcref table, in elements. A module declaring more is rejected at
/// instantiate: `vec![None; n]` with an attacker-chosen `n` would otherwise abort the process.
pub const MAX_TABLE_ELEMENTS: u32 = 10_000_000;

/// Host ceiling on locals per function, params excluded. The local-declaration groups carry
/// a u32 count each, so without this a few bytes could demand billions of locals.
pub const MAX_LOCALS: u64 = 50_000;

/// Default instruction budget for one exported call (and for `start` during instantiate).
/// One step is one decoded instruction. Calls from wasm to host functions to wasm share it.
pub const DEFAULT_MAX_STEPS: u64 = 500_000_000;

/// Maximum nesting of wasm calls (direct, indirect, and the start function). Exceeding it is
/// a `Depth` error, never a native stack overflow.
///
/// Measured in a debug build (`cargo test`): one wasm call level costs about 12.5 KB of native
/// stack (the interpreter's `run` frame dominates). A 2 MiB thread overflowed (SIGABRT) at 200
/// levels, and 1000 levels also overflowed; 150 levels fit with about 10% to spare. The cap is
/// 100 levels (about 1.25 MB, roughly 60% of 2 MiB). Release builds use smaller frames, so
/// re-measure before raising it. Checked by
/// `deep_recursion_stops_at_the_depth_cap_on_a_small_stack`.
pub const MAX_CALL_DEPTH: u32 = 100;

/// Typed failure of the interpreter. The variant tells the caller which contract was broken,
/// so a JS layer can map it to CompileError / LinkError / RuntimeError. `Display` prints the
/// inner text unchanged, so the existing `String` error messages stay byte-identical.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WasmError {
    /// Bytes that are not a valid module, or use a feature this interpreter does not decode.
    Malformed(String),
    /// Imports or exports that do not resolve.
    Link(String),
    /// A runtime trap: unreachable, divide by zero, out-of-bounds access, bad conversion.
    Trap(String),
    /// The instruction budget ran out.
    Budget,
    /// The call-depth cap was exceeded.
    Depth,
    /// A declared size exceeds a host ceiling.
    Limit(String),
    /// A host (import) function returned an error.
    Host(String),
}

impl std::fmt::Display for WasmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WasmError::Malformed(s)
            | WasmError::Link(s)
            | WasmError::Trap(s)
            | WasmError::Limit(s)
            | WasmError::Host(s) => f.write_str(s),
            WasmError::Budget => f.write_str("instruction budget exceeded"),
            WasmError::Depth => f.write_str("call depth limit exceeded"),
        }
    }
}

impl From<WasmError> for String {
    fn from(e: WasmError) -> String {
        e.to_string()
    }
}

/// Decode-side conversions. Anything built from a plain string while decoding is malformed
/// input. The execution side builds `WasmError::Trap` explicitly at each site in `Exec`.
impl From<&str> for WasmError {
    fn from(s: &str) -> Self {
        WasmError::Malformed(s.to_string())
    }
}

impl From<String> for WasmError {
    fn from(s: String) -> Self {
        WasmError::Malformed(s)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §1. VALUES + TYPES
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WasmValue {
    I32(i32),
    I64(i64),
    F32(f32),
    F64(f64),
}

impl WasmValue {
    fn as_i32(self) -> Result<i32, WasmError> {
        match self {
            WasmValue::I32(v) => Ok(v),
            _ => Err(WasmError::Trap("expected i32 on stack".into())),
        }
    }
    fn as_i64(self) -> Result<i64, WasmError> {
        match self {
            WasmValue::I64(v) => Ok(v),
            _ => Err(WasmError::Trap("expected i64 on stack".into())),
        }
    }
    fn as_f32(self) -> Result<f32, WasmError> {
        match self {
            WasmValue::F32(v) => Ok(v),
            _ => Err(WasmError::Trap("expected f32 on stack".into())),
        }
    }
    fn as_f64(self) -> Result<f64, WasmError> {
        match self {
            WasmValue::F64(v) => Ok(v),
            _ => Err(WasmError::Trap("expected f64 on stack".into())),
        }
    }
    fn default_for(t: ValType) -> Self {
        match t {
            ValType::I32 => WasmValue::I32(0),
            ValType::I64 => WasmValue::I64(0),
            ValType::F32 => WasmValue::F32(0.0),
            ValType::F64 => WasmValue::F64(0.0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ValType {
    I32,
    I64,
    F32,
    F64,
}

impl ValType {
    fn from_byte(b: u8) -> Result<Self, WasmError> {
        match b {
            0x7F => Ok(ValType::I32),
            0x7E => Ok(ValType::I64),
            0x7D => Ok(ValType::F32),
            0x7C => Ok(ValType::F64),
            other => Err(format!("unsupported value type byte 0x{other:02x} (funcref/externref/v128 are not supported)").into()),
        }
    }
}

#[derive(Debug, Clone)]
struct FuncType {
    params: Vec<ValType>,
    results: Vec<ValType>,
}

// ─────────────────────────────────────────────────────────────────────────────
// §2. BYTE READER — LEB128 + the fixed-width forms the format also uses
// ─────────────────────────────────────────────────────────────────────────────

struct Reader<'a> {
    b: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(b: &'a [u8]) -> Self {
        Self { b, pos: 0 }
    }
    fn eof(&self) -> bool {
        self.pos >= self.b.len()
    }
    /// A count read from the module, validated before it sizes an allocation. Every entry a
    /// count introduces occupies at least one byte, so a count larger than the bytes left in
    /// the section is malformed. Capping the pre-allocation by it keeps a 5-byte input from
    /// reserving gigabytes.
    fn bounded_count(&self, n: u32) -> Result<usize, WasmError> {
        let left = self.b.len().saturating_sub(self.pos);
        if n as usize > left {
            return Err(WasmError::Malformed(format!(
                "count {n} exceeds the {left} byte(s) left in its section"
            )));
        }
        Ok(n as usize)
    }
    fn u8(&mut self) -> Result<u8, WasmError> {
        let v = *self.b.get(self.pos).ok_or("unexpected end of input")?;
        self.pos += 1;
        Ok(v)
    }
    fn bytes(&mut self, n: usize) -> Result<&'a [u8], WasmError> {
        let end = self.pos.checked_add(n).ok_or("length overflow")?;
        let s = self.b.get(self.pos..end).ok_or("unexpected end of input")?;
        self.pos = end;
        Ok(s)
    }
    fn leb_u32(&mut self) -> Result<u32, WasmError> {
        let mut result: u32 = 0;
        let mut shift = 0u32;
        loop {
            let byte = self.u8()?;
            if shift < 32 {
                result |= ((byte & 0x7f) as u32) << shift;
            }
            shift += 7;
            if byte & 0x80 == 0 {
                return Ok(result);
            }
            if shift >= 35 {
                return Err("LEB128 u32 too long".into());
            }
        }
    }
    fn leb_i32(&mut self) -> Result<i32, WasmError> {
        let mut result: i64 = 0;
        let mut shift = 0u32;
        loop {
            let byte = self.u8()?;
            result |= ((byte & 0x7f) as i64) << shift;
            shift += 7;
            if byte & 0x80 == 0 {
                if shift < 64 && (byte & 0x40) != 0 {
                    result |= -1i64 << shift;
                }
                return Ok(result as i32);
            }
            if shift >= 35 {
                return Err("LEB128 i32 too long".into());
            }
        }
    }
    fn leb_i64(&mut self) -> Result<i64, WasmError> {
        let mut result: i64 = 0;
        let mut shift = 0u32;
        loop {
            let byte = self.u8()?;
            if shift < 64 {
                result |= ((byte & 0x7f) as i64) << shift;
            }
            shift += 7;
            if byte & 0x80 == 0 {
                if shift < 64 && (byte & 0x40) != 0 {
                    result |= -1i64 << shift;
                }
                return Ok(result);
            }
            if shift >= 70 {
                return Err("LEB128 i64 too long".into());
            }
        }
    }
    fn f32(&mut self) -> Result<f32, WasmError> {
        let b = self.bytes(4)?;
        Ok(f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn f64(&mut self) -> Result<f64, WasmError> {
        let b = self.bytes(8)?;
        Ok(f64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }
    fn name(&mut self) -> Result<String, WasmError> {
        let n = self.leb_u32()? as usize;
        let b = self.bytes(n)?;
        String::from_utf8(b.to_vec())
            .map_err(|e| WasmError::Malformed(format!("invalid UTF-8 name: {e}")))
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §3. MODULE — the decoded, static shape of a WASM binary
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
enum ImportKind {
    Func(u32), // type index
}

#[derive(Debug, Clone)]
struct ImportEntry {
    module: String,
    name: String,
    kind: ImportKind,
}

#[derive(Debug, Clone)]
struct FuncBody {
    locals: Vec<ValType>, // param types are NOT included; only additional declared locals
    code: Vec<u8>, // raw instruction bytes, from just after locals decl to (excl.) final `end`
    jumps: apeiron::map::hashtrinity::Table<usize, JumpTarget>, // block/loop/if opcode offset -> matching end/else
}

#[derive(Debug, Clone, Copy)]
struct JumpTarget {
    end: usize,
    else_: Option<usize>,
}

#[derive(Debug, Clone)]
struct GlobalDef {
    // Kept for the type it documents even though nothing reads it yet — global.set doesn't
    // type-check against it (this interpreter trusts well-formed input the way the rest of the
    // decode path does; a real validator would check writes against this).
    #[allow(dead_code)]
    ty: ValType,
    #[allow(dead_code)]
    mutable: bool,
    init: WasmValue,
}

#[derive(Debug, Clone)]
enum ExportDesc {
    Func(u32),
    Memory,
    Table,
    Global(u32),
}

#[derive(Debug, Clone)]
struct ElementSegment {
    offset: i32,
    func_indices: Vec<u32>,
}

#[derive(Debug, Clone)]
struct DataSegment {
    offset: i32,
    bytes: Vec<u8>,
}

pub struct Module {
    types: Vec<FuncType>,
    imports: Vec<ImportEntry>,
    /// Type index per LOCALLY defined function (parallel to `funcs`).
    local_func_types: Vec<u32>,
    /// `Arc` so a call can hold its body without cloning the code bytes (one clone per call
    /// would make each step cost O(body size) and keep up to MAX_CALL_DEPTH copies alive).
    funcs: Vec<Arc<FuncBody>>,
    memory_limits: Option<(u32, Option<u32>)>,
    table_limits: Option<(u32, Option<u32>)>,
    globals: Vec<GlobalDef>,
    exports: apeiron::map::hashtrinity::Table<String, ExportDesc>,
    start: Option<u32>,
    elements: Vec<ElementSegment>,
    data: Vec<DataSegment>,
}

impl Module {
    /// Total function index space: imported functions come first, then locally defined ones —
    /// exactly how the format itself indexes them (`call`, `start`, exports all use this space).
    fn imported_func_count(&self) -> usize {
        self.imports
            .iter()
            .filter(|i| matches!(i.kind, ImportKind::Func(_)))
            .count()
    }

    fn func_type(&self, func_idx: u32) -> Result<&FuncType, WasmError> {
        let n_imported = self.imported_func_count();
        let idx = func_idx as usize;
        let type_idx = if idx < n_imported {
            match &self.imports[idx].kind {
                ImportKind::Func(t) => *t,
            }
        } else {
            *self
                .local_func_types
                .get(idx - n_imported)
                .ok_or_else(|| format!("function index {func_idx} out of range"))?
        };
        self.types
            .get(type_idx as usize)
            .ok_or_else(|| WasmError::Malformed(format!("type index {type_idx} out of range")))
    }

    /// Parse a WASM binary module (magic + version + sections).
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        Self::parse_typed(bytes).map_err(String::from)
    }

    /// Typed form of `parse`. Every decoding failure is `Malformed`, except a declared size
    /// over a host ceiling, which is `Limit`.
    pub fn parse_typed(bytes: &[u8]) -> Result<Self, WasmError> {
        Self::decode(bytes).map_err(|e| match e {
            WasmError::Limit(_) => e,
            other => WasmError::Malformed(other.to_string()),
        })
    }

    fn decode(bytes: &[u8]) -> Result<Self, WasmError> {
        if bytes.len() < 8 || &bytes[0..4] != b"\0asm" {
            return Err("not a WASM binary (missing \\0asm magic)".into());
        }
        let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        if version != 1 {
            return Err(WasmError::Malformed(format!(
                "unsupported WASM version {version} (only MVP/1 is supported)"
            )));
        }

        let mut r = Reader::new(&bytes[8..]);
        let mut types = Vec::new();
        let mut imports = Vec::new();
        let mut local_func_types = Vec::new();
        let mut memory_limits = None;
        let mut table_limits = None;
        let mut globals = Vec::new();
        let mut exports = apeiron::map::hashtrinity::Table::new();
        let mut start = None;
        let mut elements = Vec::new();
        let mut data = Vec::new();
        let mut code_bodies: Vec<(Vec<ValType>, Vec<u8>)> = Vec::new();

        while !r.eof() {
            let section_id = r.u8()?;
            let section_len = r.leb_u32()? as usize;
            let section_bytes = r.bytes(section_len)?;
            let mut sr = Reader::new(section_bytes);
            match section_id {
                1 => {
                    // Type section
                    let count = sr.leb_u32()?;
                    for _ in 0..count {
                        let form = sr.u8()?;
                        if form != 0x60 {
                            return Err(WasmError::Malformed(format!(
                                "expected func type (0x60), got 0x{form:02x}"
                            )));
                        }
                        let n_params = sr.leb_u32()?;
                        let mut params = Vec::with_capacity(sr.bounded_count(n_params)?);
                        for _ in 0..n_params {
                            params.push(ValType::from_byte(sr.u8()?)?);
                        }
                        let n_results = sr.leb_u32()?;
                        let mut results = Vec::with_capacity(sr.bounded_count(n_results)?);
                        for _ in 0..n_results {
                            results.push(ValType::from_byte(sr.u8()?)?);
                        }
                        types.push(FuncType { params, results });
                    }
                }
                2 => {
                    // Import section
                    let count = sr.leb_u32()?;
                    for _ in 0..count {
                        let module = sr.name()?;
                        let name = sr.name()?;
                        let kind_byte = sr.u8()?;
                        match kind_byte {
                            0x00 => {
                                let type_idx = sr.leb_u32()?;
                                imports.push(ImportEntry {
                                    module,
                                    name,
                                    kind: ImportKind::Func(type_idx),
                                });
                            }
                            0x01 => {
                                return Err(WasmError::Malformed(format!(
                                    "imported table '{module}.{name}' is not supported"
                                )))
                            }
                            0x02 => {
                                return Err(WasmError::Malformed(format!(
                                    "imported memory '{module}.{name}' is not supported"
                                )))
                            }
                            0x03 => {
                                return Err(WasmError::Malformed(format!(
                                    "imported global '{module}.{name}' is not supported"
                                )))
                            }
                            other => {
                                return Err(WasmError::Malformed(format!(
                                    "unknown import kind 0x{other:02x}"
                                )))
                            }
                        }
                    }
                }
                3 => {
                    // Function section
                    let count = sr.leb_u32()?;
                    for _ in 0..count {
                        local_func_types.push(sr.leb_u32()?);
                    }
                }
                4 => {
                    // Table section — MVP: at most one table, funcref only
                    let count = sr.leb_u32()?;
                    for _ in 0..count {
                        let elem_type = sr.u8()?;
                        if elem_type != 0x70 {
                            return Err(WasmError::Malformed(format!("unsupported table element type 0x{elem_type:02x} (only funcref is supported)")));
                        }
                        let (min, max) = read_limits(&mut sr)?;
                        table_limits = Some((min, max));
                    }
                }
                5 => {
                    // Memory section — MVP: at most one memory
                    let count = sr.leb_u32()?;
                    for _ in 0..count {
                        let (min, max) = read_limits(&mut sr)?;
                        memory_limits = Some((min, max));
                    }
                }
                6 => {
                    // Global section
                    let count = sr.leb_u32()?;
                    for _ in 0..count {
                        let ty = ValType::from_byte(sr.u8()?)?;
                        let mutable = sr.u8()? == 1;
                        let init = read_const_expr(&mut sr, ty)?;
                        globals.push(GlobalDef { ty, mutable, init });
                    }
                }
                7 => {
                    // Export section
                    let count = sr.leb_u32()?;
                    for _ in 0..count {
                        let name = sr.name()?;
                        let kind = sr.u8()?;
                        let idx = sr.leb_u32()?;
                        let desc = match kind {
                            0x00 => ExportDesc::Func(idx),
                            0x01 => ExportDesc::Table,
                            0x02 => ExportDesc::Memory,
                            0x03 => ExportDesc::Global(idx),
                            other => {
                                return Err(WasmError::Malformed(format!(
                                    "unknown export kind 0x{other:02x}"
                                )))
                            }
                        };
                        exports.put(name, desc);
                    }
                }
                8 => {
                    // Start section
                    start = Some(sr.leb_u32()?);
                }
                9 => {
                    // Element section — MVP active segments only (table index 0, i32.const offset)
                    let count = sr.leb_u32()?;
                    for _ in 0..count {
                        let table_idx = sr.leb_u32()?;
                        if table_idx != 0 {
                            return Err(
                                "only table index 0 is supported in element segments".into()
                            );
                        }
                        let offset = read_const_expr(&mut sr, ValType::I32)?.as_i32()?;
                        let n = sr.leb_u32()?;
                        let mut func_indices = Vec::with_capacity(sr.bounded_count(n)?);
                        for _ in 0..n {
                            func_indices.push(sr.leb_u32()?);
                        }
                        elements.push(ElementSegment {
                            offset,
                            func_indices,
                        });
                    }
                }
                10 => {
                    // Code section — bodies, parallel to the function section's type indices
                    let count = sr.leb_u32()?;
                    for _ in 0..count {
                        let body_len = sr.leb_u32()? as usize;
                        let body_bytes = sr.bytes(body_len)?;
                        let mut br = Reader::new(body_bytes);
                        let n_local_decls = br.leb_u32()?;
                        let mut locals = Vec::new();
                        for _ in 0..n_local_decls {
                            let n = br.leb_u32()?;
                            let ty = ValType::from_byte(br.u8()?)?;
                            // Checked before pushing: `n` is a u32 from the module, so the
                            // push loop must not run unbounded.
                            if locals.len() as u64 + n as u64 > MAX_LOCALS {
                                return Err(WasmError::Limit(format!(
                                    "function declares more than {MAX_LOCALS} locals"
                                )));
                            }
                            for _ in 0..n {
                                locals.push(ty);
                            }
                        }
                        let code = body_bytes.get(br.pos..).unwrap_or(&[]).to_vec();
                        code_bodies.push((locals, code));
                    }
                }
                11 => {
                    // Data section — MVP active segments only (memory index 0, i32.const offset)
                    let count = sr.leb_u32()?;
                    for _ in 0..count {
                        let mem_idx = sr.leb_u32()?;
                        if mem_idx != 0 {
                            return Err("only memory index 0 is supported in data segments".into());
                        }
                        let offset = read_const_expr(&mut sr, ValType::I32)?.as_i32()?;
                        let n = sr.leb_u32()?;
                        let bytes = sr.bytes(n as usize)?.to_vec();
                        data.push(DataSegment { offset, bytes });
                    }
                }
                // 0 (custom section) or unknown section id outside 0-11: safe to skip entirely
                _ => {}
            }
        }

        if code_bodies.len() != local_func_types.len() {
            return Err(WasmError::Malformed(format!(
                "function section declares {} functions but code section has {} bodies",
                local_func_types.len(),
                code_bodies.len()
            )));
        }
        let funcs = code_bodies
            .into_iter()
            .map(|(locals, code)| {
                let jumps = precompute_jumps(&code)?;
                Ok(Arc::new(FuncBody {
                    locals,
                    code,
                    jumps,
                }))
            })
            .collect::<Result<Vec<_>, WasmError>>()?;

        Ok(Module {
            types,
            imports,
            local_func_types,
            funcs,
            memory_limits,
            table_limits,
            globals,
            exports,
            start,
            elements,
            data,
        })
    }
}

fn read_limits(r: &mut Reader) -> Result<(u32, Option<u32>), WasmError> {
    let flags = r.u8()?;
    let min = r.leb_u32()?;
    let max = if flags & 1 != 0 {
        Some(r.leb_u32()?)
    } else {
        None
    };
    Ok((min, max))
}

/// A constant init expression: exactly one `T.const` (or `global.get` of an already-defined
/// import, the one non-literal case MVP allows) followed by `end` (0x0B). Real modules almost
/// always use the literal form for the exports webfold cares about (memory/table offsets,
/// simple globals) — `global.get`-based init is accepted syntactically but not evaluated (there
/// is no prior global to reference in the common case this module is used for), and produces a
/// clear error rather than a wrong silent zero.
fn read_const_expr(r: &mut Reader, expect: ValType) -> Result<WasmValue, WasmError> {
    let op = r.u8()?;
    let v = match (op, expect) {
        (0x41, ValType::I32) => WasmValue::I32(r.leb_i32()?),
        (0x42, ValType::I64) => WasmValue::I64(r.leb_i64()?),
        (0x43, ValType::F32) => WasmValue::F32(r.f32()?),
        (0x44, ValType::F64) => WasmValue::F64(r.f64()?),
        (0x23, _) => return Err("global.get in a const expression is not supported".into()),
        (other, _) => {
            return Err(WasmError::Malformed(format!(
                "unsupported const-expr opcode 0x{other:02x} for {expect:?}"
            )))
        }
    };
    let end = r.u8()?;
    if end != 0x0B {
        return Err("malformed const expression (missing end)".into());
    }
    Ok(v)
}

/// One forward scan per function body (at decode time, not per-branch at runtime): map every
/// `block`/`loop`/`if` opcode's byte offset to its matching `end` (and an `if`'s matching `else`,
/// when present), so `br`/`br_if`/`br_table` at runtime are O(1) jumps instead of O(code size)
/// rescans — the cost of the naive approach compounds badly inside a `loop` executed many times,
/// which is exactly the shape of a proof-of-work-style challenge computation.
fn precompute_jumps(
    code: &[u8],
) -> Result<apeiron::map::hashtrinity::Table<usize, JumpTarget>, WasmError> {
    let mut table = apeiron::map::hashtrinity::Table::new();
    // Stack of (opcode_offset, else_offset_if_seen) for open block/loop/if frames.
    let mut open: Vec<(usize, Option<usize>)> = Vec::new();
    let mut r = Reader::new(code);
    while !r.eof() {
        let offset = r.pos;
        let op = r.u8()?;
        match op {
            0x02 | 0x03 | 0x04 => {
                // block, loop, if — one blocktype immediate follows
                skip_blocktype(&mut r)?;
                open.push((offset, None));
            }
            0x05 => {
                // else — belongs to the innermost open `if`
                if let Some(top) = open.last_mut() {
                    top.1 = Some(offset);
                }
            }
            0x0B => {
                // end
                if let Some((start, else_off)) = open.pop() {
                    table.put(
                        start,
                        JumpTarget {
                            end: offset,
                            else_: else_off,
                        },
                    );
                }
                // an `end` with no open frame is the function body's own terminator — ignored
            }
            _ => skip_immediates(op, &mut r)?,
        }
    }
    Ok(table)
}

fn skip_blocktype(r: &mut Reader) -> Result<(), WasmError> {
    // 0x40 = empty; a single valtype byte = one result; anything else (a signed LEB128 type
    // index into the Type section, per the multi-value proposal) is explicitly unsupported.
    let peek = r.u8()?;
    if peek == 0x40 || ValType::from_byte(peek).is_ok() {
        return Ok(());
    }
    Err(WasmError::Malformed(format!(
        "multi-value block types are not supported (blocktype byte 0x{peek:02x} is not 0x40 or a simple valtype)"
    )))
}

/// Advance past `op`'s immediates without executing it — used by the decode-time jump
/// precomputation pass, which only needs to find block boundaries, not evaluate anything.
fn skip_immediates(op: u8, r: &mut Reader) -> Result<(), WasmError> {
    match op {
        0x0C..=0x0D | 0x10 | 0x20..=0x24 | 0x3F..=0x40 => {
            r.leb_u32()?;
        }
        0x11 | 0x28..=0x3E => {
            r.leb_u32()?;
            r.leb_u32()?;
        }
        0x0E => {
            let n = r.leb_u32()?;
            for _ in 0..=n {
                r.leb_u32()?;
            }
        }
        0x41 => {
            r.leb_i32()?;
        }
        0x42 => {
            r.leb_i64()?;
        }
        0x43 => {
            r.f32()?;
        }
        0x44 => {
            r.f64()?;
        }
        _ => {}
    }
    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// §4. INSTANCE — a module + its runtime state (memory, globals, table)
// ─────────────────────────────────────────────────────────────────────────────

pub type HostFn = Box<dyn FnMut(&[WasmValue]) -> Result<Vec<WasmValue>, String> + Send>;

pub struct Instance {
    module: Module,
    memory: Memory,
    /// Declared maximum linear-memory size in pages, from the module's memory section. `None`
    /// when the module declared no maximum. `memory.grow` refuses past this.
    memory_max_pages: Option<u32>,
    globals: Vec<WasmValue>,
    table: Vec<Option<u32>>,
    /// Host functions for imports, keyed by "module.name" — resolved once at instantiate time.
    host_fns: HashMap<String, HostFn>, // LOOP-EXEMPT: see import above
    /// Instructions left in the current top-level call. Refilled from `step_limit` by every
    /// host-level entry (`call`, `call_typed`, `call_index`), and shared by the wasm calls that
    /// call makes, including calls that pass through host functions.
    steps_left: u64,
    step_limit: u64,
    /// Nesting depth of wasm calls, capped at `MAX_CALL_DEPTH`.
    depth: u32,
}

impl Instance {
    /// Instantiate a parsed module: allocate memory/table, run global inits, apply
    /// element/data segments, resolve imports against `imports`, and run the start function
    /// (if any). `imports` maps `"module.name"` to a host callback — an import the map doesn't
    /// cover fails when actually CALLED (not at instantiate time), so a module that declares an
    /// unused import still instantiates cleanly.
    pub fn instantiate(
        module: Module,
        imports: HashMap<String, HostFn>, // LOOP-EXEMPT: host import table, see import above
    ) -> Result<Self, String> {
        Self::instantiate_typed(module, imports).map_err(String::from)
    }

    /// Typed form of `instantiate`, with the default instruction budget.
    pub fn instantiate_typed(
        module: Module,
        imports: HashMap<String, HostFn>, // LOOP-EXEMPT: host import table, see import above
    ) -> Result<Self, WasmError> {
        Self::instantiate_with_limit(module, imports, DEFAULT_MAX_STEPS)
    }

    /// Like `instantiate_typed`, but the start function and every later call run under
    /// `step_limit` instructions per top-level call (see `set_step_limit`).
    pub fn instantiate_with_limit(
        module: Module,
        mut imports: HashMap<String, HostFn>, // LOOP-EXEMPT: host import table, see import above
        step_limit: u64,
    ) -> Result<Self, WasmError> {
        let (mem_min, mem_max) = module.memory_limits.unwrap_or((0, None));
        // Bound the declared limits before allocating: a module's own `min` is attacker-chosen
        // (a few bytes of input can declare gigabytes), so `min` is checked against the host cap
        // and against its declared `max` — the WASM validity rule — rather than trusted.
        let mem_max_pages = mem_max.map(|m| m.min(MAX_MEMORY_PAGES));
        if mem_min > MAX_MEMORY_PAGES {
            return Err(WasmError::Limit(format!(
                "memory min {mem_min} pages exceeds the host limit of {MAX_MEMORY_PAGES} pages"
            )));
        }
        if let Some(max) = mem_max {
            if mem_min > max {
                return Err(WasmError::Malformed(format!(
                    "memory min {mem_min} pages exceeds its declared max {max} pages"
                )));
            }
        }
        let (table_min, table_max) = module.table_limits.unwrap_or((0, None));
        if table_min > MAX_TABLE_ELEMENTS {
            return Err(WasmError::Limit(format!(
                "table min {table_min} elements exceeds the host limit of {MAX_TABLE_ELEMENTS} elements"
            )));
        }
        if let Some(max) = table_max {
            if table_min > max {
                return Err(WasmError::Malformed(format!(
                    "table min {table_min} elements exceeds its declared max {max} elements"
                )));
            }
        }
        let memory = Memory::new(mem_min as usize * PAGE_SIZE);
        let globals = module.globals.iter().map(|g| g.init).collect();
        let mut table = vec![None; table_min as usize];

        let mut host_fns = HashMap::new(); // LOOP-EXEMPT: see import above
        for imp in &module.imports {
            let key = format!("{}.{}", imp.module, imp.name);
            if let Some(f) = imports.remove(&key) {
                host_fns.insert(key, f);
            }
        }

        let mut inst = Instance {
            module,
            memory,
            memory_max_pages: mem_max_pages,
            globals,
            table: Vec::new(),
            host_fns,
            steps_left: step_limit,
            step_limit,
            depth: 0,
        };

        // Element segments: offsets are table indices (an i32 read as unsigned), and a segment
        // that does not fit the table is a trap, not a silent drop. Every listed function index
        // is validated here, so `call_indirect` can rely on it.
        let table_len = table.len();
        for seg in &inst.module.elements {
            let start = seg.offset as u32 as usize;
            for (i, &f) in seg.func_indices.iter().enumerate() {
                inst.module.func_type(f)?;
                let slot = start
                    .checked_add(i)
                    .and_then(|at| table.get_mut(at))
                    .ok_or_else(|| {
                        WasmError::Trap(format!(
                            "element segment does not fit the {table_len}-element table"
                        ))
                    })?;
                *slot = Some(f);
            }
        }
        inst.table = table;

        for seg in &inst.module.data {
            let start = seg.offset as u32 as usize;
            inst.memory
                .write(start, &seg.bytes)
                .ok_or_else(|| WasmError::Trap("data segment write out of memory bounds".into()))?;
        }

        if let Some(start_idx) = inst.module.start {
            inst.invoke(start_idx, &[])?;
        }

        Ok(inst)
    }

    /// Set the instruction budget for each top-level call. Takes effect at the next call.
    pub fn set_step_limit(&mut self, limit: u64) {
        self.step_limit = limit;
    }

    pub fn call(&mut self, name: &str, args: &[WasmValue]) -> Result<Vec<WasmValue>, String> {
        self.call_typed(name, args).map_err(String::from)
    }

    /// Call an exported function. Refills the instruction budget first.
    pub fn call_typed(
        &mut self,
        name: &str,
        args: &[WasmValue],
    ) -> Result<Vec<WasmValue>, WasmError> {
        let idx = match self.module.exports.get(&name.to_string()) {
            Some(ExportDesc::Func(i)) => *i,
            Some(_) => {
                return Err(WasmError::Link(format!(
                    "export '{name}' is not a function"
                )))
            }
            None => return Err(WasmError::Link(format!("no export named '{name}'"))),
        };
        self.call_index_typed(idx, args)
    }

    /// Read an exported global's current value — some modules communicate a computed result
    /// this way instead of (or alongside) a function return value.
    pub fn get_global(&self, name: &str) -> Result<WasmValue, String> {
        let idx = match self.module.exports.get(&name.to_string()) {
            Some(ExportDesc::Global(i)) => *i,
            Some(_) => return Err(format!("export '{name}' is not a global")),
            None => return Err(format!("no export named '{name}'")),
        };
        self.globals
            .get(idx as usize)
            .copied()
            .ok_or_else(|| format!("global index {idx} out of range"))
    }

    pub fn call_index(
        &mut self,
        func_idx: u32,
        args: &[WasmValue],
    ) -> Result<Vec<WasmValue>, String> {
        self.call_index_typed(func_idx, args).map_err(String::from)
    }

    /// Call a function by index from the host. Refills the instruction budget first.
    pub fn call_index_typed(
        &mut self,
        func_idx: u32,
        args: &[WasmValue],
    ) -> Result<Vec<WasmValue>, WasmError> {
        self.steps_left = self.step_limit;
        self.invoke(func_idx, args)
    }

    /// Every wasm-level call (host entry, `call`, `call_indirect`, start) passes through here.
    /// It enforces the depth cap and restores the depth on both success and failure.
    fn invoke(&mut self, func_idx: u32, args: &[WasmValue]) -> Result<Vec<WasmValue>, WasmError> {
        if self.depth >= MAX_CALL_DEPTH {
            return Err(WasmError::Depth);
        }
        self.depth += 1;
        let outcome = self.invoke_body(func_idx, args);
        self.depth -= 1;
        outcome
    }

    fn invoke_body(
        &mut self,
        func_idx: u32,
        args: &[WasmValue],
    ) -> Result<Vec<WasmValue>, WasmError> {
        let n_imported = self.module.imported_func_count();
        let idx = func_idx as usize;
        if idx < n_imported {
            let imp = self.module.imports.get(idx).ok_or_else(|| {
                WasmError::Trap(format!("function index {func_idx} out of range"))
            })?;
            let key = format!("{}.{}", imp.module, imp.name);
            let f = self
                .host_fns
                .get_mut(&key)
                .ok_or_else(|| WasmError::Link(format!("call to unresolved import '{key}'")))?;
            return f(args).map_err(WasmError::Host);
        }
        let local_idx = idx - n_imported;
        let ty = self.module.func_type(func_idx)?.clone();
        if args.len() != ty.params.len() {
            return Err(WasmError::Trap(format!(
                "function {func_idx} expects {} arg(s), got {}",
                ty.params.len(),
                args.len()
            )));
        }
        // Arc clone: the body is shared with the module, not copied per call.
        let body = self
            .module
            .funcs
            .get(local_idx)
            .ok_or_else(|| WasmError::Trap(format!("function index {func_idx} out of range")))?
            .clone();

        let mut locals: Vec<WasmValue> = args.to_vec();
        locals.extend(body.locals.iter().map(|t| WasmValue::default_for(*t)));

        let mut exec = Exec {
            instance: self,
            locals,
            stack: Vec::new(),
            code: &body.code,
            jumps: &body.jumps,
            pc: 0,
        };
        let outcome = exec.run(ty.results.len())?;
        match outcome {
            RunOutcome::Fell(mut vals) | RunOutcome::Returned(mut vals) => {
                // Truncate/validate to the declared result arity — a well-formed module leaves
                // exactly this many values, but a truncation here is defensive, not a trust
                // assumption the interpreter silently papers over.
                if vals.len() < ty.results.len() {
                    return Err(WasmError::Trap(
                        "function fell off the end with fewer values than its result arity".into(),
                    ));
                }
                vals.truncate(ty.results.len());
                Ok(vals)
            }
        }
    }

    /// Charge one instruction against the budget. Called once per decoded opcode.
    fn spend_step(&mut self) -> Result<(), WasmError> {
        if self.steps_left == 0 {
            return Err(WasmError::Budget);
        }
        self.steps_left -= 1;
        Ok(())
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §5. EXEC — the stack machine for one function activation
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CtrlKind {
    Block,
    Loop,
    If,
}

struct CtrlFrame {
    kind: CtrlKind,
    stack_height: usize,
    arity: usize,    // result arity (0 or 1 in this MVP subset)
    start_pc: usize, // loop: jump-back target; block/if: unused for branching
    end_pc: usize,
}

enum RunOutcome {
    Fell(Vec<WasmValue>),
    Returned(Vec<WasmValue>),
}

struct Exec<'a> {
    instance: &'a mut Instance,
    locals: Vec<WasmValue>,
    stack: Vec<WasmValue>,
    code: &'a [u8],
    jumps: &'a apeiron::map::hashtrinity::Table<usize, JumpTarget>,
    pc: usize,
}

impl<'a> Exec<'a> {
    fn pop(&mut self) -> Result<WasmValue, WasmError> {
        self.stack
            .pop()
            .ok_or_else(|| WasmError::Trap("value stack underflow".into()))
    }
    fn push(&mut self, v: WasmValue) {
        self.stack.push(v);
    }

    /// Execute from `pc` to the end of `code` (or an early `return`), applying `br`/`br_if`/
    /// `br_table` against an explicit control-frame stack — the standard way to implement
    /// WASM's structured control flow directly over a byte-offset program without recompiling
    /// it into a tree/graph first.
    fn run(&mut self, declared_results: usize) -> Result<RunOutcome, WasmError> {
        let mut ctrl: Vec<CtrlFrame> = Vec::new();
        loop {
            if self.pc >= self.code.len() {
                let n = declared_results.min(self.stack.len());
                let vals = self.stack.split_off(self.stack.len() - n);
                return Ok(RunOutcome::Fell(vals));
            }
            self.instance.spend_step()?;
            let op_offset = self.pc;
            let op = self.read_u8()?;
            match op {
                0x00 => return Err(WasmError::Trap("unreachable".into())),
                0x01 => {} // nop
                0x02 | 0x03 | 0x04 => {
                    let arity = self.read_blocktype_arity()?;
                    let kind = match op {
                        0x02 => CtrlKind::Block,
                        0x03 => CtrlKind::Loop,
                        _ => CtrlKind::If,
                    };
                    let jt = *self.jumps.get(&op_offset).ok_or(WasmError::Trap(
                        "internal error: missing precomputed jump target".into(),
                    ))?;
                    if kind == CtrlKind::If {
                        let cond = self.pop()?.as_i32()?;
                        ctrl.push(CtrlFrame {
                            kind,
                            stack_height: self.stack.len(),
                            arity,
                            start_pc: self.pc,
                            end_pc: jt.end,
                        });
                        if cond == 0 {
                            // false: continue into the else arm, or, with no else, land on the
                            // matching `end` itself. Either way that `end` executes and pops
                            // this frame; jumping past it would leave the frame behind.
                            match jt.else_ {
                                Some(else_pc) => self.pc = else_pc + 1,
                                None => self.pc = jt.end,
                            }
                        }
                        // true: fall through into the then-branch at the current pc
                    } else {
                        ctrl.push(CtrlFrame {
                            kind,
                            stack_height: self.stack.len(),
                            arity,
                            start_pc: self.pc,
                            end_pc: jt.end,
                        });
                    }
                }
                0x05 => {
                    // else — only reached by falling out of a taken `if` branch. Jump to the
                    // matching `end` so it executes and pops the `if` frame.
                    let top = ctrl
                        .last()
                        .ok_or(WasmError::Trap("else with no open if".into()))?;
                    self.pc = top.end_pc;
                }
                0x0B => {
                    // end
                    if ctrl.pop().is_none() {
                        // function-level end
                        let n = declared_results.min(self.stack.len());
                        let vals = self.stack.split_off(self.stack.len() - n);
                        return Ok(RunOutcome::Fell(vals));
                    }
                }
                0x0C => {
                    let depth = self.read_leb_u32()?;
                    self.branch(&mut ctrl, depth)?;
                }
                0x0D => {
                    let depth = self.read_leb_u32()?;
                    let cond = self.pop()?.as_i32()?;
                    if cond != 0 {
                        self.branch(&mut ctrl, depth)?;
                    }
                }
                0x0E => {
                    let n = self.read_leb_u32()?;
                    let mut targets = Vec::new();
                    for _ in 0..=n {
                        targets.push(self.read_leb_u32()?);
                    }
                    let idx = self.pop()?.as_i32()? as u32;
                    let default = *targets
                        .last()
                        .ok_or_else(|| WasmError::Malformed("br_table with no targets".into()))?;
                    let depth = *targets.get(idx as usize).unwrap_or(&default);
                    self.branch(&mut ctrl, depth)?;
                }
                0x0F => {
                    let n = declared_results.min(self.stack.len());
                    let vals = self.stack.split_off(self.stack.len() - n);
                    return Ok(RunOutcome::Returned(vals));
                }
                0x10 => {
                    let idx = self.read_leb_u32()?;
                    let args_n = self.instance.module.func_type(idx)?.params.len();
                    let args = self.take_args(args_n)?;
                    let results = self.instance.invoke(idx, &args)?;
                    for r in results {
                        self.push(r);
                    }
                }
                0x11 => {
                    let type_idx = self.read_leb_u32()?;
                    let table_idx = self.read_leb_u32()?;
                    if table_idx != 0 {
                        return Err(WasmError::Trap(
                            "only table index 0 is supported for call_indirect".into(),
                        ));
                    }
                    let elem = self.pop()?.as_i32()? as u32 as usize;
                    let func_idx = *self
                        .instance
                        .table
                        .get(elem)
                        .and_then(|s| s.as_ref())
                        .ok_or(WasmError::Trap(
                            "call_indirect: null or out-of-range table element".into(),
                        ))?;
                    let expected = self.instance.module.types.get(type_idx as usize).ok_or(
                        WasmError::Trap("call_indirect: type index out of range".into()),
                    )?;
                    let actual = self.instance.module.func_type(func_idx)?;
                    if actual.params != expected.params || actual.results != expected.results {
                        return Err(WasmError::Trap("call_indirect: signature mismatch".into()));
                    }
                    let args = self.take_args(expected.params.len())?;
                    let results = self.instance.invoke(func_idx, &args)?;
                    for r in results {
                        self.push(r);
                    }
                }
                0x1A => {
                    self.pop()?;
                }
                0x1B => {
                    let cond = self.pop()?.as_i32()?;
                    let b = self.pop()?;
                    let a = self.pop()?;
                    self.push(if cond != 0 { a } else { b });
                }
                0x20 => {
                    let idx = self.read_leb_u32()? as usize;
                    let v = *self
                        .locals
                        .get(idx)
                        .ok_or(WasmError::Trap("local.get out of range".into()))?;
                    self.push(v);
                }
                0x21 => {
                    let idx = self.read_leb_u32()? as usize;
                    let v = self.pop()?;
                    if idx >= self.locals.len() {
                        return Err(WasmError::Trap("local.set out of range".into()));
                    }
                    self.locals[idx] = v;
                }
                0x22 => {
                    let idx = self.read_leb_u32()? as usize;
                    let v = self.pop()?;
                    if idx >= self.locals.len() {
                        return Err(WasmError::Trap("local.tee out of range".into()));
                    }
                    self.locals[idx] = v;
                    self.push(v);
                }
                0x23 => {
                    let idx = self.read_leb_u32()? as usize;
                    let v = *self
                        .instance
                        .globals
                        .get(idx)
                        .ok_or(WasmError::Trap("global.get out of range".into()))?;
                    self.push(v);
                }
                0x24 => {
                    let idx = self.read_leb_u32()? as usize;
                    let v = self.pop()?;
                    if idx >= self.instance.globals.len() {
                        return Err(WasmError::Trap("global.set out of range".into()));
                    }
                    self.instance.globals[idx] = v;
                }
                0x28..=0x3E => self.exec_mem_op(op)?,
                0x3F => {
                    self.read_leb_u32()?; // reserved memory index byte, must be 0
                    self.push(WasmValue::I32(
                        (self.instance.memory.size() / PAGE_SIZE) as i32,
                    ));
                }
                0x40 => {
                    self.read_leb_u32()?; // reserved memory index byte, must be 0
                    let delta = self.pop()?.as_i32()?;
                    let old_pages = (self.instance.memory.size() / PAGE_SIZE) as i32;
                    // WASM types the delta as an unsigned 32-bit page count, so a negative i32
                    // is a huge count (2^32 - n), never a request to shrink. Reinterpret it as
                    // u32 rather than clamping at zero — `delta.max(0)` turned a refusal into a
                    // zero-page grow that reported success. On refusal the memory is unchanged
                    // and the instruction yields -1; on success it yields the previous size.
                    let requested = delta as u32 as u64;
                    let current = (self.instance.memory.size() / PAGE_SIZE) as u64;
                    // The host cap applies even when the module declared no maximum.
                    let limit = self
                        .instance
                        .memory_max_pages
                        .map_or(MAX_MEMORY_PAGES as u64, |m| m as u64);
                    match current.checked_add(requested) {
                        Some(new_pages) if new_pages <= limit => {
                            self.instance
                                .memory
                                .grow((new_pages - current) as usize * PAGE_SIZE);
                            self.push(WasmValue::I32(old_pages));
                        }
                        _ => self.push(WasmValue::I32(-1)),
                    }
                }
                0x41 => {
                    let v = self.read_leb_i32()?;
                    self.push(WasmValue::I32(v));
                }
                0x42 => {
                    let v = self.read_leb_i64()?;
                    self.push(WasmValue::I64(v));
                }
                0x43 => {
                    let v = self.read_f32()?;
                    self.push(WasmValue::F32(v));
                }
                0x44 => {
                    let v = self.read_f64()?;
                    self.push(WasmValue::F64(v));
                }
                0x45..=0xBF => self.exec_numeric_op(op)?,
                other => {
                    return Err(WasmError::Trap(format!(
                        "unsupported opcode 0x{other:02x} at offset {op_offset}"
                    )))
                }
            }
        }
    }

    fn take_args(&mut self, n: usize) -> Result<Vec<WasmValue>, WasmError> {
        if self.stack.len() < n {
            return Err(WasmError::Trap(
                "value stack underflow taking call arguments".into(),
            ));
        }
        Ok(self.stack.split_off(self.stack.len() - n))
    }

    /// `br(depth)`: unwind `depth` control frames, then either re-enter a loop (jump to its
    /// start) or exit a block/if (jump past its `end`) — carrying the target's result arity of
    /// values across the jump and discarding everything the branch skipped past.
    fn branch(&mut self, ctrl: &mut Vec<CtrlFrame>, depth: u32) -> Result<(), WasmError> {
        let target_pos = ctrl
            .len()
            .checked_sub(1 + depth as usize)
            .ok_or(WasmError::Trap("branch depth exceeds control stack".into()))?;
        let carried = if ctrl[target_pos].kind == CtrlKind::Loop {
            0
        } else {
            ctrl[target_pos].arity
        };
        if self.stack.len() < carried {
            return Err(WasmError::Trap("value stack underflow at branch".into()));
        }
        let vals = self.stack.split_off(self.stack.len() - carried);
        let target = &ctrl[target_pos];
        self.stack.truncate(target.stack_height);
        self.stack.extend(vals);
        match target.kind {
            CtrlKind::Loop => {
                self.pc = target.start_pc;
                ctrl.truncate(target_pos + 1); // keep the loop frame itself — we're re-entering it
            }
            CtrlKind::Block | CtrlKind::If => {
                self.pc = target.end_pc + 1;
                ctrl.truncate(target_pos);
            }
        }
        Ok(())
    }

    fn read_u8(&mut self) -> Result<u8, WasmError> {
        let v = *self
            .code
            .get(self.pc)
            .ok_or(WasmError::Trap("unexpected end of function body".into()))?;
        self.pc += 1;
        Ok(v)
    }
    fn read_leb_u32(&mut self) -> Result<u32, WasmError> {
        let mut r = Reader {
            b: self.code,
            pos: self.pc,
        };
        let v = r.leb_u32()?;
        self.pc = r.pos;
        Ok(v)
    }
    fn read_leb_i32(&mut self) -> Result<i32, WasmError> {
        let mut r = Reader {
            b: self.code,
            pos: self.pc,
        };
        let v = r.leb_i32()?;
        self.pc = r.pos;
        Ok(v)
    }
    fn read_leb_i64(&mut self) -> Result<i64, WasmError> {
        let mut r = Reader {
            b: self.code,
            pos: self.pc,
        };
        let v = r.leb_i64()?;
        self.pc = r.pos;
        Ok(v)
    }
    fn read_f32(&mut self) -> Result<f32, WasmError> {
        let mut r = Reader {
            b: self.code,
            pos: self.pc,
        };
        let v = r.f32()?;
        self.pc = r.pos;
        Ok(v)
    }
    fn read_f64(&mut self) -> Result<f64, WasmError> {
        let mut r = Reader {
            b: self.code,
            pos: self.pc,
        };
        let v = r.f64()?;
        self.pc = r.pos;
        Ok(v)
    }

    /// `0x40` (empty) or a single valtype byte — the only two blocktype shapes this module
    /// supports (see the module doc); anything else was already rejected at decode time by
    /// `skip_blocktype`, so this just re-reads the same byte to determine 0-vs-1 result arity.
    fn read_blocktype_arity(&mut self) -> Result<usize, WasmError> {
        let b = self.read_u8()?;
        Ok(usize::from(b != 0x40))
    }

    fn exec_mem_op(&mut self, op: u8) -> Result<(), WasmError> {
        let _align = self.read_leb_u32()?;
        let offset = self.read_leb_u32()? as usize;
        match op {
            // loads
            0x28 => {
                let a = self.mem_addr(offset)?;
                let b = self
                    .instance
                    .memory
                    .read(a, 4)
                    .ok_or(WasmError::Trap("i32.load out of bounds".into()))?;
                self.push(WasmValue::I32(i32::from_le_bytes(le_bytes(b)?)));
            }
            0x29 => {
                let a = self.mem_addr(offset)?;
                let b = self
                    .instance
                    .memory
                    .read(a, 8)
                    .ok_or(WasmError::Trap("i64.load out of bounds".into()))?;
                self.push(WasmValue::I64(i64::from_le_bytes(le_bytes(b)?)));
            }
            0x2A => {
                let a = self.mem_addr(offset)?;
                let b = self
                    .instance
                    .memory
                    .read(a, 4)
                    .ok_or(WasmError::Trap("f32.load out of bounds".into()))?;
                self.push(WasmValue::F32(f32::from_le_bytes(le_bytes(b)?)));
            }
            0x2B => {
                let a = self.mem_addr(offset)?;
                let b = self
                    .instance
                    .memory
                    .read(a, 8)
                    .ok_or(WasmError::Trap("f64.load out of bounds".into()))?;
                self.push(WasmValue::F64(f64::from_le_bytes(le_bytes(b)?)));
            }
            0x2C => {
                let a = self.mem_addr(offset)?;
                let b = self
                    .instance
                    .memory
                    .read(a, 1)
                    .ok_or(WasmError::Trap("i32.load8_s out of bounds".into()))?[0]
                    as i8;
                self.push(WasmValue::I32(b as i32));
            }
            0x2D => {
                let a = self.mem_addr(offset)?;
                let b = self
                    .instance
                    .memory
                    .read(a, 1)
                    .ok_or(WasmError::Trap("i32.load8_u out of bounds".into()))?[0];
                self.push(WasmValue::I32(b as i32));
            }
            0x2E => {
                let a = self.mem_addr(offset)?;
                let b = self
                    .instance
                    .memory
                    .read(a, 2)
                    .ok_or(WasmError::Trap("i32.load16_s out of bounds".into()))?;
                self.push(WasmValue::I32(i16::from_le_bytes(le_bytes(b)?) as i32));
            }
            0x2F => {
                let a = self.mem_addr(offset)?;
                let b = self
                    .instance
                    .memory
                    .read(a, 2)
                    .ok_or(WasmError::Trap("i32.load16_u out of bounds".into()))?;
                self.push(WasmValue::I32(u16::from_le_bytes(le_bytes(b)?) as i32));
            }
            0x30 => {
                let a = self.mem_addr(offset)?;
                let b = self
                    .instance
                    .memory
                    .read(a, 1)
                    .ok_or(WasmError::Trap("i64.load8_s out of bounds".into()))?[0]
                    as i8;
                self.push(WasmValue::I64(b as i64));
            }
            0x31 => {
                let a = self.mem_addr(offset)?;
                let b = self
                    .instance
                    .memory
                    .read(a, 1)
                    .ok_or(WasmError::Trap("i64.load8_u out of bounds".into()))?[0];
                self.push(WasmValue::I64(b as i64));
            }
            0x32 => {
                let a = self.mem_addr(offset)?;
                let b = self
                    .instance
                    .memory
                    .read(a, 2)
                    .ok_or(WasmError::Trap("i64.load16_s out of bounds".into()))?;
                self.push(WasmValue::I64(i16::from_le_bytes(le_bytes(b)?) as i64));
            }
            0x33 => {
                let a = self.mem_addr(offset)?;
                let b = self
                    .instance
                    .memory
                    .read(a, 2)
                    .ok_or(WasmError::Trap("i64.load16_u out of bounds".into()))?;
                self.push(WasmValue::I64(u16::from_le_bytes(le_bytes(b)?) as i64));
            }
            0x34 => {
                let a = self.mem_addr(offset)?;
                let b = self
                    .instance
                    .memory
                    .read(a, 4)
                    .ok_or(WasmError::Trap("i64.load32_s out of bounds".into()))?;
                self.push(WasmValue::I64(i32::from_le_bytes(le_bytes(b)?) as i64));
            }
            0x35 => {
                let a = self.mem_addr(offset)?;
                let b = self
                    .instance
                    .memory
                    .read(a, 4)
                    .ok_or(WasmError::Trap("i64.load32_u out of bounds".into()))?;
                self.push(WasmValue::I64(u32::from_le_bytes(le_bytes(b)?) as i64));
            }
            // stores
            0x36 => {
                let v = self.pop()?.as_i32()?;
                let a = self.mem_addr(offset)?;
                self.instance
                    .memory
                    .write(a, &v.to_le_bytes())
                    .ok_or(WasmError::Trap("i32.store out of bounds".into()))?;
            }
            0x37 => {
                let v = self.pop()?.as_i64()?;
                let a = self.mem_addr(offset)?;
                self.instance
                    .memory
                    .write(a, &v.to_le_bytes())
                    .ok_or(WasmError::Trap("i64.store out of bounds".into()))?;
            }
            0x38 => {
                let v = self.pop()?.as_f32()?;
                let a = self.mem_addr(offset)?;
                self.instance
                    .memory
                    .write(a, &v.to_le_bytes())
                    .ok_or(WasmError::Trap("f32.store out of bounds".into()))?;
            }
            0x39 => {
                let v = self.pop()?.as_f64()?;
                let a = self.mem_addr(offset)?;
                self.instance
                    .memory
                    .write(a, &v.to_le_bytes())
                    .ok_or(WasmError::Trap("f64.store out of bounds".into()))?;
            }
            0x3A => {
                let v = self.pop()?.as_i32()?;
                let a = self.mem_addr(offset)?;
                self.instance
                    .memory
                    .write(a, &(v as u8).to_le_bytes())
                    .ok_or(WasmError::Trap("i32.store8 out of bounds".into()))?;
            }
            0x3B => {
                let v = self.pop()?.as_i32()?;
                let a = self.mem_addr(offset)?;
                self.instance
                    .memory
                    .write(a, &(v as u16).to_le_bytes())
                    .ok_or(WasmError::Trap("i32.store16 out of bounds".into()))?;
            }
            0x3C => {
                let v = self.pop()?.as_i64()?;
                let a = self.mem_addr(offset)?;
                self.instance
                    .memory
                    .write(a, &(v as u8).to_le_bytes())
                    .ok_or(WasmError::Trap("i64.store8 out of bounds".into()))?;
            }
            0x3D => {
                let v = self.pop()?.as_i64()?;
                let a = self.mem_addr(offset)?;
                self.instance
                    .memory
                    .write(a, &(v as u16).to_le_bytes())
                    .ok_or(WasmError::Trap("i64.store16 out of bounds".into()))?;
            }
            0x3E => {
                let v = self.pop()?.as_i64()?;
                let a = self.mem_addr(offset)?;
                self.instance
                    .memory
                    .write(a, &(v as u32).to_le_bytes())
                    .ok_or(WasmError::Trap("i64.store32 out of bounds".into()))?;
            }
            _ => unreachable!("exec_mem_op called with non-memory opcode"),
        }
        Ok(())
    }

    fn mem_addr(&mut self, static_offset: usize) -> Result<usize, WasmError> {
        let base = self.pop()?.as_i32()? as u32 as usize;
        base.checked_add(static_offset)
            .ok_or_else(|| WasmError::Trap("memory address overflow".into()))
    }

    #[allow(clippy::float_cmp)]
    fn exec_numeric_op(&mut self, op: u8) -> Result<(), WasmError> {
        macro_rules! i32_cmp {
            ($f:expr) => {{
                let b = self.pop()?.as_i32()?;
                let a = self.pop()?.as_i32()?;
                self.push(WasmValue::I32(if $f(a, b) { 1 } else { 0 }));
            }};
        }
        macro_rules! i64_cmp {
            ($f:expr) => {{
                let b = self.pop()?.as_i64()?;
                let a = self.pop()?.as_i64()?;
                self.push(WasmValue::I32(if $f(a, b) { 1 } else { 0 }));
            }};
        }
        macro_rules! f32_cmp {
            ($f:expr) => {{
                let b = self.pop()?.as_f32()?;
                let a = self.pop()?.as_f32()?;
                self.push(WasmValue::I32(if $f(a, b) { 1 } else { 0 }));
            }};
        }
        macro_rules! f64_cmp {
            ($f:expr) => {{
                let b = self.pop()?.as_f64()?;
                let a = self.pop()?.as_f64()?;
                self.push(WasmValue::I32(if $f(a, b) { 1 } else { 0 }));
            }};
        }
        macro_rules! i32_bin {
            ($f:expr) => {{
                let b = self.pop()?.as_i32()?;
                let a = self.pop()?.as_i32()?;
                self.push(WasmValue::I32($f(a, b)));
            }};
        }
        macro_rules! i64_bin {
            ($f:expr) => {{
                let b = self.pop()?.as_i64()?;
                let a = self.pop()?.as_i64()?;
                self.push(WasmValue::I64($f(a, b)));
            }};
        }
        macro_rules! f32_bin {
            ($f:expr) => {{
                let b = self.pop()?.as_f32()?;
                let a = self.pop()?.as_f32()?;
                self.push(WasmValue::F32($f(a, b)));
            }};
        }
        macro_rules! f64_bin {
            ($f:expr) => {{
                let b = self.pop()?.as_f64()?;
                let a = self.pop()?.as_f64()?;
                self.push(WasmValue::F64($f(a, b)));
            }};
        }
        match op {
            0x45 => {
                let a = self.pop()?.as_i32()?;
                self.push(WasmValue::I32(if a == 0 { 1 } else { 0 }));
            }
            0x46 => i32_cmp!(|a, b| a == b),
            0x47 => i32_cmp!(|a, b| a != b),
            0x48 => i32_cmp!(|a: i32, b: i32| a < b),
            0x49 => i32_cmp!(|a: i32, b: i32| (a as u32) < (b as u32)),
            0x4A => i32_cmp!(|a: i32, b: i32| a > b),
            0x4B => i32_cmp!(|a: i32, b: i32| (a as u32) > (b as u32)),
            0x4C => i32_cmp!(|a: i32, b: i32| a <= b),
            0x4D => i32_cmp!(|a: i32, b: i32| (a as u32) <= (b as u32)),
            0x4E => i32_cmp!(|a: i32, b: i32| a >= b),
            0x4F => i32_cmp!(|a: i32, b: i32| (a as u32) >= (b as u32)),

            0x50 => {
                let a = self.pop()?.as_i64()?;
                self.push(WasmValue::I32(if a == 0 { 1 } else { 0 }));
            }
            0x51 => i64_cmp!(|a, b| a == b),
            0x52 => i64_cmp!(|a, b| a != b),
            0x53 => i64_cmp!(|a: i64, b: i64| a < b),
            0x54 => i64_cmp!(|a: i64, b: i64| (a as u64) < (b as u64)),
            0x55 => i64_cmp!(|a: i64, b: i64| a > b),
            0x56 => i64_cmp!(|a: i64, b: i64| (a as u64) > (b as u64)),
            0x57 => i64_cmp!(|a: i64, b: i64| a <= b),
            0x58 => i64_cmp!(|a: i64, b: i64| (a as u64) <= (b as u64)),
            0x59 => i64_cmp!(|a: i64, b: i64| a >= b),
            0x5A => i64_cmp!(|a: i64, b: i64| (a as u64) >= (b as u64)),

            0x5B => f32_cmp!(|a, b| a == b),
            0x5C => f32_cmp!(|a, b| a != b),
            0x5D => f32_cmp!(|a, b| a < b),
            0x5E => f32_cmp!(|a, b| a > b),
            0x5F => f32_cmp!(|a, b| a <= b),
            0x60 => f32_cmp!(|a, b| a >= b),

            0x61 => f64_cmp!(|a, b| a == b),
            0x62 => f64_cmp!(|a, b| a != b),
            0x63 => f64_cmp!(|a, b| a < b),
            0x64 => f64_cmp!(|a, b| a > b),
            0x65 => f64_cmp!(|a, b| a <= b),
            0x66 => f64_cmp!(|a, b| a >= b),

            0x67 => {
                let a = self.pop()?.as_i32()?;
                self.push(WasmValue::I32(a.leading_zeros() as i32));
            }
            0x68 => {
                let a = self.pop()?.as_i32()?;
                self.push(WasmValue::I32(a.trailing_zeros() as i32));
            }
            0x69 => {
                let a = self.pop()?.as_i32()?;
                self.push(WasmValue::I32(a.count_ones() as i32));
            }
            0x6A => i32_bin!(|a: i32, b: i32| a.wrapping_add(b)),
            0x6B => i32_bin!(|a: i32, b: i32| a.wrapping_sub(b)),
            0x6C => i32_bin!(|a: i32, b: i32| a.wrapping_mul(b)),
            0x6D => {
                let b = self.pop()?.as_i32()?;
                let a = self.pop()?.as_i32()?;
                if b == 0 {
                    return Err(WasmError::Trap("integer divide by zero".into()));
                }
                self.push(WasmValue::I32(
                    a.checked_div(b)
                        .ok_or(WasmError::Trap("i32 div overflow".into()))?,
                ));
            }
            0x6E => {
                let b = self.pop()?.as_i32()? as u32;
                let a = self.pop()?.as_i32()? as u32;
                if b == 0 {
                    return Err(WasmError::Trap("integer divide by zero".into()));
                }
                self.push(WasmValue::I32((a / b) as i32));
            }
            0x6F => {
                let b = self.pop()?.as_i32()?;
                let a = self.pop()?.as_i32()?;
                if b == 0 {
                    return Err(WasmError::Trap("integer divide by zero".into()));
                }
                self.push(WasmValue::I32(a.checked_rem(b).unwrap_or(0)));
            }
            0x70 => {
                let b = self.pop()?.as_i32()? as u32;
                let a = self.pop()?.as_i32()? as u32;
                if b == 0 {
                    return Err(WasmError::Trap("integer divide by zero".into()));
                }
                self.push(WasmValue::I32((a % b) as i32));
            }
            0x71 => i32_bin!(|a: i32, b: i32| a & b),
            0x72 => i32_bin!(|a: i32, b: i32| a | b),
            0x73 => i32_bin!(|a: i32, b: i32| a ^ b),
            0x74 => i32_bin!(|a: i32, b: i32| a.wrapping_shl(b as u32)),
            0x75 => i32_bin!(|a: i32, b: i32| a.wrapping_shr(b as u32)),
            0x76 => i32_bin!(|a: i32, b: i32| (a as u32).wrapping_shr(b as u32) as i32),
            0x77 => i32_bin!(|a: i32, b: i32| a.rotate_left(b as u32)),
            0x78 => i32_bin!(|a: i32, b: i32| a.rotate_right(b as u32)),

            0x79 => {
                let a = self.pop()?.as_i64()?;
                self.push(WasmValue::I64(a.leading_zeros() as i64));
            }
            0x7A => {
                let a = self.pop()?.as_i64()?;
                self.push(WasmValue::I64(a.trailing_zeros() as i64));
            }
            0x7B => {
                let a = self.pop()?.as_i64()?;
                self.push(WasmValue::I64(a.count_ones() as i64));
            }
            0x7C => i64_bin!(|a: i64, b: i64| a.wrapping_add(b)),
            0x7D => i64_bin!(|a: i64, b: i64| a.wrapping_sub(b)),
            0x7E => i64_bin!(|a: i64, b: i64| a.wrapping_mul(b)),
            0x7F => {
                let b = self.pop()?.as_i64()?;
                let a = self.pop()?.as_i64()?;
                if b == 0 {
                    return Err(WasmError::Trap("integer divide by zero".into()));
                }
                self.push(WasmValue::I64(
                    a.checked_div(b)
                        .ok_or(WasmError::Trap("i64 div overflow".into()))?,
                ));
            }
            0x80 => {
                let b = self.pop()?.as_i64()? as u64;
                let a = self.pop()?.as_i64()? as u64;
                if b == 0 {
                    return Err(WasmError::Trap("integer divide by zero".into()));
                }
                self.push(WasmValue::I64((a / b) as i64));
            }
            0x81 => {
                let b = self.pop()?.as_i64()?;
                let a = self.pop()?.as_i64()?;
                if b == 0 {
                    return Err(WasmError::Trap("integer divide by zero".into()));
                }
                self.push(WasmValue::I64(a.checked_rem(b).unwrap_or(0)));
            }
            0x82 => {
                let b = self.pop()?.as_i64()? as u64;
                let a = self.pop()?.as_i64()? as u64;
                if b == 0 {
                    return Err(WasmError::Trap("integer divide by zero".into()));
                }
                self.push(WasmValue::I64((a % b) as i64));
            }
            0x83 => i64_bin!(|a: i64, b: i64| a & b),
            0x84 => i64_bin!(|a: i64, b: i64| a | b),
            0x85 => i64_bin!(|a: i64, b: i64| a ^ b),
            0x86 => i64_bin!(|a: i64, b: i64| a.wrapping_shl(b as u32)),
            0x87 => i64_bin!(|a: i64, b: i64| a.wrapping_shr(b as u32)),
            0x88 => i64_bin!(|a: i64, b: i64| (a as u64).wrapping_shr(b as u32) as i64),
            0x89 => i64_bin!(|a: i64, b: i64| a.rotate_left(b as u32)),
            0x8A => i64_bin!(|a: i64, b: i64| a.rotate_right(b as u32)),

            0x8B => {
                let a = self.pop()?.as_f32()?;
                self.push(WasmValue::F32(a.abs()));
            }
            0x8C => {
                let a = self.pop()?.as_f32()?;
                self.push(WasmValue::F32(-a));
            }
            0x8D => {
                let a = self.pop()?.as_f32()?;
                self.push(WasmValue::F32(a.ceil()));
            }
            0x8E => {
                let a = self.pop()?.as_f32()?;
                self.push(WasmValue::F32(a.floor()));
            }
            0x8F => {
                let a = self.pop()?.as_f32()?;
                self.push(WasmValue::F32(a.trunc()));
            }
            0x90 => {
                let a = self.pop()?.as_f32()?;
                self.push(WasmValue::F32(round_ties_even_f32(a)));
            }
            0x91 => {
                let a = self.pop()?.as_f32()?;
                self.push(WasmValue::F32(a.sqrt()));
            }
            0x92 => f32_bin!(|a: f32, b: f32| a + b),
            0x93 => f32_bin!(|a: f32, b: f32| a - b),
            0x94 => f32_bin!(|a: f32, b: f32| a * b),
            0x95 => f32_bin!(|a: f32, b: f32| a / b),
            0x96 => f32_bin!(|a: f32, b: f32| a.min(b)),
            0x97 => f32_bin!(|a: f32, b: f32| a.max(b)),
            0x98 => f32_bin!(|a: f32, b: f32| a.copysign(b)),

            0x99 => {
                let a = self.pop()?.as_f64()?;
                self.push(WasmValue::F64(a.abs()));
            }
            0x9A => {
                let a = self.pop()?.as_f64()?;
                self.push(WasmValue::F64(-a));
            }
            0x9B => {
                let a = self.pop()?.as_f64()?;
                self.push(WasmValue::F64(a.ceil()));
            }
            0x9C => {
                let a = self.pop()?.as_f64()?;
                self.push(WasmValue::F64(a.floor()));
            }
            0x9D => {
                let a = self.pop()?.as_f64()?;
                self.push(WasmValue::F64(a.trunc()));
            }
            0x9E => {
                let a = self.pop()?.as_f64()?;
                self.push(WasmValue::F64(round_ties_even_f64(a)));
            }
            0x9F => {
                let a = self.pop()?.as_f64()?;
                self.push(WasmValue::F64(a.sqrt()));
            }
            0xA0 => f64_bin!(|a: f64, b: f64| a + b),
            0xA1 => f64_bin!(|a: f64, b: f64| a - b),
            0xA2 => f64_bin!(|a: f64, b: f64| a * b),
            0xA3 => f64_bin!(|a: f64, b: f64| a / b),
            0xA4 => f64_bin!(|a: f64, b: f64| a.min(b)),
            0xA5 => f64_bin!(|a: f64, b: f64| a.max(b)),
            0xA6 => f64_bin!(|a: f64, b: f64| a.copysign(b)),

            0xA7 => {
                let a = self.pop()?.as_i64()?;
                self.push(WasmValue::I32(a as i32));
            }
            0xA8 => {
                let a = self.pop()?.as_f32()?;
                self.push(WasmValue::I32(
                    trunc_checked(a as f64, -2147483648.0, 2147483648.0)? as i32,
                ));
            }
            0xA9 => {
                let a = self.pop()?.as_f32()?;
                self.push(WasmValue::I32(
                    trunc_checked(a as f64, 0.0, 4294967296.0)? as u32 as i32,
                ));
            }
            0xAA => {
                let a = self.pop()?.as_f64()?;
                self.push(WasmValue::I32(
                    trunc_checked(a, -2147483648.0, 2147483648.0)? as i32,
                ));
            }
            0xAB => {
                let a = self.pop()?.as_f64()?;
                self.push(WasmValue::I32(
                    trunc_checked(a, 0.0, 4294967296.0)? as u32 as i32
                ));
            }
            0xAC => {
                let a = self.pop()?.as_i32()?;
                self.push(WasmValue::I64(a as i64));
            }
            0xAD => {
                let a = self.pop()?.as_i32()?;
                self.push(WasmValue::I64(a as u32 as i64));
            }
            0xAE => {
                let a = self.pop()?.as_f32()?;
                self.push(WasmValue::I64(trunc_checked(
                    a as f64,
                    -9223372036854775808.0,
                    9223372036854775808.0,
                )? as i64));
            }
            0xAF => {
                let a = self.pop()?.as_f32()?;
                self.push(WasmValue::I64(
                    trunc_checked(a as f64, 0.0, 18446744073709551616.0)? as u64 as i64,
                ));
            }
            0xB0 => {
                let a = self.pop()?.as_f64()?;
                self.push(WasmValue::I64(trunc_checked(
                    a,
                    -9223372036854775808.0,
                    9223372036854775808.0,
                )? as i64));
            }
            0xB1 => {
                let a = self.pop()?.as_f64()?;
                self.push(WasmValue::I64(
                    trunc_checked(a, 0.0, 18446744073709551616.0)? as u64 as i64,
                ));
            }
            0xB2 => {
                let a = self.pop()?.as_i32()?;
                self.push(WasmValue::F32(a as f32));
            }
            0xB3 => {
                let a = self.pop()?.as_i32()?;
                self.push(WasmValue::F32(a as u32 as f32));
            }
            0xB4 => {
                let a = self.pop()?.as_i64()?;
                self.push(WasmValue::F32(a as f32));
            }
            0xB5 => {
                let a = self.pop()?.as_i64()?;
                self.push(WasmValue::F32(a as u64 as f32));
            }
            0xB6 => {
                let a = self.pop()?.as_f64()?;
                self.push(WasmValue::F32(a as f32));
            }
            0xB7 => {
                let a = self.pop()?.as_i32()?;
                self.push(WasmValue::F64(a as f64));
            }
            0xB8 => {
                let a = self.pop()?.as_i32()?;
                self.push(WasmValue::F64(a as u32 as f64));
            }
            0xB9 => {
                let a = self.pop()?.as_i64()?;
                self.push(WasmValue::F64(a as f64));
            }
            0xBA => {
                let a = self.pop()?.as_i64()?;
                self.push(WasmValue::F64(a as u64 as f64));
            }
            0xBB => {
                let a = self.pop()?.as_f32()?;
                self.push(WasmValue::F64(a as f64));
            }
            0xBC => {
                let a = self.pop()?.as_f32()?;
                self.push(WasmValue::I32(a.to_bits() as i32));
            }
            0xBD => {
                let a = self.pop()?.as_f64()?;
                self.push(WasmValue::I64(a.to_bits() as i64));
            }
            0xBE => {
                let a = self.pop()?.as_i32()?;
                self.push(WasmValue::F32(f32::from_bits(a as u32)));
            }
            0xBF => {
                let a = self.pop()?.as_i64()?;
                self.push(WasmValue::F64(f64::from_bits(a as u64)));
            }
            _ => {
                return Err(WasmError::Trap(format!(
                    "unsupported numeric opcode 0x{op:02x}"
                )))
            }
        }
        Ok(())
    }
}

/// Fixed-width view of a memory read. Every caller passes a slice of exactly `N` bytes, so the
/// error arm is unreachable; it is a trap rather than a panic all the same.
fn le_bytes<const N: usize>(b: &[u8]) -> Result<[u8; N], WasmError> {
    b.try_into()
        .map_err(|_| WasmError::Trap("short memory read".into()))
}

/// Trapping float-to-integer truncation (spec: NaN and out-of-range inputs trap). Returns the
/// truncated value when it lies in `[lo, hi_excl)`, where the bounds are exact in f64.
fn trunc_checked(x: f64, lo: f64, hi_excl: f64) -> Result<f64, WasmError> {
    if x.is_nan() {
        return Err(WasmError::Trap("invalid conversion to integer".into()));
    }
    let t = x.trunc();
    if t >= lo && t < hi_excl {
        Ok(t)
    } else {
        Err(WasmError::Trap("integer overflow".into()))
    }
}

#[allow(clippy::float_cmp)]
fn round_ties_even_f32(x: f32) -> f32 {
    let r = x.round();
    if (x - x.trunc()).abs() == 0.5 && (r as i64) % 2 != 0 {
        r - x.signum()
    } else {
        r
    }
}
#[allow(clippy::float_cmp)]
fn round_ties_even_f64(x: f64) -> f64 {
    let r = x.round();
    if (x - x.trunc()).abs() == 0.5 && (r as i64) % 2 != 0 {
        r - x.signum()
    } else {
        r
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §6. TESTS — real WASM binaries, hand-assembled via a small section builder (not hand-computed
// byte-by-byte: LEB128 length arithmetic is exactly the kind of thing that's easy to get subtly
// wrong by hand, and a wrong-by-construction test would prove nothing).
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(test)]
#[path = "wasm/tests.rs"]
mod tests;
