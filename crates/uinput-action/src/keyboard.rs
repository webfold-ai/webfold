use crate::error::{Error, Result};
use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, EventType, InputEvent, KeyCode};

/// `(keycode, needs_shift)` for one `char` — real Linux scancodes (input-event-codes.h),
/// verified against the `evdev` crate's own `KeyCode` constants, not guessed: US-QWERTY
/// layout keycodes are NOT alphabetically sequential (they follow physical key position —
/// `KEY_A = 30`, `KEY_Z = 44`), so this table can't be computed from `char` arithmetic the
/// way a naive `'a' + (c - 'a')` might tempt. Deliberately not exhaustive Unicode — anything
/// outside US-QWERTY ASCII returns [`Error::UnmappedChar`] rather than silently dropping or
/// mis-typing the character.
fn key_for_char(c: char) -> Option<(KeyCode, bool)> {
    let lower = c.to_ascii_lowercase();
    let letter = match lower {
        'a' => KeyCode::KEY_A,
        'b' => KeyCode::KEY_B,
        'c' => KeyCode::KEY_C,
        'd' => KeyCode::KEY_D,
        'e' => KeyCode::KEY_E,
        'f' => KeyCode::KEY_F,
        'g' => KeyCode::KEY_G,
        'h' => KeyCode::KEY_H,
        'i' => KeyCode::KEY_I,
        'j' => KeyCode::KEY_J,
        'k' => KeyCode::KEY_K,
        'l' => KeyCode::KEY_L,
        'm' => KeyCode::KEY_M,
        'n' => KeyCode::KEY_N,
        'o' => KeyCode::KEY_O,
        'p' => KeyCode::KEY_P,
        'q' => KeyCode::KEY_Q,
        'r' => KeyCode::KEY_R,
        's' => KeyCode::KEY_S,
        't' => KeyCode::KEY_T,
        'u' => KeyCode::KEY_U,
        'v' => KeyCode::KEY_V,
        'w' => KeyCode::KEY_W,
        'x' => KeyCode::KEY_X,
        'y' => KeyCode::KEY_Y,
        'z' => KeyCode::KEY_Z,
        _ => return key_for_non_letter(c),
    };
    Some((letter, c.is_ascii_uppercase()))
}

/// Digits, space, and the small set of punctuation that doesn't need a shift-mapped
/// alternate (the shifted symbols above the number row — `!@#$...` — aren't wired; typing
/// those returns [`Error::UnmappedChar`] rather than guessing a layout-specific mapping).
fn key_for_non_letter(c: char) -> Option<(KeyCode, bool)> {
    let key = match c {
        '0' => KeyCode::KEY_0,
        '1' => KeyCode::KEY_1,
        '2' => KeyCode::KEY_2,
        '3' => KeyCode::KEY_3,
        '4' => KeyCode::KEY_4,
        '5' => KeyCode::KEY_5,
        '6' => KeyCode::KEY_6,
        '7' => KeyCode::KEY_7,
        '8' => KeyCode::KEY_8,
        '9' => KeyCode::KEY_9,
        ' ' => KeyCode::KEY_SPACE,
        '\n' => KeyCode::KEY_ENTER,
        '\t' => KeyCode::KEY_TAB,
        '-' => KeyCode::KEY_MINUS,
        '=' => KeyCode::KEY_EQUAL,
        ',' => KeyCode::KEY_COMMA,
        '.' => KeyCode::KEY_DOT,
        '/' => KeyCode::KEY_SLASH,
        ';' => KeyCode::KEY_SEMICOLON,
        '\'' => KeyCode::KEY_APOSTROPHE,
        '`' => KeyCode::KEY_GRAVE,
        '\\' => KeyCode::KEY_BACKSLASH,
        '[' => KeyCode::KEY_LEFTBRACE,
        ']' => KeyCode::KEY_RIGHTBRACE,
        _ => return None,
    };
    Some((key, false))
}

/// All keys the virtual device advertises support for — every code [`key_for_char`] can
/// produce, plus shift itself. `evdev`'s `uinput` requires declaring supported keys upfront
/// at device-creation time (unlike the pointer's fixed 3-button set, this list must stay in
/// sync with `key_for_char`/`key_for_non_letter` by hand — there's no way to derive it from
/// the match arms at compile time without a proc-macro this crate doesn't have).
fn supported_keys() -> AttributeSet<KeyCode> {
    let mut keys = AttributeSet::<KeyCode>::new();
    for c in 'a'..='z' {
        if let Some((code, _)) = key_for_char(c) {
            keys.insert(code);
        }
    }
    for c in [
        '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', ' ', '\n', '\t', '-', '=', ',', '.', '/',
        ';', '\'', '`', '\\', '[', ']',
    ] {
        if let Some((code, _)) = key_for_non_letter(c) {
            keys.insert(code);
        }
    }
    keys.insert(KeyCode::KEY_LEFTSHIFT);
    keys
}

pub struct Keyboard {
    device: VirtualDevice,
}

impl Keyboard {
    pub fn open() -> Result<Self> {
        let device = VirtualDevice::builder()?
            .name("AT-SPI2-cua virtual keyboard")
            .with_keys(&supported_keys())?
            .build()?;
        Ok(Self { device })
    }

    fn emit_key(&mut self, code: KeyCode, value: i32) -> Result<()> {
        self.device.emit(&[
            InputEvent::new(EventType::KEY.0, code.0, value),
            InputEvent::new(EventType::SYNCHRONIZATION.0, 0, 0),
        ])?;
        Ok(())
    }

    /// One character at a time: press (+shift if needed), release, release shift. Returns
    /// [`Error::UnmappedChar`] on the FIRST unmapped character and stops there — a caller
    /// asking to type text containing a character this table doesn't cover gets a clear
    /// failure at a known position, not a silently-truncated or silently-wrong result.
    pub fn type_text(&mut self, text: &str) -> Result<()> {
        for c in text.chars() {
            let (code, needs_shift) = key_for_char(c).ok_or(Error::UnmappedChar(c))?;
            if needs_shift {
                self.emit_key(KeyCode::KEY_LEFTSHIFT, 1)?;
            }
            self.emit_key(code, 1)?;
            self.emit_key(code, 0)?;
            if needs_shift {
                self.emit_key(KeyCode::KEY_LEFTSHIFT, 0)?;
            }
        }
        Ok(())
    }

    /// Presses every key in `keys` down (in order), then releases them in reverse order —
    /// e.g. `[KEY_LEFTSHIFT, KEY_A]` for a chorded capital-A outside `type_text`'s own
    /// shift handling, or `[KEY_LEFTCTRL, KEY_C]` for copy.
    pub fn key_chord(&mut self, keys: &[KeyCode]) -> Result<()> {
        for &key in keys {
            self.emit_key(key, 1)?;
        }
        for &key in keys.iter().rev() {
            self.emit_key(key, 0)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowercase_letters_need_no_shift() {
        let (code, shift) = key_for_char('a').unwrap();
        assert_eq!(code, KeyCode::KEY_A);
        assert!(!shift);
    }

    #[test]
    fn uppercase_letters_need_shift_but_same_keycode() {
        let (code, shift) = key_for_char('A').unwrap();
        assert_eq!(code, KeyCode::KEY_A);
        assert!(shift);
    }

    #[test]
    fn qwerty_is_not_alphabetically_sequential() {
        // The real reason this table can't be computed from char arithmetic: Q (16) comes
        // before A (30) in scancode order despite A being earlier in the alphabet.
        let (q, _) = key_for_char('q').unwrap();
        let (a, _) = key_for_char('a').unwrap();
        assert!(
            q.0 < a.0,
            "KEY_Q ({}) should be a lower scancode than KEY_A ({})",
            q.0,
            a.0
        );
    }

    #[test]
    fn digits_and_space_are_mapped() {
        assert_eq!(key_for_char('7').unwrap().0, KeyCode::KEY_7);
        assert_eq!(key_for_char(' ').unwrap().0, KeyCode::KEY_SPACE);
    }

    #[test]
    fn unmapped_character_returns_none_not_a_panic() {
        // Emoji, CJK, etc. — genuinely outside this table's scope, must fail loudly via
        // Error::UnmappedChar at the type_text call site, not silently here.
        assert!(key_for_char('€').is_none());
        assert!(key_for_char('中').is_none());
    }

    #[test]
    fn supported_keys_includes_every_letter_and_shift() {
        let keys = supported_keys();
        assert!(keys.contains(KeyCode::KEY_A));
        assert!(keys.contains(KeyCode::KEY_Z));
        assert!(keys.contains(KeyCode::KEY_LEFTSHIFT));
        assert!(keys.contains(KeyCode::KEY_SPACE));
    }
}
