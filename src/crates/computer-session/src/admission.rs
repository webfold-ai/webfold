//! Admission control: refuse a new Computer that would push the host into memory thrash.
//!
//! Adapted from `drumsd-core/src/admission.rs` (Drums Labs, Apache-2.0; see `NOTICE`). Before a
//! create starts anything it is checked against the host: what is available now, minus what
//! admitted creates still in flight are expected to take, minus what this one needs, must stay
//! above a floor; memory pressure (PSI `some` avg10) must be below its ceiling; and the state
//! directory's free space must stay above its floor. A refusal carries its reason and nothing is
//! started.
//!
//! The host is read through [`HostMemProbe`] so the decision is testable without a real host.
//! [`ProcHostProbe`] is the real probe: safe `/proc` parsing plus `statvfs` through `rustix`; this
//! crate adds no `unsafe` for it.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

/// Limits for [`decide`] and [`Admission`].
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AdmissionConfig {
    /// Off: everything is admitted.
    pub enabled: bool,
    /// `MemAvailable` that must remain after the admitted work: this percent of `MemTotal`...
    pub min_available_pct: f64,
    /// ...and at least this many MiB (the larger of the two is the floor).
    pub min_available_mib: u64,
    /// Expected memory of one new Computer.
    pub computer_mib: u64,
    /// Refuse while `/proc/pressure/memory` `some` avg10 is above this (percent of time stalled).
    pub max_memory_psi_some_avg10: f64,
    /// Free space the state directory must keep after the admitted work.
    pub min_state_free_mib: u64,
    /// Expected state-directory use of one new Computer.
    pub computer_state_mib: u64,
}

impl Default for AdmissionConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            min_available_pct: 8.0,
            min_available_mib: 1024,
            computer_mib: 1024,
            max_memory_psi_some_avg10: 10.0,
            min_state_free_mib: 512,
            computer_state_mib: 64,
        }
    }
}

impl AdmissionConfig {
    /// A configuration that admits everything.
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            ..Self::default()
        }
    }
}

/// What the host looks like right now.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct HostMem {
    /// `MemTotal`, MiB.
    pub mem_total_mib: u64,
    /// `MemAvailable`, MiB.
    pub mem_available_mib: u64,
    /// `/proc/pressure/memory` `some` avg10, percent.
    pub memory_psi_some_avg10: f64,
    /// Free MiB on the state directory's filesystem, when known.
    pub state_free_mib: Option<u64>,
}

/// Reads the host. Implemented by [`ProcHostProbe`]; tests supply their own.
pub trait HostMemProbe: Send + Sync + 'static {
    /// A fresh reading.
    fn sample(&self) -> HostMem;
}

/// A probe that returns a fixed reading.
#[derive(Clone, Debug)]
pub struct FixedHost(pub HostMem);

impl HostMemProbe for FixedHost {
    fn sample(&self) -> HostMem {
        self.0.clone()
    }
}

/// Why admission said no.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefusalReason {
    /// Not enough `MemAvailable` once in-flight work and this create are counted.
    Memory,
    /// Memory pressure above the ceiling.
    MemoryPressure,
    /// The state directory would fall below its floor.
    StateSpace,
}

impl RefusalReason {
    /// Stable string for logs and metrics.
    pub fn as_str(self) -> &'static str {
        match self {
            RefusalReason::Memory => "memory",
            RefusalReason::MemoryPressure => "memory_pressure",
            RefusalReason::StateSpace => "state_space",
        }
    }
}

/// A refused admission.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Refusal {
    /// What was short.
    pub reason: RefusalReason,
    /// Human-readable numbers.
    pub message: String,
    /// MiB this create needed.
    pub need_mib: u64,
    /// MiB promised to creates still in flight.
    pub in_flight_mib: u64,
    /// The reading the decision used.
    pub host: HostMem,
    /// The floor that applied, MiB.
    pub floor_mib: u64,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "overloaded ({}): {}", self.reason.as_str(), self.message)
    }
}

impl std::error::Error for Refusal {}

/// The `MemAvailable` floor for `h`: the larger of the percentage and the absolute MiB.
pub fn floor_mib(c: &AdmissionConfig, h: &HostMem) -> u64 {
    let pct = (h.mem_total_mib as f64 * c.min_available_pct / 100.0).max(0.0) as u64;
    pct.max(c.min_available_mib)
}

/// Admit `computers` new Computers given `in_flight_mib` already promised to admitted creates.
pub fn decide(
    c: &AdmissionConfig,
    h: &HostMem,
    in_flight_mib: u64,
    computers: u64,
) -> Result<(), Refusal> {
    if !c.enabled || computers == 0 {
        return Ok(());
    }
    let need_mib = computers.saturating_mul(c.computer_mib);
    let floor = floor_mib(c, h);
    let refuse = |reason, message: String| Refusal {
        reason,
        message,
        need_mib,
        in_flight_mib,
        host: h.clone(),
        floor_mib: floor,
    };
    if h.memory_psi_some_avg10 > c.max_memory_psi_some_avg10 {
        return Err(refuse(
            RefusalReason::MemoryPressure,
            format!(
                "memory pressure {:.1} % (PSI some avg10) is above {:.1} %",
                h.memory_psi_some_avg10, c.max_memory_psi_some_avg10
            ),
        ));
    }
    let left = i128::from(h.mem_available_mib) - i128::from(in_flight_mib) - i128::from(need_mib);
    if left < i128::from(floor) {
        return Err(refuse(
            RefusalReason::Memory,
            format!(
                "{} MiB available, {} MiB promised to creates in flight, {} MiB needed: {} MiB would remain, below the floor of {} MiB",
                h.mem_available_mib, in_flight_mib, need_mib, left, floor
            ),
        ));
    }
    if let Some(free) = h.state_free_mib {
        let state_need = computers.saturating_mul(c.computer_state_mib);
        if i128::from(free) - i128::from(state_need) < i128::from(c.min_state_free_mib) {
            return Err(refuse(
                RefusalReason::StateSpace,
                format!(
                    "state directory has {free} MiB free, {state_need} MiB needed, floor {} MiB",
                    c.min_state_free_mib
                ),
            ));
        }
    }
    Ok(())
}

/// Parses `/proc/meminfo` (`MemTotal`, `MemAvailable`) and `/proc/pressure/memory` (`some` avg10).
/// A field that is missing reads as 0 for memory, which fails closed (nothing available).
pub fn parse_host(meminfo: &str, psi_memory: &str) -> HostMem {
    let kb = |key: &str| {
        meminfo
            .lines()
            .find(|l| l.starts_with(key))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0)
    };
    let psi = psi_memory
        .lines()
        .find(|l| l.starts_with("some"))
        .and_then(|l| l.split_whitespace().find_map(|f| f.strip_prefix("avg10=")))
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(0.0);
    HostMem {
        mem_total_mib: kb("MemTotal:") / 1024,
        mem_available_mib: kb("MemAvailable:") / 1024,
        memory_psi_some_avg10: psi,
        state_free_mib: None,
    }
}

/// Free bytes for unprivileged use on the filesystem holding `p` (`statvfs`, via `rustix`).
pub fn free_bytes(p: &std::path::Path) -> Option<u64> {
    let st = rustix::fs::statvfs(p).ok()?;
    Some(st.f_bavail.saturating_mul(st.f_frsize))
}

/// Total bytes of the filesystem holding `p`.
pub fn total_bytes(p: &std::path::Path) -> Option<u64> {
    let st = rustix::fs::statvfs(p).ok()?;
    Some(st.f_blocks.saturating_mul(st.f_frsize))
}

/// The real probe: `/proc/meminfo`, `/proc/pressure/memory` and `statvfs` of the state directory.
#[derive(Clone, Debug, Default)]
pub struct ProcHostProbe {
    /// Directory whose filesystem's free space is checked; `None` skips that check.
    pub state_dir: Option<PathBuf>,
}

impl ProcHostProbe {
    /// A probe that also watches the free space of `state_dir`'s filesystem.
    pub fn with_state_dir(state_dir: impl Into<PathBuf>) -> Self {
        Self {
            state_dir: Some(state_dir.into()),
        }
    }
}

impl HostMemProbe for ProcHostProbe {
    fn sample(&self) -> HostMem {
        let meminfo = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
        // No PSI (older kernel, or disabled): no pressure signal rather than a refusal.
        let psi = std::fs::read_to_string("/proc/pressure/memory").unwrap_or_default();
        let mut h = parse_host(&meminfo, &psi);
        h.state_free_mib = self
            .state_dir
            .as_deref()
            .and_then(free_bytes)
            .map(|b| b / (1024 * 1024));
        h
    }
}

/// Admission with in-flight tracking: each admitted create holds a reservation (keyed by an
/// internal counter, one per create) until its [`Reservation`] is dropped, so concurrent creates cannot each see
/// the same free memory.
pub struct Admission {
    cfg: AdmissionConfig,
    probe: Arc<dyn HostMemProbe>,
    in_flight: Arc<Mutex<HashMap<u64, u64>>>,
    next: Mutex<u64>,
}

/// An admitted create's claim on host memory; released on drop.
#[must_use = "dropping the reservation releases it"]
pub struct Reservation {
    id: u64,
    in_flight: Arc<Mutex<HashMap<u64, u64>>>,
}

fn locked<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

impl Drop for Reservation {
    fn drop(&mut self) {
        locked(&self.in_flight).remove(&self.id);
    }
}

impl Admission {
    /// Admission against `probe` with `cfg`.
    pub fn new(cfg: AdmissionConfig, probe: Arc<dyn HostMemProbe>) -> Self {
        Self {
            cfg,
            probe,
            in_flight: Arc::new(Mutex::new(HashMap::new())),
            next: Mutex::new(0),
        }
    }

    /// The configuration in force.
    pub fn config(&self) -> &AdmissionConfig {
        &self.cfg
    }

    /// MiB promised to admitted creates still in flight.
    pub fn in_flight_mib(&self) -> u64 {
        locked(&self.in_flight)
            .values()
            .fold(0u64, |a, v| a.saturating_add(*v))
    }

    /// How many creates hold a reservation now.
    pub fn in_flight_count(&self) -> usize {
        locked(&self.in_flight).len()
    }

    /// Checks one new Computer and, if admitted, reserves its memory until the returned
    /// [`Reservation`] is dropped. The check and the reservation are one step under one lock.
    pub fn admit(&self) -> Result<Reservation, Refusal> {
        let host = self.probe.sample();
        let mut map = locked(&self.in_flight);
        let in_flight = map.values().fold(0u64, |a, v| a.saturating_add(*v));
        decide(&self.cfg, &host, in_flight, 1)?;
        let id = {
            let mut n = locked(&self.next);
            *n += 1;
            *n
        };
        map.insert(id, self.cfg.computer_mib);
        Ok(Reservation {
            id,
            in_flight: self.in_flight.clone(),
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    fn host(avail_gib: u64, psi: f64) -> HostMem {
        HostMem {
            mem_total_mib: 64 * 1024,
            mem_available_mib: avail_gib * 1024,
            memory_psi_some_avg10: psi,
            state_free_mib: Some(100 * 1024),
        }
    }

    #[test]
    fn admits_with_headroom_and_refuses_near_the_floor() {
        // floor: 8 % of 64 GiB = 5.12 GiB
        let c = AdmissionConfig::default();
        assert!(decide(&c, &host(32, 0.0), 0, 1).is_ok());
        let r = decide(&c, &host(6, 0.0), 0, 2).unwrap_err();
        assert_eq!(r.reason, RefusalReason::Memory);
        assert_eq!(r.need_mib, 2048);
        assert_eq!(r.floor_mib, 5242);
    }

    #[test]
    fn the_absolute_floor_wins_on_a_small_host() {
        let c = AdmissionConfig::default();
        let h = HostMem {
            mem_total_mib: 4096,
            mem_available_mib: 2000,
            ..HostMem::default()
        };
        assert_eq!(floor_mib(&c, &h), 1024);
        assert_eq!(
            decide(&c, &h, 0, 1).unwrap_err().reason,
            RefusalReason::Memory
        );
    }

    #[test]
    fn work_in_flight_counts_against_what_is_available() {
        let c = AdmissionConfig::default();
        assert!(decide(&c, &host(32, 0.0), 0, 1).is_ok());
        assert_eq!(
            decide(&c, &host(32, 0.0), 28 * 1024, 1).unwrap_err().reason,
            RefusalReason::Memory
        );
    }

    #[test]
    fn memory_pressure_refuses_even_with_memory_available() {
        let c = AdmissionConfig::default();
        assert_eq!(
            decide(&c, &host(48, 35.0), 0, 1).unwrap_err().reason,
            RefusalReason::MemoryPressure
        );
        // exactly at the ceiling is still admitted
        assert!(decide(&c, &host(48, 10.0), 0, 1).is_ok());
    }

    #[test]
    fn state_dir_free_space_is_checked() {
        let c = AdmissionConfig::default();
        let mut h = host(48, 0.0);
        h.state_free_mib = Some(500);
        assert_eq!(
            decide(&c, &h, 0, 1).unwrap_err().reason,
            RefusalReason::StateSpace
        );
        h.state_free_mib = None;
        assert!(
            decide(&c, &h, 0, 1).is_ok(),
            "unknown free space is not a refusal"
        );
    }

    #[test]
    fn disabled_or_empty_requests_are_admitted() {
        assert!(decide(&AdmissionConfig::default(), &host(0, 99.0), 0, 0).is_ok());
        assert!(decide(&AdmissionConfig::disabled(), &host(0, 99.0), 0, 64).is_ok());
    }

    #[test]
    fn parses_proc_files() {
        let h = parse_host(
            "MemTotal:       519850128 kB\nMemFree:  2585216 kB\nMemAvailable:    6875704 kB\n",
            "some avg10=47.66 avg60=34.71 avg300=24.70 total=2933293261\nfull avg10=5.42 avg60=2.98 avg300=1.26 total=1\n",
        );
        assert_eq!(h.mem_total_mib, 507_666);
        assert_eq!(h.mem_available_mib, 6714);
        assert!((h.memory_psi_some_avg10 - 47.66).abs() < 1e-9);
        // garbage fails closed on memory and open on pressure
        let g = parse_host("", "");
        assert_eq!((g.mem_available_mib, g.memory_psi_some_avg10), (0, 0.0));
    }

    #[test]
    fn reservations_stack_and_release_on_drop() {
        // 8 GiB available, floor 1 GiB (8 % of 8 GiB is 655 MiB, so the 1024 MiB floor applies):
        // each create takes 1 GiB, so exactly 7 fit.
        let h = HostMem {
            mem_total_mib: 8192,
            mem_available_mib: 8192,
            memory_psi_some_avg10: 0.0,
            state_free_mib: None,
        };
        let a = Admission::new(AdmissionConfig::default(), Arc::new(FixedHost(h)));
        let held: Vec<_> = (0..7).map(|_| a.admit().unwrap()).collect();
        assert_eq!(a.in_flight_mib(), 7 * 1024);
        assert_eq!(a.in_flight_count(), 7);
        let e = a.admit().err().unwrap();
        assert_eq!(e.reason, RefusalReason::Memory);
        assert_eq!(e.in_flight_mib, 7 * 1024);
        drop(held);
        assert_eq!(a.in_flight_mib(), 0);
        assert!(a.admit().is_ok());
    }

    #[test]
    fn the_real_probe_reads_this_host() {
        let d = tempfile::tempdir().unwrap();
        let h = ProcHostProbe::with_state_dir(d.path()).sample();
        assert!(h.mem_total_mib > 0 && h.mem_available_mib > 0);
        assert!(h.state_free_mib.is_some());
        assert!(total_bytes(d.path()).unwrap() >= free_bytes(d.path()).unwrap());
    }
}
