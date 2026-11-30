//! A fake VMM for tests: strict API servers (Firecracker, cloud-hypervisor) in front of the real
//! guest agent. Built only with the `test-support` feature.
//!
//! The fake is as faithful as its source allows and no more: the Firecracker half was derived from
//! the shipped OpenAPI document and replayed against the real binary; the cloud-hypervisor half
//! follows its OpenAPI document and could not be compared with a real binary (no `/dev/kvm`).

pub mod cloud_hypervisor;
pub mod firecracker;
pub mod guest;
pub mod http;

use cloud_hypervisor::FakeCloudHypervisor;
use firecracker::{FakeFcOptions, FakeFirecracker};
use guest::{FakeGuest, FakeGuestOptions};
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Which API the fake process speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Firecracker's API.
    Firecracker,
    /// cloud-hypervisor's API.
    CloudHypervisor,
}

/// Process-level options (from the command line and environment).
#[derive(Clone, Debug)]
pub struct FakeVmmOptions {
    /// Which API.
    pub kind: Kind,
    /// The API socket.
    pub api_sock: PathBuf,
    /// The instance id.
    pub id: String,
    /// Behave like a host without `/dev/kvm`.
    pub no_kvm: bool,
    /// The guest.
    pub guest: FakeGuestOptions,
}

type SharedGuest = Arc<Mutex<Option<FakeGuest>>>;

/// Runs the fake VMM until it is told to stop or the "machine" turns off. Returns the exit code.
pub fn run(o: FakeVmmOptions) -> i32 {
    let listener = match UnixListener::bind(&o.api_sock) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("cannot bind {}: {e}", o.api_sock.display());
            return 1;
        }
    };
    if listener.set_nonblocking(true).is_err() {
        return 1;
    }
    let stop = Arc::new(AtomicBool::new(false));
    let guest: SharedGuest = Arc::new(Mutex::new(None));
    let fc = Arc::new(FakeFirecracker::new(FakeFcOptions {
        id: o.id.clone(),
        kvm: !o.no_kvm,
    }));
    // A watchdog: when the guest agent exits (a guest-initiated shutdown) the VMM exits too, which
    // is what Firecracker does on a keyboard-controller reset; and a `die` fault file crashes it.
    {
        let (stop, guest, fault) = (stop.clone(), guest.clone(), o.guest.fault_dir.clone());
        let (kind, fc_exit) = (o.kind, fc.clone());
        let _ = std::thread::Builder::new()
            .name("fake-vmm-watchdog".into())
            .spawn(move || loop {
                std::thread::sleep(std::time::Duration::from_millis(25));
                if fault.as_ref().is_some_and(|d| d.join("die").exists()) {
                    std::process::exit(137);
                }
                let off = guest
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .as_mut()
                    .is_some_and(|g| !g.is_on());
                // A failed snapshot load ends the real process; so does the guest powering off.
                if kind == Kind::Firecracker && (off || fc_exit.exit.load(Ordering::SeqCst)) {
                    stop.store(true, Ordering::SeqCst);
                    return;
                }
            });
    }
    match o.kind {
        Kind::Firecracker => {
            let (g, opts) = (guest.clone(), o.guest.clone());
            *fc.on_start.lock().unwrap_or_else(|p| p.into_inner()) =
                Some(Box::new(move |snap, vsock| {
                    let drive = snap
                        .drives
                        .iter()
                        .find(|d| !d.2)
                        .map(|d| d.1.clone())
                        .ok_or("no configuration drive")?;
                    let vsock = vsock.ok_or("no vsock device")?;
                    let booted = FakeGuest::boot(std::path::Path::new(&drive), vsock, &opts)?;
                    *g.lock().unwrap_or_else(|p| p.into_inner()) = Some(booted);
                    Ok(())
                }));
            // A snapshot of the "machine": the guest's configuration as the agent read it (its
            // memory holds the session key), and whether the agent had parked itself.
            let (g, opts) = (guest.clone(), o.guest.clone());
            *fc.on_snapshot.lock().unwrap_or_else(|p| p.into_inner()) =
                Some(Box::new(move |mem_path| {
                    let guard = g.lock().unwrap_or_else(|p| p.into_inner());
                    let guest = guard.as_ref().ok_or("no running guest")?;
                    // `unparked` in the fault directory makes the fake save a guest as if it had
                    // never parked (the snapshot of a guest that still holds a live session).
                    let parked = opts.workdir.join("run").join("parked").exists()
                        && !opts
                            .fault_dir
                            .as_ref()
                            .is_some_and(|d| d.join("unparked").exists());
                    let blob = serde_json::json!({
                        "fake_memory": 1,
                        "parked": parked,
                        "config": guest.config,
                    });
                    std::fs::write(mem_path, blob.to_string()).map_err(|e| e.to_string())
                }));
            // Restoring: the "memory" file brings a guest up in the state it was saved in.
            let (g, opts) = (guest.clone(), o.guest.clone());
            *fc.on_load.lock().unwrap_or_else(|p| p.into_inner()) = Some(Box::new(move |load| {
                let text = std::fs::read(&load.mem).map_err(|e| e.to_string())?;
                let blob: serde_json::Value =
                    serde_json::from_slice(&text).map_err(|_| "not a fake memory file")?;
                if blob["fake_memory"] != 1 {
                    return Err("not a fake memory file".to_string());
                }
                let config: crate::guest::GuestConfig =
                    serde_json::from_value(blob["config"].clone()).map_err(|e| e.to_string())?;
                let parked = blob["parked"].as_bool().unwrap_or(false);
                std::fs::create_dir_all(&opts.workdir).map_err(|e| e.to_string())?;
                let cfg_file = opts.workdir.join("restored-config.img");
                std::fs::write(&cfg_file, config.to_block().map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
                let listener = UnixListener::bind(&load.vsock_uds)
                    .map_err(|e| format!("cannot bind the vsock socket {}: {e}", load.vsock_uds))?;
                let booted = guest::FakeGuest::boot_with(&cfg_file, listener, &opts, parked)?;
                *g.lock().unwrap_or_else(|p| p.into_inner()) = Some(booted);
                Ok(())
            }));
            let f2 = fc.clone();
            http::serve(&listener, &stop, &move |r| f2.handle(&r));
        }
        Kind::CloudHypervisor => {
            let ch = Arc::new(FakeCloudHypervisor::new());
            let (g, opts) = (guest.clone(), o.guest.clone());
            *ch.on_boot.lock().unwrap_or_else(|p| p.into_inner()) =
                Some(Box::new(move |snap, vsock| {
                    let drive = snap
                        .disks
                        .get(1)
                        .map(|d| d.0.clone())
                        .ok_or("no configuration disk")?;
                    let vsock = vsock.ok_or("no vsock device")?;
                    let booted = FakeGuest::boot(std::path::Path::new(&drive), vsock, &opts)?;
                    *g.lock().unwrap_or_else(|p| p.into_inner()) = Some(booted);
                    Ok(())
                }));
            let g2 = guest.clone();
            *ch.on_shutdown.lock().unwrap_or_else(|p| p.into_inner()) = Some(Box::new(move || {
                if let Some(g) = g2.lock().unwrap_or_else(|p| p.into_inner()).as_mut() {
                    g.power_off();
                }
            }));
            let (c2, s2) = (ch.clone(), stop.clone());
            let watch = {
                let (c3, g3) = (ch.clone(), guest.clone());
                std::thread::spawn(move || loop {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                    if c3.exit.load(Ordering::SeqCst) {
                        s2.store(true, Ordering::SeqCst);
                        return;
                    }
                    let off = g3
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .as_mut()
                        .is_some_and(|g| !g.is_on());
                    if off {
                        c3.guest_stopped();
                        s2.store(true, Ordering::SeqCst);
                        return;
                    }
                })
            };
            http::serve(&listener, &stop, &move |r| c2.handle(&r));
            let _ = watch.join();
        }
    }
    if let Some(mut g) = guest.lock().unwrap_or_else(|p| p.into_inner()).take() {
        g.power_off();
    }
    let _ = std::fs::remove_file(&o.api_sock);
    // Left for tests: this VMM ended by itself (the guest powered off), it was not killed.
    if let Some(d) = &o.guest.fault_dir {
        let _ = std::fs::write(d.join(format!("exit-clean-{}", o.id)), b"");
    }
    0
}
