// Build and run (standalone; the apeiron rlib is the one of a release build of this workspace):
//   rustc --edition 2021 -O tools/interp_vars_storage.rs -o vbench -L dependency=target/release/deps --extern apeiron=target/release/deps/libapeiron-*.rlib && ./vbench
// Microbenchmark of the storage of a scope's bindings: the designs measured for webfold's interpreter (see docs/interpreter-limits.md).
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::rc::Rc;
use std::time::Instant;

#[derive(Clone)]
enum V { Num(f64), #[allow(dead_code)] Obj(Rc<()>) }
impl V { fn n(&self) -> f64 { match self { V::Num(n) => *n, _ => 0.0 } } }

#[derive(Default)]
struct Fx(u64);
impl Fx { fn add(&mut self, w: u64) { self.0 = (self.0.rotate_left(5) ^ w).wrapping_mul(0x517c_c1b7_2722_0a95); } }
impl Hasher for Fx {
    fn write(&mut self, bytes: &[u8]) { for c in bytes.chunks(8) { let mut w = [0u8; 8]; w[..c.len()].copy_from_slice(c); self.add(u64::from_le_bytes(w)); } }
    fn write_u8(&mut self, b: u8) { self.add(b as u64); }
    fn finish(&self) -> u64 { let mut h = self.0; h ^= h >> 30; h = h.wrapping_mul(0xbf58_476d_1ce4_e5b9); h ^= h >> 27; h = h.wrapping_mul(0x94d0_49bb_1331_11eb); h ^ (h >> 31) }
}
type FxMap = HashMap<Rc<str>, V, BuildHasherDefault<Fx>>;

trait Store: Default { fn set(&mut self, k: &Rc<str>, v: V); fn get(&self, k: &str) -> Option<&V>; }
#[derive(Default)] struct Std(HashMap<Rc<str>, V>);
impl Store for Std { fn set(&mut self, k: &Rc<str>, v: V) { self.0.insert(k.clone(), v); } fn get(&self, k: &str) -> Option<&V> { self.0.get(k) } }
#[derive(Default)] struct FxS(FxMap);
impl Store for FxS { fn set(&mut self, k: &Rc<str>, v: V) { self.0.insert(k.clone(), v); } fn get(&self, k: &str) -> Option<&V> { self.0.get(k) } }
struct Ap(apeiron::map::hashtrinity::Table<String, V>);
impl Default for Ap { fn default() -> Self { Ap(apeiron::map::hashtrinity::Table::new()) } }
impl Store for Ap { fn set(&mut self, k: &Rc<str>, v: V) { self.0.insert(k.to_string(), v); } fn get(&self, k: &str) -> Option<&V> { self.0.get_at(k) } }
#[derive(Default)] struct Lin(Vec<(Rc<str>, V)>);
impl Store for Lin {
    fn set(&mut self, k: &Rc<str>, v: V) { self.0.push((k.clone(), v)); }
    fn get(&self, k: &str) -> Option<&V> { self.0.iter().find(|(n, _)| std::ptr::eq(n.as_ptr(), k.as_ptr()) && n.len() == k.len() || &**n == k).map(|(_, v)| v) }
}

struct Scope<S: Store> { vars: RefCell<S>, parent: Option<Rc<Scope<S>>> }
fn lookup_by_name<S: Store>(mut s: &Scope<S>, k: &str) -> f64 {
    loop {
        if let Some(v) = s.vars.borrow().get(k) { return v.n(); }
        match &s.parent { Some(p) => s = p, None => return -1.0 }
    }
}

// the slot design: frames are Vecs, an identifier remembers (hops, index)
struct SScope { vars: RefCell<Vec<(Rc<str>, V)>>, parent: Option<Rc<SScope>> }
struct Ident { name: Rc<str>, hint: Cell<u32> }
#[inline] fn same(a: &str, b: &str) -> bool { (std::ptr::eq(a.as_ptr(), b.as_ptr()) && a.len() == b.len()) || a == b }
fn lookup_slot(sc: &SScope, id: &Ident) -> f64 {
    let hint = id.hint.get();
    if hint != u32::MAX {
        let mut s = sc; let mut hops = hint >> 16;
        while hops > 0 { match s.parent.as_deref() { Some(p) => s = p, None => break } hops -= 1; }
        if hops == 0 { if let Some((k, v)) = s.vars.borrow().get((hint & 0xFFFF) as usize) { if same(k, &id.name) { return v.n(); } } }
    }
    let mut s = sc; let mut hops = 0u32;
    loop {
        { let vars = s.vars.borrow(); if let Some(i) = vars.iter().position(|(k, _)| same(k, &id.name)) { id.hint.set(hops << 16 | i as u32); return vars[i].1.n(); } }
        match s.parent.as_deref() { Some(p) => { s = p; hops += 1 } None => return -1.0 }
    }
}

fn names(prefix: &str, n: usize) -> Vec<Rc<str>> { (0..n).map(|i| Rc::from(format!("{prefix}{i}").as_str())).collect() }

fn chain<S: Store>(sizes: &[usize]) -> (Rc<Scope<S>>, Vec<Vec<Rc<str>>>) {
    let mut parent: Option<Rc<Scope<S>>> = None; let mut all = vec![];
    for (d, &n) in sizes.iter().enumerate() {
        let ns = names(&format!("v{d}_"), n);
        let mut st = S::default(); for (i, k) in ns.iter().enumerate() { st.set(k, V::Num(i as f64)); }
        parent = Some(Rc::new(Scope { vars: RefCell::new(st), parent })); all.push(ns);
    }
    (parent.unwrap(), all)
}
fn schain(sizes: &[usize]) -> (Rc<SScope>, Vec<Vec<Rc<str>>>) {
    let mut parent: Option<Rc<SScope>> = None; let mut all = vec![];
    for (d, &n) in sizes.iter().enumerate() {
        let ns = names(&format!("v{d}_"), n);
        let vars: Vec<_> = ns.iter().enumerate().map(|(i, k)| (k.clone(), V::Num(i as f64))).collect();
        parent = Some(Rc::new(SScope { vars: RefCell::new(vars), parent })); all.push(ns);
    }
    (parent.unwrap(), all)
}

const N: usize = 20_000_000;
fn bench_name<S: Store>(label: &str, sizes: &[usize], picks: &[(usize, usize)]) -> f64 {
    let (sc, all) = chain::<S>(sizes);
    let ks: Vec<Rc<str>> = picks.iter().map(|&(d, i)| all[d][i].clone()).collect();
    let t = Instant::now(); let mut acc = 0.0;
    for i in 0..N { acc += lookup_by_name(&sc, &ks[i % ks.len()]); }
    let ms = t.elapsed().as_secs_f64() * 1000.0; std::hint::black_box(acc);
    println!("  {label:<34} {:>7.1} ns/lookup", ms * 1e6 / N as f64); ms
}
fn bench_slot(label: &str, sizes: &[usize], picks: &[(usize, usize)]) {
    let (sc, all) = schain(sizes);
    let ids: Vec<Ident> = picks.iter().map(|&(d, i)| Ident { name: all[d][i].clone(), hint: Cell::new(u32::MAX) }).collect();
    let t = Instant::now(); let mut acc = 0.0;
    for i in 0..N { acc += lookup_slot(&sc, &ids[i % ids.len()]); }
    let ms = t.elapsed().as_secs_f64() * 1000.0; std::hint::black_box(acc);
    println!("  {label:<34} {:>7.1} ns/lookup", ms * 1e6 / N as f64);
}

fn main() {
    // the scopes of a call (4 names), a loop body (2), the enclosing function (6), the module (300)
    let sizes = [300, 6, 2, 4];
    let cases: &[(&str, Vec<(usize, usize)>)] = &[
        ("innermost scope (4 names)", vec![(3, 0), (3, 1), (3, 2), (3, 3)]),
        ("three scopes out (6 names)", vec![(1, 0), (1, 3), (1, 5)]),
        ("global scope of 300 names", vec![(0, 0), (0, 150), (0, 299), (0, 77)]),
        ("mixed: 2 local, 2 outer, 1 global", vec![(3, 0), (3, 1), (1, 2), (1, 4), (0, 200)]),
    ];
    for (label, picks) in cases {
        println!("{label}");
        bench_name::<Std>("1 std HashMap (SipHash)", &sizes, picks);
        bench_name::<FxS>("2 HashMap + Fx hash", &sizes, picks);
        bench_name::<Lin>("3 Vec scan by name, no hint", &sizes, picks);
        bench_name::<Ap>("5 apeiron Table<String, V>", &sizes, picks);
        bench_slot("4 slot Vec + identifier hint", &sizes, picks);
    }
}
