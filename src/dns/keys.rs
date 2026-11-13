//! DKIM key strength. A DKIM `p=` value is a base64 SubjectPublicKeyInfo (RFC 6376 §3.6.1). This
//! module decodes it and walks the DER to read the key size. It reads public, non-secret fields
//! only, and it never validates a signature.

#[cfg(feature = "native")]
use std::net::SocketAddr;

/// Decodes standard base64 (RFC 4648 §4). Whitespace is ignored, and padding is optional.
pub fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buffer: u32 = 0;
    let mut bits = 0u32;
    for c in input.bytes() {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            other => return Err(format!("byte {other:#04x} is not base64")),
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Ok(out)
}

/// One DER element: its tag and its content bytes.
fn read_tlv(data: &[u8]) -> Result<(u8, &[u8], &[u8]), String> {
    let tag = *data.first().ok_or("DER element is empty")?;
    let first_len = *data.get(1).ok_or("DER length is missing")?;
    let (len, header) = if first_len < 0x80 {
        (usize::from(first_len), 2)
    } else {
        let n = usize::from(first_len & 0x7f);
        if n == 0 || n > 4 {
            return Err("DER length form is not supported".to_string());
        }
        let bytes = data.get(2..2 + n).ok_or("DER length is truncated")?;
        let len = bytes
            .iter()
            .fold(0usize, |acc, b| (acc << 8) | usize::from(*b));
        (len, 2 + n)
    };
    let end = header + len;
    let content = data
        .get(header..end)
        .ok_or("DER content runs past the key data")?;
    Ok((tag, content, &data[end..]))
}

/// Bit length of an unsigned big-endian integer, ignoring leading zero bytes.
fn integer_bits(bytes: &[u8]) -> u32 {
    let trimmed: &[u8] = {
        let first = bytes.iter().position(|b| *b != 0).unwrap_or(bytes.len());
        &bytes[first..]
    };
    match trimmed.first() {
        None => 0,
        Some(first) => (trimmed.len() as u32 - 1) * 8 + (8 - first.leading_zeros()),
    }
}

const OID_RSA: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];
const OID_ED25519: &[u8] = &[0x2b, 0x65, 0x70];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyInfo {
    /// `rsa` or `ed25519`.
    pub algorithm: String,
    /// Key size in bits. Fixed at 256 for Ed25519.
    pub bits: u32,
    /// `weak`, `adequate` or `strong`.
    pub strength: &'static str,
    pub note: String,
}

fn rsa_strength(bits: u32) -> (&'static str, String) {
    if bits < 1024 {
        (
            "weak",
            format!("{bits}-bit RSA is below 1024 bits and should be rotated now"),
        )
    } else if bits < 2048 {
        (
            "adequate",
            format!("{bits}-bit RSA meets the 1024-bit minimum; 2048 is recommended"),
        )
    } else {
        ("strong", format!("{bits}-bit RSA"))
    }
}

/// Reads the key size from a DKIM `p=` value. The `k=` tag selects the algorithm, and the key bytes
/// are checked against the SubjectPublicKeyInfo structure for that algorithm.
pub fn key_strength(p_value: &str, key_type: &str) -> Result<KeyInfo, String> {
    let spki = base64_decode(p_value)?;
    let (outer_tag, outer, _) = read_tlv(&spki)?;
    if outer_tag != 0x30 {
        return Err("public key is not a DER SEQUENCE".to_string());
    }
    let (alg_tag, alg, rest) = read_tlv(outer)?;
    if alg_tag != 0x30 {
        return Err("AlgorithmIdentifier is not a SEQUENCE".to_string());
    }
    let (oid_tag, oid, _) = read_tlv(alg)?;
    if oid_tag != 0x06 {
        return Err("AlgorithmIdentifier has no OID".to_string());
    }
    let (bits_tag, bits, _) = read_tlv(rest)?;
    if bits_tag != 0x03 || bits.is_empty() {
        return Err("public key is not a BIT STRING".to_string());
    }
    let key_bytes = &bits[1..]; // first byte is the count of unused bits, always 0 here

    if oid == OID_RSA {
        if !key_type.eq_ignore_ascii_case("rsa") {
            return Err(format!("k={key_type} but the key is RSA"));
        }
        let (seq_tag, seq, _) = read_tlv(key_bytes)?;
        if seq_tag != 0x30 {
            return Err("RSA public key is not a SEQUENCE".to_string());
        }
        let (mod_tag, modulus, _) = read_tlv(seq)?;
        if mod_tag != 0x02 {
            return Err("RSA modulus is not an INTEGER".to_string());
        }
        let size = integer_bits(modulus);
        let (strength, note) = rsa_strength(size);
        return Ok(KeyInfo {
            algorithm: "rsa".to_string(),
            bits: size,
            strength,
            note,
        });
    }
    if oid == OID_ED25519 {
        if !key_type.eq_ignore_ascii_case("ed25519") {
            return Err(format!("k={key_type} but the key is Ed25519"));
        }
        if key_bytes.len() != 32 {
            return Err(format!("Ed25519 key is {} bytes, not 32", key_bytes.len()));
        }
        return Ok(KeyInfo {
            algorithm: "ed25519".to_string(),
            bits: 256,
            strength: "strong",
            note: "Ed25519 (256-bit)".to_string(),
        });
    }
    Err("public key algorithm is neither RSA nor Ed25519".to_string())
}

/// Reads the DKIM key for `selector` at `domain` and reports its strength. `None` when there is no
/// DKIM record for that selector.
#[cfg(feature = "native")]
pub async fn dkim_key_at(
    server: SocketAddr,
    domain: &str,
    selector: &str,
) -> Result<Option<KeyInfo>, String> {
    let txt = super::txt_at(server, &format!("{selector}._domainkey.{domain}")).await?;
    let Some(record) = txt.iter().find(|t| t.contains("p=")) else {
        return Ok(None);
    };
    let key_type = super::mail::tag_value(record, "k")
        .filter(|k| !k.is_empty())
        .unwrap_or("rsa");
    let p = super::mail::tag_value(record, "p").unwrap_or("");
    if p.is_empty() {
        return Err("key is revoked (empty p=)".to_string());
    }
    key_strength(p, key_type).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        if content.len() < 0x80 {
            out.push(content.len() as u8);
        } else if content.len() < 0x100 {
            out.extend([0x81, content.len() as u8]);
        } else {
            out.extend([0x82, (content.len() >> 8) as u8, content.len() as u8]);
        }
        out.extend_from_slice(content);
        out
    }

    fn base64_encode(bytes: &[u8]) -> String {
        const ALPHA: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let b = [
                chunk[0],
                *chunk.get(1).unwrap_or(&0),
                *chunk.get(2).unwrap_or(&0),
            ];
            let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
            for i in 0..4 {
                if i <= chunk.len() {
                    out.push(ALPHA[((n >> (18 - 6 * i)) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    /// A SubjectPublicKeyInfo for an RSA modulus of `modulus_bytes` bytes, with the high bit set so
    /// the bit length is exact. The key is synthetic: the structure is real, the numbers are not.
    fn rsa_spki(modulus_bytes: usize) -> String {
        let mut modulus = vec![0xffu8; modulus_bytes];
        modulus[0] = 0xc3;
        let mut integer = vec![0u8];
        integer.extend_from_slice(&modulus);
        let mut rsa_key = tlv(0x02, &integer);
        rsa_key.extend(tlv(0x02, &[0x01, 0x00, 0x01]));
        let mut bit_string = vec![0u8];
        bit_string.extend(tlv(0x30, &rsa_key));
        // AlgorithmIdentifier = SEQUENCE { rsaEncryption OID, NULL }.
        let mut alg_content = tlv(0x06, OID_RSA);
        alg_content.extend(tlv(0x05, &[]));
        let mut spki_content = tlv(0x30, &alg_content);
        spki_content.extend(tlv(0x03, &bit_string));
        base64_encode(&tlv(0x30, &spki_content))
    }

    #[test]
    fn base64_round_trips_and_ignores_whitespace() {
        let data = b"any carnal pleas";
        assert_eq!(base64_decode(&base64_encode(data)).unwrap(), data);
        assert_eq!(base64_decode("YW55\r\n IGNh").unwrap(), b"any ca");
        assert!(base64_decode("***").is_err());
    }

    #[test]
    fn rsa_2048_is_strong() {
        let info = key_strength(&rsa_spki(256), "rsa").unwrap();
        assert_eq!(info.algorithm, "rsa");
        assert_eq!(info.bits, 2048);
        assert_eq!(info.strength, "strong");
    }

    #[test]
    fn rsa_1024_is_adequate_and_512_is_weak() {
        let adequate = key_strength(&rsa_spki(128), "rsa").unwrap();
        assert_eq!((adequate.bits, adequate.strength), (1024, "adequate"));
        let weak = key_strength(&rsa_spki(64), "rsa").unwrap();
        assert_eq!((weak.bits, weak.strength), (512, "weak"));
    }

    #[test]
    fn ed25519_is_recognised_by_oid_and_is_strong() {
        let alg = tlv(0x30, &tlv(0x06, OID_ED25519));
        let mut bits = vec![0u8];
        bits.extend([7u8; 32]);
        let spki = tlv(0x30, &[alg, tlv(0x03, &bits)].concat());
        let info = key_strength(&base64_encode(&spki), "ed25519").unwrap();
        assert_eq!(info.algorithm, "ed25519");
        assert_eq!(info.strength, "strong");
        assert!(
            key_strength(&base64_encode(&spki), "rsa").is_err(),
            "k=rsa must not describe an Ed25519 key"
        );
    }

    #[test]
    fn malformed_keys_are_errors_not_guesses() {
        assert!(key_strength(&base64_encode(&[0x30, 0x05, 0x01]), "rsa").is_err());
        assert!(key_strength("not base64!", "rsa").is_err());
    }
}
