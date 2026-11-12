//! The realm's builtin intrinsics: each builtin constructor and each `X.prototype` is one object,
//! created on first use and shared, so `X.prototype === Object.getPrototypeOf(x)` and
//! `X.prototype.constructor === X` hold. A prototype's own properties are its native methods
//! (`Kind::Bound` on the prototype, dispatched by `call_proto_method`) plus anything the page
//! assigned or defined; its `[[Prototype]]` is `Object.prototype` (or `null` for that object).

use super::eval::*;
use super::value::*;
use std::rc::Rc;

impl Interp<'_> {
    /// `X.prototype` for the builtin `g`.
    pub(super) fn intrinsic_proto(&mut self, g: &'static str) -> V {
        if let Some((_, v)) = self.w().intrinsic_protos.iter().find(|(k, _)| *k == g) {
            return v.clone();
        }
        let obj = Obj::new(Kind::Host(Host::Proto(g)));
        let v = V::Obj(obj.clone());
        // cache before recursing: `constructor` leads back here
        self.w().intrinsic_protos.push((g, v.clone()));
        if g != "Object" {
            let parent = self.intrinsic_proto("Object");
            *obj.proto.borrow_mut() = Some(parent);
        }
        for m in super::protos::methods_of(g) {
            let f = V::Obj(Obj::new(Kind::Bound(v.clone(), Rc::from(*m))));
            self.define_data(&v, m, f, false);
        }
        let ctor = self.intrinsic_ctor(g);
        self.define_data(&v, "constructor", ctor, false);
        v
    }

    /// The builtin constructor (or namespace) `g`, one object per realm.
    pub(super) fn intrinsic_ctor(&mut self, g: &'static str) -> V {
        if let Some((_, v)) = self.w().intrinsic_ctors.iter().find(|(k, _)| *k == g) {
            return v.clone();
        }
        let v = V::host(Host::Global(g));
        self.w().intrinsic_ctors.push((g, v.clone()));
        v
    }

    /// The prototype a value of the builtin kind `tag` inherits from, when it has no own `[[Prototype]]`.
    pub(super) fn builtin_proto_of_tag(&mut self, tag: &'static str) -> V {
        self.intrinsic_proto(tag)
    }
}
