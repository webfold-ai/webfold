//! The first ZRLE tile encoder this crate had, kept verbatim as the oracle for the faster one in
//! `zrle.rs`: the two must produce the same bytes for every tile.
#![allow(clippy::needless_range_loop)]

use crate::pixel::PixelFormat;

const MAX_PALETTE: usize = 16;

pub(crate) fn pixel_at(src: &[u8], w: usize, x: usize, y: usize) -> [u8; 3] {
    let i = (y * w + x) * 4;
    [src[i], src[i + 1], src[i + 2]]
}

fn run_len_bytes(len: usize) -> usize {
    (len - 1) / 255 + 1
}

fn push_run_len(out: &mut Vec<u8>, len: usize) {
    let mut rest = len - 1;
    while rest >= 255 {
        out.push(255);
        rest -= 255;
    }
    out.push(rest as u8);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn reference_encode_tile(
    fmt: &PixelFormat,
    src: &[u8],
    stride_px: usize,
    tx: usize,
    ty: usize,
    tw: usize,
    th: usize,
    out: &mut Vec<u8>,
) {
    // Gather the tile's pixels, its palette (capped) and its runs.
    let mut px: Vec<[u8; 3]> = Vec::with_capacity(tw * th);
    for y in 0..th {
        for x in 0..tw {
            px.push(pixel_at(src, stride_px, tx + x, ty + y));
        }
    }
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut too_many = false;
    for p in &px {
        if !palette.contains(p) {
            if palette.len() == MAX_PALETTE {
                too_many = true;
                break;
            }
            palette.push(*p);
        }
    }
    let n = px.len();
    let cp = 3usize;

    if !too_many && palette.len() == 1 {
        out.push(1);
        fmt.push_cpixel(out, palette[0][0], palette[0][1], palette[0][2]);
        return;
    }

    // Runs of equal pixels over the tile in row-major order.
    let mut runs: Vec<(usize, usize)> = Vec::new(); // (start index, length)
    let mut i = 0;
    while i < n {
        let mut j = i + 1;
        while j < n && px[j] == px[i] {
            j += 1;
        }
        runs.push((i, j - i));
        i = j;
    }

    let raw_size = 1 + n * cp;
    let plain_rle_size = 1 + runs
        .iter()
        .map(|&(_, l)| cp + run_len_bytes(l))
        .sum::<usize>();
    let (packed_size, palette_rle_size, bits) = if too_many {
        (usize::MAX, usize::MAX, 0)
    } else {
        let k = palette.len();
        let bits = match k {
            2 => 1,
            3..=4 => 2,
            _ => 4,
        };
        let row_bytes = (tw * bits).div_ceil(8);
        let packed = 1 + k * cp + row_bytes * th;
        let prle = 1
            + k * cp
            + runs
                .iter()
                .map(|&(_, l)| if l == 1 { 1 } else { 1 + run_len_bytes(l) })
                .sum::<usize>();
        (packed, prle, bits)
    };

    let best = raw_size
        .min(plain_rle_size)
        .min(packed_size)
        .min(palette_rle_size);
    if best == packed_size {
        let k = palette.len();
        out.push(k as u8);
        for c in &palette {
            fmt.push_cpixel(out, c[0], c[1], c[2]);
        }
        for y in 0..th {
            let mut acc = 0u8;
            let mut nbits = 0usize;
            for x in 0..tw {
                let p = px[y * tw + x];
                let idx = palette.iter().position(|c| *c == p).unwrap_or(0) as u8;
                acc = (acc << bits) | idx;
                nbits += bits;
                if nbits == 8 {
                    out.push(acc);
                    acc = 0;
                    nbits = 0;
                }
            }
            if nbits > 0 {
                out.push(acc << (8 - nbits));
            }
        }
    } else if best == palette_rle_size {
        out.push(128 + palette.len() as u8);
        for c in &palette {
            fmt.push_cpixel(out, c[0], c[1], c[2]);
        }
        for &(start, len) in &runs {
            let idx = palette.iter().position(|c| *c == px[start]).unwrap_or(0) as u8;
            if len == 1 {
                out.push(idx);
            } else {
                out.push(idx | 0x80);
                push_run_len(out, len);
            }
        }
    } else if best == plain_rle_size {
        out.push(128);
        for &(start, len) in &runs {
            let c = px[start];
            fmt.push_cpixel(out, c[0], c[1], c[2]);
            push_run_len(out, len);
        }
    } else {
        out.push(0);
        for c in &px {
            fmt.push_cpixel(out, c[0], c[1], c[2]);
        }
    }
}
