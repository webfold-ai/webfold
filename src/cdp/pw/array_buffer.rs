//! `ArrayBuffer` (its constructor, `slice`, `transfer`, `isView`) and `DataView` over the shared byte store.

use super::bytes::{read_bits, write_bits, ByteStore, Elem, View};
use super::eval::*;
use super::host::arg;
use super::typed_array::rel_index;
use super::typed_array::view_prop;
use super::value::*;
use std::rc::Rc;

/// The `DataView` getter and setter names and their element kinds (`getFloat64` is `Elem::F64`).
fn dataview_elem(name: &str) -> Option<Elem> {
    let ty = name
        .strip_prefix("get")
        .or_else(|| name.strip_prefix("set"))?;
    Some(match ty {
        "Int8" => Elem::I8,
        "Uint8" => Elem::U8,
        "Int16" => Elem::I16,
        "Uint16" => Elem::U16,
        "Int32" => Elem::I32,
        "Uint32" => Elem::U32,
        "Float16" => Elem::F16,
        "Float32" => Elem::F32,
        "Float64" => Elem::F64,
        "BigInt64" => Elem::BI64,
        "BigUint64" => Elem::BU64,
        _ => return None,
    })
}

/// `true` for a value that is an `ArrayBuffer` object.
pub(super) fn is_array_buffer(v: &V) -> bool {
    matches!(v, V::Obj(o) if matches!(&*o.kind.borrow(), Kind::ArrayBuffer(_)))
}

/// A `DataView` view behind a value, if it is one.
pub(super) fn data_view(v: &V) -> Option<View> {
    match v {
        V::Obj(o) => match &*o.kind.borrow() {
            Kind::DataView(view) => Some(view.clone()),
            _ => None,
        },
        _ => None,
    }
}

/// The byte length of an `ArrayBuffer` (0 once detached), or `None` for a value that is not one.
pub(super) fn buffer_byte_length(v: &V) -> Option<usize> {
    View::with_store(v, |st| if st.detached.get() { 0 } else { st.len() })
}

/// `ArrayBuffer` own properties: `byteLength`, `detached`, `maxByteLength`, `resizable`.
pub(super) fn buffer_prop(v: &V, key: &str) -> Option<V> {
    let n = buffer_byte_length(v)?;
    Some(match key {
        "byteLength" => V::Num(n as f64),
        "maxByteLength" => V::Num(n as f64),
        "detached" => V::Bool(View::with_store(v, |st| st.detached.get()).unwrap_or(false)),
        "resizable" => V::Bool(false),
        _ => return None,
    })
}

impl Interp<'_> {
    /// `new ArrayBuffer(byteLength)`.
    pub(super) fn construct_array_buffer(&mut self, args: &[V]) -> R {
        let n = match args.first() {
            Some(v) if !matches!(v, V::Undef) => self.to_num(v)?,
            _ => 0.0,
        };
        let n = if n.is_nan() { 0.0 } else { n.trunc() };
        if n < 0.0 || n > 9_007_199_254_740_991.0 {
            return throw(self, "RangeError", "Invalid array buffer length");
        }
        self.new_buffer(n as usize)
    }

    /// The `ArrayBuffer` methods (`slice`, `transfer`, `transferToFixedLength`). `None` for other names.
    pub(super) fn buffer_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let (detached, len) = match View::with_store(this, |st| (st.detached.get(), st.len())) {
            Some(x) => x,
            None => return Ok(None),
        };
        match name {
            "slice" => {
                if detached {
                    return self.type_error(
                        "Cannot perform ArrayBuffer.prototype.slice on a detached ArrayBuffer",
                    );
                }
                let s = rel_index(self.num_arg(args.first(), 0.0)?, len);
                let e = rel_index(self.num_arg(args.get(1), len as f64)?, len);
                let bytes = View::with_store(this, |st| st.data.borrow()[s..e.max(s)].to_vec())
                    .unwrap_or_default();
                Ok(Some(self.buffer_from_bytes(bytes)))
            }
            "transfer" | "transferToFixedLength" => {
                if detached {
                    return self.type_error(
                        "Cannot perform ArrayBuffer.prototype.transfer on a detached ArrayBuffer",
                    );
                }
                let new_len = match args.first() {
                    Some(v) if !matches!(v, V::Undef) => {
                        let n = self.to_num(v)?;
                        if n < 0.0 || !n.is_finite() {
                            return throw(self, "RangeError", "Invalid array buffer length")
                                .map(Some);
                        }
                        n as usize
                    }
                    _ => len,
                };
                let mut bytes = View::with_store(this, |st| st.take()).unwrap_or_default();
                bytes.resize(new_len, 0);
                Ok(Some(self.buffer_from_bytes(bytes)))
            }
            _ => Ok(None),
        }
    }

    /// `ArrayBuffer.isView(v)`: true for typed arrays and `DataView`s.
    pub(super) fn is_view_static(&self, v: &V) -> bool {
        matches!(v, V::Obj(o) if matches!(&*o.kind.borrow(), Kind::Typed(_) | Kind::DataView(_)))
    }

    fn num_arg(&mut self, v: Option<&V>, default: f64) -> R<f64> {
        match v {
            Some(v) if !matches!(v, V::Undef) => self.to_num(v),
            _ => Ok(default),
        }
    }

    /// `new DataView(buffer, byteOffset?, byteLength?)`.
    pub(super) fn construct_dataview(&mut self, args: &[V]) -> R {
        let buf = arg(args, 0);
        let Some(total) = buffer_byte_length(&buf).filter(|_| is_array_buffer(&buf)) else {
            return self
                .type_error("First argument to DataView constructor must be an ArrayBuffer");
        };
        let off_n = self.num_arg(args.get(1), 0.0)?;
        if off_n < 0.0 || !off_n.is_finite() || off_n as usize > total {
            return throw(
                self,
                "RangeError",
                &format!(
                    "Start offset {} is outside the bounds of the buffer",
                    num_to_string(off_n)
                ),
            );
        }
        let off = off_n as usize;
        let len = match args.get(2) {
            Some(v) if !matches!(v, V::Undef) => {
                let n = self.to_num(v)?;
                if n < 0.0 || !n.is_finite() || off + n as usize > total {
                    return throw(
                        self,
                        "RangeError",
                        &format!("Invalid DataView length {}", num_to_string(n)),
                    );
                }
                n as usize
            }
            _ => total - off,
        };
        Ok(V::Obj(Obj::new(Kind::DataView(View {
            buf,
            elem: Elem::U8,
            off,
            len,
        }))))
    }

    /// `DataView` own properties: `buffer`, `byteOffset`, `byteLength`.
    pub(super) fn dataview_prop(&self, view: &View, key: &str) -> Option<V> {
        Some(match key {
            "buffer" => view.buf.clone(),
            "byteLength" => V::Num(view.length() as f64),
            "byteOffset" => V::Num(if view.detached() { 0 } else { view.off } as f64),
            _ => return None,
        })
    }

    /// `DataView.prototype` getters and setters: `getUint16(offset, littleEndian)`, `setFloat64(offset, value, littleEndian)`.
    /// `None` for a name that is not one of them.
    pub(super) fn dataview_method(&mut self, view: &View, name: &str, args: &[V]) -> R<Option<V>> {
        let Some(elem) = dataview_elem(name) else {
            return Ok(None);
        };
        let is_set = name.starts_with("set");
        let off_n = self.to_num(&arg(args, 0))?;
        if off_n < 0.0 || !off_n.is_finite() {
            return throw(
                self,
                "RangeError",
                "Offset is outside the bounds of the DataView",
            )
            .map(Some);
        }
        let off = off_n as usize;
        let size = elem.size();
        let value_arg = if is_set { Some(arg(args, 1)) } else { None };
        let little = arg(args, if is_set { 2 } else { 1 }).truthy();
        let bits = match &value_arg {
            Some(v) => self.element_bits_for(elem, v)?,
            None => 0,
        };
        if view.detached() {
            return self.type_error("Cannot perform DataView operation on a detached ArrayBuffer");
        }
        if off + size > view.len {
            return throw(
                self,
                "RangeError",
                "Offset is outside the bounds of the DataView",
            )
            .map(Some);
        }
        let at = view.off + off;
        if is_set {
            View::with_store(&view.buf, |st| {
                let mut d = st.data.borrow_mut();
                write_bits(bits, &mut d[at..at + size], little);
            });
            return Ok(Some(V::Undef));
        }
        let raw = View::with_store(&view.buf, |st| {
            read_bits(&st.data.borrow()[at..at + size], little)
        })
        .unwrap_or(0);
        Ok(Some(elem.value(raw)))
    }

    /// The bits of a `DataView` setter's value (ToBigInt for the BigInt kinds, ToNumber otherwise).
    fn element_bits_for(&mut self, elem: Elem, v: &V) -> R<u64> {
        self.element_bits(elem, v)
    }
}

/// The `Object.prototype.toString` tag of a byte-store object (`ArrayBuffer`, `DataView`, or a typed array's name).
pub(super) fn byte_tag(o: &Obj) -> Option<&'static str> {
    match &*o.kind.borrow() {
        Kind::Typed(v) => Some(v.elem.name()),
        Kind::DataView(_) => Some("DataView"),
        Kind::ArrayBuffer(_) => Some("ArrayBuffer"),
        _ => None,
    }
}

impl Interp<'_> {
    /// The own properties of a typed array, `DataView` or `ArrayBuffer` (indexes, `length`, `byteLength`, `buffer`, ...).
    /// `None` for any other name, which then reads through the prototype.
    pub(super) fn byte_prop(&self, obj: &V, key: &str) -> Option<V> {
        let V::Obj(o) = obj else { return None };
        if key == "constructor" {
            return byte_tag(o).map(|n| V::host(Host::Global(n)));
        }
        let kind = o.kind.borrow();
        match &*kind {
            Kind::Typed(v) => view_prop(v, false, key),
            Kind::DataView(v) => self.dataview_prop(v, key),
            Kind::ArrayBuffer(_) => buffer_prop(obj, key),
            _ => None,
        }
    }

    /// The methods of a typed array, `DataView` or `ArrayBuffer`. `None` for a name that is not one of them.
    pub(super) fn byte_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        enum B {
            Typed(View),
            Data(View),
            Buffer,
        }
        let target = match this {
            V::Obj(o) => match &*o.kind.borrow() {
                Kind::Typed(v) => B::Typed(v.clone()),
                Kind::DataView(v) => B::Data(v.clone()),
                Kind::ArrayBuffer(_) => B::Buffer,
                _ => return Ok(None),
            },
            _ => return Ok(None),
        };
        match target {
            B::Typed(v) => self.typed_method(this, &v, name, args),
            B::Data(v) => self.dataview_method(&v, name, args),
            B::Buffer => self.buffer_method(this, name, args),
        }
    }
}

/// The IndexedDB record form of a byte-store object: a typed array or `DataView` keeps its element type, offset and
/// length, plus its whole buffer (so a `subarray` reads back with the same `byteOffset` and `buffer`). `None` for
/// other values.
pub(super) fn byte_to_ival(v: &V) -> Option<super::idb::IVal> {
    use super::idb::IVal;
    let nums = |b: Vec<u8>| IVal::Arr(b.into_iter().map(|x| IVal::Num(f64::from(x))).collect());
    let whole = |view: &View| {
        View::with_store(&view.buf, |st| st.data.borrow().clone()).unwrap_or_default()
    };
    if let Some(view) = super::typed_array::typed_view(v) {
        return Some(IVal::Obj(vec![
            ("%typed".into(), IVal::Str(view.elem.name().into())),
            ("%off".into(), IVal::Num(view.off as f64)),
            ("%len".into(), IVal::Num(view.length() as f64)),
            ("%buf".into(), nums(whole(&view))),
        ]));
    }
    if let Some(view) = data_view(v) {
        return Some(IVal::Obj(vec![
            ("%typed".into(), IVal::Str("DataView".into())),
            ("%off".into(), IVal::Num(view.off as f64)),
            ("%len".into(), IVal::Num(view.length() as f64)),
            ("%buf".into(), nums(whole(&view))),
        ]));
    }
    if is_array_buffer(v) {
        let bytes = View::with_store(v, |st| st.data.borrow().clone()).unwrap_or_default();
        return Some(IVal::Obj(vec![("%abuf".into(), nums(bytes))]));
    }
    None
}

/// Rebuilds a byte-store object from its IndexedDB record (see `byte_to_ival`). `None` for other records.
pub(super) fn byte_from_ival(props: &[(String, super::idb::IVal)]) -> Option<V> {
    use super::idb::IVal;
    let num_bytes = |v: &IVal| -> Vec<u8> {
        match v {
            IVal::Arr(items) => items
                .iter()
                .map(|x| if let IVal::Num(n) = x { *n as u8 } else { 0 })
                .collect(),
            _ => Vec::new(),
        }
    };
    let find = |k: &str| props.iter().find(|(x, _)| x == k).map(|(_, v)| v);
    if let Some(bytes) = find("%abuf") {
        return Some(V::Obj(Obj::new(Kind::ArrayBuffer(ByteStore::from_vec(
            num_bytes(bytes),
        )))));
    }
    let Some(IVal::Str(name)) = find("%typed") else {
        return None;
    };
    let num = |k: &str| match find(k) {
        Some(IVal::Num(n)) => *n as usize,
        _ => 0,
    };
    let buf = V::Obj(Obj::new(Kind::ArrayBuffer(ByteStore::from_vec(
        find("%buf").map(num_bytes).unwrap_or_default(),
    ))));
    let (off, len) = (num("%off"), num("%len"));
    if name == "DataView" {
        return Some(V::Obj(Obj::new(Kind::DataView(View {
            buf,
            elem: Elem::U8,
            off,
            len,
        }))));
    }
    let elem = Elem::from_name(name)?;
    Some(V::Obj(Obj::new(Kind::Typed(View {
        buf,
        elem,
        off,
        len,
    }))))
}

impl Interp<'_> {
    /// `structuredClone(v, { transfer })`: each listed `ArrayBuffer` is detached and its bytes move to a new buffer,
    /// which the clone uses in place of the original (`seen` maps the old object to the new one).
    pub(super) fn transfer_buffers(&mut self, opts: &V, seen: &mut Vec<(*const Obj, V)>) -> R<()> {
        let list = opts
            .own("transfer")
            .and_then(|t| t.array_items())
            .unwrap_or_default();
        for b in list {
            let V::Obj(o) = &b else { continue };
            if !is_array_buffer(&b) {
                continue;
            }
            if View::with_store(&b, |st| st.detached.get()).unwrap_or(true) {
                return throw(
                    self,
                    "DataCloneError",
                    "An ArrayBuffer is detached and could not be cloned.",
                );
            }
            let bytes = View::with_store(&b, |st| st.take()).unwrap_or_default();
            let moved = self.buffer_from_bytes(bytes);
            seen.push((Rc::as_ptr(o), moved));
        }
        Ok(())
    }
}

/// `name` and `length` of a typed-array, `ArrayBuffer` or `DataView` constructor.
pub(super) fn global_ctor_prop(name: &str, key: &str) -> V {
    match key {
        "name" => V::str(name),
        _ if matches!(name, "ArrayBuffer" | "DataView") => V::Num(1.0),
        // %TypedArray% takes no arguments; each typed array constructor takes three
        _ if name == "TypedArray" => V::Num(0.0),
        _ => V::Num(3.0),
    }
}
