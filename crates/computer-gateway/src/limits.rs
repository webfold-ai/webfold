//! Rate limits and concurrency limits. All state is bounded: the per-address tables cannot be grown
//! without limit by an attacker who rotates addresses.

use crate::config::Bucket;
use computer_session::{ComputerId, TenantId};
use std::collections::HashMap;
use std::hash::Hash;
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// A token bucket.
#[derive(Clone, Copy, Debug)]
pub struct TokenBucket {
    tokens: f64,
    last: Instant,
    cfg: Bucket,
}

impl TokenBucket {
    /// A full bucket.
    pub fn new(cfg: Bucket, now: Instant) -> Self {
        Self {
            tokens: cfg.burst,
            last: now,
            cfg,
        }
    }

    /// Changes the rate and burst while keeping the tokens already stored (cut to the new burst).
    pub fn reconfigure(&mut self, cfg: Bucket) {
        self.cfg = cfg;
        self.tokens = self.tokens.min(cfg.burst);
    }

    /// The rate and burst now in force.
    pub fn config(&self) -> Bucket {
        self.cfg
    }

    /// Takes one token if available.
    pub fn allow(&mut self, now: Instant) -> bool {
        let dt = now.saturating_duration_since(self.last).as_secs_f64();
        self.last = now;
        self.tokens = (self.tokens + dt * self.cfg.per_second).min(self.cfg.burst);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// Buckets keyed by `K` (an address), with a hard cap on how many keys are tracked. When full, the
/// stalest key is evicted, which can only hand a rotating attacker a fresh bucket, never exhaust
/// memory.
pub struct KeyedLimiter<K> {
    cfg: Bucket,
    cap: usize,
    map: Mutex<HashMap<K, TokenBucket>>,
}

impl<K: Hash + Eq + Clone> KeyedLimiter<K> {
    /// A limiter tracking at most `cap` keys.
    pub fn new(cfg: Bucket, cap: usize) -> Self {
        Self {
            cfg,
            cap,
            map: Mutex::new(HashMap::new()),
        }
    }

    /// True if `key` may proceed now.
    pub fn allow(&self, key: &K) -> bool {
        self.allow_at(key, Instant::now())
    }

    /// Like [`KeyedLimiter::allow`] with an explicit clock (tests).
    pub fn allow_at(&self, key: &K, now: Instant) -> bool {
        let mut m = self.map.lock().unwrap_or_else(|p| p.into_inner());
        if !m.contains_key(key) && m.len() >= self.cap {
            // Drop the entry that has been quiet the longest.
            if let Some(oldest) = m.iter().min_by_key(|(_, b)| b.last).map(|(k, _)| k.clone()) {
                m.remove(&oldest);
            }
        }
        m.entry(key.clone())
            .or_insert_with(|| TokenBucket::new(self.cfg, now))
            .allow(now)
    }

    /// Number of tracked keys.
    pub fn tracked(&self) -> usize {
        self.map.lock().unwrap_or_else(|p| p.into_inner()).len()
    }
}

#[derive(Default)]
struct Counts {
    total: usize,
    per_tenant: HashMap<TenantId, usize>,
    per_computer: HashMap<ComputerId, usize>,
}

/// Concurrent stream accounting.
pub struct StreamLimits {
    max_total: usize,
    max_tenant: usize,
    max_computer: usize,
    counts: Mutex<Counts>,
}

/// Why a stream was not admitted.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Denied {
    /// Too many streams for the gateway.
    Total,
    /// Too many streams for the tenant.
    Tenant,
    /// Too many streams for the Computer.
    Computer,
}

/// Releases its slot on drop.
pub struct StreamGuard {
    limits: Arc<StreamLimits>,
    tenant: TenantId,
    computer: ComputerId,
}

impl StreamLimits {
    /// New accounting with the given ceilings.
    pub fn new(max_total: usize, max_tenant: usize, max_computer: usize) -> Arc<Self> {
        Arc::new(Self {
            max_total,
            max_tenant,
            max_computer,
            counts: Mutex::new(Counts::default()),
        })
    }

    /// Admits one stream or says why not.
    pub fn acquire(
        self: &Arc<Self>,
        tenant: &TenantId,
        computer: &ComputerId,
    ) -> Result<StreamGuard, Denied> {
        self.acquire_limited(tenant, computer, self.max_computer)
    }

    /// Like [`StreamLimits::acquire`] with this Computer's own ceiling (its `limits.max_streams`
    /// setting, which can change while it runs).
    pub fn acquire_limited(
        self: &Arc<Self>,
        tenant: &TenantId,
        computer: &ComputerId,
        max_computer: usize,
    ) -> Result<StreamGuard, Denied> {
        let mut c = self.counts.lock().unwrap_or_else(|p| p.into_inner());
        if c.total >= self.max_total {
            return Err(Denied::Total);
        }
        if c.per_tenant.get(tenant).copied().unwrap_or(0) >= self.max_tenant {
            return Err(Denied::Tenant);
        }
        if c.per_computer.get(computer).copied().unwrap_or(0) >= max_computer {
            return Err(Denied::Computer);
        }
        c.total += 1;
        *c.per_tenant.entry(tenant.clone()).or_insert(0) += 1;
        *c.per_computer.entry(computer.clone()).or_insert(0) += 1;
        Ok(StreamGuard {
            limits: self.clone(),
            tenant: tenant.clone(),
            computer: computer.clone(),
        })
    }

    /// Streams open now.
    pub fn open(&self) -> usize {
        self.counts.lock().unwrap_or_else(|p| p.into_inner()).total
    }
}

impl Drop for StreamGuard {
    fn drop(&mut self) {
        let mut c = self.limits.counts.lock().unwrap_or_else(|p| p.into_inner());
        c.total = c.total.saturating_sub(1);
        if let Some(n) = c.per_tenant.get_mut(&self.tenant) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                c.per_tenant.remove(&self.tenant);
            }
        }
        if let Some(n) = c.per_computer.get_mut(&self.computer) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                c.per_computer.remove(&self.computer);
            }
        }
    }
}

/// TCP connection accounting, total and per address.
pub struct ConnLimits {
    max_total: usize,
    max_per_ip: usize,
    state: Mutex<(usize, HashMap<IpAddr, usize>)>,
}

/// Releases a connection slot on drop.
pub struct ConnGuard {
    limits: Arc<ConnLimits>,
    ip: IpAddr,
}

impl ConnLimits {
    /// New accounting.
    pub fn new(max_total: usize, max_per_ip: usize) -> Arc<Self> {
        Arc::new(Self {
            max_total,
            max_per_ip,
            state: Mutex::new((0, HashMap::new())),
        })
    }

    /// Admits one connection from `ip`, or `None`.
    pub fn acquire(self: &Arc<Self>, ip: IpAddr) -> Option<ConnGuard> {
        let mut s = self.state.lock().unwrap_or_else(|p| p.into_inner());
        if s.0 >= self.max_total || s.1.get(&ip).copied().unwrap_or(0) >= self.max_per_ip {
            return None;
        }
        s.0 += 1;
        *s.1.entry(ip).or_insert(0) += 1;
        Some(ConnGuard {
            limits: self.clone(),
            ip,
        })
    }

    /// Connections open now.
    pub fn open(&self) -> usize {
        self.state.lock().unwrap_or_else(|p| p.into_inner()).0
    }
}

impl Drop for ConnGuard {
    fn drop(&mut self) {
        let mut s = self.limits.state.lock().unwrap_or_else(|p| p.into_inner());
        s.0 = s.0.saturating_sub(1);
        if let Some(n) = s.1.get_mut(&self.ip) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                s.1.remove(&self.ip);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn bucket_allows_a_burst_then_the_sustained_rate() {
        let t0 = Instant::now();
        let mut b = TokenBucket::new(
            Bucket {
                per_second: 10.0,
                burst: 5.0,
            },
            t0,
        );
        assert_eq!((0..8).filter(|_| b.allow(t0)).count(), 5);
        assert!(!b.allow(t0 + Duration::from_millis(50)));
        assert!(b.allow(t0 + Duration::from_millis(150)));
        // A long quiet period refills only up to the burst.
        let later = t0 + Duration::from_secs(100);
        assert_eq!((0..8).filter(|_| b.allow(later)).count(), 5);
    }

    #[test]
    fn a_bucket_can_be_retuned_while_in_use() {
        let t0 = Instant::now();
        let mut b = TokenBucket::new(
            Bucket {
                per_second: 10.0,
                burst: 10.0,
            },
            t0,
        );
        b.reconfigure(Bucket {
            per_second: 100.0,
            burst: 2.0,
        });
        assert_eq!(
            (0..5).filter(|_| b.allow(t0)).count(),
            2,
            "stored tokens are cut to the new burst"
        );
        assert!(b.allow(t0 + std::time::Duration::from_millis(15)));
        assert_eq!(b.config().burst, 2.0);
    }

    #[test]
    fn stream_limits_take_a_per_computer_ceiling() {
        let l = StreamLimits::new(10, 10, 4);
        let (t, c) = (TenantId::new("a").unwrap(), ComputerId::random().unwrap());
        let g1 = l.acquire_limited(&t, &c, 1).unwrap();
        assert_eq!(l.acquire_limited(&t, &c, 1).err(), Some(Denied::Computer));
        let _g2 = l.acquire_limited(&t, &c, 2).unwrap();
        assert_eq!(l.acquire_limited(&t, &c, 2).err(), Some(Denied::Computer));
        drop(g1);
        assert!(
            l.acquire(&t, &c).is_ok(),
            "the configured ceiling still applies to acquire"
        );
    }

    #[test]
    fn keyed_limiter_isolates_keys_and_is_bounded() {
        let l = KeyedLimiter::new(
            Bucket {
                per_second: 1.0,
                burst: 2.0,
            },
            4,
        );
        let t0 = Instant::now();
        let a: IpAddr = "10.0.0.1".parse().unwrap();
        let b: IpAddr = "10.0.0.2".parse().unwrap();
        assert!(l.allow_at(&a, t0));
        assert!(l.allow_at(&a, t0));
        assert!(!l.allow_at(&a, t0));
        assert!(l.allow_at(&b, t0), "another address has its own bucket");
        for i in 0..100u8 {
            let ip: IpAddr = format!("10.1.0.{i}").parse().unwrap();
            l.allow_at(&ip, t0 + Duration::from_millis(u64::from(i)));
        }
        assert!(l.tracked() <= 4, "tracked {}", l.tracked());
    }

    #[test]
    fn stream_limits_enforce_every_ceiling_and_release_on_drop() {
        let l = StreamLimits::new(3, 2, 1);
        let (t1, t2) = (TenantId::new("a").unwrap(), TenantId::new("b").unwrap());
        let (c1, c2, c3) = (
            ComputerId::random().unwrap(),
            ComputerId::random().unwrap(),
            ComputerId::random().unwrap(),
        );
        let g1 = l.acquire(&t1, &c1).unwrap();
        assert_eq!(l.acquire(&t1, &c1).err(), Some(Denied::Computer));
        let _g2 = l.acquire(&t1, &c2).unwrap();
        assert_eq!(l.acquire(&t1, &c3).err(), Some(Denied::Tenant));
        let _g3 = l.acquire(&t2, &c3).unwrap();
        assert_eq!(
            l.acquire(&t2, &ComputerId::random().unwrap()).err(),
            Some(Denied::Total)
        );
        assert_eq!(l.open(), 3);
        drop(g1);
        assert_eq!(l.open(), 2);
        assert!(l.acquire(&t1, &c1).is_ok());
    }

    #[test]
    fn connection_limits_are_per_address_and_total() {
        let l = ConnLimits::new(3, 2);
        let a: IpAddr = "10.0.0.1".parse().unwrap();
        let b: IpAddr = "10.0.0.2".parse().unwrap();
        let g1 = l.acquire(a).unwrap();
        let _g2 = l.acquire(a).unwrap();
        assert!(l.acquire(a).is_none());
        let _g3 = l.acquire(b).unwrap();
        assert!(l.acquire(b).is_none(), "total ceiling");
        drop(g1);
        let _g4 = l.acquire(b).unwrap();
        assert_eq!(l.open(), 3);
    }
}
