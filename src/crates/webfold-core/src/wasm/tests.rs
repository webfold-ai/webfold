use super::*;

fn leb_u32(mut v: u32, out: &mut Vec<u8>) {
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

/// Signed LEB128 — for `i32.const` immediates. Hand-computing these bytes for anything but
/// the smallest values is exactly the kind of arithmetic that's easy to get subtly wrong;
/// this is the same reasoning as the unsigned encoder above.
fn leb_i32(mut v: i32, out: &mut Vec<u8>) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7; // arithmetic (sign-extending) shift
        let sign_bit_set = byte & 0x40 != 0;
        if (v == 0 && !sign_bit_set) || (v == -1 && sign_bit_set) {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
}

fn section(id: u8, content: Vec<u8>) -> Vec<u8> {
    let mut out = vec![id];
    leb_u32(content.len() as u32, &mut out);
    out.extend(content);
    out
}

fn func_type(params: &[u8], results: &[u8]) -> Vec<u8> {
    let mut out = vec![0x60];
    leb_u32(params.len() as u32, &mut out);
    out.extend_from_slice(params);
    leb_u32(results.len() as u32, &mut out);
    out.extend_from_slice(results);
    out
}

fn export_entry(name: &str, kind: u8, idx: u32) -> Vec<u8> {
    let mut out = vec![];
    leb_u32(name.len() as u32, &mut out);
    out.extend_from_slice(name.as_bytes());
    out.push(kind);
    leb_u32(idx, &mut out);
    out
}

/// Assemble a single-function module: one func type, one function (type index 0), exported
/// under `export_name`, with the given declared locals (beyond its params) and code body.
fn one_func_module(
    params: &[u8],
    results: &[u8],
    locals: &[u8],
    code: &[u8],
    export_name: &str,
) -> Vec<u8> {
    let mut module = b"\0asm\x01\x00\x00\x00".to_vec();

    module.extend(section(1, {
        let mut c = vec![1u8];
        c.extend(func_type(params, results));
        c
    }));
    module.extend(section(3, vec![1, 0])); // one function, type index 0
    module.extend(section(7, {
        let mut c = vec![1u8];
        c.extend(export_entry(export_name, 0x00, 0));
        c
    }));
    module.extend(section(10, {
        let mut body = vec![];
        leb_u32(locals.len() as u32, &mut body); // n local-decl groups (one per byte here — fine for these small tests)
        for &t in locals {
            leb_u32(1, &mut body); // count = 1
            body.push(t);
        }
        body.extend_from_slice(code);
        let mut c = vec![1u8];
        leb_u32(body.len() as u32, &mut c);
        c.extend(body);
        c
    }));
    module
}

const I32: u8 = 0x7F;

#[test]
fn adds_two_i32_params() {
    // (func (param i32 i32) (result i32) local.get 0; local.get 1; i32.add)
    let code = [0x20, 0x00, 0x20, 0x01, 0x6A, 0x0B];
    let bytes = one_func_module(&[I32, I32], &[I32], &[], &code, "add");
    let module = Module::parse(&bytes).expect("module parses");
    let mut inst = Instance::instantiate(module, HashMap::new()).expect("instantiates"); // LOOP-EXEMPT: see import above
    let result = inst
        .call("add", &[WasmValue::I32(17), WasmValue::I32(25)])
        .unwrap();
    assert_eq!(result, vec![WasmValue::I32(42)]);
}

#[test]
fn loop_with_br_if_sums_down_to_one() {
    // (func (param $n i32) (result i32)
    //   (local $acc i32)
    //   (loop
    //     local.set $acc (i32.add (local.get $acc) (local.get $n))
    //     local.set $n (i32.sub (local.get $n) (i32.const 1))
    //     (br_if 0 (local.get $n))
    //   )
    //   local.get $acc)
    // Proves control flow (loop/br_if) and the precomputed jump table both work — this is
    // exactly the shape (a tight numeric loop) a proof-of-work-style challenge computes.
    let code = [
        0x03, 0x40, // loop (empty blocktype)
        0x20, 0x01, // local.get acc
        0x20, 0x00, // local.get n
        0x6A, // i32.add
        0x21, 0x01, // local.set acc
        0x20, 0x00, // local.get n
        0x41, 0x01, // i32.const 1
        0x6B, // i32.sub
        0x21, 0x00, // local.set n
        0x20, 0x00, // local.get n
        0x0D, 0x00, // br_if 0
        0x0B, // end (loop)
        0x20, 0x01, // local.get acc
        0x0B, // end (function)
    ];
    let bytes = one_func_module(&[I32], &[I32], &[I32], &code, "sum_down");
    let module = Module::parse(&bytes).expect("module parses");
    let mut inst = Instance::instantiate(module, HashMap::new()).expect("instantiates"); // LOOP-EXEMPT: see import above
                                                                                         // 5 + 4 + 3 + 2 + 1 = 15
    let result = inst.call("sum_down", &[WasmValue::I32(5)]).unwrap();
    assert_eq!(result, vec![WasmValue::I32(15)]);
}

#[test]
fn if_else_selects_branch() {
    // (func (param i32) (result i32) (if (result i32) (local.get 0) (then i32.const 1) (else i32.const 0)))
    let code = [
        0x20, 0x00, // local.get 0
        0x04, I32, // if (result i32)
        0x41, 0x01, //   i32.const 1
        0x05, // else
        0x41, 0x00, //   i32.const 0
        0x0B, // end (if)
        0x0B, // end (function)
    ];
    let bytes = one_func_module(&[I32], &[I32], &[], &code, "is_nonzero");
    let module = Module::parse(&bytes).expect("module parses");
    let mut inst = Instance::instantiate(module, HashMap::new()).expect("instantiates"); // LOOP-EXEMPT: see import above
    assert_eq!(
        inst.call("is_nonzero", &[WasmValue::I32(7)]).unwrap(),
        vec![WasmValue::I32(1)]
    );
    assert_eq!(
        inst.call("is_nonzero", &[WasmValue::I32(0)]).unwrap(),
        vec![WasmValue::I32(0)]
    );
}

#[test]
fn memory_store_then_load_round_trips() {
    // (func (result i32) i32.const 0; i32.const 12345; i32.store; i32.const 0; i32.load)
    let mut code = vec![0x41];
    leb_i32(0, &mut code); // i32.const 0 (address)
    code.push(0x41);
    leb_i32(12345, &mut code); // i32.const 12345 (value)
    code.extend([0x36, 0x02, 0x00]); // i32.store align=2 offset=0
    code.push(0x41);
    leb_i32(0, &mut code); // i32.const 0 (address)
    code.extend([0x28, 0x02, 0x00]); // i32.load align=2 offset=0
    code.push(0x0B); // end

    let mut module_bytes = b"\0asm\x01\x00\x00\x00".to_vec();
    module_bytes.extend(section(1, {
        let mut c = vec![1u8];
        c.extend(func_type(&[], &[I32]));
        c
    }));
    module_bytes.extend(section(3, vec![1, 0]));
    module_bytes.extend(section(5, vec![0x01, 0x00, 0x01])); // 1 memory: flags=0 (no max), min=1 page
    module_bytes.extend(section(7, {
        let mut c = vec![1u8];
        c.extend(export_entry("roundtrip", 0x00, 0));
        c
    }));
    module_bytes.extend(section(10, {
        let mut body = vec![0u8]; // 0 local-decl groups
        body.extend_from_slice(&code);
        let mut c = vec![1u8];
        leb_u32(body.len() as u32, &mut c);
        c.extend(body);
        c
    }));

    let module = Module::parse(&module_bytes).expect("module parses");
    let mut inst = Instance::instantiate(module, HashMap::new()).expect("instantiates"); // LOOP-EXEMPT: see import above
    assert_eq!(
        inst.call("roundtrip", &[]).unwrap(),
        vec![WasmValue::I32(12345)]
    );
}

#[test]
fn rejects_bad_magic() {
    match Module::parse(&[0, 1, 2, 3, 1, 0, 0, 0]) {
        Err(e) => assert!(e.contains("magic"), "wrong error: {e}"),
        Ok(_) => panic!("expected an error for bad magic"),
    }
}

#[test]
fn host_import_is_callable_from_wasm() {
    // (func (import "env" "double") (param i32) (result i32))
    // (func (export "twice") (param i32) (result i32) local.get 0; call 0)
    let mut module_bytes = b"\0asm\x01\x00\x00\x00".to_vec();
    module_bytes.extend(section(1, {
        let mut c = vec![1u8];
        c.extend(func_type(&[I32], &[I32]));
        c
    }));
    module_bytes.extend(section(2, {
        let mut c = vec![1u8]; // 1 import
        leb_u32(3, &mut c);
        c.extend(b"env");
        leb_u32(6, &mut c);
        c.extend(b"double");
        c.push(0x00); // func import
        leb_u32(0, &mut c); // type index 0
        c
    }));
    module_bytes.extend(section(3, vec![1, 0])); // one local function, type 0
    module_bytes.extend(section(7, {
        let mut c = vec![1u8];
        c.extend(export_entry("twice", 0x00, 1));
        c
    }));
    let code = [0x20, 0x00, 0x10, 0x00, 0x0B]; // local.get 0; call 0 (the import); end
    module_bytes.extend(section(10, {
        let mut body = vec![0u8];
        body.extend_from_slice(&code);
        let mut c = vec![1u8];
        leb_u32(body.len() as u32, &mut c);
        c.extend(body);
        c
    }));

    let module = Module::parse(&module_bytes).expect("module parses");
    let mut imports: HashMap<String, HostFn> = HashMap::new(); // LOOP-EXEMPT: see import above
    imports.insert(
        "env.double".to_string(),
        Box::new(|args: &[WasmValue]| Ok(vec![WasmValue::I32(args[0].as_i32().unwrap() * 2)])),
    );
    let mut inst = Instance::instantiate(module, imports).expect("instantiates");
    assert_eq!(
        inst.call("twice", &[WasmValue::I32(21)]).unwrap(),
        vec![WasmValue::I32(42)]
    );
}

/// Build a one-function module `(func (export "g") (result i32) <code>)` whose memory
/// section declares `min`/`max` pages (a `max` of `None` emits flags=0, no maximum).
fn grow_module(min: u32, max: Option<u32>, code: &[u8]) -> Vec<u8> {
    let mut m = b"\0asm\x01\x00\x00\x00".to_vec();
    m.extend(section(1, vec![0x01, 0x60, 0x00, 0x01, I32])); // () -> i32
    m.extend(section(3, vec![0x01, 0x00])); // one function, type 0
    m.extend(section(5, {
        let mut c = vec![0x01u8];
        match max {
            Some(mx) => {
                c.push(0x01);
                leb_u32(min, &mut c);
                leb_u32(mx, &mut c);
            }
            None => {
                c.push(0x00);
                leb_u32(min, &mut c);
            }
        }
        c
    }));
    m.extend(section(7, {
        let mut c = vec![0x01u8];
        c.extend(export_entry("g", 0x00, 0));
        c
    }));
    m.extend(section(10, {
        let mut body = vec![0u8];
        body.extend_from_slice(code);
        let mut c = vec![0x01u8];
        leb_u32(body.len() as u32, &mut c);
        c.extend(body);
        c
    }));
    m
}

/// RT-04: a module declaring `max = 0` has no growable memory, so `memory.grow(1)` must
/// yield -1. Before the fix the declared maximum was discarded at instantiate
/// (`_mem_max`) and `memory.grow` reported the old size unconditionally, so the grow
/// "succeeded" past a declared ceiling of zero.
#[test]
fn memory_grow_past_declared_maximum_returns_minus_one() {
    // i32.const 1; memory.grow 0
    let code = [0x41, 0x01, 0x40, 0x00, 0x0B];
    let module = Module::parse(&grow_module(0, Some(0), &code)).expect("module parses");
    let mut inst = Instance::instantiate(module, HashMap::new()).expect("instantiates"); // LOOP-EXEMPT: see import above
    assert_eq!(
        inst.call("g", &[]).unwrap(),
        vec![WasmValue::I32(-1)],
        "grow past a declared max of 0 must fail with -1"
    );
}

/// RT-04: the refusal must also leave the memory unchanged — reporting -1 while still
/// allocating would satisfy the return value but not the contract the module observes
/// through `memory.size`.
#[test]
fn refused_memory_grow_leaves_size_unchanged() {
    // i32.const 1; memory.grow 0; drop; memory.size 0
    let code = [0x41, 0x01, 0x40, 0x00, 0x1A, 0x3F, 0x00, 0x0B];
    let module = Module::parse(&grow_module(0, Some(0), &code)).expect("module parses");
    let mut inst = Instance::instantiate(module, HashMap::new()).expect("instantiates"); // LOOP-EXEMPT: see import above
    assert_eq!(
        inst.call("g", &[]).unwrap(),
        vec![WasmValue::I32(0)],
        "a refused grow must not change memory.size"
    );
}

/// RT-04: a negative delta is an unsigned 32-bit page count (WASM types the operand u32), so
/// -1 is a request for 2^32-1 pages, not a shrink. `delta.max(0)` collapsed it to a
/// zero-page grow that reported success; it must be refused instead.
#[test]
fn negative_grow_delta_is_refused_not_clamped() {
    // i32.const -1; memory.grow 0
    let code = [0x41, 0x7F, 0x40, 0x00, 0x0B];
    let module = Module::parse(&grow_module(0, Some(1), &code)).expect("module parses");
    let mut inst = Instance::instantiate(module, HashMap::new()).expect("instantiates"); // LOOP-EXEMPT: see import above
    assert_eq!(
        inst.call("g", &[]).unwrap(),
        vec![WasmValue::I32(-1)],
        "a negative delta is a huge unsigned count and must be refused, not clamped to 0"
    );
}

/// RT-04: growth WITHIN the declared maximum still succeeds and returns the previous size
/// in pages, so the new guard refuses only what it should.
#[test]
fn memory_grow_within_declared_maximum_succeeds() {
    // i32.const 1; memory.grow 0
    let code = [0x41, 0x01, 0x40, 0x00, 0x0B];
    let module = Module::parse(&grow_module(1, Some(2), &code)).expect("module parses");
    let mut inst = Instance::instantiate(module, HashMap::new()).expect("instantiates"); // LOOP-EXEMPT: see import above
    assert_eq!(
        inst.call("g", &[]).unwrap(),
        vec![WasmValue::I32(1)],
        "growing 1 -> 2 pages within a declared max of 2 returns the previous size, 1"
    );
}

/// RT-04: a module declaring no maximum is still bounded by the host cap, so a small
/// module cannot demand an unbounded allocation.
#[test]
fn declared_min_above_the_host_cap_is_rejected_before_allocating() {
    let code = [0x41, 0x00, 0x0B];
    let module =
        Module::parse(&grow_module(MAX_MEMORY_PAGES + 1, None, &code)).expect("module parses");
    let err = Instance::instantiate(module, HashMap::new()) // LOOP-EXEMPT: see import above
        .err()
        .expect("a min above the host cap must be rejected, not allocated");
    assert!(
        err.contains("exceeds the host limit"),
        "expected a host-limit refusal, got {err:?}"
    );
}

/// RT-04: `min` above the module's own declared `max` is invalid (the WASM validity rule)
/// and is rejected at instantiate rather than allocated.
#[test]
fn declared_min_above_declared_max_is_rejected() {
    let code = [0x41, 0x00, 0x0B];
    let module = Module::parse(&grow_module(4, Some(2), &code)).expect("module parses");
    let err = Instance::instantiate(module, HashMap::new()) // LOOP-EXEMPT: see import above
        .err()
        .expect("min above the declared max must be rejected");
    assert!(
        err.contains("exceeds its declared max"),
        "expected a declared-max refusal, got {err:?}"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// Phase 0 hardening: budget, depth, caps, typed errors, trapping conversions, fuzz.
// ─────────────────────────────────────────────────────────────────────────────

/// Assemble a module from already-encoded sections (id, content). The parser accepts sections in
/// any order, so the tests can place them where they are convenient.
fn assemble(sections: &[(u8, Vec<u8>)]) -> Vec<u8> {
    let mut m = b"\0asm\x01\x00\x00\x00".to_vec();
    for (id, content) in sections {
        m.extend(section(*id, content.clone()));
    }
    m
}

/// A function body with no declared locals.
fn body(code: &[u8]) -> Vec<u8> {
    let mut b = vec![0u8];
    b.extend_from_slice(code);
    b
}

/// Code section from already-built bodies (see `body`).
fn code_section(bodies: &[Vec<u8>]) -> (u8, Vec<u8>) {
    let mut c = vec![];
    leb_u32(bodies.len() as u32, &mut c);
    for b in bodies {
        leb_u32(b.len() as u32, &mut c);
        c.extend_from_slice(b);
    }
    (10, c)
}

/// Type section with the single signature `params -> results`.
fn type_section(params: &[u8], results: &[u8]) -> (u8, Vec<u8>) {
    let mut c = vec![1u8];
    c.extend(func_type(params, results));
    (1, c)
}

/// Sum-down loop from `loop_with_br_if_sums_down_to_one`. Five iterations cost about 54 steps.
fn sum_down_code() -> Vec<u8> {
    vec![
        0x03, 0x40, 0x20, 0x01, 0x20, 0x00, 0x6A, 0x21, 0x01, 0x20, 0x00, 0x41, 0x01, 0x6B, 0x21,
        0x00, 0x20, 0x00, 0x0D, 0x00, 0x0B, 0x20, 0x01, 0x0B,
    ]
}

#[test]
fn spinning_loop_hits_the_budget() {
    // (func (export "spin") (loop (br 0)))
    let code = [0x03, 0x40, 0x0C, 0x00, 0x0B, 0x0B];
    let module = Module::parse_typed(&one_func_module(&[], &[], &[], &code, "spin")).unwrap();
    let mut inst = Instance::instantiate_typed(module, HashMap::new()).unwrap();
    inst.set_step_limit(1_000);
    assert_eq!(inst.call_typed("spin", &[]), Err(WasmError::Budget));
    // The String entry point reports the same condition with its text.
    let err = inst.call("spin", &[]).unwrap_err();
    assert_eq!(err, "instruction budget exceeded");
}

#[test]
fn a_normal_function_fits_a_small_budget() {
    let code = [0x20, 0x00, 0x20, 0x01, 0x6A, 0x0B];
    let module = Module::parse(&one_func_module(&[I32, I32], &[I32], &[], &code, "add")).unwrap();
    let mut inst = Instance::instantiate(module, HashMap::new()).unwrap();
    inst.set_step_limit(10);
    assert_eq!(
        inst.call("add", &[WasmValue::I32(17), WasmValue::I32(25)])
            .unwrap(),
        vec![WasmValue::I32(42)]
    );
}

#[test]
fn budget_is_counted_per_instruction_and_refills_on_every_call() {
    let bytes = one_func_module(&[I32], &[I32], &[I32], &sum_down_code(), "sum_down");
    let mut inst = Instance::instantiate(Module::parse(&bytes).unwrap(), HashMap::new()).unwrap();
    // One call of sum_down(5) costs about 54 instructions, so a limit of 40 must stop it.
    inst.set_step_limit(40);
    assert_eq!(
        inst.call_typed("sum_down", &[WasmValue::I32(5)]),
        Err(WasmError::Budget)
    );
    // Three calls of about 54 each (162 in total) succeed only if each call starts with a
    // full budget again.
    inst.set_step_limit(60);
    for _ in 0..3 {
        assert_eq!(
            inst.call_typed("sum_down", &[WasmValue::I32(5)]).unwrap(),
            vec![WasmValue::I32(15)]
        );
    }
}

#[test]
fn budget_is_shared_by_wasm_calls_inside_one_top_level_call() {
    // type 0: () -> (); func 0 = spin; func 1 (export "outer") = call 0.
    let spin = body(&[0x03, 0x40, 0x0C, 0x00, 0x0B, 0x0B]);
    let outer = body(&[0x10, 0x00, 0x0B]);
    let module_bytes = assemble(&[
        type_section(&[], &[]),
        (3, vec![2, 0, 0]),
        (7, {
            let mut c = vec![1u8];
            c.extend(export_entry("outer", 0x00, 1));
            c
        }),
        code_section(&[spin, outer]),
    ]);
    let mut inst =
        Instance::instantiate(Module::parse(&module_bytes).unwrap(), HashMap::new()).unwrap();
    inst.set_step_limit(1_000);
    assert_eq!(inst.call_typed("outer", &[]), Err(WasmError::Budget));
}

/// Recursion with no base case:
/// `(func (export "rec") (param i32) (result i32) local.get 0; call 0)`.
/// Run on a thread with a normal 2 MiB stack, so a native overflow would abort the test binary.
#[test]
fn deep_recursion_stops_at_the_depth_cap_on_a_small_stack() {
    let outcome = std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(|| {
            let code = [0x20, 0x00, 0x10, 0x00, 0x0B];
            let bytes = one_func_module(&[I32], &[I32], &[], &code, "rec");
            let mut inst =
                Instance::instantiate(Module::parse(&bytes).unwrap(), HashMap::new()).unwrap();
            inst.call_typed("rec", &[WasmValue::I32(1)])
        })
        .unwrap()
        .join()
        .unwrap();
    assert_eq!(outcome, Err(WasmError::Depth));
}

/// Recursion that stops after `n` levels, so the test can sit just under and just over the cap
/// and check that the depth counter unwinds after a refused call.
#[test]
fn depth_counter_unwinds_after_a_refused_call() {
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(|| {
            // f(n) = if n != 0 then f(n - 1) else 7
            let code = [
                0x20, 0x00, // local.get 0
                0x04, I32, // if (result i32)
                0x20, 0x00, // local.get 0
                0x41, 0x01, // i32.const 1
                0x6B, // i32.sub
                0x10, 0x00, // call 0
                0x05, // else
                0x41, 0x07, // i32.const 7
                0x0B, // end (if)
                0x0B, // end (function)
            ];
            let bytes = one_func_module(&[I32], &[I32], &[], &code, "f");
            let mut inst =
                Instance::instantiate(Module::parse(&bytes).unwrap(), HashMap::new()).unwrap();
            let shallow = WasmValue::I32(10);
            let deep = WasmValue::I32(MAX_CALL_DEPTH as i32 + 5);
            assert_eq!(
                inst.call_typed("f", &[shallow]).unwrap(),
                vec![WasmValue::I32(7)]
            );
            assert_eq!(inst.call_typed("f", &[deep]), Err(WasmError::Depth));
            assert_eq!(
                inst.call_typed("f", &[shallow]).unwrap(),
                vec![WasmValue::I32(7)]
            );
        })
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn table_min_of_four_billion_is_rejected_before_allocating() {
    let mut c = vec![0x01, 0x70, 0x00];
    leb_u32(4_000_000_000, &mut c);
    let module = Module::parse_typed(&assemble(&[(4, c)])).unwrap();
    let err = Instance::instantiate_typed(module, HashMap::new())
        .err()
        .expect("a 4-billion-element table must be rejected");
    assert!(matches!(err, WasmError::Limit(_)), "got {err:?}");
    assert!(err.to_string().contains("table min"), "got {err}");
}

#[test]
fn element_segment_outside_the_table_is_a_trap_not_a_silent_drop() {
    // table min 1; element segment writes function 0 at offset -1 (an i32 read as unsigned).
    let mut m = one_func_module(&[], &[], &[], &[0x0B], "f");
    m.extend(section(4, vec![0x01, 0x70, 0x00, 0x01]));
    m.extend(section(9, vec![0x01, 0x00, 0x41, 0x7F, 0x0B, 0x01, 0x00]));
    let module = Module::parse_typed(&m).unwrap();
    let err = Instance::instantiate_typed(module, HashMap::new())
        .err()
        .expect("an element segment outside the table must fail");
    assert!(matches!(err, WasmError::Trap(_)), "got {err:?}");
}

#[test]
fn data_segment_outside_memory_is_a_trap_not_a_panic() {
    // memory: one page. data: two bytes at offset 65535, so the second byte is past the end.
    let mut data = vec![0x01, 0x00, 0x41];
    leb_i32(65535, &mut data);
    data.extend([0x0B, 0x02, 0xAA, 0xBB]);
    let m = assemble(&[(5, vec![0x01, 0x00, 0x01]), (11, data)]);
    let module = Module::parse_typed(&m).unwrap();
    let err = Instance::instantiate_typed(module, HashMap::new())
        .err()
        .expect("a data segment past the end of memory must fail");
    assert!(matches!(err, WasmError::Trap(_)), "got {err:?}");
}

#[test]
fn local_declarations_above_the_cap_are_refused() {
    fn with_local_count(count: u32) -> Vec<u8> {
        let mut b = vec![1u8]; // one local group
        leb_u32(count, &mut b);
        b.push(I32);
        b.push(0x0B);
        assemble(&[type_section(&[], &[]), (3, vec![1, 0]), code_section(&[b])])
    }
    for count in [MAX_LOCALS as u32 + 1, u32::MAX] {
        let err = Module::parse_typed(&with_local_count(count))
            .err()
            .expect("too many locals must be refused");
        assert!(
            matches!(err, WasmError::Limit(_)),
            "count {count}: got {err:?}"
        );
    }
    assert!(
        Module::parse_typed(&with_local_count(MAX_LOCALS as u32)).is_ok(),
        "exactly the cap is allowed"
    );
}

#[test]
fn a_count_larger_than_its_section_is_refused_before_allocating() {
    // One type whose parameter count is u32::MAX, with no bytes behind it.
    let mut c = vec![1u8, 0x60];
    leb_u32(u32::MAX, &mut c);
    let err = Module::parse_typed(&assemble(&[(1, c)]))
        .err()
        .expect("a count of 4 billion in a 4-byte section must be refused");
    assert!(matches!(err, WasmError::Malformed(_)), "got {err:?}");
}

#[test]
fn br_table_with_a_huge_target_count_is_refused_not_allocated() {
    // br_table with a target count of u32::MAX but only one byte of targets behind it.
    let code = [0x0E, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F, 0x0B];
    let bytes = one_func_module(&[], &[], &[], &code, "f");
    assert!(matches!(
        Module::parse_typed(&bytes),
        Err(WasmError::Malformed(_))
    ));
}

#[test]
fn typed_errors_separate_malformed_input_from_host_limits() {
    assert!(matches!(
        Module::parse_typed(&[0, 1, 2, 3, 1, 0, 0, 0]),
        Err(WasmError::Malformed(_))
    ));
    // min above the host cap is a Limit; min above the declared max is malformed.
    let over_cap = Module::parse_typed(&grow_module(
        MAX_MEMORY_PAGES + 1,
        None,
        &[0x41, 0x00, 0x0B],
    ))
    .unwrap();
    assert!(matches!(
        Instance::instantiate_typed(over_cap, HashMap::new()).err(),
        Some(WasmError::Limit(_))
    ));
    let over_max = Module::parse_typed(&grow_module(4, Some(2), &[0x41, 0x00, 0x0B])).unwrap();
    assert!(matches!(
        Instance::instantiate_typed(over_max, HashMap::new()).err(),
        Some(WasmError::Malformed(_))
    ));
}

/// Unary-op module `(func (export "f") (param p) (result r) local.get 0; <op>)`.
fn unary_op(p: u8, r: u8, op: u8) -> Vec<u8> {
    one_func_module(&[p], &[r], &[], &[0x20, 0x00, op, 0x0B], "f")
}

fn run_unary(p: u8, r: u8, op: u8, arg: WasmValue) -> Result<Vec<WasmValue>, WasmError> {
    let mut inst =
        Instance::instantiate(Module::parse(&unary_op(p, r, op)).unwrap(), HashMap::new()).unwrap();
    inst.call_typed("f", &[arg])
}

#[test]
fn float_to_int_truncation_traps_on_nan_and_out_of_range() {
    const F32: u8 = 0x7D;
    const F64: u8 = 0x7C;
    const I64: u8 = 0x7E;
    // i32.trunc_f64_s (0xAA): NaN traps; 2^31 traps; -2^31 is in range; -2^31-1 traps.
    assert_eq!(
        run_unary(F64, I32, 0xAA, WasmValue::F64(f64::NAN)),
        Err(WasmError::Trap("invalid conversion to integer".into()))
    );
    assert!(run_unary(F64, I32, 0xAA, WasmValue::F64(2147483648.0)).is_err());
    assert_eq!(
        run_unary(F64, I32, 0xAA, WasmValue::F64(-2147483648.0)).unwrap(),
        vec![WasmValue::I32(i32::MIN)]
    );
    assert!(run_unary(F64, I32, 0xAA, WasmValue::F64(-2147483649.0)).is_err());
    // i32.trunc_f32_s (0xA8): infinity traps.
    assert!(run_unary(F32, I32, 0xA8, WasmValue::F32(f32::INFINITY)).is_err());
    // i32.trunc_f64_u (0xAB): -1.0 traps, -0.5 truncates to 0, 2^32 traps.
    assert!(run_unary(F64, I32, 0xAB, WasmValue::F64(-1.0)).is_err());
    assert_eq!(
        run_unary(F64, I32, 0xAB, WasmValue::F64(-0.5)).unwrap(),
        vec![WasmValue::I32(0)]
    );
    assert!(run_unary(F64, I32, 0xAB, WasmValue::F64(4294967296.0)).is_err());
    // i64.trunc_f64_s (0xB0): 2^63 traps.
    assert!(run_unary(F64, I64, 0xB0, WasmValue::F64(9223372036854775808.0)).is_err());
    // i64.trunc_f32_u (0xAF) of 1.5 is 1.
    assert_eq!(
        run_unary(F32, I64, 0xAF, WasmValue::F32(1.5)).unwrap(),
        vec![WasmValue::I64(1)]
    );
}

#[test]
fn signed_division_of_min_by_minus_one_traps_and_remainder_is_zero() {
    // i32.div_s (0x6D) and i32.rem_s (0x6F) over two i32 parameters.
    let div = one_func_module(
        &[I32, I32],
        &[I32],
        &[],
        &[0x20, 0, 0x20, 1, 0x6D, 0x0B],
        "f",
    );
    let rem = one_func_module(
        &[I32, I32],
        &[I32],
        &[],
        &[0x20, 0, 0x20, 1, 0x6F, 0x0B],
        "f",
    );
    let args = [WasmValue::I32(i32::MIN), WasmValue::I32(-1)];
    let mut d = Instance::instantiate(Module::parse(&div).unwrap(), HashMap::new()).unwrap();
    assert!(d.call_typed("f", &args).is_err(), "MIN / -1 must trap");
    let mut r = Instance::instantiate(Module::parse(&rem).unwrap(), HashMap::new()).unwrap();
    assert_eq!(r.call_typed("f", &args).unwrap(), vec![WasmValue::I32(0)]);
}

#[test]
fn shift_counts_are_masked_to_the_operand_width() {
    // i32.shl (0x74): 1 << 33 == 1 << 1. i32.shr_s (0x75): -8 >> 35 == -8 >> 3 == -1.
    let shl = one_func_module(
        &[I32, I32],
        &[I32],
        &[],
        &[0x20, 0, 0x20, 1, 0x74, 0x0B],
        "f",
    );
    let shr = one_func_module(
        &[I32, I32],
        &[I32],
        &[],
        &[0x20, 0, 0x20, 1, 0x75, 0x0B],
        "f",
    );
    let mut a = Instance::instantiate(Module::parse(&shl).unwrap(), HashMap::new()).unwrap();
    assert_eq!(
        a.call_typed("f", &[WasmValue::I32(1), WasmValue::I32(33)])
            .unwrap(),
        vec![WasmValue::I32(2)]
    );
    let mut b = Instance::instantiate(Module::parse(&shr).unwrap(), HashMap::new()).unwrap();
    assert_eq!(
        b.call_typed("f", &[WasmValue::I32(-8), WasmValue::I32(35)])
            .unwrap(),
        vec![WasmValue::I32(-1)]
    );
}

#[test]
fn memory_access_with_overflowing_address_and_offset_is_a_trap() {
    // i32.const -1 (address 0xFFFF_FFFF); i32.load with offset 0xFFFF_FFFF: far past one page.
    let code = [0x41, 0x7F, 0x28, 0x02, 0xFF, 0xFF, 0xFF, 0xFF, 0x0F, 0x0B];
    let mut inst = Instance::instantiate(
        Module::parse(&grow_module(1, None, &code)).unwrap(),
        HashMap::new(),
    )
    .unwrap();
    assert!(matches!(inst.call_typed("g", &[]), Err(WasmError::Trap(_))));
}

#[test]
fn negative_call_indirect_index_is_a_trap() {
    // type 0 = () -> i32; table of one slot holding function 0; index -1 must not wrap to slot 0.
    let f0 = body(&[0x41, 0x05, 0x0B]);
    let caller = body(&[0x41, 0x7F, 0x11, 0x00, 0x00, 0x0B]);
    let bytes = assemble(&[
        type_section(&[], &[I32]),
        (3, vec![2, 0, 0]),
        (4, vec![0x01, 0x70, 0x00, 0x01]),
        (7, {
            let mut c = vec![1u8];
            c.extend(export_entry("f", 0x00, 1));
            c
        }),
        (9, vec![0x01, 0x00, 0x41, 0x00, 0x0B, 0x01, 0x00]),
        code_section(&[f0, caller]),
    ]);
    let mut inst = Instance::instantiate(Module::parse(&bytes).unwrap(), HashMap::new()).unwrap();
    assert!(matches!(inst.call_typed("f", &[]), Err(WasmError::Trap(_))));
}

/// Corpus of valid modules for the mutation fuzz test: (bytes, export to call, arguments).
fn fuzz_corpus() -> Vec<(Vec<u8>, &'static str, Vec<WasmValue>)> {
    let add = one_func_module(
        &[I32, I32],
        &[I32],
        &[],
        &[0x20, 0x00, 0x20, 0x01, 0x6A, 0x0B],
        "add",
    );
    let sum_down = one_func_module(&[I32], &[I32], &[I32], &sum_down_code(), "sum_down");
    let if_else = one_func_module(
        &[I32],
        &[I32],
        &[],
        &[
            0x20, 0x00, 0x04, I32, 0x41, 0x01, 0x05, 0x41, 0x00, 0x0B, 0x0B,
        ],
        "is_nonzero",
    );
    let mut roundtrip_code = vec![0x41];
    leb_i32(0, &mut roundtrip_code);
    roundtrip_code.push(0x41);
    leb_i32(12345, &mut roundtrip_code);
    roundtrip_code.extend([0x36, 0x02, 0x00, 0x41, 0x00, 0x28, 0x02, 0x00, 0x0B]);
    let roundtrip = grow_module(1, Some(2), &roundtrip_code);
    let grow = grow_module(0, Some(4), &[0x41, 0x02, 0x40, 0x00, 0x0B]);
    let twice = assemble(&[
        type_section(&[I32], &[I32]),
        (2, {
            let mut c = vec![1u8];
            leb_u32(3, &mut c);
            c.extend(b"env");
            leb_u32(6, &mut c);
            c.extend(b"double");
            c.push(0x00);
            leb_u32(0, &mut c);
            c
        }),
        (3, vec![1, 0]),
        (7, {
            let mut c = vec![1u8];
            c.extend(export_entry("twice", 0x00, 1));
            c
        }),
        code_section(&[body(&[0x20, 0x00, 0x10, 0x00, 0x0B])]),
    ]);
    let indirect = assemble(&[
        type_section(&[I32], &[I32]),
        (3, vec![2, 0, 0]),
        (4, vec![0x01, 0x70, 0x00, 0x01]),
        (5, vec![0x01, 0x00, 0x01]),
        (7, {
            let mut c = vec![1u8];
            c.extend(export_entry("indirect", 0x00, 1));
            c
        }),
        (9, vec![0x01, 0x00, 0x41, 0x00, 0x0B, 0x01, 0x00]),
        code_section(&[
            body(&[0x20, 0x00, 0x41, 0x01, 0x6A, 0x0B]),
            body(&[0x20, 0x00, 0x41, 0x00, 0x11, 0x00, 0x00, 0x0B]),
        ]),
        (11, vec![0x01, 0x00, 0x41, 0x10, 0x0B, 0x02, b'h', b'i']),
    ]);
    let spin_outer = assemble(&[
        type_section(&[], &[]),
        (3, vec![2, 0, 0]),
        (7, {
            let mut c = vec![1u8];
            c.extend(export_entry("outer", 0x00, 1));
            c
        }),
        code_section(&[
            body(&[0x03, 0x40, 0x0C, 0x00, 0x0B, 0x0B]),
            body(&[0x10, 0x00, 0x0B]),
        ]),
    ]);
    vec![
        (add, "add", vec![WasmValue::I32(2), WasmValue::I32(3)]),
        (sum_down, "sum_down", vec![WasmValue::I32(5)]),
        (if_else, "is_nonzero", vec![WasmValue::I32(7)]),
        (roundtrip, "g", vec![]),
        (grow, "g", vec![]),
        (twice, "twice", vec![WasmValue::I32(21)]),
        (indirect, "indirect", vec![WasmValue::I32(41)]),
        (spin_outer, "outer", vec![]),
    ]
}

/// How far one mutated input got: (parsed, instantiated, the error the call returned if any).
#[derive(Default)]
struct Reach {
    parsed: bool,
    instantiated: bool,
    call_error: Option<WasmError>,
}

/// Parse, instantiate and call one (possibly hostile) module under a small budget. Every stage
/// may fail with an error; the caller only checks that none of them panics, and counts how far
/// each input got so the fuzz run can show it reached the interpreter and not just the parser.
fn run_untrusted(bytes: &[u8], export: &str, args: &[WasmValue], steps: u64) -> Reach {
    let mut reach = Reach::default();
    let Ok(module) = Module::parse_typed(bytes) else {
        return reach;
    };
    reach.parsed = true;
    let mut imports: HashMap<String, HostFn> = HashMap::new(); // LOOP-EXEMPT: see import above
    imports.insert(
        "env.double".to_string(),
        Box::new(|a: &[WasmValue]| match a.first() {
            Some(WasmValue::I32(v)) => Ok(vec![WasmValue::I32(v.wrapping_mul(2))]),
            _ => Err("bad argument".to_string()),
        }),
    );
    let Ok(mut inst) = Instance::instantiate_with_limit(module, imports, steps) else {
        return reach;
    };
    reach.instantiated = true;
    reach.call_error = inst.call_typed(export, args).err();
    reach
}

/// Deterministic mutation fuzz: every single-byte XOR 0xFF and every truncation of each valid
/// corpus module must parse, instantiate and call without panicking, and each run stops because
/// of the budget (10 000 steps) or the depth cap, never by running on.
#[test]
fn mutated_modules_never_panic() {
    const FUZZ_STEPS: u64 = 10_000;
    let (mut runs, mut panics) = (0usize, Vec::new());
    let (mut parsed, mut instantiated, mut budget, mut depth) = (0usize, 0usize, 0usize, 0usize);
    for (bytes, export, args) in fuzz_corpus() {
        let mut mutants: Vec<Vec<u8>> = Vec::new();
        for i in 0..bytes.len() {
            let mut m = bytes.clone();
            m[i] ^= 0xFF;
            mutants.push(m);
        }
        for len in 0..bytes.len() {
            mutants.push(bytes[..len].to_vec());
        }
        for (k, m) in mutants.iter().enumerate() {
            runs += 1;
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                run_untrusted(m, export, &args, FUZZ_STEPS)
            }));
            match outcome {
                Err(_) => panics.push(format!("export {export}, mutant {k}")),
                Ok(reach) => {
                    parsed += reach.parsed as usize;
                    instantiated += reach.instantiated as usize;
                    match reach.call_error {
                        Some(WasmError::Budget) => budget += 1,
                        Some(WasmError::Depth) => depth += 1,
                        _ => {}
                    }
                }
            }
        }
    }
    eprintln!(
        "fuzz: {runs} mutated inputs run; {parsed} parsed, {instantiated} instantiated, \
         {budget} stopped by the budget, {depth} by the depth cap; {} panics",
        panics.len()
    );
    assert!(panics.is_empty(), "panics: {panics:?}");
    assert!(
        instantiated > 0,
        "no mutant reached instantiate: the fuzz is vacuous"
    );
    assert!(
        budget > 0,
        "no mutant reached the budget: the budget path is untested"
    );
}

// ---------------------------------------------------------------------------------------------
// Control-frame bookkeeping for `if` / `else` / `end`. Every block/loop/if pushes one frame and
// its `end` pops it, so a false `if` without `else` and a taken `else` arm must both reach their
// `end` opcode (or pop the frame themselves). Expected values are from V8, the engine inside
// Chromium, run on these exact bytes (headless Chromium would not start in this sandbox, so the
// same engine was run through Node 22); each is also what the spec gives.

/// Run `f: () -> i32` built from `code` with the given extra locals, under a step budget that
/// turns a non-terminating result into `Err(Budget)` instead of hanging the test.
fn cf_call(code: &[u8], locals: &[u8]) -> Result<Vec<WasmValue>, WasmError> {
    let bytes = one_func_module(&[], &[I32], locals, code, "f");
    let module = Module::parse_typed(&bytes).expect("module parses");
    let mut inst = Instance::instantiate_typed(module, HashMap::new()).expect("instantiates");
    inst.set_step_limit(100_000);
    inst.call_typed("f", &[])
}

#[test]
fn false_if_without_else_pops_its_frame_before_a_later_br() {
    // block (result i32)
    //   i32.const 0 if  i32.const 1 drop  end
    //   i32.const 7 br 0
    // end
    // V8: 7. Before the fix: the false `if` left its frame behind, so `br 0` targeted the `if`
    // and jumped back after its `end` forever (Budget).
    let code = [
        0x02, I32, 0x41, 0x00, 0x04, 0x40, 0x41, 0x01, 0x1A, 0x0B, 0x41, 0x07, 0x0C, 0x00, 0x0B,
        0x0B,
    ];
    assert_eq!(cf_call(&code, &[]), Ok(vec![WasmValue::I32(7)]));
}

#[test]
fn taken_then_arm_pops_its_frame_at_else() {
    // block (result i32)
    //   i32.const 1 if  i32.const 3 drop  else  i32.const 4 drop  end
    //   i32.const 7 br 0
    // end
    // V8: 7. Before the fix: reaching `else` from a taken then-arm skipped the `end` without
    // popping, so the same stale-frame loop as above.
    let code = [
        0x02, I32, 0x41, 0x01, 0x04, 0x40, 0x41, 0x03, 0x1A, 0x05, 0x41, 0x04, 0x1A, 0x0B, 0x41,
        0x07, 0x0C, 0x00, 0x0B, 0x0B,
    ];
    assert_eq!(cf_call(&code, &[]), Ok(vec![WasmValue::I32(7)]));
}

#[test]
fn br_one_after_a_false_if_targets_the_enclosing_block() {
    // block (result i32)
    //   block
    //     i32.const 0 if end
    //     i32.const 5 br 1
    //   end
    //   i32.const 9
    // end
    // V8: 5 (br 1 leaves the outer block with 5). Before the fix the stale `if` frame made
    // depth 1 the inner block, which returned 9.
    let code = [
        0x02, I32, 0x02, 0x40, 0x41, 0x00, 0x04, 0x40, 0x0B, 0x41, 0x05, 0x0C, 0x01, 0x0B, 0x41,
        0x09, 0x0B, 0x0B,
    ];
    assert_eq!(cf_call(&code, &[]), Ok(vec![WasmValue::I32(5)]));
}

#[test]
fn taken_if_with_result_then_br_out_of_block() {
    // block (result i32)
    //   i32.const 1 if (result i32) i32.const 6 else i32.const 2 end
    //   i32.const 3 i32.add br 0
    // end
    // V8: 9 (the taken then-arm yields 6, then 6 + 3).
    let code = [
        0x02, I32, 0x41, 0x01, 0x04, I32, 0x41, 0x06, 0x05, 0x41, 0x02, 0x0B, 0x41, 0x03, 0x6A,
        0x0C, 0x00, 0x0B, 0x0B,
    ];
    assert_eq!(cf_call(&code, &[]), Ok(vec![WasmValue::I32(9)]));
}

#[test]
fn false_if_with_result_takes_else_arm() {
    // block (result i32)
    //   i32.const 0 if (result i32) i32.const 6 else i32.const 2 end
    //   i32.const 3 i32.add br 0
    // end
    // V8: 5 (the else arm yields 2, then 2 + 3).
    let code = [
        0x02, I32, 0x41, 0x00, 0x04, I32, 0x41, 0x06, 0x05, 0x41, 0x02, 0x0B, 0x41, 0x03, 0x6A,
        0x0C, 0x00, 0x0B, 0x0B,
    ];
    assert_eq!(cf_call(&code, &[]), Ok(vec![WasmValue::I32(5)]));
}

#[test]
fn br_if_to_outer_label_after_an_untaken_if() {
    // block (result i32)
    //   i32.const 42
    //   block
    //     i32.const 0 if end
    //     i32.const 1 br_if 1 drop
    //   end
    //   i32.const 9
    // end
    // V8: 42 (the br_if is taken, carrying 42 out of the outer block).
    let code = [
        0x02, I32, 0x02, 0x40, 0x41, 0x00, 0x04, 0x40, 0x0B, 0x41, 0x2A, 0x41, 0x01, 0x0D, 0x01,
        0x1A, 0x0B, 0x41, 0x09, 0x0B, 0x0B,
    ];
    assert_eq!(cf_call(&code, &[]), Ok(vec![WasmValue::I32(42)]));
}

#[test]
fn br_table_after_an_untaken_if() {
    // block (result i32)
    //   block
    //     block
    //       i32.const 0 if end
    //       i32.const 1 br_table 0 1 1     ;; index 1 -> depth 1 (the middle block)
    //     end
    //     i32.const 3 drop
    //   end
    //   i32.const 9
    // end
    // V8: 9.
    let code = [
        0x02, I32, 0x02, 0x40, 0x02, 0x40, 0x41, 0x00, 0x04, 0x40, 0x0B, 0x41, 0x01, 0x0E, 0x02,
        0x00, 0x01, 0x01, 0x0B, 0x41, 0x03, 0x1A, 0x0B, 0x41, 0x09, 0x0B, 0x0B,
    ];
    assert_eq!(cf_call(&code, &[]), Ok(vec![WasmValue::I32(9)]));
}

#[test]
fn loop_whose_untaken_if_falls_through_to_br_to_the_loop() {
    // (local i32 i32) ;; local 0 = acc, local 1 = count
    // count = 3
    // block
    //   loop
    //     if count == 0 br 1 end
    //     count -= 1
    //     if (count & 1) acc += 10 end     ;; false path reaches the br below
    //     acc += 1
    //     br 0
    //   end
    // end
    // acc
    // V8: 13 (passes with count 2, 1, 0 add 1, 11, 1 and the odd pass adds 10).
    let code = [
        0x41, 0x03, 0x21, 0x01, 0x02, 0x40, 0x03, 0x40, 0x20, 0x01, 0x45, 0x0D, 0x01, 0x20, 0x01,
        0x41, 0x01, 0x6B, 0x21, 0x01, 0x20, 0x01, 0x41, 0x01, 0x71, 0x04, 0x40, 0x20, 0x00, 0x41,
        0x0A, 0x6A, 0x21, 0x00, 0x0B, 0x20, 0x00, 0x41, 0x01, 0x6A, 0x21, 0x00, 0x0C, 0x00, 0x0B,
        0x0B, 0x20, 0x00, 0x0B,
    ];
    assert_eq!(cf_call(&code, &[I32, I32]), Ok(vec![WasmValue::I32(13)]));
}

#[test]
fn nested_untaken_if_then_br_two_levels_out_carries_the_value() {
    // block (result i32)
    //   block (result i32)
    //     i32.const 0 if i32.const 1 drop end
    //     i32.const 5 i32.const 2 br 1
    //   end
    //   i32.const 9 i32.add
    // end
    // V8: 2 (br 1 leaves the outer block with 2; the code after the inner block is skipped).
    let code = [
        0x02, I32, 0x02, I32, 0x41, 0x00, 0x04, 0x40, 0x41, 0x01, 0x1A, 0x0B, 0x41, 0x05, 0x41,
        0x02, 0x0C, 0x01, 0x0B, 0x41, 0x09, 0x6A, 0x0B, 0x0B,
    ];
    assert_eq!(cf_call(&code, &[]), Ok(vec![WasmValue::I32(2)]));
}

#[test]
fn br_out_of_a_false_if_else_arm_resumes_after_the_if() {
    // block (result i32)
    //   i32.const 0 if i32.const 1 drop else i32.const 2 br 0 end
    //   i32.const 4
    // end
    // V8: 4 (the else arm's br 0 targets the if, which carries nothing).
    let code = [
        0x02, I32, 0x41, 0x00, 0x04, 0x40, 0x41, 0x01, 0x1A, 0x05, 0x41, 0x02, 0x0C, 0x00, 0x0B,
        0x41, 0x04, 0x0B, 0x0B,
    ];
    assert_eq!(cf_call(&code, &[]), Ok(vec![WasmValue::I32(4)]));
}

/// Decode a lowercase or uppercase hex string.
fn decode_hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("hex byte"))
        .collect()
}

#[test]
fn control_flow_fixture_agrees_with_the_reference_engine() {
    // tests/fixtures/wasm_cf_cases.json: hand-written and seeded random structured-control-flow
    // modules (block/loop/if/else, br, br_if, br_table, bounded loops, i32 results), each with
    // V8's result for the same bytes.
    let fixture: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tests/fixtures/wasm_cf_cases.json"
    )))
    .expect("fixture parses");
    let cases = fixture["cases"].as_array().expect("cases array");
    let mut disagreements = Vec::new();
    for case in cases {
        let name = case["name"].as_str().expect("name");
        let expected = case["expected"].as_i64().expect("expected i32") as i32;
        let bytes = decode_hex(case["hex"].as_str().expect("hex"));
        let got = Module::parse_typed(&bytes)
            .and_then(|m| Instance::instantiate_typed(m, HashMap::new()))
            .and_then(|mut inst| {
                inst.set_step_limit(10_000_000);
                inst.call_typed("f", &[])
            });
        if got != Ok(vec![WasmValue::I32(expected)]) {
            disagreements.push(format!("{name}: expected {expected}, got {got:?}"));
        }
    }
    assert!(
        disagreements.is_empty(),
        "{} of {} cases disagree:\n{}",
        disagreements.len(),
        cases.len(),
        disagreements.join("\n")
    );
}
