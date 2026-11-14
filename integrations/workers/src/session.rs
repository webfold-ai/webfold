//! One connection owns one transient document and bounded timer set. Recording is streamed,
//! never retained as a parallel store. DOM construction/mutation/serialization use Webfold.
use serde::Deserialize;
use serde_json::{json, Value};
use webfold::acquisition::session as rules;
use webfold::dom::Document;

const MAX_TIMERS: usize = 32;
const MAX_HTML: usize = 64 * 1024;
const MAX_TEXT: usize = 4096;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Load {
        html: String,
        #[serde(default)]
        recording: bool,
    },
    SetText {
        epoch: u32,
        node: usize,
        text: String,
    },
    Schedule {
        epoch: u32,
        node: usize,
        text: String,
        delay_ms: u64,
    },
    Cancel {
        epoch: u32,
        timer: u32,
    },
    Recording {
        epoch: u32,
        enabled: bool,
    },
    Snapshot,
    Close,
}

struct Timer {
    id: u32,
    epoch: u32,
    due: u64,
    node: usize,
    text: String,
}

pub struct Session {
    open: bool,
    epoch: u32,
    sequence: u32,
    next_timer: u32,
    recording: bool,
    document: Option<Document>,
    timers: [Option<Timer>; MAX_TIMERS],
}

pub struct Outcome {
    pub result: Value,
    pub recording: Option<Value>,
}

impl Session {
    pub fn new() -> Self {
        Self {
            open: true,
            epoch: 0,
            sequence: 0,
            next_timer: 0,
            recording: false,
            document: None,
            timers: std::array::from_fn(|_| None),
        }
    }

    fn require_epoch(&self, supplied: u32) -> Result<(), String> {
        if !self.open || supplied != self.epoch || self.document.is_none() {
            return Err("closed or stale document epoch".into());
        }
        Ok(())
    }

    fn target(&self, node: usize, text: &str) -> Result<(), String> {
        if text.len() > MAX_TEXT {
            return Err("text exceeds 4096 bytes".into());
        }
        if !self
            .document
            .as_ref()
            .is_some_and(|d| node < d.elements.len())
        {
            return Err("unknown element".into());
        }
        Ok(())
    }

    fn capture(&mut self, cause: &str, epoch: u32, now: u64) -> Result<Option<Value>, String> {
        if !rules::record_eligible(self.open, self.recording, self.epoch, epoch) {
            return Ok(None);
        }
        let next = rules::next_counter(self.sequence);
        if next == self.sequence {
            self.close();
            return Err("recording sequence exhausted".into());
        }
        let html = self
            .document
            .as_ref()
            .ok_or("no document")?
            .serialize_html();
        if html.len() > 128 * 1024 {
            self.close();
            return Err("recorded DOM exceeds 128 KiB".into());
        }
        self.sequence = next;
        Ok(Some(
            json!({"event":"dom.snapshot", "epoch":epoch, "sequence":next,
            "time_ms":now, "cause":cause, "html":html}),
        ))
    }

    fn clear_timers(&mut self) {
        for slot in &mut self.timers {
            if !rules::pending_after(slot.is_some(), true, false) {
                *slot = None;
            }
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn close(&mut self) {
        self.open = false;
        self.clear_timers();
        self.recording = false;
        self.document = None;
    }

    /// Delay loop reads only the nearest pending deadline; the fixed scan is O(MAX_TIMERS).
    pub fn next_due(&self) -> Option<u64> {
        self.timers.iter().flatten().map(|timer| timer.due).min()
    }

    pub fn command(&mut self, command: Command, now: u64) -> Result<Outcome, String> {
        if !self.open {
            return Err("session closed".into());
        }
        let mut recording = None;
        let result = match command {
            Command::Load {
                html,
                recording: enabled,
            } => {
                if html.len() > MAX_HTML {
                    return Err("HTML exceeds 64 KiB".into());
                }
                let next = rules::next_counter(self.epoch);
                if next == self.epoch {
                    self.close();
                    return Err("document epoch exhausted".into());
                }
                let document =
                    webfold::dom::parser::build_dom_tree(&html, "https://worker.invalid/");
                if document.elements.len() > 2048 {
                    return Err("DOM exceeds 2048 elements".into());
                }
                self.clear_timers();
                self.epoch = next;
                self.document = Some(document);
                self.recording = enabled;
                recording = self.capture("load", next, now)?;
                json!({"epoch":next, "scripts_executed":false})
            }
            Command::SetText { epoch, node, text } => {
                self.require_epoch(epoch)?;
                self.target(node, &text)?;
                self.document
                    .as_mut()
                    .ok_or("no document")?
                    .set_text_content(node, &text);
                recording = self.capture("set_text", epoch, now)?;
                json!({"epoch":epoch})
            }
            Command::Schedule {
                epoch,
                node,
                text,
                delay_ms,
            } => {
                self.require_epoch(epoch)?;
                self.target(node, &text)?;
                if delay_ms > 10_000 {
                    return Err("timer exceeds 10 seconds".into());
                }
                let due = now.checked_add(delay_ms).ok_or("deadline overflow")?;
                let id = rules::next_counter(self.next_timer);
                if id == self.next_timer {
                    return Err("timer identity exhausted".into());
                }
                let slot = self
                    .timers
                    .iter_mut()
                    .find(|slot| slot.is_none())
                    .ok_or("timer limit")?;
                *slot = Some(Timer {
                    id,
                    epoch,
                    due,
                    node,
                    text,
                });
                self.next_timer = id;
                json!({"timer":id, "epoch":epoch, "due_ms":due})
            }
            Command::Cancel { epoch, timer } => {
                self.require_epoch(epoch)?;
                let slot = self
                    .timers
                    .iter_mut()
                    .find(|slot| slot.as_ref().is_some_and(|t| t.id == timer))
                    .ok_or("unknown timer")?;
                if !rules::pending_after(slot.is_some(), true, false) {
                    *slot = None;
                }
                json!({"cancelled":timer})
            }
            Command::Recording { epoch, enabled } => {
                self.require_epoch(epoch)?;
                self.recording = enabled;
                recording = self.capture("recording_started", epoch, now)?;
                json!({"recording":enabled})
            }
            Command::Snapshot => {
                let html = self
                    .document
                    .as_ref()
                    .ok_or("no document")?
                    .serialize_html();
                if html.len() > 128 * 1024 {
                    self.close();
                    return Err("DOM exceeds 128 KiB".into());
                }
                json!({"epoch":self.epoch, "sequence":self.sequence, "html":html})
            }
            Command::Close => {
                self.close();
                json!({"closed":true})
            }
        };
        Ok(Outcome { result, recording })
    }

    /// Consume before dispatch: an admitted callback is never fired twice, even if mutation fails.
    /// O(MAX_TIMERS + serialized DOM bytes); no callback can outlive its connection/document epoch.
    pub fn fire(&mut self, now: u64) -> Result<Vec<Value>, String> {
        let mut events = Vec::new();
        for index in 0..MAX_TIMERS {
            let allowed = self.timers[index].as_ref().is_some_and(|timer| {
                rules::timer_eligible(self.open, self.epoch, timer.epoch, true, now, timer.due)
            });
            if !allowed {
                continue;
            }
            let timer = self.timers[index].take().ok_or("timer disappeared")?;
            if rules::pending_after(true, false, true) {
                return Err("consumed timer stayed pending".into());
            }
            self.target(timer.node, &timer.text)?;
            self.document
                .as_mut()
                .ok_or("no document")?
                .set_text_content(timer.node, &timer.text);
            if let Some(mut event) = self.capture("timer", timer.epoch, now)? {
                event["timer"] = json!(timer.id);
                events.push(event);
            }
        }
        Ok(events)
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn loaded() -> Session {
        let mut session = Session::new();
        session
            .command(
                Command::Load {
                    html: "<html><body><p>before</p></body></html>".into(),
                    recording: true,
                },
                0,
            )
            .unwrap();
        session
    }
    fn schedule(session: &mut Session, delay_ms: u64) -> u32 {
        session
            .command(
                Command::Schedule {
                    epoch: session.epoch,
                    node: 2,
                    text: "after".into(),
                    delay_ms,
                },
                0,
            )
            .unwrap()
            .result["timer"]
            .as_u64()
            .unwrap() as u32
    }
    #[test]
    fn timers_are_due_once_and_record_the_real_mutated_dom() {
        let mut session = loaded();
        schedule(&mut session, 10);
        assert!(session.fire(9).unwrap().is_empty());
        let events = session.fire(10).unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0]["sequence"], 2);
        assert!(events[0]["html"].as_str().unwrap().contains("after"));
        assert!(session.fire(11).unwrap().is_empty());
        let current = session.command(Command::Snapshot, 11).unwrap();
        assert_eq!(events[0]["html"], current.result["html"]);
    }
    #[test]
    fn cancellation_navigation_close_and_other_sessions_prevent_old_effects() {
        let mut session = loaded();
        let timer = schedule(&mut session, 10);
        session
            .command(Command::Cancel { epoch: 1, timer }, 1)
            .unwrap();
        assert!(session.fire(20).unwrap().is_empty());
        schedule(&mut session, 10);
        session
            .command(
                Command::Load {
                    html: "<html><body>new</body></html>".into(),
                    recording: true,
                },
                2,
            )
            .unwrap();
        assert!(
            session.next_due().is_none(),
            "navigation must release old timer slots"
        );
        assert!(session.fire(20).unwrap().is_empty());
        assert!(session
            .command(
                Command::SetText {
                    epoch: 1,
                    node: 0,
                    text: "stale".into()
                },
                3
            )
            .is_err());
        assert_eq!(loaded().sequence, 1);
        session.close();
        assert!(session.next_due().is_none());
        assert!(session.fire(30).unwrap().is_empty());
        assert!(session.command(Command::Snapshot, 30).is_err());
    }
    #[test]
    fn timer_capacity_and_epoch_exhaustion_fail_closed() {
        let mut session = loaded();
        for _ in 0..MAX_TIMERS {
            schedule(&mut session, 10);
        }
        assert!(session
            .command(
                Command::Schedule {
                    epoch: 1,
                    node: 2,
                    text: "extra".into(),
                    delay_ms: 10
                },
                0
            )
            .is_err());
        session.epoch = u32::MAX;
        assert!(session
            .command(
                Command::Load {
                    html: "<html></html>".into(),
                    recording: true
                },
                1
            )
            .is_err());
        assert!(!session.is_open());
        assert!(session.next_due().is_none());
    }
    #[test]
    fn recording_is_explicit_and_counter_exhaustion_never_wraps() {
        let mut session = loaded();
        session
            .command(
                Command::Recording {
                    epoch: 1,
                    enabled: false,
                },
                1,
            )
            .unwrap();
        assert!(session
            .command(
                Command::SetText {
                    epoch: 1,
                    node: 2,
                    text: "private".into()
                },
                2
            )
            .unwrap()
            .recording
            .is_none());
        let start = session
            .command(
                Command::Recording {
                    epoch: 1,
                    enabled: true,
                },
                3,
            )
            .unwrap();
        assert!(start.recording.unwrap()["html"]
            .as_str()
            .unwrap()
            .contains("private"));
        session.sequence = u32::MAX;
        assert!(session
            .command(
                Command::SetText {
                    epoch: 1,
                    node: 2,
                    text: "limit".into()
                },
                4
            )
            .is_err());
        assert!(!session.is_open());
    }
}
