#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]
//! A mock backend: no display, just recording injectors, so arbitration can be tested exactly.

use computer_display::x11::DisplayAddr;
use computer_display::{Damage, FrameSource, InputSink, Rect, SinkError, SourceError};
use computer_session::*;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq)]
pub enum Injected {
    Key(bool, u32),
    Pointer(u8, u16, u16),
    ReleaseAll,
}

#[derive(Clone, Default)]
pub struct Recorder(pub Arc<Mutex<Vec<Injected>>>);

impl Recorder {
    pub fn take(&self) -> Vec<Injected> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

pub struct RecSink(pub Recorder);

impl InputSink for RecSink {
    fn key(&mut self, down: bool, keysym: u32) -> Result<(), SinkError> {
        (self.0).0.lock().unwrap().push(Injected::Key(down, keysym));
        Ok(())
    }
    fn pointer(&mut self, b: u8, x: u16, y: u16) -> Result<(), SinkError> {
        (self.0).0.lock().unwrap().push(Injected::Pointer(b, x, y));
        Ok(())
    }
    fn release_all(&mut self) {
        (self.0).0.lock().unwrap().push(Injected::ReleaseAll);
    }
}

struct Blank;
impl FrameSource for Blank {
    fn size(&mut self) -> Result<(u16, u16), SourceError> {
        Ok((64, 48))
    }
    fn grab(&mut self, r: Rect) -> Result<Vec<u8>, SourceError> {
        Ok(vec![0; r.area() * 4])
    }
    fn damage(&mut self) -> Result<Damage, SourceError> {
        Ok(Damage::Unknown)
    }
}

pub type Hook = Arc<Mutex<Option<Box<dyn Fn() + Send>>>>;

pub struct MockInstance {
    pub on_terminate: Hook,
    pub rec: Recorder,
    pub destroyed: Arc<Mutex<bool>>,
    pub alive: Arc<Mutex<bool>>,
}

impl Instance for MockInstance {
    fn size(&self) -> (u16, u16) {
        (64, 48)
    }
    fn frame_source(&self) -> Result<Box<dyn FrameSource>, BackendError> {
        Ok(Box::new(Blank))
    }
    fn input_sink(&self) -> Result<Box<dyn InputSink>, BackendError> {
        Ok(Box::new(RecSink(self.rec.clone())))
    }
    fn x11_addr(&self) -> Option<DisplayAddr> {
        None
    }
    fn exec(&mut self, _s: &WorkloadSpec) -> Result<WorkloadId, BackendError> {
        Ok(WorkloadId(1))
    }
    fn workloads(&mut self) -> Vec<WorkloadStatus> {
        Vec::new()
    }
    fn is_alive(&mut self) -> bool {
        *self.alive.lock().unwrap()
    }
    fn hardening(&self) -> HardeningReport {
        HardeningReport {
            tier: "mock",
            shared_kernel: true,
            network_isolated: false,
            pid_isolated: false,
            no_new_privs: true,
            process_group: true,
            env_scrubbed: true,
            fds_closed: true,
            rlimits: vec![],
            landlock: LandlockStatus::Off,
        }
    }
    fn process_ids(&self) -> Vec<u32> {
        vec![]
    }
    fn terminator(&self) -> Terminator {
        let hook = self.on_terminate.clone();
        std::sync::Arc::new(move || {
            if let Some(f) = hook.lock().unwrap().as_ref() {
                f();
            }
        })
    }
    fn destroy(&mut self) {
        *self.destroyed.lock().unwrap() = true;
    }
}

pub struct MockBackend {
    pub on_terminate: Hook,
    pub rec: Recorder,
    pub destroyed: Arc<Mutex<bool>>,
    pub alive: Arc<Mutex<bool>>,
}

impl MockBackend {
    pub fn new() -> Arc<MockBackend> {
        Arc::new(MockBackend {
            on_terminate: Arc::new(Mutex::new(None)),
            rec: Recorder::default(),
            destroyed: Arc::new(Mutex::new(false)),
            alive: Arc::new(Mutex::new(true)),
        })
    }
}

impl ComputerBackend for MockBackend {
    fn name(&self) -> &'static str {
        "mock"
    }
    fn create(
        &self,
        _id: &ComputerId,
        _spec: &ComputerSpec,
    ) -> Result<Box<dyn Instance>, BackendError> {
        Ok(Box::new(MockInstance {
            on_terminate: self.on_terminate.clone(),
            rec: self.rec.clone(),
            destroyed: self.destroyed.clone(),
            alive: self.alive.clone(),
        }))
    }
}

pub fn tenant(s: &str) -> TenantId {
    TenantId::new(s).unwrap()
}

pub fn manager(backend: Arc<MockBackend>, clock: Arc<ManualClock>) -> ComputerManager {
    ComputerManager::with_clock(backend, ManagerLimits::default(), clock)
}
