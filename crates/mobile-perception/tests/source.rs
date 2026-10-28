//! The dump source: serialisation per device, helper preference and fallback.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use computer_mobile_core::{TreeError, UiTreeSource};
use mobile_perception::{DumpMode, DumpRunner, DumpSource};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const XML: &str = include_str!("fixtures/login_screen.xml");

struct Script {
    helper: bool,
    helper_reply: Mutex<Vec<Result<String, TreeError>>>,
    plain_reply: Mutex<Vec<Result<String, TreeError>>>,
    log: Mutex<Vec<DumpMode>>,
    in_flight: AtomicUsize,
    max_in_flight: AtomicUsize,
}

impl Script {
    fn new(
        helper: bool,
        h: Vec<Result<String, TreeError>>,
        p: Vec<Result<String, TreeError>>,
    ) -> Arc<Self> {
        Arc::new(Self {
            helper,
            helper_reply: Mutex::new(h),
            plain_reply: Mutex::new(p),
            log: Mutex::new(vec![]),
            in_flight: AtomicUsize::new(0),
            max_in_flight: AtomicUsize::new(0),
        })
    }
}

struct R(Arc<Script>);
impl DumpRunner for R {
    fn run(&self, mode: DumpMode) -> Result<String, TreeError> {
        let s = &self.0;
        let now = s.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
        s.max_in_flight.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(std::time::Duration::from_millis(15));
        s.log.lock().unwrap().push(mode);
        let q = match mode {
            DumpMode::TreeDump => &s.helper_reply,
            DumpMode::Uiautomator => &s.plain_reply,
        };
        let r = {
            let mut q = q.lock().unwrap();
            if q.len() > 1 {
                q.remove(0)
            } else {
                q[0].clone()
            }
        };
        s.in_flight.fetch_sub(1, Ordering::SeqCst);
        r
    }
    fn has_tree_dump(&self) -> bool {
        self.0.helper
    }
}

#[test]
fn the_helper_is_preferred_and_labelled() {
    let s = Script::new(true, vec![Ok(XML.into())], vec![Ok("unused".into())]);
    let src = DumpSource::new(R(s.clone()), 411);
    let t = src.dump().unwrap();
    assert_eq!(t.source, computer_mobile_core::TreeOrigin::TreeDump);
    assert_eq!(*s.log.lock().unwrap(), vec![DumpMode::TreeDump]);
}

#[test]
fn an_unsupported_helper_is_never_asked_again() {
    let s = Script::new(
        true,
        vec![Ok(
            "TAPFLOW_UIDUMP_UNSUPPORTED java.lang.NoSuchMethodException".into(),
        )],
        vec![Ok(XML.into())],
    );
    let src = DumpSource::new(R(s.clone()), 411);
    for _ in 0..3 {
        let t = src.dump().unwrap();
        assert_eq!(t.source, computer_mobile_core::TreeOrigin::Uiautomator);
    }
    let log = s.log.lock().unwrap().clone();
    assert_eq!(log[0], DumpMode::TreeDump);
    assert!(
        log[1..].iter().all(|m| *m == DumpMode::Uiautomator),
        "{log:?}"
    );
}

#[test]
fn a_helper_error_falls_back_for_that_read_only() {
    let s = Script::new(
        true,
        vec![
            Ok("ERROR java.lang.IllegalStateException".into()),
            Ok(XML.into()),
        ],
        vec![Ok(XML.into())],
    );
    let src = DumpSource::new(R(s.clone()), 411);
    assert_eq!(
        src.dump().unwrap().source,
        computer_mobile_core::TreeOrigin::Uiautomator
    );
    assert_eq!(
        src.dump().unwrap().source,
        computer_mobile_core::TreeOrigin::TreeDump
    );
}

#[test]
fn an_unreachable_device_is_an_error_not_a_fallback_and_not_empty() {
    let s = Script::new(
        true,
        vec![Err(TreeError::Unavailable("adb: closed".into()))],
        vec![Ok(XML.into())],
    );
    let src = DumpSource::new(R(s.clone()), 411);
    assert_eq!(
        src.dump(),
        Err(TreeError::Unavailable("adb: closed".into()))
    );
    assert_eq!(s.log.lock().unwrap().len(), 1);
}

#[test]
fn a_busy_screen_is_reported_as_what_it_is() {
    let s = Script::new(
        false,
        vec![Ok(String::new())],
        vec![Ok("ERROR: could not get idle state.".into())],
    );
    let src = DumpSource::new(R(s), 411);
    match src.dump() {
        Err(TreeError::NotAHierarchy(m)) => assert!(m.contains("idle state")),
        other => panic!("{other:?}"),
    }
}

#[test]
fn dumps_of_one_device_never_overlap() {
    let s = Script::new(false, vec![Ok(String::new())], vec![Ok(XML.into())]);
    let src = Arc::new(DumpSource::new(R(s.clone()), 411));
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let src = src.clone();
            std::thread::spawn(move || src.dump().unwrap().nodes.len())
        })
        .collect();
    for h in handles {
        assert_eq!(h.join().unwrap(), 7);
    }
    assert_eq!(s.max_in_flight.load(Ordering::SeqCst), 1);
    assert_eq!(s.log.lock().unwrap().len(), 8);
}
