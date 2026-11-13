//! Service workers: `navigator.serviceWorker.register`, and the worker's `fetch` events for the requests of the pages it
//! controls.
//!
//! A worker is a script run in a world of its own (`World`), swapped in for the duration of each event so the page's
//! interpreter can drive it. Registration is synchronous — the script runs, `install` and `activate` are dispatched and
//! awaited — and the worker is active when `register` returns. A page is controlled once the worker has `claim`ed it or it
//! was loaded after activation; `Network.setBypassServiceWorker` takes a page's requests out of the worker's reach.

use super::eval::*;
use super::host::arg;
use super::value::*;
use super::world::{Tgt, World};
use crate::cdp::{Fetched, SubReq, WorldBox};

/// A registration, kept by the engine for the browser context that made it.
pub(crate) struct SwReg {
    pub partition: String,
    pub scope: String,
    pub script: String,
    pub world: Option<WorldBox>,
    pub active: bool,
    /// Pages that registered the worker and have not been claimed: not controlled yet.
    pub pending: Vec<u64>,
    /// Known from the profile (or stopped) but not running: the script runs again when the worker is next needed.
    pub dormant: bool,
}

/// `registrationId` the `ServiceWorker` domain names a scope by.
pub(crate) fn registration_id(scope: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in scope.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016X}")
}

fn dir_of(url: &str) -> String {
    let no_query = url.split(['?', '#']).next().unwrap_or(url);
    match no_query.rfind('/') {
        Some(i) => no_query[..=i].to_string(),
        None => no_query.to_string(),
    }
}

impl Interp<'_> {
    /// Run `f` with the worker's world in place of the page's.
    fn in_worker<T>(&mut self, worker: World, f: impl FnOnce(&mut Self) -> T) -> (T, World) {
        let page_world = self.world.take();
        let page_global = self.global.clone();
        self.global = worker.global.clone();
        self.world = Some(worker);
        let out = f(self);
        let worker = self.world.take();
        self.world = page_world;
        self.global = page_global;
        (out, worker.unwrap_or_else(World::new))
    }

    fn registration_object(&mut self, scope: &str, script: &str, active: bool) -> V {
        let worker = if active {
            V::object(vec![
                ("scriptURL", V::str(script)),
                ("state", V::str("activated")),
                ("%sw", V::Bool(true)),
            ])
        } else {
            V::Null
        };
        let push_manager = V::object(vec![("%pushmgr", V::str(scope))]);
        let sync = V::object(vec![
            ("%syncmgr", V::str(scope)),
            ("%tags", V::array(vec![])),
        ]);
        V::object(vec![
            ("scope", V::str(scope)),
            ("active", worker),
            ("installing", V::Null),
            ("waiting", V::Null),
            ("updateViaCache", V::str("imports")),
            ("pushManager", push_manager),
            ("sync", sync),
            ("%swreg", V::str(scope)),
        ])
    }

    /// `navigator.serviceWorker`.
    pub(super) fn sw_container(&mut self) -> V {
        let c = self.window_singleton("%swc", || {
            V::object(vec![("%swc", V::Bool(true)), ("%ls", V::array(vec![]))])
        });
        let page = self.env.page;
        let url = self.env.url.clone();
        match self.engine.sw_info(page, &url) {
            Some((scope, script, controlled)) => {
                let reg = self.registration_object(&scope, &script, true);
                let controller = if controlled {
                    V::object(vec![
                        ("scriptURL", V::str(&script)),
                        ("state", V::str("activated")),
                        ("%sw", V::Bool(true)),
                    ])
                } else {
                    V::Null
                };
                c.set_own("controller", controller);
                let ready = self.promise_resolved(reg);
                c.set_own("ready", ready);
            }
            None => {
                c.set_own("controller", V::Null);
                let pending = match self.get_expando(&Tgt::Window, "%sw_ready") {
                    Some(p) => p,
                    None => {
                        let p = self.new_promise();
                        self.set_expando(Tgt::Window, "%sw_ready", p.clone());
                        p
                    }
                };
                c.set_own("ready", pending);
            }
        }
        c
    }

    pub(super) fn swc_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(Some(match name {
            "register" => {
                let script = self.to_str(&arg(args, 0))?;
                let script = crate::cdp::input::resolve_url(&self.env.url, &script);
                let scope = match arg(args, 1).own("scope") {
                    Some(V::Str(s)) => Some(crate::cdp::input::resolve_url(&self.env.url, &s)),
                    _ => None,
                };
                self.sw_register(&script, scope)?
            }
            "getRegistration" | "getRegistrations" => {
                let page = self.env.page;
                let url = self.env.url.clone();
                let found = self.engine.sw_info(page, &url);
                let list: Vec<V> = match found {
                    Some((scope, script, _)) => {
                        vec![self.registration_object(&scope, &script, true)]
                    }
                    None => Vec::new(),
                };
                let v = if name == "getRegistrations" {
                    V::array(list)
                } else {
                    list.into_iter().next().unwrap_or(V::Undef)
                };
                self.promise_resolved(v)
            }
            "addEventListener" => {
                let mut ls = this
                    .own("%ls")
                    .and_then(|a| a.array_items())
                    .unwrap_or_default();
                ls.push(V::array(vec![arg(args, 0), arg(args, 1)]));
                this.set_own("%ls", V::array(ls));
                V::Undef
            }
            "removeEventListener" | "startMessages" => V::Undef,
            _ => return Ok(None),
        }))
    }

    pub(super) fn swreg_method(&mut self, this: &V, name: &str) -> R<Option<V>> {
        Ok(Some(match name {
            "unregister" => {
                let scope = match this.own("%swreg") {
                    Some(V::Str(s)) => s.to_string(),
                    _ => String::new(),
                };
                let page = self.env.page;
                let removed = self.engine.sw_remove(page, &scope);
                self.promise_resolved(V::Bool(removed))
            }
            "update" | "showNotification" => self.promise_resolved(if name == "update" {
                this.clone()
            } else {
                V::Undef
            }),
            "getNotifications" => self.promise_resolved(V::array(vec![])),
            _ => return Ok(None),
        }))
    }

    /// `registration.pushManager` and `registration.sync`.
    pub(super) fn sw_manager_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        if let Some(V::Str(scope)) = this.own("%pushmgr") {
            return Ok(Some(match name {
                "subscribe" => {
                    let endpoint = format!(
                        "https://push.webfold.invalid/{}",
                        super::sw::registration_id(&scope)
                    );
                    let sub = V::object(vec![
                        ("endpoint", V::str(&endpoint)),
                        ("expirationTime", V::Null),
                        ("%pushsub", V::Bool(true)),
                    ]);
                    self.promise_resolved(sub)
                }
                "getSubscription" => self.promise_resolved(V::Null),
                "permissionState" => self.promise_resolved(V::str("granted")),
                _ => return Ok(None),
            }));
        }
        if this.own("%syncmgr").is_some() {
            return Ok(Some(match name {
                "register" => {
                    let tag = self.to_str(&arg(args, 0))?;
                    let mut tags = this
                        .own("%tags")
                        .and_then(|a| a.array_items())
                        .unwrap_or_default();
                    tags.push(V::str(&tag));
                    this.set_own("%tags", V::array(tags));
                    self.promise_resolved(V::Undef)
                }
                "getTags" => {
                    let tags = this
                        .own("%tags")
                        .and_then(|a| a.array_items())
                        .unwrap_or_default();
                    self.promise_resolved(V::array(tags))
                }
                _ => return Ok(None),
            }));
        }
        if this.own("%pushsub").is_some() {
            return Ok(Some(match name {
                "unsubscribe" => self.promise_resolved(V::Bool(true)),
                "toJSON" => V::object(vec![("endpoint", this.own("endpoint").unwrap_or(V::Undef))]),
                _ => return Ok(None),
            }));
        }
        Ok(None)
    }

    /// A message the page posted to its worker (`navigator.serviceWorker.controller.postMessage`).
    pub(super) fn sw_post_message(&mut self, data: V) -> R<()> {
        let page = self.env.page;
        let url = self.env.url.clone();
        let Some(idx) = self.engine.sw_controlling(page, &url, "") else {
            return Ok(());
        };
        let origin = self.live_origin();
        let source = V::object(vec![
            ("id", V::str(&page.to_string())),
            ("url", V::str(&url)),
            ("type", V::str("window")),
            ("%swclient", V::Bool(true)),
        ]);
        let fields: Vec<(&str, V)> = vec![
            ("data", data),
            ("origin", V::str(&origin)),
            ("source", source),
        ];
        self.sw_dispatch_idx(idx, "message", fields)
    }

    pub(super) fn sw_dispatch_event(
        &mut self,
        idx: usize,
        kind: &str,
        fields: Vec<(&str, V)>,
    ) -> R<()> {
        self.sw_dispatch_idx(idx, kind, fields)
    }

    /// Dispatch `kind` in the worker at registration `idx` and wait for its `waitUntil` promises; what the worker posted
    /// back to its clients is delivered to the page afterwards.
    fn sw_dispatch_idx(&mut self, idx: usize, kind: &str, fields: Vec<(&str, V)>) -> R<()> {
        if self.engine.sw_is_dormant(idx) {
            self.sw_boot(idx)?;
        }
        let Some(world) = self.engine.sw_take_world(idx) else {
            return Ok(());
        };
        let (result, mut world) = self.in_worker(*world.0, |me| -> R<()> {
            let ev = me.make_event(kind, false, false, vec![]);
            ev.set_own("%wait", V::array(vec![]));
            for (k, v) in fields {
                ev.set_own(k, v);
            }
            me.dispatch_event_world(Tgt::Window, &ev)?;
            for p in ev
                .own("%wait")
                .and_then(|a| a.array_items())
                .unwrap_or_default()
            {
                me.await_value(p)?;
            }
            Ok(())
        });
        let outbox = std::mem::take(&mut world.sw_outbox);
        self.engine.sw_put_world(idx, WorldBox(Box::new(world)));
        for message in outbox {
            let c = self.sw_container();
            let origin = self.live_origin();
            self.live_fire(
                &c,
                "message",
                vec![("data", message), ("origin", V::str(&origin))],
            )?;
        }
        result
    }

    /// Start a worker that is known but not running: its script runs again (no `install`: the worker is already installed).
    fn sw_boot(&mut self, idx: usize) -> R<()> {
        let Some((scope, script)) = self.engine.sw_script_of(idx) else {
            return Ok(());
        };
        let req = self.build_request(&V::str(&script), &V::Undef, "ServiceWorker")?;
        let text = match self.engine.net_fetch(&req) {
            Ok(f) if f.status < 400 => String::from_utf8_lossy(&f.body).into_owned(),
            _ => return Ok(()),
        };
        let Ok(program) = super::parse::parse_program(&text) else {
            return Ok(());
        };
        let (result, worker) = self.in_worker(World::new(), |me| -> R<()> {
            let scope_ref = me.global.clone();
            let registration = me.registration_object(&scope, &script, true);
            scope_ref.declare("registration", registration);
            me.run_script(&program, &scope_ref)?;
            me.drain_jobs()
        });
        self.engine.sw_started(idx, WorldBox(Box::new(worker)));
        match result {
            Err(Ctl::Throw(_)) => Ok(()),
            other => other,
        }
    }

    /// `clients` in a worker's scope.
    pub(super) fn sw_clients(&mut self) -> V {
        self.window_singleton("%clients", || V::object(vec![("%clients", V::Bool(true))]))
    }

    pub(super) fn clients_method(&mut self, name: &str) -> R<Option<V>> {
        Ok(Some(match name {
            "claim" => {
                self.set_expando(Tgt::Window, "%claimed", V::Bool(true));
                self.promise_resolved(V::Undef)
            }
            "matchAll" => {
                let client = V::object(vec![
                    ("id", V::str(&self.env.page.to_string())),
                    ("url", V::str(&self.env.url)),
                    ("type", V::str("window")),
                    ("%swclient", V::Bool(true)),
                ]);
                self.promise_resolved(V::array(vec![client]))
            }
            "get" => self.promise_resolved(V::Undef),
            _ => return Ok(None),
        }))
    }

    /// Fetch the worker script, run it, and take it through `install` and `activate`.
    fn sw_register(&mut self, script: &str, scope: Option<String>) -> R {
        let scope = scope.unwrap_or_else(|| dir_of(script));
        let req = match self.build_request(&V::str(script), &V::Undef, "ServiceWorker") {
            Ok(r) => r,
            Err(_) => return self.sw_register_failed(script, "bad script URL"),
        };
        let text = match self.engine.net_fetch(&req) {
            Ok(f) if f.status < 400 => String::from_utf8_lossy(&f.body).into_owned(),
            _ => return self.sw_register_failed(script, "script fetch failed"),
        };
        let program = match super::parse::parse_program(&text) {
            Ok(p) => p,
            Err(e) => {
                return self.sw_register_failed(script, &format!("script evaluation failed: {e}"))
            }
        };
        let worker = World::new();
        let (claimed, worker) = {
            let (result, worker) = self.in_worker(worker, |me| -> R<bool> {
                let scope_ref = me.global.clone();
                let registration = me.registration_object(&scope, script, true);
                scope_ref.declare("registration", registration);
                me.run_script(&program, &scope_ref)?;
                me.drain_jobs()?;
                for phase in ["install", "activate"] {
                    let ev = me.make_event(phase, false, false, vec![]);
                    ev.set_own("%wait", V::array(vec![]));
                    me.dispatch_event_world(Tgt::Window, &ev)?;
                    for p in ev
                        .own("%wait")
                        .and_then(|a| a.array_items())
                        .unwrap_or_default()
                    {
                        me.await_value(p)?;
                    }
                }
                Ok(me.get_expando(&Tgt::Window, "%claimed").is_some())
            });
            (result, worker)
        };
        let claimed = match claimed {
            Ok(c) => c,
            Err(Ctl::Throw(_)) => {
                return self.sw_register_failed(script, "script evaluation failed")
            }
            Err(other) => return Err(other),
        };
        let page = self.env.page;
        self.engine.sw_install(
            SwReg {
                partition: String::new(),
                scope: scope.clone(),
                script: script.to_string(),
                world: Some(WorldBox(Box::new(worker))),
                active: true,
                pending: if claimed { Vec::new() } else { vec![page] },
                dormant: false,
            },
            page,
        );
        let reg = self.registration_object(&scope, script, true);
        if let Some(ready) = self.get_expando(&Tgt::Window, "%sw_ready") {
            self.resolve_promise(&ready, reg.clone());
        }
        Ok(self.promise_resolved(reg))
    }

    fn sw_register_failed(&mut self, script: &str, why: &str) -> R {
        let e = self.make_error(
            "TypeError",
            &format!("Failed to register a ServiceWorker for script ('{script}'): {why}"),
        );
        Ok(self.promise_rejected(e))
    }

    /// `postMessage` on a client the worker holds: queued for the page, delivered when the worker's event is done.
    pub(super) fn swclient_method(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(Some(match name {
            "postMessage" => {
                self.w().sw_outbox.push(arg(args, 0));
                V::Undef
            }
            _ => return Ok(None),
        }))
    }

    /// The worker's answer to a page request, if the page is controlled and the worker responds to it.
    pub(super) fn sw_intercept(&mut self, req: &SubReq) -> Option<Fetched> {
        let page = self.env.page;
        if self.engine.sw_bypassed(page) {
            return None;
        }
        let url = self.env.url.clone();
        let key = self.engine.sw_controlling(page, &url, &req.url)?;
        if self.engine.sw_is_dormant(key) {
            self.sw_boot(key).ok()?;
        }
        let world = self.engine.sw_take_world(key)?;
        let request = self.sw_request_object(req);
        let (outcome, world) = self.in_worker(*world.0, |me| -> R<Option<Fetched>> {
            let ev = me.make_event("fetch", false, true, vec![]);
            ev.set_own("request", request);
            ev.set_own("clientId", V::str(""));
            ev.set_own("%wait", V::array(vec![]));
            me.dispatch_event_world(Tgt::Window, &ev)?;
            let Some(answer) = ev.own("%respond").filter(|v| !matches!(v, V::Undef)) else {
                return Ok(None);
            };
            let response = me.await_value(answer)?;
            let status = match response.own("status") {
                Some(V::Num(n)) => n as u16,
                _ => 200,
            };
            let headers = response
                .own("headers")
                .map(|h| Self::headers_pairs(&h))
                .unwrap_or_default();
            let body = match response.own("%body") {
                Some(V::Str(s)) => s.as_bytes().to_vec(),
                _ => Vec::new(),
            };
            Ok(Some(Fetched {
                url: String::new(),
                status,
                headers,
                body,
                redirected: false,
            }))
        });
        self.engine.sw_put_world(key, WorldBox(Box::new(world)));
        match outcome {
            Ok(Some(mut f)) => {
                f.url = req.url.clone();
                Some(f)
            }
            _ => None,
        }
    }

    fn sw_request_object(&mut self, req: &SubReq) -> V {
        let headers = self.make_headers(
            &req.headers
                .iter()
                .map(|(k, v)| (k.to_ascii_lowercase(), v.clone()))
                .collect::<Vec<_>>(),
        );
        let body = req
            .body
            .as_ref()
            .map_or(V::Null, |b| V::str(&String::from_utf8_lossy(b)));
        V::object(vec![
            ("url", V::str(&req.url)),
            ("method", V::str(&req.method)),
            ("headers", headers),
            ("body", body),
            ("mode", V::str("cors")),
            ("destination", V::str("")),
            ("referrer", V::str(&req.referrer)),
            ("%req", V::Bool(true)),
        ])
    }
}
