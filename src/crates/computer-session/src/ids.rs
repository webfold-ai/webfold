//! Tenant and Computer identifiers.

use std::fmt;

/// Longest tenant id.
pub const MAX_TENANT_LEN: usize = 64;

/// Why an identifier was rejected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IdError(pub &'static str);

impl fmt::Display for IdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for IdError {}

/// A tenant identifier: 1 to 64 characters of `[A-Za-z0-9._:@-]`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TenantId(String);

impl TenantId {
    /// Validates and wraps `s`.
    pub fn new(s: &str) -> Result<Self, IdError> {
        if s.is_empty() || s.len() > MAX_TENANT_LEN {
            return Err(IdError("tenant id must be 1 to 64 characters"));
        }
        if !s
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'@' | b'-'))
        {
            return Err(IdError("tenant id has a disallowed character"));
        }
        Ok(Self(s.to_string()))
    }

    /// The id as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TenantId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A Computer identifier: `cmp_` followed by 32 lowercase hex digits (128 random bits).
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ComputerId(String);

impl ComputerId {
    /// A fresh random id.
    pub fn random() -> Result<Self, IdError> {
        let mut b = [0u8; 16];
        getrandom::fill(&mut b).map_err(|_| IdError("no randomness available"))?;
        Ok(Self(format!("cmp_{}", hex(&b))))
    }

    /// Parses an id from untrusted text.
    pub fn parse(s: &str) -> Result<Self, IdError> {
        let rest = s.strip_prefix("cmp_").ok_or(IdError("bad computer id"))?;
        if rest.len() != 32 || !rest.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(IdError("bad computer id"));
        }
        Ok(Self(s.to_string()))
    }

    /// The id as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ComputerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Lowercase hex of `bytes`.
pub fn hex(bytes: &[u8]) -> String {
    const H: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(char::from(H[usize::from(b >> 4)]));
        s.push(char::from(H[usize::from(b & 15)]));
    }
    s
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn tenant_ids_are_validated() {
        assert!(TenantId::new("acme-1").is_ok());
        assert!(TenantId::new("a@b.c:d_e").is_ok());
        for bad in ["", "a b", "a/b", "../x", "a\n", "é", &"x".repeat(65)] {
            assert!(TenantId::new(bad).is_err(), "{bad:?}");
        }
        assert!(TenantId::new(&"x".repeat(64)).is_ok());
    }

    #[test]
    fn computer_ids_are_random_and_parse_strictly() {
        let a = ComputerId::random().unwrap();
        let b = ComputerId::random().unwrap();
        assert_ne!(a, b);
        assert_eq!(ComputerId::parse(a.as_str()).unwrap(), a);
        for bad in [
            "",
            "cmp_",
            "cmp_XYZ",
            "x_00000000000000000000000000000000",
            "cmp_0000000000000000000000000000000G",
            "cmp_../../etc/passwd",
        ] {
            assert!(ComputerId::parse(bad).is_err(), "{bad:?}");
        }
    }
}
