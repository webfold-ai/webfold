#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Hand-written WAT guests and the helpers the tier's tests share. Every guest is a WASI preview 1
//! command module; none of them needs a toolchain.

use computer_exec::wasm::engine::{digest_of, EngineConfig, WasmEngine};
use computer_exec::wasm::WasmBackend;
use computer_exec::{EventLog, ExecContext, ExecEvent, ExecId, ExecRequest, LogConfig};
use std::sync::Arc;

/// `sha256:<hex>` of `bytes`.
pub fn reference(bytes: &[u8]) -> String {
    format!("sha256:{}", digest_of(bytes))
}

/// Compiles WAT text to a binary module.
pub fn wasm(src: &str) -> Vec<u8> {
    wat::parse_str(src).expect("valid WAT")
}

/// A test engine: smaller pool, a fuel calibration that makes fuel tests quick.
pub fn engine_cfg() -> EngineConfig {
    EngineConfig {
        max_memory_bytes: 64 << 20,
        max_instances: 128,
        fuel_per_cpu_second: 100_000_000,
        ..EngineConfig::default()
    }
}

pub fn backend_with(cfg: EngineConfig, profiles: Vec<computer_exec::wasm::Profile>) -> WasmBackend {
    let e = Arc::new(WasmEngine::new(cfg).expect("engine"));
    WasmBackend::new(e, profiles)
}

/// Copies `echo` stdin to stdout in 64 KiB chunks as they arrive; exits 0 at end of input.
pub const ECHO: &str = r#"(module
  (import "wasi_snapshot_preview1" "fd_read" (func $fd_read (param i32 i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "fd_write" (func $fd_write (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 2)
  (func (export "_start")
    (block $done
      (loop $again
        (i32.store (i32.const 0) (i32.const 16))
        (i32.store (i32.const 4) (i32.const 65520))
        (drop (call $fd_read (i32.const 0) (i32.const 0) (i32.const 1) (i32.const 8)))
        (br_if $done (i32.eqz (i32.load (i32.const 8))))
        (i32.store (i32.const 4) (i32.load (i32.const 8)))
        (drop (call $fd_write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 12)))
        (br $again)))))"#;

/// Exits with `code` (proc_exit).
pub fn exit_wat(code: i32) -> String {
    format!(
        r#"(module
  (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
  (memory (export "memory") 1)
  (func (export "_start") (call $exit (i32.const {code}))))"#
    )
}

/// Writes "one" (stdout), "two" (stderr), "three" (stdout), exits 0.
pub const MIXED: &str = r#"(module
  (import "wasi_snapshot_preview1" "fd_write" (func $fd_write (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (data (i32.const 100) "one")
  (data (i32.const 200) "two")
  (data (i32.const 300) "three")
  (func (export "_start")
    (i32.store (i32.const 0) (i32.const 100)) (i32.store (i32.const 4) (i32.const 3))
    (drop (call $fd_write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 40)))
    (i32.store (i32.const 0) (i32.const 200)) (i32.store (i32.const 4) (i32.const 3))
    (drop (call $fd_write (i32.const 2) (i32.const 0) (i32.const 1) (i32.const 40)))
    (i32.store (i32.const 0) (i32.const 300)) (i32.store (i32.const 4) (i32.const 5))
    (drop (call $fd_write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 40)))))"#;

/// Runs forever, silently.
pub const SPIN: &str = r#"(module
  (memory (export "memory") 1)
  (func (export "_start") (loop $l (br $l))))"#;

/// Writes 8 KiB to stdout forever.
pub const FLOOD: &str = r#"(module
  (import "wasi_snapshot_preview1" "fd_write" (func $fd_write (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (func (export "_start")
    (i32.store (i32.const 0) (i32.const 16))
    (i32.store (i32.const 4) (i32.const 8192))
    (loop $l
      (drop (call $fd_write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 12)))
      (br $l))))"#;

/// Grows memory 1 MiB at a time until the host refuses, then traps.
pub const HOG: &str = r#"(module
  (memory (export "memory") 1)
  (func (export "_start")
    (loop $l
      (if (i32.eq (memory.grow (i32.const 16)) (i32.const -1)) (then unreachable))
      (br $l))))"#;

/// Prints "none" on its first call in an instance and "seen" if its own global was already set.
/// Every exec gets a fresh instance, so every exec must print "none".
pub const PROBE: &str = r#"(module
  (import "wasi_snapshot_preview1" "fd_write" (func $fd_write (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (global $seen (mut i32) (i32.const 0))
  (data (i32.const 100) "none")
  (data (i32.const 200) "seen")
  (func (export "_start")
    (if (global.get $seen)
      (then (i32.store (i32.const 0) (i32.const 200)))
      (else (i32.store (i32.const 0) (i32.const 100))))
    (i32.store (i32.const 4) (i32.const 4))
    (drop (call $fd_write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 40)))
    (global.set $seen (i32.const 1))))"#;

/// Recurses until the wasm stack limit.
pub const RECURSE: &str = r#"(module
  (func $f (call $f))
  (func (export "_start") (call $f)))"#;

/// Asks the host to open a file on descriptor 3 (no preopen exists) and exits with the errno.
pub const OPEN_HOST_FILE: &str = r#"(module
  (import "wasi_snapshot_preview1" "path_open" (func $path_open (param i32 i32 i32 i32 i32 i64 i64 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
  (memory (export "memory") 1)
  (data (i32.const 100) "/etc/passwd")
  (func (export "_start")
    (call $exit (call $path_open (i32.const 3) (i32.const 0) (i32.const 100) (i32.const 11)
                  (i32.const 0) (i64.const 0) (i64.const 0) (i32.const 0) (i32.const 400)))))"#;

/// Exits with the number of environment variables the host passes in.
pub const ENV_COUNT: &str = r#"(module
  (import "wasi_snapshot_preview1" "environ_sizes_get" (func $sizes (param i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
  (memory (export "memory") 1)
  (func (export "_start")
    (drop (call $sizes (i32.const 0) (i32.const 4)))
    (call $exit (i32.load (i32.const 0)))))"#;

/// Fetches `url` through the egress host function and exits with the HTTP status, or with the
/// negated error code when the fetch was refused or failed. Body bytes go to stdout.
pub fn fetch_wat(url: &str) -> String {
    format!(
        r#"(module
  (import "wasi_snapshot_preview1" "fd_write" (func $fd_write (param i32 i32 i32 i32) (result i32)))
  (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
  (import "tascloud_egress" "fetch" (func $fetch (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 2)
  (data (i32.const 0) "{url}")
  (func (export "_start")
    (local $n i32)
    (local.set $n (call $fetch (i32.const 0) (i32.const {len}) (i32.const 1024) (i32.const 65536)))
    (if (i32.lt_s (local.get $n) (i32.const 0))
      (then (call $exit (i32.sub (i32.const 0) (local.get $n)))))
    (i32.store (i32.const 2000) (i32.const 1026))
    (i32.store (i32.const 2004) (i32.sub (local.get $n) (i32.const 2)))
    (drop (call $fd_write (i32.const 1) (i32.const 2000) (i32.const 1) (i32.const 2008)))
    (call $exit (i32.load16_u (i32.const 1024)))))"#,
        url = url,
        len = url.len()
    )
}

/// Runs one request through a backend and returns every event, after the exec has finished.
pub fn run_req(
    b: &WasmBackend,
    req: ExecRequest,
) -> Result<Vec<ExecEvent>, computer_exec::ExecError> {
    let log = EventLog::new(LogConfig::default());
    let ctx = ExecContext {
        tenant: "t".into(),
        exec_id: ExecId::random().unwrap(),
        token_id: "tok".into(),
        computer: None,
        epoch: 0,
    };
    let h = computer_exec::ExecBackend::start(b, &ctx, req, log.clone())?;
    let _ = h.wait(std::time::Duration::from_secs(30));
    log.wait_done(std::time::Duration::from_secs(30));
    Ok(log.read_from(0, 100_000).events)
}

pub fn terminal(ev: &[ExecEvent]) -> computer_exec::ExecEventBody {
    ev.last().expect("events").body.clone()
}
