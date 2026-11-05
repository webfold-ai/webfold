use serde::{Deserialize, Serialize};
use std::fmt;

/// What kind of device a Computer is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    /// A Linux desktop (the original Computer).
    #[default]
    Desktop,
    /// An Android device or emulator.
    Android,
    /// An iOS device or simulator, hosted on a Mac outside our isolation boundary. Not built:
    /// accepted by the vocabulary so the API does not change when it is.
    Ios,
}

impl DeviceKind {
    /// Stable lower-case name.
    pub fn as_str(self) -> &'static str {
        match self {
            DeviceKind::Desktop => "desktop",
            DeviceKind::Android => "android",
            DeviceKind::Ios => "ios",
        }
    }

    /// Parses the name [`DeviceKind::as_str`] gives.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "desktop" => Some(DeviceKind::Desktop),
            "android" => Some(DeviceKind::Android),
            "ios" => Some(DeviceKind::Ios),
            _ => None,
        }
    }

    /// True for the touch-first kinds.
    pub fn is_mobile(self) -> bool {
        !matches!(self, DeviceKind::Desktop)
    }
}

impl fmt::Display for DeviceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A display rotation in quarter turns, `0..=3` (Android `Surface.ROTATION_*`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub struct Rotation(u8);

impl Rotation {
    /// `Some` for `0..=3`.
    pub fn new(quarter_turns: u8) -> Option<Self> {
        (quarter_turns <= 3).then_some(Self(quarter_turns))
    }

    /// The number of quarter turns.
    pub fn quarter_turns(self) -> u8 {
        self.0
    }

    /// True when width and height are swapped relative to the natural orientation.
    pub fn is_landscape_turn(self) -> bool {
        self.0 % 2 == 1
    }
}

impl TryFrom<u8> for Rotation {
    type Error = &'static str;
    fn try_from(v: u8) -> Result<Self, Self::Error> {
        Rotation::new(v).ok_or("rotation must be 0..=3")
    }
}

impl From<Rotation> for u8 {
    fn from(r: Rotation) -> u8 {
        r.0
    }
}

/// The display as it is right now. Coordinates are converted with *this*, read fresh, never a value
/// cached from before a rotation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DisplayInfo {
    /// Width in pixels in the current rotation.
    pub width: u16,
    /// Height in pixels in the current rotation.
    pub height: u16,
    /// Current rotation.
    pub rotation: Rotation,
    /// Density in dpi.
    pub dpi: u16,
}

impl DisplayInfo {
    /// Converts a `0..1` position to device pixels on this display (rounded, clamped inside it).
    pub fn to_px(&self, x: f32, y: f32) -> (i32, i32) {
        let px = |v: f32, size: u16| {
            let max = i32::from(size.saturating_sub(1));
            (((v.clamp(0.0, 1.0) * f32::from(size)) as i32).min(max)).max(0)
        };
        (px(x, self.width), px(y, self.height))
    }
}

/// A device preset. Fixes the screen so a caller cannot ask for an absurd one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Profile {
    /// The preset name callers use.
    pub name: &'static str,
    /// Natural-orientation width in pixels.
    pub width: u16,
    /// Natural-orientation height in pixels.
    pub height: u16,
    /// Density in dpi.
    pub dpi: u16,
    /// The orientation the device is locked to at boot.
    pub rotation_lock: Rotation,
}

/// The presets, nominal values (a real Pixel 6 is 1080x2400 at 411 dpi; these are the numbers the
/// emulator's matching AVD uses).
pub const PROFILES: &[Profile] = &[
    Profile {
        name: "pixel-6",
        width: 1080,
        height: 2400,
        dpi: 411,
        rotation_lock: Rotation(0),
    },
    Profile {
        name: "pixel-7",
        width: 1080,
        height: 2400,
        dpi: 416,
        rotation_lock: Rotation(0),
    },
    Profile {
        name: "small-phone",
        width: 720,
        height: 1280,
        dpi: 320,
        rotation_lock: Rotation(0),
    },
    Profile {
        name: "pixel-tablet",
        width: 1600,
        height: 2560,
        dpi: 276,
        rotation_lock: Rotation(0),
    },
];

/// Looks a preset up by name.
pub fn profile(name: &str) -> Option<&'static Profile> {
    PROFILES.iter().find(|p| p.name == name)
}

impl Profile {
    /// The display at boot.
    pub fn display(&self) -> DisplayInfo {
        DisplayInfo {
            width: self.width,
            height: self.height,
            rotation: self.rotation_lock,
            dpi: self.dpi,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn rotation_is_bounded() {
        assert!(Rotation::new(3).is_some());
        assert!(Rotation::new(4).is_none());
        assert!(serde_json::from_str::<Rotation>("4").is_err());
        assert_eq!(
            serde_json::from_str::<Rotation>("2")
                .unwrap()
                .quarter_turns(),
            2
        );
    }

    #[test]
    fn positions_convert_with_the_live_display() {
        let portrait = DisplayInfo {
            width: 1080,
            height: 2400,
            rotation: Rotation::new(0).unwrap(),
            dpi: 411,
        };
        let landscape = DisplayInfo {
            width: 2400,
            height: 1080,
            rotation: Rotation::new(1).unwrap(),
            dpi: 411,
        };
        assert_eq!(portrait.to_px(0.5, 0.5), (540, 1200));
        assert_eq!(landscape.to_px(0.5, 0.5), (1200, 540));
        assert_eq!(portrait.to_px(1.0, 1.0), (1079, 2399));
        assert_eq!(portrait.to_px(0.0, 0.0), (0, 0));
        assert_eq!(portrait.to_px(5.0, -1.0), (1079, 0));
    }

    #[test]
    fn presets_are_unique_and_sane() {
        for (i, p) in PROFILES.iter().enumerate() {
            assert!(p.width >= 320 && p.height >= 320 && p.dpi >= 120);
            assert!(PROFILES[..i].iter().all(|q| q.name != p.name));
            assert_eq!(profile(p.name), Some(p));
        }
        assert!(profile("nope").is_none());
    }

    #[test]
    fn kinds_round_trip() {
        for k in [DeviceKind::Desktop, DeviceKind::Android, DeviceKind::Ios] {
            assert_eq!(DeviceKind::parse(k.as_str()), Some(k));
        }
        assert_eq!(DeviceKind::parse("Android"), None);
        assert_eq!(DeviceKind::default(), DeviceKind::Desktop);
    }
}
