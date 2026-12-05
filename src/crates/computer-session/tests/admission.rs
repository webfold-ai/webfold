#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! Host admission wired into `ComputerManager::create`, against a mock desktop and a scripted host.

mod support;

use computer_session::*;
use std::sync::{Arc, Mutex};
use support::*;

/// A host whose reading the test changes.
struct ScriptedHost(Mutex<HostMem>);

impl HostMemProbe for ScriptedHost {
    fn sample(&self) -> HostMem {
        self.0.lock().unwrap().clone()
    }
}

fn host(avail_mib: u64, psi: f64, state_free_mib: Option<u64>) -> Arc<ScriptedHost> {
    Arc::new(ScriptedHost(Mutex::new(HostMem {
        mem_total_mib: 16 * 1024,
        mem_available_mib: avail_mib,
        memory_psi_some_avg10: psi,
        state_free_mib,
    })))
}

fn mgr_with(h: Arc<ScriptedHost>) -> ComputerManager {
    ComputerManager::with_clock(
        MockBackend::new(),
        ManagerLimits::default(),
        Arc::new(ManualClock::new(1_000)),
    )
    .with_admission(AdmissionConfig::default(), h)
}

fn refusal(r: Result<Computer, ManagerError>) -> Refusal {
    match r {
        Err(ManagerError::Overloaded(r)) => *r,
        Ok(_) => panic!("admitted"),
        Err(e) => panic!("wrong error: {e:?}"),
    }
}

#[test]
fn a_create_is_refused_below_the_memory_floor_and_admitted_once_memory_returns() {
    let h = host(1500, 0.0, None); // floor: max(8 % of 16 GiB, 1 GiB) = 1310 MiB; one Computer needs 1024
    let mgr = mgr_with(h.clone());
    let r = refusal(mgr.create(&tenant("acme"), &ComputerSpec::default(), None));
    assert_eq!(r.reason, RefusalReason::Memory);
    assert_eq!(r.need_mib, 1024);
    assert_eq!(mgr.admission().unwrap().in_flight_count(), 0);

    h.0.lock().unwrap().mem_available_mib = 8 * 1024;
    let c = mgr
        .create(&tenant("acme"), &ComputerSpec::default(), None)
        .unwrap();
    assert_eq!(
        mgr.admission().unwrap().in_flight_count(),
        0,
        "the reservation is released when the create finishes"
    );
    mgr.destroy(&tenant("acme"), c.id(), "bye").unwrap();
}

#[test]
fn memory_pressure_and_state_space_refuse_too() {
    let r = refusal(mgr_with(host(8 * 1024, 40.0, None)).create(
        &tenant("a"),
        &ComputerSpec::default(),
        None,
    ));
    assert_eq!(r.reason, RefusalReason::MemoryPressure);
    let r = refusal(mgr_with(host(8 * 1024, 0.0, Some(100))).create(
        &tenant("a"),
        &ComputerSpec::default(),
        None,
    ));
    assert_eq!(r.reason, RefusalReason::StateSpace);
}

#[test]
fn a_refusal_is_not_a_limit_and_names_its_numbers() {
    let mgr = mgr_with(host(1500, 0.0, None));
    let e = mgr
        .create(&tenant("a"), &ComputerSpec::default(), None)
        .err()
        .unwrap();
    let s = e.to_string();
    assert!(
        s.contains("overloaded (memory)") && s.contains("floor"),
        "{s}"
    );
}

#[test]
fn without_admission_nothing_is_checked() {
    let mgr = ComputerManager::with_clock(
        MockBackend::new(),
        ManagerLimits::default(),
        Arc::new(ManualClock::new(1_000)),
    );
    assert!(mgr.admission().is_none());
    assert!(mgr
        .create(&tenant("a"), &ComputerSpec::default(), None)
        .is_ok());
}

#[test]
fn a_disabled_admission_admits_everything() {
    let mgr = ComputerManager::with_clock(
        MockBackend::new(),
        ManagerLimits::default(),
        Arc::new(ManualClock::new(1_000)),
    )
    .with_admission(AdmissionConfig::disabled(), host(0, 99.0, Some(0)));
    assert!(mgr
        .create(&tenant("a"), &ComputerSpec::default(), None)
        .is_ok());
}
