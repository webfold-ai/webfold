//! `WebSocket` and `EventSource` in the page's interpreter: the objects the page holds, and the delivery of what the
//! connection threads (`cdp::live`) report as events between tasks.

use super::eval::*;
use super::host::arg;
use super::value::*;
use super::world::LiveConn;
use crate::cdp::live::{self, Cmd, Event};

/// What the CDP `Network` domain is told about a connection.
pub(crate) enum LiveNote {
    Created {
        id: String,
        url: String,
    },
    HandshakeRequest {
        id: String,
        headers: Vec<(String, String)>,
    },
    HandshakeResponse {
        id: String,
        status: u16,
        headers: Vec<(String, String)>,
        request_headers: Vec<(String, String)>,
    },
    Frame {
        id: String,
        sent: bool,
        text: bool,
        payload: String,
    },
    FrameError {
        id: String,
        message: String,
    },
    Closed {
        id: String,
    },
    Sse {
        id: String,
        event: String,
        event_id: String,
        data: String,
    },
}

const CONNECTING: f64 = 0.0;
const OPEN: f64 = 1.0;
const CLOSING: f64 = 2.0;
const CLOSED: f64 = 3.0;

impl Interp<'_> {
    pub(super) fn live_origin(&self) -> String {
        let url = &self.env.url;
        let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
        format!(
            "{scheme}://{}",
            rest.split(['/', '?', '#']).next().unwrap_or("")
        )
    }

    /// `new WebSocket(url, protocols?)`.
    pub(super) fn construct_websocket(&mut self, args: &[V]) -> R {
        let raw = self.to_str(&arg(args, 0))?;
        let resolved = crate::cdp::input::resolve_url(&self.env.url, &raw);
        let (scheme, rest) = resolved.split_once("://").unwrap_or(("", ""));
        let url = match scheme {
            "ws" | "wss" => resolved.clone(),
            "http" => format!("ws://{rest}"),
            "https" => format!("wss://{rest}"),
            _ => return self.syntax_error(&format!("Failed to construct 'WebSocket': The URL's scheme must be either 'ws' or 'wss'. '{scheme}' is not allowed.")),
        };
        if url.contains('#') {
            return self.syntax_error(&format!("Failed to construct 'WebSocket': The URL contains a fragment identifier ('{}'). Fragment identifiers are not allowed in WebSocket URLs.", url.split_once('#').map_or("", |x| x.1)));
        }
        let mut protocols: Vec<String> = Vec::new();
        match arg(args, 1) {
            V::Str(s) => protocols.push(s.to_string()),
            v if v.is_array() => {
                for p in v.array_items().unwrap_or_default() {
                    protocols.push(self.to_str(&p)?);
                }
            }
            _ => {}
        }
        let mut seen = std::collections::HashSet::new();
        if let Some(dup) = protocols
            .iter()
            .find(|p| p.is_empty() || !seen.insert((*p).clone()))
        {
            return self.syntax_error(&format!(
                "Failed to construct 'WebSocket': The subprotocol '{dup}' is invalid."
            ));
        }
        let mut headers = vec![
            ("Origin".to_string(), self.live_origin()),
            ("User-Agent".to_string(), self.env.user_agent.clone()),
        ];
        if let Some(c) = self
            .engine
            .net_cookie_header(&url.replacen("ws", "http", 1))
        {
            headers.push(("Cookie".to_string(), c));
        }
        let conn = live::spawn_websocket(url.clone(), protocols, headers);
        let id = self.w().id();
        let obj = V::object(vec![
            ("url", V::str(&url)),
            ("readyState", V::Num(CONNECTING)),
            ("protocol", V::str("")),
            ("extensions", V::str("")),
            ("binaryType", V::str("blob")),
            ("bufferedAmount", V::Num(0.0)),
            ("CONNECTING", V::Num(0.0)),
            ("OPEN", V::Num(1.0)),
            ("CLOSING", V::Num(2.0)),
            ("CLOSED", V::Num(3.0)),
            ("onopen", V::Null),
            ("onmessage", V::Null),
            ("onerror", V::Null),
            ("onclose", V::Null),
            ("%ws", V::Num(id as f64)),
            ("%ls", V::array(vec![])),
        ]);
        let rid = format!("ws-{id}");
        self.w().lives.push(LiveConn {
            id,
            rid: rid.clone(),
            obj: obj.clone(),
            live: conn,
            eventsource: false,
            url: url.clone(),
        });
        self.w().live_notes.push(LiveNote::Created {
            id: rid.clone(),
            url,
        });
        self.w().live_notes.push(LiveNote::HandshakeRequest {
            id: rid,
            headers: Vec::new(),
        });
        Ok(obj)
    }

    /// `new EventSource(url, {withCredentials})`.
    pub(super) fn construct_eventsource(&mut self, args: &[V]) -> R {
        let raw = self.to_str(&arg(args, 0))?;
        let url = crate::cdp::input::resolve_url(&self.env.url, &raw);
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return self.syntax_error(&format!("Failed to construct 'EventSource': Cannot open an EventSource to '{raw}'. The URL's scheme must be either 'http' or 'https'."));
        }
        let with_credentials = matches!(arg(args, 1).own("withCredentials"), Some(V::Bool(true)));
        let mut headers = vec![("User-Agent".to_string(), self.env.user_agent.clone())];
        let cross = self.live_origin() != {
            let (s, r) = url.split_once("://").unwrap_or(("", ""));
            format!("{s}://{}", r.split(['/', '?', '#']).next().unwrap_or(""))
        };
        if cross {
            headers.push(("Origin".to_string(), self.live_origin()));
        }
        if with_credentials || !cross {
            if let Some(c) = self.engine.net_cookie_header(&url) {
                headers.push(("Cookie".to_string(), c));
            }
        }
        let conn = live::spawn_eventsource(url.clone(), headers);
        let id = self.w().id();
        let obj = V::object(vec![
            ("url", V::str(&url)),
            ("readyState", V::Num(CONNECTING)),
            ("withCredentials", V::Bool(with_credentials)),
            ("CONNECTING", V::Num(0.0)),
            ("OPEN", V::Num(1.0)),
            ("CLOSED", V::Num(2.0)),
            ("onopen", V::Null),
            ("onmessage", V::Null),
            ("onerror", V::Null),
            ("%ws", V::Num(id as f64)),
            ("%es", V::Bool(true)),
            ("%ls", V::array(vec![])),
        ]);
        self.w().lives.push(LiveConn {
            id,
            rid: format!("es-{id}"),
            obj: obj.clone(),
            live: conn,
            eventsource: true,
            url,
        });
        Ok(obj)
    }

    fn syntax_error<T>(&mut self, msg: &str) -> R<T> {
        // a DOMException named SyntaxError
        let e = self.make_error("SyntaxError", msg);
        Err(Ctl::Throw(e))
    }

    pub(super) fn live_method(&mut self, this: &V, name: &str, args: &[V]) -> R<Option<V>> {
        let Some(V::Num(id)) = this.own("%ws") else {
            return Ok(None);
        };
        let id = id as u64;
        let es = this.own("%es").is_some();
        Ok(Some(match name {
            "send" if !es => {
                let state = match this.own("readyState") {
                    Some(V::Num(n)) => n,
                    _ => CONNECTING,
                };
                if state == CONNECTING {
                    let e = self.make_error(
                        "InvalidStateError",
                        "Failed to execute 'send' on 'WebSocket': Still in CONNECTING state.",
                    );
                    return Err(Ctl::Throw(e));
                }
                if state != OPEN {
                    return Ok(Some(V::Undef));
                }
                let data = arg(args, 0);
                let cmd = match &data {
                    v if v.is_array() => Cmd::Binary(
                        v.array_items()
                            .unwrap_or_default()
                            .iter()
                            .map(|x| if let V::Num(n) = x { *n as u8 } else { 0 })
                            .collect(),
                    ),
                    v => Cmd::Text(self.to_str(v)?),
                };
                if let Some(c) = self.w().lives.iter().find(|c| c.id == id) {
                    let _ = c.live.commands.send(cmd);
                }
                V::Undef
            }
            "close" => {
                let code = match arg(args, 0) {
                    V::Num(n) => Some(n as u16),
                    _ => None,
                };
                if let Some(c) = code {
                    if !es && c != 1000 && !(3000..=4999).contains(&c) {
                        let e = self.make_error("InvalidAccessError", "Failed to execute 'close' on 'WebSocket': The close code must be either 1000, or between 3000 and 4999.");
                        return Err(Ctl::Throw(e));
                    }
                }
                let reason = match arg(args, 1) {
                    V::Undef => String::new(),
                    v => self.to_str(&v)?,
                };
                let state = match this.own("readyState") {
                    Some(V::Num(n)) => n,
                    _ => CLOSED,
                };
                if state < (if es { 2.0 } else { CLOSING }) {
                    this.set_own("readyState", V::Num(if es { 2.0 } else { CLOSING }));
                    if let Some(c) = self.w().lives.iter().find(|c| c.id == id) {
                        let _ = c.live.commands.send(Cmd::Close(code.map(|c| (c, reason))));
                    }
                }
                V::Undef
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
            "removeEventListener" => {
                let ty = self.to_str(&arg(args, 0))?;
                let f = arg(args, 1);
                let ls: Vec<V> = this
                    .own("%ls")
                    .and_then(|a| a.array_items())
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|l| {
                        let it = l.array_items().unwrap_or_default();
                        !(matches!(it.first(), Some(V::Str(t)) if **t == *ty)
                            && it.get(1).is_some_and(|g| strict_eq(g, &f)))
                    })
                    .collect();
                this.set_own("%ls", V::array(ls));
                V::Undef
            }
            "dispatchEvent" => V::Bool(true),
            _ => return Ok(None),
        }))
    }

    pub(super) fn live_fire(&mut self, obj: &V, ty: &str, extra: Vec<(&str, V)>) -> R<()> {
        let ev = self.make_event(ty, false, false, vec![]);
        ev.set_own("target", obj.clone());
        ev.set_own("currentTarget", obj.clone());
        ev.set_own("isTrusted", V::Bool(true));
        for (k, v) in extra {
            ev.set_own(k, v);
        }
        let mut fns: Vec<V> = Vec::new();
        if let Some(h) = obj.own(&format!("on{ty}")).filter(V::is_function) {
            fns.push(h);
        }
        for l in obj
            .own("%ls")
            .and_then(|a| a.array_items())
            .unwrap_or_default()
        {
            let it = l.array_items().unwrap_or_default();
            if matches!(it.first(), Some(V::Str(t)) if &**t == ty) {
                if let Some(f) = it.get(1).filter(|f| f.is_function()) {
                    fns.push(f.clone());
                }
            }
        }
        for f in fns {
            match self.call(&f, obj.clone(), vec![ev.clone()]) {
                Ok(_) => {}
                Err(Ctl::Throw(e)) => self.report_uncaught(&e),
                Err(other) => return Err(other),
            }
        }
        Ok(())
    }

    /// Deliver what the open connections have reported. `true` if anything arrived.
    pub(super) fn poll_live(&mut self) -> R<bool> {
        let mut any = false;
        let ids: Vec<u64> = self.w().lives.iter().map(|c| c.id).collect();
        for id in ids {
            // events one at a time: a handler may close the connection or open others
            loop {
                let Some(conn) = self.w().lives.iter().find(|c| c.id == id) else {
                    break;
                };
                let Ok(ev) = conn.live.events.try_recv() else {
                    break;
                };
                let (obj, rid, es) = (conn.obj.clone(), conn.rid.clone(), conn.eventsource);
                any = true;
                self.live_event(id, &obj, &rid, es, ev)?;
            }
        }
        Ok(any)
    }

    fn live_event(&mut self, id: u64, obj: &V, rid: &str, es: bool, ev: Event) -> R<()> {
        match ev {
            Event::Open {
                protocol,
                status,
                request_headers,
                response_headers,
            } => {
                obj.set_own("readyState", V::Num(OPEN));
                if !es {
                    obj.set_own("protocol", V::str(&protocol));
                    self.w().live_notes.push(LiveNote::HandshakeResponse {
                        id: rid.to_string(),
                        status,
                        headers: response_headers,
                        request_headers,
                    });
                }
                self.live_fire(obj, "open", vec![])?;
            }
            Event::Text(t) => {
                self.w().live_notes.push(LiveNote::Frame {
                    id: rid.to_string(),
                    sent: false,
                    text: true,
                    payload: t.clone(),
                });
                let origin = self.live_origin();
                self.live_fire(
                    obj,
                    "message",
                    vec![
                        ("data", V::str(&t)),
                        ("origin", V::str(&origin)),
                        ("lastEventId", V::str("")),
                    ],
                )?;
            }
            Event::Binary(b) => {
                self.w().live_notes.push(LiveNote::Frame {
                    id: rid.to_string(),
                    sent: false,
                    text: false,
                    payload: String::from_utf8_lossy(&b).into_owned(),
                });
                let bytes = V::array(b.iter().map(|x| V::Num(f64::from(*x))).collect());
                self.live_fire(obj, "message", vec![("data", bytes)])?;
            }
            Event::Sent { text, payload } => {
                self.w().live_notes.push(LiveNote::Frame {
                    id: rid.to_string(),
                    sent: true,
                    text,
                    payload,
                });
            }
            Event::Sse {
                event,
                id: last,
                data,
            } => {
                self.w().live_notes.push(LiveNote::Sse {
                    id: rid.to_string(),
                    event: event.clone(),
                    event_id: last.clone(),
                    data: data.clone(),
                });
                let origin = self.live_origin();
                self.live_fire(
                    obj,
                    &event,
                    vec![
                        ("data", V::str(&data)),
                        ("lastEventId", V::str(&last)),
                        ("origin", V::str(&origin)),
                    ],
                )?;
            }
            Event::Error(message) => {
                if es {
                    if message == "reconnecting" {
                        obj.set_own("readyState", V::Num(CONNECTING));
                    } else {
                        obj.set_own("readyState", V::Num(2.0));
                    }
                } else {
                    self.w().live_notes.push(LiveNote::FrameError {
                        id: rid.to_string(),
                        message,
                    });
                }
                self.live_fire(obj, "error", vec![])?;
            }
            Event::Close {
                code,
                reason,
                clean,
            } => {
                obj.set_own("readyState", V::Num(if es { 2.0 } else { CLOSED }));
                if !es {
                    self.w().live_notes.push(LiveNote::Closed {
                        id: rid.to_string(),
                    });
                    self.live_fire(
                        obj,
                        "close",
                        vec![
                            ("code", V::Num(f64::from(code))),
                            ("reason", V::str(&reason)),
                            ("wasClean", V::Bool(clean)),
                        ],
                    )?;
                }
                self.w().lives.retain(|c| c.id != id);
            }
        }
        Ok(())
    }

    /// Wait up to `ms` for a connection to report something.
    pub(super) fn wait_live(&mut self, ms: u64) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(ms);
        while std::time::Instant::now() < deadline {
            let ready = self.w().lives.iter().any(|c| {
                // peek without consuming: a short sleep is the wait, `poll_live` does the reading
                let _ = c;
                false
            });
            if ready {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}
