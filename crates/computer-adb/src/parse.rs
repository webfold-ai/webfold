//! Parsers for what a device prints back. Pure functions over bytes: easy to test against captured
//! output, and the place where a hostile or confused device is turned into a typed error instead of
//! a panic or a wrong number.

use computer_mobile_core::Rotation;

/// Why a device's answer could not be used.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BadReply(pub String);

impl std::fmt::Display for BadReply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "unusable reply from the device: {}", self.0)
    }
}

impl std::error::Error for BadReply {}

fn bad<T>(m: &str) -> Result<T, BadReply> {
    Err(BadReply(m.to_string()))
}

fn text(out: &[u8]) -> Result<&str, BadReply> {
    std::str::from_utf8(out).or_else(|_| bad("not text"))
}

/// `getprop sys.boot_completed`: `1` once booted.
pub fn boot_completed(out: &[u8]) -> Result<bool, BadReply> {
    Ok(text(out)?.trim() == "1")
}

/// `wm size`: prefers the override over the physical size.
/// ```text
/// Physical size: 1080x2400
/// Override size: 720x1600
/// ```
pub fn wm_size(out: &[u8]) -> Result<(u16, u16), BadReply> {
    let t = text(out)?;
    let line = |key: &str| {
        t.lines()
            .find_map(|l| l.trim().strip_prefix(key).map(|v| v.trim().to_string()))
    };
    let v = line("Override size:")
        .or_else(|| line("Physical size:"))
        .ok_or_else(|| BadReply("no size line".into()))?;
    let (w, h) = v
        .split_once('x')
        .ok_or_else(|| BadReply("size format".into()))?;
    let w: u16 = w.trim().parse().map_err(|_| BadReply("width".into()))?;
    let h: u16 = h.trim().parse().map_err(|_| BadReply("height".into()))?;
    if w == 0 || h == 0 {
        return bad("zero size");
    }
    Ok((w, h))
}

/// `wm density`: prefers the override.
pub fn wm_density(out: &[u8]) -> Result<u16, BadReply> {
    let t = text(out)?;
    let line = |key: &str| {
        t.lines()
            .find_map(|l| l.trim().strip_prefix(key).map(|v| v.trim().to_string()))
    };
    let v = line("Override density:")
        .or_else(|| line("Physical density:"))
        .ok_or_else(|| BadReply("no density line".into()))?;
    v.parse().map_err(|_| BadReply("density".into()))
}

/// `settings get system user_rotation`: `0..=3`.
pub fn user_rotation(out: &[u8]) -> Result<Rotation, BadReply> {
    let n: u8 = text(out)?
        .trim()
        .parse()
        .map_err(|_| BadReply("rotation".into()))?;
    Rotation::new(n).ok_or_else(|| BadReply("rotation out of range".into()))
}

/// `cmd wifi status`: `Wifi is enabled` / `Wifi is disabled`.
pub fn wifi_enabled(out: &[u8]) -> Result<bool, BadReply> {
    let t = text(out)?;
    match t.lines().find(|l| l.trim_start().starts_with("Wifi is ")) {
        Some(l) if l.contains("enabled") => Ok(true),
        Some(l) if l.contains("disabled") => Ok(false),
        _ => bad("wifi status"),
    }
}

/// `settings get global mobile_data`: `1` / `0` (`null` means unset).
pub fn mobile_data_enabled(out: &[u8]) -> Result<bool, BadReply> {
    match text(out)?.trim() {
        "1" => Ok(true),
        "0" => Ok(false),
        _ => bad("mobile_data"),
    }
}

/// A frame from `screencap`, converted to BGRX (the order `computer-rfb` takes).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Width.
    pub width: u16,
    /// Height.
    pub height: u16,
    /// `width * height * 4` bytes, B, G, R, unused.
    pub bgrx: Vec<u8>,
}

/// Most pixels accepted from a device (a hostile header must not allocate gigabytes).
pub const MAX_PIXELS: u64 = 8192 * 8192;

/// Parses raw `screencap` output: a little-endian header of width, height, pixel format and (on
/// Android 9 and later) a colour space, then RGBA rows. Both header sizes are accepted; the
/// length must match exactly.
pub fn screencap(out: &[u8]) -> Result<Frame, BadReply> {
    let word = |i: usize| -> Result<u32, BadReply> {
        out.get(i * 4..i * 4 + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .ok_or_else(|| BadReply("short header".into()))
    };
    let (w, h, fmt) = (word(0)?, word(1)?, word(2)?);
    if w == 0
        || h == 0
        || u64::from(w) * u64::from(h) > MAX_PIXELS
        || w > u32::from(u16::MAX)
        || h > u32::from(u16::MAX)
    {
        return bad("frame size");
    }
    // 1 = RGBA_8888, 2 = RGBX_8888. Others (565, float, ...) are not produced by screencap on
    // an ordinary display and are refused rather than guessed at.
    if fmt != 1 && fmt != 2 {
        return Err(BadReply(format!("pixel format {fmt}")));
    }
    let body = u64::from(w) * u64::from(h) * 4;
    let header = if out.len() as u64 == 12 + body {
        12
    } else if out.len() as u64 == 16 + body {
        16
    } else {
        return bad("frame length does not match its header");
    };
    let mut bgrx = out[header..].to_vec();
    for px in bgrx.chunks_exact_mut(4) {
        px.swap(0, 2);
        px[3] = 0;
    }
    Ok(Frame {
        width: w as u16,
        height: h as u16,
        bgrx,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn cap(w: u32, h: u32, fmt: u32, header16: bool, px: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        for n in [w, h, fmt] {
            v.extend_from_slice(&n.to_le_bytes());
        }
        if header16 {
            v.extend_from_slice(&0u32.to_le_bytes());
        }
        v.extend_from_slice(px);
        v
    }

    #[test]
    fn screencap_both_header_sizes_convert_rgba_to_bgrx() {
        let px = [10, 20, 30, 255, 40, 50, 60, 255];
        for h16 in [false, true] {
            let f = screencap(&cap(2, 1, 1, h16, &px)).unwrap();
            assert_eq!((f.width, f.height), (2, 1));
            assert_eq!(f.bgrx, vec![30, 20, 10, 0, 60, 50, 40, 0]);
        }
    }

    #[test]
    fn screencap_refuses_lies() {
        let px = [0u8; 8];
        assert!(screencap(&[]).is_err());
        assert!(screencap(&cap(2, 1, 1, false, &px[..4])).is_err());
        assert!(screencap(&cap(2, 1, 1, false, &[0u8; 9])).is_err());
        assert!(screencap(&cap(0, 1, 1, false, &[])).is_err());
        assert!(screencap(&cap(2, 1, 4, false, &px)).is_err());
        // A header that claims a gigantic frame must not allocate it.
        assert!(screencap(&cap(65_535, 65_535, 1, false, &px)).is_err());
        assert!(screencap(&cap(u32::MAX, u32::MAX, 1, true, &px)).is_err());
    }

    #[test]
    fn wm_output_prefers_the_override() {
        assert_eq!(
            wm_size(b"Physical size: 1080x2400\n").unwrap(),
            (1080, 2400)
        );
        assert_eq!(
            wm_size(b"Physical size: 1080x2400\nOverride size: 720x1600\n").unwrap(),
            (720, 1600)
        );
        assert_eq!(
            wm_density(b"Physical density: 420\nOverride density: 320\n").unwrap(),
            320
        );
        assert_eq!(wm_density(b"Physical density: 420\n").unwrap(), 420);
        for bad in [
            &b""[..],
            b"error",
            b"Physical size: 0x10",
            b"Physical size: axb",
            b"Physical size: 99999999x1",
        ] {
            assert!(wm_size(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn small_replies() {
        assert!(boot_completed(b"1\n").unwrap());
        assert!(!boot_completed(b"\n").unwrap());
        assert!(!boot_completed(b"0").unwrap());
        assert_eq!(user_rotation(b"3\n").unwrap().quarter_turns(), 3);
        assert!(user_rotation(b"4").is_err() && user_rotation(b"null").is_err());
        assert!(wifi_enabled(b"Wifi is enabled\n").unwrap());
        assert!(!wifi_enabled(b"Wifi is disabled\nWifi scanning is always available\n").unwrap());
        assert!(wifi_enabled(b"cmd: Can't find service: wifi").is_err());
        assert!(mobile_data_enabled(b"1\n").unwrap() && !mobile_data_enabled(b"0\n").unwrap());
        assert!(mobile_data_enabled(b"null\n").is_err());
        assert!(boot_completed(&[0xff, 0xfe]).is_err());
    }
}
