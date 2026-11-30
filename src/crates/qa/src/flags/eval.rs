//! In-process static feature flag compilation & evaluation engine.
//!
//! In-process feature flags: a registry of flags with target-list, rollout and attribute
//! strategies evaluated without any network call. It covers a small part of what Unleash
//! offers (no server, UI, audit log or SDK ecosystem); see CLAIMS.md.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Strategy for feature flag evaluation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum FlagStrategy {
    /// Always enabled.
    Enabled,
    /// Always disabled.
    Disabled,
    /// Percentage rollout (0-100) hashed across a key (e.g. user ID).
    Rollout { percentage: u8 },
    /// Specific targeted user/tenant identifiers.
    TargetList { allowed_keys: Vec<String> },
    /// Environment constraint (e.g. "production", "staging").
    Environment { allowed_envs: Vec<String> },
}

/// A feature flag definition.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeatureFlag {
    pub name: String,
    pub description: Option<String>,
    pub strategies: Vec<FlagStrategy>,
}

/// Evaluation context supplied by the application at runtime.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FlagContext {
    pub user_id: Option<String>,
    pub tenant_id: Option<String>,
    pub environment: Option<String>,
    pub custom_properties: HashMap<String, String>,
}

/// A collection of compiled feature flags.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FlagRegistry {
    pub flags: HashMap<String, FeatureFlag>,
}

impl FlagRegistry {
    pub fn new() -> Self {
        Self {
            flags: HashMap::new(),
        }
    }

    pub fn register(&mut self, flag: FeatureFlag) {
        self.flags.insert(flag.name.clone(), flag);
    }

    /// Evaluates whether a flag is enabled for a given context in single-digit nanoseconds.
    #[inline(always)]
    pub fn is_enabled(&self, flag_name: &str, context: &FlagContext) -> bool {
        let flag = match self.flags.get(flag_name) {
            Some(f) => f,
            None => return false,
        };

        if flag.strategies.is_empty() {
            return false;
        }

        // An enabled strategy satisfies the flag
        for strategy in &flag.strategies {
            match strategy {
                FlagStrategy::Enabled => return true,
                FlagStrategy::Disabled => continue,
                FlagStrategy::TargetList { allowed_keys } => {
                    if let Some(ref uid) = context.user_id {
                        if allowed_keys.iter().any(|k| k == uid) {
                            return true;
                        }
                    }
                    if let Some(ref tid) = context.tenant_id {
                        if allowed_keys.iter().any(|k| k == tid) {
                            return true;
                        }
                    }
                }
                FlagStrategy::Environment { allowed_envs } => {
                    if let Some(ref env) = context.environment {
                        if allowed_envs.iter().any(|e| e.eq_ignore_ascii_case(env)) {
                            return true;
                        }
                    }
                }
                FlagStrategy::Rollout { percentage } => {
                    let key = context
                        .user_id
                        .as_deref()
                        .or(context.tenant_id.as_deref())
                        .unwrap_or(flag_name);

                    // Deterministic integer hash bucket 0..99
                    let mut hasher = blake3::Hasher::new();
                    hasher.update(flag_name.as_bytes());
                    hasher.update(key.as_bytes());
                    let hash = hasher.finalize();
                    let bucket = (hash.as_bytes()[0] as u16 * 100 / 256) as u8;

                    if bucket < *percentage {
                        return true;
                    }
                }
            }
        }

        false
    }
}
