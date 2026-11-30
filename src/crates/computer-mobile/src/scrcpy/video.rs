//! The video socket: handshake and frame-meta demuxer.
//!
//! With `send_dummy_byte`, `send_device_meta`, `send_codec_meta` and `send_frame_meta` all on (the
//! options [`crate::scrcpy::launch`] sets), the first socket carries:
//!
//! ```text
//! dummy byte (1, only to prove the tunnel is up)
//! device name (64 bytes, NUL padded)
//! codec id (u32 BE, ASCII "h264") | width u32 BE | height u32 BE
//! then, per packet:  pts_and_flags u64 BE (bit 63 config, bit 62 key frame, 62 bits of PTS)
//!                    | size u32 BE | size bytes
//! ```

use std::fmt;
use std::io::Read;

/// H.264 as the server names it, big-endian ASCII `h264`.
pub const CODEC_H264: u32 = 0x6832_3634;
/// Largest packet accepted. A 4K key frame at a high bit rate is a few hundred KiB.
pub const MAX_PACKET: usize = 8 * 1024 * 1024;
/// Largest screen edge accepted in the codec meta.
pub const MAX_EDGE: u32 = 16_384;

const FLAG_CONFIG: u64 = 1 << 63;
const FLAG_KEY: u64 = 1 << 62;

/// Why the stream was refused.
#[derive(Debug)]
pub enum VideoError {
    /// The socket failed or ended.
    Io(String),
    /// The server sent something outside the protocol.
    Protocol(&'static str),
}

impl fmt::Display for VideoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VideoError::Io(m) => write!(f, "video socket: {m}"),
            VideoError::Protocol(m) => write!(f, "video protocol: {m}"),
        }
    }
}

impl std::error::Error for VideoError {}

fn io(e: std::io::Error) -> VideoError {
    VideoError::Io(e.to_string())
}

/// What the handshake told us.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StreamInfo {
    /// The device's name.
    pub device_name: String,
    /// Codec id (`CODEC_H264`).
    pub codec: u32,
    /// Width of the encoded video.
    pub width: u32,
    /// Height of the encoded video.
    pub height: u32,
}

/// One encoded packet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    /// Presentation time in microseconds.
    pub pts_us: u64,
    /// Codec configuration (SPS/PPS), to be sent before the next key frame.
    pub config: bool,
    /// An IDR frame.
    pub key: bool,
    /// The payload.
    pub data: Vec<u8>,
}

/// Reads what the server sends first on whichever socket it accepts first: the dummy byte and the
/// device name.
pub fn read_device_meta(r: &mut impl Read) -> Result<String, VideoError> {
    let mut dummy = [0u8; 1];
    r.read_exact(&mut dummy).map_err(io)?;
    let mut name = [0u8; 64];
    r.read_exact(&mut name).map_err(io)?;
    let end = name.iter().position(|b| *b == 0).unwrap_or(name.len());
    Ok(String::from_utf8_lossy(&name[..end])
        .chars()
        .filter(|c| !c.is_control())
        .collect())
}

/// Reads the codec meta that follows on the video socket.
pub fn read_codec_meta(r: &mut impl Read, device_name: String) -> Result<StreamInfo, VideoError> {
    let mut meta = [0u8; 12];
    r.read_exact(&mut meta).map_err(io)?;
    let word = |o: usize| u32::from_be_bytes([meta[o], meta[o + 1], meta[o + 2], meta[o + 3]]);
    let (codec, width, height) = (word(0), word(4), word(8));
    if codec != CODEC_H264 {
        return Err(VideoError::Protocol("codec is not h264"));
    }
    if width == 0 || height == 0 || width > MAX_EDGE || height > MAX_EDGE {
        return Err(VideoError::Protocol("video size out of range"));
    }
    Ok(StreamInfo {
        device_name,
        codec,
        width,
        height,
    })
}

/// Reads the whole video-socket handshake: device meta, then codec meta.
pub fn read_handshake(r: &mut impl Read) -> Result<StreamInfo, VideoError> {
    let name = read_device_meta(r)?;
    read_codec_meta(r, name)
}

/// Reads the next packet.
pub fn read_packet(r: &mut impl Read) -> Result<Packet, VideoError> {
    let mut h = [0u8; 12];
    r.read_exact(&mut h).map_err(io)?;
    let flags = u64::from_be_bytes([h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]]);
    let size = u32::from_be_bytes([h[8], h[9], h[10], h[11]]) as usize;
    if size == 0 || size > MAX_PACKET {
        return Err(VideoError::Protocol("packet size out of range"));
    }
    let mut data = vec![0u8; size];
    r.read_exact(&mut data).map_err(io)?;
    Ok(Packet {
        pts_us: flags & !(FLAG_CONFIG | FLAG_KEY),
        config: flags & FLAG_CONFIG != 0,
        key: flags & FLAG_KEY != 0,
        data,
    })
}

/// Encodes a packet header (for the fake server and tests).
pub fn encode_packet(p: &Packet) -> Vec<u8> {
    let mut flags = p.pts_us & !(FLAG_CONFIG | FLAG_KEY);
    if p.config {
        flags |= FLAG_CONFIG;
    }
    if p.key {
        flags |= FLAG_KEY;
    }
    let mut out = Vec::with_capacity(12 + p.data.len());
    out.extend_from_slice(&flags.to_be_bytes());
    out.extend_from_slice(&(p.data.len() as u32).to_be_bytes());
    out.extend_from_slice(&p.data);
    out
}

/// Encodes the handshake (for the fake server and tests).
pub fn encode_handshake(info: &StreamInfo) -> Vec<u8> {
    let mut out = vec![0u8];
    let mut name = [0u8; 64];
    let n = info.device_name.len().min(63);
    name[..n].copy_from_slice(&info.device_name.as_bytes()[..n]);
    out.extend_from_slice(&name);
    out.extend_from_slice(&info.codec.to_be_bytes());
    out.extend_from_slice(&info.width.to_be_bytes());
    out.extend_from_slice(&info.height.to_be_bytes());
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn info() -> StreamInfo {
        StreamInfo {
            device_name: "Pixel 6".into(),
            codec: CODEC_H264,
            width: 1080,
            height: 2400,
        }
    }

    #[test]
    fn handshake_round_trips_and_the_layout_is_67_plus_12_bytes() {
        let b = encode_handshake(&info());
        assert_eq!(b.len(), 1 + 64 + 12);
        assert_eq!(&b[1..7], b"Pixel ");
        assert_eq!(&b[65..69], b"h264");
        assert_eq!(read_handshake(&mut Cursor::new(b)).unwrap(), info());
    }

    #[test]
    fn handshake_refuses_other_codecs_and_absurd_sizes() {
        for (codec, w, h) in [
            (0x6832_3635u32, 1080u32, 2400u32),
            (CODEC_H264, 0, 10),
            (CODEC_H264, 10, 0),
            (CODEC_H264, 100_000, 10),
        ] {
            let b = encode_handshake(&StreamInfo {
                device_name: "x".into(),
                codec,
                width: w,
                height: h,
            });
            assert!(read_handshake(&mut Cursor::new(b)).is_err());
        }
        assert!(read_handshake(&mut Cursor::new(vec![0u8; 10])).is_err());
    }

    #[test]
    fn a_device_name_cannot_carry_control_characters() {
        let mut b = encode_handshake(&info());
        b[1..5].copy_from_slice(b"\x1b[2J");
        let got = read_handshake(&mut Cursor::new(b)).unwrap();
        assert!(!got.device_name.chars().any(char::is_control));
    }

    #[test]
    fn packets_carry_flags_pts_and_data() {
        let pkts = [
            Packet {
                pts_us: 0,
                config: true,
                key: false,
                data: vec![0, 0, 0, 1, 0x67],
            },
            Packet {
                pts_us: 16_666,
                config: false,
                key: true,
                data: vec![1; 100],
            },
            Packet {
                pts_us: 33_333,
                config: false,
                key: false,
                data: vec![2; 7],
            },
        ];
        let mut bytes = Vec::new();
        for p in &pkts {
            bytes.extend(encode_packet(p));
        }
        let mut r = Cursor::new(bytes);
        for p in &pkts {
            assert_eq!(&read_packet(&mut r).unwrap(), p);
        }
        assert!(read_packet(&mut r).is_err());
    }

    #[test]
    fn hostile_packet_headers_are_refused_without_allocating() {
        for size in [0u32, MAX_PACKET as u32 + 1, u32::MAX] {
            let mut h = vec![0u8; 8];
            h.extend_from_slice(&size.to_be_bytes());
            assert!(read_packet(&mut Cursor::new(h)).is_err(), "{size}");
        }
        // A truncated body is an error, not a short packet.
        let mut b = encode_packet(&Packet {
            pts_us: 1,
            config: false,
            key: false,
            data: vec![9; 50],
        });
        b.truncate(40);
        assert!(read_packet(&mut Cursor::new(b)).is_err());
    }
}
