#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! `assert_pristine` against a real Xvfb: a fresh display passes; a client window or a selection
//! owner makes it fail; removing them makes it pass again.

use computer_display::x11::{assert_pristine, XvfbOptions, XvfbServer};
use std::os::unix::fs::DirBuilderExt;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, CreateWindowAux, WindowClass};
use x11rb::COPY_DEPTH_FROM_PARENT;

fn server() -> (XvfbServer, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("cx11-pristine-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
    let mut o = XvfbOptions::new(dir.clone());
    o.width = 320;
    o.height = 200;
    (XvfbServer::start(o).unwrap(), dir)
}

#[test]
fn a_fresh_display_is_pristine_and_a_touched_one_is_not() {
    let (xvfb, dir) = server();
    assert_pristine(xvfb.addr()).expect("a fresh Xvfb is pristine");

    let (conn, screen) = xvfb.addr().connect().unwrap();
    let root = conn.setup().roots[screen].root;
    let win = conn.generate_id().unwrap();
    conn.create_window(
        COPY_DEPTH_FROM_PARENT,
        win,
        root,
        0,
        0,
        10,
        10,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new(),
    )
    .unwrap();
    conn.get_input_focus().unwrap().reply().unwrap();
    let e = assert_pristine(xvfb.addr()).unwrap_err().to_string();
    assert!(e.contains("client window"), "{e}");

    conn.destroy_window(win).unwrap();
    conn.get_input_focus().unwrap().reply().unwrap();
    assert_pristine(xvfb.addr()).expect("clean again once the window is gone");

    // A selection owner (a clipboard someone left behind) fails it even with no window of its
    // own: the root window can own a selection.
    conn.set_selection_owner(root, AtomEnum::PRIMARY.into(), x11rb::CURRENT_TIME)
        .unwrap();
    conn.get_input_focus().unwrap().reply().unwrap();
    let e = assert_pristine(xvfb.addr()).unwrap_err().to_string();
    assert!(e.contains("selection"), "{e}");
    conn.set_selection_owner(x11rb::NONE, AtomEnum::PRIMARY.into(), x11rb::CURRENT_TIME)
        .unwrap();
    conn.get_input_focus().unwrap().reply().unwrap();
    assert_pristine(xvfb.addr()).expect("clean again once the owner is released");
    drop(conn);
    drop(xvfb);
    let _ = std::fs::remove_dir_all(dir);
}
