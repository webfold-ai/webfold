//! The byte store behind `ArrayBuffer`, and the element kinds that view it.
//!
//! An `ArrayBuffer` owns one [`ByteStore`]. A typed array or `DataView` is a view: `(buffer, element kind, byte
//! offset, length)`, so two views over one buffer see each other's writes, as in a browser. Element access reads and
//! writes the store directly; no element is held as a `V` until it is read.
//!
//! Caps: one buffer may be at most [`MAX_BUFFER_BYTES`] (256 MiB; larger is a `RangeError`), and all live buffers
//! together at most [`MAX_LIVE_BYTES`] (1 GiB), so a script that keeps allocating cannot exhaust the host. The live
//! total is kept by `ByteStore` itself: it is added on allocation and taken off in `Drop` and on detach.

use super::bigint::BigInt;
use super::value::V;
use std::cell::{Cell, RefCell};

/// The largest single `ArrayBuffer` (256 MiB). Chrome allows more; this engine stops here on purpose.
pub(super) const MAX_BUFFER_BYTES: usize = 256 << 20;
/// The total of all live `ArrayBuffer`s (1 GiB).
pub(super) const MAX_LIVE_BYTES: usize = 1 << 30;

thread_local! {
    static LIVE: Cell<usize> = const { Cell::new(0) };
}

/// This thread's live total. An entry that runs on a helper thread (`stack::on_big_stack`) starts from its caller's
/// total and hands its own back when it ends, so the count follows the script across the hop.
pub(super) fn live_now() -> usize {
    LIVE.with(Cell::get)
}

/// Set this thread's live total (see [`live_now`]).
pub(super) fn set_live_now(n: usize) {
    LIVE.with(|c| c.set(n));
}

/// The bytes of one `ArrayBuffer`. `detached` is set by `transfer()` and by a structured-clone transfer; a detached
/// buffer has no bytes and its views have length 0.
pub(super) struct ByteStore {
    pub data: RefCell<Vec<u8>>,
    pub detached: Cell<bool>,
}

/// Why an allocation was refused: the single-buffer cap or the live total.
#[derive(Debug, PartialEq)]
pub(super) struct AllocError;

impl ByteStore {
    /// A zeroed buffer of `len` bytes, or `AllocError` past either cap.
    pub(super) fn zeroed(len: usize) -> Result<ByteStore, AllocError> {
        if len > MAX_BUFFER_BYTES || LIVE.with(Cell::get).saturating_add(len) > MAX_LIVE_BYTES {
            return Err(AllocError);
        }
        LIVE.with(|c| c.set(c.get() + len));
        Ok(ByteStore {
            data: RefCell::new(vec![0; len]),
            detached: Cell::new(false),
        })
    }

    /// A buffer that takes ownership of `bytes` (already in memory, so no cap check).
    pub(super) fn from_vec(bytes: Vec<u8>) -> ByteStore {
        LIVE.with(|c| c.set(c.get() + bytes.len()));
        ByteStore {
            data: RefCell::new(bytes),
            detached: Cell::new(false),
        }
    }

    pub(super) fn len(&self) -> usize {
        self.data.borrow().len()
    }

    /// Detach: give up the bytes (for a transfer). The live total drops by their length.
    pub(super) fn take(&self) -> Vec<u8> {
        let bytes = std::mem::take(&mut *self.data.borrow_mut());
        LIVE.with(|c| c.set(c.get().saturating_sub(bytes.len())));
        self.detached.set(true);
        bytes
    }

    /// Bytes currently held by all live buffers (the caps are checked against this in `zeroed`).
    #[cfg(test)]
    pub(super) fn live_total() -> usize {
        LIVE.with(Cell::get)
    }
}

impl Drop for ByteStore {
    fn drop(&mut self) {
        let n = self.data.get_mut().len();
        LIVE.with(|c| c.set(c.get().saturating_sub(n)));
    }
}

/// The element kinds of the typed arrays (Float16Array is not supported).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Elem {
    I8,
    U8,
    U8C,
    I16,
    U16,
    I32,
    U32,
    F16,
    F32,
    F64,
    BI64,
    BU64,
}

pub(super) const ELEMS: [Elem; 12] = [
    Elem::I8,
    Elem::U8,
    Elem::U8C,
    Elem::I16,
    Elem::U16,
    Elem::I32,
    Elem::U32,
    Elem::F16,
    Elem::F32,
    Elem::F64,
    Elem::BI64,
    Elem::BU64,
];

impl Elem {
    /// The constructor name (`Uint8ClampedArray`).
    pub(super) fn name(self) -> &'static str {
        match self {
            Elem::I8 => "Int8Array",
            Elem::U8 => "Uint8Array",
            Elem::U8C => "Uint8ClampedArray",
            Elem::I16 => "Int16Array",
            Elem::U16 => "Uint16Array",
            Elem::I32 => "Int32Array",
            Elem::U32 => "Uint32Array",
            Elem::F16 => "Float16Array",
            Elem::F32 => "Float32Array",
            Elem::F64 => "Float64Array",
            Elem::BI64 => "BigInt64Array",
            Elem::BU64 => "BigUint64Array",
        }
    }

    pub(super) fn from_name(name: &str) -> Option<Elem> {
        ELEMS.into_iter().find(|e| e.name() == name)
    }

    /// Bytes per element (`BYTES_PER_ELEMENT`).
    pub(super) fn size(self) -> usize {
        match self {
            Elem::I8 | Elem::U8 | Elem::U8C => 1,
            Elem::I16 | Elem::U16 | Elem::F16 => 2,
            Elem::I32 | Elem::U32 | Elem::F32 => 4,
            Elem::F64 | Elem::BI64 | Elem::BU64 => 8,
        }
    }

    pub(super) fn is_big(self) -> bool {
        matches!(self, Elem::BI64 | Elem::BU64)
    }

    /// The bit pattern a Number is stored as, for a Number element. `n` is already a Number (ToNumber applied).
    /// The low `size()` bytes of the result are the element.
    pub(super) fn bits_of_num(self, n: f64) -> u64 {
        let wrap = |bits: i32| -> u64 {
            if !n.is_finite() {
                return 0;
            }
            (n.trunc().rem_euclid(2f64.powi(bits))) as u64
        };
        match self {
            Elem::I8 | Elem::U8 => wrap(8),
            Elem::I16 | Elem::U16 => wrap(16),
            Elem::I32 | Elem::U32 => wrap(32),
            Elem::U8C => {
                if n.is_nan() {
                    0
                } else {
                    n.clamp(0.0, 255.0).round_ties_even() as u64
                }
            }
            Elem::F16 => u64::from(super::f16::f64_to_f16_bits(n)),
            Elem::F32 => u64::from((n as f32).to_bits()),
            Elem::F64 => n.to_bits(),
            // BigInt elements take a BigInt, never a Number; see `bits_of_big`.
            Elem::BI64 | Elem::BU64 => 0,
        }
    }

    /// The bit pattern of a BigInt element: the value wrapped to 64 bits.
    pub(super) fn bits_of_big(b: &BigInt) -> u64 {
        b.to_u64_wrapping()
    }

    /// The element value of the stored bit pattern: a Number, or a BigInt for the BigInt kinds.
    pub(super) fn value(self, bits: u64) -> V {
        let size = self.size();
        let masked = if size == 8 {
            bits
        } else {
            bits & ((1u64 << (8 * size)) - 1)
        };
        match self {
            Elem::I8 => V::Num(f64::from(masked as u8 as i8)),
            Elem::I16 => V::Num(f64::from(masked as u16 as i16)),
            Elem::I32 => V::Num(f64::from(masked as u32 as i32)),
            Elem::U8 | Elem::U8C => V::Num(f64::from(masked as u8)),
            Elem::U16 => V::Num(f64::from(masked as u16)),
            Elem::U32 => V::Num(f64::from(masked as u32)),
            Elem::F16 => V::Num(super::f16::f16_bits_to_f64(masked as u16)),
            Elem::F32 => V::Num(f64::from(f32::from_bits(masked as u32))),
            Elem::F64 => V::Num(f64::from_bits(masked)),
            Elem::BI64 => V::BigInt(std::rc::Rc::new(BigInt::from_i64(masked as i64))),
            Elem::BU64 => V::BigInt(std::rc::Rc::new(BigInt::from_u64(masked))),
        }
    }
}

/// A typed array or `DataView` over an `ArrayBuffer` object. `buf` is that object (so `ta.buffer` is the same
/// object, and the store is reached through its `Kind::ArrayBuffer`). For a `DataView`, `elem` is `U8` and `len`
/// counts bytes. `off` is the byte offset into the buffer.
#[derive(Clone)]
pub(super) struct View {
    pub buf: V,
    pub elem: Elem,
    pub off: usize,
    pub len: usize,
}

impl View {
    /// Runs `f` on the store behind `buf`, or returns `None` if `buf` is not an `ArrayBuffer`.
    pub(super) fn with_store<R>(buf: &V, f: impl FnOnce(&ByteStore) -> R) -> Option<R> {
        match buf {
            V::Obj(o) => match &*o.kind.borrow() {
                super::value::Kind::ArrayBuffer(st) => Some(f(st)),
                _ => None,
            },
            _ => None,
        }
    }

    /// `true` once the buffer has been detached: the view then has length 0.
    pub(super) fn detached(&self) -> bool {
        View::with_store(&self.buf, |st| st.detached.get()).unwrap_or(true)
    }

    /// The element count (0 when detached, or when the view runs past a shrunk buffer).
    pub(super) fn length(&self) -> usize {
        if self.detached() {
            return 0;
        }
        View::with_store(&self.buf, |st| {
            if self.off + self.len * self.elem.size() <= st.len() {
                self.len
            } else {
                0
            }
        })
        .unwrap_or(0)
    }

    /// The byte order is little-endian for typed arrays; `DataView` takes it per call.
    pub(super) fn get(&self, i: usize) -> Option<V> {
        if i >= self.length() {
            return None;
        }
        let size = self.elem.size();
        let at = self.off + i * size;
        View::with_store(&self.buf, |st| {
            let d = st.data.borrow();
            self.elem.value(read_bits(&d[at..at + size], true))
        })
    }

    /// Stores the bit pattern of element `i` (a no-op out of range).
    pub(super) fn set_bits(&self, i: usize, bits: u64) {
        if i >= self.length() {
            return;
        }
        let size = self.elem.size();
        let at = self.off + i * size;
        View::with_store(&self.buf, |st| {
            let mut d = st.data.borrow_mut();
            write_bits(bits, &mut d[at..at + size], true);
        });
    }

    /// Every element as a value (a copy).
    pub(super) fn items(&self) -> Vec<V> {
        (0..self.length()).filter_map(|i| self.get(i)).collect()
    }

    /// The bytes this view covers (a copy), for consumers that take bytes.
    pub(super) fn bytes(&self) -> Vec<u8> {
        let n = self.length() * self.elem.size();
        View::with_store(&self.buf, |st| {
            st.data.borrow()[self.off..self.off + n].to_vec()
        })
        .unwrap_or_default()
    }
}

/// The bytes of a `size`-byte element from the low bytes of `bits`, in the given byte order.
pub(super) fn write_bits(bits: u64, dst: &mut [u8], little: bool) {
    let n = dst.len();
    for (i, slot) in dst.iter_mut().enumerate() {
        let shift = 8 * if little { i } else { n - 1 - i };
        *slot = (bits >> shift) as u8;
    }
}

/// The bit pattern of an element's bytes, in the given byte order.
pub(super) fn read_bits(src: &[u8], little: bool) -> u64 {
    let n = src.len();
    let mut bits = 0u64;
    for (i, b) in src.iter().enumerate() {
        let shift = 8 * if little { i } else { n - 1 - i };
        bits |= u64::from(*b) << shift;
    }
    bits
}

#[cfg(test)]
mod tests {
    use super::*;

    fn num(v: V) -> f64 {
        match v {
            V::Num(n) => n,
            _ => f64::NAN,
        }
    }

    #[test]
    fn integer_kinds_wrap_like_to_int() {
        assert_eq!(num(Elem::U8.value(Elem::U8.bits_of_num(300.0))), 44.0);
        assert_eq!(num(Elem::U8.value(Elem::U8.bits_of_num(-1.0))), 255.0);
        assert_eq!(num(Elem::I8.value(Elem::I8.bits_of_num(128.0))), -128.0);
        assert_eq!(num(Elem::I8.value(Elem::I8.bits_of_num(1.9))), 1.0);
        assert_eq!(num(Elem::U16.value(Elem::U16.bits_of_num(70000.0))), 4464.0);
        assert_eq!(
            num(Elem::I32.value(Elem::I32.bits_of_num(2147483648.0))),
            -2147483648.0
        );
        assert_eq!(
            num(Elem::U32.value(Elem::U32.bits_of_num(-1.0))),
            4294967295.0
        );
        assert_eq!(
            num(Elem::I32.value(Elem::I32.bits_of_num(f64::INFINITY))),
            0.0
        );
        assert_eq!(num(Elem::I32.value(Elem::I32.bits_of_num(f64::NAN))), 0.0);
    }

    #[test]
    fn clamped_rounds_half_to_even_and_clamps() {
        let c = |n: f64| num(Elem::U8C.value(Elem::U8C.bits_of_num(n)));
        assert_eq!(c(1.5), 2.0);
        assert_eq!(c(2.5), 2.0);
        assert_eq!(c(0.5), 0.0);
        assert_eq!(c(254.5), 254.0);
        assert_eq!(c(255.5), 255.0);
        assert_eq!(c(300.0), 255.0);
        assert_eq!(c(-5.0), 0.0);
        assert_eq!(c(f64::NAN), 0.0);
    }

    #[test]
    fn float32_rounds_to_single_precision() {
        let v = num(Elem::F32.value(Elem::F32.bits_of_num(0.1)));
        assert_eq!(v, f64::from(0.1f32));
        assert_ne!(v, 0.1);
        assert!(num(Elem::F32.value(Elem::F32.bits_of_num(1e40))).is_infinite());
    }

    #[test]
    fn bigint_kinds_wrap_to_64_bits() {
        let neg = BigInt::from_i64(-1);
        assert_eq!(Elem::bits_of_big(&neg), u64::MAX);
        assert!(matches!(Elem::BI64.value(u64::MAX), V::BigInt(b) if b.as_i64() == Some(-1)));
        assert!(matches!(Elem::BU64.value(u64::MAX), V::BigInt(b) if b.as_u64() == Some(u64::MAX)));
    }

    #[test]
    fn byte_order_round_trips() {
        let mut b = [0u8; 4];
        write_bits(0x1234_5678, &mut b, true);
        assert_eq!(b, [0x78, 0x56, 0x34, 0x12]);
        assert_eq!(read_bits(&b, true), 0x1234_5678);
        write_bits(0x1234_5678, &mut b, false);
        assert_eq!(b, [0x12, 0x34, 0x56, 0x78]);
        assert_eq!(read_bits(&b, false), 0x1234_5678);
    }

    #[test]
    fn live_total_cap_refuses_the_buffer_that_would_pass_one_gib() {
        // four 256 MiB buffers fill the 1 GiB total; the fifth byte is refused until one is dropped
        let base = ByteStore::live_total();
        let held: Vec<ByteStore> = (0..4)
            .map(|_| ByteStore::zeroed(MAX_BUFFER_BYTES).expect("within the cap"))
            .collect();
        assert_eq!(
            ByteStore::live_total(),
            base + MAX_LIVE_BYTES - (base - base)
        );
        assert_eq!(ByteStore::zeroed(1).err(), Some(AllocError));
        drop(held);
        assert!(ByteStore::zeroed(1).is_ok());
    }

    #[test]
    fn store_caps_and_live_total() {
        let before = ByteStore::live_total();
        assert!(ByteStore::zeroed(MAX_BUFFER_BYTES + 1).is_err());
        let a = ByteStore::zeroed(1024).expect("small buffer");
        assert_eq!(ByteStore::live_total(), before + 1024);
        let taken = a.take();
        assert_eq!(taken.len(), 1024);
        assert!(a.detached.get());
        assert_eq!(ByteStore::live_total(), before);
        drop(a);
        assert_eq!(ByteStore::live_total(), before);
        let b = ByteStore::from_vec(vec![1, 2, 3]);
        assert_eq!(ByteStore::live_total(), before + 3);
        drop(b);
        assert_eq!(ByteStore::live_total(), before);
    }
}
