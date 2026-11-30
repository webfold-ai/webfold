//! Per-Computer capability tokens.
//!
//! A token is `tcc1.<id>.<secret>`: a 64-bit public id and a 256-bit secret, both from the OS
//! CSPRNG, hex encoded. Only `SHA-256(domain || computer id || secret)` is kept, so a memory or log
//! leak of the store does not yield usable tokens, and a token hashed for one Computer cannot match
//! on another. The comparison is constant-time. Each token has exactly one scope, an expiry, and is
//! bound to a tenant and a Computer.

use crate::ids::{hex, ComputerId, TenantId};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt;
use subtle::ConstantTimeEq;

const DOMAIN: &[u8] = b"ptyktos.computer-session.capability.v1";
const PREFIX: &str = "tcc1";
/// Longest token string accepted from the outside.
pub const MAX_TOKEN_LEN: usize = 4 + 1 + 16 + 1 + 64;

/// What a token may do. One scope per token; they do not imply each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// Watch the desktop. Input sent with this token is dropped and logged.
    View,
    /// Watch, take over, inject input while holding the takeover, hand back.
    Control,
    /// Operator actions: force-revoke, suspend, unsuspend, read the audit trail, list and revoke
    /// tokens.
    Operator,
    /// The agent's own credential: ask to resume after a handback, and query whether it may
    /// inject (the fencing epoch). It cannot watch, take over, or administer anything.
    Agent,
}

impl Scope {
    /// Wire name.
    pub fn as_str(self) -> &'static str {
        match self {
            Scope::View => "view",
            Scope::Control => "control",
            Scope::Operator => "operator",
            Scope::Agent => "agent",
        }
    }

    /// Parses a wire name.
    pub fn parse(s: &str) -> Option<Scope> {
        match s {
            "view" => Some(Scope::View),
            "control" => Some(Scope::Control),
            "operator" => Some(Scope::Operator),
            "agent" => Some(Scope::Agent),
            _ => None,
        }
    }
}

/// Why a token was refused. The distinction is for the audit log and tests; callers outside the
/// trust boundary should be told only "unauthorised".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenError {
    /// Not in the `tcc1.<id>.<secret>` shape.
    Malformed,
    /// No such token.
    Unknown,
    /// Secret does not match.
    BadSecret,
    /// Past its expiry.
    Expired,
    /// Revoked.
    Revoked,
    /// Issued for another Computer.
    WrongComputer,
    /// Issued for another tenant.
    WrongTenant,
    /// Valid, but the wrong scope for this action.
    WrongScope,
    /// Too many live tokens for this Computer.
    TooMany,
    /// Requested lifetime is zero or above the cap.
    BadTtl,
    /// The OS could not supply randomness.
    NoRandomness,
}

impl fmt::Display for TokenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for TokenError {}

/// A freshly minted token. Shown once; `Debug` never prints the secret.
#[derive(Clone)]
pub struct MintedToken {
    /// The full token string to hand to the holder.
    pub token: String,
    /// The public id (safe to log).
    pub id: String,
    /// The scope.
    pub scope: Scope,
    /// Expiry on the Computer's clock (milliseconds).
    pub expires_at_ms: u64,
}

impl fmt::Debug for MintedToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MintedToken")
            .field("id", &self.id)
            .field("scope", &self.scope)
            .field("token", &"<redacted>")
            .finish()
    }
}

/// A token that passed verification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verified {
    /// Public id; the principal name used in the takeover log.
    pub id: String,
    /// Its scope.
    pub scope: Scope,
    /// Its expiry.
    pub expires_at_ms: u64,
}

struct Record {
    hash: [u8; 32],
    scope: Scope,
    tenant: TenantId,
    computer: ComputerId,
    expires_at_ms: u64,
    revoked: bool,
}

/// What a listing shows about a token: never the secret, never its hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenInfo {
    /// Public id.
    pub id: String,
    /// Scope.
    pub scope: Scope,
    /// Expiry on the Computer's clock (milliseconds).
    pub expires_at_ms: u64,
    /// Whether it was revoked (revoked tokens are kept, marked, until they would have expired).
    pub revoked: bool,
}

/// What a revocation did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevokeOutcome {
    /// The token was live and is now revoked.
    Revoked,
    /// The token was already revoked (or expired): nothing changed.
    AlreadyRevoked,
    /// No such token in this store.
    Unknown,
}

/// Most records kept, revoked tombstones included. Past this, revoked tombstones are dropped
/// oldest-expiry first, so churn cannot grow the store without bound.
const MAX_RECORDS_FACTOR: usize = 4;

/// All tokens of one Computer.
pub struct TokenStore {
    by_id: HashMap<String, Record>,
    max_live: usize,
    max_ttl_ms: u64,
}

fn digest(computer: &ComputerId, secret: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(DOMAIN);
    h.update((computer.as_str().len() as u32).to_be_bytes());
    h.update(computer.as_str().as_bytes());
    h.update(secret);
    h.finalize().into()
}

impl TokenStore {
    /// An empty store with at most `max_live` unexpired tokens and a TTL cap.
    pub fn new(max_live: usize, max_ttl_ms: u64) -> Self {
        Self {
            by_id: HashMap::new(),
            max_live,
            max_ttl_ms,
        }
    }

    /// Mints a token.
    pub fn mint(
        &mut self,
        computer: &ComputerId,
        tenant: &TenantId,
        scope: Scope,
        ttl_ms: u64,
        now_ms: u64,
    ) -> Result<MintedToken, TokenError> {
        if ttl_ms == 0 || ttl_ms > self.max_ttl_ms {
            return Err(TokenError::BadTtl);
        }
        self.purge(now_ms);
        if self.live_count(now_ms) >= self.max_live {
            return Err(TokenError::TooMany);
        }
        let mut raw = [0u8; 8 + 32];
        getrandom::fill(&mut raw).map_err(|_| TokenError::NoRandomness)?;
        let (id_raw, secret) = raw.split_at(8);
        let id = hex(id_raw);
        if self.by_id.contains_key(&id) {
            return Err(TokenError::NoRandomness); // astronomically unlikely; fail closed
        }
        let expires_at_ms = now_ms.saturating_add(ttl_ms);
        self.by_id.insert(
            id.clone(),
            Record {
                hash: digest(computer, secret),
                scope,
                tenant: tenant.clone(),
                computer: computer.clone(),
                expires_at_ms,
                revoked: false,
            },
        );
        Ok(MintedToken {
            token: format!("{PREFIX}.{id}.{}", hex(secret)),
            id,
            scope,
            expires_at_ms,
        })
    }

    /// Verifies a presented token for `computer` and `tenant` at `now_ms`.
    pub fn verify(
        &self,
        presented: &str,
        computer: &ComputerId,
        tenant: &TenantId,
        now_ms: u64,
    ) -> Result<Verified, TokenError> {
        let (id, secret) = parse(presented)?;
        let Some(rec) = self.by_id.get(&id) else {
            // Spend the same work as a real check so unknown ids are not faster to refuse.
            let dummy = digest(computer, &secret);
            let _ = dummy.ct_eq(&[0u8; 32]);
            return Err(TokenError::Unknown);
        };
        let good = digest(computer, &secret).ct_eq(&rec.hash);
        if !bool::from(good) {
            return Err(TokenError::BadSecret);
        }
        if rec.computer != *computer {
            return Err(TokenError::WrongComputer);
        }
        if rec.tenant != *tenant {
            return Err(TokenError::WrongTenant);
        }
        if rec.revoked {
            return Err(TokenError::Revoked);
        }
        if now_ms >= rec.expires_at_ms {
            return Err(TokenError::Expired);
        }
        Ok(Verified {
            id,
            scope: rec.scope,
            expires_at_ms: rec.expires_at_ms,
        })
    }

    /// Re-checks a token that was verified earlier, by public id: still stored, not revoked, not
    /// expired. (The secret was already checked; this is the cheap per-event/per-second test.)
    pub fn check_live(&self, id: &str, now_ms: u64) -> Result<(), TokenError> {
        let rec = self.by_id.get(id).ok_or(TokenError::Unknown)?;
        if rec.revoked {
            return Err(TokenError::Revoked);
        }
        if now_ms >= rec.expires_at_ms {
            return Err(TokenError::Expired);
        }
        Ok(())
    }

    /// Revokes one token by public id. Returns whether it existed.
    pub fn revoke(&mut self, id: &str) -> bool {
        self.revoke_outcome(id, 0) != RevokeOutcome::Unknown
    }

    /// Revokes one token by public id and says what happened. Idempotent: a second revocation is
    /// `AlreadyRevoked`, and a token that expired on its own counts as already dead.
    pub fn revoke_outcome(&mut self, id: &str, now_ms: u64) -> RevokeOutcome {
        match self.by_id.get_mut(id) {
            None => RevokeOutcome::Unknown,
            Some(r) if r.revoked || now_ms >= r.expires_at_ms => RevokeOutcome::AlreadyRevoked,
            Some(r) => {
                r.revoked = true;
                RevokeOutcome::Revoked
            }
        }
    }

    /// Revokes every token.
    pub fn revoke_all(&mut self) {
        for r in self.by_id.values_mut() {
            r.revoked = true;
        }
    }

    /// Revokes every live token except those whose id is in `keep`. Returns the ids revoked.
    pub fn revoke_all_except(&mut self, keep: &[&str], now_ms: u64) -> Vec<String> {
        let mut out = Vec::new();
        for (id, r) in &mut self.by_id {
            if !r.revoked && now_ms < r.expires_at_ms && !keep.contains(&id.as_str()) {
                r.revoked = true;
                out.push(id.clone());
            }
        }
        out.sort();
        out
    }

    /// A listing of the stored tokens (live and revoked, not expired), oldest expiry first. No
    /// secrets, no hashes.
    pub fn list(&self, now_ms: u64) -> Vec<TokenInfo> {
        let mut v: Vec<TokenInfo> = self
            .by_id
            .iter()
            .filter(|(_, r)| now_ms < r.expires_at_ms)
            .map(|(id, r)| TokenInfo {
                id: id.clone(),
                scope: r.scope,
                expires_at_ms: r.expires_at_ms,
                revoked: r.revoked,
            })
            .collect();
        v.sort_by(|a, b| (a.expires_at_ms, &a.id).cmp(&(b.expires_at_ms, &b.id)));
        v
    }

    /// Unrevoked, unexpired tokens.
    pub fn live_count(&self, now_ms: u64) -> usize {
        self.by_id
            .values()
            .filter(|r| !r.revoked && now_ms < r.expires_at_ms)
            .count()
    }

    /// Drops expired records. Revoked ones stay (marked) until they would have expired, so a repeat
    /// revocation is recognised and listings are honest, but they are capped.
    pub fn purge(&mut self, now_ms: u64) {
        self.by_id.retain(|_, r| now_ms < r.expires_at_ms);
        let cap = self.max_live.saturating_mul(MAX_RECORDS_FACTOR);
        if self.by_id.len() > cap {
            let mut dead: Vec<(u64, String)> = self
                .by_id
                .iter()
                .filter(|(_, r)| r.revoked)
                .map(|(id, r)| (r.expires_at_ms, id.clone()))
                .collect();
            dead.sort();
            let excess = self.by_id.len() - cap;
            for (_, id) in dead.into_iter().take(excess) {
                self.by_id.remove(&id);
            }
        }
    }

    /// Number of stored records.
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    /// True when empty.
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

fn parse(presented: &str) -> Result<(String, Vec<u8>), TokenError> {
    if presented.len() > MAX_TOKEN_LEN {
        return Err(TokenError::Malformed);
    }
    let mut parts = presented.split('.');
    let (Some(p), Some(id), Some(secret), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(TokenError::Malformed);
    };
    if p != PREFIX || id.len() != 16 || secret.len() != 64 {
        return Err(TokenError::Malformed);
    }
    let lower_hex = |s: &str| s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if !lower_hex(id) || !lower_hex(secret) {
        return Err(TokenError::Malformed);
    }
    let bytes = secret
        .as_bytes()
        .chunks_exact(2)
        .map(|c| {
            let v = |b: u8| if b <= b'9' { b - b'0' } else { b - b'a' + 10 };
            (v(c[0]) << 4) | v(c[1])
        })
        .collect();
    Ok((id.to_string(), bytes))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn ids() -> (ComputerId, TenantId) {
        (
            ComputerId::random().unwrap(),
            TenantId::new("acme").unwrap(),
        )
    }

    #[test]
    fn minted_tokens_verify_with_their_scope() {
        let (c, t) = ids();
        let mut s = TokenStore::new(8, 3_600_000);
        for scope in [Scope::View, Scope::Control, Scope::Operator] {
            let m = s.mint(&c, &t, scope, 1000, 0).unwrap();
            let v = s.verify(&m.token, &c, &t, 10).unwrap();
            assert_eq!(v.scope, scope);
            assert_eq!(v.id, m.id);
        }
    }

    #[test]
    fn tokens_are_random_256_bit_and_only_hashes_are_stored() {
        let (c, t) = ids();
        let mut s = TokenStore::new(8, 3_600_000);
        let a = s.mint(&c, &t, Scope::View, 1000, 0).unwrap();
        let b = s.mint(&c, &t, Scope::View, 1000, 0).unwrap();
        assert_ne!(a.token, b.token);
        assert_eq!(a.token.len(), 4 + 1 + 16 + 1 + 64);
        let secret = a.token.rsplit('.').next().unwrap();
        assert_eq!(secret.len(), 64);
        // The secret appears nowhere in the stored record.
        let rec = s.by_id.get(&a.id).unwrap();
        assert_ne!(hex(&rec.hash), secret);
        assert!(
            !format!("{a:?}").contains(secret),
            "Debug must not print the secret"
        );
    }

    #[test]
    fn expiry_revocation_and_ttl_bounds() {
        let (c, t) = ids();
        let mut s = TokenStore::new(8, 10_000);
        let m = s.mint(&c, &t, Scope::Control, 5_000, 100).unwrap();
        assert!(s.verify(&m.token, &c, &t, 5_099).is_ok());
        assert_eq!(s.verify(&m.token, &c, &t, 5_100), Err(TokenError::Expired));
        let m2 = s.mint(&c, &t, Scope::Control, 5_000, 100).unwrap();
        assert!(s.revoke(&m2.id));
        assert_eq!(s.verify(&m2.token, &c, &t, 101), Err(TokenError::Revoked));
        assert_eq!(
            s.mint(&c, &t, Scope::View, 0, 0).unwrap_err(),
            TokenError::BadTtl
        );
        assert_eq!(
            s.mint(&c, &t, Scope::View, 10_001, 0).unwrap_err(),
            TokenError::BadTtl
        );
    }

    #[test]
    fn a_token_does_not_work_on_another_computer_or_tenant() {
        let (c, t) = ids();
        let mut s = TokenStore::new(8, 3_600_000);
        let m = s.mint(&c, &t, Scope::Control, 1000, 0).unwrap();
        let other_c = ComputerId::random().unwrap();
        // Presented against another Computer's id the hash differs.
        assert_eq!(
            s.verify(&m.token, &other_c, &t, 1),
            Err(TokenError::BadSecret)
        );
        assert_eq!(
            s.verify(&m.token, &c, &TenantId::new("evil").unwrap(), 1),
            Err(TokenError::WrongTenant)
        );
        // And a different store (another Computer) has never heard of it.
        let s2 = TokenStore::new(8, 3_600_000);
        assert_eq!(
            s2.verify(&m.token, &other_c, &t, 1),
            Err(TokenError::Unknown)
        );
    }

    #[test]
    fn tampering_and_malformed_input_is_refused() {
        let (c, t) = ids();
        let mut s = TokenStore::new(8, 3_600_000);
        let m = s.mint(&c, &t, Scope::View, 1000, 0).unwrap();
        let mut flipped = m.token.clone().into_bytes();
        let last = flipped.len() - 1;
        flipped[last] = if flipped[last] == b'0' { b'1' } else { b'0' };
        assert_eq!(
            s.verify(&String::from_utf8(flipped).unwrap(), &c, &t, 1),
            Err(TokenError::BadSecret)
        );
        for bad in [
            "",
            "tcc1",
            "tcc1..",
            "tcc2.0000000000000000.0000000000000000000000000000000000000000000000000000000000000000",
            &format!("tcc1.{}.{}", "g".repeat(16), "0".repeat(64)),
            &format!("tcc1.{}.{}", "0".repeat(16), "0".repeat(63)),
            &format!("{}x", m.token),
            &"a".repeat(10_000),
            "tcc1.0000000000000000.0000000000000000000000000000000000000000000000000000000000000000.extra",
        ] {
            assert!(
                matches!(s.verify(bad, &c, &t, 1), Err(TokenError::Malformed)),
                "{:?}",
                &bad[..bad.len().min(40)]
            );
        }
        assert_eq!(
            s.verify(
                &format!("tcc1.{}.{}", "0".repeat(16), "0".repeat(64)),
                &c,
                &t,
                1
            ),
            Err(TokenError::Unknown)
        );
    }

    #[test]
    fn the_live_token_count_is_capped_and_expired_tokens_free_room() {
        let (c, t) = ids();
        let mut s = TokenStore::new(2, 3_600_000);
        s.mint(&c, &t, Scope::View, 100, 0).unwrap();
        s.mint(&c, &t, Scope::View, 100, 0).unwrap();
        assert_eq!(
            s.mint(&c, &t, Scope::View, 100, 50).unwrap_err(),
            TokenError::TooMany
        );
        assert!(s.mint(&c, &t, Scope::View, 100, 200).is_ok());
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn revoke_all_kills_everything() {
        let (c, t) = ids();
        let mut s = TokenStore::new(8, 3_600_000);
        let a = s.mint(&c, &t, Scope::View, 1000, 0).unwrap();
        let b = s.mint(&c, &t, Scope::Operator, 1000, 0).unwrap();
        s.revoke_all();
        assert_eq!(s.verify(&a.token, &c, &t, 1), Err(TokenError::Revoked));
        assert_eq!(s.verify(&b.token, &c, &t, 1), Err(TokenError::Revoked));
    }

    #[test]
    fn revocation_is_idempotent_and_revoked_tokens_stay_listed_until_expiry() {
        let (c, t) = ids();
        let mut s = TokenStore::new(8, 3_600_000);
        let m = s.mint(&c, &t, Scope::Agent, 1000, 0).unwrap();
        assert_eq!(s.revoke_outcome(&m.id, 10), RevokeOutcome::Revoked);
        assert_eq!(s.revoke_outcome(&m.id, 11), RevokeOutcome::AlreadyRevoked);
        assert_eq!(
            s.revoke_outcome("0000000000000000", 11),
            RevokeOutcome::Unknown
        );
        assert_eq!(s.verify(&m.token, &c, &t, 12), Err(TokenError::Revoked));
        // A later mint purges, but a revoked token is kept (marked) until it would have expired.
        s.mint(&c, &t, Scope::View, 1000, 20).unwrap();
        let list = s.list(30);
        assert_eq!(list.len(), 2);
        assert!(list
            .iter()
            .any(|i| i.id == m.id && i.revoked && i.scope == Scope::Agent));
        assert_eq!(
            s.revoke_outcome(&m.id, 1_001),
            RevokeOutcome::AlreadyRevoked,
            "expired counts as dead"
        );
        assert_eq!(s.list(1_001).iter().filter(|i| i.id == m.id).count(), 0);
    }

    #[test]
    fn revoked_tokens_do_not_count_against_the_live_limit_but_tombstones_are_capped() {
        let (c, t) = ids();
        let mut s = TokenStore::new(2, 3_600_000);
        let a = s.mint(&c, &t, Scope::View, 100_000, 0).unwrap();
        let b = s.mint(&c, &t, Scope::View, 100_000, 0).unwrap();
        assert_eq!(
            s.mint(&c, &t, Scope::View, 100_000, 1).unwrap_err(),
            TokenError::TooMany
        );
        s.revoke(&a.id);
        let third = s.mint(&c, &t, Scope::View, 100_000, 2).unwrap();
        s.revoke(&third.id);
        // Churn: the table never exceeds 4 x the live limit.
        for i in 0..50u64 {
            let m = s.mint(&c, &t, Scope::View, 100_000, 3 + i).unwrap();
            s.revoke(&m.id);
        }
        assert!(s.len() <= 2 * 4 + 1, "{}", s.len());
        assert_eq!(s.live_count(100), 1);
        assert!(s.verify(&b.token, &c, &t, 100).is_ok());
    }

    #[test]
    fn revoke_all_except_spares_only_the_named_and_lists_what_it_revoked() {
        let (c, t) = ids();
        let mut s = TokenStore::new(8, 3_600_000);
        let keep = s.mint(&c, &t, Scope::Operator, 1000, 0).unwrap();
        let a = s.mint(&c, &t, Scope::View, 1000, 0).unwrap();
        let b = s.mint(&c, &t, Scope::Agent, 1000, 0).unwrap();
        let mut got = s.revoke_all_except(&[keep.id.as_str()], 5);
        got.sort();
        let mut want = vec![a.id.clone(), b.id.clone()];
        want.sort();
        assert_eq!(got, want);
        assert!(s.revoke_all_except(&[keep.id.as_str()], 5).is_empty());
        assert!(s.verify(&keep.token, &c, &t, 5).is_ok());
    }

    #[test]
    fn the_agent_scope_parses_and_is_distinct() {
        assert_eq!(Scope::parse("agent"), Some(Scope::Agent));
        assert_eq!(Scope::Agent.as_str(), "agent");
        assert_ne!(Scope::Agent, Scope::Operator);
        assert_eq!(Scope::parse("Agent"), None);
    }
}
