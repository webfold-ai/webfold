//! The server's command line.
//!
//! `CLASSPATH=/data/local/tmp/scrcpy-server.jar app_process / com.genymobile.scrcpy.Server 3.3
//! scid=... key=value...`, where every argument is built here from typed options. The jar itself is
//! pushed by `AdbCmd::Push` from the platform's artifact store (we do not take scrcpy's jar through
//! tapflow; the platform fetches the upstream release and pins its SHA-256).

use crate::scrcpy::SCRCPY_VERSION;
use crate::adb::{AdbCmd, AppClass, SafeArg};

/// A connection id. 31 bits, as the server's abstract socket name `scrcpy_<scid as 8 hex digits>`
/// and its `scid=` option expect (the top bit must be clear).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scid(u32);

impl Scid {
    /// `Some` for values below `2^31`.
    pub fn new(v: u32) -> Option<Self> {
        (v < 0x8000_0000).then_some(Self(v))
    }

    /// The value.
    pub fn get(self) -> u32 {
        self.0
    }
}

/// Video codecs. Only H.264: it is what noVNC 1.7.0 decodes (RFB encoding 50) in a browser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    /// H.264.
    H264,
}

/// What the server is asked to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerOptions {
    /// The connection id.
    pub scid: Scid,
    /// Send video (the screencap path leaves it off).
    pub video: bool,
    /// Longest edge in pixels; 0 is the device's own size.
    pub max_size: u16,
    /// Video bit rate in bits per second.
    pub bit_rate: u32,
    /// Frame rate cap.
    pub max_fps: u8,
}

impl ServerOptions {
    /// Control only (touch and keys), no video: the P1 configuration, with frames from `screencap`.
    pub fn control_only(scid: Scid) -> Self {
        Self {
            scid,
            video: false,
            max_size: 0,
            bit_rate: 8_000_000,
            max_fps: 60,
        }
    }

    /// Video and control.
    pub fn with_video(scid: Scid) -> Self {
        Self {
            video: true,
            ..Self::control_only(scid)
        }
    }

    /// The arguments after the main class, in the order the server documents. Everything the
    /// platform does not need is switched off explicitly: audio, clipboard sync, waking and
    /// keeping the device awake, showing touches, cleanup of the device's settings is left on.
    pub fn args(&self) -> Vec<SafeArg> {
        let kv: Vec<String> = vec![
            SCRCPY_VERSION.to_string(),
            format!("scid={:08x}", self.scid.get()),
            "log_level=warn".into(),
            format!("video={}", self.video),
            "audio=false".into(),
            "control=true".into(),
            "tunnel_forward=true".into(),
            "send_dummy_byte=true".into(),
            "send_device_meta=true".into(),
            "send_frame_meta=true".into(),
            "send_codec_meta=true".into(),
            "video_codec=h264".into(),
            format!("max_size={}", self.max_size),
            format!("video_bit_rate={}", self.bit_rate),
            format!("max_fps={}", self.max_fps),
            "clipboard_autosync=false".into(),
            "power_on=false".into(),
            "stay_awake=false".into(),
            "show_touches=false".into(),
            "cleanup=true".into(),
        ];
        // Every value above is built from digits, hex and fixed words: none can fail the check.
        kv.iter().filter_map(|a| SafeArg::new(a)).collect()
    }

    /// The adb command that starts the server.
    pub fn command(&self) -> AdbCmd {
        AdbCmd::AppProcess {
            class: AppClass::ScrcpyServer,
            args: self.args(),
        }
    }

    /// The abstract socket the server listens on.
    pub fn socket(&self) -> crate::adb::AbstractSocket {
        crate::adb::AbstractSocket::Scrcpy(self.scid.get())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn scid_is_31_bits() {
        assert!(Scid::new(0).is_some());
        assert!(Scid::new(0x7fff_ffff).is_some());
        assert!(Scid::new(0x8000_0000).is_none());
    }

    #[test]
    fn the_command_line_is_pinned_and_complete() {
        let o = ServerOptions::control_only(Scid::new(0x0a1b2c3d).unwrap());
        let svc = o.command().service();
        assert_eq!(
            svc,
            "exec:CLASSPATH=/data/local/tmp/scrcpy-server.jar app_process / com.genymobile.scrcpy.Server 3.3 scid=0a1b2c3d log_level=warn video=false audio=false control=true tunnel_forward=true send_dummy_byte=true send_device_meta=true send_frame_meta=true send_codec_meta=true video_codec=h264 max_size=0 video_bit_rate=8000000 max_fps=60 clipboard_autosync=false power_on=false stay_awake=false show_touches=false cleanup=true"
        );
        assert_eq!(
            o.args().len(),
            20,
            "an argument failed the safety check and was dropped"
        );
        assert!(o.command().check().is_ok());
        assert_eq!(o.socket().service(), "localabstract:scrcpy_0a1b2c3d");
        assert!(ServerOptions::with_video(Scid::new(1).unwrap())
            .command()
            .service()
            .contains("video=true"));
    }
}
