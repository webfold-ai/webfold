//! The WASM tier: exec-only isolation for sandbox code and tool calls.
//!
//! A request names a WebAssembly *command* module by its SHA-256 (`argv[0] = sha256:<hex>`), its
//! arguments, stdin and environment. The module runs in a fresh instance under [`wasmtime`] with:
//!
//! * **CPU**: fuel (an instruction budget, deterministic) and an epoch-based wall-clock deadline
//!   (ticks every [`engine::TICK`]); cancellation is observed on the same tick.
//! * **Memory**: a per-store [`wasmtime::ResourceLimiter`] (linear memory, tables, instances) and a
//!   pooling allocator with fixed slots; a denied growth is recorded and classified as out-of-memory.
//! * **Stack**: `max_wasm_stack`, classified as a stack overflow.
//! * **Output**: stdout and stderr share one byte budget ([`computer_exec::EventLog`]); past it the
//!   guest is stopped and the exec ends `cancelled output_limit`.
//! * **Capabilities**: WASI preview 1 with *nothing* granted by default: no host files, no host
//!   environment, no sockets, a monotonic clock only, and an import gate that refuses any module
//!   importing a function outside the granted set. A profile may grant one preopen (a scratch
//!   directory or a read-only host directory) and an HTTP egress allow-list ([`egress`]).
//!
//! It is exec-only: there is no display, no desktop and no human to take over (a WASM guest cannot
//! run Xvfb or a window system). See `docs/desktop/computers/wasm.md` for the design decision (embedding
//! `wasmtime` rather than running Spin), what is enforced and tested, and what is documented-only.
//!
//! `unsafe` is forbidden here. Module artifacts are compiled from bytes and never deserialised from
//! a precompiled blob, because `wasmtime::Module::deserialize` is `unsafe`.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod backend;
pub mod egress;
pub mod engine;
mod host;
mod run;

pub use backend::{Preopen, Profile, WasmBackend, DEFAULT_CPU_SECONDS, DEFAULT_MEMORY_MIB};
pub use engine::{EngineConfig, WasmEngine};
pub use run::TrapKind;
