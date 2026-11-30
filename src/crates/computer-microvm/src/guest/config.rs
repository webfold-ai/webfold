//! The boot configuration the host hands the guest on a private, read-only block device.
//!
//! The session key must not reach the workload, so it does not travel on the kernel command line
//! (`/proc/cmdline` is world-readable). It sits in the first 4 KiB of a small raw drive whose
//! device node is `root:disk 0660`; the agent reads it once at boot. The workload runs as another
//! user and is not in the `disk` group.

use crate::proto::{from_hex, KEY_LEN};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::io::Read;
use std::path::Path;

/// Size of the configuration block the host writes and the guest reads.
pub const BLOCK_LEN: usize = 4096;
/// The configuration format version this build understands.
pub const CONFIG_VERSION: u32 = 1;

/// How the guest leaves when asked to shut down.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExitMode {
    /// `reboot(2)` restart. With `reboot=k` on the kernel command line Firecracker treats the
    /// keyboard-controller reset as the end of the microVM; it has no ACPI power-off on x86.
    Reset,
    /// `reboot(2)` power-off (ACPI S5): cloud-hypervisor and QEMU-based guests.
    Poweroff,
}

/// What the host tells the guest. Strictly parsed: unknown fields are an error.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GuestConfig {
    /// Format version.
    pub v: u32,
    /// Session key, 64 hex digits.
    pub key: String,
    /// Screen width.
    pub width: u16,
    /// Screen height.
    pub height: u16,
    /// The vsock port the agent listens on.
    pub port: u32,
    /// User id of the workload and the display server.
    pub uid: u32,
    /// Group id of the workload and the display server.
    pub gid: u32,
    /// Whether the host wired a network device (opt-in mode). When false the agent insists the
    /// guest has none.
    pub network: bool,
    /// Writable scratch areas are mounted `noexec`.
    pub scratch_noexec: bool,
    /// How to leave on shutdown.
    pub exit: ExitMode,
}

/// A configuration the guest refuses.
#[derive(Debug, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "guest configuration: {}", self.0)
    }
}

impl std::error::Error for ConfigError {}

impl GuestConfig {
    /// Serialises into the fixed-size block (JSON padded with NULs).
    pub fn to_block(&self) -> Result<Vec<u8>, ConfigError> {
        let mut json = serde_json::to_vec(self).map_err(|e| ConfigError(e.to_string()))?;
        if json.len() >= BLOCK_LEN {
            return Err(ConfigError("configuration does not fit the block".into()));
        }
        json.resize(BLOCK_LEN, 0);
        Ok(json)
    }

    /// Parses and validates a block (or any buffer up to `BLOCK_LEN`).
    pub fn from_block(block: &[u8]) -> Result<GuestConfig, ConfigError> {
        if block.len() > BLOCK_LEN {
            return Err(ConfigError("block is larger than expected".into()));
        }
        let end = block.iter().position(|b| *b == 0).unwrap_or(block.len());
        let cfg: GuestConfig = serde_json::from_slice(&block[..end])
            .map_err(|e| ConfigError(format!("not valid: {e}")))?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Reads the first `BLOCK_LEN` bytes of `path` (a block device or a file).
    pub fn read(path: &Path) -> Result<GuestConfig, ConfigError> {
        let mut f = std::fs::File::open(path)
            .map_err(|e| ConfigError(format!("cannot open {}: {e}", path.display())))?;
        let mut buf = vec![0u8; BLOCK_LEN];
        let mut got = 0;
        while got < buf.len() {
            match f.read(&mut buf[got..]) {
                Ok(0) => break,
                Ok(n) => got += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(ConfigError(format!("read {}: {e}", path.display()))),
            }
        }
        buf.truncate(got);
        GuestConfig::from_block(&buf)
    }

    /// Bounds and format checks.
    pub fn validate(&self) -> Result<(), ConfigError> {
        let bad = |m: &str| Err(ConfigError(m.to_string()));
        if self.v != CONFIG_VERSION {
            return bad("unsupported configuration version");
        }
        if self.session_key().is_none() {
            return bad("key must be 64 hex digits");
        }
        if !(320..=4096).contains(&self.width) || !(200..=4096).contains(&self.height) {
            return bad("screen size out of range");
        }
        if self.port == 0 || self.port == u32::MAX {
            return bad("port out of range");
        }
        Ok(())
    }

    /// The decoded session key.
    pub fn session_key(&self) -> Option<[u8; KEY_LEN]> {
        from_hex::<KEY_LEN>(&self.key)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn sample() -> GuestConfig {
        GuestConfig {
            v: CONFIG_VERSION,
            key: "ab".repeat(KEY_LEN),
            width: 1280,
            height: 800,
            port: 10240,
            uid: 1000,
            gid: 1000,
            network: false,
            scratch_noexec: true,
            exit: ExitMode::Reset,
        }
    }

    #[test]
    fn block_round_trips() {
        let c = sample();
        let b = c.to_block().unwrap();
        assert_eq!(b.len(), BLOCK_LEN);
        assert_eq!(GuestConfig::from_block(&b).unwrap(), c);
    }

    #[test]
    fn bad_configurations_are_refused() {
        let mut c = sample();
        c.key = "zz".repeat(KEY_LEN);
        assert!(GuestConfig::from_block(&c.to_block().unwrap()).is_err());
        let mut c = sample();
        c.key = "ab".repeat(KEY_LEN - 1);
        assert!(GuestConfig::from_block(&c.to_block().unwrap()).is_err());
        let mut c = sample();
        c.width = 10;
        assert!(GuestConfig::from_block(&c.to_block().unwrap()).is_err());
        let mut c = sample();
        c.v = 2;
        assert!(GuestConfig::from_block(&c.to_block().unwrap()).is_err());
        let mut c = sample();
        c.port = 0;
        assert!(GuestConfig::from_block(&c.to_block().unwrap()).is_err());
        assert!(GuestConfig::from_block(b"").is_err());
        assert!(GuestConfig::from_block(&[0; BLOCK_LEN]).is_err());
        assert!(GuestConfig::from_block(&vec![b'{'; BLOCK_LEN + 1]).is_err());
        // Unknown fields are an error, not ignored.
        let mut v = serde_json::to_value(sample()).unwrap();
        v["extra"] = serde_json::json!(1);
        assert!(GuestConfig::from_block(&serde_json::to_vec(&v).unwrap()).is_err());
    }
}
