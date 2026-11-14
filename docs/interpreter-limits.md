# The page interpreter: limits and speed

webfold runs page JavaScript in its own tree-walking interpreter (`src/cdp/pw/`). This page states what bounds it, what
those bounds are derived from, and how fast it is. Nothing here is a "known limit" to be accepted: each bound below is a
decision with a number behind it, and the numbers are measured.

## Limits

| What | Limit | Where | What happens past it |
|---|---|---|---|
| Time of one entry into script | 30 s of wall clock by default; `WEBFOLD_JS_BUDGET_MS` or `Engine::set_js_budget_ms`; `0` = none | `budget.rs` | the run is aborted with the error `Script execution budget exceeded`; page code cannot catch it |
| Steps, iterations of a loop | none (the old `MAX_STEPS = 3,000,000`, about 500,000 loop iterations, is gone; a step counter remains for the CPU profiler and to pace the clock) | `interp.rs` | |
| Regular-expression steps | 50,000,000 per match, and the same deadline | `jsre.rs` | the run is aborted like any other budget overrun (it used to be a silent "no match") |
| JavaScript call depth | 10,000 (`DEFAULT_MAX_CALL_DEPTH`; `WEBFOLD_JS_MAX_DEPTH` overrides it, for measuring) | `stack.rs` | `RangeError: Maximum call stack size exceeded`, catchable |
| Native stack of an entry | 512 MiB of virtual stack | `stack.rs` | a guard on the stack pointer turns exhaustion into the same `RangeError` |
| Parser nesting | 2,000 levels (about 1,000 nested brackets) and chains of 5,000 links; or a nearly used up stack | `parse.rs` | `SyntaxError` |
| `JSON.parse`, `JSON.stringify` | 5,000 levels, or a nearly used up stack | `json.rs` | `RangeError` |
| `toString` of nested arrays, `flat`, a `JSON` reviver | 5,000 levels (`MAX_NEST`) | `interp.rs`, `stdlib.rs` | `RangeError` (a self-containing array joins as an empty string, as in Chrome) |
| `structuredClone` | 500 levels | `globals.rs` | `RangeError` |
| Values returned to the client | 500 levels (`MAX_DETACH_DEPTH`), 1,000 in the plain-JSON converter, 1,000,000 nodes | `mod.rs` | `RangeError` / error |
| One `ArrayBuffer` | 256 MiB | `bytes.rs` | `RangeError` |
| All live `ArrayBuffer`s | 1 GiB (per interpreting thread: the count follows a script across the entry's thread) | `bytes.rs` | `RangeError` |
| Array length | 16,777,216 elements (`MAX_ARRAY_LEN`, 256 MiB of values), for `new Array(n)`, `length =`, index writes and `push` / `unshift` | `builtins.rs`, `stdlib.rs` | `RangeError: Invalid array length` (it was 4,194,304, and `push` was not checked at all) |
| String length | 16,777,216 characters (`MAX_STRING_LEN`) | `builtins.rs` | `RangeError: Invalid string length` |
| Memory of one entry | the resident set of the process may grow by 3 GiB during one entry (`WEBFOLD_JS_MEMORY_MB`; `0` = none; Linux, where `/proc/self/statm` tells) | `budget.rs`, `interp.rs` | the run is aborted with `Script execution memory limit exceeded`, like the time budget (not catchable) |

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

| shape of the recursion | native stack per level (release build) | depth reached on 512 MiB |
|---|---|---|
| `function f(){f()}` | 3,177 bytes | 168,994 |
| arrow with an argument | 3,774 bytes | 142,273 |
| method call `this.m()` | 3,628 bytes | 147,964 |
| through `[1].map(cb)` | 4,999 bytes | 107,393 |
| through `new C()` | 3,112 bytes | 172,497 |

The limit of 10,000 is Chrome's order of magnitude (about 10,800 frames). In the optimised build the fattest shape
measured, `[1].map(cb)` at about 5 KB per level, uses 50 MB of the 512 MB at 10,000 levels (a debug build needs about
43 KB per level for the same shape, 430 MB, which still fits). A recursion through still fatter frames is stopped
earlier by the guard, with the same `RangeError`. The stack is virtual: the kernel commits a page when it is touched,
so only the levels a script actually reaches cost memory. A generator body or async function runs on a stack of its
own (`coro.rs`) with its own guard, so the same `RangeError` ends a runaway recursion inside one.

Every entry into the interpreter (`on_big_stack` in `stack.rs`) runs on a thread with that stack, because the threads that
call it (tokio workers, test threads) have 2 MiB. If a 512 MiB stack cannot be mapped, 64 MiB and 16 MiB are tried, and
last of all the entry runs where it is, with a guard computed from that thread's real stack, so deep recursion degrades to
a `RangeError` and never to a crash.

### Memory

The time budget does not bound memory by itself: a loop that allocates for 30 s takes gigabytes. Three things bound it.

1. **Closures do not leak.** Scopes, objects and closures are reference counted, and a closure holds the scope it was made
   in, so a scope that holds a closure of its own (`const f = () => x;` in a loop body, a local helper in a function) is a
   reference cycle. Before this change each such scope stayed for good: measured on this branch before `cycles.rs`, one
   closure per iteration of a loop leaked 858 MB over 1,000,000 iterations (about 860 bytes per iteration), a loop that
   also builds an object 1.4 GB, a function that makes a local closure 0.94 GB over 1,000,000 calls. `cycles.rs` does bounded trial deletion when the interpreter
   leaves a scope (a block, a call, a loop, a `catch`) that something still references: it walks the objects and scopes
   that hang off the scope's bindings (at most 48 nodes), counts the references that come from inside, and when nothing
   outside holds the scope or anything that reaches it, drops its bindings. A neighbourhood it cannot decide on (too big,
   a class, a binding in use) is left alone, so it frees only what is provably unreachable. After it, the same loops
   grow the resident set by 0 to 36 KiB over 1,000,000 iterations in every shape tested (`tests/interp_memory.rs`), and
   1,000,000 iterations take 0.55 s to 1.0 s instead of 1.4 s to 2.2 s.
2. **Length caps.** Arrays and strings stop at 16,777,216 elements or characters; `push` and `unshift` were not checked
   and now are.
3. **A memory allowance per entry.** What nothing reclaims (an object that points to itself) is bounded by comparing the
   resident set with its size at the start of the entry every 32,768 steps: growth past 3 GiB aborts the run with
   `Script execution memory limit exceeded`. Measured with a 512 MiB allowance, a loop of `o.self = o` objects stops after
   0.45 to 0.9 s with the resident set 513 MiB higher. The allowance is process wide: another thread that allocates
   during the entry counts against it, and where the platform gives no resident size (not Linux) it is not enforced.

### Hostile nesting

Every recursion a page controls checks the stack pointer as well as its own depth cap, so a page can lower the depth the
engine reaches but cannot overflow the native stack: the parser (`SyntaxError`), `JSON.parse` / `JSON.stringify`,
`toString` of nested arrays, `flat`, `structuredClone`, the converters of results for the client, and the regex matcher.
Freeing is bounded too: `Obj` and `Scope` count their drop depth and, past 64 levels, put what they hold on a list that
the outermost drop empties in a loop, so a page that builds a structure a million levels deep and lets go of it (or
closes) cannot overflow the thread that frees it.

## Speed

Benchmarks: `cargo test --release --test interp_bench -- --ignored --nocapture` (`tests/interp_bench.rs`; `BENCH_ONLY=c:`
runs one, `BENCH_N` sets the element count of `c`). Times are CPU milliseconds of the process (wall time is noise on a busy
machine), through `Runtime.evaluate`.

Machine: the shared 4-core build host with other agents running (CPU milliseconds are the process's own, so they move
little, but absolute numbers are indicative). Release build of both trees, same `tests/interp_bench.rs`. "main" is
`origin/main` at 8c6dda4 (wall-clock budget and 10,000 call depth already merged there), "now" is this branch. Three runs
of "now" were within 5% of each other (the table gives the first).

| benchmark | main (cpu ms) | now (cpu ms) | speed-up | iterations per second now |
|---|---:|---:|---:|---:|
| a: `for` loop, `s+=i`, 1e6 | 720 | 181 | 4.0x | 5.5 million |
| b: loop calling `f(i)`, 1e6 | 1,830 | 530 | 3.5x | 1.9 million calls |
| c: array `push` and index, 50,000 elements | 9,594 | 31 | 310x | 1.6 million elements |
| c: array `push` and index, 1,000,000 elements | did not finish in 20 s (about 1 hour by the 50,000 figure) | 615 | | 1.6 million |
| d: string concat, 100,000 | 448 | 312 | 1.4x | |
| e: object property get and set, 1e6 | 987 | 298 | 3.3x | 3.4 million |
| f: recursive `fib(25)` (242,785 calls) | 344 | 136 | 2.5x | 1.8 million calls |
| g: `arr.reduce` over 500,000 | 254 | 140 | 1.8x | |
| h: closure reads three outer variables, 1e6 | 1,965 | 512 | 3.8x | 2.0 million calls |
| i: loop over global variables, 1e6 | 556 | 177 | 3.1x | 5.6 million |
| j: twelve locals in a hot function, 1e6 | 5,148 | 1,750 | 2.9x | 0.6 million calls |
| k: Map of 200,000 whole-number keys, set and get | did not finish in 20 s (14.7 s for the `set` half alone) | 238 | | |

What that makes of the old complaint: the step cap was 3,000,000 steps, about 500,000 loop iterations, and is gone on
`main` already. With the time budget alone, `main` runs about 41 million simple iterations in the 30 s default (1.4
million per second); this branch runs about 165 million (5.5 million per second). Loops of 12,000,000 iterations take
1.5 s to 2.4 s in the three loop shapes (`tests/interp_limits.rs`).

### Where the time went

- **Variable lookup.** Every scope was a `HashMap<Rc<str>, V>` hashed with SipHash, and a read of an outer variable
  hashed the name once per scope on the way out. Now a scope is a `Vec` of bindings in declaration order and an
  identifier in the source remembers `(scopes up, index)` of the binding its last lookup found; the name stored beside
  the slot is compared first (a pointer comparison, names are interned when parsed), so a stale hint is never believed.
  Benchmarks a, b, e, h, i, j are mostly this.
- **Array `push`** copied the array on every call (`array_items()` before the method ran): quadratic. It, `pop`, `shift`
  and `unshift` now work on the array where it is. `shift` and `unshift` are still O(n) (a memmove of the elements).
- **Hash indexes.** Maps, Sets and objects of more than 16 entries keep a hash index beside the insertion-ordered
  vector (`hindex.rs`). Two defects made it quadratic: the hasher kept a whole number's information in the high bits
  (the `f64` bit pattern of 5 is `0x4014...` with 36 low zero bits) so 200,000 integer keys landed in a few buckets, fixed
  by a splitmix64 finaliser; and `kind_tag`, `wrapped` and the property lookups scanned an object's properties linearly
  on every write, so inserting n keys cost n^2 (fixed by asking the index). Deleting an entry updates the index in one
  pass over it instead of dropping it, so a delete is a memmove plus one pass, not a rebuild. Measured: 1,000,000 whole
  number keys into a Map and a Set, then read back, 2.5 s; 3 x 200,000 keys with 1,000 deletions each, 0.8 s.
- **Operators and `a[i]`, `o.name`** on numbers, strings, arrays and plain objects take a path that does not build a key
  string or clone an element list (`coerce.rs`, `plain.rs`, `strfast.rs`).
- **Frozen arrays** take no element writes or `push` (they did: `Object.freeze([1,2])[0] = 9` changed the array), and
  `fns[0]()` calls the element.

Still O(n) per operation, measured: appending to a string (`s += 'x'` copies the string: 200,000 appends 1.7 s, 400,000
appends 5.8 s, so about 1,000,000 appends to one string run into the 30 s budget), and `Array.prototype.shift` /
`unshift` on a large array (a memmove of 16 bytes per element: about 3 ms per `shift` of a 2,000,000-element array).
Making them O(1) needs a rope or a deque behind `V::Str` and `Kind::Array`; this change does not do it.

### Variable storage: four designs, measured

The storage of a scope's bindings was chosen by measurement. `tools/interp_vars_storage.rs` is a standalone program
(`rustc -O`, no webfold code) that builds the scope chain of a call (4 names) in a loop body (2) in a function (6) in a
module (300), and does 20,000,000 lookups of the names a script would read. Nanoseconds per lookup, shared 4-core host,
lower is better:

| design | innermost scope | three scopes out | global of 300 names | mixed |
|---|---:|---:|---:|---:|
| 1 `HashMap<Rc<str>, V>`, SipHash (what `main` has) | 24.8 | 45.6 | 67.0 | 39.8 |
| 2 the same with an Fx-style hasher | 34.5 | 81.2 | 100.7 | 62.4 |
| 3 `Vec` scanned by name, no hint | 7.1 | 36.1 | 351.2 | 107.1 |
| 5 apeiron `Table<String, V>` (the DOM attribute store) | 8.9 | 29.5 | 36.7 | 22.2 |
| 4 `Vec` of slots and an identifier hint (kept) | 3.6 | 4.3 | 4.6 | 4.4 |

The hint design wins every case, by 2x on the innermost scope and 6x to 80x elsewhere, and its cost does not depend on
how far out the variable is or how many names the global scope has. End to end it is most of the 2.5x to 4x of the table
above: `interp_bench` a, b, e, h, i, j. The index of a big frame (the global scope) is the Fx map of design 2, used by
by-name access (`get`, `set`, the debugger, class machinery), which the hint does not serve.

A hint can only be wrong when a nearer binding of the same name appears after the identifier was first resolved. Page
code cannot do that here: `let`, `const` and `class` read before their declaration are a `ReferenceError` in JavaScript, a
`var` is hoisted at entry, and `eval` runs in the global scope only (direct `eval` that declares into the calling
function is not supported, which is a limit of its own). The two shapes that change a chain (the per-iteration copy of a
`for (let ...)` scope, a fresh scope per item) keep its shape. `tests/interp_fastpaths.rs` holds 57 expressions aimed at
those cases, with the answers of V8, and all agree.
