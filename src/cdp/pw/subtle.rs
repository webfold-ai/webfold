//! `crypto.subtle`: digests, HMAC, AES-GCM and PBKDF2, as the WebCrypto API names them.

use super::eval::*;
use super::host::arg;
use super::value::*;
use sha2::{Digest, Sha256, Sha384, Sha512};

fn sha1(data: &[u8]) -> Vec<u8> {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[4 * i],
                chunk[4 * i + 1],
                chunk[4 * i + 2],
                chunk[4 * i + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    h.iter().flat_map(|x| x.to_be_bytes()).collect()
}

/// `(digest function, block size)` of a hash name.
fn hash_of(name: &str) -> Option<(fn(&[u8]) -> Vec<u8>, usize)> {
    Some(match name.to_ascii_uppercase().as_str() {
        "SHA-1" => (sha1, 64),
        "SHA-256" => (|d| Sha256::digest(d).to_vec(), 64),
        "SHA-384" => (|d| Sha384::digest(d).to_vec(), 128),
        "SHA-512" => (|d| Sha512::digest(d).to_vec(), 128),
        _ => return None,
    })
}

fn hmac(hash: fn(&[u8]) -> Vec<u8>, block: usize, key: &[u8], msg: &[u8]) -> Vec<u8> {
    let mut k = if key.len() > block {
        hash(key)
    } else {
        key.to_vec()
    };
    k.resize(block, 0);
    let mut inner: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    inner.extend_from_slice(msg);
    let mut outer: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    outer.extend(hash(&inner));
    hash(&outer)
}

fn pbkdf2(
    hash: fn(&[u8]) -> Vec<u8>,
    block: usize,
    pass: &[u8],
    salt: &[u8],
    iters: u32,
    len: usize,
) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 1u32;
    while out.len() < len {
        let mut s = salt.to_vec();
        s.extend_from_slice(&i.to_be_bytes());
        let mut u = hmac(hash, block, pass, &s);
        let mut t = u.clone();
        for _ in 1..iters {
            u = hmac(hash, block, pass, &u);
            for (a, b) in t.iter_mut().zip(&u) {
                *a ^= b;
            }
        }
        out.extend(t);
        i += 1;
    }
    out.truncate(len);
    out
}

// ───────────── AES ─────────────

const SBOX: [u8; 256] = {
    // generated from the multiplicative inverse and affine transform
    let mut sbox = [0u8; 256];
    let mut p: u8 = 1;
    let mut q: u8 = 1;
    loop {
        // multiply p by 3
        p = p ^ (p << 1) ^ if p & 0x80 != 0 { 0x1B } else { 0 };
        // divide q by 3
        q ^= q << 1;
        q ^= q << 2;
        q ^= q << 4;
        if q & 0x80 != 0 {
            q ^= 0x09;
        }
        let x = q ^ q.rotate_left(1) ^ q.rotate_left(2) ^ q.rotate_left(3) ^ q.rotate_left(4);
        sbox[p as usize] = x ^ 0x63;
        if p == 1 {
            break;
        }
    }
    sbox[0] = 0x63;
    sbox
};

fn xtime(x: u8) -> u8 {
    (x << 1) ^ if x & 0x80 != 0 { 0x1B } else { 0 }
}

struct Aes {
    round_keys: Vec<[u8; 16]>,
}

impl Aes {
    fn new(key: &[u8]) -> Option<Aes> {
        let nk = key.len() / 4;
        if ![4, 6, 8].contains(&nk) || key.len() % 4 != 0 {
            return None;
        }
        let rounds = nk + 6;
        let mut w: Vec<[u8; 4]> = key.chunks(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
        let mut rcon = 1u8;
        for i in nk..4 * (rounds + 1) {
            let mut t = w[i - 1];
            if i % nk == 0 {
                t = [
                    SBOX[t[1] as usize] ^ rcon,
                    SBOX[t[2] as usize],
                    SBOX[t[3] as usize],
                    SBOX[t[0] as usize],
                ];
                rcon = xtime(rcon);
            } else if nk > 6 && i % nk == 4 {
                t = [
                    SBOX[t[0] as usize],
                    SBOX[t[1] as usize],
                    SBOX[t[2] as usize],
                    SBOX[t[3] as usize],
                ];
            }
            let p = w[i - nk];
            w.push([p[0] ^ t[0], p[1] ^ t[1], p[2] ^ t[2], p[3] ^ t[3]]);
        }
        let round_keys = w
            .chunks(4)
            .map(|c| {
                let mut rk = [0u8; 16];
                for (i, word) in c.iter().enumerate() {
                    rk[4 * i..4 * i + 4].copy_from_slice(word);
                }
                rk
            })
            .collect();
        Some(Aes { round_keys })
    }

    fn encrypt_block(&self, block: &[u8; 16]) -> [u8; 16] {
        let mut s = *block;
        let n = self.round_keys.len() - 1;
        for i in 0..16 {
            s[i] ^= self.round_keys[0][i];
        }
        for r in 1..=n {
            for b in s.iter_mut() {
                *b = SBOX[*b as usize];
            }
            // shift rows
            let t = s;
            for c in 0..4 {
                for row in 0..4 {
                    s[4 * c + row] = t[4 * ((c + row) % 4) + row];
                }
            }
            if r != n {
                for c in 0..4 {
                    let col = [s[4 * c], s[4 * c + 1], s[4 * c + 2], s[4 * c + 3]];
                    let x = col[0] ^ col[1] ^ col[2] ^ col[3];
                    for row in 0..4 {
                        s[4 * c + row] = col[row] ^ x ^ xtime(col[row] ^ col[(row + 1) % 4]);
                    }
                }
            }
            for i in 0..16 {
                s[i] ^= self.round_keys[r][i];
            }
        }
        s
    }
}

fn ghash_mul(x: u128, y: u128) -> u128 {
    let mut z = 0u128;
    let mut v = y;
    for i in 0..128 {
        if (x >> (127 - i)) & 1 == 1 {
            z ^= v;
        }
        v = if v & 1 == 1 {
            (v >> 1) ^ (0xE1u128 << 120)
        } else {
            v >> 1
        };
    }
    z
}

fn ghash(h: u128, aad: &[u8], ct: &[u8]) -> u128 {
    let mut y = 0u128;
    let mut feed = |data: &[u8]| {
        for chunk in data.chunks(16) {
            let mut b = [0u8; 16];
            b[..chunk.len()].copy_from_slice(chunk);
            y = ghash_mul(y ^ u128::from_be_bytes(b), h);
        }
    };
    feed(aad);
    feed(ct);
    let lens = ((aad.len() as u128 * 8) << 64) | (ct.len() as u128 * 8);
    ghash_mul(y ^ lens, h)
}

fn gcm_ctr(aes: &Aes, j0: [u8; 16], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut ctr = u32::from_be_bytes([j0[12], j0[13], j0[14], j0[15]]);
    for chunk in data.chunks(16) {
        ctr = ctr.wrapping_add(1);
        let mut cb = j0;
        cb[12..].copy_from_slice(&ctr.to_be_bytes());
        let ks = aes.encrypt_block(&cb);
        out.extend(chunk.iter().zip(ks.iter()).map(|(a, b)| a ^ b));
    }
    out
}

fn gcm_j0(aes: &Aes, h: u128, iv: &[u8]) -> [u8; 16] {
    if iv.len() == 12 {
        let mut j0 = [0u8; 16];
        j0[..12].copy_from_slice(iv);
        j0[15] = 1;
        j0
    } else {
        ghash(h, &[], iv).to_be_bytes()
    }
    .tap(|_| {
        let _ = aes;
    })
}

trait Tap: Sized {
    fn tap(self, f: impl FnOnce(&Self)) -> Self {
        f(&self);
        self
    }
}
impl<T> Tap for T {}

fn gcm_seal(key: &[u8], iv: &[u8], aad: &[u8], pt: &[u8], tag_len: usize) -> Option<Vec<u8>> {
    let aes = Aes::new(key)?;
    let h = u128::from_be_bytes(aes.encrypt_block(&[0u8; 16]));
    let j0 = gcm_j0(&aes, h, iv);
    let ct = gcm_ctr(&aes, j0, pt);
    let s = ghash(h, aad, &ct) ^ u128::from_be_bytes(aes.encrypt_block(&j0));
    let mut out = ct;
    out.extend_from_slice(&s.to_be_bytes()[..tag_len.min(16)]);
    Some(out)
}

fn gcm_open(key: &[u8], iv: &[u8], aad: &[u8], sealed: &[u8], tag_len: usize) -> Option<Vec<u8>> {
    if sealed.len() < tag_len {
        return None;
    }
    let (ct, tag) = sealed.split_at(sealed.len() - tag_len);
    let aes = Aes::new(key)?;
    let h = u128::from_be_bytes(aes.encrypt_block(&[0u8; 16]));
    let j0 = gcm_j0(&aes, h, iv);
    let s = (ghash(h, aad, ct) ^ u128::from_be_bytes(aes.encrypt_block(&j0))).to_be_bytes();
    if s[..tag_len] != *tag {
        return None;
    }
    Some(gcm_ctr(&aes, j0, ct))
}

impl Interp<'_> {
    pub(super) fn make_subtle(&mut self) -> V {
        V::object(vec![("%subtle", V::Bool(true))])
    }

    fn bytes_arg(&mut self, v: &V) -> Vec<u8> {
        super::webobjs::bytes_of(v)
    }

    fn array_buffer(&mut self, bytes: &[u8]) -> V {
        self.buffer_from_bytes(bytes.to_vec())
    }

    /// `{name: ...}` or a bare name string.
    fn algorithm(&mut self, a: &V) -> R<(String, V)> {
        match a {
            V::Str(s) => Ok((s.to_string(), V::Undef)),
            V::Obj(_) => {
                let n = self.get_member(a, "name")?;
                Ok((self.to_str(&n)?.to_ascii_uppercase(), a.clone()))
            }
            _ => self.type_error("Algorithm: Unrecognized name"),
        }
    }

    fn hash_name(&mut self, alg: &V) -> R<String> {
        let h = self.get_member(alg, "hash")?;
        match &h {
            V::Undef => Ok("SHA-256".into()),
            V::Str(s) => Ok(s.to_string()),
            _ => {
                let n = self.get_member(&h, "name")?;
                self.to_str(&n)
            }
        }
    }

    fn make_key(&mut self, kind: &str, alg: V, usages: V, extractable: bool, raw: &[u8]) -> V {
        let k = V::object(vec![
            ("type", V::str("secret")),
            ("extractable", V::Bool(extractable)),
            ("algorithm", alg),
            ("usages", usages),
        ]);
        let data = self.bytes_array(raw);
        k.set_own("%keydata", data);
        k.set_own("%kind", V::str(kind));
        k
    }

    pub(super) fn subtle_method(&mut self, name: &str, args: &[V]) -> R<Option<V>> {
        let fail = |me: &mut Self, msg: &str| -> R<Option<V>> {
            let e = me.make_error("OperationError", msg);
            Ok(Some(me.promise_rejected(e)))
        };
        Ok(match name {
            "digest" => {
                let (alg, _) = self.algorithm(&arg(args, 0))?;
                let data = self.bytes_arg(&arg(args, 1));
                match hash_of(&alg) {
                    Some((h, _)) => {
                        let b = self.array_buffer(&h(&data));
                        Some(self.promise_resolved(b))
                    }
                    None => return fail(self, "Algorithm: Unrecognized name"),
                }
            }
            "importKey" => {
                let format = self.to_str(&arg(args, 0))?;
                let (alg, algv) = self.algorithm(&arg(args, 2))?;
                if format != "raw" {
                    return fail(self, "Unsupported key format");
                }
                let raw = self.bytes_arg(&arg(args, 1));
                let algobj = V::object(vec![("name", V::str(&alg))]);
                if alg == "HMAC" {
                    let h = self.hash_name(&algv)?;
                    algobj.set_own("hash", V::object(vec![("name", V::str(&h))]));
                    algobj.set_own("length", V::Num(raw.len() as f64 * 8.0));
                } else if alg == "AES-GCM" || alg == "AES-CBC" || alg == "AES-CTR" {
                    algobj.set_own("length", V::Num(raw.len() as f64 * 8.0));
                }
                let k = self.make_key(&alg, algobj, arg(args, 4), arg(args, 3).truthy(), &raw);
                Some(self.promise_resolved(k))
            }
            "generateKey" => {
                let (alg, algv) = self.algorithm(&arg(args, 0))?;
                let len_bits = match algv.own("length") {
                    Some(V::Num(n)) => n as usize,
                    _ => 256,
                };
                let mut raw = vec![
                    0u8;
                    if alg == "HMAC" && algv.own("length").is_none() {
                        64
                    } else {
                        len_bits / 8
                    }
                ];
                let buf = self.bytes_array(&raw);
                let r = self
                    .crypto_static("getRandomValues", &[buf])?
                    .unwrap_or(V::Undef);
                raw = self.bytes_arg(&r);
                let algobj = V::object(vec![
                    ("name", V::str(&alg)),
                    ("length", V::Num(raw.len() as f64 * 8.0)),
                ]);
                if alg == "HMAC" {
                    let h = self.hash_name(&algv)?;
                    algobj.set_own("hash", V::object(vec![("name", V::str(&h))]));
                }
                let k = self.make_key(&alg, algobj, arg(args, 2), arg(args, 1).truthy(), &raw);
                Some(self.promise_resolved(k))
            }
            "exportKey" => {
                let key = arg(args, 1);
                if !key.own("extractable").is_some_and(|v| v.truthy()) {
                    let e = self.make_error("InvalidAccessError", "key is not extractable");
                    return Ok(Some(self.promise_rejected(e)));
                }
                let raw = self.bytes_arg(&key.own("%keydata").unwrap_or(V::Undef));
                let b = self.array_buffer(&raw);
                Some(self.promise_resolved(b))
            }
            "sign" | "verify" => {
                let key = arg(args, 1);
                let raw = self.bytes_arg(&key.own("%keydata").unwrap_or(V::Undef));
                let alg = key.own("algorithm").unwrap_or(V::Undef);
                let h = self.hash_name(&alg)?;
                let Some((hf, block)) = hash_of(&h) else {
                    return fail(self, "unsupported hash");
                };
                if name == "sign" {
                    let mac = hmac(hf, block, &raw, &self.bytes_arg(&arg(args, 2)));
                    let b = self.array_buffer(&mac);
                    Some(self.promise_resolved(b))
                } else {
                    let sig = self.bytes_arg(&arg(args, 2));
                    let mac = hmac(hf, block, &raw, &self.bytes_arg(&arg(args, 3)));
                    Some(self.promise_resolved(V::Bool(mac == sig)))
                }
            }
            "encrypt" | "decrypt" => {
                let (alg, algv) = self.algorithm(&arg(args, 0))?;
                if alg != "AES-GCM" {
                    return fail(self, "Unsupported algorithm");
                }
                let key = self.bytes_arg(&arg(args, 1).own("%keydata").unwrap_or(V::Undef));
                let iv_v = self.get_member(&algv, "iv")?;
                let iv = self.bytes_arg(&iv_v);
                let aad_v = self.get_member(&algv, "additionalData")?;
                let aad = if matches!(aad_v, V::Undef) {
                    Vec::new()
                } else {
                    self.bytes_arg(&aad_v)
                };
                let tag_bits = match self.get_member(&algv, "tagLength")? {
                    V::Num(n) => n as usize,
                    _ => 128,
                };
                let data = self.bytes_arg(&arg(args, 2));
                let out = if name == "encrypt" {
                    gcm_seal(&key, &iv, &aad, &data, tag_bits / 8)
                } else {
                    gcm_open(&key, &iv, &aad, &data, tag_bits / 8)
                };
                match out {
                    Some(o) => {
                        let b = self.array_buffer(&o);
                        Some(self.promise_resolved(b))
                    }
                    None => {
                        return fail(
                            self,
                            "The operation failed for an operation-specific reason",
                        )
                    }
                }
            }
            "deriveBits" => {
                let (alg, algv) = self.algorithm(&arg(args, 0))?;
                if alg != "PBKDF2" {
                    return fail(self, "Unsupported algorithm");
                }
                let pass = self.bytes_arg(&arg(args, 1).own("%keydata").unwrap_or(V::Undef));
                let salt_v = self.get_member(&algv, "salt")?;
                let salt = self.bytes_arg(&salt_v);
                let iters = match self.get_member(&algv, "iterations")? {
                    V::Num(n) => n as u32,
                    _ => 1,
                };
                let h = self.hash_name(&algv)?;
                let Some((hf, block)) = hash_of(&h) else {
                    return fail(self, "unsupported hash");
                };
                let bits = match arg(args, 2) {
                    V::Num(n) => n as usize,
                    _ => 256,
                };
                let out = pbkdf2(hf, block, &pass, &salt, iters, bits / 8);
                let b = self.array_buffer(&out);
                Some(self.promise_resolved(b))
            }
            _ => None,
        })
    }
}
