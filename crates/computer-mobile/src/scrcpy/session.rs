//! Starting a scrcpy session through the typed adb client.

use crate::scrcpy::launch::ServerOptions;
use crate::scrcpy::video::{read_codec_meta, read_device_meta, StreamInfo, VideoError};
use crate::adb::{AdbClient, AdbError};
use std::net::TcpStream;
use std::time::{Duration, Instant};

/// A running scrcpy session.
pub struct Session {
    /// Keeps the server process alive: dropping it ends the server.
    pub server: TcpStream,
    /// The control socket (client to server).
    pub control: TcpStream,
    /// The video socket and its handshake, when video was requested.
    pub video: Option<(TcpStream, StreamInfo)>,
    /// The device's name as the server reports it.
    pub device_name: String,
}

/// Why a session could not start.
#[derive(Debug)]
pub enum SessionError {
    /// adb failed.
    Adb(AdbError),
    /// The server's stream was not what scrcpy 3.3 sends.
    Video(VideoError),
    /// The server did not open its socket in time.
    NotUp,
}

impl std::fmt::Display for SessionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SessionError::Adb(e) => write!(f, "{e}"),
            SessionError::Video(e) => write!(f, "{e}"),
            SessionError::NotUp => f.write_str("the scrcpy server did not come up"),
        }
    }
}

impl std::error::Error for SessionError {}

/// Starts the server on `serial` (the jar must already be pushed), connects its sockets in the
/// order it accepts them (video first when requested, then control) and reads the handshake.
/// The server needs a moment to open its socket, so the first connection is retried until
/// `wait`.
pub fn connect(
    client: &AdbClient,
    serial: &str,
    opts: &ServerOptions,
    wait: Duration,
) -> Result<Session, SessionError> {
    let server = client
        .start(serial, &opts.command())
        .map_err(SessionError::Adb)?;
    let deadline = Instant::now() + wait;
    let mut first = loop {
        match client.open_abstract(serial, opts.socket()) {
            Ok(s) => break s,
            Err(AdbError::Fail(_)) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(AdbError::Fail(_)) => return Err(SessionError::NotUp),
            Err(e) => return Err(SessionError::Adb(e)),
        }
    };
    let device_name = read_device_meta(&mut first).map_err(SessionError::Video)?;
    if opts.video {
        let info = read_codec_meta(&mut first, device_name.clone()).map_err(SessionError::Video)?;
        let control = client
            .open_abstract(serial, opts.socket())
            .map_err(SessionError::Adb)?;
        Ok(Session {
            server,
            control,
            video: Some((first, info)),
            device_name,
        })
    } else {
        Ok(Session {
            server,
            control: first,
            video: None,
            device_name,
        })
    }
}
