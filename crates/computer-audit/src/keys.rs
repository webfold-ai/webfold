//! Signing keys for anchors, in the C2SP signed-note key encoding (the one `bedrock`'s
//! `signed_note` binding uses): Ed25519, signature type byte `0x01`, key id =
//! `SHA-256(name || 0x0A || 0x01 || public key)[..4]`.
//!
//! **The private key must not live where the audit log lives.** [`KeyProvider`] is the seam: the
//! development provider ([`FileKeyProvider`]) reads a `0600` file and refuses a path inside the
//! directories it is told to keep away from; production is a signer in another trust domain (see
//! `docs/desktop/computers/audit.md`: a `kleis` `sec` secret fetched at start is the minimum; a remote
//! signing service that never hands the key over is the target). Only the *public* key is needed to
//! verify.

use crate::error::AuditError;
use crate::fsutil::{private_open, require_private_file, resolve, sync_dir};
use crate::util::{b64_decode, b64_encode};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use sha2::{Digest as _, Sha256};
use std::io::Write;
use std::path::Path;
use zeroize::Zeroizing;

/// The signature type byte for Ed25519 in signed-note keys.
pub(crate) const SIG_TYPE_ED25519: u8 = 0x01;
/// The default key name written into notes.
pub const DEFAULT_KEY_NAME: &str = "computer-audit-anchor";

fn check_name(name: &str) -> Result<(), AuditError> {
    if name.is_empty()
        || name.len() > 64
        || name
            .chars()
            .any(|c| c.is_whitespace() || c == '+' || c.is_control())
    {
        return Err(AuditError::Key(
            "key name must be 1..=64 characters without whitespace or '+'".into(),
        ));
    }
    Ok(())
}

pub(crate) fn key_id(name: &str, public: &[u8; 32]) -> u32 {
    let mut h = Sha256::new();
    h.update(name.as_bytes());
    h.update([b'\n', SIG_TYPE_ED25519]);
    h.update(public);
    let d = h.finalize();
    u32::from_be_bytes([d[0], d[1], d[2], d[3]])
}

/// A public key the verifier trusts to have signed anchors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifierKey {
    name: String,
    id: u32,
    public: [u8; 32],
}

impl VerifierKey {
    /// A trusted key from its name and raw public key.
    pub fn new(name: &str, public: [u8; 32]) -> Result<Self, AuditError> {
        check_name(name)?;
        VerifyingKey::from_bytes(&public)
            .map_err(|_| AuditError::Key("not a valid Ed25519 public key".into()))?;
        Ok(Self {
            name: name.to_string(),
            id: key_id(name, &public),
            public,
        })
    }

    /// Parses the encoded form `name+<8 hex>+base64(0x01 || public key)`.
    pub fn parse(text: &str) -> Result<Self, AuditError> {
        let bad = |m: &str| AuditError::Key(format!("malformed verifier key: {m}"));
        let text = text.trim();
        let (name, rest) = text.split_once('+').ok_or_else(|| bad("no name"))?;
        let (id_hex, b64) = rest.split_once('+').ok_or_else(|| bad("no key id"))?;
        if id_hex.len() != 8 {
            return Err(bad("key id must be 8 hex digits"));
        }
        let id = u32::from_str_radix(id_hex, 16).map_err(|_| bad("key id is not hex"))?;
        let raw = b64_decode(b64).ok_or_else(|| bad("key is not base64"))?;
        let (ty, key) = raw.split_first().ok_or_else(|| bad("empty key"))?;
        if *ty != SIG_TYPE_ED25519 {
            return Err(bad("unsupported signature type"));
        }
        let public: [u8; 32] = key
            .try_into()
            .map_err(|_| bad("public key must be 32 bytes"))?;
        let k = Self::new(name, public)?;
        if k.id != id {
            return Err(bad("key id does not match the key"));
        }
        Ok(k)
    }

    /// The encoded form (`name+id+base64`).
    pub fn encode(&self) -> String {
        let mut raw = vec![SIG_TYPE_ED25519];
        raw.extend_from_slice(&self.public);
        format!("{}+{:08x}+{}", self.name, self.id, b64_encode(&raw))
    }

    /// The key name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The 4-byte key id.
    pub fn id(&self) -> u32 {
        self.id
    }

    /// The raw public key.
    pub fn public_key(&self) -> [u8; 32] {
        self.public
    }

    pub(crate) fn verify(&self, msg: &[u8], sig: &[u8]) -> bool {
        let Ok(vk) = VerifyingKey::from_bytes(&self.public) else {
            return false;
        };
        let Ok(sig) = Signature::from_slice(sig) else {
            return false;
        };
        // Strict: rejects small-order keys and non-canonical signatures.
        vk.verify_strict(msg, &sig).is_ok()
    }
}

/// A signature together with the identity of the key that made it. A provider that can change its
/// key at run time (rotation, a remote signer that was re-provisioned) must report both in one
/// call, or a note could carry one key's name and another key's signature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedMessage {
    /// The key name written into the note.
    pub name: String,
    /// The public key that made the signature.
    pub public: [u8; 32],
    /// The Ed25519 signature.
    pub signature: [u8; 64],
}

/// Something that signs anchors with a key the Computer cannot read.
pub trait KeyProvider: Send + Sync {
    /// The key name written into notes.
    fn name(&self) -> String;
    /// The public key.
    fn public_key(&self) -> [u8; 32];
    /// Signs `message`.
    fn sign(&self, message: &[u8]) -> Result<[u8; 64], AuditError>;
    /// Signs `message` and says which key did, atomically. The default composes the three methods
    /// above, which is only correct for a provider whose key never changes; one that can switch
    /// keys overrides this.
    fn sign_identified(&self, message: &[u8]) -> Result<SignedMessage, AuditError> {
        Ok(SignedMessage {
            name: self.name(),
            public: self.public_key(),
            signature: self.sign(message)?,
        })
    }
    /// The matching verifier key.
    fn verifier(&self) -> Result<VerifierKey, AuditError> {
        VerifierKey::new(&self.name(), self.public_key())
    }
}

/// A provider whose key can be replaced while the process runs: the seam for rotation in the
/// middle of a Computer's life. Every anchor is signed by whichever key is current at that
/// instant, and carries that key's name and id, so a verifier with the rotation chain accepts the
/// whole series.
pub struct SwitchableKeyProvider {
    current: std::sync::RwLock<std::sync::Arc<dyn KeyProvider>>,
}

impl std::fmt::Debug for SwitchableKeyProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SwitchableKeyProvider")
            .field("current", &self.current().name())
            .finish()
    }
}

impl SwitchableKeyProvider {
    /// Starts with `first`.
    pub fn new(first: std::sync::Arc<dyn KeyProvider>) -> Self {
        Self {
            current: std::sync::RwLock::new(first),
        }
    }

    fn current(&self) -> std::sync::Arc<dyn KeyProvider> {
        self.current
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Makes `next` the signing key from now on; returns the key it replaced.
    pub fn switch(&self, next: std::sync::Arc<dyn KeyProvider>) -> std::sync::Arc<dyn KeyProvider> {
        let mut g = self.current.write().unwrap_or_else(|p| p.into_inner());
        std::mem::replace(&mut *g, next)
    }
}

impl KeyProvider for SwitchableKeyProvider {
    fn name(&self) -> String {
        self.current().name()
    }

    fn public_key(&self) -> [u8; 32] {
        self.current().public_key()
    }

    fn sign(&self, message: &[u8]) -> Result<[u8; 64], AuditError> {
        self.current().sign(message)
    }

    fn sign_identified(&self, message: &[u8]) -> Result<SignedMessage, AuditError> {
        self.current().sign_identified(message)
    }

    fn verifier(&self) -> Result<VerifierKey, AuditError> {
        self.current().verifier()
    }
}

/// An in-process Ed25519 key. Used by [`FileKeyProvider`] and by tests.
pub struct SoftKey {
    name: String,
    key: SigningKey,
}

impl std::fmt::Debug for SoftKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SoftKey")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl SoftKey {
    /// A fresh key from the OS entropy source.
    pub fn generate(name: &str) -> Result<Self, AuditError> {
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).map_err(|_| AuditError::Key("no OS randomness".into()))?;
        let k = Self::from_seed(name, seed);
        zeroize::Zeroize::zeroize(&mut seed);
        k
    }

    /// A key from its 32-byte seed.
    pub fn from_seed(name: &str, seed: [u8; 32]) -> Result<Self, AuditError> {
        check_name(name)?;
        Ok(Self {
            name: name.to_string(),
            key: SigningKey::from_bytes(&seed),
        })
    }

    /// The private key in signed-note signer encoding: `PRIVATE+KEY+name+id+base64(0x01 || seed)`.
    pub fn encode_private(&self) -> Zeroizing<String> {
        let mut raw = Zeroizing::new(vec![SIG_TYPE_ED25519]);
        raw.extend_from_slice(&self.key.to_bytes());
        let id = key_id(&self.name, &self.key.verifying_key().to_bytes());
        Zeroizing::new(format!(
            "PRIVATE+KEY+{}+{:08x}+{}",
            self.name,
            id,
            b64_encode(&raw)
        ))
    }

    /// Parses [`SoftKey::encode_private`].
    pub fn parse_private(text: &str) -> Result<Self, AuditError> {
        let bad = |m: &str| AuditError::Key(format!("malformed signer key: {m}"));
        let rest = text
            .trim()
            .strip_prefix("PRIVATE+KEY+")
            .ok_or_else(|| bad("missing PRIVATE+KEY+ prefix"))?;
        let (name, rest) = rest.split_once('+').ok_or_else(|| bad("no name"))?;
        let (id_hex, b64) = rest.split_once('+').ok_or_else(|| bad("no key id"))?;
        let raw = Zeroizing::new(b64_decode(b64).ok_or_else(|| bad("key is not base64"))?);
        let (ty, seed) = raw.split_first().ok_or_else(|| bad("empty key"))?;
        if *ty != SIG_TYPE_ED25519 {
            return Err(bad("unsupported signature type"));
        }
        let seed: Zeroizing<[u8; 32]> =
            Zeroizing::new(<[u8; 32]>::try_from(seed).map_err(|_| bad("seed must be 32 bytes"))?);
        let k = Self::from_seed(name, *seed)?;
        let id = u32::from_str_radix(id_hex, 16).map_err(|_| bad("key id is not hex"))?;
        if id != key_id(&k.name, &k.key.verifying_key().to_bytes()) {
            return Err(bad("key id does not match the key"));
        }
        Ok(k)
    }
}

impl KeyProvider for SoftKey {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn public_key(&self) -> [u8; 32] {
        self.key.verifying_key().to_bytes()
    }

    fn sign(&self, message: &[u8]) -> Result<[u8; 64], AuditError> {
        Ok(self.key.sign(message).to_bytes())
    }
}

/// The development key provider: a `0600` file holding [`SoftKey::encode_private`], read once.
/// The key then lives in this process's memory, so this protects against an attacker who can
/// write the audit directory, not against one who owns the gateway process.
#[derive(Debug)]
pub struct FileKeyProvider(SoftKey);

impl FileKeyProvider {
    /// Loads the key at `path`, refusing a file other users can read, and refusing a path inside
    /// any of `keep_away` (the audit and anchor directories: a key next to the data it protects
    /// protects nothing).
    pub fn load(path: &Path, keep_away: &[&Path]) -> Result<Self, AuditError> {
        let resolved = resolve(path).map_err(|e| AuditError::io(path, e))?;
        for dir in keep_away {
            let d = resolve(dir).map_err(|e| AuditError::io(*dir, e))?;
            if resolved.starts_with(&d) {
                return Err(AuditError::Key(format!(
                    "the signing key {} lies inside {}: keep it in another trust domain",
                    path.display(),
                    dir.display()
                )));
            }
        }
        require_private_file(path)?;
        let text =
            Zeroizing::new(std::fs::read_to_string(path).map_err(|e| AuditError::io(path, e))?);
        Ok(Self(SoftKey::parse_private(&text)?))
    }

    /// Generates a key and writes it to `path` (`0600`, must not exist), returning the provider.
    pub fn create(path: &Path, name: &str) -> Result<Self, AuditError> {
        let key = SoftKey::generate(name)?;
        let mut f = private_open(false)
            .create_new(true)
            .open(path)
            .map_err(|e| AuditError::io(path, e))?;
        f.write_all(key.encode_private().as_bytes())
            .and_then(|()| f.write_all(b"\n"))
            .and_then(|()| f.sync_all())
            .map_err(|e| AuditError::io(path, e))?;
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            sync_dir(parent).map_err(|e| AuditError::io(parent, e))?;
        }
        Ok(Self(key))
    }
}

impl KeyProvider for FileKeyProvider {
    fn name(&self) -> String {
        self.0.name()
    }

    fn public_key(&self) -> [u8; 32] {
        self.0.public_key()
    }

    fn sign(&self, message: &[u8]) -> Result<[u8; 64], AuditError> {
        self.0.sign(message)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip_and_bind_name_and_id() {
        let k = SoftKey::from_seed("test-key", [7; 32]).unwrap();
        let v = k.verifier().unwrap();
        assert_eq!(VerifierKey::parse(&v.encode()).unwrap(), v);
        let k2 = SoftKey::parse_private(&k.encode_private()).unwrap();
        assert_eq!(k2.public_key(), k.public_key());
        // The id binds the name: a renamed key does not parse.
        let renamed = v.encode().replacen("test-key", "other-key", 1);
        assert!(VerifierKey::parse(&renamed).is_err());
        assert!(VerifierKey::parse("x").is_err());
        assert!(VerifierKey::parse("a+b+c").is_err());
        assert!(SoftKey::parse_private("not a key").is_err());
        assert!(SoftKey::from_seed("has space", [0; 32]).is_err());
        assert!(SoftKey::from_seed("has+plus", [0; 32]).is_err());
    }

    #[test]
    fn signatures_verify_only_under_the_right_key_and_message() {
        let k = SoftKey::from_seed("a", [1; 32]).unwrap();
        let other = SoftKey::from_seed("a", [2; 32]).unwrap();
        let sig = k.sign(b"hello").unwrap();
        let v = k.verifier().unwrap();
        assert!(v.verify(b"hello", &sig));
        assert!(!v.verify(b"hellp", &sig));
        assert!(!other.verifier().unwrap().verify(b"hello", &sig));
        assert!(!v.verify(b"hello", &sig[..63]));
    }

    #[test]
    fn signed_note_spec_example_key_id_is_reproduced() {
        // The well-known C2SP/Go sumdb example key: the verifier key id is derived exactly this way.
        let v = VerifierKey::parse(
            "PeterNeumann+c74f20a3+ARpc2QcUPDhMQegwxbzhKqiBfsVkmqq/LDE4izWy10TW",
        )
        .unwrap();
        assert_eq!(v.id(), 0xc74f_20a3);
        assert_eq!(
            v.encode(),
            "PeterNeumann+c74f20a3+ARpc2QcUPDhMQegwxbzhKqiBfsVkmqq/LDE4izWy10TW"
        );
    }

    #[test]
    fn the_file_provider_refuses_loose_permissions_and_keys_inside_the_data_directory() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let key = dir.path().join("keys/anchor.key");
        std::fs::create_dir_all(key.parent().unwrap()).unwrap();
        let created = FileKeyProvider::create(&key, DEFAULT_KEY_NAME).unwrap();
        let loaded = FileKeyProvider::load(&key, &[]).unwrap();
        assert_eq!(loaded.public_key(), created.public_key());
        // Inside a forbidden directory.
        let data = dir.path().join("keys");
        assert!(matches!(
            FileKeyProvider::load(&key, &[&data]),
            Err(AuditError::Key(_))
        ));
        // A different directory is fine.
        FileKeyProvider::load(&key, &[&dir.path().join("audit")]).unwrap();
        // Loose permissions.
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o640)).unwrap();
        assert!(matches!(
            FileKeyProvider::load(&key, &[]),
            Err(AuditError::InsecurePermissions { .. })
        ));
        // Creating over an existing file is refused.
        assert!(FileKeyProvider::create(&key, "x").is_err());
    }
}
