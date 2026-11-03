//! Which Qt major version a program is linked against.
//!
//! Read from the program itself, never from its name:
//!
//! * an ELF program whose dynamic dependencies name `libQt5Core` or `libQt6Core`;
//! * an interpreter program (a script), whose arguments name a file that imports the Qt 5 or Qt 6
//!   Python binding (`PyQt5` or `PyQt6`), which is how Python programs link Qt.
//!
//! A Qt 5 application in a Computer runs as an X11 client (`QT_QPA_PLATFORM=xcb`) on the Computer's
//! X display, under the Openbox window manager (see `docs/desktop/computers/qt5-wayland-rca.md`).

use std::fs;
use std::path::Path;

/// The Qt major version the program (and the script among its arguments) is linked against, or
/// `None`. Reads the files; the program is never run.
pub(crate) fn qt_major(program: &Path, args: &[String]) -> Option<u32> {
    if let Some(v) = elf_qt_major(program) {
        return Some(v);
    }
    for arg in args {
        let p = Path::new(arg);
        if !p.is_file() {
            continue;
        }
        let Ok(text) = fs::read_to_string(p) else {
            continue; // binary or unreadable: not a script
        };
        if text.contains("PyQt5") {
            return Some(5);
        }
        if text.contains("PyQt6") {
            return Some(6);
        }
    }
    None
}

/// ELF dynamic dependencies: the sonames are strings in `.dynstr`, so a byte search finds them.
fn elf_qt_major(program: &Path) -> Option<u32> {
    let bytes = fs::read(program).ok()?;
    if !bytes.starts_with(b"\x7fELF") {
        return None;
    }
    let has = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
    if has(b"libQt5Core.so") {
        Some(5)
    } else if has(b"libQt6Core.so") {
        Some(6)
    } else {
        None
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn a_text_file_among_the_arguments_is_not_qt_by_itself() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("plain.txt");
        fs::write(&p, "hello").unwrap();
        assert_eq!(qt_major(&p, &[]), None);
    }

    #[test]
    fn a_script_importing_a_qt_binding_says_which_major() {
        let dir = tempfile::tempdir().unwrap();
        let s = dir.path().join("app.py");
        fs::write(&s, "from PyQt5 import QtWidgets\n").unwrap();
        let args = vec![s.display().to_string()];
        assert_eq!(qt_major(Path::new("/bin/sh"), &args), Some(5));
        fs::write(&s, "from PyQt6 import QtWidgets\n").unwrap();
        assert_eq!(qt_major(Path::new("/bin/sh"), &args), Some(6));
    }

    #[test]
    fn the_python_interpreter_itself_is_not_qt() {
        assert_eq!(qt_major(Path::new("/usr/bin/python3.12"), &[]), None);
    }
}
