# The page interpreter: limits and speed

webfold runs page JavaScript in its own tree-walking interpreter (`src/cdp/pw/`). This page states what bounds it, what
those bounds are derived from, and how fast it is. Nothing here is a "known limit" to be accepted: each bound below is a
decision with a number behind it, and the numbers are measured.

## Limits

| What | Limit | Where | What happens past it |
|---|---|---|---|
| Time of one entry into script | 30 s of wall clock by default; `WEBFOLD_JS_BUDGET_MS` or `Engine::set_js_budget_ms`; `0` = none | `budget.rs` | the run is aborted with the error `Script execution budget exceeded`; page code cannot catch it |
| Steps, iterations of a loop | none (the old `MAX_STEPS = 3,000,000`, about 500,000 loop iterations, is gone; a step counter remains for the CPU profiler and to pace the clock) | `eval.rs` | |
| Regular-expression steps | 50,000,000 per match, and the same deadline | `jsre.rs` | the run is aborted like any other budget overrun (it used to be a silent "no match") |
| JavaScript call depth | 10,000 (`DEFAULT_MAX_CALL_DEPTH`; `WEBFOLD_JS_MAX_DEPTH` overrides it, for measuring) | `stack.rs` | `RangeError: Maximum call stack size exceeded`, catchable |
| Native stack of an entry | 512 MiB of virtual stack | `stack.rs` | a guard on the stack pointer turns exhaustion into the same `RangeError` |
| Parser nesting | 2,000 levels (about 1,000 nested brackets) and chains of 5,000 links; or a nearly used up stack | `parse.rs` | `SyntaxError` |
| `JSON.parse`, `JSON.stringify` | 5,000 levels, or a nearly used up stack | `json.rs` | `RangeError` |
| `toString` of nested arrays, `flat`, a `JSON` reviver | 5,000 levels (`MAX_NEST`) | `eval.rs`, `stdlib.rs` | `RangeError` (a self-containing array joins as an empty string, as in Chrome) |
| `structuredClone` | 500 levels | `globals.rs` | `RangeError` |
| Values returned to the client | 500 levels (`MAX_DETACH_DEPTH`), 1,000 in the plain-JSON converter, 1,000,000 nodes | `mod.rs` | `RangeError` / error |
| One `ArrayBuffer` | 256 MiB | `bytes.rs` | `RangeError` |
| All live `ArrayBuffer`s | 1 GiB (per interpreting thread: the count follows a script across the entry's thread) | `bytes.rs` | `RangeError` |
| Array length, string length | `MAX_ARRAY_LEN`, `MAX_STRING_LEN` | `builtins.rs` | `RangeError` |

### The time budget

Every top-level entry gets its own budget: a `Runtime.evaluate` or `callFunctionOn`, each script of a document, each of
the `readystatechange` / `DOMContentLoaded` / `load` dispatches, each timer callback, an event dispatch, a microtask drain.
A nested wait inside one (an `await` that spins timers) spends the budget of the run that waits.

The evaluator counts steps in a `u64` (kept for the CPU profiler) and reads the clock only when the count reaches the
next multiple of 4,096, so the cost per step is one increment and one compare. Past the deadline the run ends with
`Ctl::Abort`, a control signal that is not a JavaScript exception: `try/catch` does not see it, and a `finally` block is
aborted at its first step (the abort is sticky until the next entry resets the budget). The CDP client sees an uncaught
`Error` with the text `Script execution budget exceeded` and the page and session stay usable.

### The call depth, and what it costs in native stack

A JavaScript call is a chain of Rust frames, so the call depth is bounded by the native stack. Measured with
`cargo test --test interp_limits measure_stack_cost -- --ignored --nocapture` (the depth limit lifted, the stack guard
counting how deep a recursion gets on the 512 MiB entry stack):

STACK_TABLE

The limit of 10,000 is Chrome's order of magnitude (about 10,800 frames). The worst shape measured in a debug build,
`[1].map(cb)` recursion at about 43 KB per level, uses 430 MB of the 508 MB below the guard at 10,000 levels, a margin of
about 18%; the other shapes and the optimised build have more. A recursion through still fatter frames is stopped earlier
by the guard, with the same `RangeError`. The stack is virtual: the kernel commits a page when it is touched, so only the
levels a script actually reaches cost memory (about 230 MB at 10,000 levels of a trivial function in a debug build, a
fraction of that optimised).

Every entry into the interpreter (`on_big_stack` in `stack.rs`) runs on a thread with that stack, because the threads that
call it (tokio workers, test threads) have 2 MiB. If a 512 MiB stack cannot be mapped, 64 MiB and 16 MiB are tried, and
last of all the entry runs where it is, with a guard computed from that thread's real stack, so deep recursion degrades to
a `RangeError` and never to a crash.

### Hostile nesting

Every recursion a page controls checks the stack pointer as well as its own depth cap, so a page can lower the depth the
engine reaches but cannot overflow the native stack: the parser (`SyntaxError`), `JSON.parse` / `JSON.stringify`,
`toString` of nested arrays, `flat`, `structuredClone`, the converters of results for the client, and the regex matcher.
Freeing is bounded too: `Obj` and `Scope` count their drop depth and, past 64 levels, put what they hold on a list that
the outermost drop empties in a loop, so a page that builds a structure a million levels deep and lets go of it (or
closes) cannot overflow the thread that frees it.

## Speed

Benchmarks: `cargo test --test interp_bench -- --ignored --nocapture` (`tests/interp_bench.rs`). Times are CPU
milliseconds of the process (wall time is noise on a busy machine), debug build, through `Runtime.evaluate`.

BENCH_TABLE

### Where the time went

TIME_NOTES

### Variable storage: four designs, measured

VARS_NOTES
