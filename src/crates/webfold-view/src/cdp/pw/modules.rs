//! ES modules: `<script type="module">` (inline and external), static `import` / `export` graphs, dynamic `import()`
//! and `import.meta.url`.
//!
//! The parser (`parse_module`) reduces a module to plain statements plus a [`ModuleInfo`]. A module runs in a scope of
//! its own (a child of the page's global scope, so its `var`, `let`, functions and classes stay out of `window`), in
//! strict mode. An import binding is a scope *alias* to the exporting module's variable, so it is live: it reads the
//! current value, and cannot be assigned. Loading is two-phase, as in a browser: the whole graph is fetched and parsed
//! first (a missing or broken module fails the import before any module of it ran), then it is evaluated in dependency
//! order, each module once, a cycle skipping the module already running.
//!
//! Fetching goes through the engine's network context, so the loopback override and the page's Content-Security-Policy
//! apply exactly as for classic scripts. Honest limits, each a gap and not a silent success:
//! - `import()` evaluates the graph synchronously inside the call (the promise is settled when it returns), where a
//!   browser evaluates after the current task; ordering against the caller's own later statements differs.
//! - A namespace object (`import * as ns`, the value of `import()`) is a snapshot of the exports taken when it is made:
//!   it is not live, and a namespace taken inside a cycle sees only what had run.
//! - Top-level `await` runs as in a classic script: the engine drains the job queue to completion, so a module that
//!   awaits something never settled just continues without it.
//! - No import maps (a bare specifier is a `TypeError`), no JSON/CSS modules or import attributes, no MIME check, no
//!   `this === undefined` at module top level (it reads as `window`).

use super::interp::{throw, Ctl, Interp, Scope, ScopeRef, R};
use super::parse::parse_module;
use super::value::*;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

const NEW: u8 = 0;
const EVALUATING: u8 = 1;
const EVALUATED: u8 = 2;
const FAILED: u8 = 3;

/// A module of the page: parsed, with its scope, and (once linked) its dependencies.
pub(super) struct ModRec {
    /// The map key: the absolute URL (without fragment) of an external module, a synthetic key for an inline one.
    key: String,
    scope: ScopeRef,
    info: ModuleInfo,
    stmts: Vec<Stmt>,
    deps: RefCell<HashMap<Rc<str>, Rc<ModRec>>>,
    state: Cell<u8>,
    error: RefCell<Option<V>>,
}

/// What an exported name resolves to.
enum Resolved {
    /// A variable of a module scope (read live).
    Var(ScopeRef, Rc<str>),
    /// A value (`export * as ns from`).
    Value(V),
}

/// The URL a specifier names relative to `base`, or why it is not one (a bare specifier needs an import map).
pub(super) fn resolve_specifier(spec: &str, base: &str) -> Result<String, String> {
    let relative = spec.starts_with("./") || spec.starts_with("../") || spec.starts_with('/');
    let absolute = spec.split_once(':').is_some_and(|(scheme, _)| {
        !scheme.is_empty()
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    });
    if !relative && !absolute {
        return Err(format!(
            "Failed to resolve module specifier '{spec}'. Relative references must start with either \"/\", \"./\", or \"../\"."
        ));
    }
    let url = crate::cdp::input::resolve_url(base, spec);
    Ok(url.split('#').next().unwrap_or(&url).to_string())
}

impl Interp<'_> {
    /// Run a `<script type="module">`: `text` is the body of an inline one (keyed by `key`, resolving relative
    /// specifiers against `base`), `None` for an external one (`key` is its URL). Errors are the page's uncaught errors.
    pub(super) fn run_module_script(&mut self, key: &str, base: &str, text: Option<&str>) -> R<()> {
        let rec = self.load_module_graph(key, base, text.map(str::to_string))?;
        self.evaluate_module(&rec)
    }

    /// `import(specifier)` from code whose scope is `scope`: a promise of the module's namespace.
    pub(super) fn import_call(&mut self, spec: V, scope: &ScopeRef) -> R {
        let spec = match self.to_str(&spec) {
            Ok(s) => s,
            Err(Ctl::Throw(e)) => return Ok(self.promise_rejected(e)),
            Err(other) => return Err(other),
        };
        let base = match scope.lookup("%module") {
            Some(V::Str(s)) => s.to_string(),
            _ => self.env.url.split('#').next().unwrap_or("").to_string(),
        };
        let out = match resolve_specifier(&spec, &base) {
            Err(m) => {
                let e = self.make_error("TypeError", &m);
                return Ok(self.promise_rejected(e));
            }
            Ok(url) => self
                .load_module_graph(&url, &url, None)
                .and_then(|rec| self.evaluate_module(&rec).map(|()| rec)),
        };
        match out {
            Ok(rec) => {
                let ns = self.namespace_of(&rec);
                Ok(self.promise_resolved(ns))
            }
            Err(Ctl::Throw(e)) => Ok(self.promise_rejected(e)),
            Err(other) => Err(other),
        }
    }

    /// `import.meta`: `{ url }` of the module whose scope is `scope`.
    pub(super) fn import_meta(&mut self, scope: &ScopeRef) -> R {
        match scope.lookup("%meta") {
            Some(v) => Ok(v),
            None => throw(
                self,
                "SyntaxError",
                "Cannot use 'import.meta' outside a module",
            ),
        }
    }

    /// Phase 1: fetch and parse the module and, recursively, everything it imports.
    fn load_module_graph(&mut self, key: &str, base: &str, text: Option<String>) -> R<Rc<ModRec>> {
        if text.is_none() {
            if let Some(rec) = self.w().modules.get(key) {
                return Ok(rec.clone());
            }
        }
        let source = match text {
            Some(t) => t,
            None => {
                let target = key.to_string();
                if !self
                    .engine
                    .csp_allows_external_script(self.env.page, &target, None)
                {
                    return throw(
                        self,
                        "TypeError",
                        &format!("Failed to load module script: {target} violates the Content Security Policy"),
                    );
                }
                match self.fetch_script_text(&target) {
                    Some(t) => t,
                    None => {
                        return throw(
                            self,
                            "TypeError",
                            &format!("Failed to fetch dynamically imported module: {target}"),
                        )
                    }
                }
            }
        };
        // statements carry positions, so an error made in this module says `at name (url:line)`
        let tag = self.w().script_tag(key);
        let (stmts, info) = match super::parse::with_tag(tag, || parse_module(&source)) {
            Ok(p) => p,
            Err(m) => {
                let m = m
                    .strip_prefix(super::lex::SYNTAX_ERROR)
                    .unwrap_or(&m)
                    .to_string();
                return throw(self, "SyntaxError", &format!("{m} (in module {key})"));
            }
        };
        let scope = Scope::new(Some(self.global.clone()));
        scope.is_fn.set(true);
        scope.declare("%module", V::str(base));
        scope.declare("%meta", V::object(vec![("url", V::str(base))]));
        let rec = Rc::new(ModRec {
            key: key.to_string(),
            scope,
            info,
            stmts,
            deps: RefCell::new(HashMap::new()),
            state: Cell::new(NEW),
            error: RefCell::new(None),
        });
        // registered before its imports load, so a cycle finds it instead of fetching it again
        self.w().modules.insert(key.to_string(), rec.clone());
        let requests: Vec<Rc<str>> = rec.info.requests.clone();
        for spec in requests {
            let url = match resolve_specifier(&spec, base) {
                Ok(u) => u,
                Err(m) => {
                    self.w().modules.remove(key);
                    return throw(self, "TypeError", &m);
                }
            };
            match self.load_module_graph(&url, &url, None) {
                Ok(dep) => {
                    rec.deps.borrow_mut().insert(spec, dep);
                }
                Err(e) => {
                    self.w().modules.remove(key);
                    return Err(e);
                }
            }
        }
        Ok(rec)
    }

    /// Phase 2: evaluate the module after its dependencies, once.
    fn evaluate_module(&mut self, rec: &Rc<ModRec>) -> R<()> {
        match rec.state.get() {
            EVALUATED | EVALUATING => return Ok(()),
            FAILED => {
                let e = rec.error.borrow().clone().unwrap_or(V::Undef);
                return Err(Ctl::Throw(e));
            }
            _ => {}
        }
        rec.state.set(EVALUATING);
        let out = self.evaluate_module_inner(rec);
        match &out {
            Ok(()) => rec.state.set(EVALUATED),
            Err(Ctl::Throw(e)) => {
                rec.state.set(FAILED);
                *rec.error.borrow_mut() = Some(e.clone());
                if self.trace & 1 != 0 {
                    let t = self.describe_thrown(e);
                    self.trace_event(1, &format!("module {} failed: {t}", rec.key));
                }
            }
            Err(_) => rec.state.set(FAILED),
        }
        out
    }

    fn evaluate_module_inner(&mut self, rec: &Rc<ModRec>) -> R<()> {
        let deps: Vec<Rc<ModRec>> = rec
            .info
            .requests
            .iter()
            .filter_map(|s| rec.deps.borrow().get(s).cloned())
            .collect();
        for dep in &deps {
            self.evaluate_module(dep)?;
        }
        // link the imports: aliases to the exporting variables, values for namespaces
        for imp in &rec.info.imports {
            let Some(dep) = rec.deps.borrow().get(&imp.spec).cloned() else {
                continue;
            };
            match &imp.kind {
                ImportKind::Namespace => {
                    let ns = self.namespace_of(&dep);
                    rec.scope.declare(&imp.local, ns);
                }
                ImportKind::Named(name) => match self.resolve_export(&dep, name, &mut Vec::new()) {
                    Some(Resolved::Var(scope, target)) => {
                        rec.scope.alias(&imp.local, scope, &target)
                    }
                    Some(Resolved::Value(v)) => rec.scope.declare(&imp.local, v),
                    None => {
                        return throw(
                            self,
                            "SyntaxError",
                            &format!(
                                "The requested module '{}' does not provide an export named '{}'",
                                imp.spec, name
                            ),
                        )
                    }
                },
            }
        }
        let strict = std::mem::replace(&mut self.strict, true);
        let r = self.run_module_body(&rec.stmts, &rec.scope);
        self.strict = strict;
        r.map(|_| ())
    }

    /// The variable or value `name` of `rec` stands for, following `export … from` and `export *`.
    fn resolve_export(
        &mut self,
        rec: &Rc<ModRec>,
        name: &str,
        seen: &mut Vec<(String, String)>,
    ) -> Option<Resolved> {
        let id = (rec.key.clone(), name.to_string());
        if seen.contains(&id) {
            return None;
        }
        seen.push(id);
        for e in &rec.info.exports {
            match e {
                ExportEntry::Local { exported, local } if &**exported == name => {
                    let (scope, local) = rec.scope.resolve_alias(local);
                    return Some(Resolved::Var(scope, local));
                }
                ExportEntry::From {
                    exported,
                    spec,
                    imported,
                } if &**exported == name => {
                    let dep = rec.deps.borrow().get(spec).cloned()?;
                    return if &**imported == "*" {
                        Some(Resolved::Value(self.namespace_of(&dep)))
                    } else {
                        self.resolve_export(&dep, imported, seen)
                    };
                }
                _ => {}
            }
        }
        if name != "default" {
            for e in &rec.info.exports {
                if let ExportEntry::All { spec } = e {
                    let dep = rec.deps.borrow().get(spec).cloned();
                    if let Some(dep) = dep {
                        if let Some(r) = self.resolve_export(&dep, name, seen) {
                            return Some(r);
                        }
                    }
                }
            }
        }
        None
    }

    /// Every exported name of `rec`, `export *` followed, `default` not re-exported by `*`.
    fn export_names(
        &self,
        rec: &Rc<ModRec>,
        out: &mut Vec<Rc<str>>,
        seen: &mut Vec<String>,
        star: bool,
    ) {
        if seen.contains(&rec.key) {
            return;
        }
        seen.push(rec.key.clone());
        for e in &rec.info.exports {
            match e {
                ExportEntry::Local { exported, .. } | ExportEntry::From { exported, .. } => {
                    if !(star && &**exported == "default") && !out.contains(exported) {
                        out.push(exported.clone());
                    }
                }
                ExportEntry::All { spec } => {
                    let dep = rec.deps.borrow().get(spec).cloned();
                    if let Some(dep) = dep {
                        self.export_names(&dep, out, seen, true);
                    }
                }
            }
        }
    }

    /// A namespace object: the module's exports as they are now, in name order.
    fn namespace_of(&mut self, rec: &Rc<ModRec>) -> V {
        let mut names = Vec::new();
        self.export_names(rec, &mut names, &mut Vec::new(), false);
        names.sort();
        let mut props: Vec<(Rc<str>, V)> = Vec::new();
        for n in names {
            let v = match self.resolve_export(rec, &n, &mut Vec::new()) {
                Some(Resolved::Var(scope, target)) => scope
                    .vars
                    .borrow()
                    .get(&*target)
                    .cloned()
                    .unwrap_or(V::Undef),
                Some(Resolved::Value(v)) => v,
                None => V::Undef,
            };
            props.push((n, v));
        }
        let o = Obj::new(Kind::Plain);
        *o.props.borrow_mut() = props.into_iter().collect();
        let v = V::Obj(o);
        v
    }
}
