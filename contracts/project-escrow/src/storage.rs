//! Storage keys and typed accessors. See spec "Project Escrow > Storage".

use soroban_sdk::{contracttype, Env};
use vikaproof_shared::ttl::bump_persistent;

use crate::errors::Error;
use crate::types::{Config, Milestone};

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    /// instance: Config
    Config,
    /// instance: u32
    MilestoneCount,
    /// persistent: Milestone
    Milestone(u32),
    /// persistent: PendingPayee
    PendingPayee(u32),
}

pub(crate) fn is_initialized(env: &Env) -> bool {
    env.storage().instance().has(&DataKey::Config)
}

pub(crate) fn config(env: &Env) -> Result<Config, Error> {
    env.storage()
        .instance()
        .get(&DataKey::Config)
        .ok_or(Error::NotInitialized)
}

pub(crate) fn set_config(env: &Env, config: &Config) {
    env.storage().instance().set(&DataKey::Config, config);
}

pub(crate) fn set_milestone_count(env: &Env, count: u32) {
    env.storage()
        .instance()
        .set(&DataKey::MilestoneCount, &count);
}

pub(crate) fn milestone_count(env: &Env) -> u32 {
    env.storage()
        .instance()
        .get(&DataKey::MilestoneCount)
        .unwrap_or(0)
}

/// Reads a milestone and extends its TTL.
pub(crate) fn milestone(env: &Env, id: u32) -> Result<Milestone, Error> {
    let key = DataKey::Milestone(id);
    let milestone = env
        .storage()
        .persistent()
        .get(&key)
        .ok_or(Error::MilestoneNotFound)?;
    bump_persistent(env, &key);
    Ok(milestone)
}

/// Writes a milestone and extends its TTL.
pub(crate) fn set_milestone(env: &Env, id: u32, milestone: &Milestone) {
    let key = DataKey::Milestone(id);
    env.storage().persistent().set(&key, milestone);
    bump_persistent(env, &key);
}
