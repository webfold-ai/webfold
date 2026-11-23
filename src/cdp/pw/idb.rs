//! IndexedDB: databases per origin that outlive the page's world, object stores with key paths and generators, indexes,
//! cursors, key ranges and transactions that commit when their requests are done and roll back when aborted.
//!
//! Request callbacks run from the world's timers, in the order the requests were made.

use super::eval::*;
use super::host::arg;
use super::value::*;
use std::cmp::Ordering;
use std::collections::HashMap;

// ───────────────────────────── data ─────────────────────────────

/// A value stored in a database: what structured cloning keeps.
#[derive(Clone, Debug)]
pub(super) enum IVal {
    Undef,
    Null,
    Bool(bool),
    Num(f64),
    /// A BigInt primitive: its decimal text.
    BigInt(String),
    Str(String),
    Date(f64),
    Arr(Vec<IVal>),
    Obj(Vec<(String, IVal)>),
}

#[derive(Clone, Debug)]
pub(super) enum Key {
    Num(f64),
    Date(f64),
    Str(String),
    Arr(Vec<Key>),
}

impl Key {
    fn rank(&self) -> u8 {
        match self {
            Key::Num(_) => 1,
            Key::Date(_) => 2,
            Key::Str(_) => 3,
            Key::Arr(_) => 5,
        }
    }
}

impl PartialEq for Key {
    fn eq(&self, o: &Key) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Key {}
impl PartialOrd for Key {
    fn partial_cmp(&self, o: &Key) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Key {
    fn cmp(&self, o: &Key) -> Ordering {
        match (self, o) {
            (Key::Num(a), Key::Num(b)) | (Key::Date(a), Key::Date(b)) => a.total_cmp(b),
            (Key::Str(a), Key::Str(b)) => a.encode_utf16().cmp(b.encode_utf16()),
            (Key::Arr(a), Key::Arr(b)) => {
                for (x, y) in a.iter().zip(b) {
                    let c = x.cmp(y);
                    if c != Ordering::Equal {
                        return c;
                    }
                }
                a.len().cmp(&b.len())
            }
            (a, b) => a.rank().cmp(&b.rank()),
        }
    }
}

#[derive(Clone, Debug)]
struct KeyPath(Vec<String>, bool);

#[derive(Clone, Debug)]
struct Index {
    name: String,
    path: KeyPath,
    unique: bool,
    multi: bool,
}

#[derive(Clone, Debug)]
struct Store {
    name: String,
    path: Option<KeyPath>,
    auto: bool,
    next: i64,
    rows: Vec<(Key, IVal)>,
    indexes: Vec<Index>,
}

#[derive(Clone, Debug, Default)]
struct Db {
    version: u64,
    stores: Vec<Store>,
}

/// Every origin's databases.
#[derive(Default)]
pub(crate) struct IdbData {
    dbs: HashMap<(String, String), Db>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mode {
    ReadOnly,
    ReadWrite,
    VersionChange,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum TxState {
    Active,
    Finished,
}

pub(super) struct Tx {
    conn: u64,
    scope: Vec<String>,
    mode: Mode,
    snapshot: Option<Db>,
    existed: bool,
    pending: usize,
    state: TxState,
    handle: V,
    open_request: Option<V>,
    check_queued: bool,
}

pub(super) struct Conn {
    origin: String,
    name: String,
    closed: bool,
    #[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
    handle: V,
}

pub(super) struct CursorState {
    entries: Vec<(Key, Key, IVal)>,
    pos: usize,
    tx: u64,
    store: String,
    #[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
    index: Option<String>,
    key_only: bool,
    request: V,
    handle: V,
    direction: String,
}

#[derive(Default)]
pub(super) struct IdbWorld {
    next: u64,
    pub(super) txs: HashMap<u64, Tx>,
    pub(super) conns: HashMap<u64, Conn>,
    pub(super) cursors: HashMap<u64, CursorState>,
}

type DomErr = (&'static str, String);

fn ensure<T>(r: Result<T, DomErr>) -> Result<T, DomErr> {
    r
}

// ───────────────────────────── key paths and key ranges ─────────────────────────────

fn ival_get<'a>(v: &'a IVal, name: &str) -> Option<&'a IVal> {
    match v {
        IVal::Obj(props) => props.iter().find(|(k, _)| k == name).map(|(_, x)| x),
        IVal::Arr(items) => name.parse::<usize>().ok().and_then(|i| items.get(i)),
        _ => None,
    }
}

fn key_from_ival(v: &IVal) -> Option<Key> {
    Some(match v {
        IVal::Num(n) if !n.is_nan() => Key::Num(*n),
        IVal::Date(d) if !d.is_nan() => Key::Date(*d),
        IVal::Str(s) => Key::Str(s.clone()),
        IVal::Arr(items) => Key::Arr(
            items
                .iter()
                .map(key_from_ival)
                .collect::<Option<Vec<_>>>()?,
        ),
        _ => return None,
    })
}

fn eval_path(path: &KeyPath, v: &IVal) -> Option<IVal> {
    let one = |p: &str| -> Option<IVal> {
        if p.is_empty() {
            return Some(v.clone());
        }
        let mut cur = v;
        for part in p.split('.') {
            cur = ival_get(cur, part)?;
        }
        Some(cur.clone())
    };
    if path.1 {
        Some(IVal::Arr(
            path.0.iter().map(|p| one(p)).collect::<Option<Vec<_>>>()?,
        ))
    } else {
        one(&path.0[0])
    }
}

fn set_path(v: &mut IVal, path: &str, val: IVal) -> bool {
    let parts: Vec<&str> = path.split('.').collect();
    let mut cur = v;
    for (i, part) in parts.iter().enumerate() {
        let IVal::Obj(props) = cur else { return false };
        let pos = props.iter().position(|(k, _)| k == part);
        if i + 1 == parts.len() {
            match pos {
                Some(p) => props[p].1 = val,
                None => props.push((part.to_string(), val)),
            }
            return true;
        }
        let p = match pos {
            Some(p) => p,
            None => {
                props.push((part.to_string(), IVal::Obj(Vec::new())));
                props.len() - 1
            }
        };
        cur = &mut props[p].1;
    }
    false
}

#[derive(Clone, Debug)]
struct Range {
    lower: Option<Key>,
    upper: Option<Key>,
    lower_open: bool,
    upper_open: bool,
}

impl Range {
    fn contains(&self, k: &Key) -> bool {
        if let Some(l) = &self.lower {
            match k.cmp(l) {
                Ordering::Less => return false,
                Ordering::Equal if self.lower_open => return false,
                _ => {}
            }
        }
        if let Some(u) = &self.upper {
            match k.cmp(u) {
                Ordering::Greater => return false,
                Ordering::Equal if self.upper_open => return false,
                _ => {}
            }
        }
        true
    }
}

impl Store {
    fn index(&self, name: &str) -> Option<&Index> {
        self.indexes.iter().find(|i| i.name == name)
    }

    fn find(&self, k: &Key) -> Result<usize, usize> {
        self.rows.binary_search_by(|(rk, _)| rk.cmp(k))
    }

    /// Entries of index `ix` as `(index key, primary key, value)` in index order.
    fn index_entries(&self, ix: &Index) -> Vec<(Key, Key, IVal)> {
        let mut out = Vec::new();
        for (pk, val) in &self.rows {
            let Some(raw) = eval_path(&ix.path, val) else {
                continue;
            };
            let keys: Vec<Key> = match (&raw, ix.multi) {
                (IVal::Arr(items), true) => {
                    let mut ks: Vec<Key> = items.iter().filter_map(key_from_ival).collect();
                    ks.sort();
                    ks.dedup();
                    ks
                }
                _ => key_from_ival(&raw).into_iter().collect(),
            };
            for k in keys {
                out.push((k, pk.clone(), val.clone()));
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        out
    }
}

// ───────────────────────────── conversion ─────────────────────────────

impl Interp<'_> {
    fn dom_error(&self, e: &DomErr) -> V {
        self.make_error(e.0, &e.1)
    }

    fn v_to_ival(&mut self, v: &V, depth: usize) -> R<IVal> {
        if depth > 200 {
            return throw(self, "DataCloneError", "The object could not be cloned.");
        }
        Ok(match v {
            V::Undef => IVal::Undef,
            V::Null => IVal::Null,
            V::Bool(b) => IVal::Bool(*b),
            V::Num(n) => IVal::Num(*n),
            V::BigInt(b) => IVal::BigInt(b.to_string()),
            V::Str(s) => IVal::Str(s.to_string()),
            V::Obj(_) => {
                if v.is_function() || v.host_kind().is_some() {
                    return throw(self, "DataCloneError", "The object could not be cloned.");
                }
                if let Some(V::Num(ms)) = v.own("%date") {
                    return Ok(IVal::Date(ms));
                }
                if let Some(b) = super::array_buffer::byte_to_ival(v) {
                    return Ok(b);
                }
                if let Some(items) = v.array_items() {
                    let mut out = Vec::with_capacity(items.len());
                    for x in &items {
                        out.push(self.v_to_ival(x, depth + 1)?);
                    }
                    return Ok(IVal::Arr(out));
                }
                // Blob and File keep their internal parts too
                if v.own("%blob").is_some() {
                    let raw: Vec<(String, V)> = match v {
                        V::Obj(o) => o
                            .props
                            .borrow()
                            .iter()
                            .map(|(k, x)| (k.to_string(), x.clone()))
                            .collect(),
                        _ => Vec::new(),
                    };
                    let mut props = Vec::new();
                    for (k, x) in raw {
                        props.push((k, self.v_to_ival(&x, depth + 1)?));
                    }
                    return Ok(IVal::Obj(props));
                }
                let mut props = Vec::new();
                for (k, x) in self.enumerable_entries(v) {
                    props.push((k, self.v_to_ival(&x, depth + 1)?));
                }
                IVal::Obj(props)
            }
        })
    }

    fn ival_to_v(&mut self, i: &IVal) -> V {
        match i {
            IVal::Undef => V::Undef,
            IVal::Null => V::Null,
            IVal::Bool(b) => V::Bool(*b),
            IVal::Num(n) => V::Num(*n),
            IVal::BigInt(s) => V::BigInt(std::rc::Rc::new(
                super::bigint::BigInt::parse(s, 10).unwrap_or_default(),
            )),
            IVal::Str(s) => V::str(s),
            IVal::Date(ms) => Self::date_object(*ms),
            IVal::Arr(items) => {
                let items: Vec<V> = items.iter().map(|x| self.ival_to_v(x)).collect();
                V::array(items)
            }
            IVal::Obj(props) => {
                if let Some(v) = super::array_buffer::byte_from_ival(props) {
                    return v;
                }
                let o = V::object(vec![]);
                for (k, x) in props {
                    let xv = self.ival_to_v(x);
                    o.set_own(k, xv);
                }
                o
            }
        }
    }

    fn key_to_v(&mut self, k: &Key) -> V {
        match k {
            Key::Num(n) => V::Num(*n),
            Key::Date(d) => Self::date_object(*d),
            Key::Str(s) => V::str(s),
            Key::Arr(items) => {
                let items: Vec<V> = items.iter().map(|x| self.key_to_v(x)).collect();
                V::array(items)
            }
        }
    }

    fn key_from_v(&mut self, v: &V) -> R<Result<Key, DomErr>> {
        let i = self.v_to_ival(v, 0)?;
        Ok(key_from_ival(&i).ok_or(("DataError", "The parameter is not a valid key.".to_string())))
    }

    fn range_from_v(&mut self, q: &V) -> R<Result<Option<Range>, DomErr>> {
        if matches!(q, V::Undef | V::Null) {
            return Ok(Ok(None));
        }
        if q.own("%idb")
            .is_some_and(|k| matches!(k, V::Str(s) if &*s == "range"))
        {
            let get = |me: &mut Self, name: &str| -> R<Option<Key>> {
                let v = q.own(name).unwrap_or(V::Undef);
                if matches!(v, V::Undef) {
                    return Ok(None);
                }
                Ok(me.key_from_v(&v)?.ok())
            };
            return Ok(Ok(Some(Range {
                lower: get(self, "lower")?,
                upper: get(self, "upper")?,
                lower_open: q.own("lowerOpen").is_some_and(|v| v.truthy()),
                upper_open: q.own("upperOpen").is_some_and(|v| v.truthy()),
            })));
        }
        Ok(self.key_from_v(q)?.map(|k| {
            Some(Range {
                lower: Some(k.clone()),
                upper: Some(k),
                lower_open: false,
                upper_open: false,
            })
        }))
    }

    fn w_idb(&mut self) -> &mut IdbWorld {
        &mut self.w().idb
    }

    fn origin(&self) -> String {
        super::remote::origin_of(&self.env.url)
    }

    fn idb_id(&mut self) -> u64 {
        let w = self.w_idb();
        w.next += 1;
        w.next
    }

    // ───────────────────────────── events ─────────────────────────────

    /// Fire `ty` on `path[0]`, then up the rest of the path for events that bubble. `true` unless a handler called
    /// `preventDefault`.
    fn idb_fire(
        &mut self,
        path: &[V],
        ty: &str,
        bubbles: bool,
        extra: Vec<(String, V)>,
    ) -> R<bool> {
        let ev = self.make_event(ty, bubbles, true, extra);
        ev.set_own("isTrusted", V::Bool(true));
        ev.set_own("target", path[0].clone());
        for (depth, node) in path.iter().enumerate() {
            if depth > 0 && !bubbles {
                break;
            }
            ev.set_own("currentTarget", node.clone());
            ev.set_own("eventPhase", V::Num(if depth == 0 { 2.0 } else { 3.0 }));
            let mut handlers: Vec<V> = Vec::new();
            if let Some(h) = node.own(&format!("on{ty}")).filter(V::is_function) {
                handlers.push(h);
            }
            if let Some(list) = node.own(&format!("%l_{ty}")).and_then(|l| l.array_items()) {
                handlers.extend(list.into_iter().filter(V::is_function));
            }
            for h in handlers {
                if let Err(Ctl::Throw(e)) = self.call(&h, node.clone(), vec![ev.clone()]) {
                    self.report_uncaught(&e);
                    if let Some(tx) = path.iter().find_map(|n| {
                        n.own("%tx").and_then(|v| {
                            if let V::Num(n) = v {
                                Some(n as u64)
                            } else {
                                None
                            }
                        })
                    }) {
                        self.idb_abort(tx, None);
                    }
                }
            }
            if ev.own("%stop").is_some_and(|v| v.truthy()) {
                break;
            }
        }
        Ok(!ev.own("defaultPrevented").is_some_and(|v| v.truthy()))
    }

    fn idb_schedule(&mut self, target: &V, name: &str, args: Vec<V>) {
        let f = V::Obj(Obj::new(Kind::Bound(target.clone(), name.into())));
        self.add_timer(f, 0.0, args, false);
    }

    // ───────────────────────────── object construction ─────────────────────────────

    fn idb_obj(&mut self, kind: &str, props: Vec<(&str, V)>) -> V {
        let o = V::object(vec![("%idb", V::str(kind))]);
        for (k, v) in props {
            o.set_own(k, v);
        }
        o
    }

    fn string_list(&mut self, names: Vec<String>) -> V {
        let items: Vec<V> = names.iter().map(|n| V::str(n)).collect();
        let o = self.idb_obj("strlist", vec![("length", V::Num(items.len() as f64))]);
        for (i, n) in names.iter().enumerate() {
            o.set_own(&i.to_string(), V::str(n));
        }
        o.set_own("%gen_items", V::array(items));
        o
    }

    fn new_request(&mut self, source: V, tx: Option<&V>) -> V {
        self.idb_obj(
            "req",
            vec![
                ("readyState", V::str("pending")),
                ("result", V::Undef),
                ("error", V::Null),
                ("source", source),
                ("transaction", tx.cloned().unwrap_or(V::Null)),
            ],
        )
    }

    fn tx_id_of(v: &V) -> Option<u64> {
        match v.own("%tx") {
            Some(V::Num(n)) => Some(n as u64),
            _ => None,
        }
    }

    // ───────────────────────────── the factory ─────────────────────────────

    pub(super) fn idb_factory(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(Some(match name {
            "open" => {
                let db_name = self.to_str(&arg(args, 0))?;
                let version = match args.get(1) {
                    Some(v) if !matches!(v, V::Undef) => {
                        let n = self.to_num(v)?;
                        if !(n >= 1.0) || n.fract() != 0.0 {
                            return self
                                .type_error("The version provided must be a positive integer.")
                                .map(Some);
                        }
                        Some(n as u64)
                    }
                    _ => None,
                };
                let req = self.new_request(V::Null, None);
                req.set_own("%name", V::str(&db_name));
                if let Some(v) = version {
                    req.set_own("%version", V::Num(v as f64));
                }
                self.idb_schedule(&req, "%idb_open", vec![]);
                req
            }
            "deleteDatabase" => {
                let db_name = self.to_str(&arg(args, 0))?;
                let req = self.new_request(V::Null, None);
                req.set_own("%name", V::str(&db_name));
                self.idb_schedule(&req, "%idb_delete", vec![]);
                req
            }
            "databases" => {
                let origin = self.origin();
                let mut found: Vec<(String, u64)> = self
                    .engine
                    .idb_data()
                    .dbs
                    .iter()
                    .filter(|((o, _), _)| *o == origin)
                    .map(|((_, n), d)| (n.clone(), d.version))
                    .collect();
                found.sort();
                let list: Vec<V> = found
                    .into_iter()
                    .map(|(n, v)| {
                        V::object(vec![("name", V::str(&n)), ("version", V::Num(v as f64))])
                    })
                    .collect();
                self.promise_resolved(V::array(list))
            }
            "cmp" => {
                let a = self.key_from_v(&arg(args, 0))?;
                let b = self.key_from_v(&arg(args, 1))?;
                match (a, b) {
                    (Ok(a), Ok(b)) => V::Num(a.cmp(&b) as i32 as f64),
                    _ => {
                        return throw(self, "DataError", "The parameter is not a valid key.")
                            .map(Some)
                    }
                }
            }
            _ => return Ok(None),
        }))
    }

    pub(super) fn idb_range_static(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        let mut lower = V::Undef;
        let mut upper = V::Undef;
        let (mut lo, mut uo) = (false, false);
        match name {
            "only" => {
                lower = arg(args, 0);
                upper = arg(args, 0);
            }
            "lowerBound" => {
                lower = arg(args, 0);
                lo = arg(args, 1).truthy();
            }
            "upperBound" => {
                upper = arg(args, 0);
                uo = arg(args, 1).truthy();
            }
            "bound" => {
                lower = arg(args, 0);
                upper = arg(args, 1);
                lo = arg(args, 2).truthy();
                uo = arg(args, 3).truthy();
            }
            _ => return Ok(None),
        }
        for v in [&lower, &upper] {
            if !matches!(v, V::Undef) && self.key_from_v(v)?.is_err() {
                return throw(self, "DataError", "The parameter is not a valid key.").map(Some);
            }
        }
        if name == "bound" {
            let (a, b) = (self.key_from_v(&lower)?, self.key_from_v(&upper)?);
            if let (Ok(a), Ok(b)) = (a, b) {
                if a > b || (a == b && (lo || uo)) {
                    return throw(
                        self,
                        "DataError",
                        "The lower key is greater than the upper key.",
                    )
                    .map(Some);
                }
            }
        }
        Ok(Some(self.idb_obj(
            "range",
            vec![
                ("lower", lower),
                ("upper", upper),
                ("lowerOpen", V::Bool(lo)),
                ("upperOpen", V::Bool(uo)),
            ],
        )))
    }

    // ───────────────────────────── opening ─────────────────────────────

    fn idb_do_open(&mut self, req: &V) -> R<()> {
        let name = match req.own("%name") {
            Some(V::Str(s)) => s.to_string(),
            _ => String::new(),
        };
        let wanted = match req.own("%version") {
            Some(V::Num(n)) => Some(n as u64),
            _ => None,
        };
        let origin = self.origin();
        let key = (origin.clone(), name.clone());
        let existing = self.engine.idb_data().dbs.get(&key).cloned();
        let current = existing.as_ref().map_or(0, |d| d.version);
        let target = wanted.unwrap_or(current.max(1));
        if target < current {
            let e = self.dom_error(&(
                "VersionError",
                "The requested version is less than the existing version.".into(),
            ));
            return self.idb_fail_request(req, e);
        }
        let conn_id = self.idb_id();
        let db = self.idb_obj(
            "db",
            vec![("name", V::str(&name)), ("version", V::Num(target as f64))],
        );
        db.set_own("%conn", V::Num(conn_id as f64));
        self.w_idb().conns.insert(
            conn_id,
            Conn {
                origin: origin.clone(),
                name: name.clone(),
                closed: false,
                handle: db.clone(),
            },
        );
        let names = existing.as_ref().map_or(Vec::new(), |d| {
            d.stores.iter().map(|s| s.name.clone()).collect()
        });
        let list = self.string_list(names);
        db.set_own("objectStoreNames", list);
        req.set_own("result", db.clone());
        if target > current {
            let existed = existing.is_some();
            let snapshot = existing.clone();
            self.engine.idb_data().dbs.entry(key).or_default().version = target;
            let tx = self.idb_new_tx(
                conn_id,
                Vec::new(),
                Mode::VersionChange,
                snapshot,
                existed,
                &db,
            );
            let txv = self.w_idb().txs[&tx].handle.clone();
            self.w_idb()
                .txs
                .get_mut(&tx)
                .map(|t| t.open_request = Some(req.clone()));
            req.set_own("transaction", txv);
            let old = current as f64;
            self.idb_fire(
                &[req.clone()],
                "upgradeneeded",
                false,
                vec![
                    ("oldVersion".into(), V::Num(old)),
                    ("newVersion".into(), V::Num(target as f64)),
                ],
            )?;
            self.idb_queue_check(tx);
        } else {
            req.set_own("readyState", V::str("done"));
            self.idb_fire(&[req.clone()], "success", false, vec![])?;
        }
        Ok(())
    }

    fn idb_do_delete(&mut self, req: &V) -> R<()> {
        let name = match req.own("%name") {
            Some(V::Str(s)) => s.to_string(),
            _ => String::new(),
        };
        let origin = self.origin();
        let old = self
            .engine
            .idb_data()
            .dbs
            .remove(&(origin.clone(), name.clone()));
        for c in self
            .w_idb()
            .conns
            .values_mut()
            .filter(|c| c.origin == origin && c.name == name)
        {
            c.closed = true;
        }
        req.set_own("readyState", V::str("done"));
        req.set_own("result", V::Undef);
        let ev_extra = vec![
            (
                "oldVersion".into(),
                V::Num(old.map_or(0.0, |d| d.version as f64)),
            ),
            ("newVersion".into(), V::Null),
        ];
        self.idb_fire(&[req.clone()], "success", false, ev_extra)?;
        Ok(())
    }

    fn idb_fail_request(&mut self, req: &V, err: V) -> R<()> {
        req.set_own("readyState", V::str("done"));
        req.set_own("error", err);
        self.idb_fire(&[req.clone()], "error", true, vec![])?;
        Ok(())
    }

    // ───────────────────────────── transactions ─────────────────────────────

    fn idb_new_tx(
        &mut self,
        conn: u64,
        scope: Vec<String>,
        mode: Mode,
        snapshot: Option<Db>,
        existed: bool,
        db: &V,
    ) -> u64 {
        let id = self.idb_id();
        let mode_name = match mode {
            Mode::ReadOnly => "readonly",
            Mode::ReadWrite => "readwrite",
            Mode::VersionChange => "versionchange",
        };
        let handle = self.idb_obj(
            "tx",
            vec![
                ("mode", V::str(mode_name)),
                ("db", db.clone()),
                ("error", V::Null),
                ("durability", V::str("default")),
            ],
        );
        handle.set_own("%tx", V::Num(id as f64));
        let names = self.string_list(scope.clone());
        handle.set_own("objectStoreNames", names);
        self.w_idb().txs.insert(
            id,
            Tx {
                conn,
                scope,
                mode,
                snapshot,
                existed,
                pending: 0,
                state: TxState::Active,
                handle,
                open_request: None,
                check_queued: false,
            },
        );
        // a transaction nobody gives work to still completes
        self.idb_queue_check(id);
        id
    }

    fn idb_queue_check(&mut self, tx: u64) {
        let handle = match self.w_idb().txs.get_mut(&tx) {
            Some(t) if t.state == TxState::Active && !t.check_queued => {
                t.check_queued = true;
                t.handle.clone()
            }
            _ => return,
        };
        self.idb_schedule(&handle, "%idb_check", vec![]);
    }

    fn idb_check_tx(&mut self, tx: u64) -> R<()> {
        let Some(t) = self.w_idb().txs.get_mut(&tx) else {
            return Ok(());
        };
        t.check_queued = false;
        if t.state != TxState::Active || t.pending > 0 {
            return Ok(());
        }
        t.state = TxState::Finished;
        let handle = t.handle.clone();
        let open = t.open_request.take();
        let version_change = t.mode == Mode::VersionChange;
        self.idb_fire(&[handle], "complete", false, vec![])?;
        if let Some(req) = open {
            if version_change {
                req.set_own("readyState", V::str("done"));
                req.set_own("transaction", V::Null);
                self.idb_fire(&[req], "success", false, vec![])?;
            }
        }
        Ok(())
    }

    pub(super) fn idb_abort(&mut self, tx: u64, error: Option<V>) {
        let Some(t) = self.w_idb().txs.get_mut(&tx) else {
            return;
        };
        if t.state != TxState::Active {
            return;
        }
        t.state = TxState::Finished;
        let (conn, snapshot, existed, handle, open) = (
            t.conn,
            t.snapshot.take(),
            t.existed,
            t.handle.clone(),
            t.open_request.take(),
        );
        let version_change = t.mode == Mode::VersionChange;
        if let Some(e) = error {
            handle.set_own("error", e);
        }
        if let Some(c) = self.w_idb().conns.get(&conn) {
            let key = (c.origin.clone(), c.name.clone());
            match snapshot {
                Some(db) => {
                    self.engine.idb_data().dbs.insert(key, db);
                }
                None if version_change && !existed => {
                    self.engine.idb_data().dbs.remove(&key);
                }
                None => {}
            }
        }
        self.idb_schedule(&handle, "%idb_aborted", vec![]);
        if let Some(req) = open {
            req.set_own("%aborted", V::Bool(true));
        }
    }

    fn idb_fire_aborted(&mut self, tx: u64) -> R<()> {
        let Some(t) = self.w_idb().txs.get(&tx) else {
            return Ok(());
        };
        let handle = t.handle.clone();
        let db = handle.own("db").unwrap_or(V::Null);
        self.idb_fire(&[handle.clone(), db], "abort", true, vec![])?;
        Ok(())
    }

    // ───────────────────────────── requests ─────────────────────────────

    /// Run `op` now against the data and queue the request's `success` or `error` event.
    fn idb_request(
        &mut self,
        source: &V,
        tx: u64,
        op: impl FnOnce(&mut Self) -> R<Result<V, DomErr>>,
    ) -> R<V> {
        let handle = self.w_idb().txs.get(&tx).map(|t| t.handle.clone());
        let active = self
            .w_idb()
            .txs
            .get(&tx)
            .is_some_and(|t| t.state == TxState::Active);
        if !active {
            return throw(
                self,
                "TransactionInactiveError",
                "The transaction has finished.",
            );
        }
        let req = self.new_request(source.clone(), handle.as_ref());
        req.set_own("%tx", V::Num(tx as f64));
        match op(self)? {
            Ok(v) => req.set_own("%result", v),
            Err(e) => {
                let ev = self.dom_error(&e);
                req.set_own("%error", ev);
            }
        }
        if let Some(t) = self.w_idb().txs.get_mut(&tx) {
            t.pending += 1;
        }
        self.idb_schedule(&req, "%idb_deliver", vec![]);
        Ok(req)
    }

    fn idb_deliver(&mut self, req: &V) -> R<()> {
        let tx = Self::tx_id_of(req);
        req.set_own("readyState", V::str("done"));
        let err = req.own("%error");
        let (ty, bubbles) = if err.is_some() {
            ("error", true)
        } else {
            ("success", false)
        };
        if let Some(e) = &err {
            req.set_own("error", e.clone());
        } else {
            req.set_own("result", req.own("%result").unwrap_or(V::Undef));
        }
        let mut path = vec![req.clone()];
        if let Some(t) = tx.and_then(|id| self.w_idb().txs.get(&id)) {
            path.push(t.handle.clone());
            path.push(t.handle.own("db").unwrap_or(V::Null));
        }
        let not_prevented = self.idb_fire(&path, ty, bubbles, vec![])?;
        if let Some(id) = tx {
            if err.is_some() && not_prevented {
                self.idb_abort(id, err);
            }
            if let Some(t) = self.w_idb().txs.get_mut(&id) {
                t.pending = t.pending.saturating_sub(1);
            }
            self.idb_queue_check(id);
        }
        Ok(())
    }

    // ───────────────────────────── the dispatcher ─────────────────────────────

    pub(super) fn idb_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        // internal timer targets
        match name {
            "%idb_open" => {
                if this.own("%aborted").is_none() {
                    self.idb_do_open(this)?;
                }
                return Ok(Some(V::Undef));
            }
            "%idb_delete" => {
                self.idb_do_delete(this)?;
                return Ok(Some(V::Undef));
            }
            "%idb_deliver" => {
                self.idb_deliver(this)?;
                return Ok(Some(V::Undef));
            }
            "%idb_check" => {
                if let Some(id) = Self::tx_id_of(this) {
                    self.idb_check_tx(id)?;
                }
                return Ok(Some(V::Undef));
            }
            "%idb_aborted" => {
                if let Some(id) = Self::tx_id_of(this) {
                    self.idb_fire_aborted(id)?;
                }
                return Ok(Some(V::Undef));
            }
            "addEventListener" | "removeEventListener" => {
                let ty = self.to_str(&arg(args, 0))?;
                let key = format!("%l_{ty}");
                let mut list = this
                    .own(&key)
                    .and_then(|l| l.array_items())
                    .unwrap_or_default();
                let f = arg(args, 1);
                if name == "addEventListener" {
                    list.push(f);
                } else {
                    list.retain(|x| !x.same_obj(&f));
                }
                this.set_own(&key, V::array(list));
                return Ok(Some(V::Undef));
            }
            "dispatchEvent" => return Ok(Some(V::Bool(true))),
            _ => {}
        }
        let kind = match this.own("%idb") {
            Some(V::Str(k)) => k.to_string(),
            _ => return Ok(None),
        };
        match kind.as_str() {
            "db" => self.idb_db_method(this, name, args),
            "tx" => self.idb_tx_method(this, name, args),
            "store" => self.idb_store_method(this, name, args, None),
            "index" => {
                let store = this.own("%storeobj").unwrap_or(V::Undef);
                self.idb_store_method(&store, name, args, Some(this))
            }
            "cursor" => self.idb_cursor_method(this, name, args),
            "range" => match name {
                "includes" => {
                    let Some(r) = self.range_from_v(this)?.ok().flatten() else {
                        return Ok(Some(V::Bool(true)));
                    };
                    match self.key_from_v(&arg(args, 0))? {
                        Ok(k) => Ok(Some(V::Bool(r.contains(&k)))),
                        Err(e) => {
                            let ev = self.dom_error(&e);
                            Err(Ctl::Throw(ev))
                        }
                    }
                }
                _ => Ok(None),
            },
            "strlist" => match name {
                "contains" => {
                    let n = self.to_str(&arg(args, 0))?;
                    let items = this
                        .own("%gen_items")
                        .and_then(|i| i.array_items())
                        .unwrap_or_default();
                    Ok(Some(V::Bool(
                        items.iter().any(|x| matches!(x, V::Str(s) if **s == *n)),
                    )))
                }
                "item" => {
                    let i = self.to_num(&arg(args, 0))? as usize;
                    Ok(Some(this.own(&i.to_string()).unwrap_or(V::Null)))
                }
                _ => Ok(None),
            },
            _ => Ok(None),
        }
    }

    fn conn_of(&mut self, db: &V) -> Option<u64> {
        match db.own("%conn") {
            Some(V::Num(n)) => Some(n as u64),
            _ => None,
        }
    }

    fn db_key(&mut self, conn: u64) -> Option<(String, String)> {
        self.w_idb()
            .conns
            .get(&conn)
            .map(|c| (c.origin.clone(), c.name.clone()))
    }

    fn idb_db_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let Some(conn) = self.conn_of(this) else {
            return Ok(None);
        };
        Ok(Some(match name {
            "close" => {
                if let Some(c) = self.w_idb().conns.get_mut(&conn) {
                    c.closed = true;
                }
                V::Undef
            }
            "createObjectStore" => {
                let Some(tx) = self
                    .w_idb()
                    .txs
                    .iter()
                    .find(|(_, t)| {
                        t.conn == conn
                            && t.mode == Mode::VersionChange
                            && t.state == TxState::Active
                    })
                    .map(|(id, _)| *id)
                else {
                    return throw(
                        self,
                        "InvalidStateError",
                        "The database is not running a version change transaction.",
                    )
                    .map(Some);
                };
                let store_name = self.to_str(&arg(args, 0))?;
                let opts = arg(args, 1);
                let key = self.db_key(conn).ok_or(Ctl::Unsupported("db".into()))?;
                let path = match opts.own("keyPath") {
                    Some(V::Str(s)) => Some(KeyPath(vec![s.to_string()], false)),
                    Some(v) if v.is_array() => {
                        let mut ps = Vec::new();
                        for p in v.array_items().unwrap_or_default() {
                            ps.push(self.to_str(&p)?);
                        }
                        Some(KeyPath(ps, true))
                    }
                    _ => None,
                };
                let auto = opts.own("autoIncrement").is_some_and(|v| v.truthy());
                let db = self.engine.idb_data().dbs.entry(key).or_default();
                if db.stores.iter().any(|s| s.name == store_name) {
                    return throw(
                        self,
                        "ConstraintError",
                        "A store with the specified name already exists.",
                    )
                    .map(Some);
                }
                db.stores.push(Store {
                    name: store_name.clone(),
                    path,
                    auto,
                    next: 1,
                    rows: Vec::new(),
                    indexes: Vec::new(),
                });
                self.idb_refresh_names(this, conn);
                if let Some(t) = self.w_idb().txs.get_mut(&tx) {
                    t.scope.push(store_name.clone());
                }
                self.idb_store_obj(tx, &store_name)
            }
            "deleteObjectStore" => {
                let store_name = self.to_str(&arg(args, 0))?;
                let key = self.db_key(conn).ok_or(Ctl::Unsupported("db".into()))?;
                let db = self.engine.idb_data().dbs.entry(key).or_default();
                let before = db.stores.len();
                db.stores.retain(|s| s.name != store_name);
                if db.stores.len() == before {
                    return throw(
                        self,
                        "NotFoundError",
                        "The specified object store was not found.",
                    )
                    .map(Some);
                }
                self.idb_refresh_names(this, conn);
                V::Undef
            }
            "transaction" => {
                if self.w_idb().conns.get(&conn).is_some_and(|c| c.closed) {
                    return throw(
                        self,
                        "InvalidStateError",
                        "The database connection is closing.",
                    )
                    .map(Some);
                }
                let scope: Vec<String> = match arg(args, 0) {
                    V::Str(s) => vec![s.to_string()],
                    v => {
                        let mut out = Vec::new();
                        for x in self.iterate(&v)? {
                            out.push(self.to_str(&x)?);
                        }
                        out
                    }
                };
                let mode = match args.get(1) {
                    Some(V::Str(m)) if &**m == "readwrite" => Mode::ReadWrite,
                    Some(V::Str(m)) if &**m == "readonly" => Mode::ReadOnly,
                    None | Some(V::Undef) => Mode::ReadOnly,
                    _ => {
                        return self
                            .type_error("The mode provided is not a valid enum value.")
                            .map(Some)
                    }
                };
                let key = self.db_key(conn).ok_or(Ctl::Unsupported("db".into()))?;
                let db = self
                    .engine
                    .idb_data()
                    .dbs
                    .get(&key)
                    .cloned()
                    .unwrap_or_default();
                for s in &scope {
                    if !db.stores.iter().any(|st| &st.name == s) {
                        return throw(
                            self,
                            "NotFoundError",
                            "One of the specified object stores was not found.",
                        )
                        .map(Some);
                    }
                }
                if scope.is_empty() {
                    return throw(
                        self,
                        "InvalidAccessError",
                        "The storeNames parameter is empty.",
                    )
                    .map(Some);
                }
                let snapshot = (mode == Mode::ReadWrite).then(|| db);
                let id = self.idb_new_tx(conn, scope, mode, snapshot, true, this);
                self.w_idb().txs[&id].handle.clone()
            }
            _ => return Ok(None),
        }))
    }

    fn idb_refresh_names(&mut self, db: &V, conn: u64) {
        let Some(key) = self.db_key(conn) else { return };
        let names: Vec<String> = self
            .engine
            .idb_data()
            .dbs
            .get(&key)
            .map_or(Vec::new(), |d| {
                d.stores.iter().map(|s| s.name.clone()).collect()
            });
        let list = self.string_list(names);
        db.set_own("objectStoreNames", list);
    }

    fn idb_store_obj(&mut self, tx: u64, store: &str) -> V {
        let Some(t) = self.w_idb().txs.get(&tx) else {
            return V::Null;
        };
        let (conn, handle) = (t.conn, t.handle.clone());
        let key = self.db_key(conn);
        let (path, auto, index_names) = key
            .and_then(|k| {
                self.engine
                    .idb_data()
                    .dbs
                    .get(&k)
                    .and_then(|d| d.stores.iter().find(|s| s.name == store).cloned())
            })
            .map_or((None, false, Vec::new()), |s| {
                (
                    s.path.clone(),
                    s.auto,
                    s.indexes.iter().map(|i| i.name.clone()).collect(),
                )
            });
        let kp = match &path {
            None => V::Null,
            Some(KeyPath(p, false)) => V::str(&p[0]),
            Some(KeyPath(p, true)) => V::array(p.iter().map(|x| V::str(x)).collect()),
        };
        let names = self.string_list(index_names);
        let o = self.idb_obj(
            "store",
            vec![
                ("name", V::str(store)),
                ("keyPath", kp),
                ("autoIncrement", V::Bool(auto)),
                ("transaction", handle),
                ("indexNames", names),
            ],
        );
        o.set_own("%tx", V::Num(tx as f64));
        o
    }

    fn idb_tx_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let Some(tx) = Self::tx_id_of(this) else {
            return Ok(None);
        };
        Ok(Some(match name {
            "objectStore" => {
                let n = self.to_str(&arg(args, 0))?;
                let mode_vc = self
                    .w_idb()
                    .txs
                    .get(&tx)
                    .is_some_and(|t| t.mode == Mode::VersionChange);
                let in_scope = self
                    .w_idb()
                    .txs
                    .get(&tx)
                    .is_some_and(|t| t.scope.contains(&n) || t.mode == Mode::VersionChange);
                if !in_scope {
                    return throw(
                        self,
                        "NotFoundError",
                        "The requested object store is not part of this transaction.",
                    )
                    .map(Some);
                }
                let _ = mode_vc;
                self.idb_store_obj(tx, &n)
            }
            "abort" => {
                if self
                    .w_idb()
                    .txs
                    .get(&tx)
                    .is_none_or(|t| t.state != TxState::Active)
                {
                    return throw(
                        self,
                        "InvalidStateError",
                        "The transaction has already finished.",
                    )
                    .map(Some);
                }
                self.idb_abort(tx, None);
                V::Undef
            }
            "commit" => {
                self.idb_queue_check(tx);
                V::Undef
            }
            _ => return Ok(None),
        }))
    }

    // ───────────────────────────── store and index operations ─────────────────────────────

    fn with_store<T>(
        &mut self,
        tx: u64,
        store: &str,
        f: impl FnOnce(&mut Store) -> T,
    ) -> Option<T> {
        let conn = self.w_idb().txs.get(&tx)?.conn;
        let key = self.db_key(conn)?;
        let db = self.engine.idb_data().dbs.get_mut(&key)?;
        db.stores.iter_mut().find(|s| s.name == store).map(f)
    }

    fn require_write(&mut self, tx: u64) -> Result<(), DomErr> {
        match self.w_idb().txs.get(&tx).map(|t| t.mode) {
            Some(Mode::ReadWrite | Mode::VersionChange) => Ok(()),
            _ => Err(("ReadOnlyError", "The transaction is read-only.".to_string())),
        }
    }

    fn idb_store_method(
        &mut self,
        store_obj: &V,
        name: &str,
        args: &[V],
        index_obj: Option<&V>,
    ) -> R<Option<V>> {
        let Some(tx) = Self::tx_id_of(store_obj) else {
            return Ok(None);
        };
        let store_name = match store_obj.own("name") {
            Some(V::Str(s)) => s.to_string(),
            _ => return Ok(None),
        };
        let index_name = index_obj.and_then(|i| {
            if let Some(V::Str(s)) = i.own("name") {
                Some(s.to_string())
            } else {
                None
            }
        });
        let source = index_obj.cloned().unwrap_or_else(|| store_obj.clone());
        Ok(Some(match name {
            "add" | "put" if index_obj.is_none() => {
                let value = self.v_to_ival(&arg(args, 0), 0)?;
                let explicit = match args.get(1) {
                    Some(k) if !matches!(k, V::Undef) => Some(self.key_from_v(k)?),
                    _ => None,
                };
                let overwrite = name == "put";
                let sn = store_name.clone();
                return self
                    .idb_request(&source, tx, move |me| {
                        if let Err(e) = me.require_write(tx) {
                            return Ok(Err(e));
                        }
                        let explicit = match explicit {
                            Some(Ok(k)) => Some(k),
                            Some(Err(e)) => return Ok(Err(e)),
                            None => None,
                        };
                        let r =
                            me.with_store(tx, &sn, |s| store_put(s, value, explicit, overwrite));
                        match r {
                            Some(Ok(k)) => Ok(Ok(me.key_to_v(&k))),
                            Some(Err(e)) => Ok(Err(e)),
                            None => Ok(Err((
                                "NotFoundError",
                                "The object store was deleted.".into(),
                            ))),
                        }
                    })
                    .map(Some);
            }
            "get" | "getKey" | "getAll" | "getAllKeys" | "count" | "openCursor"
            | "openKeyCursor" | "delete" | "clear" => {
                let range = if matches!(name, "clear") {
                    Ok(None)
                } else {
                    self.range_from_v(&arg(args, 0))?
                };
                let range = match range {
                    Ok(r) => r,
                    Err(e) => {
                        let ev = self.dom_error(&e);
                        return Err(Ctl::Throw(ev));
                    }
                };
                if matches!(name, "get" | "getKey" | "delete") && range.is_none() {
                    return throw(self, "DataError", "The parameter is not a valid key.").map(Some);
                }
                let limit = if matches!(name, "getAll" | "getAllKeys") {
                    match args.get(1) {
                        Some(V::Num(n)) if *n > 0.0 => Some(*n as usize),
                        _ => None,
                    }
                } else {
                    None
                };
                if matches!(name, "openCursor" | "openKeyCursor") {
                    let dir = match args.get(1) {
                        Some(V::Str(s)) => s.to_string(),
                        _ => "next".to_string(),
                    };
                    return self
                        .idb_open_cursor(
                            &source,
                            tx,
                            &store_name,
                            index_name.as_deref(),
                            range,
                            &dir,
                            name == "openKeyCursor",
                        )
                        .map(Some);
                }
                let sn = store_name.clone();
                let ix = index_name.clone();
                let op = name.to_string();
                return self
                    .idb_request(&source, tx, move |me| {
                        if matches!(op.as_str(), "delete" | "clear") {
                            if let Err(e) = me.require_write(tx) {
                                return Ok(Err(e));
                            }
                        }
                        let found = me.with_store(tx, &sn, |s| {
                            store_query(s, ix.as_deref(), &op, range.as_ref(), limit)
                        });
                        let Some(found) = found else {
                            return Ok(Err((
                                "NotFoundError",
                                "The object store was deleted.".into(),
                            )));
                        };
                        let out = match found {
                            Query::One(Some((_, pk, v))) => {
                                if op == "getKey" {
                                    me.key_to_v(&pk)
                                } else {
                                    me.ival_to_v(&v)
                                }
                            }
                            Query::One(None) => V::Undef,
                            Query::Many(rows) => {
                                let items: Vec<V> = rows
                                    .iter()
                                    .map(|(k, pk, v)| {
                                        if op == "getAllKeys" {
                                            me.key_to_v(&if ix.is_some() {
                                                pk.clone()
                                            } else {
                                                k.clone()
                                            })
                                        } else {
                                            me.ival_to_v(v)
                                        }
                                    })
                                    .collect();
                                V::array(items)
                            }
                            Query::Count(n) => V::Num(n as f64),
                            Query::Done => V::Undef,
                        };
                        Ok(Ok(out))
                    })
                    .map(Some);
            }
            "createIndex" if index_obj.is_none() => {
                let ix_name = self.to_str(&arg(args, 0))?;
                let opts = arg(args, 2);
                let path = match arg(args, 1) {
                    V::Str(s) => KeyPath(vec![s.to_string()], false),
                    v if v.is_array() => {
                        let mut ps = Vec::new();
                        for p in v.array_items().unwrap_or_default() {
                            ps.push(self.to_str(&p)?);
                        }
                        KeyPath(ps, true)
                    }
                    _ => {
                        return throw(
                            self,
                            "SyntaxError",
                            "The keyPath argument contains an invalid key path.",
                        )
                        .map(Some)
                    }
                };
                let unique = opts.own("unique").is_some_and(|v| v.truthy());
                let multi = opts.own("multiEntry").is_some_and(|v| v.truthy());
                let in_upgrade = self
                    .w_idb()
                    .txs
                    .get(&tx)
                    .is_some_and(|t| t.mode == Mode::VersionChange);
                if !in_upgrade {
                    return throw(
                        self,
                        "InvalidStateError",
                        "The database is not running a version change transaction.",
                    )
                    .map(Some);
                }
                let ixc = ix_name.clone();
                let r = self.with_store(tx, &store_name, move |s| {
                    if s.indexes.iter().any(|i| i.name == ixc) {
                        return Err((
                            "ConstraintError",
                            "An index with the specified name already exists.".to_string(),
                        ));
                    }
                    s.indexes.push(Index {
                        name: ixc,
                        path,
                        unique,
                        multi,
                    });
                    Ok(())
                });
                if let Some(Err(e)) = r {
                    let ev = self.dom_error(&e);
                    return Err(Ctl::Throw(ev));
                }
                let ixo = self.idb_index_obj(store_obj, tx, &ix_name);
                self.idb_refresh_store_indexes(store_obj, tx, &store_name);
                ixo
            }
            "deleteIndex" if index_obj.is_none() => {
                let ix_name = self.to_str(&arg(args, 0))?;
                self.with_store(tx, &store_name, |s| s.indexes.retain(|i| i.name != ix_name));
                self.idb_refresh_store_indexes(store_obj, tx, &store_name);
                V::Undef
            }
            "index" if index_obj.is_none() => {
                let ix_name = self.to_str(&arg(args, 0))?;
                let exists = self
                    .with_store(tx, &store_name, |s| s.index(&ix_name).is_some())
                    .unwrap_or(false);
                if !exists {
                    return throw(self, "NotFoundError", "The specified index was not found.")
                        .map(Some);
                }
                self.idb_index_obj(store_obj, tx, &ix_name)
            }
            _ => return Ok(None),
        }))
    }

    fn idb_refresh_store_indexes(&mut self, store_obj: &V, tx: u64, store: &str) {
        let names = self
            .with_store(tx, store, |s| {
                s.indexes.iter().map(|i| i.name.clone()).collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let list = self.string_list(names);
        store_obj.set_own("indexNames", list);
    }

    fn idb_index_obj(&mut self, store_obj: &V, tx: u64, ix_name: &str) -> V {
        let store_name = match store_obj.own("name") {
            Some(V::Str(s)) => s.to_string(),
            _ => String::new(),
        };
        let info = self
            .with_store(tx, &store_name, |s| s.index(ix_name).cloned())
            .flatten();
        let Some(ix) = info else { return V::Null };
        let kp = if ix.path.1 {
            V::array(ix.path.0.iter().map(|x| V::str(x)).collect())
        } else {
            V::str(&ix.path.0[0])
        };
        let o = self.idb_obj(
            "index",
            vec![
                ("name", V::str(ix_name)),
                ("keyPath", kp),
                ("unique", V::Bool(ix.unique)),
                ("multiEntry", V::Bool(ix.multi)),
                ("objectStore", store_obj.clone()),
                (
                    "transaction",
                    store_obj.own("transaction").unwrap_or(V::Null),
                ),
            ],
        );
        o.set_own("%tx", V::Num(tx as f64));
        o.set_own("%storeobj", store_obj.clone());
        o
    }

    // ───────────────────────────── cursors ─────────────────────────────

    #[allow(clippy::too_many_arguments)]
    fn idb_open_cursor(
        &mut self,
        source: &V,
        tx: u64,
        store: &str,
        index: Option<&str>,
        range: Option<Range>,
        dir: &str,
        key_only: bool,
    ) -> R<V> {
        let sn = store.to_string();
        let ix = index.map(str::to_string);
        let entries = self
            .with_store(tx, &sn, |s| match &ix {
                Some(i) => s
                    .index(i)
                    .map(|ixd| s.index_entries(ixd))
                    .unwrap_or_default(),
                None => s
                    .rows
                    .iter()
                    .map(|(k, v)| (k.clone(), k.clone(), v.clone()))
                    .collect(),
            })
            .unwrap_or_default();
        let mut entries: Vec<(Key, Key, IVal)> = entries
            .into_iter()
            .filter(|(k, _, _)| range.as_ref().is_none_or(|r| r.contains(k)))
            .collect();
        let reverse = dir.starts_with("prev");
        if reverse {
            entries.reverse();
        }
        if dir.ends_with("unique") {
            let mut seen: Vec<Key> = Vec::new();
            entries.retain(|(k, _, _)| {
                if seen.last() == Some(k) {
                    false
                } else {
                    seen.push(k.clone());
                    true
                }
            });
        }
        let req_cell: std::cell::Cell<Option<V>> = std::cell::Cell::new(None);
        let id = self.idb_id();
        let src = source.clone();
        let sn2 = sn.clone();
        let ix2 = ix.clone();
        let dir_s = dir.to_string();
        let req = self.idb_request(source, tx, |me| {
            let cursor = me.idb_obj(
                "cursor",
                vec![
                    ("source", src),
                    ("direction", V::str(&dir_s)),
                    ("key", V::Undef),
                    ("primaryKey", V::Undef),
                ],
            );
            cursor.set_own("%cursor", V::Num(id as f64));
            req_cell.set(Some(cursor.clone()));
            Ok(Ok(V::Undef))
        })?;
        let handle = req_cell.take().unwrap_or(V::Null);
        self.w_idb().cursors.insert(
            id,
            CursorState {
                entries,
                pos: 0,
                tx,
                store: sn2,
                index: ix2,
                key_only,
                request: req.clone(),
                handle: handle.clone(),
                direction: dir.to_string(),
            },
        );
        let first = self.idb_cursor_position(id);
        req.set_own("%result", first);
        Ok(req)
    }

    /// Point the cursor object at its current entry and return what the request resolves to.
    fn idb_cursor_position(&mut self, id: u64) -> V {
        let Some(c) = self.w_idb().cursors.get(&id) else {
            return V::Null;
        };
        let handle = c.handle.clone();
        match c.entries.get(c.pos).cloned() {
            Some((k, pk, v)) => {
                let key_only = c.key_only;
                let (kv, pkv) = (self.key_to_v(&k), self.key_to_v(&pk));
                handle.set_own("key", kv);
                handle.set_own("primaryKey", pkv);
                if !key_only {
                    let vv = self.ival_to_v(&v);
                    handle.set_own("value", vv);
                }
                handle
            }
            None => V::Null,
        }
    }

    fn idb_cursor_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let Some(V::Num(idn)) = this.own("%cursor") else {
            return Ok(None);
        };
        let id = idn as u64;
        let (tx, store, req) = match self.w_idb().cursors.get(&id) {
            Some(c) => (c.tx, c.store.clone(), c.request.clone()),
            None => return Ok(None),
        };
        Ok(Some(match name {
            "continue" | "advance" | "continuePrimaryKey" => {
                let active = self
                    .w_idb()
                    .txs
                    .get(&tx)
                    .is_some_and(|t| t.state == TxState::Active);
                if !active {
                    return throw(
                        self,
                        "TransactionInactiveError",
                        "The transaction is not active.",
                    )
                    .map(Some);
                }
                let target = if name == "advance" {
                    let n = self.to_num(&arg(args, 0))?;
                    if !(n >= 1.0) {
                        return self.type_error("A count argument with value 0 (zero) was supplied, must be greater than 0.").map(Some);
                    }
                    None
                } else {
                    match args.first() {
                        Some(k) if !matches!(k, V::Undef) => match self.key_from_v(k)? {
                            Ok(k) => Some(k),
                            Err(e) => {
                                let ev = self.dom_error(&e);
                                return Err(Ctl::Throw(ev));
                            }
                        },
                        _ => None,
                    }
                };
                let count = if name == "advance" {
                    self.to_num(&arg(args, 0))? as usize
                } else {
                    1
                };
                if let Some(c) = self.w_idb().cursors.get_mut(&id) {
                    let reverse = c.direction.starts_with("prev");
                    c.pos += count;
                    if let Some(t) = &target {
                        while c.pos < c.entries.len() {
                            let k = &c.entries[c.pos].0;
                            let reached = if reverse { k <= t } else { k >= t };
                            if reached {
                                break;
                            }
                            c.pos += 1;
                        }
                    }
                }
                let next = self.idb_cursor_position(id);
                req.set_own("readyState", V::str("pending"));
                req.set_own("%result", next);
                req.remove_own("%error");
                if let Some(t) = self.w_idb().txs.get_mut(&tx) {
                    t.pending += 1;
                }
                self.idb_schedule(&req, "%idb_deliver", vec![]);
                V::Undef
            }
            "update" => {
                let value = self.v_to_ival(&arg(args, 0), 0)?;
                let pk = self
                    .w_idb()
                    .cursors
                    .get(&id)
                    .and_then(|c| c.entries.get(c.pos))
                    .map(|e| e.1.clone());
                let src = this.own("source").unwrap_or(V::Undef);
                let sn = store.clone();
                return self
                    .idb_request(&src, tx, move |me| {
                        if let Err(e) = me.require_write(tx) {
                            return Ok(Err(e));
                        }
                        let Some(pk) = pk else {
                            return Ok(Err((
                                "InvalidStateError",
                                "The cursor is exhausted.".into(),
                            )));
                        };
                        match me.with_store(tx, &sn, |s| store_put(s, value, Some(pk), true)) {
                            Some(Ok(k)) => Ok(Ok(me.key_to_v(&k))),
                            Some(Err(e)) => Ok(Err(e)),
                            None => Ok(Err((
                                "NotFoundError",
                                "The object store was deleted.".into(),
                            ))),
                        }
                    })
                    .map(Some);
            }
            "delete" => {
                let pk = self
                    .w_idb()
                    .cursors
                    .get(&id)
                    .and_then(|c| c.entries.get(c.pos))
                    .map(|e| e.1.clone());
                let src = this.own("source").unwrap_or(V::Undef);
                let sn = store.clone();
                return self
                    .idb_request(&src, tx, move |me| {
                        if let Err(e) = me.require_write(tx) {
                            return Ok(Err(e));
                        }
                        if let Some(pk) = pk {
                            me.with_store(tx, &sn, |s| {
                                if let Ok(i) = s.find(&pk) {
                                    s.rows.remove(i);
                                }
                            });
                        }
                        Ok(Ok(V::Undef))
                    })
                    .map(Some);
            }
            _ => return Ok(None),
        }))
    }
}

// ───────────────────────────── store algorithms ─────────────────────────────

fn store_put(
    s: &mut Store,
    mut value: IVal,
    explicit: Option<Key>,
    overwrite: bool,
) -> Result<Key, DomErr> {
    let inline = s.path.is_some();
    if inline && explicit.is_some() {
        return Err((
            "DataError",
            "The object store uses in-line keys and the key parameter was provided.".into(),
        ));
    }
    let key = if let Some(path) = &s.path {
        match eval_path(path, &value).as_ref().and_then(key_from_ival) {
            Some(k) => k,
            None if s.auto && !path.1 => {
                let k = s.next;
                if !set_path(&mut value, &path.0[0], IVal::Num(k as f64)) {
                    return Err((
                        "DataError",
                        "Evaluating the object store's key path did not yield a value.".into(),
                    ));
                }
                Key::Num(k as f64)
            }
            None => {
                return Err((
                    "DataError",
                    "Evaluating the object store's key path did not yield a value.".into(),
                ))
            }
        }
    } else {
        match explicit {
            Some(k) => k,
            None if s.auto => Key::Num(s.next as f64),
            None => return Err(("DataError", "The object store uses out-of-line keys and has no key generator and the key parameter was not provided.".into())),
        }
    };
    if let Key::Num(n) = &key {
        if s.auto && *n >= s.next as f64 {
            s.next = n.floor() as i64 + 1;
        }
    }
    let existing = s.find(&key);
    if existing.is_ok() && !overwrite {
        return Err((
            "ConstraintError",
            "Unable to add key to index: a record with the key already exists.".into(),
        ));
    }
    // unique indexes
    for ix in &s.indexes {
        if !ix.unique {
            continue;
        }
        let mine: Vec<Key> = match eval_path(&ix.path, &value) {
            Some(IVal::Arr(items)) if ix.multi => items.iter().filter_map(key_from_ival).collect(),
            Some(v) => key_from_ival(&v).into_iter().collect(),
            None => Vec::new(),
        };
        for (pk, row) in &s.rows {
            if *pk == key {
                continue;
            }
            let theirs: Vec<Key> = match eval_path(&ix.path, row) {
                Some(IVal::Arr(items)) if ix.multi => {
                    items.iter().filter_map(key_from_ival).collect()
                }
                Some(v) => key_from_ival(&v).into_iter().collect(),
                None => Vec::new(),
            };
            if mine.iter().any(|m| theirs.contains(m)) {
                return Err(("ConstraintError", format!("Unable to add key to index '{}': at least one key does not satisfy the uniqueness requirements.", ix.name)));
            }
        }
    }
    match existing {
        Ok(i) => s.rows[i] = (key.clone(), value),
        Err(i) => s.rows.insert(i, (key.clone(), value)),
    }
    Ok(key)
}

enum Query {
    One(Option<(Key, Key, IVal)>),
    Many(Vec<(Key, Key, IVal)>),
    Count(usize),
    Done,
}

fn store_query(
    s: &mut Store,
    index: Option<&str>,
    op: &str,
    range: Option<&Range>,
    limit: Option<usize>,
) -> Query {
    let all: Vec<(Key, Key, IVal)> = match index {
        Some(i) => s
            .index(i)
            .map(|ixd| s.index_entries(ixd))
            .unwrap_or_default(),
        None => s
            .rows
            .iter()
            .map(|(k, v)| (k.clone(), k.clone(), v.clone()))
            .collect(),
    };
    let mut hits: Vec<(Key, Key, IVal)> = all
        .into_iter()
        .filter(|(k, _, _)| range.is_none_or(|r| r.contains(k)))
        .collect();
    match op {
        "get" | "getKey" => Query::One(hits.into_iter().next()),
        "getAll" | "getAllKeys" => {
            if let Some(n) = limit {
                hits.truncate(n);
            }
            Query::Many(hits)
        }
        "count" => Query::Count(hits.len()),
        "delete" => {
            let doomed: Vec<Key> = hits.into_iter().map(|(_, pk, _)| pk).collect();
            s.rows.retain(|(k, _)| !doomed.contains(k));
            Query::Done
        }
        "clear" => {
            s.rows.clear();
            Query::Done
        }
        _ => Query::Done,
    }
}

#[allow(dead_code)]
fn _keep(r: Result<(), DomErr>) -> Result<(), DomErr> {
    ensure(r)
}
