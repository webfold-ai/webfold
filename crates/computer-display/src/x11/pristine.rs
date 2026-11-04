//! Is this display still exactly as it was when the server started?
//!
//! A warm pool starts desktops before any tenant exists and hands one over later. Nothing is
//! supposed to touch it in between; this is the check that says so at the moment of hand-over,
//! so a display that something did touch is destroyed instead of given to a tenant.
//!
//! "Pristine" means: no top-level window under the root (a fresh Xvfb has none, and nothing in
//! this launcher creates one), and nobody owns the PRIMARY, SECONDARY or CLIPBOARD selection (so
//! no clipboard content can carry over). One connection, three small round trips.

use crate::x11::connect::{DisplayAddr, X11Error};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _};

/// Succeeds only for a display with no client windows and no selection owner.
pub fn assert_pristine(addr: &DisplayAddr) -> Result<(), X11Error> {
    let (conn, screen) = addr.connect()?;
    let root = conn
        .setup()
        .roots
        .get(screen)
        .ok_or_else(|| X11Error::Protocol("no screen".into()))?
        .root;
    let proto = |what: &'static str| move |e: x11rb::errors::ReplyError| X11Error::from((what, e));
    let tree = conn
        .query_tree(root)
        .map_err(|e| X11Error::from(("query_tree", e)))?
        .reply()
        .map_err(proto("query_tree"))?;
    if !tree.children.is_empty() {
        return Err(X11Error::Protocol(format!(
            "the display has {} client window(s)",
            tree.children.len()
        )));
    }
    let clipboard = conn
        .intern_atom(true, b"CLIPBOARD")
        .map_err(|e| X11Error::from(("intern_atom", e)))?
        .reply()
        .map_err(proto("intern_atom"))?
        .atom;
    let mut cookies = Vec::new();
    for atom in [
        u32::from(AtomEnum::PRIMARY),
        u32::from(AtomEnum::SECONDARY),
        clipboard,
    ] {
        if atom == 0 {
            continue; // the atom does not exist, so nobody can own it
        }
        cookies.push(
            conn.get_selection_owner(atom)
                .map_err(|e| X11Error::from(("get_selection_owner", e)))?,
        );
    }
    for c in cookies {
        let owner = c.reply().map_err(proto("get_selection_owner"))?.owner;
        if owner != x11rb::NONE {
            return Err(X11Error::Protocol("a selection has an owner".into()));
        }
    }
    Ok(())
}
