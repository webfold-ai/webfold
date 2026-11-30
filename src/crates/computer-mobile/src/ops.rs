//! The device operations that are gated and audited.
//!
//! Every value here is validated at construction and cannot hold a shell string: a package name is
//! `[A-Za-z][A-Za-z0-9_]*` segments joined by dots, an APK is named by its SHA-256 and never by a
//! path, a URL is `http`/`https` with a plain host and a short, conservative character set, a
//! rotation is `0..=3`. The backend turns them into device commands from a closed vocabulary
//! (`computer-mobile::adb`'s `AdbCmd`); no raw shell is reachable from any token scope.

use crate::kind::{DisplayInfo, Rotation};
use std::fmt;

/// The SHA-256 of an APK, as the platform's APK store knows it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct ApkDigest(pub [u8; 32]);

impl ApkDigest {
    /// Parses 64 lower-case hex digits.
    pub fn parse(hex: &str) -> Option<Self> {
        let b = hex.as_bytes();
        if b.len() != 64 {
            return None;
        }
        let mut out = [0u8; 32];
        for (i, pair) in b.chunks_exact(2).enumerate() {
            let v = |c: u8| match c {
                b'0'..=b'9' => Some(c - b'0'),
                b'a'..=b'f' => Some(c - b'a' + 10),
                _ => None,
            };
            *out.get_mut(i)? = (v(pair[0])? << 4) | v(pair[1])?;
        }
        Some(Self(out))
    }

    /// Lower-case hex.
    pub fn to_hex(&self) -> String {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut s = String::with_capacity(64);
        for b in self.0 {
            s.push(char::from(HEX[usize::from(b >> 4)]));
            s.push(char::from(HEX[usize::from(b & 15)]));
        }
        s
    }
}

impl fmt::Debug for ApkDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ApkDigest({})", self.to_hex())
    }
}

/// An Android application id such as `com.example.app`.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PackageName(String);

impl PackageName {
    /// Longest accepted name.
    pub const MAX_LEN: usize = 255;

    /// Validates: at least two dot-separated segments, each `[A-Za-z][A-Za-z0-9_]*`.
    pub fn parse(s: &str) -> Option<Self> {
        if s.is_empty() || s.len() > Self::MAX_LEN {
            return None;
        }
        let mut segments = 0;
        for seg in s.split('.') {
            let mut chars = seg.chars();
            let first = chars.next()?;
            if !first.is_ascii_alphabetic() || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                return None;
            }
            segments += 1;
        }
        (segments >= 2).then(|| Self(s.to_string()))
    }

    /// The name.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A URL a device may be asked to open: `http` or `https`, a plain DNS host, an optional port, and
/// a path, query and fragment drawn from a conservative character set.
///
/// Only [`SafeUrl::scheme`] and [`SafeUrl::host`] are ever audited. The query can carry secrets and
/// is never logged.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct SafeUrl {
    text: String,
    scheme_len: usize,
    host_range: (usize, usize),
}

impl SafeUrl {
    /// Longest accepted URL.
    pub const MAX_LEN: usize = 2048;

    /// Validates a URL. Rejects userinfo (`https://good@evil`), IP literals in brackets, spaces,
    /// control characters, quotes, backslashes, backticks, `$`, `;`, parentheses and any
    /// non-ASCII byte.
    pub fn parse(input: &str) -> Option<Self> {
        if input.is_empty() || input.len() > Self::MAX_LEN || !input.is_ascii() {
            return None;
        }
        let allowed = |c: char| {
            c.is_ascii_alphanumeric()
                || matches!(
                    c,
                    '-' | '.'
                        | '_'
                        | '~'
                        | ':'
                        | '/'
                        | '?'
                        | '#'
                        | '@'
                        | '&'
                        | '='
                        | '+'
                        | '%'
                        | ','
                )
        };
        if !input.chars().all(allowed) {
            return None;
        }
        let lower_scheme_end = input.find("://")?;
        let scheme = input.get(..lower_scheme_end)?.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return None;
        }
        let rest_start = lower_scheme_end + 3;
        let rest = input.get(rest_start..)?;
        let authority_len = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = rest.get(..authority_len)?;
        if authority.contains('@') {
            return None;
        }
        let (host, port) = match authority.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        };
        if let Some(p) = port {
            let n: u32 = p.parse().ok()?;
            if p.is_empty() || p.len() > 5 || n == 0 || n > 65535 {
                return None;
            }
        }
        if host.is_empty() || host.len() > 253 {
            return None;
        }
        for label in host.split('.') {
            let b = label.as_bytes();
            if b.is_empty()
                || b.len() > 63
                || b[0] == b'-'
                || b[b.len() - 1] == b'-'
                || !b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'-')
            {
                return None;
            }
        }
        // `%` must start a valid escape.
        let bytes = input.as_bytes();
        for (i, c) in bytes.iter().enumerate() {
            if *c == b'%' {
                let ok = bytes.get(i + 1).is_some_and(u8::is_ascii_hexdigit)
                    && bytes.get(i + 2).is_some_and(u8::is_ascii_hexdigit);
                if !ok {
                    return None;
                }
            }
        }
        let mut text = String::with_capacity(input.len());
        text.push_str(&scheme);
        text.push_str("://");
        let host_start = text.len();
        text.push_str(&host.to_ascii_lowercase());
        let host_end = text.len();
        text.push_str(input.get(rest_start + host.len()..)?);
        Some(Self {
            scheme_len: scheme.len(),
            host_range: (host_start, host_end),
            text,
        })
    }

    /// `http` or `https`.
    pub fn scheme(&self) -> &str {
        &self.text[..self.scheme_len]
    }

    /// The lower-cased host, without the port.
    pub fn host(&self) -> &str {
        &self.text[self.host_range.0..self.host_range.1]
    }

    /// The full URL (scheme and host lower-cased). **Not for logs.**
    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl fmt::Debug for SafeUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never the query.
        write!(f, "SafeUrl({}://{})", self.scheme(), self.host())
    }
}

/// A gated, audited operation on a device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceOp {
    /// Lock the display to a rotation.
    Rotate(Rotation),
    /// Install an APK the platform's store holds under this digest.
    Install(ApkDigest),
    /// Open a URL in the device's default handler.
    OpenUrl(SafeUrl),
    /// Wipe one app's data.
    ClearState(PackageName),
    /// Take the device's networks down (`true`) or bring them back.
    SetNetwork {
        /// Offline when true.
        offline: bool,
    },
}

impl DeviceOp {
    /// The audit event kind this operation is recorded as.
    pub fn audit_kind(&self) -> &'static str {
        match self {
            DeviceOp::Rotate(_) => "device_rotated",
            DeviceOp::Install(_) => "app_installed",
            DeviceOp::OpenUrl(_) => "url_opened",
            DeviceOp::ClearState(_) => "state_cleared",
            DeviceOp::SetNetwork { .. } => "network_set",
        }
    }

    /// The detail recorded with the event. Never a URL query, never typed text.
    pub fn audit_detail(&self) -> String {
        match self {
            DeviceOp::Rotate(r) => format!("rotation={}", r.quarter_turns()),
            DeviceOp::Install(d) => format!("digest={}", d.to_hex()),
            DeviceOp::OpenUrl(u) => format!("scheme={} host={}", u.scheme(), u.host()),
            DeviceOp::ClearState(p) => format!("package={}", p.as_str()),
            DeviceOp::SetNetwork { offline } => format!("offline={offline}"),
        }
    }
}

/// What the network looks like after a toggle, read back from the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NetworkState {
    /// Every network is down.
    pub offline: bool,
}

/// What an operation did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceReceipt {
    /// The display after a rotation, read back.
    Display(DisplayInfo),
    /// An APK was installed.
    Installed,
    /// The URL was handed to the device.
    UrlOpened,
    /// The app's data was cleared.
    StateCleared,
    /// The network state, read back. The toggle only counts when the read-back agrees.
    Network(NetworkState),
}

/// Why an operation failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceError {
    /// This device cannot do that.
    Unsupported,
    /// The device is not booted.
    NotBooted,
    /// The platform holds no APK with that digest.
    UnknownApk,
    /// The operation ran but the device did not confirm the result (a network toggle whose
    /// read-back disagrees or cannot be read). Reported as unavailable, never as success.
    Unconfirmed,
    /// The device is unreachable.
    Unavailable(String),
    /// The device refused or the command failed.
    Failed(String),
}

impl fmt::Display for DeviceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DeviceError::Unsupported => f.write_str("unsupported"),
            DeviceError::NotBooted => f.write_str("device not booted"),
            DeviceError::UnknownApk => f.write_str("unknown apk digest"),
            DeviceError::Unconfirmed => f.write_str("the device did not confirm the change"),
            DeviceError::Unavailable(m) => write!(f, "device unavailable: {m}"),
            DeviceError::Failed(m) => write!(f, "device command failed: {m}"),
        }
    }
}

impl std::error::Error for DeviceError {}

/// The control plane of a device. Implementations may block (an install takes seconds): callers
/// never hold the Computer's lock across a call.
pub trait DeviceCtl: Send + Sync {
    /// The display as it is now, read from the device.
    fn display(&self) -> Result<DisplayInfo, DeviceError>;

    /// Performs one operation.
    fn apply(&self, op: &DeviceOp) -> Result<DeviceReceipt, DeviceError>;
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn digests_are_64_lowercase_hex() {
        let h = "ab".repeat(32);
        assert_eq!(ApkDigest::parse(&h).unwrap().to_hex(), h);
        for bad in [
            "",
            "AB",
            &"AB".repeat(32),
            &"ab".repeat(31),
            &"zz".repeat(32),
            &format!("{h}0"),
        ] {
            assert!(ApkDigest::parse(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn package_names_are_dotted_identifiers() {
        for ok in ["com.example.app", "a.b", "com.Example_1.x9"] {
            assert!(PackageName::parse(ok).is_some(), "{ok}");
        }
        for bad in [
            "",
            "single",
            ".a.b",
            "a..b",
            "a.b.",
            "1a.b",
            "a.1b",
            "a-b.c",
            "a.b;ls",
            "a.b c",
            "a.b$(id)",
            "a.b\n",
            "-r.a.b",
            "a.b/c",
            "a.b'c",
            &format!("a.{}", "b".repeat(300)),
        ] {
            assert!(PackageName::parse(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn urls_are_plain_http_with_a_plain_host() {
        let u = SafeUrl::parse("HTTPS://Example.COM:8443/a/b?q=1&r=%20x#frag").unwrap();
        assert_eq!(u.scheme(), "https");
        assert_eq!(u.host(), "example.com");
        assert_eq!(u.as_str(), "https://example.com:8443/a/b?q=1&r=%20x#frag");
        assert_eq!(format!("{u:?}"), "SafeUrl(https://example.com)");
        assert!(SafeUrl::parse("http://a.b").is_some());
    }

    #[test]
    fn hostile_urls_are_refused() {
        let long = format!("https://a.b/{}", "x".repeat(2100));
        for bad in [
            "",
            "file:///data/data/x",
            "javascript:alert(1)",
            "content://x/y",
            "intent://x#Intent;end",
            "ftp://a.b",
            "https://",
            "https:///path",
            "https://good.com@evil.com/",
            "https://[::1]/",
            "https://a b.com/",
            "https://a.com/\"; reboot; \"",
            "https://a.com/`id`",
            "https://a.com/$(id)",
            "https://a.com/;rm",
            "https://a.com/'x",
            "https://a.com/\\x",
            "https://a.com/(x)",
            "https://a.com/\n",
            "https://a.com/%zz",
            "https://a.com/%2",
            "https://a.com:0/",
            "https://a.com:99999/",
            "https://a.com:/",
            "https://-a.com/",
            "https://a..com/",
            "https://ex\u{e9}mple.com/",
            "https://a.com/*",
            "https://a.com/|x",
            "https://a.com/<x>",
            "https://a.com/{x}",
            "https://a.com/!x",
            &long,
        ] {
            assert!(SafeUrl::parse(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn audit_details_never_carry_a_query_or_text() {
        let u = DeviceOp::OpenUrl(SafeUrl::parse("https://x.example/p?token=SECRET#f").unwrap());
        assert_eq!(u.audit_kind(), "url_opened");
        assert_eq!(u.audit_detail(), "scheme=https host=x.example");
        assert!(!u.audit_detail().contains("SECRET"));
        let d = ApkDigest([7; 32]);
        assert_eq!(
            DeviceOp::Install(d).audit_detail(),
            format!("digest={}", d.to_hex())
        );
        assert_eq!(
            DeviceOp::Rotate(Rotation::new(3).unwrap()).audit_detail(),
            "rotation=3"
        );
        assert_eq!(
            DeviceOp::SetNetwork { offline: true }.audit_kind(),
            "network_set"
        );
    }
}
