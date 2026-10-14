// Adapted from lexmount/moli (MIT OR Apache-2.0). Original copyright Moli contributors.
//! Primitives for Chromium's Linux and macOS cookie encryption (`v10`/`v11` values).
//!
//! The scheme is AES-128-CBC with PKCS#7 padding and an IV of sixteen ASCII spaces. The 16-byte
//! key comes from PBKDF2-HMAC-SHA1 over a password with the salt `saltysalt`. The primitives are
//! the RustCrypto `aes`, `cbc`, `pbkdf2`, `hmac` and `sha1` crates; this module only fixes the
//! parameters and the padding check.

use aes::Aes128;
use anyhow::{anyhow, bail, Result};

use crate::html_extract::algebra::cookie_pkcs7_body_len;
use cbc::cipher::{block_padding::NoPadding, BlockDecryptMut, KeyIvInit};

/// Chromium's IV for the CBC scheme: sixteen spaces.
pub(super) const CHROMIUM_CBC_IV: [u8; 16] = [b' '; 16];

/// Salt for Chromium's PBKDF2 key derivation.
const CHROMIUM_SALT: &[u8] = b"saltysalt";

/// Password for the Linux `v10` key: the built-in `peanuts` used when no keyring is available.
pub(super) const LINUX_V10_PASSWORD: &[u8] = b"peanuts";

/// PBKDF2 iteration count on Linux (one round).
pub(super) const LINUX_ITERATIONS: u32 = 1;

/// PBKDF2 iteration count on macOS (1003 rounds).
pub(super) const MACOS_ITERATIONS: u32 = 1003;

/// PBKDF2 iteration count of the empty-password fallback key (one round).
const EMPTY_KEY_ITERATIONS: u32 = 1;

/// Derive the 16-byte AES-128 key Chromium uses for the CBC scheme from `password`.
pub(super) fn chromium_aes128_key(password: &[u8], iterations: u32) -> [u8; 16] {
    let mut key = [0_u8; 16];
    pbkdf2_hmac_sha1(password, CHROMIUM_SALT, iterations, &mut key);
    key
}

/// PBKDF2-HMAC-SHA1 (RFC 8018) filling `out`.
pub(super) fn pbkdf2_hmac_sha1(password: &[u8], salt: &[u8], iterations: u32, out: &mut [u8]) {
    pbkdf2::pbkdf2_hmac::<sha1::Sha1>(password, salt, iterations, out);
}

/// Decrypt AES-128-CBC without removing padding. `data` must be a whole number of 16-byte blocks.
pub(super) fn aes128_cbc_decrypt_raw(
    key: &[u8; 16],
    iv: &[u8; 16],
    data: &[u8],
) -> Result<Vec<u8>> {
    if data.is_empty() || data.len() % 16 != 0 {
        bail!(
            "AES-128-CBC ciphertext must be a non-empty multiple of 16 bytes; got {}",
            data.len()
        );
    }
    let mut buffer = data.to_vec();
    let plain = cbc::Decryptor::<Aes128>::new(key.into(), iv.into())
        .decrypt_padded_mut::<NoPadding>(&mut buffer)
        .map_err(|_| anyhow!("AES-128-CBC decryption failed"))?;
    Ok(plain.to_vec())
}

/// Decrypt a Chromium CBC value under the provider's key, as `Encryptor::Key::Decrypt` does:
/// the body is the provider key's plaintext once its PKCS#7 padding validates. When it does not,
/// the same ciphertext is decrypted under the empty-password key (crbug.com/40055416) and that
/// plaintext's padding must validate instead. Each attempt's padding is decided by
/// [`cookie_pkcs7_body_len`].
pub(super) fn chromium_cbc_decrypt(key: &[u8; 16], data: &[u8]) -> Result<Vec<u8>> {
    let under_key = aes128_cbc_decrypt_raw(key, &CHROMIUM_CBC_IV, data)?;
    if let Some(body) = pkcs7_body(under_key) {
        return Ok(body);
    }
    let empty_key = chromium_aes128_key(b"", EMPTY_KEY_ITERATIONS);
    let under_empty = aes128_cbc_decrypt_raw(&empty_key, &CHROMIUM_CBC_IV, data)?;
    pkcs7_body(under_empty).ok_or_else(|| {
        anyhow!("invalid PKCS#7 padding under the provider key and under the empty-password key")
    })
}

/// The body of `plain` with its PKCS#7 padding removed, or `None` when the padding is invalid.
/// The length decision is [`cookie_pkcs7_body_len`]: the last octet is the pad, and `run` counts
/// the trailing octets equal to it.
fn pkcs7_body(mut plain: Vec<u8>) -> Option<Vec<u8>> {
    let last = plain.last().copied().unwrap_or(0);
    let run = plain.iter().rev().take_while(|&&byte| byte == last).count() as u64;
    let (valid, body_len) = cookie_pkcs7_body_len(plain.len() as u64, last, run);
    if !valid {
        return None;
    }
    plain.truncate(body_len as usize);
    Some(plain)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cbc::cipher::BlockEncryptMut;

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).expect("hex"))
            .collect()
    }

    /// NIST SP 800-38A F.2.2 (CBC-AES128.Decrypt), all four blocks.
    #[test]
    fn aes128_cbc_matches_nist_sp800_38a_f22() {
        let key: [u8; 16] = hex("2b7e151628aed2a6abf7158809cf4f3c").try_into().unwrap();
        let iv: [u8; 16] = hex("000102030405060708090a0b0c0d0e0f").try_into().unwrap();
        let ciphertext = hex(concat!(
            "7649abac8119b246cee98e9b12e9197d",
            "5086cb9b507219ee95db113a917678b2",
            "73bed6b8e3c1743b7116e69e22229516",
            "3ff1caa1681fac09120eca307586e1a7",
        ));
        let plaintext = aes128_cbc_decrypt_raw(&key, &iv, &ciphertext).unwrap();
        assert_eq!(
            plaintext,
            hex(concat!(
                "6bc1bee22e409f96e93d7e117393172a",
                "ae2d8a571e03ac9c9eb76fac45af8e51",
                "30c81c46a35ce411e5fbc1191a0a52ef",
                "f69f2445df4f9b17ad2b417be66c3710",
            ))
        );
    }

    /// RFC 6070 PBKDF2-HMAC-SHA1 vectors (c = 1, 2, 4096 and the 25-byte case).
    #[test]
    fn pbkdf2_hmac_sha1_matches_rfc6070() {
        let mut out = [0_u8; 20];
        pbkdf2_hmac_sha1(b"password", b"salt", 1, &mut out);
        assert_eq!(
            out.to_vec(),
            hex("0c60c80f961f0e71f3a9b524af6012062fe037a6")
        );
        pbkdf2_hmac_sha1(b"password", b"salt", 2, &mut out);
        assert_eq!(
            out.to_vec(),
            hex("ea6c014dc72d6f8ccd1ed92ace1d41f0d8de8957")
        );
        pbkdf2_hmac_sha1(b"password", b"salt", 4096, &mut out);
        assert_eq!(
            out.to_vec(),
            hex("4b007901b765489abead49d926f721d065a429c1")
        );
        let mut long = [0_u8; 25];
        pbkdf2_hmac_sha1(
            b"passwordPASSWORDpassword",
            b"saltSALTsaltSALTsaltSALTsaltSALTsalt",
            4096,
            &mut long,
        );
        assert_eq!(
            long.to_vec(),
            hex("3d2eec4fe41c849b80c8d83662c0e44a8b291a964cf2f07038")
        );
    }

    /// The Linux `v10` key is PBKDF2-HMAC-SHA1("peanuts", "saltysalt", 1, 16).
    #[test]
    fn linux_v10_key_is_derived_from_peanuts() {
        let key = chromium_aes128_key(LINUX_V10_PASSWORD, LINUX_ITERATIONS);
        assert_eq!(key.to_vec(), hex("fd621fe5a2b402539dfa147ca9272778"));
    }

    #[test]
    fn chromium_cbc_round_trip_strips_pkcs7_padding() {
        let key = chromium_aes128_key(b"pw", 1);
        // "cookie" padded to one block with 10 bytes of 0x0a, encrypted under the fixed IV.
        let mut block = b"cookie".to_vec();
        block.extend_from_slice(&[10_u8; 10]);
        let iv = [b' '; 16];
        let encryptor = cbc::Encryptor::<Aes128>::new((&key).into(), (&iv).into());
        let mut buffer = block.clone();
        let ciphertext = encryptor
            .encrypt_padded_mut::<NoPadding>(&mut buffer, 16)
            .unwrap()
            .to_vec();
        assert_eq!(chromium_cbc_decrypt(&key, &ciphertext).unwrap(), b"cookie");
    }

    #[test]
    fn chromium_cbc_rejects_pad_above_sixteen_and_short_runs() {
        let key = chromium_aes128_key(b"pw", 1);
        let iv = [b' '; 16];
        // Final octet 17: above the block size, never valid.
        let mut above = b"abcdefghijklmno".to_vec();
        above.push(17);
        // Final octet 3 with only one octet of value 3 before it: a short run, never valid.
        let mut short = b"abcdefghijklm".to_vec();
        short.extend_from_slice(&[2, 3, 3]);
        for block in [above, short] {
            let mut buffer = block.clone();
            let encryptor = cbc::Encryptor::<Aes128>::new((&key).into(), (&iv).into());
            let ciphertext = encryptor
                .encrypt_padded_mut::<NoPadding>(&mut buffer, 16)
                .unwrap()
                .to_vec();
            let error = format!("{:#}", chromium_cbc_decrypt(&key, &ciphertext).unwrap_err());
            assert!(error.contains("PKCS#7"), "{error}");
        }
    }

    #[test]
    fn chromium_cbc_rejects_bad_padding_and_lengths() {
        let key = chromium_aes128_key(b"pw", 1);
        assert!(chromium_cbc_decrypt(&key, &[0_u8; 15]).is_err());
        assert!(chromium_cbc_decrypt(&key, &[]).is_err());
        // Last byte 0 is never valid PKCS#7.
        let mut block = b"cookie".to_vec();
        block.extend_from_slice(&[0_u8; 10]);
        let iv = [b' '; 16];
        let encryptor = cbc::Encryptor::<Aes128>::new((&key).into(), (&iv).into());
        let ciphertext = encryptor
            .encrypt_padded_mut::<NoPadding>(&mut block, 16)
            .unwrap()
            .to_vec();
        let error = format!("{:#}", chromium_cbc_decrypt(&key, &ciphertext).unwrap_err());
        assert!(error.contains("padding"), "{error}");
    }
}
