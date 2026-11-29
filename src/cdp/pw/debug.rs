//! Pausing the interpreter for a debugger client.
//!
//! A `debugger;` statement (or a requested pause, or a finished step) stops the script where it stands. The interpreter
//! then listens on the connection's `Hub` itself for `Debugger.resume`, the stepping commands, `evaluateOnCallFrame` and
//! `setVariableValue`; anything else the client sends is set aside for the connection loop to handle after the resume.
//! Stepping is by statement and by call depth; breakpoints by line are not modelled (the interpreter carries no source
//! positions), so a pause is always at a statement.

use super::eval::*;
use super::value::*;
use crate::cdp::{Heard, Hub};
use serde_json::{json, Value};
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum StepKind {
    Into,
    Over,
    Out,
}

#[derive(Default)]
pub(super) struct DbgCfg {
    pub enabled: bool,
    pub skip_all: bool,
    pub pause_requested: bool,
    /// A step in progress: how, and the call depth it started at.
    pub step: Option<(StepKind, usize)>,
    pub seq: u64,
    /// The tag the next script parsed gets (`0`: statements carry no position).
    pub script_tag: u32,
    /// `(breakpoint id, script tag, line)`; a hit pauses.
    pub breakpoints: Vec<(String, u32, u32)>,
    /// Breakpoints are switched off (`Debugger.setBreakpointsActive(false)`).
    pub breakpoints_off: bool,
    /// `continueToLocation` targets: pause once at `(tag, line)` and forget it.
    pub once: Vec<(u32, u32)>,
}

enum After {
    Resume,
    Stay,
    /// Run the function at this call depth again from its first statement.
    Restart(usize),
}

/// One frame of a pause: the function's name, the scope it runs in, its `this`.
struct Frame {
    name: String,
    scope: ScopeRef,
}

/// How long a pause waits for the client before the script is let go (a client that forgot it must not hang the server).
const PAUSE_LIMIT: std::time::Duration = std::time::Duration::from_secs(120);

pub(super) fn func_name(f: &V) -> String {
    match f {
        V::Obj(o) => match &*o.kind.borrow() {
            Kind::Func(c) => c.def.name.as_deref().unwrap_or("").to_string(),
            _ => String::new(),
        },
        _ => String::new(),
    }
}

impl Interp<'_> {
    /// A positioned statement is about to run: note where, and stop at a breakpoint or a `continueToLocation` target.
    pub(super) fn at_hook(&mut self, tag: u32, line: u32, scope: &ScopeRef) -> R<()> {
        self.cur_pos = (tag, line);
        if !self.dbg_active {
            return Ok(());
        }
        let cfg = &self.w().dbg;
        let once = cfg.once.iter().position(|(t, l)| *t == tag && *l == line);
        let hit: Vec<String> = if cfg.breakpoints_off {
            Vec::new()
        } else {
            cfg.breakpoints
                .iter()
                .filter(|(_, t, l)| *t == tag && *l == line)
                .map(|(id, _, _)| id.clone())
                .collect()
        };
        if let Some(i) = once {
            self.w().dbg.once.remove(i);
            return self.pause_with("other", &[], scope);
        }
        if !hit.is_empty() {
            return self.pause_with("other", &hit, scope);
        }
        Ok(())
    }

    /// Called at every statement while a debugger is attached.
    pub(super) fn dbg_stmt(&mut self, s: &Stmt, scope: &ScopeRef) -> R<()> {
        if matches!(s, Stmt::Debugger) {
            return self.pause("debugCommand", scope);
        }
        if self.w().dbg.pause_requested {
            self.w().dbg.pause_requested = false;
            return self.pause("other", scope);
        }
        if let Some((kind, depth)) = self.w().dbg.step {
            let hit = match kind {
                StepKind::Into => true,
                StepKind::Over => self.depth <= depth,
                StepKind::Out => self.depth < depth,
            };
            if hit {
                return self.pause("step", scope);
            }
        }
        Ok(())
    }

    /// A function has returned to its caller (the depth is already the caller's): a step over or out ends there.
    pub(super) fn dbg_return(&mut self) -> R<()> {
        if let Some((kind, depth)) = self.w().dbg.step {
            if kind != StepKind::Into && self.depth < depth {
                let scope = self
                    .scope_stack
                    .last()
                    .cloned()
                    .unwrap_or_else(|| self.global.clone());
                return self.pause("step", &scope);
            }
        }
        Ok(())
    }

    fn dbg_frames(&mut self, scope: &ScopeRef) -> Vec<Frame> {
        let n = self.fn_stack.len().min(self.scope_stack.len());
        if n == 0 {
            return vec![Frame {
                name: String::new(),
                scope: scope.clone(),
            }];
        }
        (0..n)
            .map(|i| {
                let at = n - 1 - i;
                Frame {
                    name: func_name(&self.fn_stack[at]),
                    scope: if i == 0 {
                        scope.clone()
                    } else {
                        self.scope_stack[at].clone()
                    },
                }
            })
            .collect()
    }

    /// The variables of `scope` up to its function scope, as an object the client can inspect.
    fn scope_object(&mut self, scope: &ScopeRef) -> V {
        let mut vars: Vec<(Rc<str>, V)> = Vec::new();
        let mut cur = Some(scope.clone());
        while let Some(s) = cur {
            for (k, v) in s.snapshot() {
                if !k.starts_with('%')
                    && &*k != "this"
                    && &*k != "arguments"
                    && !vars.iter().any(|(n, _)| *n == k)
                {
                    vars.push((k, v));
                }
            }
            cur = if s.is_fn.get() {
                None
            } else {
                s.parent_scope()
            };
        }
        vars.sort_by(|a, b| a.0.cmp(&b.0));
        let obj = V::object(Vec::new());
        for (k, v) in vars {
            obj.set_own(&k, v);
        }
        obj
    }

    /// A value as a CDP `RemoteObject`.
    fn remote_of(&mut self, v: &V, by_value: bool) -> Value {
        let js = super::detach_lossy(v);
        if by_value {
            let mut o = super::describe(&js, "");
            if let Ok(plain) = super::to_plain(&js) {
                o["value"] = plain;
            }
            if let Some(m) = o.as_object_mut() {
                m.remove("objectId");
            }
            return o;
        }
        let tag = if super::wants_handle(v) {
            self.store_handle(v, Some("debugger"))
        } else {
            String::new()
        };
        super::describe(&js, &tag)
    }

    fn pause(&mut self, reason: &str, scope: &ScopeRef) -> R<()> {
        self.pause_with(reason, &[], scope)
    }

    fn pause_with(&mut self, reason: &str, hit: &[String], scope: &ScopeRef) -> R<()> {
        let Some(hub) = self.engine.pause_hub() else {
            return Ok(());
        };
        self.w().dbg.step = None;
        let frames = self.dbg_frames(scope);
        self.w().dbg.seq += 1;
        let seq = self.w().dbg.seq;
        let session = format!("WFS-{}", self.env.page);
        let mut call_frames = Vec::new();
        for (i, f) in frames.iter().enumerate() {
            let local = self.scope_object(&f.scope);
            let local = self.remote_of(&local, false);
            let this = f.scope.lookup("this").unwrap_or(V::Undef);
            let this = self.remote_of(&this, false);
            // the innermost frame is at the running statement; each one out is where its callee was called from
            let (tag, line) = if i == 0 {
                self.cur_pos
            } else {
                self.call_pos
                    .get(self.call_pos.len().saturating_sub(i))
                    .copied()
                    .unwrap_or((0, 0))
            };
            call_frames.push(json!({
                "callFrameId": format!("cf-{seq}-{i}"),
                "functionName": f.name,
                "location": {"scriptId": tag.to_string(), "lineNumber": line, "columnNumber": 0},
                "scopeChain": [
                    {"type": "local", "object": local},
                    {"type": "global", "object": {"type": "object", "className": "Window", "description": "Window", "objectId": "wf-window"}},
                ],
                "this": this,
            }));
        }
        hub.send(&json!({"method": "Debugger.paused", "params": {"callFrames": call_frames, "reason": reason, "hitBreakpoints": hit}, "sessionId": session}));
        let started = std::time::Instant::now();
        let mut restart = None;
        loop {
            match hub.hear() {
                Heard::Message(text) => match self.dbg_command(&hub, &text, &frames, seq, &session)
                {
                    After::Resume => break,
                    After::Restart(depth) => {
                        restart = Some(depth);
                        break;
                    }
                    After::Stay => {}
                },
                Heard::Closed => break,
                Heard::Nothing => {
                    if started.elapsed() > PAUSE_LIMIT {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            }
        }
        hub.send(&json!({"method": "Debugger.resumed", "params": {}, "sessionId": session}));
        match restart {
            // unwinds to the call at that depth, which starts over and pauses at its first statement
            Some(depth) => Err(Ctl::Unsupported(format!("\u{3}restart:{depth}"))),
            None => Ok(()),
        }
    }

    /// One command heard while paused.
    fn dbg_command(
        &mut self,
        hub: &Arc<Hub>,
        text: &str,
        frames: &[Frame],
        seq: u64,
        _session: &str,
    ) -> After {
        let Ok(req) = serde_json::from_str::<Value>(text) else {
            return After::Stay;
        };
        let (id, method, params) = (
            req["id"].clone(),
            req["method"].as_str().unwrap_or(""),
            &req["params"],
        );
        let reply = |result: Value| {
            let mut m = json!({"id": id, "result": result});
            if req["sessionId"].is_string() {
                m["sessionId"] = req["sessionId"].clone();
            }
            hub.send(&m);
        };
        let fail = |message: &str| {
            let mut m = json!({"id": id, "error": {"code": -32000, "message": message}});
            if req["sessionId"].is_string() {
                m["sessionId"] = req["sessionId"].clone();
            }
            hub.send(&m);
        };
        let depth = self.depth;
        let frame_of = |p: &Value| -> Option<usize> {
            let id = p["callFrameId"].as_str()?;
            let rest = id.strip_prefix(&format!("cf-{seq}-"))?;
            rest.parse::<usize>().ok().filter(|i| *i < frames.len())
        };
        match method {
            "Debugger.resume" => {
                reply(json!({}));
                After::Resume
            }
            "Debugger.continueToLocation" => {
                let tag = params["location"]["scriptId"]
                    .as_str()
                    .and_then(|s| s.parse::<u32>().ok());
                let line = params["location"]["lineNumber"].as_u64();
                if let (Some(tag), Some(line)) = (tag, line) {
                    self.w().dbg.once.push((tag, line as u32));
                }
                reply(json!({}));
                After::Resume
            }
            "Debugger.stepInto" | "Debugger.stepOver" | "Debugger.stepOut" => {
                let kind = match method {
                    "Debugger.stepInto" => StepKind::Into,
                    "Debugger.stepOver" => StepKind::Over,
                    _ => StepKind::Out,
                };
                self.w().dbg.step = Some((kind, depth));
                reply(json!({}));
                After::Resume
            }
            "Debugger.pause" => {
                reply(json!({}));
                After::Stay
            }
            "Debugger.restartFrame" => {
                let Some(i) = frame_of(params) else {
                    fail("Invalid call frame");
                    return After::Stay;
                };
                // the innermost frame is at the current depth, each one out is one shallower; the global frame cannot restart
                if frames.len() > 1 && i + 1 == frames.len() && self.fn_stack.is_empty() {
                    fail("Cannot restart the global frame");
                    return After::Stay;
                }
                reply(json!({"callFrames": []}));
                After::Restart(depth.saturating_sub(i))
            }
            "Debugger.evaluateOnCallFrame" => {
                let Some(i) = frame_of(params) else {
                    fail("Invalid call frame");
                    return After::Stay;
                };
                let by_value = params["returnByValue"].as_bool().unwrap_or(false);
                let expression = params["expression"].as_str().unwrap_or("").to_string();
                let scope = frames[i].scope.clone();
                let outcome = match super::parse::parse_expression(&expression) {
                    Ok(e) => self.eval(&e, &scope),
                    Err(_) => match super::parse::parse_program(&expression) {
                        Ok(p) => self.run_script(&p, &scope),
                        Err(e) => {
                            let err = self.make_error("SyntaxError", &e.to_string());
                            Err(Ctl::Throw(err))
                        }
                    },
                };
                match outcome {
                    Ok(v) => {
                        let remote = self.remote_of(&v, by_value);
                        reply(json!({"result": remote}));
                    }
                    Err(Ctl::Throw(e)) => {
                        let remote = self.remote_of(&e, false);
                        let text = remote["description"]
                            .as_str()
                            .unwrap_or("Uncaught")
                            .to_string();
                        reply(
                            json!({"result": remote, "exceptionDetails": {"exceptionId": 1, "text": "Uncaught", "lineNumber": 0, "columnNumber": 0, "exception": remote, "description": text}}),
                        );
                    }
                    Err(_) => fail("Evaluation failed"),
                }
                After::Stay
            }
            "Debugger.setVariableValue" => {
                let Some(i) = frame_of(params) else {
                    fail("Invalid call frame");
                    return After::Stay;
                };
                let name = params["variableName"].as_str().unwrap_or("").to_string();
                let new = &params["newValue"];
                let value = if let Some(v) = new.get("value") {
                    json_to_v(v)
                } else {
                    match new["unserializableValue"].as_str() {
                        Some("NaN") => V::Num(f64::NAN),
                        Some("Infinity") => V::Num(f64::INFINITY),
                        Some("-Infinity") => V::Num(f64::NEG_INFINITY),
                        _ => V::Undef,
                    }
                };
                if frames[i].scope.assign(&name, value) {
                    reply(json!({}));
                } else {
                    fail("Could not find variable");
                }
                After::Stay
            }
            // anything else is the connection loop's, once the script runs again
            _ => {
                if method == "Debugger.disable" {
                    self.w().dbg.enabled = false;
                    hub.requeue(text.to_string());
                    return After::Resume;
                }
                hub.requeue(text.to_string());
                After::Stay
            }
        }
    }
}

fn json_to_v(v: &Value) -> V {
    match v {
        Value::Null => V::Null,
        Value::Bool(b) => V::Bool(*b),
        Value::Number(n) => V::Num(n.as_f64().unwrap_or(f64::NAN)),
        Value::String(s) => V::str(s),
        Value::Array(a) => V::array(a.iter().map(json_to_v).collect()),
        Value::Object(o) => {
            let obj = V::object(Vec::new());
            for (k, x) in o {
                obj.set_own(k, json_to_v(x));
            }
            obj
        }
    }
}
