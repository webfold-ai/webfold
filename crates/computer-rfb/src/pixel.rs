//! The RFB pixel format and conversion from the source's native `B, G, R, X` bytes.
//!
//! Only 32 bits per pixel, depth 24, true colour with 8 bits per channel is served; the channel
//! shifts may be any distinct choice of 0, 8 and 16 and either byte order. Everything else is
//! refused (RFB has no way to reject a format politely, so the connection ends).

use crate::types::RfbError;

/// An RFB pixel format (RFC 6143 section 7.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelFormat {
    /// Bits per pixel (always 32 once validated).
    pub bits_per_pixel: u8,
    /// Colour depth (always 24 once validated).
    pub depth: u8,
    /// Multi-byte pixel values are big-endian on the wire.
    pub big_endian: bool,
    /// True colour (always true once validated).
    pub true_colour: bool,
    /// Maximum red value.
    pub red_max: u16,
    /// Maximum green value.
    pub green_max: u16,
    /// Maximum blue value.
    pub blue_max: u16,
    /// Red shift.
    pub red_shift: u8,
    /// Green shift.
    pub green_shift: u8,
    /// Blue shift.
    pub blue_shift: u8,
}

impl PixelFormat {
    /// What this server advertises: little-endian `0x00RRGGBB`, the layout X servers use, so the
    /// common case needs no per-pixel conversion.
    pub const NATIVE: PixelFormat = PixelFormat {
        bits_per_pixel: 32,
        depth: 24,
        big_endian: false,
        true_colour: true,
        red_max: 255,
        green_max: 255,
        blue_max: 255,
        red_shift: 16,
        green_shift: 8,
        blue_shift: 0,
    };

    /// Serialises to the 16-byte wire form.
    pub fn to_bytes(&self) -> [u8; 16] {
        let mut b = [0u8; 16];
        b[0] = self.bits_per_pixel;
        b[1] = self.depth;
        b[2] = u8::from(self.big_endian);
        b[3] = u8::from(self.true_colour);
        b[4..6].copy_from_slice(&self.red_max.to_be_bytes());
        b[6..8].copy_from_slice(&self.green_max.to_be_bytes());
        b[8..10].copy_from_slice(&self.blue_max.to_be_bytes());
        b[10] = self.red_shift;
        b[11] = self.green_shift;
        b[12] = self.blue_shift;
        b
    }

    /// Parses the 16-byte wire form without judging it; call [`PixelFormat::validate`].
    pub fn from_bytes(b: &[u8; 16]) -> PixelFormat {
        PixelFormat {
            bits_per_pixel: b[0],
            depth: b[1],
            big_endian: b[2] != 0,
            true_colour: b[3] != 0,
            red_max: u16::from_be_bytes([b[4], b[5]]),
            green_max: u16::from_be_bytes([b[6], b[7]]),
            blue_max: u16::from_be_bytes([b[8], b[9]]),
            red_shift: b[10],
            green_shift: b[11],
            blue_shift: b[12],
        }
    }

    /// Accepts only the formats this server can produce.
    pub fn validate(&self) -> Result<(), RfbError> {
        let unsupported = |why: &str| {
            Err(RfbError::Unsupported(format!(
                "pixel format refused: {why} (only 32 bpp, depth 24, true colour, 8 bits per channel)"
            )))
        };
        if self.bits_per_pixel != 32 {
            return unsupported("bits per pixel is not 32");
        }
        if self.depth != 24 {
            return unsupported("depth is not 24");
        }
        if !self.true_colour {
            return unsupported("colour-map formats are not served");
        }
        if self.red_max != 255 || self.green_max != 255 || self.blue_max != 255 {
            return unsupported("channel maximum is not 255");
        }
        let shifts = [self.red_shift, self.green_shift, self.blue_shift];
        if shifts.iter().any(|s| !matches!(s, 0 | 8 | 16)) {
            return unsupported("channel shift is not 0, 8 or 16");
        }
        if shifts[0] == shifts[1] || shifts[0] == shifts[2] || shifts[1] == shifts[2] {
            return unsupported("channel shifts overlap");
        }
        Ok(())
    }

    /// The pixel value for one source pixel.
    #[inline]
    fn value(&self, b: u8, g: u8, r: u8) -> u32 {
        (u32::from(r) << self.red_shift)
            | (u32::from(g) << self.green_shift)
            | (u32::from(b) << self.blue_shift)
    }

    /// Appends one source pixel in full (4-byte) wire form.
    #[inline]
    fn push_pixel(&self, out: &mut Vec<u8>, b: u8, g: u8, r: u8) {
        let v = self.value(b, g, r);
        if self.big_endian {
            out.extend_from_slice(&v.to_be_bytes());
        } else {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }

    /// Appends one source pixel as a 3-byte ZRLE CPIXEL: the three significant bytes of the pixel
    /// (the first three little-endian, the last three big-endian).
    #[inline]
    pub(crate) fn push_cpixel(&self, out: &mut Vec<u8>, b: u8, g: u8, r: u8) {
        let v = self.value(b, g, r);
        if self.big_endian {
            let be = v.to_be_bytes();
            out.extend_from_slice(&be[1..]);
        } else {
            let le = v.to_le_bytes();
            out.extend_from_slice(&le[..3]);
        }
    }

    /// Converts `n` source pixels (`src` holds `n * 4` bytes of B, G, R, X) to full wire pixels.
    pub fn convert(&self, src: &[u8], out: &mut Vec<u8>) {
        if *self == PixelFormat::NATIVE {
            for px in src.chunks_exact(4) {
                out.extend_from_slice(&[px[0], px[1], px[2], 0]);
            }
            return;
        }
        for px in src.chunks_exact(4) {
            self.push_pixel(out, px[0], px[1], px[2]);
        }
    }

    /// Converts the `w` x `h` source pixels at `(x, y)` of a buffer whose rows are `stride` bytes
    /// apart, appending full wire pixels to `out`. The rectangle must lie inside the buffer.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn convert_rect(
        &self,
        src: &[u8],
        stride: usize,
        x: usize,
        y: usize,
        w: usize,
        h: usize,
        out: &mut Vec<u8>,
    ) -> Result<(), RfbError> {
        out.reserve(w * h * 4);
        for row in 0..h {
            let o = (y + row) * stride + x * 4;
            let line = src
                .get(o..o + w * 4)
                .ok_or_else(|| RfbError::Protocol("rectangle outside the capture".into()))?;
            self.convert(line, out);
        }
        Ok(())
    }

    /// Reads one full wire pixel back to `[B, G, R, 0]` (used by the test client).
    pub fn decode_pixel(&self, bytes: &[u8]) -> Option<[u8; 4]> {
        let raw: [u8; 4] = bytes.get(..4)?.try_into().ok()?;
        let v = if self.big_endian {
            u32::from_be_bytes(raw)
        } else {
            u32::from_le_bytes(raw)
        };
        Some(self.unpack(v))
    }

    /// Reads one 3-byte CPIXEL back to `[B, G, R, 0]`.
    pub fn decode_cpixel(&self, bytes: &[u8]) -> Option<[u8; 4]> {
        let c: [u8; 3] = bytes.get(..3)?.try_into().ok()?;
        let v = if self.big_endian {
            u32::from_be_bytes([0, c[0], c[1], c[2]])
        } else {
            u32::from_le_bytes([c[0], c[1], c[2], 0])
        };
        Some(self.unpack(v))
    }

    fn unpack(&self, v: u32) -> [u8; 4] {
        [
            ((v >> self.blue_shift) & 0xff) as u8,
            ((v >> self.green_shift) & 0xff) as u8,
            ((v >> self.red_shift) & 0xff) as u8,
            0,
        ]
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn native_validates_and_round_trips() {
        PixelFormat::NATIVE.validate().unwrap();
        let b = PixelFormat::NATIVE.to_bytes();
        assert_eq!(PixelFormat::from_bytes(&b), PixelFormat::NATIVE);
    }

    #[test]
    fn unsupported_formats_are_refused() {
        let base = PixelFormat::NATIVE;
        let cases = [
            PixelFormat {
                bits_per_pixel: 16,
                ..base
            },
            PixelFormat {
                bits_per_pixel: 8,
                ..base
            },
            PixelFormat { depth: 16, ..base },
            PixelFormat {
                true_colour: false,
                ..base
            },
            PixelFormat {
                red_max: 31,
                ..base
            },
            PixelFormat {
                red_shift: 24,
                ..base
            },
            PixelFormat {
                red_shift: 3,
                ..base
            },
            PixelFormat {
                red_shift: 8,
                ..base
            },
        ];
        for c in cases {
            assert!(c.validate().is_err(), "{c:?} must be refused");
        }
    }

    #[test]
    fn every_valid_permutation_and_byte_order_round_trips_pixels() {
        let perms = [
            (16, 8, 0),
            (0, 8, 16),
            (8, 16, 0),
            (0, 16, 8),
            (16, 0, 8),
            (8, 0, 16),
        ];
        let src = [10u8, 20, 30, 0xEE, 255, 0, 128, 0x11]; // B,G,R,X x2
        for (r, g, b) in perms {
            for big_endian in [false, true] {
                let f = PixelFormat {
                    big_endian,
                    red_shift: r,
                    green_shift: g,
                    blue_shift: b,
                    ..PixelFormat::NATIVE
                };
                f.validate().unwrap();
                let mut full = Vec::new();
                f.convert(&src, &mut full);
                assert_eq!(full.len(), 8);
                assert_eq!(f.decode_pixel(&full).unwrap(), [10, 20, 30, 0]);
                assert_eq!(f.decode_pixel(&full[4..]).unwrap(), [255, 0, 128, 0]);
                let mut cp = Vec::new();
                f.push_cpixel(&mut cp, 10, 20, 30);
                assert_eq!(cp.len(), 3);
                assert_eq!(f.decode_cpixel(&cp).unwrap(), [10, 20, 30, 0]);
            }
        }
    }

    #[test]
    fn native_conversion_zeroes_the_padding_byte() {
        let mut out = Vec::new();
        PixelFormat::NATIVE.convert(&[1, 2, 3, 0xFF], &mut out);
        assert_eq!(out, vec![1, 2, 3, 0]);
    }
}
