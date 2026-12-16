//! Storage keys and typed accessors. See spec "Project Factory".

use soroban_sdk::{contracttype, Address, Env};
use vikaproof_shared::ttl::bump_persistent;

use crate::errors::Error;
use crate::types::FactoryConfig;

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DataKey {
    /// instance: FactoryConfig
    Config,
    /// persistent: present only for allowed tokens
    AllowedToken(Address),
    /// persistent: present only for escrows this Factory deployed
    IsProject(Address),
}

pub(crate) fn is_initialized(env: &Env) -> bool {
    env.storage().instance().has(&DataKey::Config)
}

pub(crate) fn config(env: &Env) -> Result<FactoryConfig, Error> {
    env.storage()
        .instance()
        .get(&DataKey::Config)
        .ok_or(Error::NotInitialized)
}

pub(crate) fn set_config(env: &Env, config: &FactoryConfig) {
    env.storage().instance().set(&DataKey::Config, config);
}

/// True if the persistent `key` exists, extending its TTL if so.
pub(crate) fn has_flag(env: &Env, key: &DataKey) -> bool {
    let present = env.storage().persistent().has(key);
    if present {
        bump_persistent(env, key);
    }
    present
}

/// Writes a presence flag and extends its TTL.
pub(crate) fn set_flag(env: &Env, key: &DataKey) {
    env.storage().persistent().set(key, &());
    bump_persistent(env, key);
}
