//! `fetch`, `Headers`, `Response`, `Request`, `FormData`, `AbortController` and `XMLHttpRequest` over the connection's
//! network context (see `cdp::subrequest`).

use super::eval::*;
use super::host::arg;
use super::value::*;
use crate::cdp::{Credentials, RedirectMode, SubReq};
use std::rc::Rc;

fn status_text(code: u16) -> &'static str {
    match code {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        422 => "Unprocessable Entity",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "",
    }
}

impl Interp<'_> {
    // ───────────────────────────── Headers ─────────────────────────────

    pub(super) fn headers_pairs(h: &V) -> Vec<(String, String)> {
        h.own("%hdrs")
            .and_then(|a| a.array_items())
            .unwrap_or_default()
            .iter()
            .filter_map(|p| {
                let it = p.array_items()?;
                let s = |v: Option<&V>| match v {
                    Some(V::Str(s)) => s.to_string(),
                    _ => String::new(),
                };
                Some((s(it.first()), s(it.get(1))))
            })
            .collect()
    }

    fn headers_store(h: &V, pairs: &[(String, String)]) {
        h.set_own(
            "%hdrs",
            V::array(
                pairs
                    .iter()
                    .map(|(k, v)| V::array(vec![V::str(k), V::str(v)]))
                    .collect(),
            ),
        );
    }

    pub(super) fn make_headers(&mut self, pairs: &[(String, String)]) -> V {
        let h = V::object(vec![]);
        Self::headers_store(&h, pairs);
        h
    }

    /// Header pairs from `new Headers(init)` / a `headers` option: an object, an array of pairs or a `Headers`.
    pub(super) fn headers_from_init(&mut self, init: &V) -> R<Vec<(String, String)>> {
        let mut out: Vec<(String, String)> = Vec::new();
        match init {
            V::Obj(_) if init.own("%hdrs").is_some() => out = Self::headers_pairs(init),
            V::Obj(_) if init.is_array() => {
                for p in self.iterate(init)? {
                    let kv = self.iterate(&p)?;
                    out.push((
                        self.to_str(&arg(&kv, 0))?.to_ascii_lowercase(),
                        self.to_str(&arg(&kv, 1))?,
                    ));
                }
            }
            V::Obj(_) => {
                for (k, v) in self.own_entries(init) {
                    out.push((k.to_ascii_lowercase(), self.to_str(&v)?));
                }
            }
            _ => {}
        }
        Ok(out)
    }

    pub(super) fn headers_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let mut pairs = Self::headers_pairs(this);
        let key = if args.is_empty() {
            String::new()
        } else {
            self.to_str(&args[0])?.to_ascii_lowercase()
        };
        Ok(Some(match name {
            "get" => {
                let all: Vec<&str> = pairs
                    .iter()
                    .filter(|(k, _)| *k == key)
                    .map(|(_, v)| v.as_str())
                    .collect();
                if all.is_empty() {
                    V::Null
                } else {
                    V::str(&all.join(", "))
                }
            }
            "has" => V::Bool(pairs.iter().any(|(k, _)| *k == key)),
            "set" => {
                let v = self.to_str(&arg(args, 1))?;
                pairs.retain(|(k, _)| *k != key);
                pairs.push((key, v));
                Self::headers_store(this, &pairs);
                V::Undef
            }
            "append" => {
                let v = self.to_str(&arg(args, 1))?;
                pairs.push((key, v));
                Self::headers_store(this, &pairs);
                V::Undef
            }
            "delete" => {
                pairs.retain(|(k, _)| *k != key);
                Self::headers_store(this, &pairs);
                V::Undef
            }
            "getSetCookie" => V::array(
                pairs
                    .iter()
                    .filter(|(k, _)| k == "set-cookie")
                    .map(|(_, v)| V::str(v))
                    .collect(),
            ),
            "forEach" => {
                for (k, v) in pairs {
                    self.call(
                        &arg(args, 0),
                        V::Undef,
                        vec![V::str(&v), V::str(&k), this.clone()],
                    )?;
                }
                V::Undef
            }
            "keys" => V::array(pairs.iter().map(|(k, _)| V::str(k)).collect()),
            "values" => V::array(pairs.iter().map(|(_, v)| V::str(v)).collect()),
            "entries" => V::array(
                pairs
                    .iter()
                    .map(|(k, v)| V::array(vec![V::str(k), V::str(v)]))
                    .collect(),
            ),
            _ => return Ok(None),
        }))
    }

    // ───────────────────────────── FormData ─────────────────────────────

    pub(super) fn construct_formdata(&mut self, form: &V) -> R {
        let fd = V::object(vec![("%fd", V::array(vec![]))]);
        if let Some(i) = form.element() {
            // the successful controls of a form
            let controls = self.query(Some(i), "input, select, textarea", true)?;
            let mut items = Vec::new();
            for c in controls {
                let Some(name) = self.attr(c, "name").filter(|n| !n.is_empty()) else {
                    continue;
                };
                if self.attr(c, "disabled").is_some() {
                    continue;
                }
                let ty = self.input_type(c);
                if matches!(ty.as_str(), "checkbox" | "radio") && self.attr(c, "checked").is_none()
                {
                    continue;
                }
                if matches!(
                    ty.as_str(),
                    "submit" | "button" | "reset" | "image" | "file"
                ) {
                    continue;
                }
                items.push(V::array(vec![
                    V::str(&name),
                    V::str(&self.element_value(c)),
                ]));
            }
            fd.set_own("%fd", V::array(items));
        }
        Ok(fd)
    }

    fn fd_pairs(fd: &V) -> Vec<(String, String)> {
        fd.own("%fd")
            .and_then(|a| a.array_items())
            .unwrap_or_default()
            .iter()
            .filter_map(|p| {
                let it = p.array_items()?;
                let s = |v: Option<&V>| match v {
                    Some(V::Str(s)) => s.to_string(),
                    _ => String::new(),
                };
                Some((s(it.first()), s(it.get(1))))
            })
            .collect()
    }

    pub(super) fn formdata_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let mut pairs = Self::fd_pairs(this);
        let key = if args.is_empty() {
            String::new()
        } else {
            self.to_str(&args[0])?
        };
        let store = |p: &[(String, String)]| {
            this.set_own(
                "%fd",
                V::array(
                    p.iter()
                        .map(|(k, v)| V::array(vec![V::str(k), V::str(v)]))
                        .collect(),
                ),
            );
        };
        Ok(Some(match name {
            "append" => {
                pairs.push((key, self.to_str(&arg(args, 1))?));
                store(&pairs);
                V::Undef
            }
            "set" => {
                let v = self.to_str(&arg(args, 1))?;
                pairs.retain(|(k, _)| *k != key);
                pairs.push((key, v));
                store(&pairs);
                V::Undef
            }
            "get" => pairs
                .iter()
                .find(|(k, _)| *k == key)
                .map_or(V::Null, |(_, v)| V::str(v)),
            "getAll" => V::array(
                pairs
                    .iter()
                    .filter(|(k, _)| *k == key)
                    .map(|(_, v)| V::str(v))
                    .collect(),
            ),
            "has" => V::Bool(pairs.iter().any(|(k, _)| *k == key)),
            "delete" => {
                pairs.retain(|(k, _)| *k != key);
                store(&pairs);
                V::Undef
            }
            "entries" => V::array(
                pairs
                    .iter()
                    .map(|(k, v)| V::array(vec![V::str(k), V::str(v)]))
                    .collect(),
            ),
            "keys" => V::array(pairs.iter().map(|(k, _)| V::str(k)).collect()),
            "values" => V::array(pairs.iter().map(|(_, v)| V::str(v)).collect()),
            _ => return Ok(None),
        }))
    }

    // ───────────────────────────── request building ─────────────────────────────

    /// `(body bytes, content type)` of a `body` option.
    fn encode_body(&mut self, body: &V) -> R<Option<(Vec<u8>, Option<String>)>> {
        Ok(match body {
            V::Undef | V::Null => None,
            V::Str(s) => Some((
                s.as_bytes().to_vec(),
                Some("text/plain;charset=UTF-8".into()),
            )),
            V::Obj(_) if body.own("%usp").is_some() => {
                let ser = self.usp_method(body, "toString", &[])?.unwrap_or(V::Undef);
                let s = self.to_str(&ser)?;
                Some((
                    s.into_bytes(),
                    Some("application/x-www-form-urlencoded;charset=UTF-8".into()),
                ))
            }
            V::Obj(_) if body.own("%fd").is_some() => {
                let boundary = "----WebfoldFormBoundary7MA4YWxkTrZu0gW";
                let mut out = String::new();
                for (k, v) in Self::fd_pairs(body) {
                    out.push_str(&format!(
                        "--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n"
                    ));
                }
                out.push_str(&format!("--{boundary}--\r\n"));
                Some((
                    out.into_bytes(),
                    Some(format!("multipart/form-data; boundary={boundary}")),
                ))
            }
            other => Some((
                self.to_str(other)?.into_bytes(),
                Some("text/plain;charset=UTF-8".into()),
            )),
        })
    }

    fn resolve_request_url(&mut self, input: &V) -> R<String> {
        let raw = match input {
            V::Obj(_) if input.own("%url").is_some() || input.own("%req").is_some() => self
                .to_str(
                    &input
                        .own("url")
                        .or_else(|| input.own("href"))
                        .unwrap_or(V::Undef),
                )?,
            other => self.to_str(other)?,
        };
        Ok(crate::cdp::input::resolve_url(&self.env.url, &raw))
    }

    pub(super) fn build_request(&mut self, input: &V, init: &V, kind: &'static str) -> R<SubReq> {
        let url = self.resolve_request_url(input)?;
        let mut method = "GET".to_string();
        let mut headers: Vec<(String, String)> = Vec::new();
        let mut body_v = V::Undef;
        let mut credentials = Credentials::SameOrigin;
        let mut redirect = RedirectMode::Follow;
        if input.own("%req").is_some() {
            method = self.to_str(&input.own("method").unwrap_or(V::str("GET")))?;
            headers = Self::headers_pairs(&input.own("headers").unwrap_or(V::Undef));
            body_v = input.own("body").unwrap_or(V::Undef);
        }
        if matches!(init, V::Obj(_)) {
            if let Some(m) = init.own("method").filter(|m| !m.is_nullish()) {
                method = self.to_str(&m)?;
            }
            if let Some(h) = init.own("headers") {
                headers = self.headers_from_init(&h)?;
            }
            if let Some(b) = init.own("body") {
                body_v = b;
            }
            if let Some(V::Str(c)) = init.own("credentials") {
                credentials = match &*c {
                    "omit" => Credentials::Omit,
                    "include" => Credentials::Include,
                    _ => Credentials::SameOrigin,
                };
            }
            if let Some(V::Str(r)) = init.own("redirect") {
                redirect = match &*r {
                    "manual" => RedirectMode::Manual,
                    "error" => RedirectMode::Error,
                    _ => RedirectMode::Follow,
                };
            }
        }
        let method = method.to_ascii_uppercase();
        let body = self.encode_body(&body_v)?;
        let mut bytes = None;
        if let Some((b, ct)) = body {
            if matches!(method.as_str(), "GET" | "HEAD") {
                return throw(
                    self,
                    "TypeError",
                    "Request with GET/HEAD method cannot have body.",
                );
            }
            if !headers
                .iter()
                .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
            {
                if let Some(ct) = ct {
                    headers.push(("content-type".into(), ct));
                }
            }
            bytes = Some(b);
        }
        Ok(SubReq {
            url,
            method,
            headers,
            body: bytes,
            credentials,
            redirect,
            referrer: self.env.url.clone(),
            resource_type: kind,
        })
    }

    pub(super) fn make_response(&mut self, f: &crate::cdp::Fetched) -> V {
        let hdrs: Vec<(String, String)> = f
            .headers
            .iter()
            .map(|(k, v)| (k.to_ascii_lowercase(), v.clone()))
            .collect();
        let headers = self.make_headers(&hdrs);
        let body = String::from_utf8_lossy(&f.body).into_owned();
        V::object(vec![
            ("status", V::Num(f.status as f64)),
            ("statusText", V::str(status_text(f.status))),
            ("ok", V::Bool((200..300).contains(&f.status))),
            ("url", V::str(&f.url)),
            ("redirected", V::Bool(f.redirected)),
            ("type", V::str("basic")),
            ("headers", headers),
            ("bodyUsed", V::Bool(false)),
            ("%resp", V::Bool(true)),
            ("%body", V::str(&body)),
        ])
    }

    // ───────────────────────────── fetch ─────────────────────────────

    pub(super) fn fetch_call(&mut self, args: &[V]) -> R {
        let req = match self.build_request(&arg(args, 0), &arg(args, 1), "Fetch") {
            Ok(r) => r,
            Err(Ctl::Throw(e)) => return Ok(self.promise_rejected(e)),
            Err(other) => return Err(other),
        };
        if !req.url.starts_with("http://") && !req.url.starts_with("https://") {
            let e = self.make_error("TypeError", "Failed to fetch");
            return Ok(self.promise_rejected(e));
        }
        let promise = self.new_promise();
        match self.net_run(req, &promise, false, false) {
            None => {}
            Some(Ok(f)) => {
                let resp = self.make_response(&f);
                self.resolve_promise(&promise, resp);
            }
            Some(Err(_)) => {
                let e = self.make_error("TypeError", "Failed to fetch");
                self.settle_promise(&promise, e, true);
            }
        }
        Ok(promise)
    }

    /// Perform `req` for `subject`, holding it for the client where its `Fetch` patterns ask: before it goes out, once its
    /// response is in, or at an authentication challenge. `None` when it is held; the client's answer settles `subject`.
    pub(super) fn net_run(
        &mut self,
        req: crate::cdp::SubReq,
        subject: &V,
        is_xhr: bool,
        skip_request_stage: bool,
    ) -> Option<Result<crate::cdp::Fetched, String>> {
        // a controlling service worker may answer the request itself
        if !skip_request_stage {
            if let Some(f) = self.sw_intercept(&req) {
                return Some(Ok(f));
            }
        }
        if !skip_request_stage && self.engine.net_intercepts(&req) {
            let token = self.w().id();
            self.w().paused_reqs.push(super::world::PausedReq {
                token,
                subject: subject.clone(),
                is_xhr,
                req,
                announced: false,
                response: None,
                auth: false,
                script: false,
            });
            return None;
        }
        let outcome = self.engine.net_fetch(&req);
        if let Ok(f) = &outcome {
            let challenged = f.status == 401
                && f.headers
                    .iter()
                    .any(|(k, _)| k.eq_ignore_ascii_case("www-authenticate"))
                && self.engine.net_handles_auth();
            if challenged || self.engine.net_intercepts_response(&req) {
                let token = self.w().id();
                self.w().paused_reqs.push(super::world::PausedReq {
                    token,
                    subject: subject.clone(),
                    is_xhr,
                    req,
                    announced: false,
                    response: Some(f.clone()),
                    auth: challenged,
                    script: false,
                });
                return None;
            }
        }
        Some(outcome)
    }

    /// An `<img>` got a `src`: request the image as a subresource (so request interception sees it), then raise `load` or
    /// `error` on the element.
    pub(super) fn start_image_load(&mut self, el: usize) -> R<()> {
        let src = self.attr(el, "src").unwrap_or_default();
        if src.trim().is_empty() || src.starts_with("data:") {
            return Ok(());
        }
        let Ok(req) = self.build_request(&V::str(&src), &V::Undef, "Image") else {
            return Ok(());
        };
        if !req.url.starts_with("http://") && !req.url.starts_with("https://") {
            return Ok(());
        }
        let promise = self.new_promise();
        let holder = V::object(vec![("%imgload", V::Num(el as f64))]);
        let ok = V::Obj(Obj::new(Kind::Bound(
            holder.clone(),
            std::rc::Rc::from("ok"),
        )));
        let err = V::Obj(Obj::new(Kind::Bound(holder, std::rc::Rc::from("err"))));
        self.promise_then(&promise, ok, err, false);
        if self.engine.net_intercepts(&req) {
            let token = self.w().id();
            self.w().paused_reqs.push(super::world::PausedReq {
                token,
                subject: promise,
                is_xhr: false,
                req,
                announced: false,
                response: None,
                auth: false,
                script: false,
            });
            return Ok(());
        }
        match self.engine.net_fetch(&req) {
            Ok(f) if f.status < 400 => {
                let resp = self.make_response(&f);
                self.resolve_promise(&promise, resp);
            }
            _ => {
                let e = self.make_error("TypeError", "Failed to fetch");
                self.settle_promise(&promise, e, true);
            }
        }
        Ok(())
    }

    pub(super) fn image_settled(&mut self, holder: &V, name: &str) -> R<Option<V>> {
        let Some(V::Num(el)) = holder.own("%imgload") else {
            return Ok(None);
        };
        let el = el as usize;
        let ev = self.make_event(
            if name == "ok" { "load" } else { "error" },
            false,
            false,
            vec![],
        );
        ev.set_own("isTrusted", V::Bool(true));
        self.set_expando(
            super::world::Tgt::Element(el),
            "%img_complete",
            V::Bool(true),
        );
        self.dispatch_event_world(super::world::Tgt::Element(el), &ev)?;
        Ok(Some(V::Undef))
    }

    /// The client's answer to a paused `fetch()`/`XMLHttpRequest`: run, fulfil or fail it.
    pub(super) fn settle_paused_request(
        &mut self,
        token: u64,
        decision: PausedDecision,
    ) -> R<bool> {
        let Some(pos) = self.w().paused_reqs.iter().position(|p| p.token == token) else {
            return Ok(false);
        };
        let p = self.w().paused_reqs.remove(pos);
        let held = p.response.clone();
        let outcome: Option<Result<crate::cdp::Fetched, String>> = match decision {
            PausedDecision::Fail(reason) => {
                Some(Err(format!("net::ERR_{}", reason.to_ascii_uppercase())))
            }
            PausedDecision::Fulfill {
                status,
                headers,
                body,
            } => Some(Ok(crate::cdp::Fetched {
                url: p.req.url.clone(),
                status,
                headers,
                body,
                redirected: false,
            })),
            // the response (or the challenge) goes to the page as it came
            PausedDecision::Continue { .. } if held.is_some() => held.map(Ok),
            PausedDecision::Auth(None) => held.map(Ok),
            PausedDecision::Auth(Some((user, password))) => {
                let mut req = p.req.clone();
                let token = super::globals::base64_encode(format!("{user}:{password}").as_bytes());
                req.headers
                    .retain(|(k, _)| !k.eq_ignore_ascii_case("authorization"));
                req.headers
                    .push(("Authorization".to_string(), format!("Basic {token}")));
                Some(self.engine.net_fetch(&req))
            }
            PausedDecision::Continue {
                url,
                method,
                post,
                headers,
            } => {
                let mut req = p.req.clone();
                if let Some(u) = url {
                    req.url = u;
                }
                if let Some(m) = method {
                    req.method = m;
                }
                if let Some(b) = post {
                    req.body = Some(b.into_bytes());
                }
                if let Some(h) = headers {
                    req.headers = h;
                }
                self.net_run(req, &p.subject, p.is_xhr, true)
            }
        };
        // held again (its response is wanted too): the client is asked once more
        let Some(outcome) = outcome else {
            return Ok(true);
        };
        if p.script {
            if let Ok(f) = outcome {
                if f.status < 400 {
                    let code = String::from_utf8_lossy(&f.body).into_owned();
                    if let Ok(program) = super::parse::parse_program(&code) {
                        let scope = self.global.clone();
                        let r = self
                            .run_script(&program, &scope)
                            .map(|_| ())
                            .and_then(|()| self.drain_jobs());
                        if let Err(c) = r {
                            let m = super::failure_text(self, c);
                            self.engine.report_script_error(self.env.page, m);
                        }
                    }
                }
            }
            return Ok(true);
        }
        if p.is_xhr {
            self.xhr_apply(&p.subject, outcome);
            self.xhr_finish(&p.subject)?;
        } else {
            match outcome {
                Ok(f) => {
                    let resp = self.make_response(&f);
                    self.resolve_promise(&p.subject, resp);
                }
                Err(_) => {
                    let e = self.make_error("TypeError", "Failed to fetch");
                    self.settle_promise(&p.subject, e, true);
                }
            }
        }
        self.drain_jobs()?;
        Ok(true)
    }

    pub(super) fn construct_request(&mut self, args: &[V]) -> R {
        let req = self.build_request(&arg(args, 0), &arg(args, 1), "Fetch")?;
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
        Ok(V::object(vec![
            ("url", V::str(&req.url)),
            ("method", V::str(&req.method)),
            ("headers", headers),
            ("body", body),
            ("%req", V::Bool(true)),
        ]))
    }

    pub(super) fn construct_response(&mut self, args: &[V]) -> R {
        // a BufferSource body keeps its exact bytes (`%bin`); the text form is its lossy UTF-8
        let bin = match args.first() {
            Some(v)
                if super::typed_array::typed_view(v).is_some()
                    || super::array_buffer::is_array_buffer(v)
                    || super::array_buffer::data_view(v).is_some() =>
            {
                Some(super::webobjs::bytes_of(v))
            }
            _ => None,
        };
        let body = match (&bin, args.first()) {
            (Some(b), _) => String::from_utf8_lossy(b).into_owned(),
            (None, Some(V::Str(s))) => s.to_string(),
            (None, Some(v)) if !v.is_nullish() => self.to_str(v)?,
            _ => String::new(),
        };
        let init = arg(args, 1);
        let status = match init.own("status") {
            Some(V::Num(n)) => n as u16,
            _ => 200,
        };
        let headers = match init.own("headers") {
            Some(h) => self.headers_from_init(&h)?,
            None => Vec::new(),
        };
        let f = crate::cdp::Fetched {
            url: String::new(),
            status,
            headers,
            body: match &bin {
                Some(b) => b.clone(),
                None => body.into_bytes(),
            },
            redirected: false,
        };
        let resp = self.make_response(&f);
        if let Some(b) = bin {
            resp.set_own("%bin", self.bytes_array(&b));
        }
        Ok(resp)
    }

    pub(super) fn response_method(&mut self, this: &V, name: &str) -> R<Option<V>> {
        let body = match this.own("%body") {
            Some(V::Str(s)) => s.to_string(),
            _ => String::new(),
        };
        this.set_own("bodyUsed", V::Bool(true));
        Ok(Some(match name {
            "text" => {
                let v = V::str(&body);
                self.promise_resolved(v)
            }
            "json" => match self.global_method("JSON", "parse", &[V::str(&body)]) {
                Ok(Some(v)) => self.promise_resolved(v),
                Ok(None) => return Ok(None),
                Err(Ctl::Throw(e)) => self.promise_rejected(e),
                Err(other) => return Err(other),
            },
            "arrayBuffer" | "blob" => {
                let bytes = match this.own("%bin") {
                    Some(b) => super::webobjs::bytes_of(&b),
                    None => body.into_bytes(),
                };
                let v = if name == "blob" {
                    let part = self.bytes_array(&bytes);
                    self.construct_blob("Blob", &[V::array(vec![part])])?
                } else {
                    self.buffer_from_bytes(bytes)
                };
                self.promise_resolved(v)
            }
            "clone" => {
                this.set_own("bodyUsed", V::Bool(false));
                let copy = V::object(vec![]);
                for (k, v) in self.own_entries(this) {
                    copy.set_own(&k, v);
                }
                copy
            }
            _ => return Ok(None),
        }))
    }

    pub(super) fn construct_abort_controller(&mut self) -> V {
        let signal = self.new_signal();
        V::object(vec![("signal", signal), ("%abort_ctl", V::Bool(true))])
    }

    pub(super) fn new_signal(&mut self) -> V {
        V::object(vec![
            ("aborted", V::Bool(false)),
            ("reason", V::Undef),
            ("%signal", V::Bool(true)),
            ("onabort", V::Null),
        ])
    }

    /// Abort `sig` with `reason`: drop listeners tied to it, then run its own `abort` listeners.
    pub(super) fn abort_signal(&mut self, sig: &V, reason: Option<V>) -> R<()> {
        if matches!(sig.own("aborted"), Some(V::Bool(true))) {
            return Ok(());
        }
        let reason = match reason {
            Some(r) if !matches!(r, V::Undef) => r,
            _ => self.make_error("AbortError", "signal is aborted without reason"),
        };
        sig.set_own("aborted", V::Bool(true));
        sig.set_own("reason", reason);
        if let Some(h) = sig.own("%hooks") {
            let ids: Vec<u64> = h
                .array_items()
                .unwrap_or_default()
                .iter()
                .filter_map(|v| {
                    if let V::Num(n) = v {
                        Some(*n as u64)
                    } else {
                        None
                    }
                })
                .collect();
            self.w().listeners.retain(|l| !ids.contains(&l.id));
        }
        let ev = V::object(vec![
            ("type", V::str("abort")),
            ("target", sig.clone()),
            ("bubbles", V::Bool(false)),
        ]);
        let mut fs: Vec<V> = Vec::new();
        if let Some(h) = sig.own("onabort").filter(|h| h.is_function()) {
            fs.push(h);
        }
        for l in sig
            .own("%ls")
            .and_then(|a| a.array_items())
            .unwrap_or_default()
        {
            if let Some(f) = l.array_items().and_then(|v| v.get(1).cloned()) {
                fs.push(f);
            }
        }
        for f in fs {
            if let Err(Ctl::Throw(e)) = self.call(&f, sig.clone(), vec![ev.clone()]) {
                self.report_uncaught(&e);
            }
        }
        if let Some(deps) = sig.own("%dependents") {
            for d in deps.array_items().unwrap_or_default() {
                let r = sig.own("reason");
                self.abort_signal(&d, r)?;
            }
        }
        Ok(())
    }

    pub(super) fn abort_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        if this.own("%signal").is_some() {
            return Ok(Some(match name {
                "addEventListener" => {
                    let ty = self.to_str(&arg(args, 0))?;
                    if ty == "abort" {
                        let mut ls = this
                            .own("%ls")
                            .and_then(|a| a.array_items())
                            .unwrap_or_default();
                        ls.push(V::array(vec![V::str("abort"), arg(args, 1)]));
                        this.set_own("%ls", V::array(ls));
                    }
                    V::Undef
                }
                "removeEventListener" => {
                    let f = arg(args, 1);
                    let ls: Vec<V> = this
                        .own("%ls")
                        .and_then(|a| a.array_items())
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|l| {
                            !l.array_items()
                                .and_then(|v| v.get(1).cloned())
                                .is_some_and(|g| strict_eq(&g, &f))
                        })
                        .collect();
                    this.set_own("%ls", V::array(ls));
                    V::Undef
                }
                "throwIfAborted" => {
                    if matches!(this.own("aborted"), Some(V::Bool(true))) {
                        return Err(Ctl::Throw(this.own("reason").unwrap_or(V::Undef)));
                    }
                    V::Undef
                }
                _ => return Ok(None),
            }));
        }
        if name != "abort" {
            return Ok(None);
        }
        if let Some(sig) = this.own("signal") {
            self.abort_signal(&sig, args.first().cloned())?;
        }
        Ok(Some(V::Undef))
    }

    pub(super) fn abort_signal_static(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(Some(match name {
            "abort" => {
                let s = self.new_signal();
                self.abort_signal(&s, args.first().cloned())?;
                s
            }
            "timeout" => {
                let s = self.new_signal();
                let ms = self.to_num(&arg(args, 0))?;
                let err = self.make_error("TimeoutError", "signal timed out");
                let cb = V::Obj(Obj::new(Kind::Bound(
                    V::object(vec![("%abort_timer", s.clone()), ("%reason", err)]),
                    std::rc::Rc::from("fire"),
                )));
                self.add_timer(cb, ms, vec![], false);
                s
            }
            "any" => {
                let s = self.new_signal();
                for src in self.iterate(&arg(args, 0))? {
                    if matches!(src.own("aborted"), Some(V::Bool(true))) {
                        let r = src.own("reason");
                        self.abort_signal(&s, r)?;
                        break;
                    }
                    let mut deps = src
                        .own("%dependents")
                        .and_then(|a| a.array_items())
                        .unwrap_or_default();
                    deps.push(s.clone());
                    src.set_own("%dependents", V::array(deps));
                }
                s
            }
            _ => return Ok(None),
        }))
    }

    // ───────────────────────────── XMLHttpRequest ─────────────────────────────

    pub(super) fn construct_xhr(&mut self) -> V {
        V::object(vec![
            ("readyState", V::Num(0.0)),
            ("status", V::Num(0.0)),
            ("statusText", V::str("")),
            ("responseText", V::str("")),
            ("response", V::str("")),
            ("responseURL", V::str("")),
            ("responseType", V::str("")),
            ("timeout", V::Num(0.0)),
            ("withCredentials", V::Bool(false)),
            ("%xhr", V::Bool(true)),
            ("%hdrs_req", V::array(vec![])),
            ("%ls", V::array(vec![])),
        ])
    }

    fn xhr_fire(&mut self, xhr: &V, ty: &str) -> R<()> {
        let ev = self.make_event(ty, false, false, vec![]);
        ev.set_own("target", xhr.clone());
        ev.set_own("currentTarget", xhr.clone());
        let mut fns: Vec<V> = Vec::new();
        if let Some(h) = xhr.own(&format!("on{ty}")).filter(V::is_function) {
            fns.push(h);
        }
        for l in xhr
            .own("%ls")
            .and_then(|a| a.array_items())
            .unwrap_or_default()
        {
            let it = l.array_items().unwrap_or_default();
            if matches!(it.first(), Some(V::Str(t)) if &**t == ty) {
                if let Some(f) = it.get(1) {
                    fns.push(f.clone());
                }
            }
        }
        for f in fns {
            match self.call(&f, xhr.clone(), vec![ev.clone()]) {
                Ok(_) => {}
                Err(Ctl::Throw(e)) => self.report_uncaught(&e),
                Err(other) => return Err(other),
            }
        }
        Ok(())
    }

    pub(super) fn xhr_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        Ok(Some(match name {
            "open" => {
                let method = self.to_str(&arg(args, 0))?.to_ascii_uppercase();
                let url = self.to_str(&arg(args, 1))?;
                this.set_own("%method", V::str(&method));
                this.set_own(
                    "%url",
                    V::str(&crate::cdp::input::resolve_url(&self.env.url, &url)),
                );
                this.set_own(
                    "%sync",
                    V::Bool(args.get(2).is_some_and(|a| matches!(a, V::Bool(false)))),
                );
                this.set_own("%hdrs_req", V::array(vec![]));
                this.set_own("readyState", V::Num(1.0));
                self.xhr_fire(this, "readystatechange")?;
                V::Undef
            }
            "setRequestHeader" => {
                let k = self.to_str(&arg(args, 0))?;
                let v = self.to_str(&arg(args, 1))?;
                let mut list = this
                    .own("%hdrs_req")
                    .and_then(|a| a.array_items())
                    .unwrap_or_default();
                list.push(V::array(vec![V::str(&k), V::str(&v)]));
                this.set_own("%hdrs_req", V::array(list));
                V::Undef
            }
            "overrideMimeType" => V::Undef,
            "addEventListener" => {
                let mut ls = this
                    .own("%ls")
                    .and_then(|a| a.array_items())
                    .unwrap_or_default();
                ls.push(V::array(vec![arg(args, 0), arg(args, 1)]));
                this.set_own("%ls", V::array(ls));
                V::Undef
            }
            "removeEventListener" => V::Undef,
            "abort" => {
                this.set_own("%aborted", V::Bool(true));
                this.set_own("readyState", V::Num(0.0));
                V::Undef
            }
            "getResponseHeader" => {
                let key = self.to_str(&arg(args, 0))?.to_ascii_lowercase();
                let h = this.own("%resp_headers").unwrap_or(V::Undef);
                let all: Vec<String> = Self::headers_pairs(&h)
                    .into_iter()
                    .filter(|(k, _)| *k == key)
                    .map(|(_, v)| v)
                    .collect();
                if all.is_empty() {
                    V::Null
                } else {
                    V::str(&all.join(", "))
                }
            }
            "getAllResponseHeaders" => {
                let h = this.own("%resp_headers").unwrap_or(V::Undef);
                let text: String = Self::headers_pairs(&h)
                    .iter()
                    .map(|(k, v)| format!("{k}: {v}\r\n"))
                    .collect();
                V::str(&text)
            }
            "send" => {
                let url = match this.own("%url") {
                    Some(V::Str(u)) => u.to_string(),
                    _ => {
                        return throw(
                            self,
                            "InvalidStateError",
                            "The object's state must be OPENED.",
                        )
                        .map(Some)
                    }
                };
                let method = match this.own("%method") {
                    Some(V::Str(m)) => m.to_string(),
                    _ => "GET".into(),
                };
                let mut headers = Vec::new();
                for p in this
                    .own("%hdrs_req")
                    .and_then(|a| a.array_items())
                    .unwrap_or_default()
                {
                    let it = p.array_items().unwrap_or_default();
                    headers.push((self.to_str(&arg(&it, 0))?, self.to_str(&arg(&it, 1))?));
                }
                let body = if matches!(method.as_str(), "GET" | "HEAD") {
                    None
                } else {
                    self.encode_body(&arg(args, 0))?
                };
                let mut bytes = None;
                if let Some((b, ct)) = body {
                    if !headers
                        .iter()
                        .any(|(k, _)| k.eq_ignore_ascii_case("content-type"))
                    {
                        if let Some(ct) = ct {
                            headers.push(("content-type".into(), ct));
                        }
                    }
                    bytes = Some(b);
                }
                let with_cred = this.own("withCredentials").is_some_and(|v| v.truthy());
                let req = SubReq {
                    url,
                    method,
                    headers,
                    body: bytes,
                    credentials: if with_cred {
                        Credentials::Include
                    } else {
                        Credentials::SameOrigin
                    },
                    redirect: RedirectMode::Follow,
                    referrer: self.env.url.clone(),
                    resource_type: "XHR",
                };
                let outcome = if this.own("%sync").is_some_and(|v| v.truthy()) {
                    self.engine.net_fetch(&req)
                } else {
                    match self.net_run(req, this, true, false) {
                        Some(o) => o,
                        None => return Ok(Some(V::Undef)),
                    }
                };
                self.xhr_apply(this, outcome);
                if this.own("%sync").is_some_and(|v| v.truthy()) {
                    self.xhr_finish(this)?;
                } else {
                    let f = V::Obj(Obj::new(Kind::Bound(this.clone(), Rc::from("%xhr_finish"))));
                    self.add_timer(f, 0.0, vec![], false);
                }
                V::Undef
            }
            "%xhr_finish" => {
                self.xhr_finish(this)?;
                V::Undef
            }
            _ => return Ok(None),
        }))
    }

    fn xhr_apply(&mut self, this: &V, outcome: Result<crate::cdp::Fetched, String>) {
        match outcome {
            Ok(f) => {
                let hdrs: Vec<(String, String)> = f
                    .headers
                    .iter()
                    .map(|(k, v)| (k.to_ascii_lowercase(), v.clone()))
                    .collect();
                let hv = self.make_headers(&hdrs);
                this.set_own("%resp_headers", hv);
                this.set_own("%status", V::Num(f.status as f64));
                this.set_own("%text", V::str(&String::from_utf8_lossy(&f.body)));
                this.set_own("%final_url", V::str(&f.url));
            }
            Err(_) => this.set_own("%failed", V::Bool(true)),
        }
    }

    fn xhr_finish(&mut self, xhr: &V) -> R<()> {
        if xhr.own("%aborted").is_some_and(|v| v.truthy()) {
            return Ok(());
        }
        if xhr.own("%failed").is_some_and(|v| v.truthy()) {
            xhr.set_own("readyState", V::Num(4.0));
            self.xhr_fire(xhr, "readystatechange")?;
            self.xhr_fire(xhr, "error")?;
            self.xhr_fire(xhr, "loadend")?;
            return Ok(());
        }
        let status = xhr.own("%status").unwrap_or(V::Num(0.0));
        let text = xhr.own("%text").unwrap_or(V::str(""));
        let code = if let V::Num(n) = &status {
            *n as u16
        } else {
            0
        };
        xhr.set_own("status", status);
        xhr.set_own("statusText", V::str(status_text(code)));
        xhr.set_own("responseURL", xhr.own("%final_url").unwrap_or(V::str("")));
        xhr.set_own("responseText", text.clone());
        let response = match xhr.own("responseType") {
            Some(V::Str(t)) if &*t == "json" => match &text {
                V::Str(s) => match self.global_method("JSON", "parse", &[V::Str(s.clone())]) {
                    Ok(Some(v)) => v,
                    _ => V::Null,
                },
                _ => V::Null,
            },
            _ => text,
        };
        xhr.set_own("response", response);
        for state in [2.0, 3.0, 4.0] {
            xhr.set_own("readyState", V::Num(state));
            self.xhr_fire(xhr, "readystatechange")?;
        }
        self.xhr_fire(xhr, "load")?;
        self.xhr_fire(xhr, "loadend")?;
        Ok(())
    }
}

/// The client's decision for a paused page request.
pub(crate) enum PausedDecision {
    Continue {
        url: Option<String>,
        method: Option<String>,
        post: Option<String>,
        headers: Option<Vec<(String, String)>>,
    },
    Fulfill {
        status: u16,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    },
    Fail(String),
    /// The answer to an authentication challenge: credentials to retry with, or `None` to give up.
    Auth(Option<(String, String)>),
}
