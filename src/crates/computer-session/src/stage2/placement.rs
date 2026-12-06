//! What a create request asks for beyond a desktop, and the policy that decides whether it may
//! have it: segment, image class and dial key.
//!
//! * **segment**: the named slice of the fleet a session belongs to (a tenant tier, a region, a
//!   trust zone). Opaque to this crate; the policy lists the segments this host serves.
//! * **image class**: the kind of image the session runs (`desktop`, `browser`, ...). The policy
//!   lists the classes this host serves.
//! * **dial key**: the secret a caller presents to dial this host. Only its sha256 fingerprint is
//!   ever stored (in the policy's accepted set and in the journal record); the key itself is not.
//!
//! Admission ([`AdmitPolicy::check`]) refuses with a named [`RefusedReason`] before anything is
//! journaled or started. The same policy re-evaluates a *running* session's recorded placement
//! ([`AdmitPolicy::recheck`]): a session whose segment, image class or dial key no longer matches is
//! quarantined with a named [`Mismatch`] (see `manager`), never served and never recreated.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fmt;

/// What a create request asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Placement {
    /// The fleet segment.
    pub segment: Option<String>,
    /// The image class.
    pub image_class: Option<String>,
    /// The dial key the caller presented.
    pub dialkey: Option<String>,
}

/// The persisted form of a [`Placement`]: the dial key is reduced to its fingerprint.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlacementRecord {
    /// The fleet segment.
    #[serde(default)]
    pub segment: Option<String>,
    /// The image class.
    #[serde(default)]
    pub image_class: Option<String>,
    /// sha256 (hex) of the dial key.
    #[serde(default)]
    pub dialkey_fp: Option<String>,
}

/// sha256 of a dial key, lowercase hex.
pub fn fingerprint(key: &str) -> String {
    let d = Sha256::digest(key.as_bytes());
    d.iter().map(|b| format!("{b:02x}")).collect()
}

impl Placement {
    /// A placement with only a segment and image class.
    pub fn new(segment: &str, image_class: &str) -> Self {
        Self {
            segment: Some(segment.to_string()),
            image_class: Some(image_class.to_string()),
            dialkey: None,
        }
    }

    /// With a dial key.
    pub fn with_dialkey(mut self, key: &str) -> Self {
        self.dialkey = Some(key.to_string());
        self
    }

    /// The persisted form.
    pub fn record(&self) -> PlacementRecord {
        PlacementRecord {
            segment: self.segment.clone(),
            image_class: self.image_class.clone(),
            dialkey_fp: self
                .dialkey
                .as_deref()
                .filter(|k| !k.is_empty())
                .map(fingerprint),
        }
    }
}

/// Why a create was refused. The strings are stable API.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefusedReason {
    /// Too many Computers (total or for this tenant).
    Capacity,
    /// The segment is missing or not one this host serves.
    Segment,
    /// The image class is missing or not one this host serves.
    ImageClass,
    /// The policy requires a dial key and none (or an empty one) was presented.
    MissingDialKey,
    /// A dial key was presented that the policy does not accept.
    DialKeyRejected,
    /// No pool owns this (segment, image class).
    NoPoolOwns,
    /// No free subuid/subgid range.
    IdRangeExhausted,
}

impl RefusedReason {
    /// Stable string for logs and metrics.
    pub fn as_str(self) -> &'static str {
        match self {
            RefusedReason::Capacity => "capacity",
            RefusedReason::Segment => "segment",
            RefusedReason::ImageClass => "image_class",
            RefusedReason::MissingDialKey => "missing_dialkey",
            RefusedReason::DialKeyRejected => "dialkey_rejected",
            RefusedReason::NoPoolOwns => "no_pool_owns",
            RefusedReason::IdRangeExhausted => "idrange_exhausted",
        }
    }
}

/// A refused create: a reason and a sentence. Nothing was journaled or started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    /// The named reason.
    pub reason: RefusedReason,
    /// What was asked and what is served.
    pub detail: String,
}

impl Refused {
    pub(crate) fn new(reason: RefusedReason, detail: impl Into<String>) -> Self {
        Self {
            reason,
            detail: detail.into(),
        }
    }
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "refused ({}): {}", self.reason.as_str(), self.detail)
    }
}

/// Why a running session's recorded placement no longer matches the policy. The strings are
/// stable API and become the quarantine reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mismatch {
    /// The segment is no longer served.
    Segment,
    /// The image class is no longer served.
    ImageClass,
    /// The dial key it was admitted with is no longer accepted (or is now required and absent).
    DialKey,
}

impl Mismatch {
    /// Stable string; the quarantine reason.
    pub fn as_str(self) -> &'static str {
        match self {
            Mismatch::Segment => "segment_mismatch",
            Mismatch::ImageClass => "image_class_mismatch",
            Mismatch::DialKey => "dialkey_revoked",
        }
    }
}

/// What this host serves. `None` for a set means "not restricted".
#[derive(Clone, Debug, Default)]
pub struct AdmitPolicy {
    /// Segments served.
    pub segments: Option<BTreeSet<String>>,
    /// Image classes served.
    pub image_classes: Option<BTreeSet<String>>,
    /// A dial key must be presented.
    pub require_dialkey: bool,
    /// Fingerprints of accepted dial keys; `None`: any non-empty key is accepted.
    pub dialkeys: Option<BTreeSet<String>>,
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

impl AdmitPolicy {
    /// Serve only these segments.
    pub fn segments(mut self, items: &[&str]) -> Self {
        self.segments = Some(set(items));
        self
    }

    /// Serve only these image classes.
    pub fn image_classes(mut self, items: &[&str]) -> Self {
        self.image_classes = Some(set(items));
        self
    }

    /// Require a dial key.
    pub fn require_dialkey(mut self) -> Self {
        self.require_dialkey = true;
        self
    }

    /// Accept this dial key (stored as its fingerprint). Once any key is accepted explicitly,
    /// only accepted keys pass.
    pub fn accept_dialkey(mut self, key: &str) -> Self {
        self.dialkeys
            .get_or_insert_with(BTreeSet::new)
            .insert(fingerprint(key));
        self
    }

    /// Revokes an accepted dial key.
    pub fn revoke_dialkey(&mut self, key: &str) {
        if let Some(s) = self.dialkeys.as_mut() {
            s.remove(&fingerprint(key));
        }
    }

    fn served(allowed: &Option<BTreeSet<String>>, got: &Option<String>) -> bool {
        match (allowed, got) {
            (None, _) => true,
            (Some(a), Some(g)) => a.contains(g),
            (Some(_), None) => false,
        }
    }

    /// Refuses a policy that would admit at the door what its own validity re-check then kills:
    /// dial keys listed but not required means a create presenting no key is admitted and then
    /// quarantined on the next get or tick. Called when stage 2 starts and on every `set_policy`.
    pub fn validate(&self) -> Result<(), String> {
        if self.dialkeys.is_some() && !self.require_dialkey {
            return Err("dial keys are listed but require_dialkey is false: a create presenting no key would be admitted and then quarantined by the validity re-check; set require_dialkey or drop the list".to_string());
        }
        Ok(())
    }

    /// Admission: may a create with this placement proceed?
    pub fn check(&self, p: &Placement) -> Result<(), Refused> {
        if !Self::served(&self.segments, &p.segment) {
            return Err(Refused::new(
                RefusedReason::Segment,
                format!(
                    "segment {:?} is not served here (serves {:?})",
                    p.segment, self.segments
                ),
            ));
        }
        if !Self::served(&self.image_classes, &p.image_class) {
            return Err(Refused::new(
                RefusedReason::ImageClass,
                format!(
                    "image class {:?} is not served here (serves {:?})",
                    p.image_class, self.image_classes
                ),
            ));
        }
        let key = p.dialkey.as_deref().filter(|k| !k.is_empty());
        match key {
            None if self.require_dialkey => Err(Refused::new(
                RefusedReason::MissingDialKey,
                "this host requires a dial key and none was presented",
            )),
            Some(k) => match &self.dialkeys {
                Some(ok) if !ok.contains(&fingerprint(k)) => Err(Refused::new(
                    RefusedReason::DialKeyRejected,
                    "the dial key presented is not accepted",
                )),
                _ => Ok(()),
            },
            None => Ok(()),
        }
    }

    /// The validity gate for a running session: does its recorded placement still match?
    pub fn recheck(&self, r: &PlacementRecord) -> Result<(), Mismatch> {
        if !Self::served(&self.segments, &r.segment) {
            return Err(Mismatch::Segment);
        }
        if !Self::served(&self.image_classes, &r.image_class) {
            return Err(Mismatch::ImageClass);
        }
        match (&r.dialkey_fp, &self.dialkeys) {
            (None, _) if self.require_dialkey => Err(Mismatch::DialKey),
            (Some(fp), Some(ok)) if !ok.contains(fp) => Err(Mismatch::DialKey),
            (None, Some(_)) => Err(Mismatch::DialKey),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    #[test]
    fn the_dial_key_is_never_stored_only_its_fingerprint() {
        let r = Placement::new("s", "c").with_dialkey("hunter2").record();
        let j = serde_json::to_string(&r).unwrap();
        assert!(!j.contains("hunter2"));
        assert_eq!(r.dialkey_fp, Some(fingerprint("hunter2")));
        assert_eq!(fingerprint("").len(), 64);
        assert_eq!(
            Placement::new("s", "c")
                .with_dialkey("")
                .record()
                .dialkey_fp,
            None,
            "an empty key is no key"
        );
    }

    #[test]
    fn each_refusal_is_named() {
        let pol = AdmitPolicy::default()
            .segments(&["eu"])
            .image_classes(&["desktop"])
            .require_dialkey()
            .accept_dialkey("k1");
        let why = |p: Placement| pol.check(&p).unwrap_err().reason;
        assert_eq!(
            why(Placement::new("us", "desktop").with_dialkey("k1")),
            RefusedReason::Segment
        );
        assert_eq!(
            why(Placement::new("eu", "mobile").with_dialkey("k1")),
            RefusedReason::ImageClass
        );
        assert_eq!(
            why(Placement::new("eu", "desktop")),
            RefusedReason::MissingDialKey
        );
        assert_eq!(
            why(Placement::new("eu", "desktop").with_dialkey("nope")),
            RefusedReason::DialKeyRejected
        );
        assert!(pol
            .check(&Placement::new("eu", "desktop").with_dialkey("k1"))
            .is_ok());
        // A restricted set refuses an absent value, not only a wrong one.
        assert_eq!(
            why(Placement {
                segment: None,
                image_class: Some("desktop".into()),
                dialkey: Some("k1".into())
            }),
            RefusedReason::Segment
        );
    }

    #[test]
    fn an_unrestricted_policy_admits_everything() {
        assert!(AdmitPolicy::default().check(&Placement::default()).is_ok());
    }

    #[test]
    fn recheck_names_what_changed() {
        let mut pol = AdmitPolicy::default()
            .segments(&["eu", "us"])
            .accept_dialkey("k1");
        let rec = Placement::new("eu", "desktop").with_dialkey("k1").record();
        assert_eq!(pol.recheck(&rec), Ok(()));
        pol.segments = Some(set(&["us"]));
        assert_eq!(pol.recheck(&rec), Err(Mismatch::Segment));
        pol.segments = None;
        pol.revoke_dialkey("k1");
        // The accepted set is now empty (not absent): the old key is no longer accepted.
        assert_eq!(pol.recheck(&rec), Err(Mismatch::DialKey));
        pol.image_classes = Some(set(&["browser"]));
        assert_eq!(pol.recheck(&rec), Err(Mismatch::ImageClass));
    }
}
