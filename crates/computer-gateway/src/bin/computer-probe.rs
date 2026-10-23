//! A tiny X11 client used as the workload in the end-to-end tests: it draws a window, repaints it
//! when a key is pressed (so input can be seen as changed pixels), and logs every input event it
//! receives to `$HOME/events.log`. It is a test fixture, not a product.
//!
//! Usage: `computer-probe [COLOR_A_HEX] [COLOR_B_HEX]`.

use std::fs::OpenOptions;
use std::io::Write;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    ConnectionExt as _, CreateGCAux, CreateWindowAux, EventMask, InputFocus, Rectangle, WindowClass,
};
use x11rb::protocol::Event;
use x11rb::COPY_DEPTH_FROM_PARENT;

fn main() {
    // Workload stderr is discarded by the backend, so leave a trace where a test can read it.
    if let Ok(home) = std::env::var("HOME") {
        std::panic::set_hook(Box::new(move |info| {
            let _ = std::fs::write(format!("{home}/panic.txt"), info.to_string());
        }));
    }
    if let Err(e) = run() {
        if let Ok(home) = std::env::var("HOME") {
            let _ = std::fs::write(format!("{home}/error.txt"), e.to_string());
        }
        std::process::exit(1);
    }
}

fn parse_color(arg: Option<String>, default: u32) -> u32 {
    arg.and_then(|a| u32::from_str_radix(a.trim_start_matches("0x"), 16).ok())
        .unwrap_or(default)
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let color_a = parse_color(args.next(), 0x0033_6699);
    let color_b = parse_color(args.next(), 0x0099_3366);
    let home = std::env::var("HOME")?;
    let log_path = format!("{home}/events.log");
    let mut log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)?;

    let (conn, screen_num) = x11rb::connect(None)?;
    let screen = &conn.setup().roots[screen_num];
    let root = screen.root;
    let (min, max) = (conn.setup().min_keycode, conn.setup().max_keycode);
    let win = conn.generate_id()?;
    conn.create_window(
        COPY_DEPTH_FROM_PARENT,
        win,
        root,
        0,
        0,
        300,
        200,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new()
            .background_pixel(color_a)
            .override_redirect(1)
            .event_mask(
                EventMask::KEY_PRESS
                    | EventMask::KEY_RELEASE
                    | EventMask::BUTTON_PRESS
                    | EventMask::BUTTON_RELEASE
                    | EventMask::EXPOSURE,
            ),
    )?;
    let gc = conn.generate_id()?;
    conn.create_gc(gc, win, &CreateGCAux::new().foreground(0x00ff_0000))?;
    conn.map_window(win)?;
    conn.set_input_focus(InputFocus::POINTER_ROOT, win, x11rb::CURRENT_TIME)?;
    conn.flush()?;
    conn.get_input_focus()?.reply()?;
    std::fs::write(format!("{home}/ready"), b"1")?;

    let mut toggled = false;
    loop {
        match conn.wait_for_event()? {
            Event::Expose(_) => {
                conn.poly_fill_rectangle(
                    win,
                    gc,
                    &[Rectangle {
                        x: 50,
                        y: 50,
                        width: 50,
                        height: 50,
                    }],
                )?;
                conn.flush()?;
            }
            Event::KeyPress(k) | Event::KeyRelease(k) => {
                let down = k.response_type & 0x7f == 2;
                let map = conn.get_keyboard_mapping(min, max - min + 1)?.reply()?;
                let per = usize::from(map.keysyms_per_keycode);
                let row = usize::from(k.detail - min) * per;
                let shifted = u16::from(k.state) & 1 != 0;
                let col = if shifted && map.keysyms[row + 1] != 0 {
                    1
                } else {
                    0
                };
                writeln!(
                    log,
                    "key {} {} {:#x}",
                    if down { "down" } else { "up" },
                    k.detail,
                    map.keysyms[row + col]
                )?;
                log.flush()?;
                if down {
                    toggled = !toggled;
                    let c = if toggled { color_b } else { color_a };
                    conn.change_window_attributes(
                        win,
                        &x11rb::protocol::xproto::ChangeWindowAttributesAux::new()
                            .background_pixel(c),
                    )?;
                    conn.clear_area(true, win, 0, 0, 0, 0)?;
                    conn.flush()?;
                }
            }
            Event::ButtonPress(b) | Event::ButtonRelease(b) => {
                let down = b.response_type & 0x7f == 4;
                writeln!(
                    log,
                    "button {} {} {} {}",
                    if down { "down" } else { "up" },
                    b.detail,
                    b.event_x,
                    b.event_y
                )?;
                log.flush()?;
            }
            _ => {}
        }
    }
}
