//! `MutationObserver`: the observed subtrees are snapshotted when observation starts and compared at every microtask
//! checkpoint, so a callback sees the records for what changed since the last one.

use super::eval::*;
use super::host::arg;
use super::value::*;
use super::world::{Logged, ObsTarget, Observer, Snap};
use crate::dom::{ChildRef, Document};

fn walk(d: &Document, el: usize, subtree: bool, snap: &mut Snap) {
    let Some(e) = d.elements.get(el) else { return };
    snap.elems.insert(
        el,
        (
            e.attributes
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            e.node.children.clone(),
        ),
    );
    for c in &e.node.children {
        match *c {
            ChildRef::Text(t) => {
                if let Some(n) = d.nodes.get(t) {
                    snap.texts.insert(t, n.node_value.clone());
                }
            }
            ChildRef::Element(k) if subtree => walk(d, k, true, snap),
            ChildRef::Element(_) => {}
        }
    }
}

impl Interp<'_> {
    pub(super) fn construct_mutation_observer(&mut self, cb: V) -> R {
        if !cb.is_function() {
            return self.type_error("Failed to construct 'MutationObserver': The callback provided as parameter 1 is not a function.");
        }
        let id = self.w().id();
        let handle = V::object(vec![("%mo", V::Num(id as f64))]);
        self.w().observers.push(Observer {
            id,
            cb,
            handle: handle.clone(),
            targets: Vec::new(),
        });
        Ok(handle)
    }

    fn snapshot(&self, el: usize, subtree: bool) -> Snap {
        let mut s = Snap::default();
        self.with_doc(|d| walk(d, el, subtree, &mut s));
        s
    }

    pub(super) fn mutation_observer_method(
        &mut self,
        this: &V,
        name: &str,
        args: &[V],
    ) -> R<Option<V>> {
        let Some(V::Num(id)) = this.own("%mo") else {
            return Ok(None);
        };
        let id = id as u64;
        Ok(Some(match name {
            "observe" => {
                let target = arg(args, 0);
                let mut text = None;
                let el = match target.host_kind() {
                    Some(Host::Element(i)) => i,
                    Some(Host::TextNode(t)) => {
                        text = Some(t);
                        usize::MAX - t
                    }
                    Some(Host::Document) => match self.with_doc(|d| d.document_element).flatten() {
                        Some(e) => e,
                        None => return Ok(Some(V::Undef)),
                    },
                    _ => return self.type_error("Failed to execute 'observe' on 'MutationObserver': parameter 1 is not of type 'Node'.").map(Some),
                };
                let opts = arg(args, 1);
                let flag = |k: &str| opts.own(k).is_some_and(|v| v.truthy());
                let filter: Option<Vec<String>> = match opts.own("attributeFilter") {
                    Some(f) if f.is_array() => Some(
                        f.array_items()
                            .unwrap_or_default()
                            .iter()
                            .map(|x| {
                                if let V::Str(s) = x {
                                    s.to_string()
                                } else {
                                    String::new()
                                }
                            })
                            .collect(),
                    ),
                    _ => None,
                };
                let attributes =
                    flag("attributes") || filter.is_some() || flag("attributeOldValue");
                let char_data = flag("characterData") || flag("characterDataOldValue");
                if !flag("childList") && !attributes && !char_data {
                    return self.type_error("Failed to execute 'observe' on 'MutationObserver': The options object must set at least one of 'attributes', 'characterData', or 'childList' to true.").map(Some);
                }
                let subtree = flag("subtree");
                let snap = match text {
                    Some(t) => {
                        let mut s = Snap::default();
                        if let Some(v) = self
                            .with_doc(|d| d.nodes.get(t).map(|n| n.node_value.clone()))
                            .flatten()
                        {
                            s.texts.insert(t, v);
                        }
                        s
                    }
                    None => self.snapshot(el, subtree),
                };
                let t = ObsTarget {
                    el,
                    child_list: flag("childList"),
                    attributes,
                    char_data,
                    subtree,
                    filter,
                    old_value: flag("attributeOldValue"),
                    cd_old: flag("characterDataOldValue"),
                    text,
                    snap,
                    consumed: 0,
                };
                if let Some(o) = self.w().observers.iter_mut().find(|o| o.id == id) {
                    o.targets.retain(|x| x.el != el);
                    o.targets.push(t);
                }
                V::Undef
            }
            "disconnect" => {
                self.w().observers.retain(|o| o.id != id);
                V::Undef
            }
            "takeRecords" => {
                // the records this observer has not yet been given, without running its callback
                let Some(oi) = self.w().observers.iter().position(|o| o.id == id) else {
                    return Ok(Some(V::array(vec![])));
                };
                let log = std::mem::take(&mut self.w().mut_log);
                let mut records: Vec<V> = Vec::new();
                let tcount = self.w().observers[oi].targets.len();
                for ti in 0..tcount {
                    let start = self.w().observers[oi].targets[ti].consumed.min(log.len());
                    let got = self.target_records(oi, ti, &log[start..]);
                    records.extend(got);
                    self.w().observers[oi].targets[ti].consumed = log.len();
                }
                self.w().mut_log = log;
                V::array(records)
            }
            _ => return Ok(None),
        }))
    }

    /// Record one DOM edit for the observers, and queue the microtask that delivers it (at most one pending at a time).
    pub(super) fn log_mut(&mut self, l: super::world::Logged) {
        self.w().mut_log.push(l);
        if !self.w().scan_queued {
            self.w().scan_queued = true;
            self.w().jobs.push_back(super::world::Job::Scan);
        }
    }

    /// Compare each observed subtree with its snapshot and call the observers that have records. `true` if any ran.
    pub(super) fn scan_mutations(&mut self) -> R<bool> {
        if self.w().observers.is_empty() {
            self.w().mut_log.clear();
            return Ok(false);
        }
        let log = std::mem::take(&mut self.w().mut_log);
        let mut deliveries: Vec<(V, V, Vec<V>)> = Vec::new();
        let n = self.w().observers.len();
        for oi in 0..n {
            let mut records: Vec<V> = Vec::new();
            let tcount = self.w().observers[oi].targets.len();
            for ti in 0..tcount {
                let start = self.w().observers[oi].targets[ti].consumed.min(log.len());
                let got = self.target_records(oi, ti, &log[start..]);
                records.extend(got);
            }
            if !records.is_empty() {
                let o = &self.w().observers[oi];
                deliveries.push((o.cb.clone(), o.handle.clone(), records));
            }
        }
        for o in self.w().observers.iter_mut() {
            for t in o.targets.iter_mut() {
                t.consumed = 0;
            }
        }
        let any = !deliveries.is_empty();
        for (cb, handle, records) in deliveries {
            if let Err(Ctl::Throw(e)) =
                self.call(&cb, handle.clone(), vec![V::array(records), handle])
            {
                self.report_uncaught(&e);
            }
        }
        Ok(any)
    }

    /// The records for one observed target, against `log` (the mutations it has not yet seen); updates the target's snapshot.
    fn target_records(&mut self, oi: usize, ti: usize, log: &[Logged]) -> Vec<V> {
        let mut records: Vec<V> = Vec::new();
        let (el, subtree, child_list, attributes, char_data, filter, old_value, cd_old, text) = {
            let t = &self.w().observers[oi].targets[ti];
            (
                t.el,
                t.subtree,
                t.child_list,
                t.attributes,
                t.char_data,
                t.filter.clone(),
                t.old_value,
                t.cd_old,
                t.text,
            )
        };
        let new = match text {
            Some(t) => {
                let mut s = Snap::default();
                if let Some(v) = self
                    .with_doc(|d| d.nodes.get(t).map(|n| n.node_value.clone()))
                    .flatten()
                {
                    s.texts.insert(t, v);
                }
                s
            }
            None => self.snapshot(el, subtree),
        };
        let old = std::mem::take(&mut self.w().observers[oi].targets[ti].snap);
        let in_el = |k: usize| {
            text.is_none()
                && (k == el
                    || (subtree && (new.elems.contains_key(&k) || old.elems.contains_key(&k))))
        };
        let (mut attr_done, mut kid_done) = (Vec::new(), Vec::new());
        for e in log {
            match e {
                Logged::Attr(k, name, ov)
                    if attributes
                        && in_el(*k)
                        && filter.as_ref().is_none_or(|f| f.contains(name)) =>
                {
                    let r = Self::mutation_record(
                        "attributes",
                        V::host(Host::Element(*k)),
                        vec![],
                        vec![],
                    );
                    r.set_own("attributeName", V::str(name));
                    if old_value {
                        r.set_own("oldValue", ov.as_ref().map_or(V::Null, |s| V::str(s)));
                    }
                    records.push(r);
                    attr_done.push(*k);
                }
                Logged::Child(p, add, rem) if child_list && in_el(*p) => {
                    let r = Self::mutation_record(
                        "childList",
                        V::host(Host::Element(*p)),
                        add.iter().map(Self::node_ref).collect(),
                        rem.iter().map(Self::node_ref).collect(),
                    );
                    records.push(r);
                    kid_done.push(*p);
                }
                _ => {}
            }
        }
        let mut keys: Vec<usize> = new.elems.keys().copied().collect();
        keys.sort_unstable();
        for k in keys {
            let (nattrs, nkids) = &new.elems[&k];
            let Some((oattrs, okids)) = old.elems.get(&k) else {
                continue;
            };
            if attributes && !attr_done.contains(&k) {
                let mut names: Vec<&String> = nattrs
                    .iter()
                    .map(|(a, _)| a)
                    .chain(oattrs.iter().map(|(a, _)| a))
                    .collect();
                names.sort();
                names.dedup();
                for a in names {
                    if filter.as_ref().is_some_and(|f| !f.contains(a)) {
                        continue;
                    }
                    let ov = oattrs.iter().find(|(x, _)| x == a).map(|(_, v)| v.clone());
                    let nv = nattrs.iter().find(|(x, _)| x == a).map(|(_, v)| v.clone());
                    if ov != nv {
                        let r = Self::mutation_record(
                            "attributes",
                            V::host(Host::Element(k)),
                            vec![],
                            vec![],
                        );
                        r.set_own("attributeName", V::str(a));
                        if old_value {
                            r.set_own("oldValue", ov.map_or(V::Null, |s| V::str(&s)));
                        }
                        records.push(r);
                    }
                }
            }
            if child_list && !kid_done.contains(&k) && okids != nkids {
                let added: Vec<V> = nkids
                    .iter()
                    .filter(|c| !okids.contains(c))
                    .map(Self::node_ref)
                    .collect();
                let removed: Vec<V> = okids
                    .iter()
                    .filter(|c| !nkids.contains(c))
                    .map(Self::node_ref)
                    .collect();
                if !added.is_empty() || !removed.is_empty() {
                    records.push(Self::mutation_record(
                        "childList",
                        V::host(Host::Element(k)),
                        added,
                        removed,
                    ));
                }
            }
        }
        if char_data {
            let in_scope = |t: usize| new.texts.contains_key(&t) || old.texts.contains_key(&t);
            let mut logged: Vec<usize> = Vec::new();
            for (t, ov) in log.iter().filter_map(|e| {
                if let Logged::Char(t, ov) = e {
                    Some((t, ov))
                } else {
                    None
                }
            }) {
                if in_scope(*t) {
                    let r = Self::mutation_record(
                        "characterData",
                        V::host(Host::TextNode(*t)),
                        vec![],
                        vec![],
                    );
                    if cd_old {
                        r.set_own("oldValue", V::str(ov));
                    }
                    records.push(r);
                    logged.push(*t);
                }
            }
            let mut tk: Vec<usize> = new.texts.keys().copied().collect();
            tk.sort_unstable();
            for t in tk {
                if logged.contains(&t) {
                    continue;
                }
                if let Some(ov) = old.texts.get(&t) {
                    if *ov != new.texts[&t] {
                        let r = Self::mutation_record(
                            "characterData",
                            V::host(Host::TextNode(t)),
                            vec![],
                            vec![],
                        );
                        if cd_old {
                            r.set_own("oldValue", V::str(ov));
                        }
                        records.push(r);
                    }
                }
            }
        }
        self.w().observers[oi].targets[ti].snap = new;
        records
    }

    fn mutation_record(ty: &str, target: V, added: Vec<V>, removed: Vec<V>) -> V {
        V::object(vec![
            ("type", V::str(ty)),
            ("target", target),
            ("addedNodes", V::array(added)),
            ("removedNodes", V::array(removed)),
            ("previousSibling", V::Null),
            ("nextSibling", V::Null),
            ("attributeName", V::Null),
            ("attributeNamespace", V::Null),
            ("oldValue", V::Null),
        ])
    }
}
