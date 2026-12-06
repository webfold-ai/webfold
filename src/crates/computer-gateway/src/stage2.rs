//! Attaches the stage-2 lifecycle to the gateway's `ComputerManager` from the `stage2` config
//! section. `main` and the integration fixture both call [`apply`], so the live gateway and the
//! tests build the manager the same way.

use crate::config::Stage2Section;
use computer_session::{
    AdmissionConfig, AdmitPolicy, ComputerManager, IdRanges, ProcHostProbe, Stage2Config,
};
use std::collections::BTreeSet;
use std::sync::Arc;

/// The `Stage2Config` a config section describes.
pub fn stage2_config(s: &Stage2Section) -> Result<Stage2Config, String> {
    let mut sc = Stage2Config::new(&s.journal_dir);
    let mut policy = AdmitPolicy {
        segments: s.segments.as_ref().map(|v| v.iter().cloned().collect()),
        image_classes: s
            .image_classes
            .as_ref()
            .map(|v| v.iter().cloned().collect()),
        require_dialkey: s.require_dialkey,
        dialkeys: None,
    };
    if let Some(fps) = &s.dialkey_fingerprints {
        let set: BTreeSet<String> = fps.iter().map(|f| f.to_ascii_lowercase()).collect();
        if set
            .iter()
            .any(|f| f.len() != 64 || !f.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err("stage2.dialkey_fingerprints must be 64-hex sha256 values".into());
        }
        policy.dialkeys = Some(set);
    }
    sc.policy = policy;
    if let Some(u) = &s.subid_user {
        sc.idranges = Some(Arc::new(
            IdRanges::from_host(u).map_err(|e| format!("stage2.subid_user: {e}"))?,
        ));
    }
    if let Some(n) = s.max_closed_records {
        sc.bounds.max_closed_records = n;
    }
    Ok(sc)
}

/// Attaches stage 2 (journal, startup adoption, placement policy, reaper, bounds), host
/// admission and the exit watch as the section asks. Logs what startup adopted and which exit
/// mechanism is in force.
pub fn apply(manager: ComputerManager, s: &Stage2Section) -> Result<ComputerManager, String> {
    let mut m = manager
        .with_stage2(stage2_config(s)?)
        .map_err(|e| format!("stage2: {e}"))?;
    if s.admission {
        m = m.with_admission(
            AdmissionConfig::default(),
            Arc::new(ProcHostProbe::with_state_dir(&s.journal_dir)),
        );
    }
    if s.crashwatch {
        m = m.with_crashwatch_netlink();
    }
    if let Some(r) = m.startup_report() {
        tracing::info!(
            adopted = r.adopted.len(),
            down = r.down.len(),
            quarantined = r.quarantined.len(),
            torn = r.torn.len(),
            "stage 2: journal adopted"
        );
        for (id, why) in &r.quarantined {
            tracing::warn!(computer = %id, reason = %why, "stage 2: session quarantined at startup");
        }
        for id in &r.torn {
            tracing::error!(computer = %id, "stage 2: torn journal record moved aside, not adopted");
        }
    }
    tracing::info!(mode = m.crashwatch_mode().as_str(), "stage 2: exit watch");
    Ok(m)
}
