//! Source-object CARv1 profile: exact raw bytes, deterministic DRISL root,
//! SHA-256 CIDs, bounded archives and strict canonical verification.
use anyhow::{Context, Result, ensure};
use dasl::cid::{Cid as DaslCid, Codec};
use iroh_car::{CarHeader, CarReader, CarWriter};
use serde::Serialize;
use std::io::Cursor;

pub mod masl;

pub const MAX_ARCHIVE: usize = 4_000_000;
const MAX_LABEL: usize = 1024;

#[derive(Serialize)]
struct Manifest<'a> {
    schema: &'static str,
    source_key: &'a str,
    scope: &'a str,
    bytes: usize,
    content: DaslCid,
}

#[derive(Debug)]
pub struct Artifact {
    pub bytes: Vec<u8>,
    pub root: DaslCid,
    pub content: DaslCid,
}

fn ipld(cid: DaslCid) -> Result<cid::Cid> {
    Ok(cid::Cid::read_bytes(Cursor::new(cid.as_bytes()))?)
}

pub async fn pack(source_key: &str, scope: &str, data: &[u8]) -> Result<Artifact> {
    for label in [source_key, scope] {
        ensure!(!label.is_empty() && label.len() <= MAX_LABEL && !label.chars().any(char::is_control), "invalid label");
    }
    ensure!(data.len() <= MAX_ARCHIVE - 4096, "split source into bounded parts first");
    let content = DaslCid::digest_sha2(Codec::Raw, data);
    let manifest = dasl::drisl::to_vec(&Manifest {
        schema: "webfold.source-object.v1", source_key, scope, bytes: data.len(), content,
    })?;
    let root = DaslCid::digest_sha2(Codec::Drisl, &manifest);
    let mut writer = CarWriter::new(CarHeader::new_v1(vec![ipld(root)?]), Vec::new());
    writer.write(ipld(root)?, &manifest).await?;
    writer.write(ipld(content)?, data).await?;
    let bytes = writer.finish().await?;
    ensure!(bytes.len() <= MAX_ARCHIVE, "archive size exceeds 4 MB");
    Ok(Artifact {bytes, root, content})
}

// Strict framing before invoking the upstream reader. Reject truncated or
// nonminimal varints, extra frames, oversized sections and partial payloads.
fn frame<'a>(input: &mut &'a [u8]) -> Result<&'a [u8]> {
    let mut n = 0usize;
    for i in 0..4 {
        let (&b, rest) = input.split_first().context("truncated frame length")?;
        *input = rest;
        n |= usize::from(b & 127) << (7 * i);
        if b & 128 == 0 {
            ensure!(i == 0 || b != 0, "nonminimal length");
            ensure!(n > 0 && n <= MAX_ARCHIVE && n <= input.len(), "invalid frame size");
            let (body, rest) = input.split_at(n);
            *input = rest;
            return Ok(body);
        }
    }
    anyhow::bail!("oversized length prefix")
}

/// Verify against the source identity and root obtained from an authenticated
/// catalog. Scope is a label, not authorization. No arbitrary paths are opened.
pub async fn verify(source_key: &str, scope: &str, expected_root: &str, archive: &[u8]) -> Result<Artifact> {
    ensure!(archive.len() <= MAX_ARCHIVE, "archive exceeds limit");
    let mut input = archive;
    frame(&mut input)?;
    frame(&mut input)?;
    let raw = frame(&mut input)?;
    ensure!(input.is_empty(), "unexpected trailing data");
    ensure!(raw.len() >= 36, "missing raw CID");
    let data = &raw[36..];
    let expected = pack(source_key, scope, data).await?;
    ensure!(expected.root.to_string() == expected_root, "root CID mismatch");
    // Exact reconstruction validates the header, manifest, all CID bytes and
    // payload hashes without deserializing attacker-controlled manifest fields.
    ensure!(archive == expected.bytes.as_slice(), "noncanonical or corrupt archive");
    let mut reader = CarReader::new(Cursor::new(archive)).await?;
    ensure!(reader.header().roots() == [ipld(expected.root)?], "header root mismatch");
    let (root, _) = reader.next_block().await?.context("missing root")?;
    let (content, payload) = reader.next_block().await?.context("missing payload")?;
    ensure!(root == ipld(expected.root)? && content == ipld(expected.content)? && payload == data, "reader mismatch");
    ensure!(reader.next_block().await?.is_none(), "unexpected block");
    Ok(expected)
}

/// Return exact source bytes only after strict verification.
pub async fn unpack<'a>(source_key: &str, scope: &str, expected_root: &str, archive: &'a [u8]) -> Result<&'a [u8]> {
    verify(source_key, scope, expected_root, archive).await?;
    let mut input = archive;
    frame(&mut input)?;
    frame(&mut input)?;
    Ok(&frame(&mut input)?[36..])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn round_trip_and_tamper() {
        let a = pack("test/object", "test", b"foo").await.unwrap();
        assert_eq!(a.content.to_string(), "bafkreibme22gw2h7y2h7tg2fhqotaqjucnbc24deqo72b6mkl2egezxhvy");
        let root = a.root.to_string();
        assert_eq!(root, "bafyreicaro7bc4fqwuscxymxq2vhu4ifw5xy3jjn4rbazbt5a7scxc5jn4");
        verify("test/object", "test", &root, &a.bytes).await.unwrap();
        assert_eq!(unpack("test/object", "test", &root, &a.bytes).await.unwrap(), b"foo");
        assert!(verify("test/object", "other", &root, &a.bytes).await.is_err());
        let mut bad = a.bytes.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(verify("test/object", "test", &root, &bad).await.is_err());
        for n in [0, 1, a.bytes.len()-1] {
            assert!(verify("test/object", "test", &root, &a.bytes[..n]).await.is_err());
        }
        let mut bad = a.bytes;
        bad.push(128);
        assert!(verify("test/object", "test", &root, &bad).await.is_err());
    }

    #[tokio::test]
    async fn limits() {
        assert!(pack("a", "b", &vec![0; MAX_ARCHIVE]).await.is_err());
        assert!(pack("", "b", b"x").await.is_err());
    }
}
