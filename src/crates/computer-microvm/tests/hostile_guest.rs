#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! The host's side of the link against a guest that lies, stalls, floods and truncates.

use computer_display::{Damage, FrameSource, InputSink, Rect};
use computer_microvm::host::link::{Connector, GuestLink};
use computer_microvm::host::LinkError;
use computer_microvm::proto::*;
use computer_microvm::stream::Duplex;
use std::io::Write;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const KEY: [u8; KEY_LEN] = [42; KEY_LEN];

/// Hands out pre-made stream ends, one per connection, each driven by a scripted "guest".
struct Script {
    ends: Mutex<Vec<UnixStream>>,
}

impl Connector for Script {
    fn connect(&self, _port: u32, _t: Duration) -> std::io::Result<Box<dyn Duplex>> {
        match self.ends.lock().unwrap().pop() {
            Some(s) => Ok(Box::new(s)),
            None => Err(std::io::Error::new(
                std::io::ErrorKind::ConnectionRefused,
                "no more",
            )),
        }
    }
    fn describe(&self) -> String {
        "script".into()
    }
}

type GuestFn = Box<dyn FnOnce(UnixStream) + Send>;

fn link_with(guests: Vec<GuestFn>, required: u32) -> (GuestLink, Vec<std::thread::JoinHandle<()>>) {
    let mut ends = Vec::new();
    let mut handles = Vec::new();
    for g in guests.into_iter().rev() {
        let (host, guest) = UnixStream::pair().unwrap();
        ends.push(host);
        handles.push(std::thread::spawn(move || g(guest)));
    }
    let link = GuestLink::new(
        Arc::new(Script {
            ends: Mutex::new(ends),
        }),
        KEY,
        10240,
        required,
        Duration::from_secs(1),
        Duration::from_millis(600),
    );
    (link, handles)
}

/// An honest handshake (so the test can then misbehave).
fn honest(s: &mut UnixStream, caps: u32) -> Role {
    let Msg::Hello {
        role, nonce: nh, ..
    } = read_msg(s).unwrap()
    else {
        panic!()
    };
    let ng = [8u8; NONCE_LEN];
    write_msg(
        s,
        &Msg::HelloAck {
            version: VERSION,
            caps: Caps(caps),
            nonce: ng,
            mac: guest_mac(&KEY, role, &nh, &ng),
            width: 640,
            height: 480,
        },
    )
    .unwrap();
    let Msg::Auth { mac } = read_msg(s).unwrap() else {
        panic!()
    };
    assert!(
        macs_equal(&mac, &host_mac(&KEY, role, &nh, &ng)),
        "the host proves the key too"
    );
    write_msg(s, &Msg::AuthOk).unwrap();
    role
}

const GOOD: u32 = Caps::DISPLAY | Caps::INPUT | Caps::EXEC | Caps::NO_NETWORK;

#[test]
fn a_guest_with_the_wrong_key_is_untrusted_and_receives_no_mac() {
    let (link, h) = link_with(
        vec![Box::new(|mut s| {
            let Msg::Hello {
                role, nonce: nh, ..
            } = read_msg(&mut s).unwrap()
            else {
                panic!()
            };
            let ng = [1u8; NONCE_LEN];
            write_msg(
                &mut s,
                &Msg::HelloAck {
                    version: VERSION,
                    caps: Caps(GOOD),
                    nonce: ng,
                    mac: guest_mac(&[0; KEY_LEN], role, &nh, &ng),
                    width: 640,
                    height: 480,
                },
            )
            .unwrap();
            // The host must hang up without sending Auth.
            assert!(matches!(
                read_msg(&mut s),
                Err(ProtoError::Closed | ProtoError::Io(_))
            ));
        })],
        GOOD,
    );
    assert!(matches!(
        link.open(Role::Frames),
        Err(LinkError::Untrusted(_))
    ));
    h.into_iter().for_each(|j| j.join().unwrap());
}

#[test]
fn a_guest_missing_capabilities_or_speaking_another_version_is_refused() {
    let (link, h) = link_with(
        vec![
            Box::new(|mut s| {
                let Msg::Hello {
                    role, nonce: nh, ..
                } = read_msg(&mut s).unwrap()
                else {
                    panic!()
                };
                let ng = [1u8; NONCE_LEN];
                write_msg(
                    &mut s,
                    &Msg::HelloAck {
                        version: VERSION,
                        caps: Caps(Caps::DISPLAY),
                        nonce: ng,
                        mac: guest_mac(&KEY, role, &nh, &ng),
                        width: 640,
                        height: 480,
                    },
                )
                .unwrap();
                let _ = read_msg(&mut s);
            }),
            Box::new(|mut s| {
                let Msg::Hello {
                    role, nonce: nh, ..
                } = read_msg(&mut s).unwrap()
                else {
                    panic!()
                };
                let ng = [1u8; NONCE_LEN];
                write_msg(
                    &mut s,
                    &Msg::HelloAck {
                        version: 9,
                        caps: Caps(GOOD),
                        nonce: ng,
                        mac: guest_mac(&KEY, role, &nh, &ng),
                        width: 640,
                        height: 480,
                    },
                )
                .unwrap();
                let _ = read_msg(&mut s);
            }),
        ],
        GOOD,
    );
    match link.open(Role::Control) {
        Err(LinkError::MissingCaps(m)) => assert_eq!(m, GOOD & !Caps::DISPLAY),
        other => panic!("{:?}", other.err()),
    }
    assert!(matches!(
        link.open(Role::Control),
        Err(LinkError::Untrusted(_))
    ));
    h.into_iter().for_each(|j| j.join().unwrap());
}

#[test]
fn the_guests_error_text_is_shown_escaped_and_short() {
    let (link, _h) = link_with(
        vec![Box::new(|mut s| {
            let _ = read_msg(&mut s);
            write_msg(
                &mut s,
                &Msg::Error {
                    code: ErrorCode::Auth,
                    message: "\u{1b}[31mred\nline".into(),
                },
            )
            .unwrap();
        })],
        GOOD,
    );
    let e = link.open(Role::Control).err().unwrap();
    let shown = e.to_string();
    assert!(
        !shown.contains('\u{1b}') && !shown.contains('\n'),
        "{shown:?}"
    );
}

fn frames_guest(f: impl FnOnce(&mut UnixStream) + Send + 'static) -> GuestFn {
    Box::new(move |mut s| {
        honest(&mut s, GOOD);
        f(&mut s);
    })
}

#[test]
fn pixels_for_the_wrong_rectangle_or_of_the_wrong_length_are_rejected() {
    let (link, _h) = link_with(
        vec![
            frames_guest(|s| {
                let Msg::Grab(r) = read_msg(s).unwrap() else {
                    panic!()
                };
                let wrong = Rect { x: r.x + 1, ..r };
                write_msg(
                    s,
                    &Msg::Pixels {
                        rect: wrong,
                        data: vec![0; r.area() * 4],
                    },
                )
                .unwrap();
            }),
            frames_guest(|s| {
                let Msg::Grab(r) = read_msg(s).unwrap() else {
                    panic!()
                };
                write_msg(
                    s,
                    &Msg::Pixels {
                        rect: r,
                        data: vec![0; r.area() * 4 - 4],
                    },
                )
                .unwrap();
            }),
            frames_guest(|s| {
                let _ = read_msg(s).unwrap();
                write_msg(s, &Msg::Status).unwrap(); // not pixels at all
            }),
        ],
        GOOD,
    );
    for _ in 0..3 {
        let mut f = link.frame_source().unwrap();
        assert!(f
            .grab(Rect {
                x: 0,
                y: 0,
                w: 8,
                h: 8
            })
            .is_err());
    }
}

#[test]
fn a_grab_outside_the_screen_never_reaches_the_guest() {
    let (link, _h) = link_with(
        vec![frames_guest(|s| {
            assert!(read_msg(s).is_err(), "nothing was sent")
        })],
        GOOD,
    );
    let mut f = link.frame_source().unwrap();
    for bad in [
        Rect {
            x: 600,
            y: 0,
            w: 100,
            h: 10,
        },
        Rect::default(),
        Rect {
            x: 0,
            y: 0,
            w: 641,
            h: 1,
        },
    ] {
        assert!(f.grab(bad).is_err());
    }
    drop(f);
}

#[test]
fn a_large_grab_is_split_into_bands_that_fit_one_message() {
    let (link, h) = link_with(
        vec![frames_guest(|s| {
            let mut bands = 0;
            while let Ok(Msg::Grab(r)) = read_msg(s) {
                assert!(r.area() * 4 <= MAX_PIXEL_BYTES);
                assert_eq!(r.w, 640);
                bands += 1;
                let mut data = vec![0u8; r.area() * 4];
                for (i, px) in data.chunks_mut(4).enumerate() {
                    px[0] = ((u32::from(r.y) * 640 + i as u32) % 251) as u8;
                }
                write_msg(s, &Msg::Pixels { rect: r, data }).unwrap();
                if u32::from(r.y) + u32::from(r.h) == 480 {
                    break;
                }
            }
            assert!(bands >= 2, "{bands} bands");
        })],
        GOOD,
    );
    let mut f = link.frame_source().unwrap();
    let all = f.grab(Rect::full(640, 480)).unwrap();
    assert_eq!(all.len(), 640 * 480 * 4);
    for (i, px) in all.chunks(4).enumerate() {
        assert_eq!(
            px[0],
            (i as u32 % 251) as u8,
            "pixel {i} is in the right place after reassembly"
        );
    }
    drop(f);
    h.into_iter().for_each(|j| j.join().unwrap());
}

#[test]
fn a_damage_list_is_clamped_to_the_screen() {
    let (link, _h) = link_with(
        vec![frames_guest(|s| {
            let _ = read_msg(s).unwrap();
            write_msg(
                s,
                &Msg::DamageReply(Damage::Rects(vec![
                    Rect {
                        x: 600,
                        y: 400,
                        w: 500,
                        h: 500,
                    },
                    Rect {
                        x: 700,
                        y: 700,
                        w: 5,
                        h: 5,
                    },
                    Rect::full(10, 10),
                ])),
            )
            .unwrap();
        })],
        GOOD,
    );
    let mut f = link.frame_source().unwrap();
    match f.damage().unwrap() {
        Damage::Rects(rs) => assert_eq!(
            rs,
            vec![
                Rect {
                    x: 600,
                    y: 400,
                    w: 40,
                    h: 80
                },
                Rect::full(10, 10)
            ]
        ),
        d => panic!("{d:?}"),
    }
}

#[test]
fn a_guest_that_stalls_cannot_hold_the_host_beyond_the_deadline() {
    let (link, _h) = link_with(
        vec![frames_guest(|s| {
            let _ = read_msg(s);
            std::thread::sleep(Duration::from_secs(3));
        })],
        GOOD,
    );
    let mut f = link.frame_source().unwrap();
    let t = Instant::now();
    assert!(f.grab(Rect::full(8, 8)).is_err());
    assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
}

#[test]
fn an_oversized_frame_a_truncated_frame_and_endless_garbage_are_all_errors() {
    let (link, _h) = link_with(
        vec![
            frames_guest(|s| {
                let _ = read_msg(s).unwrap();
                s.write_all(&((MAX_FRAME as u32) + 1).to_be_bytes())
                    .unwrap();
            }),
            frames_guest(|s| {
                let _ = read_msg(s).unwrap();
                s.write_all(&1000u32.to_be_bytes()).unwrap();
                s.write_all(&[23, 0, 0]).unwrap(); // then hang up mid-frame
            }),
            frames_guest(|s| {
                let _ = read_msg(s).unwrap();
                for _ in 0..200 {
                    if s.write_all(&[0xde; 4096]).is_err() {
                        break;
                    }
                }
            }),
        ],
        GOOD,
    );
    for _ in 0..3 {
        let mut f = link.frame_source().unwrap();
        let t = Instant::now();
        assert!(f.grab(Rect::full(8, 8)).is_err());
        assert!(t.elapsed() < Duration::from_secs(2));
    }
}

#[test]
fn input_goes_out_without_waiting_and_a_dead_guest_is_a_fatal_sink_error() {
    let (link, h) = link_with(
        vec![Box::new(|mut s| {
            honest(&mut s, GOOD);
            let mut seen = Vec::new();
            while let Ok(m) = read_msg(&mut s) {
                seen.push(m);
                if seen.len() == 3 {
                    break;
                }
            }
            assert_eq!(
                seen,
                vec![
                    Msg::Key {
                        down: true,
                        keysym: 0x61
                    },
                    Msg::Pointer {
                        buttons: 1,
                        x: 5,
                        y: 6
                    },
                    Msg::ReleaseAll
                ]
            );
        })],
        GOOD,
    );
    let mut i = link.input_sink().unwrap();
    i.key(true, 0x61).unwrap();
    i.pointer(1, 5, 6).unwrap();
    i.release_all();
    h.into_iter().for_each(|j| j.join().unwrap());
    // The guest is gone: writes eventually fail, and fail as Fatal rather than hang.
    let t = Instant::now();
    let mut failed = false;
    for _ in 0..10_000 {
        if matches!(i.key(true, 1), Err(computer_display::SinkError::Fatal(_))) {
            failed = true;
            break;
        }
    }
    assert!(failed && t.elapsed() < Duration::from_secs(3));
}

#[test]
fn an_unreachable_guest_is_a_connect_error_and_wait_ready_gives_up() {
    let (link, _h) = link_with(vec![], GOOD);
    assert!(matches!(
        link.open(Role::Heartbeat),
        Err(LinkError::Connect(_))
    ));
    let t = Instant::now();
    let r = link.wait_ready(
        Role::Heartbeat,
        Instant::now() + Duration::from_millis(300),
        &mut || Ok(()),
    );
    assert!(r.is_err());
    assert!(t.elapsed() < Duration::from_secs(2));
    // And it stops at once when the VMM is reported dead.
    let r = link.wait_ready(
        Role::Heartbeat,
        Instant::now() + Duration::from_secs(30),
        &mut || {
            Err(computer_microvm::host::MicroVmError::VmmExited(
                "gone".into(),
            ))
        },
    );
    assert!(matches!(
        r,
        Err(computer_microvm::host::MicroVmError::VmmExited(_))
    ));
}
