//! The CPU profiler: while `Profiler.start` (or `console.profile`) is on, the interpreter's call stack is sampled every few
//! steps and the samples are folded into the node tree DevTools expects (`Profile`).

use super::eval::*;
use super::value::*;
use serde_json::{json, Value};

const SAMPLE_EVERY: u64 = 64;

struct Node {
    id: usize,
    name: String,
    hits: usize,
    children: Vec<usize>,
}

pub(super) struct ProfileState {
    nodes: Vec<Node>,
    samples: Vec<usize>,
    deltas: Vec<i64>,
    start: i64,
    last: i64,
}

impl ProfileState {
    pub(super) fn new(now_us: i64) -> Self {
        let node = |id: usize, name: &str| Node {
            id,
            name: name.to_string(),
            hits: 0,
            children: Vec::new(),
        };
        let mut nodes = vec![node(1, "(root)"), node(2, "(program)"), node(3, "(idle)")];
        nodes[0].children = vec![2, 3];
        // the time before the first sample is the program starting up
        nodes[1].hits = 1;
        ProfileState {
            nodes,
            samples: vec![2],
            deltas: vec![0],
            start: now_us,
            last: now_us,
        }
    }

    fn child(&mut self, parent: usize, name: &str) -> usize {
        if let Some(&c) = self.nodes[parent - 1]
            .children
            .iter()
            .find(|&&c| self.nodes[c - 1].name == name)
        {
            return c;
        }
        let id = self.nodes.len() + 1;
        self.nodes.push(Node {
            id,
            name: name.to_string(),
            hits: 0,
            children: Vec::new(),
        });
        self.nodes[parent - 1].children.push(id);
        id
    }

    /// One sample: the innermost of `stack` (outermost first) is running.
    fn sample(&mut self, stack: &[String], now_us: i64) {
        let mut at = 1;
        for name in stack {
            at = self.child(at, name);
        }
        if stack.is_empty() {
            at = 2;
        }
        self.nodes[at - 1].hits += 1;
        self.samples.push(at);
        self.deltas.push((now_us - self.last).max(0));
        self.last = now_us;
    }

    pub(super) fn finish(mut self, now_us: i64) -> Value {
        // the time since the last sample was spent waiting
        self.nodes[2].hits += 1;
        self.samples.push(3);
        self.deltas.push((now_us - self.last).max(0));
        let nodes: Vec<Value> = self
            .nodes
            .iter()
            .map(|n| {
                json!({
                    "id": n.id,
                    "callFrame": {
                        "functionName": if n.name == "(anonymous)" { "" } else { n.name.as_str() },
                        "scriptId": "0", "url": "", "lineNumber": -1, "columnNumber": -1,
                    },
                    "hitCount": n.hits,
                    "children": n.children,
                })
            })
            .collect();
        json!({
            "nodes": nodes,
            "startTime": self.start,
            "endTime": now_us.max(self.start),
            "samples": self.samples,
            "timeDeltas": self.deltas,
        })
    }
}

impl Interp<'_> {
    pub(super) fn now_us(&mut self) -> i64 {
        (self.wall_ms() * 1000.0) as i64
    }

    /// Sample the call stack if a profile is running and this step is due.
    pub(super) fn profile_tick(&mut self) {
        if self.steps % SAMPLE_EVERY != 0 {
            return;
        }
        let stack: Vec<String> = self
            .fn_stack
            .iter()
            .filter_map(|f| match f {
                V::Obj(o) => match &*o.kind.borrow() {
                    Kind::Func(c) => {
                        Some(c.def.name.as_deref().unwrap_or("(anonymous)").to_string())
                    }
                    _ => None,
                },
                _ => None,
            })
            .collect();
        let now = self.now_us();
        if let Some(p) = self.w().profile.as_mut() {
            p.sample(&stack, now);
        }
    }

    /// `console.profile` / `console.profileEnd`: a profile bracketed by the page.
    pub(super) fn console_profile(&mut self, start: bool, title: &str) {
        let now = self.now_us();
        if start {
            if self.w().profile.is_none() {
                self.w().profile = Some(ProfileState::new(now));
                self.profiling = true;
            }
            self.w()
                .profile_events
                .push((true, title.to_string(), None));
        } else if let Some(p) = self.w().profile.take() {
            self.profiling = false;
            let profile = p.finish(now);
            self.w()
                .profile_events
                .push((false, title.to_string(), Some(profile)));
        }
    }
}
