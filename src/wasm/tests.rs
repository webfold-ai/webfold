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
