//! A strict fake scrcpy server.
//!
//! It listens where a real one would: on the device's abstract socket `scrcpy_<scid>`, reached
//! through the (fake) adb transport. The first connection gets the dummy byte and the device name
//! (and, in video mode, the codec meta); in video mode the second connection is the control socket.
//! Control messages are decoded **strictly** and logged; anything the decoder refuses is recorded as
//! a violation. A `RESET_VIDEO` is answered with a fresh config and key packet on the video socket,
//! as the real server does.

use crate::adb::fake::SimpleAndroid;
use crate::scrcpy::control::Message;
use crate::scrcpy::video::{encode_handshake, encode_packet, Packet, StreamInfo, CODEC_H264};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};

/// A fake scrcpy server. Cheap to clone; clones are the same server.
#[derive(Clone)]
pub struct FakeScrcpy {
    inner: Arc<Inner>,
}

struct Inner {
    info: StreamInfo,
    video: bool,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    connections: u32,
    control: Vec<Message>,
    violations: Vec<String>,
    video_stream: Option<TcpStream>,
    resets_answered: u32,
}

fn lock(m: &Mutex<State>) -> std::sync::MutexGuard<'_, State> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl FakeScrcpy {
    /// A server for a device called `name`, with `width`x`height` video if `video`.
    pub fn new(name: &str, width: u32, height: u32, video: bool) -> Self {
        Self {
            inner: Arc::new(Inner {
                info: StreamInfo {
                    device_name: name.into(),
                    codec: CODEC_H264,
                    width,
                    height,
                },
                video,
                state: Mutex::new(State::default()),
            }),
        }
    }

    /// Registers the server on `dev` under `scrcpy_<scid>`.
    pub fn install(&self, dev: &SimpleAndroid, scid: u32) {
        let me = self.clone();
        dev.on_socket(&format!("scrcpy_{scid:08x}"), move |s| me.accept(s));
    }

    /// Registers the server under every `scrcpy_*` socket, for a driver that picks its own id.
    pub fn install_any(&self, dev: &SimpleAndroid) {
        let me = self.clone();
        dev.on_socket("scrcpy_*", move |s| me.accept(s));
    }

    /// Control messages received, in order.
    pub fn control_log(&self) -> Vec<Message> {
        lock(&self.inner.state).control.clone()
    }

    /// Protocol violations seen (must stay empty).
    pub fn violations(&self) -> Vec<String> {
        lock(&self.inner.state).violations.clone()
    }

    /// How many `RESET_VIDEO` messages were answered with a fresh key frame.
    pub fn resets_answered(&self) -> u32 {
        lock(&self.inner.state).resets_answered
    }

    /// Sends a packet on the video socket. False when there is none.
    pub fn push_packet(&self, p: &Packet) -> bool {
        let mut st = lock(&self.inner.state);
        match st.video_stream.as_mut() {
            Some(s) => s.write_all(&encode_packet(p)).is_ok(),
            None => false,
        }
    }

    fn accept(&self, mut s: TcpStream) {
        let index = {
            let mut st = lock(&self.inner.state);
            st.connections += 1;
            st.connections
        };
        let info = &self.inner.info;
        let video_socket = self.inner.video && index == 1;
        let first = index == 1;
        if first {
            let mut head = vec![0u8];
            let mut name = [0u8; 64];
            let n = info.device_name.len().min(63);
            name[..n].copy_from_slice(&info.device_name.as_bytes()[..n]);
            head.extend_from_slice(&name);
            if video_socket {
                head = encode_handshake(info);
            }
            if s.write_all(&head).is_err() {
                return;
            }
        }
        if video_socket {
            if let Ok(clone) = s.try_clone() {
                lock(&self.inner.state).video_stream = Some(clone);
            }
            // Config, then a key frame, like a real encoder start.
            let _ = s.write_all(&encode_packet(&Packet {
                pts_us: 0,
                config: true,
                key: false,
                data: vec![0, 0, 0, 1, 0x67, 1],
            }));
            let _ = s.write_all(&encode_packet(&Packet {
                pts_us: 1,
                config: false,
                key: true,
                data: vec![0, 0, 0, 1, 0x65, 2],
            }));
            // The video socket is server-to-client; hold it open until the peer goes away.
            let mut sink = [0u8; 64];
            while matches!(s.read(&mut sink), Ok(n) if n > 0) {}
            return;
        }
        // The control socket: decode strictly.
        let mut buf: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            match s.read(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(n) => buf.extend_from_slice(&chunk[..n]),
            }
            loop {
                match Message::decode(&buf) {
                    Ok(None) => break,
                    Ok(Some((m, used))) => {
                        buf.drain(..used);
                        let reset = m == Message::ResetVideo;
                        lock(&self.inner.state).control.push(m);
                        if reset {
                            self.answer_reset();
                        }
                    }
                    Err(e) => {
                        lock(&self.inner.state).violations.push(e.to_string());
                        return;
                    }
                }
            }
        }
    }

    fn answer_reset(&self) {
        let mut st = lock(&self.inner.state);
        if let Some(v) = st.video_stream.as_mut() {
            let ok = v
                .write_all(&encode_packet(&Packet {
                    pts_us: 2,
                    config: true,
                    key: false,
                    data: vec![0, 0, 0, 1, 0x67, 1],
                }))
                .and_then(|()| {
                    v.write_all(&encode_packet(&Packet {
                        pts_us: 3,
                        config: false,
                        key: true,
                        data: vec![0, 0, 0, 1, 0x65, 3],
                    }))
                })
                .is_ok();
            if ok {
                st.resets_answered += 1;
            }
        }
    }
}
