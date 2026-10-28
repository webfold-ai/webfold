use crate::dump::parse_uiautomator;
use computer_mobile_core::{TreeError, TreeOrigin, UiTree, UiTreeSource};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// The two ways to read the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DumpMode {
    /// The `TreeDump` helper (same XML as `uiautomator dump`, a bounded idle wait instead of
    /// failing on a screen that never settles). Needs the jar on the device.
    TreeDump,
    /// `uiautomator dump`.
    Uiautomator,
}

/// Runs one dump on a device and returns what it printed. The implementation owns the transport
/// (adb) and its timeouts; it must bound the output it reads.
pub trait DumpRunner: Send + Sync {
    /// Runs a dump in `mode`.
    fn run(&self, mode: DumpMode) -> Result<String, TreeError>;

    /// True when the `TreeDump` helper is installed on the device.
    fn has_tree_dump(&self) -> bool {
        false
    }
}

/// What a dump's output turned out to be.
#[derive(Debug, PartialEq, Eq)]
pub enum Extracted<'a> {
    /// The XML hierarchy, with any banner before it and any trailer after it removed.
    Hierarchy(&'a str),
    /// The helper printed `TAPFLOW_UIDUMP_UNSUPPORTED`: this device's image has another shape;
    /// do not ask again.
    Unsupported,
    /// The helper printed `ERROR ...`: this read failed; the next may work.
    HelperError(String),
    /// Anything else (for example "could not get idle state").
    Other(String),
}

/// Cuts the hierarchy out of a dump's output. `uiautomator dump` prints
/// `UI hierchary dumped to: /dev/tty` after the XML; the helper may print a banner.
pub fn extract_hierarchy(raw: &str) -> Extracted<'_> {
    if raw.contains("TAPFLOW_UIDUMP_UNSUPPORTED") {
        return Extracted::Unsupported;
    }
    let start = match (raw.find("<?xml"), raw.find("<hierarchy")) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    if let Some(start) = start {
        return match raw.rfind("</hierarchy>") {
            Some(end) => Extracted::Hierarchy(&raw[start..end + "</hierarchy>".len()]),
            None => Extracted::Other("the hierarchy is cut short".into()),
        };
    }
    let first_line = raw.trim().lines().next().unwrap_or("").to_string();
    let shown: String = first_line.chars().take(200).collect();
    if shown.starts_with("ERROR") {
        return Extracted::HelperError(shown);
    }
    Extracted::Other(if shown.is_empty() {
        "(empty output)".into()
    } else {
        shown
    })
}

/// A device's UI-tree reader. Dumps are serialised: two at once would fight over the device's one
/// accessibility connection (a second `UiAutomation` fails), so a second caller waits for the first.
pub struct DumpSource<R: DumpRunner> {
    runner: R,
    dpi: u16,
    serial: Mutex<()>,
    helper_unsupported: AtomicBool,
}

impl<R: DumpRunner> DumpSource<R> {
    /// A source over `runner`; `dpi` is the device's density.
    pub fn new(runner: R, dpi: u16) -> Self {
        Self {
            runner,
            dpi,
            serial: Mutex::new(()),
            helper_unsupported: AtomicBool::new(false),
        }
    }

    fn read(&self, mode: DumpMode) -> Result<UiTree, (TreeError, bool)> {
        // Returns (error, helper_says_fall_back).
        let raw = self.runner.run(mode).map_err(|e| (e, false))?;
        match extract_hierarchy(&raw) {
            Extracted::Hierarchy(xml) => {
                let origin = match mode {
                    DumpMode::TreeDump => TreeOrigin::TreeDump,
                    DumpMode::Uiautomator => TreeOrigin::Uiautomator,
                };
                parse_uiautomator(xml, self.dpi, origin).map_err(|e| (e, false))
            }
            Extracted::Unsupported => {
                self.helper_unsupported.store(true, Ordering::Relaxed);
                Err((
                    TreeError::NotAHierarchy("the helper is unsupported on this device".into()),
                    true,
                ))
            }
            Extracted::HelperError(m) => Err((TreeError::NotAHierarchy(m), true)),
            Extracted::Other(m) => Err((TreeError::NotAHierarchy(m), false)),
        }
    }
}

impl<R: DumpRunner> UiTreeSource for DumpSource<R> {
    fn dump(&self) -> Result<UiTree, TreeError> {
        let _one_at_a_time = self.serial.lock().unwrap_or_else(|p| p.into_inner());
        let use_helper =
            self.runner.has_tree_dump() && !self.helper_unsupported.load(Ordering::Relaxed);
        if use_helper {
            match self.read(DumpMode::TreeDump) {
                Ok(t) => return Ok(t),
                // The helper said "not this time": read once the plain way.
                Err((_, true)) => {}
                Err((e, false)) => return Err(e),
            }
        }
        self.read(DumpMode::Uiautomator).map_err(|(e, _)| e)
    }
}
