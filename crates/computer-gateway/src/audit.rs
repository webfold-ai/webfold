//! Wiring the durable audit into the gateway: the signing key, the directories, recovery at start,
//! the per-Computer hook factory and the off-box replicators.

use crate::config::{AuditConfig, ShipConfig};
use computer_audit::{
    anchor_path, log_path, recover_directory, AnchorPolicy, AnchorSink, AuditSink,
    DirectoryRecovery, DurableAudit, DurableConfig, FileAnchorSink, FileAuditSink, FileKeyProvider,
    HttpAnchorSink, HttpAuditSink, HttpSinkConfig, KeyProvider, PlainHttp, RecoverySetup,
    Replicator, ReplicatorConfig, SystemWallClock, VerifierKey, WallClock, WebhookSecret,
};
use computer_session::{AuditFactory, ComputerId, TenantId};
use computer_takeover::{AuditHook, Config as TakeoverConfig};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Ship {
    audit_url: Option<String>,
    anchor_url: Option<String>,
    bearer: Option<String>,
    secret: Option<WebhookSecret>,
    include_tenant: bool,
}

/// Everything the gateway needs to make Computers' audit durable.
pub struct GatewayAudit {
    cfg: AuditConfig,
    key: Arc<FileKeyProvider>,
    trusted: Vec<VerifierKey>,
    wall: Arc<dyn WallClock>,
    ship: Option<Ship>,
    replicators: Mutex<Vec<Replicator>>,
}

fn read_secret_file(path: &Path) -> Result<String, String> {
    let md = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if md.permissions().mode() & 0o077 != 0 {
        return Err(format!(
            "{}: must not be accessible to group or others",
            path.display()
        ));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(text.trim().to_string())
}

fn load_ship(s: &ShipConfig) -> Result<Ship, String> {
    Ok(Ship {
        audit_url: s.audit_url.clone(),
        anchor_url: s.anchor_url.clone(),
        bearer: s.bearer_file.as_deref().map(read_secret_file).transpose()?,
        secret: s
            .webhook_secret_file
            .as_deref()
            .map(|p| {
                read_secret_file(p)
                    .and_then(|t| WebhookSecret::parse(&t).map_err(|e| e.to_string()))
            })
            .transpose()?,
        include_tenant: s.include_tenant,
    })
}

impl GatewayAudit {
    /// Loads the signing key and prepares the directories.
    pub fn open(cfg: &AuditConfig) -> Result<Arc<GatewayAudit>, String> {
        let key = FileKeyProvider::load(&cfg.key_file, &[&cfg.dir, &cfg.anchor_dir])
            .map_err(|e| format!("audit key: {e}"))?;
        let trusted = vec![key.verifier().map_err(|e| e.to_string())?];
        for d in [&cfg.dir, &cfg.anchor_dir] {
            std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
            let mut p = std::fs::metadata(d)
                .map_err(|e| format!("{}: {e}", d.display()))?
                .permissions();
            if p.mode() & 0o022 != 0 {
                p.set_mode(0o700);
                std::fs::set_permissions(d, p).map_err(|e| format!("{}: {e}", d.display()))?;
            }
        }
        // Trust domains: an anchor on the same volume as the log is rewound by a restore of that
        // volume. Allowed (development, single host), but said out loud.
        let dev = |d: &Path| std::fs::metadata(d).map(|m| m.dev()).ok();
        if dev(&cfg.dir).is_some() && dev(&cfg.dir) == dev(&cfg.anchor_dir) {
            tracing::warn!(
                dir = %cfg.dir.display(),
                anchor_dir = %cfg.anchor_dir.display(),
                "the audit anchors share a volume with the audit logs: a restore of the volume would rewind both"
            );
        }
        let ship = cfg.ship.as_ref().map(load_ship).transpose()?;
        Ok(Arc::new(GatewayAudit {
            cfg: cfg.clone(),
            key: Arc::new(key),
            trusted,
            wall: Arc::new(SystemWallClock),
            ship,
            replicators: Mutex::new(Vec::new()),
        }))
    }

    /// The public key anchors are verified against (`computer-audit verify --pubkey`).
    pub fn verifier_key(&self) -> String {
        self.trusted
            .first()
            .map(VerifierKey::encode)
            .unwrap_or_default()
    }

    fn durable_cfg(&self) -> DurableConfig {
        DurableConfig {
            policy: AnchorPolicy {
                every_n_events: self.cfg.anchor_every_events,
                interval: Duration::from_secs(self.cfg.anchor_interval_secs),
                on_transition: self.cfg.anchor_on_transition,
            },
            fail_grace: Duration::from_secs(self.cfg.fail_grace_secs),
        }
    }

    /// Recovers every record left by a previous run (sealing consistent ones, quarantining
    /// suspect ones) and starts shipping what recovery sealed.
    pub fn recover(&self) -> DirectoryRecovery {
        let setup = RecoverySetup {
            trusted: self.trusted.clone(),
            key: self.key.clone() as Arc<dyn KeyProvider>,
            cfg: self.durable_cfg(),
            wall: self.wall.clone(),
            takeover: TakeoverConfig::default(),
        };
        let out = recover_directory(&self.cfg.dir, &self.cfg.anchor_dir, &setup);
        for id in &out.sealed {
            self.spawn_replicator(id, None);
        }
        out
    }

    fn spawn_replicator(&self, id: &str, tenant: Option<&str>) {
        let Some(ship) = &self.ship else { return };
        let mk = |url: &str, with_tenant: bool| HttpSinkConfig {
            url: url.to_string(),
            bearer: ship.bearer.clone(),
            secret: ship.secret.clone(),
            tenant: if with_tenant && ship.include_tenant {
                tenant.map(str::to_string)
            } else {
                None
            },
        };
        let events: Option<Box<dyn AuditSink>> = ship.audit_url.as_deref().and_then(|u| {
            HttpAuditSink::new(id, mk(u, true), Box::new(PlainHttp::default()))
                .ok()
                .map(|s| Box::new(s) as Box<dyn AuditSink>)
        });
        let anchors: Option<Box<dyn AnchorSink>> = ship.anchor_url.as_deref().map(|u| {
            Box::new(HttpAnchorSink::new(
                mk(u, false),
                Box::new(PlainHttp::default()),
            )) as Box<dyn AnchorSink>
        });
        if events.is_none() && anchors.is_none() {
            return;
        }
        let r = Replicator::spawn(
            log_path(&self.cfg.dir, id),
            anchor_path(&self.cfg.anchor_dir, id),
            events,
            anchors,
            ReplicatorConfig::default(),
        );
        let mut g = self.replicators.lock().unwrap_or_else(|p| p.into_inner());
        // Finished replicators (everything shipped through the sealing anchor) are joined and dropped.
        g.retain(|r| !r.is_done());
        g.push(r);
    }

    /// Replicators still shipping, and how many events and anchors have been delivered in all.
    pub fn shipping(&self) -> usize {
        let g = self.replicators.lock().unwrap_or_else(|p| p.into_inner());
        g.iter().filter(|r| !r.is_done()).count()
    }

    /// Waits up to `timeout` for the replicators to deliver everything through the sealing anchors,
    /// then stops them.
    pub fn drain(&self, timeout: Duration) {
        let end = std::time::Instant::now() + timeout;
        while self.shipping() > 0 && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(50));
        }
        self.shutdown();
    }

    /// Stops the replicators (their data is still on disk and is shipped by the next start's
    /// recovery if it was sealed).
    pub fn shutdown(&self) {
        let rs: Vec<Replicator> =
            std::mem::take(&mut *self.replicators.lock().unwrap_or_else(|p| p.into_inner()));
        for r in rs {
            r.shutdown();
        }
    }

    /// The factory to hand to `ComputerManager::with_audit`.
    pub fn factory(self: &Arc<Self>) -> Arc<dyn AuditFactory> {
        Arc::new(Factory(self.clone()))
    }
}

struct Factory(Arc<GatewayAudit>);

impl AuditFactory for Factory {
    fn open(&self, computer: &ComputerId, tenant: &TenantId) -> Result<Box<dyn AuditHook>, String> {
        let a = &self.0;
        let id = computer.as_str();
        let sink = FileAuditSink::open(&log_path(&a.cfg.dir, id), id).map_err(|e| e.to_string())?;
        let anchors =
            FileAnchorSink::open_outside_of(&a.cfg.dir, &anchor_path(&a.cfg.anchor_dir, id))
                .map_err(|e| e.to_string())?;
        let audit = DurableAudit::create(
            id,
            Box::new(sink),
            Box::new(anchors),
            a.key.clone(),
            a.durable_cfg(),
            a.wall.clone(),
        )
        .map_err(|e| e.to_string())?;
        a.spawn_replicator(id, Some(tenant.as_str()));
        Ok(Box::new(audit))
    }
}
