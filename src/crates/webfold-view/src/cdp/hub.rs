//! A connection's messages, kept off the task that runs page script.
//!
//! The socket is read and written by a thread of its own; the connection's loop and — while a page is paused in the
//! debugger — the interpreter itself take messages from the `incoming` channel and put answers on `out`. That is what
//! lets the interpreter stop in the middle of a script and still hear `Debugger.resume` from the client.

use serde_json::Value;
use std::collections::VecDeque;
use std::sync::Mutex as StdMutex;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::sync::Mutex;
use tokio_tungstenite::tungstenite::Message;

pub(crate) struct Hub {
    incoming: Mutex<UnboundedReceiver<Message>>,
    /// Messages a paused page set aside for the loop to handle once it runs again.
    backlog: StdMutex<VecDeque<Message>>,
    out: UnboundedSender<Message>,
}

/// What a paused page hears.
pub(crate) enum Heard {
    Message(String),
    Nothing,
    Closed,
}

impl Hub {
    pub(super) fn new(incoming: UnboundedReceiver<Message>, out: UnboundedSender<Message>) -> Self {
        Hub {
            incoming: Mutex::new(incoming),
            backlog: StdMutex::new(VecDeque::new()),
            out,
        }
    }

    /// The next message from the client (`None` once the connection is gone).
    pub(super) async fn recv(&self) -> Option<Message> {
        if let Some(m) = self.backlog.lock().ok().and_then(|mut b| b.pop_front()) {
            return Some(m);
        }
        self.incoming.lock().await.recv().await
    }

    pub(super) fn send_message(&self, m: Message) {
        let _ = self.out.send(m);
    }

    pub(crate) fn send(&self, v: &Value) {
        if let Ok(text) = serde_json::to_string(v) {
            super::trace('>', &text);
            let _ = self.out.send(Message::Text(text.into()));
        }
    }

    /// Without waiting: the next text message, if one has arrived.
    pub(crate) fn hear(&self) -> Heard {
        let Ok(mut incoming) = self.incoming.try_lock() else {
            return Heard::Nothing;
        };
        loop {
            match incoming.try_recv() {
                Ok(Message::Text(t)) => {
                    super::trace('<', &t);
                    return Heard::Message(t.to_string());
                }
                Ok(Message::Binary(b)) => {
                    if let Ok(s) = String::from_utf8(b.to_vec()) {
                        return Heard::Message(s);
                    }
                }
                Ok(Message::Close(_)) => return Heard::Closed,
                Ok(_) => {}
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) => return Heard::Nothing,
                Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => return Heard::Closed,
            }
        }
    }

    /// Set a message aside for the loop.
    pub(crate) fn requeue(&self, text: String) {
        if let Ok(mut b) = self.backlog.lock() {
            b.push_back(Message::Text(text.into()));
        }
    }
}

/// Take over `stream`: handshake, then pump frames both ways on a thread of its own. `None` when the handshake fails.
pub(super) async fn start(stream: tokio::net::TcpStream) -> Option<std::sync::Arc<Hub>> {
    use futures_util::{SinkExt, StreamExt};
    let std_stream = stream.into_std().ok()?;
    std_stream.set_nonblocking(true).ok()?;
    let (in_tx, in_rx) = tokio::sync::mpsc::unbounded_channel::<Message>();
    let (out_tx, mut out_rx) = tokio::sync::mpsc::unbounded_channel::<Message>();
    let (ready_tx, ready_rx) = tokio::sync::oneshot::channel::<bool>();
    std::thread::Builder::new()
        .name("cdp-io".into())
        .spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                let _ = ready_tx.send(false);
                return;
            };
            rt.block_on(async move {
                let Ok(stream) = tokio::net::TcpStream::from_std(std_stream) else {
                    let _ = ready_tx.send(false);
                    return;
                };
                let ws = match tokio_tungstenite::accept_async(stream).await {
                    Ok(ws) => ws,
                    Err(e) => {
                        eprintln!("cdp ws accept: {e}");
                        let _ = ready_tx.send(false);
                        return;
                    }
                };
                let _ = ready_tx.send(true);
                let (mut sink, mut source) = ws.split();
                loop {
                    tokio::select! {
                        frame = source.next() => match frame {
                            Some(Ok(m)) => { if in_tx.send(m).is_err() { return; } }
                            Some(Err(e)) => { eprintln!("cdp recv: {e}"); return; }
                            None => return,
                        },
                        out = out_rx.recv() => match out {
                            Some(m) => {
                                let closing = matches!(m, Message::Close(_));
                                if sink.send(m).await.is_err() || closing { return; }
                            }
                            None => { let _ = sink.close().await; return; }
                        },
                    }
                }
            });
        })
        .ok()?;
    if ready_rx.await.ok()? {
        Some(std::sync::Arc::new(Hub::new(in_rx, out_tx)))
    } else {
        None
    }
}
