//! Keys.
//!
//! The navigation-key table follows the button map of tapflow's `AndroidTouchHelper.ts`
//! (`BUTTON_KEY_MAP`; MIT, Copyright (c) 2026 tapflow contributors, commit b701b84; see
//! `docs/third-party/tapflow-MIT.txt`): `home`, `back`, `recent_apps`, `power`, `lock` (an alias of
//! power), `volume_up`, `volume_down`, with the same Android key codes. The RFB keysym side
//! (which X11 keysym the viewer sends for them) is ours.
//!
//! Free text never becomes a key code and never becomes a shell string: a printable keysym is
//! carried as text ([`KeyAction::Text`]) and injected through the control channel's text message.

/// A navigation key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum NavKey {
    /// `KEYCODE_HOME`.
    Home,
    /// `KEYCODE_BACK`.
    Back,
    /// `KEYCODE_APP_SWITCH`.
    RecentApps,
    /// `KEYCODE_POWER`.
    Power,
    /// `KEYCODE_VOLUME_UP`.
    VolumeUp,
    /// `KEYCODE_VOLUME_DOWN`.
    VolumeDown,
}

impl NavKey {
    /// All navigation keys.
    pub const ALL: [NavKey; 6] = [
        NavKey::Home,
        NavKey::Back,
        NavKey::RecentApps,
        NavKey::Power,
        NavKey::VolumeUp,
        NavKey::VolumeDown,
    ];

    /// The Android key code.
    pub fn keycode(self) -> i32 {
        match self {
            NavKey::Home => 3,
            NavKey::Back => 4,
            NavKey::VolumeUp => 24,
            NavKey::VolumeDown => 25,
            NavKey::Power => 26,
            NavKey::RecentApps => 187,
        }
    }

    /// The button name used on the wire and in tools.
    pub fn name(self) -> &'static str {
        match self {
            NavKey::Home => "home",
            NavKey::Back => "back",
            NavKey::RecentApps => "recent_apps",
            NavKey::Power => "power",
            NavKey::VolumeUp => "volume_up",
            NavKey::VolumeDown => "volume_down",
        }
    }

    /// Parses a button name (`lock` is an alias of `power`). Unknown names are `None`, which a
    /// caller reports as unsupported, never as success.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "home" => Some(NavKey::Home),
            "back" => Some(NavKey::Back),
            "recent_apps" => Some(NavKey::RecentApps),
            "power" | "lock" => Some(NavKey::Power),
            "volume_up" => Some(NavKey::VolumeUp),
            "volume_down" => Some(NavKey::VolumeDown),
            _ => None,
        }
    }
}

/// What an RFB key press means on the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAction {
    /// A navigation key.
    Nav(NavKey),
    /// An editing or cursor key, as a raw Android key code.
    Keycode(i32),
    /// A printable character, injected as text.
    Text(char),
}

/// Keysyms the viewer wrapper sends for the Android navigation buttons. These are the XF86 vendor
/// keysyms for Home page, Back, Launch B (used as "app switch"), power off and the two volume
/// keys. `Escape` also means Back.
pub mod keysym {
    /// `XF86HomePage`.
    pub const HOME: u32 = 0x1008_FF18;
    /// `XF86Back`.
    pub const BACK: u32 = 0x1008_FF26;
    /// `XF86LaunchB`, used as app switch.
    pub const APP_SWITCH: u32 = 0x1008_FF4B;
    /// `XF86PowerOff`.
    pub const POWER: u32 = 0x1008_FF2A;
    /// `XF86AudioRaiseVolume`.
    pub const VOLUME_UP: u32 = 0x1008_FF13;
    /// `XF86AudioLowerVolume`.
    pub const VOLUME_DOWN: u32 = 0x1008_FF11;
    /// `Escape`.
    pub const ESCAPE: u32 = 0xFF1B;
}

/// Maps an RFB (X11) keysym to what it does on the device, or `None` for a key with no meaning
/// there (modifiers, function keys, dead keys, control characters).
pub fn keysym_action(sym: u32) -> Option<KeyAction> {
    use KeyAction::{Keycode, Nav, Text};
    Some(match sym {
        keysym::HOME => Nav(NavKey::Home),
        keysym::BACK | keysym::ESCAPE => Nav(NavKey::Back),
        keysym::APP_SWITCH => Nav(NavKey::RecentApps),
        keysym::POWER => Nav(NavKey::Power),
        keysym::VOLUME_UP => Nav(NavKey::VolumeUp),
        keysym::VOLUME_DOWN => Nav(NavKey::VolumeDown),
        0xFF0D | 0xFF8D => Keycode(66), // Return, KP_Enter -> ENTER
        0xFF08 => Keycode(67),          // BackSpace -> DEL
        0xFF09 => Keycode(61),          // Tab -> TAB
        0xFFFF => Keycode(112),         // Delete -> FORWARD_DEL
        0xFF50 => Keycode(122),         // Home -> MOVE_HOME
        0xFF57 => Keycode(123),         // End -> MOVE_END
        0xFF51 => Keycode(21),          // Left -> DPAD_LEFT
        0xFF52 => Keycode(19),          // Up -> DPAD_UP
        0xFF53 => Keycode(22),          // Right -> DPAD_RIGHT
        0xFF54 => Keycode(20),          // Down -> DPAD_DOWN
        0xFF55 => Keycode(92),          // Page_Up -> PAGE_UP
        0xFF56 => Keycode(93),          // Page_Down -> PAGE_DOWN
        0x20..=0x7E | 0xA0..=0xFF => Text(char::from_u32(sym)?),
        0x0100_0100..=0x0110_FFFF => {
            let c = char::from_u32(sym - 0x0100_0000)?;
            if c.is_control() {
                return None;
            }
            Text(c)
        }
        _ => return None,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn nav_keys_match_the_pinned_android_codes() {
        let table = [
            ("home", 3),
            ("back", 4),
            ("recent_apps", 187),
            ("power", 26),
            ("lock", 26),
            ("volume_up", 24),
            ("volume_down", 25),
        ];
        for (name, code) in table {
            assert_eq!(NavKey::parse(name).unwrap().keycode(), code, "{name}");
        }
        for k in NavKey::ALL {
            assert_eq!(NavKey::parse(k.name()), Some(k));
        }
    }

    #[test]
    fn unknown_buttons_are_not_a_key() {
        for n in [
            "",
            "Home",
            "__proto__",
            "toString",
            "menu",
            "home ",
            "KEYCODE_HOME",
        ] {
            assert_eq!(NavKey::parse(n), None, "{n:?}");
        }
    }

    #[test]
    fn keysyms_map_to_navigation_editing_and_text() {
        assert_eq!(
            keysym_action(keysym::HOME),
            Some(KeyAction::Nav(NavKey::Home))
        );
        assert_eq!(
            keysym_action(keysym::ESCAPE),
            Some(KeyAction::Nav(NavKey::Back))
        );
        assert_eq!(keysym_action(0xFF0D), Some(KeyAction::Keycode(66)));
        assert_eq!(keysym_action(u32::from(b'a')), Some(KeyAction::Text('a')));
        assert_eq!(keysym_action(0xE9), Some(KeyAction::Text('\u{e9}')));
        assert_eq!(
            keysym_action(0x0100_20AC),
            Some(KeyAction::Text('\u{20ac}'))
        );
    }

    #[test]
    fn keys_with_no_meaning_on_a_phone_are_dropped() {
        for sym in [
            0xFFE1u32,
            0xFFE3,
            0xFFBE,
            0xFE50,
            0x00,
            0x1F,
            0x7F,
            0x0100_0000 + 0x0A,
            0x0200_0000,
            0xFFFF_FFFF,
        ] {
            assert_eq!(keysym_action(sym), None, "{sym:#x}");
        }
    }

    #[test]
    fn text_is_never_a_shell_string() {
        // Shell metacharacters are carried as ordinary text; the injector sends bytes on the
        // control channel and nothing ever interprets them.
        for c in ";|&$`'\"\\<>(){}*?!\n".chars().filter(|c| !c.is_control()) {
            assert_eq!(keysym_action(c as u32), Some(KeyAction::Text(c)));
        }
    }
}
